use proptest::prelude::*;

use super::*;

type TestResult = Result<(), EditError>;

fn multiline(text: &str) -> Result<EditState, EditError> {
    EditState::new_with_multiline(text, None, true)
}

fn command(state: &mut EditState, edit: EditCommand<'_>) -> Result<EditEffect, EditError> {
    state.apply(edit, MAX_TEXT_BYTES)
}

fn type_piece(state: &mut EditState, text: &str) -> TestResult {
    command(state, EditCommand::Replace { range: None, text })?;
    Ok(())
}

fn caret(state: &mut EditState, offset: usize) -> TestResult {
    command(
        state,
        EditCommand::MoveTo {
            offset: ByteOffset(offset),
            extend: false,
        },
    )?;
    Ok(())
}

fn units(start: usize, end: usize) -> Range<Utf16Offset> {
    Utf16Offset(start)..Utf16Offset(end)
}

/// Asserts the documented damage guarantee: bytes outside the range equal the
/// matching prefix and suffix of the text at the previous take.
fn assert_covers(previous: &str, current: &str, damage: &Range<usize>) {
    assert!(damage.start <= damage.end && damage.end <= current.len());
    assert!(current.is_char_boundary(damage.start) && current.is_char_boundary(damage.end));
    let suffix = current.len() - damage.end;
    assert!(
        damage.start + suffix <= previous.len(),
        "{previous:?} -> {current:?}"
    );
    assert_eq!(
        current.get(..damage.start),
        previous.get(..damage.start),
        "prefix of {previous:?} -> {current:?} at {damage:?}"
    );
    assert_eq!(
        current.get(damage.end..),
        previous.get(previous.len() - suffix..),
        "suffix of {previous:?} -> {current:?} at {damage:?}"
    );
}

#[test]
fn typing_ime_commit_and_paste_normalize_every_separator_to_lf() -> TestResult {
    let raw = "a\r\nb\rc\u{2028}d\u{2029}e\nf";
    let expected = "a\nb\nc\nd\ne\nf";
    let mut state = multiline("")?;
    type_piece(&mut state, raw)?;
    assert_eq!(state.text(), expected);

    let mut state = multiline("")?;
    command(&mut state, EditCommand::Paste { text: raw })?;
    assert_eq!(state.text(), expected);

    // Composition marks normalized text, then commits it with an implicit replace.
    let mut state = multiline("")?;
    command(
        &mut state,
        EditCommand::ReplaceAndMark {
            range: None,
            text: raw,
            selected: None,
        },
    )?;
    assert_eq!(state.text(), expected);
    assert_eq!(
        state.marked_range(),
        Some(ByteOffset(0)..ByteOffset(expected.len()))
    );
    type_piece(&mut state, "x\r\ny")?;
    assert_eq!(state.text(), "x\ny");
    assert_eq!(state.marked_range(), None);

    // A CR and an LF typed as separate keystrokes are two separators.
    let mut state = multiline("")?;
    for piece in ["\r", "\n", "\u{2028}"] {
        type_piece(&mut state, piece)?;
    }
    assert_eq!(state.text(), "\n\n\n");
    Ok(())
}

#[test]
fn word_moves_cross_lf_as_whitespace_in_both_directions() -> TestResult {
    // a0 b1 LF2 LF3 c4 d5 space6 e7 f8, EOF 9.
    let mut state = multiline("ab\n\ncd ef")?;
    for expected in [7, 4, 0, 0] {
        command(&mut state, EditCommand::MoveWordLeft { extend: false })?;
        assert_eq!(state.selection(), Selection::caret(expected));
    }
    for expected in [2, 6, 9, 9] {
        command(&mut state, EditCommand::MoveWordRight { extend: false })?;
        assert_eq!(state.selection(), Selection::caret(expected));
    }
    caret(&mut state, 4)?;
    command(&mut state, EditCommand::MoveWordLeft { extend: true })?;
    assert_eq!(
        state.selection(),
        Selection {
            anchor: ByteOffset(4),
            head: ByteOffset(0),
        }
    );
    caret(&mut state, 2)?;
    command(&mut state, EditCommand::MoveWordRight { extend: true })?;
    assert_eq!(
        state.selection(),
        Selection {
            anchor: ByteOffset(2),
            head: ByteOffset(6),
        }
    );
    // Word deletion removes the separators with the word, as one whitespace run.
    caret(&mut state, 4)?;
    command(&mut state, EditCommand::BackspaceWord)?;
    assert_eq!(state.text(), "cd ef");
    Ok(())
}

