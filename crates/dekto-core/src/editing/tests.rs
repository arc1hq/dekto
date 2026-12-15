use super::*;

fn units(start: usize, end: usize) -> Range<Utf16Offset> {
    Utf16Offset(start)..Utf16Offset(end)
}

#[test]
fn conversions_round_forward_sort_and_clamp() {
    let text = "a😀é";
    for (input, expected) in [(0, 0), (1, 1), (2, 5), (3, 5), (4, 7), (usize::MAX, 7)] {
        assert_eq!(
            utf16_to_utf8(text, Utf16Offset(input)),
            ByteOffset(expected)
        );
    }
    for (input, expected) in [
        (0, 0),
        (1, 1),
        (2, 3),
        (4, 3),
        (5, 3),
        (6, 4),
        (usize::MAX, 4),
    ] {
        assert_eq!(
            utf8_to_utf16(text, ByteOffset(input)),
            Utf16Offset(expected)
        );
    }
    assert_eq!(
        utf16_range_to_utf8(text, units(usize::MAX, 2)),
        ByteOffset(5)..ByteOffset(7)
    );
    assert_eq!(
        utf16_range_to_utf8(text, units(2, 2)),
        ByteOffset(5)..ByteOffset(5)
    );
    assert_eq!(
        utf8_range_to_utf16(text, ByteOffset(6)..ByteOffset(1)),
        units(1, 4)
    );
    assert_eq!(
        utf16_range_to_utf8("", units(5, 0)),
        ByteOffset(0)..ByteOffset(0)
    );
}

#[test]
fn replacement_precedence_composition_commit_and_cancel() -> Result<(), EditError> {
    let mut state = EditState::new("abcd", None)?;
    state.replace_and_mark_text_in_range(Some(units(1, 3)), "XY", Some(units(0, 1)))?;
    assert_eq!(state.text(), "aXYd");
    assert_eq!(
        state.selection(),
        Selection {
            anchor: ByteOffset(1),
            head: ByteOffset(2)
        }
    );
    // Mark wins over the smaller selection.
    state.replace_text_in_range(None, "Z")?;
    assert_eq!(state.text(), "aZd");
    assert_eq!(state.marked_range(), None);
    state.replace_and_mark_text_in_range(Some(units(1, 2)), "pre", None)?;
    // Explicit range wins over the mark.
    state.replace_text_in_range(Some(units(0, 1)), "A")?;
    assert_eq!(state.text(), "Apred");
    state.select_all()?;
    state.replace_and_mark_text_in_range(None, "cancel", None)?;
    state.replace_text_in_range(None, "")?;
    assert_eq!(state.text(), "Apred");
    assert_eq!(state.marked_range(), None);
    state.replace_and_mark_text_in_range(None, "commit", None)?;
    let before = state.text().to_owned();
    assert_eq!(
        state.unmark_text()?,
        EditEffect::Changed {
            text: false,
            selection: false,
            mark: true
        }
    );
    assert_eq!(state.text(), before);
    Ok(())
}

#[test]
fn relative_selection_is_local_normalized_and_scalar_safe() -> Result<(), EditError> {
    let mut state = EditState::new("prefix", None)?;
    state.replace_and_mark_text_in_range(None, "😀\r\ne\u{301}", Some(units(usize::MAX, 1)))?;
    assert_eq!(state.text(), "prefix😀 e\u{301}");
    assert_eq!(
        state.selection(),
        Selection {
            anchor: ByteOffset(10),
            head: ByteOffset(14)
        }
    );
    assert_eq!(state.marked_range(), Some(ByteOffset(6)..ByteOffset(14)));
    state.replace_and_mark_text_in_range(None, "", Some(units(usize::MAX, 0)))?;
    assert_eq!(state.text(), "prefix");
    assert_eq!(state.selection(), Selection::caret(6));
    assert_eq!(state.marked_range(), None);
    Ok(())
}

