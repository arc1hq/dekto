//! Test-only accessors for paragraph state, and the named-field values they return.

use super::{
    FORCE_TRUNCATION_FALLBACK, Memo, TRUNCATION_ALLOCATIONS, TRUNCATION_FALLBACKS,
    TRUNCATION_SHAPES, selection_rects_into,
};
use crate::retained::{Renderer, debug_tests::TruncationStats};
use gpui::{Bounds, Pixels, TextAlign, WindowTextSystem, WrappedLineLayout};
use std::{ops::Range, sync::Arc};
use tansy_core::NodeId;

/// What the last paint drew, for comparing against the element renderer in tests.
#[derive(Clone)]
pub(crate) struct PaintedLines {
    pub(crate) bounds: Bounds<Pixels>,
    pub(crate) line_height: Pixels,
    pub(crate) lines: Vec<Arc<WrappedLineLayout>>,
    pub(crate) align: TextAlign,
    /// Selection quads drawn behind these lines in the same frame, if it is the owner.
    pub(crate) selection: Option<PaintedSelection>,
}

impl PaintedLines {
    /// SEL-S2's fragments of `selected` in exactly these lines, at the painted leaf
    /// origin and unculled: what selection paint must agree with.
    pub(crate) fn expected_selection(&self, selected: Range<usize>) -> Vec<Bounds<Pixels>> {
        selection_rects(
            &self.lines,
            self.line_height,
            self.align,
            self.bounds.size.width,
            selected,
        )
        .into_iter()
        .map(|rect| Bounds::new(rect.origin + self.bounds.origin, rect.size))
        .collect()
    }
}

/// The selection quads one text op drew: window bounds in paint order and their colour.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct PaintedSelection {
    pub(crate) rects: Vec<Bounds<Pixels>>,
    pub(crate) color: gpui::Hsla,
}

/// `selection_rects_into` with a fresh vector, for tests that compare whole outputs.
pub(super) fn selection_rects(
    lines: &[Arc<WrappedLineLayout>],
    line_height: Pixels,
    align: TextAlign,
    width: Pixels,
    selected: Range<usize>,
) -> Vec<Bounds<Pixels>> {
    let mut rectangles = Vec::new();
    selection_rects_into(&mut rectangles, lines, line_height, align, width, selected);
    rectangles
}

/// Tests derive display text from the exact retained lines the painter used, without
/// adding test-only storage to paragraphs or their painted geometry.
impl Renderer {
    /// Reads and resets actual truncation shape calls and fallback searches on this thread.
    pub(crate) fn take_truncation_stats() -> TruncationStats {
        TruncationStats {
            shapes: TRUNCATION_SHAPES.replace(0),
            fallbacks: TRUNCATION_FALLBACKS.replace(0),
        }
    }

    /// Reads and resets how many paragraphs allocated truncation state on this thread.
    pub(crate) fn take_truncation_allocations() -> usize {
        TRUNCATION_ALLOCATIONS.with(|allocations| allocations.replace(0))
    }

    /// Whether the paragraph `id` holds truncation state.
    pub(crate) fn has_truncation_state(&self, id: NodeId) -> Option<bool> {
        let paragraph = self.nodes.get(self.nodes.slot(id)?).paragraph_ref()?;
        Some(paragraph.truncation.is_some())
    }

    /// Forces the correctness backstop without relying on platform font kerning.
    pub(crate) fn force_truncation_fallback(force: bool) {
        FORCE_TRUNCATION_FALLBACK.with(|value| value.set(force));
    }

    /// Compares the exact display and retained run attributes to TX-1's shaping search.
    pub(crate) fn assert_truncation_oracle(
        &self,
        id: NodeId,
        width: Pixels,
        text: &WindowTextSystem,
    ) -> Option<()> {
        let paragraph = self.nodes.get(self.nodes.slot(id)?).paragraph_ref()?;
        let mode = paragraph.truncation.as_ref()?.cap.mode;
        let expected = paragraph.search_display(width, 1, mode, text);
        let actual = paragraph.display(Memo::Wrapped)?;
        assert_eq!(actual.content, expected.content, "width {width:?}");
        assert_eq!(actual.runs, expected.runs);
        assert_eq!(
            (actual.prefix, actual.suffix, actual.affix),
            (expected.prefix, expected.suffix, expected.affix)
        );
        Some(())
    }

    /// Reconstructs the last painted display from retained lines without shaping.
    pub(crate) fn displayed_text(&self, id: NodeId) -> Option<String> {
        let paragraph = self.nodes.get(self.nodes.slot(id)?).paragraph_ref()?;
        let painted = paragraph.painted.as_ref()?;
        [&paragraph.unwrapped, &paragraph.wrapped]
            .into_iter()
            .flatten()
            .find(|shaped| {
                shaped.lines.len() == painted.lines.len()
                    && shaped
                        .lines
                        .iter()
                        .zip(&painted.lines)
                        .all(|(line, painted)| Arc::ptr_eq(line, painted))
            })
            .map(|shaped| {
                shaped
                    .lines
                    .iter()
                    .map(|line| line.text.as_ref())
                    .collect::<Vec<_>>()
                    .join("\n")
            })
    }
}