/// The whole-text scan the paragraph-bounded scans replaced, as the reference model.
fn full_scan(text: &str, caret: usize, deleting: bool) -> (Option<usize>, Option<usize>) {
    let left = words::ranges(text, deleting)
        .take_while(|range| range.start < caret)
        .last()
        .map(|range| range.start);
    let right = words::ranges(text, deleting)
        .find(|range| range.end > caret)
        .map(|range| range.end);
    (left, right)
}

proptest! {
    #![proptest_config(ProptestConfig {
        cases: 256,
        rng_seed: proptest::test_runner::RngSeed::Fixed(0x6d74_6932),
        failure_persistence: None,
        ..ProptestConfig::default()
    })]

    #[test]
    fn paragraph_bounded_word_scans_equal_a_whole_text_scan(
        pieces in proptest::collection::vec(
            prop_oneof![
                Just("\n"), Just(" "), Just("ab"), Just("a.b"), Just("x:y"), Just("3.14"),
                Just("e\u{301}"), Just("😀"), Just("👨‍👩‍👧"), Just("日本"), Just("$"), Just("."),
                Just("\u{301}"), Just("\u{200d}"),
            ],
            0..24,
        ),
    ) {
        let text = pieces.concat();
        for caret in (0..=text.len()).filter(|&offset| text.is_char_boundary(offset)) {
            for deleting in [false, true] {
                let (left, right) = full_scan(&text, caret, deleting);
                prop_assert_eq!(words::start_before(&text, caret, deleting), left);
                prop_assert_eq!(words::end_after(&text, caret, deleting), right);
            }
        }
    }

    #[test]
    fn cached_utf16_length_and_damage_hold_after_random_edits(
        steps in proptest::collection::vec((0_u8..16, 0_usize..40, 0_usize..40, 0_usize..6), 1..80),
    ) {
        let pieces = ["a", "\r\n", "😀", "e\u{301}", "\u{2028}x", ""];
        let mut state = EditState::new_with_multiline("seed\ntext", Some(48), true)
            .map_err(|error| TestCaseError::fail(error.to_string()))?;
        let mut previous = String::new();
        for (kind, start, end, piece) in steps {
            let piece = pieces.get(piece).copied().unwrap_or("");
            let edit = match kind {
                0 => EditCommand::Replace { range: None, text: piece },
                1 => EditCommand::Replace { range: Some(units(start, end)), text: piece },
                2 => EditCommand::ReplaceAndMark {
                    range: Some(units(start, end)),
                    text: piece,
                    selected: None,
                },
                3 => EditCommand::Paste { text: piece },
                4 => EditCommand::Cut,
                5 => EditCommand::Undo,
                6 => EditCommand::Redo,
                7 => EditCommand::CancelComposition,
                8 => EditCommand::Backspace,
                9 => EditCommand::Delete,
                10 => EditCommand::BackspaceWord,
                11 => EditCommand::Select { anchor: Utf16Offset(start), head: Utf16Offset(end) },
                12 => EditCommand::Unmark,
                13 => EditCommand::ParagraphEnd { extend: true },
                14 => EditCommand::MoveTo { offset: ByteOffset(start), extend: false },
                _ => EditCommand::DeleteWord,
            };
            // Refused edits are part of the sequence; they must leave the cache intact.
            let _refused_or_applied = state.apply(edit, MAX_TEXT_BYTES);
            prop_assert_eq!(state.utf16_len(), state.text().encode_utf16().count());
            if start % 3 == 0 {
                if let Some(damage) = state.take_damage() {
                    assert_covers(&previous, state.text(), &damage);
                } else {
                    prop_assert_eq!(state.text(), previous.as_str());
                }
                previous = state.text().to_owned();
            }
        }
    }
}