#[test]
fn grapheme_moves_shift_crossing_and_deletion() -> Result<(), EditError> {
    let graphemes = ["a", "e\u{301}", "👨‍👩‍👧‍👦", "🇺🇸", "😀"];
    let text = graphemes.concat();
    let mut state = EditState::new(&text, None)?;
    let mut offset = text.len();
    for grapheme in graphemes.iter().rev() {
        offset -= grapheme.len();
        state.move_left(false)?;
        assert_eq!(state.selection(), Selection::caret(offset));
    }
    for grapheme in graphemes {
        offset += grapheme.len();
        state.move_right(false)?;
        assert_eq!(state.selection(), Selection::caret(offset));
    }
    state.home(false)?;
    state.move_right(true)?;
    state.move_left(true)?;
    state.move_left(true)?;
    assert_eq!(state.selection(), Selection::caret(0));
    state.end(false)?;
    state.move_left(true)?;
    state.move_left(false)?;
    assert_eq!(state.selection(), Selection::caret(text.len() - "😀".len()));
    state.move_left(true)?;
    state.move_right(false)?;
    assert_eq!(state.selection(), Selection::caret(text.len() - "😀".len()));
    state.end(true)?;
    state.backspace()?;
    assert_eq!(state.text(), graphemes[..4].concat());
    state.home(false)?;
    state.delete()?;
    assert_eq!(state.text(), graphemes[1..4].concat());
    state.end(false)?;
    state.backspace()?;
    assert_eq!(state.text(), graphemes[1..3].concat());
    state.select_all()?;
    state.delete()?;
    assert_eq!(state.text(), "");
    Ok(())
}

#[test]
fn native_commands_snap_ime_scalar_interiors() -> Result<(), EditError> {
    for right in [false, true] {
        let mut state = EditState::new("e\u{301}x", None)?;
        state.replace_and_mark_text_in_range(Some(units(0, 2)), "e\u{301}", Some(units(1, 1)))?;
        if right {
            state.move_right(true)?;
        } else {
            state.move_left(true)?;
        }
        assert_eq!(state.selection().anchor, ByteOffset(0));
        assert_eq!(
            state.selection().head,
            ByteOffset(if right { 3 } else { 0 })
        );
    }
    for backward in [false, true] {
        let mut state = EditState::new("e\u{301}x", None)?;
        state.replace_and_mark_text_in_range(Some(units(0, 2)), "e\u{301}", Some(units(1, 1)))?;
        if backward {
            state.backspace()?;
        } else {
            state.delete()?;
        }
        assert_eq!(state.text(), "x");
    }
    Ok(())
}

#[test]
fn newline_policy_is_shared_by_initialization_and_both_insertions() -> Result<(), EditError> {
    let source = "a\r\nb\rc\nd\u{2028}e\u{2029}f";
    let expected = "a b c d e f";
    assert_eq!(EditState::new(source, None)?.text(), expected);
    let mut state = EditState::new("", Some(11))?;
    state.replace_text_in_range(None, source)?;
    assert_eq!(state.text(), expected);
    state.select_all()?;
    state.replace_and_mark_text_in_range(None, source, None)?;
    assert_eq!(state.text(), expected);
    Ok(())
}

#[test]
fn limits_reject_whole_edits_without_changing_any_state() -> Result<(), EditError> {
    // Initial text over the UTF-16 limit is kept; the limit refuses only insertions.
    let mut short = EditState::new("😀", Some(1))?;
    assert_eq!(short.text(), "😀");
    let before = short.clone();
    assert_eq!(
        short.replace_text_in_range(None, "a"),
        Err(EditError::MaxLengthExceeded { limit: 1 })
    );
    assert_eq!(short, before);
    let oversized = "x".repeat(MAX_TEXT_BYTES + 1);
    assert_eq!(
        EditState::new(&oversized, None),
        Err(EditError::TextTooLong)
    );
    let mut state = EditState::new("a", Some(3))?;
    state.replace_and_mark_text_in_range(None, "😀", None)?;
    let before = state.clone();
    assert_eq!(
        state.replace_and_mark_text_in_range(None, "🇺🇸", Some(units(0, 1))),
        Err(EditError::MaxLengthExceeded { limit: 3 })
    );
    assert_eq!(state, before);
    assert_eq!(
        state.replace_text_in_range(None, &oversized),
        Err(EditError::TextTooLong)
    );
    assert_eq!(state, before);
    let mut state = EditState::new(&"x".repeat(MAX_TEXT_BYTES - 4), None)?;
    state.replace_text_in_range(None, "😀")?;
    let before = state.clone();
    assert_eq!(
        state.replace_text_in_range(None, "a"),
        Err(EditError::TextTooLong)
    );
    assert_eq!(state, before);
    Ok(())
}

