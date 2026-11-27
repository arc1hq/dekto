//! Test-only accessors for the window's text selection, and the hook that hands its
//! drawn quads to the owner's painted lines.

use crate::retained::Renderer;

impl Renderer {
    /// Moves what the owner's text op drew this frame into its `PaintedLines`, which
    /// the paragraph's own paint replaced after the selection quads were drawn.
    pub(in crate::retained) fn record_painted_selection(&mut self) {
        let Some(selection) = &mut self.text_selection else {
            return;
        };
        let drawn = selection.drawn.take();
        if let Some(painted) = self
            .nodes
            .slot(selection.owner)
            .and_then(|slot| self.nodes.get_mut(slot).paragraph_mut())
            .and_then(|paragraph| paragraph.painted.as_mut())
        {
            painted.selection = drawn;
        }
    }

    /// How many times the selection's fragments were computed since it was created.
    pub(crate) fn selection_rect_computes(&self) -> Option<usize> {
        Some(self.text_selection.as_ref()?.rects.computes)
    }

    /// Frames that did autoscroll work since the selection was created.
    pub(crate) fn autoscroll_steps(&self) -> Option<usize> {
        Some(self.text_selection.as_ref()?.autoscroll_steps)
    }
}