#[test]
fn word_commands_scan_the_caret_paragraph_not_the_whole_text() -> TestResult {
    let paragraph = "lorem ipsum dolor sit amet";
    let text = vec![paragraph; 10_000].join("\n");
    let mut state = multiline(&text)?;
    let scanned = |state: &mut EditState, edit: EditCommand<'_>| -> Result<usize, EditError> {
        words::SEGMENTED_BYTES.with(|bytes| bytes.set(0));
        command(state, edit)?;
        Ok(words::SEGMENTED_BYTES.with(std::cell::Cell::get))
    };
    // Five moves cross one paragraph's words; the sixth also scans the one before.
    for _ in 0..10 {
        let bytes = scanned(&mut state, EditCommand::MoveWordLeft { extend: false })?;
        assert!(bytes <= 2 * paragraph.len(), "{bytes} bytes scanned");
    }
    assert_eq!(
        state.selection(),
        Selection::caret(text.len() - 2 * paragraph.len() - 1)
    );
    let bytes = scanned(&mut state, EditCommand::MoveWordRight { extend: false })?;
    assert!(bytes <= 2 * paragraph.len(), "{bytes} bytes scanned");
    let bytes = scanned(&mut state, EditCommand::BackspaceWord)?;
    assert!(bytes <= 2 * paragraph.len(), "{bytes} bytes scanned");
    Ok(())
}

#[test]
fn paragraph_moves_handle_edges_empty_paragraphs_and_repeats() -> TestResult {
    // a0 b1 LF2 LF3 c4 d5, EOF 6: paragraphs "ab", "", "cd".
    let mut state = multiline("ab\n\ncd")?;
    caret(&mut state, 5)?;
    for expected in [4, 3, 0] {
        command(&mut state, EditCommand::ParagraphStart { extend: false })?;
        assert_eq!(state.selection(), Selection::caret(expected));
    }
    assert_eq!(
        command(&mut state, EditCommand::ParagraphStart { extend: false })?,
        EditEffect::Unchanged
    );
    for expected in [2, 3, 6] {
        command(&mut state, EditCommand::ParagraphEnd { extend: false })?;
        assert_eq!(state.selection(), Selection::caret(expected));
    }
    assert_eq!(
        command(&mut state, EditCommand::ParagraphEnd { extend: false })?,
        EditEffect::Unchanged
    );
    command(&mut state, EditCommand::ParagraphStart { extend: true })?;
    command(&mut state, EditCommand::ParagraphStart { extend: true })?;
    assert_eq!(
        state.selection(),
        Selection {
            anchor: ByteOffset(6),
            head: ByteOffset(3),
        }
    );
    // Single-line text is one paragraph: the moves reach the text's edges.
    let mut state = EditState::new("one two", None)?;
    caret(&mut state, 3)?;
    command(&mut state, EditCommand::ParagraphStart { extend: false })?;
    assert_eq!(state.selection(), Selection::caret(0));
    command(&mut state, EditCommand::ParagraphEnd { extend: true })?;
    assert_eq!(
        state.selection(),
        Selection {
            anchor: ByteOffset(0),
            head: ByteOffset(7),
        }
    );
    Ok(())
}

#[test]
fn move_to_snaps_into_graphemes_clamps_and_keeps_anchor_and_mark() -> TestResult {
    // "é" as e + U+0301 spans bytes 0..3; U+0301 itself is bytes 1..3.
    let mut state = multiline("e\u{301}x\ny")?;
    for (offset, expected) in [(1, 0), (2, 0), (3, 3), (4, 4), (usize::MAX, 6)] {
        caret(&mut state, offset)?;
        assert_eq!(state.selection(), Selection::caret(expected), "{offset}");
    }
    command(
        &mut state,
        EditCommand::MoveTo {
            offset: ByteOffset(2),
            extend: true,
        },
    )?;
    assert_eq!(
        state.selection(),
        Selection {
            anchor: ByteOffset(6),
            head: ByteOffset(0),
        }
    );
    command(
        &mut state,
        EditCommand::ReplaceAndMark {
            range: None,
            text: "ka",
            selected: None,
        },
    )?;
    let marked = state.marked_range();
    caret(&mut state, 0)?;
    assert_eq!(state.selection(), Selection::caret(0));
    assert_eq!(state.marked_range(), marked);
    assert!(
        !EditCommand::MoveTo {
            offset: ByteOffset(0),
            extend: false
        }
        .edits_text()
    );
    assert!(!EditCommand::ParagraphStart { extend: false }.edits_text());
    assert!(!EditCommand::ParagraphEnd { extend: false }.edits_text());
    Ok(())
}