#[test]
fn revision_effects_noops_and_exhaustion_are_atomic() -> Result<(), EditError> {
    let mut state = EditState::new("", None)?;
    for effect in [
        state.move_left(false)?,
        state.move_right(false)?,
        state.home(true)?,
        state.end(false)?,
        state.select_all()?,
        state.backspace()?,
        state.delete()?,
        state.unmark_text()?,
        state.replace_text_in_range(None, "")?,
    ] {
        assert_eq!(effect, EditEffect::Unchanged);
    }
    assert_eq!(state.revision(), 0);
    assert_eq!(
        state.replace_text_in_range(None, "a")?,
        EditEffect::Changed {
            text: true,
            selection: true,
            mark: false
        }
    );
    assert_eq!(state.revision(), 1);
    assert_eq!(
        state.replace_text_in_range(Some(units(0, 1)), "a")?,
        EditEffect::Unchanged
    );
    assert_eq!(
        state.home(false)?,
        EditEffect::Changed {
            text: false,
            selection: true,
            mark: false
        }
    );
    assert_eq!(state.revision(), 2);
    state.revision = MAX_EDIT_REVISION - 1;
    state.replace_and_mark_text_in_range(None, "b", None)?;
    assert_eq!(state.revision(), MAX_EDIT_REVISION);
    let before = state.clone();
    assert_eq!(state.unmark_text(), Err(EditError::RevisionExhausted));
    assert_eq!(state, before);
    assert_eq!(
        state.replace_text_in_range(None, "c"),
        Err(EditError::RevisionExhausted)
    );
    assert_eq!(state, before);
    assert_eq!(state.home(false), Err(EditError::RevisionExhausted));
    assert_eq!(state, before);
    assert_eq!(state.move_left(true), Err(EditError::RevisionExhausted));
    assert_eq!(state, before);
    assert_eq!(
        state.replace_and_mark_text_in_range(None, "b", None)?,
        EditEffect::Unchanged
    );
    Ok(())
}

#[test]
fn seeded_operation_sequences_preserve_invariants() -> Result<(), EditError> {
    let mut seed = 0x71a5_912d_u64;
    let mut state = EditState::new("", Some(64))?;
    for _ in 0..5000 {
        seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
        let start = usize::try_from((seed >> 16) % 90).unwrap_or(0);
        let end = usize::try_from((seed >> 32) % 90).unwrap_or(0);
        let insertion = match (seed >> 8) % 5 {
            0 => "😀",
            1 => "e\u{301}",
            2 => "👨‍👩‍👧‍👦",
            3 => "\r\n",
            _ => "🇺🇸",
        };
        let before = state.clone();
        let effect = match seed % 12 {
            0 => state.move_left(true),
            1 => state.move_right(false),
            2 => state.home(false),
            3 => state.end(true),
            4 => state.select_all(),
            5 => state.backspace(),
            6 => state.delete(),
            7 => state.unmark_text(),
            8 => state.replace_text_in_range(None, insertion),
            9 => state.replace_text_in_range(Some(units(start, end)), insertion),
            _ => state.replace_and_mark_text_in_range(
                Some(units(start, end)),
                insertion,
                Some(units(end, start)),
            ),
        };
        match effect {
            Err(_) | Ok(EditEffect::Unchanged) => assert_eq!(state, before),
            Ok(EditEffect::Changed {
                text,
                selection,
                mark,
            }) => {
                assert_eq!(state.revision(), before.revision() + 1);
                assert_eq!(text, state.text != before.text);
                assert_eq!(selection, state.selection != before.selection);
                assert_eq!(mark, state.marked != before.marked);
            }
        }
        for offset in [state.selection.anchor, state.selection.head] {
            assert!(state.text.is_char_boundary(offset.0));
            assert!(offset.0 <= state.text.len());
        }
        if let Some(marked) = state.marked_range() {
            assert!(marked.start <= marked.end);
            assert!(state.text.is_char_boundary(marked.start.0));
            assert!(state.text.is_char_boundary(marked.end.0));
            assert!(marked.end.0 <= state.text.len());
        }
        assert!(state.text.len() <= MAX_TEXT_BYTES);
        assert!(state.text.encode_utf16().count() <= 64);
    }
    Ok(())
}

