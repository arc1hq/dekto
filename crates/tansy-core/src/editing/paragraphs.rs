//! Paragraph bounds of normalized text: the runs between LF separators. Single-line
//! text never contains LF, so its one paragraph is the whole text.

/// The start of the paragraph holding `offset`: one past the last LF before it, or
/// zero. Linear in the distance from that LF to `offset`.
pub(super) fn start(text: &str, offset: usize) -> usize {
    debug_assert!(text.is_char_boundary(offset));
    // Callers pass scalar boundaries of `text` (EditState's selection invariant).
    #[allow(clippy::indexing_slicing)]
    let before = &text[..offset];
    // LF is one byte that never occurs inside a multi-byte scalar, so the byte after
    // it is a scalar boundary.
    before.rfind('\n').map_or(0, |separator| separator + 1)
}

/// The end of the paragraph holding `offset`: the first LF at or after it, or EOF.
/// Linear in the distance from `offset` to that LF.
pub(super) fn end(text: &str, offset: usize) -> usize {
    debug_assert!(text.is_char_boundary(offset));
    // Callers pass scalar boundaries of `text` (EditState's selection invariant).
    #[allow(clippy::indexing_slicing)]
    let after = &text[offset..];
    after
        .find('\n')
        .map_or(text.len(), |separator| offset + separator)
}
