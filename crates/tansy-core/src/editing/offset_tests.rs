//! The block-wise UTF-16 conversions, the widened history affixes and the snapshot
//! built from edit state, each against the scalar-by-scalar code it replaced.
use proptest::prelude::*;

use super::*;
use crate::{TextChange, TextRange, TextSelection};

/// The scalar loop `utf16_to_utf8` used before the block-wise scan.
fn reference_utf16_to_utf8(text: &str, offset: Utf16Offset) -> ByteOffset {
    let mut units = 0;
    let mut bytes = 0;
    for character in text.chars() {
        if units >= offset.0 {
            break;
        }
        units += character.len_utf16();
        bytes += character.len_utf8();
    }
    ByteOffset(bytes)
}

/// The scalar loop `utf8_to_utf16` used before the block-wise count.
fn reference_utf8_to_utf16(text: &str, offset: ByteOffset) -> Utf16Offset {
    let mut units = 0;
    let mut bytes = 0;
    for character in text.chars() {
        if bytes >= offset.0 {
            break;
        }
        units += character.len_utf16();
        bytes += character.len_utf8();
    }
    Utf16Offset(units)
}

/// The scalar loop `utf16_boundary_to_utf8` used before; the protocol's scalar
/// boundary check was this same loop's `is_some`.
fn reference_utf16_boundary_to_utf8(text: &str, offset: Utf16Offset) -> Option<ByteOffset> {
    let mut units = 0;
    let mut bytes = 0;
    for character in text.chars() {
        if units >= offset.0 {
            break;
        }
        units += character.len_utf16();
        bytes += character.len_utf8();
    }
    (units == offset.0).then_some(ByteOffset(bytes))
}

/// The renderer's snapshot before `TextChange::from_edit_state`: validated `new` over
/// scalar-loop conversions.
fn reference_snapshot(edit: &EditState) -> Result<TextChange, crate::ValueError> {
    let text = edit.text();
    let utf16 = |offset| reference_utf8_to_utf16(text, offset);
    let selection = edit.selection();
    TextChange::new(
        text.to_owned(),
        edit.revision(),
        TextSelection {
            anchor: utf16(selection.anchor),
            head: utf16(selection.head),
        },
        edit.marked_range().map(|range| TextRange {
            start: utf16(range.start),
            end: utf16(range.end),
        }),
    )
}

/// Pieces that mix one-, two-, three- and four-byte scalars (four-byte scalars are
/// UTF-16 surrogate pairs), LF, combining marks, and an ASCII run longer than one
/// block so that block skips and in-block stops both occur.
fn piece() -> impl Strategy<Value = &'static str> {
    prop_oneof![
        Just("a"),
        Just("aa"),
        Just("\n"),
        Just("é"),
        Just("日本"),
        Just("😀"),
        Just("👨‍👩‍👧"),
        Just("e\u{301}"),
        Just("𝄞x"),
        Just("the quick brown fox jumps over the lazy dog, then naps in the warm sun"),
    ]
}

fn text_from(pieces: &[&str]) -> String {
    pieces.concat()
}

fn boundaries(text: &str) -> Vec<usize> {
    (0..=text.len())
        .filter(|&offset| text.is_char_boundary(offset))
        .collect()
}

fn pick(boundaries: &[usize], index: usize) -> usize {
    boundaries
        .get(index % boundaries.len().max(1))
        .copied()
        .unwrap_or(0)
}

#[test]
fn widen_handles_a_known_suffix_past_the_widened_prefix() {
    // Deleting the first of two equal scalars: the prefix widens across the second, so
    // the known suffix (one byte) no longer fits beside it and is capped at zero.
    let known = Affixes {
        prefix: 0,
        suffix: 1,
    };
    assert_eq!(known.widen("aa", "a"), Affixes::between("aa", "a"));
    assert_eq!(
        known.widen("aa", "a"),
        Affixes {
            prefix: 1,
            suffix: 0
        }
    );
}

#[test]
fn widen_cuts_byte_matches_back_to_scalar_starts() {
    // "é" is C3 A9 and "©" is C2 A9: the shared continuation byte must not count.
    let known = Affixes::NONE;
    for (before, after) in [("xéy", "x©y"), ("é", "©"), ("😀", "😁"), ("a😀", "b😀")] {
        assert_eq!(known.widen(before, after), Affixes::between(before, after));
    }
}