#[test]
fn replacement_normalizes_hostile_ranges_and_shift_crosses_anchor() -> Result<(), EditError> {
    let mut state = EditState::new("a😀b", None)?;
    state.replace_text_in_range(Some(units(2, 2)), "X")?;
    assert_eq!(state.text(), "a😀Xb");
    state.replace_text_in_range(Some(units(usize::MAX, 3)), "Y")?;
    assert_eq!(state.text(), "a😀Y");
    state.replace_text_in_range(Some(units(usize::MAX, usize::MAX)), "Z")?;
    assert_eq!(state.text(), "a😀YZ");
    state.home(false)?;
    state.move_right(false)?;
    state.move_left(true)?;
    assert_eq!(
        state.selection(),
        Selection {
            anchor: ByteOffset(1),
            head: ByteOffset(0)
        }
    );
    state.move_right(true)?;
    assert_eq!(state.selection(), Selection::caret(1));
    state.move_right(true)?;
    assert_eq!(
        state.selection(),
        Selection {
            anchor: ByteOffset(1),
            head: ByteOffset(5)
        }
    );
    state.home(true)?;
    assert_eq!(
        state.selection(),
        Selection {
            anchor: ByteOffset(1),
            head: ByteOffset(0)
        }
    );
    Ok(())
}

#[test]
fn local_boundary_queries_match_a_full_segmentation_scan() -> Result<(), EditError> {
    use unicode_segmentation::UnicodeSegmentation;
    let state = EditState::new("a🇺🇸🇫🇷e\u{301}👨‍👩‍👧‍👦 x😀🇯", None)?;
    let text = state.text();
    let boundaries: Vec<usize> = text
        .grapheme_indices(true)
        .map(|(byte, _)| byte)
        .chain([text.len()])
        .collect();
    for offset in (0..=text.len()).filter(|&offset| text.is_char_boundary(offset)) {
        let before = boundaries
            .iter()
            .copied()
            .filter(|&byte| byte < offset)
            .max();
        let after = boundaries.iter().copied().find(|&byte| byte > offset);
        assert_eq!(
            state.previous_boundary(offset),
            before.unwrap_or(0),
            "{offset}"
        );
        assert_eq!(
            state.next_boundary(offset),
            after.unwrap_or(text.len()),
            "{offset}"
        );
        let floor = boundaries
            .iter()
            .copied()
            .filter(|&byte| byte <= offset)
            .max();
        let ceil = boundaries.iter().copied().find(|&byte| byte >= offset);
        assert_eq!(state.floor_boundary(offset), floor.unwrap_or(0), "{offset}");
        assert_eq!(
            state.ceil_boundary(offset),
            ceil.unwrap_or(text.len()),
            "{offset}"
        );
    }
    Ok(())
}

#[test]
fn grapheme_range_spans_clusters_and_is_empty_at_boundaries() {
    // a, e + combining acute, a ZWJ family, a flag pair.
    let text = "ae\u{301}👨‍👩‍👧🇯🇵";
    let family = 4..4 + "👨‍👩‍👧".len();
    let flag = family.end..text.len();
    let range = |offset| {
        let found = grapheme_range(text, ByteOffset(offset));
        found.start.0..found.end.0
    };
    assert_eq!(range(0), 0..0);
    assert_eq!(range(1), 1..1);
    assert_eq!(range(2), 1..4);
    // Inside the combining mark's scalar: rounded back to its start first.
    assert_eq!(range(3), 1..4);
    assert_eq!(range(4), 4..4);
    // Every later scalar boundary, and every byte inside a later scalar, is interior.
    let first_scalar = family.start + "👨".len();
    for interior in first_scalar..family.end {
        assert_eq!(range(interior), family.clone());
    }
    // A byte inside the first scalar rounds back to the cluster's own boundary.
    assert_eq!(range(family.start + 1), family.start..family.start);
    assert_eq!(range(flag.start + 4), flag.clone());
    assert_eq!(range(text.len()), text.len()..text.len());
    assert_eq!(range(usize::MAX), text.len()..text.len());
    assert_eq!(
        grapheme_range("", ByteOffset(3)),
        ByteOffset(0)..ByteOffset(0)
    );
}

#[test]
fn native_selection_keeps_mark_and_rejects_exhausted_revision() -> Result<(), EditError> {
    let mut state = EditState::new("abc", None)?;
    state.replace_and_mark_text_in_range(Some(units(1, 2)), "x", None)?;
    let marked = state.marked_range();
    assert!(marked.is_some());
    let selection = Selection {
        anchor: ByteOffset(0),
        head: ByteOffset(3),
    };
    assert!(state.set_selection(selection).is_ok());
    assert_eq!(state.marked_range(), marked);
    assert_eq!(state.selection(), selection);
    state.revision = MAX_EDIT_REVISION;
    let before = state.clone();
    assert_eq!(
        state.set_selection(Selection {
            anchor: ByteOffset(1),
            head: ByteOffset(1),
        }),
        Err(SelectionError::RevisionExhausted)
    );
    assert_eq!(state, before);
    Ok(())
}

