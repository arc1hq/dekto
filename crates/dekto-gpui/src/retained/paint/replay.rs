//! Drawing the latest recording again, exactly as it was drawn.

use super::{Marks, Selected, emit};
use crate::retained::{Renderer, input_caret::Caret};
use dekto_core::Tree;
use gpui::{App, Bounds, Pixels, Window, fill, point, size};

/// What the latest frame drew that its recording does not hold: its caret's phase and the
/// window box it filled.
pub(crate) struct Still {
    caret: Caret,
    bounds: Bounds<Pixels>,
}

impl Renderer {
    /// Fixes what the frame just drawn into `bounds` showed.
    #[cold]
    pub(crate) fn still(&mut self, tree: &Tree, bounds: Bounds<Pixels>) -> Still {
        Still {
            caret: self.caret_frame(tree),
            bounds,
        }
    }

    /// Emits the recording `still` was taken from again, with its tooltip and reorder
    /// preview, into a window that now measures `bounds`. Reads no pointer and no clock,
    /// lays nothing out, records no hit region and asks for no frame. Neither `tree` nor
    /// the renderer may have changed since. A window that grew shows the fill where the
    /// frame did not reach.
    #[cold]
    pub(crate) fn replay(
        &mut self,
        still: &Still,
        tree: &Tree,
        bounds: Bounds<Pixels>,
        window: &mut Window,
        cx: &mut App,
    ) {
        // The first quad a frame records is the window's fill, unless that is transparent.
        let window_fill = self
            .paint
            .quads
            .first()
            .filter(|quad| quad.quad.bounds == still.bounds)
            .map(|quad| quad.quad.background);
        if let Some(window_fill) = window_fill {
            for uncovered in uncovered(still.bounds, bounds) {
                window.paint_quad(fill(uncovered, window_fill));
            }
        }
        let color = self.text_selection_color(tree);
        let Self {
            nodes,
            paint,
            counters,
            text_selection,
            ..
        } = self;
        let selection = text_selection.as_deref_mut().and_then(|selection| {
            Some(Selected {
                slot: nodes.slot(selection.owner)?,
                selection,
                color,
            })
        });
        let marks = Marks {
            selection,
            caret: still.caret,
        };
        let scale = window.scale_factor();
        emit(nodes, counters, paint, marks, scale, window, cx);
        let text = window.text_system().clone();
        self.paint_tooltip(tree, bounds, &text, window, cx);
        if let Some(preview) = crate::retained::drag::preview_frame(
            self.pointer
                .get_mut::<crate::retained::drag::ReorderSession>(),
        ) {
            let marks = Marks {
                selection: None,
                caret: Caret::NONE,
            };
            let scratch = &mut preview.buffers.scratch;
            emit(
                &mut self.nodes,
                &mut self.counters,
                scratch,
                marks,
                scale,
                window,
                cx,
            );
        }
    }
}

/// The parts of `window` right of and below `drawn`, which starts at its origin.
fn uncovered(
    drawn: Bounds<Pixels>,
    window: Bounds<Pixels>,
) -> impl Iterator<Item = Bounds<Pixels>> {
    let right = Bounds::from_corners(point(drawn.right(), window.top()), window.bottom_right());
    let below = Bounds::new(
        point(window.left(), drawn.bottom()),
        size(
            drawn.size.width.min(window.size.width),
            window.bottom() - drawn.bottom(),
        ),
    );
    [right, below]
        .into_iter()
        .filter(|part| part.size.width > Pixels::ZERO && part.size.height > Pixels::ZERO)
}