proptest! {
    #![proptest_config(ProptestConfig {
        cases: 256,
        rng_seed: proptest::test_runner::RngSeed::Fixed(0x6d74_6931),
        failure_persistence: None,
        ..ProptestConfig::default()
    })]

    #[test]
    fn block_conversions_equal_the_scalar_loops_and_encode_utf16(
        pieces in proptest::collection::vec(piece(), 0..40),
    ) {
        let text = text_from(&pieces);
        let total = text.encode_utf16().count();
        for byte in 0..=text.len() + 2 {
            let converted = utf8_to_utf16(&text, ByteOffset(byte));
            prop_assert_eq!(converted, reference_utf8_to_utf16(&text, ByteOffset(byte)));
            let rounded = text.ceil_char_boundary(byte.min(text.len()));
            prop_assert_eq!(converted.0, text.get(..rounded).map_or(0, |prefix| prefix.encode_utf16().count()));
        }
        for units in 0..=total + 2 {
            let offset = Utf16Offset(units);
            prop_assert_eq!(utf16_to_utf8(&text, offset), reference_utf16_to_utf8(&text, offset));
            prop_assert_eq!(
                utf16_boundary_to_utf8(&text, offset),
                reference_utf16_boundary_to_utf8(&text, offset)
            );
        }
        let all = boundaries(&text);
        for &first in &all {
            for &second in all.iter().step_by(7) {
                prop_assert_eq!(
                    utf8_pair_to_utf16(&text, ByteOffset(first), ByteOffset(second)),
                    (
                        reference_utf8_to_utf16(&text, ByteOffset(first)),
                        reference_utf8_to_utf16(&text, ByteOffset(second)),
                    )
                );
            }
        }
    }

    #[test]
    fn widened_affixes_equal_the_whole_text_diff(
        pieces in proptest::collection::vec(piece(), 0..24),
        inserted in proptest::collection::vec(piece(), 0..3),
        start in any::<usize>(),
        end in any::<usize>(),
        weaker in any::<usize>(),
    ) {
        let before = text_from(&pieces);
        let all = boundaries(&before);
        let (start, end) = {
            let (first, second) = (pick(&all, start), pick(&all, end));
            (first.min(second), first.max(second))
        };
        let insertion = text_from(&inserted);
        let after = [
            before.get(..start).unwrap_or(""),
            insertion.as_str(),
            before.get(end..).unwrap_or(""),
        ]
        .concat();
        let exact = Affixes::between(&before, &after);
        let known = Affixes { prefix: start, suffix: before.len() - end };
        prop_assert_eq!(known.widen(&before, &after), exact);
        // Any smaller known bound gives the same answer.
        let lower = Affixes {
            prefix: pick(&all, weaker).min(start),
            suffix: (before.len() - end) / 2,
        };
        let lower = Affixes {
            suffix: if before.is_char_boundary(before.len() - lower.suffix) {
                lower.suffix
            } else {
                0
            },
            ..lower
        };
        prop_assert_eq!(lower.widen(&before, &after), exact);
        prop_assert_eq!(Affixes::NONE.widen(&before, &after), exact);
    }

    #[test]
    fn snapshots_equal_the_validated_scalar_loop_snapshot(
        multiline in any::<bool>(),
        seed in proptest::collection::vec(piece(), 0..12),
        steps in proptest::collection::vec((0_u8..14, 0_usize..400, 0_usize..400, piece()), 1..60),
    ) {
        let mut state = EditState::new_with_multiline(&text_from(&seed), None, multiline)
            .map_err(|error| TestCaseError::fail(error.to_string()))?;
        for (kind, first, second, text) in steps {
            let edit = match kind {
                0 => EditCommand::Replace { range: None, text },
                1 => EditCommand::Replace {
                    range: Some(Utf16Offset(first)..Utf16Offset(second)),
                    text: "",
                },
                2 => EditCommand::ReplaceAndMark {
                    range: None,
                    text,
                    selected: Some(Utf16Offset(0)..Utf16Offset(second % 3)),
                },
                3 => EditCommand::Unmark,
                4 => EditCommand::Select { anchor: Utf16Offset(first), head: Utf16Offset(second) },
                5 => EditCommand::MoveTo { offset: ByteOffset(first), extend: second % 2 == 0 },
                6 => EditCommand::Backspace,
                7 => EditCommand::Undo,
                8 => EditCommand::Redo,
                9 => EditCommand::BackspaceWord,
                10 => EditCommand::MoveRight { extend: true },
                11 => EditCommand::SelectAll,
                12 => EditCommand::CancelComposition,
                _ => EditCommand::Cut,
            };
            // Refused commands are part of the sequence and must leave a valid state.
            let _refused_or_applied = state.apply(edit, MAX_TEXT_BYTES);
            let snapshot = TextChange::from_edit_state(&state);
            let reference = reference_snapshot(&state)
                .map_err(|error| TestCaseError::fail(error.to_string()))?;
            #[cfg(feature = "serde")]
            prop_assert_eq!(
                serde_json::to_vec(&snapshot).map_err(|error| TestCaseError::fail(error.to_string()))?,
                serde_json::to_vec(&reference).map_err(|error| TestCaseError::fail(error.to_string()))?
            );
            prop_assert_eq!(snapshot, reference);
        }
    }
}