#[test]
fn a_limit_lowered_below_the_text_refuses_insertions_and_allows_deletions() -> Result<(), EditError>
{
    let mut state = EditState::new("abcd", None)?;
    state.set_max_length(Some(2));
    assert_eq!(state.text(), "abcd");
    let over = EditError::MaxLengthExceeded { limit: 2 };
    let before = state.clone();
    // Typing, composing, and replacing a selection with shorter text that still
    // leaves the field over the limit all insert text, so all are refused whole.
    assert_eq!(state.replace_text_in_range(None, "x"), Err(over));
    assert_eq!(
        state.replace_and_mark_text_in_range(None, "x", None),
        Err(over)
    );
    assert_eq!(
        state.replace_text_in_range(Some(units(1, 3)), "y"),
        Err(over)
    );
    assert_eq!(state, before);
    // Deleting (Backspace, Delete, an empty replacement or an empty mark) always
    // applies, even while the text stays over the limit.
    state.backspace()?;
    assert_eq!(state.text(), "abc");
    state.home(false)?;
    state.delete()?;
    assert_eq!(state.text(), "bc");
    state.replace_text_in_range(Some(units(1, 2)), "")?;
    assert_eq!(state.text(), "b");
    // Back under the limit, insertions that fit apply again.
    state.replace_text_in_range(None, "z")?;
    assert_eq!(state.text(), "bz");
    assert_eq!(state.replace_text_in_range(None, "q"), Err(over));
    // A replacement whose result fits is admitted even from over the limit.
    let mut long = EditState::new("abcd", None)?;
    long.set_max_length(Some(2));
    long.replace_and_mark_text_in_range(Some(units(0, 4)), "", None)?;
    assert_eq!(long.text(), "");
    let mut long = EditState::new("abcd", None)?;
    long.set_max_length(Some(2));
    long.select_all()?;
    long.replace_text_in_range(None, "😀")?;
    assert_eq!(long.text(), "😀");
    Ok(())
}

#[test]
fn word_commands_follow_unicode_segments_and_snap_graphemes() -> Result<(), EditError> {
    for text in ["hello", ",", "中", "👨‍👩‍👧", "e\u{301}"] {
        let mut state = EditState::new(text, None)?;
        state.apply(EditCommand::MoveWordLeft { extend: false }, MAX_TEXT_BYTES)?;
        assert_eq!(state.selection(), Selection::caret(0), "{text}");
        state.apply(EditCommand::MoveWordRight { extend: true }, MAX_TEXT_BYTES)?;
        assert_eq!(state.selection().anchor, ByteOffset(0));
        assert_eq!(state.selection().head, ByteOffset(text.len()));
    }
    let mut state = EditState::new("hello, 世界 e\u{301} 👨‍👩‍👧", None)?;
    for prefix in [
        "hello, 世界 e\u{301} ",
        "hello, 世界 ",
        "hello, 世",
        "hello, ",
        "",
    ] {
        state.apply(EditCommand::MoveWordLeft { extend: false }, MAX_TEXT_BYTES)?;
        assert_eq!(state.selection().head, ByteOffset(prefix.len()));
    }
    state.apply(EditCommand::DeleteWord, MAX_TEXT_BYTES)?;
    assert_eq!(state.text(), ", 世界 e\u{301} 👨‍👩‍👧");
    state.end(false)?;
    state.apply(EditCommand::BackspaceWord, MAX_TEXT_BYTES)?;
    assert_eq!(state.text(), ", 世界 e\u{301} ");
    state.apply(EditCommand::BackspaceToStart, MAX_TEXT_BYTES)?;
    assert_eq!(state.text(), "");
    Ok(())
}

