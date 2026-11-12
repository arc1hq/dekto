use std::ops::Range;

use unicode_segmentation::UnicodeSegmentation;

use super::paragraphs;

#[cfg(test)]
thread_local! {
    /// Bytes handed to word segmentation on this thread, to test that word moves scan
    /// one paragraph rather than the whole text.
    pub(super) static SEGMENTED_BYTES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// The start of the last word range that starts before `caret`, or `None`.
///
/// UAX #29 always breaks on both sides of LF (rules `WB3a` and `WB3b`) and LF is
/// whitespace, which [`ranges`] drops, so segmenting each paragraph alone yields
/// exactly the ranges of the whole text. The scan covers the caret's paragraph, then
/// earlier paragraphs only until one holds a word: linear in those paragraphs, not in
/// the text before the caret.
pub(super) fn start_before(text: &str, caret: usize, deleting: bool) -> Option<usize> {
    let mut end = paragraphs::end(text, caret);
    loop {
        let start = paragraphs::start(text, end);
        let found = ranges(paragraph(text, start..end), deleting)
            .map(|range| start + range.start)
            .take_while(|&word| word < caret)
            .last();
        if found.is_some() || start == 0 {
            return found;
        }
        // `start` follows an LF, so the previous paragraph ends one byte earlier.
        end = start - 1;
    }
}

/// The end of the first word range that ends after `caret`, or `None`. Paragraph-local
/// for the same reason as [`start_before`]: it scans from the caret's paragraph start
/// forward, linear in the paragraphs up to the result.
pub(super) fn end_after(text: &str, caret: usize, deleting: bool) -> Option<usize> {
    let mut start = paragraphs::start(text, caret);
    loop {
        let end = paragraphs::end(text, start);
        let found = ranges(paragraph(text, start..end), deleting)
            .map(|range| start + range.end)
            .find(|&word| word > caret);
        if found.is_some() || end == text.len() {
            return found;
        }
        // `end` is an LF, so the next paragraph starts one byte later.
        start = end + 1;
    }
}

fn paragraph(text: &str, bounds: Range<usize>) -> &str {
    debug_assert!(bounds.start <= bounds.end);
    // Paragraph bounds are zero, EOF or adjacent to a one-byte LF, all scalar boundaries.
    #[allow(clippy::indexing_slicing)]
    &text[bounds]
}

// AppKit splits Latin words at colons, unlike UAX #29 (which joins "a:b").
// Splitting first preserves UAX handling of periods, numbers and apostrophes.
// Both passes visit disjoint slices, keeping each command linear in text length.
pub(super) fn ranges(text: &str, deleting: bool) -> impl Iterator<Item = Range<usize>> + '_ {
    #[cfg(test)]
    SEGMENTED_BYTES.with(|bytes| bytes.set(bytes.get() + text.len()));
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
