use std::ops::Range;

use unicode_segmentation::UnicodeSegmentation;

// AppKit splits Latin words at colons, unlike UAX #29 (which joins "a:b").
// Splitting first preserves UAX handling of periods, numbers and apostrophes.
// Both passes visit disjoint slices, keeping each command linear in text length.
pub(super) fn ranges(text: &str, deleting: bool) -> impl Iterator<Item = Range<usize>> + '_ {
    text.split_inclusive(':')
        .scan(0, |offset, chunk| {
            let start = *offset;
            *offset += chunk.len();
            Some((start, chunk.trim_end_matches(':')))
        })
        .flat_map(move |(start, chunk)| {
            chunk
                .split_word_bound_indices()
                .filter(move |(_, segment)| {
                    // Keep non-ASCII segments, including emoji and CJK, unchanged.
                    segment.chars().any(|character| {
                        !character.is_whitespace()
                            && (!character.is_ascii_punctuation()
                                || (deleting
                                    && matches!(
                                        character,
                                        '$' | '+' | '<' | '=' | '>' | '^' | '`' | '|' | '~'
                                    )))
                    })
                })
                .map(move |(offset, segment)| start + offset..start + offset + segment.len())
        })
}

// Borrowing checked slices keeps even arbitrary offsets harmless; the caller's
// stored caret is scalar-safe, and grapheme snapping remains in EditState.
pub(super) fn decimal_point_before(text: &str, caret: usize) -> bool {
    text.get(..caret)
        .is_some_and(|prefix| prefix.ends_with('.'))
        && text
            .get(caret..)
            .and_then(|suffix| suffix.chars().next())
            .is_some_and(|character| character.is_ascii_digit())
}