#[test]
fn word_commands_from_scalar_carets_never_split_clusters() -> Result<(), EditError> {
    for command in [
        EditCommand::MoveWordLeft { extend: false },
        EditCommand::MoveWordRight { extend: false },
        EditCommand::BackspaceWord,
        EditCommand::DeleteWord,
    ] {
        let mut state = EditState::new("👨‍👩‍👧", None)?;
        state.apply(
            EditCommand::Select {
                anchor: Utf16Offset(3),
                head: Utf16Offset(3),
            },
            MAX_TEXT_BYTES,
        )?;
        state.apply(command, MAX_TEXT_BYTES)?;
        assert!(grapheme_range(state.text(), state.selection().head).is_empty());
        assert!(state.text().is_empty() || state.text() == "👨‍👩‍👧");
    }
    Ok(())
}

#[test]
fn oversized_raw_native_text_is_rejected_before_normalization() -> Result<(), EditError> {
    let mut state = EditState::new("ok", None)?;
    let before = state.clone();
    assert_eq!(
        state.replace_text_in_range(None, &"\r\n".repeat(MAX_TEXT_BYTES / 2 + 1)),
        Err(EditError::TextTooLong)
    );
    assert_eq!(state, before);
    Ok(())
}

fn command(state: &mut EditState, edit: EditCommand<'_>) -> Result<EditEffect, EditError> {
    state.apply(edit, MAX_TEXT_BYTES)
}

fn type_piece(state: &mut EditState, text: &str) -> Result<(), EditError> {
    command(state, EditCommand::Replace { range: None, text })?;
    Ok(())
}

#[test]
fn history_groups_typing_and_restores_backward_selection() -> Result<(), EditError> {
    let mut state = EditState::new("", None)?;
    type_piece(&mut state, "a")?;
    type_piece(&mut state, "😀")?;
    command(&mut state, EditCommand::Undo)?;
    assert_eq!(state.text(), "");
    assert_eq!(state.selection(), Selection::caret(0));
    command(&mut state, EditCommand::Redo)?;
    assert_eq!(state.text(), "a😀");
    command(
        &mut state,
        EditCommand::Select {
            anchor: Utf16Offset(3),
            head: Utf16Offset(0),
        },
    )?;
    let selection = state.selection();
    type_piece(&mut state, "x")?;
    command(&mut state, EditCommand::Undo)?;
    assert_eq!(state.text(), "a😀");
    assert_eq!(state.selection(), selection);
    command(&mut state, EditCommand::Redo)?;
    assert_eq!(state.text(), "x");
    assert_eq!(state.selection(), Selection::caret(1));
    Ok(())
}

#[test]
fn history_structural_boundaries_do_not_merge_typing() -> Result<(), EditError> {
    for boundary in [
        EditCommand::Paste { text: "p" },
        EditCommand::BackspaceWord,
        EditCommand::Backspace,
        EditCommand::Delete,
        EditCommand::CloseHistory,
        EditCommand::MoveLeft { extend: false },
        EditCommand::SelectAll,
        EditCommand::Cut,
    ] {
        let mut state = EditState::new("seed ", None)?;
        type_piece(&mut state, "a")?;
        command(&mut state, boundary.clone())?;
        let before = state.text().to_owned();
        let selection = state.selection();
        type_piece(&mut state, "b")?;
        command(&mut state, EditCommand::Undo)?;
        assert_eq!(state.text(), before, "{boundary:?}");
        assert_eq!(state.selection(), selection, "{boundary:?}");
    }
    Ok(())
}

#[test]
fn history_deletions_group_by_direction_and_new_edit_clears_redo() -> Result<(), EditError> {
    let mut state = EditState::new("abcd", None)?;
    command(&mut state, EditCommand::Backspace)?;
    command(&mut state, EditCommand::Backspace)?;
    command(&mut state, EditCommand::Undo)?;
    assert_eq!(state.text(), "abcd");
    type_piece(&mut state, "e")?;
    assert_eq!(
        command(&mut state, EditCommand::Redo)?,
        EditEffect::Unchanged
    );
    command(&mut state, EditCommand::Home { extend: false })?;
    command(&mut state, EditCommand::Delete)?;
    command(&mut state, EditCommand::Delete)?;
    command(&mut state, EditCommand::Undo)?;
    assert_eq!(state.text(), "abcde");
    Ok(())
}