#[test]
fn move_to_closes_the_typing_group_even_without_moving() -> TestResult {
    // The first move stays at the caret (an unchanged effect); the second moves away.
    for target in [1, 0] {
        let mut state = multiline("")?;
        type_piece(&mut state, "a")?;
        caret(&mut state, target)?;
        caret(&mut state, 1)?;
        type_piece(&mut state, "b")?;
        command(&mut state, EditCommand::Undo)?;
        assert_eq!(state.text(), "a", "first move to {target}");
    }
    Ok(())
}

#[test]
fn undo_of_multiline_typing_removes_one_line_per_step() -> TestResult {
    let mut state = multiline("")?;
    for piece in ["a", "b", "\n", "c", "d", "\n", "e"] {
        type_piece(&mut state, piece)?;
    }
    for expected in ["ab\ncd\n", "ab\n", ""] {
        command(&mut state, EditCommand::Undo)?;
        assert_eq!(state.text(), expected);
    }
    for expected in ["ab\n", "ab\ncd\n", "ab\ncd\ne"] {
        command(&mut state, EditCommand::Redo)?;
        assert_eq!(state.text(), expected);
    }
    // A typed run that contains a separator also ends its line's unit.
    let mut state = multiline("")?;
    for piece in ["a", "b\nc", "d"] {
        type_piece(&mut state, piece)?;
    }
    command(&mut state, EditCommand::Undo)?;
    assert_eq!(state.text(), "ab\nc");
    command(&mut state, EditCommand::Undo)?;
    assert_eq!(state.text(), "");
    Ok(())
}

#[test]
fn damage_starts_whole_is_consumed_and_ignores_selection_and_mark() -> TestResult {
    let mut state = multiline("ab\ncd")?;
    assert_eq!(state.take_damage(), Some(0..5));
    assert_eq!(state.take_damage(), None);
    command(&mut state, EditCommand::SelectAll)?;
    caret(&mut state, 1)?;
    command(&mut state, EditCommand::ParagraphEnd { extend: true })?;
    assert_eq!(state.take_damage(), None);
    let mut empty = multiline("")?;
    assert_eq!(empty.take_damage(), Some(0..0));
    Ok(())
}

#[test]
fn damage_covers_typing_paste_cut_deletion_and_merges_across_changes() -> TestResult {
    let mut state = multiline("0123\n4567\n89")?;
    state.take_damage();
    caret(&mut state, 2)?;
    type_piece(&mut state, "x")?;
    assert_eq!(state.take_damage(), Some(2..3));
    caret(&mut state, 12)?;
    command(&mut state, EditCommand::Paste { text: "p\r\nq" })?;
    assert_eq!(state.text(), "01x23\n4567\n8p\nq9");
    assert_eq!(state.take_damage(), Some(12..15));
    command(
        &mut state,
        EditCommand::Select {
            anchor: Utf16Offset(6),
            head: Utf16Offset(11),
        },
    )?;
    command(&mut state, EditCommand::Cut)?;
    assert_eq!(state.text(), "01x23\n8p\nq9");
    assert_eq!(state.take_damage(), Some(6..6));
    command(&mut state, EditCommand::Backspace)?;
    assert_eq!(state.take_damage(), Some(5..5));
    // Two separate changes merge into one range spanning both.
    let previous = state.text().to_owned();
    caret(&mut state, 1)?;
    type_piece(&mut state, "A")?;
    caret(&mut state, 9)?;
    command(&mut state, EditCommand::Delete)?;
    assert_eq!(state.text(), "0A1x238p\n9");
    let damage = state.take_damage().ok_or(EditError::RevisionExhausted)?;
    assert_eq!(damage, 1..9);
    assert_covers(&previous, state.text(), &damage);
    Ok(())
}