#[test]
fn history_composition_commit_and_cancel_restore_baseline() -> Result<(), EditError> {
    let mut state = EditState::new("base", None)?;
    command(&mut state, EditCommand::SelectAll)?;
    let baseline = state.selection();
    for text in ["p", "pre", "preedit"] {
        command(
            &mut state,
            EditCommand::ReplaceAndMark {
                range: None,
                text,
                selected: None,
            },
        )?;
    }
    type_piece(&mut state, "final")?;
    command(&mut state, EditCommand::Undo)?;
    assert_eq!(state.text(), "base");
    assert_eq!(state.selection(), baseline);
    command(&mut state, EditCommand::Redo)?;
    assert_eq!(state.text(), "final");
    command(
        &mut state,
        EditCommand::ReplaceAndMark {
            range: None,
            text: "pre",
            selected: None,
        },
    )?;
    command(&mut state, EditCommand::CancelComposition)?;
    assert_eq!(state.text(), "final");
    assert_eq!(state.marked_range(), None);
    command(&mut state, EditCommand::Undo)?;
    assert_eq!(state.text(), "base");
    // Unmark also closes exactly one composition unit.
    command(
        &mut state,
        EditCommand::ReplaceAndMark {
            range: None,
            text: "mark",
            selected: None,
        },
    )?;
    command(&mut state, EditCommand::Unmark)?;
    command(&mut state, EditCommand::Undo)?;
    assert_eq!(state.text(), "base");
    Ok(())
}

#[test]
fn history_refused_redo_is_atomic_and_refused_edit_keeps_redo() -> Result<(), EditError> {
    let mut state = EditState::new("", None)?;
    type_piece(&mut state, "😀abc")?;
    command(&mut state, EditCommand::Undo)?;
    state.set_max_length(Some(2));
    let before = state.clone();
    assert_eq!(
        command(&mut state, EditCommand::Redo),
        Err(EditError::MaxLengthExceeded { limit: 2 })
    );
    assert_eq!(state, before);
    assert!(type_piece(&mut state, "long").is_err());
    state.set_max_length(None);
    command(&mut state, EditCommand::Redo)?;
    assert_eq!(state.text(), "😀abc");
    Ok(())
}

#[test]
fn history_drops_oldest_at_count_and_byte_bounds() -> Result<(), EditError> {
    use super::history::MAX_HISTORY_ENTRIES;
    let mut state = EditState::new("", None)?;
    for _ in 0..MAX_HISTORY_ENTRIES + 3 {
        command(&mut state, EditCommand::Paste { text: "x" })?;
    }
    for _ in 0..MAX_HISTORY_ENTRIES {
        command(&mut state, EditCommand::Undo)?;
    }
    assert_eq!(state.text(), "xxx");
    assert_eq!(
        command(&mut state, EditCommand::Undo)?,
        EditEffect::Unchanged
    );
    let mut state = EditState::new("", None)?;
    let chunk = "x".repeat(MAX_TEXT_BYTES / 2);
    command(&mut state, EditCommand::Paste { text: &chunk })?;
    command(&mut state, EditCommand::SelectAll)?;
    command(
        &mut state,
        EditCommand::Paste {
            text: &"y".repeat(chunk.len()),
        },
    )?;
    command(&mut state, EditCommand::Undo)?;
    assert_eq!(state.text(), chunk);
    assert_eq!(
        command(&mut state, EditCommand::Undo)?,
        EditEffect::Unchanged
    );
    Ok(())
}

#[test]
fn controlled_echo_barrier_and_rollback_preserve_history() -> Result<(), EditError> {
    let mut state = EditState::new("", None)?;
    type_piece(&mut state, "native")?;
    let original = state.clone();
    let replaced = state.replace_state(Some("JS".into()), Selection::caret(2))?;
    assert_eq!(
        command(&mut state, EditCommand::Undo)?,
        EditEffect::Unchanged
    );
    state.restore_state(replaced);
    assert_eq!(state, original);
    command(&mut state, EditCommand::Undo)?;
    assert_eq!(state.text(), "");
    Ok(())
}

#[test]
fn history_typing_among_repeated_characters_uses_the_actual_caret() -> Result<(), EditError> {
    let mut state = EditState::new("aaa", None)?;
    command(
        &mut state,
        EditCommand::Select {
            anchor: Utf16Offset(1),
            head: Utf16Offset(1),
        },
    )?;
    type_piece(&mut state, "a")?;
    type_piece(&mut state, "b")?;
    command(&mut state, EditCommand::Undo)?;
    assert_eq!(state.text(), "aaa");
    assert_eq!(state.selection(), Selection::caret(1));
    command(&mut state, EditCommand::Redo)?;
    assert_eq!(state.text(), "aabaa");
    Ok(())
}

#[test]
fn history_direction_change_at_an_interior_caret_closes_deletion_group() -> Result<(), EditError> {
    let mut state = EditState::new("abcd", None)?;
    command(
        &mut state,
        EditCommand::Select {
            anchor: Utf16Offset(2),
            head: Utf16Offset(2),
        },
    )?;
    command(&mut state, EditCommand::Backspace)?;
    command(&mut state, EditCommand::Delete)?;
    assert_eq!(state.text(), "ad");
    command(&mut state, EditCommand::Undo)?;
    assert_eq!(state.text(), "acd");
    command(&mut state, EditCommand::Undo)?;
    assert_eq!(state.text(), "abcd");
    Ok(())
}

#[test]
fn history_oversized_single_unit_is_dropped_whole() -> Result<(), EditError> {
    let mut state = EditState::new(&"x".repeat(MAX_TEXT_BYTES), None)?;
    command(&mut state, EditCommand::SelectAll)?;
    command(
        &mut state,
        EditCommand::Paste {
            text: &"y".repeat(MAX_TEXT_BYTES),
        },
    )?;
    let before = state.clone();
    assert_eq!(
        command(&mut state, EditCommand::Undo)?,
        EditEffect::Unchanged
    );
    assert_eq!(state, before);
    Ok(())
}

#[test]
fn word_commands_preserve_uax_cjk_and_emoji_stops() -> Result<(), EditError> {
    for (text, stops) in [
        ("中文世界", &[0, 1, 2, 3, 4][..]),
        ("かなカナ", &[0, 1, 2, 4][..]),
        ("hi😀there", &[0, 2, 4, 9][..]),
    ] {
        for (&start, &end) in stops.iter().zip(stops.iter().skip(1)) {
            for forward in [false, true] {
                let (position, target) = if forward { (start, end) } else { (end, start) };
                for delete in [false, true] {
                    let mut state = EditState::new(text, None)?;
                    command(
                        &mut state,
                        EditCommand::Select {
                            anchor: Utf16Offset(position),
                            head: Utf16Offset(position),
                        },
                    )?;
                    let edit = match (forward, delete) {
                        (true, false) => EditCommand::MoveWordRight { extend: false },
                        (false, false) => EditCommand::MoveWordLeft { extend: false },
                        (true, true) => EditCommand::DeleteWord,
                        (false, true) => EditCommand::BackspaceWord,
                    };
                    command(&mut state, edit)?;
                    let start = utf16_to_utf8(text, Utf16Offset(start)).0;
                    let end = utf16_to_utf8(text, Utf16Offset(end)).0;
                    if delete {
                        assert_eq!(state.text(), format!("{}{}", &text[..start], &text[end..]));
                        assert_eq!(state.selection(), Selection::caret(start));
                    } else {
                        assert_eq!(
                            state.selection().head,
                            utf16_to_utf8(text, Utf16Offset(target))
                        );
                    }
                }
            }
        }
    }
    Ok(())
}

#[test]
fn multiline_normalizes_initial_typing_paste_and_composition() -> Result<(), EditError> {
    let raw = "a\r\nb\rc\u{2028}d\u{2029}e\nf";
    for (multiline, expected) in [(true, "a\nb\nc\nd\ne\nf"), (false, "a b c d e f")] {
        let mut state = EditState::new_with_multiline(raw, None, multiline)?;
        assert_eq!(state.text(), expected);
        state.select_all()?;
        state.replace_text_in_range(None, raw)?;
        assert_eq!(state.text(), expected);
        state.select_all()?;
        state.apply(EditCommand::Paste { text: raw }, MAX_TEXT_BYTES)?;
        assert_eq!(state.text(), expected);
        state.select_all()?;
        state.replace_and_mark_text_in_range(None, raw, None)?;
        assert_eq!(state.text(), expected);
    }
    Ok(())
}

/// What a controlled request replaced waits in the batch's undo journal (PWD-1).
#[test]
fn replaced_state_debug_shows_its_byte_length() -> Result<(), EditError> {
    let mut state = EditState::new("hunter2", None)?;
    let replaced = state.replace_state(Some("JS".into()), Selection::caret(2))?;
    let shown = format!("{replaced:?}");
    assert!(!shown.contains("hunter2"), "{shown}");
    assert!(shown.contains("text_bytes: Some(7)"), "{shown}");
    Ok(())
}