#[test]
fn damage_covers_composition_commit_and_cancel() -> TestResult {
    let mut state = multiline("ab\ncd")?;
    state.take_damage();
    caret(&mut state, 3)?;
    command(
        &mut state,
        EditCommand::ReplaceAndMark {
            range: None,
            text: "k",
            selected: None,
        },
    )?;
    assert_eq!(state.take_damage(), Some(3..4));
    command(
        &mut state,
        EditCommand::ReplaceAndMark {
            range: None,
            text: "かな",
            selected: None,
        },
    )?;
    assert_eq!(state.take_damage(), Some(3..9));
    command(&mut state, EditCommand::CancelComposition)?;
    assert_eq!(state.text(), "ab\ncd");
    assert_eq!(state.take_damage(), Some(3..3));
    command(
        &mut state,
        EditCommand::ReplaceAndMark {
            range: None,
            text: "か",
            selected: None,
        },
    )?;
    state.take_damage();
    type_piece(&mut state, "火\n")?;
    assert_eq!(state.text(), "ab\n火\ncd");
    assert_eq!(state.take_damage(), Some(3..7));
    Ok(())
}

#[test]
fn damage_covers_undo_and_redo() -> TestResult {
    let mut state = multiline("ab\ncd")?;
    caret(&mut state, 3)?;
    type_piece(&mut state, "xy\n")?;
    state.take_damage();
    command(&mut state, EditCommand::Undo)?;
    assert_eq!(state.text(), "ab\ncd");
    assert_eq!(state.take_damage(), Some(3..3));
    command(&mut state, EditCommand::Redo)?;
    assert_eq!(state.take_damage(), Some(3..6));
    // A refused redo records nothing.
    command(&mut state, EditCommand::Undo)?;
    state.take_damage();
    state.set_max_length(Some(5));
    assert_eq!(
        command(&mut state, EditCommand::Redo),
        Err(EditError::MaxLengthExceeded { limit: 5 })
    );
    assert_eq!(state.take_damage(), None);
    Ok(())
}

#[test]
fn damage_covers_a_controlled_ack_and_rollback_widens_it() -> TestResult {
    let mut state = multiline("hello\nworld")?;
    state.take_damage();
    let replaced = state.replace_state(Some("hello\nthere\nworld".into()), Selection::caret(0))?;
    assert_eq!(state.utf16_len(), 17);
    let damage = state.take_damage().ok_or(EditError::RevisionExhausted)?;
    assert_eq!(damage, 6..12);
    assert_covers("hello\nworld", state.text(), &damage);
    let original_length = 11;
    state.restore_state(replaced);
    assert_eq!(state.text(), "hello\nworld");
    assert_eq!(state.utf16_len(), original_length);
    assert_eq!(state.take_damage(), Some(0..original_length));
    // A selection-only request and its rollback leave the text, so no damage.
    let replaced = state.replace_state(None, Selection::caret(3))?;
    state.restore_state(replaced);
    assert_eq!(state.take_damage(), None);
    Ok(())
}

#[test]
fn a_utf16_limit_uses_the_cached_length_by_delta() -> TestResult {
    let mut state = EditState::new_with_multiline("😀\n", Some(5), true)?;
    assert_eq!(state.utf16_len(), 3);
    type_piece(&mut state, "ab")?;
    assert_eq!(
        state.apply(
            EditCommand::Replace {
                range: None,
                text: "c"
            },
            MAX_TEXT_BYTES
        ),
        Err(EditError::MaxLengthExceeded { limit: 5 })
    );
    // Replacing the surrogate pair frees two units for two characters.
    command(
        &mut state,
        EditCommand::Replace {
            range: Some(units(0, 2)),
            text: "xy",
        },
    )?;
    assert_eq!(state.text(), "xy\nab");
    assert_eq!(state.utf16_len(), 5);
    Ok(())
}
