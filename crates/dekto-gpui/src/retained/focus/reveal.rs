//! Reveal geometry: scrolling every scroll container around a laid-out node so a
//! rectangle of it is in view.
use crate::retained::Renderer;
use crate::retained::nodes::Slot;
use crate::retained::scroll_motion::Mover;
use dekto_core::Tree;

/// A rectangle to reveal, in logical points relative to its node's border box.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(in crate::retained) struct RevealRect {
    pub(in crate::retained) left: f64,
    pub(in crate::retained) top: f64,
    pub(in crate::retained) width: f64,
    pub(in crate::retained) height: f64,
}

impl Renderer {
    /// Scrolls every scroll container around the laid-out reveal target `slot`,
    /// innermost first, so the target's border box is in view: a box that starts before
    /// a viewport or is longer than it is aligned to its start, one that ends after it
    /// to its end. Returns the lists whose offset changed; their windows were computed
    /// for the old offset.
    pub(in crate::retained) fn reveal(&mut self, tree: &Tree, slot: Slot) -> Vec<Slot> {
        let scale = f64::from(self.scale.unwrap_or(1.0));
        let placement = self.placement(slot);
        self.reveal_rect(
            tree,
            slot,
            RevealRect {
                left: 0.0,
                top: 0.0,
                width: f64::from(placement.width) / scale,
                height: f64::from(placement.height) / scale,
            },
        )
    }

    /// Scrolls every scroll container around the laid-out node `slot`, innermost
    /// first and excluding `slot`'s own scroll, so `rect` (logical points relative to
    /// `slot`'s border box) is in view by the rules of `reveal`. Returns the lists whose
    /// offset changed.
    pub(in crate::retained) fn reveal_rect(
        &mut self,
        tree: &Tree,
        slot: Slot,
        rect: RevealRect,
    ) -> Vec<Slot> {
        let mut moved_lists = Vec::new();
        let scale = self.scale.unwrap_or(1.0);
        let placement = self.placement(slot);
        let logical = |device: f32| f64::from(device) / f64::from(scale);
        let mut left = logical(placement.x) + rect.left;
        let mut top = logical(placement.y) + rect.top;
        let width = rect.width;
        let height = rect.height;
        let target = self.nodes.get(slot).id;
        let mut child = slot;
        let mut parent = self.nodes.get(slot).parent;
        while let Some(slot) = parent {
            let list = self.is_list(slot);
            // A list with row metadata decides its own main axis (sticky headers).
            let mut list_reveal = None;
            if list {
                let (horizontal, start) = self.logical_row_start(tree, slot, child);
                let row = self.layout.row_placement(self.nodes.get(child).layout);
                let border = self.layout.border(self.nodes.get(slot).layout);
                // Replace the row's small drawing translation with its exact logical
                // prefix before comparing against the precise scroll offset.
                if horizontal {
                    left += start + logical(border.left) - logical(row.x);
                } else {
                    top += start + logical(border.top) - logical(row.y);
                }
                let (main_start, main_length) = if horizontal {
                    (left - logical(border.left), width)
                } else {
                    (top - logical(border.top), height)
                };
                let reveal = self.list_reveal(tree, slot, child, main_start, main_length);
                // A target in the pinned header is presented at its translated
                // position, which outer scroll containers must reveal instead.
                if let Some(crate::retained::list::ListReveal::Pinned { translation }) = reveal {
                    if horizontal {
                        left += translation;
                    } else {
                        top += translation;
                    }
                }
                list_reveal = reveal.map(|reveal| (horizontal, reveal));
            }
            let placement = self.placement(slot);
            let state = self.nodes.get_mut(slot);
            let border = self.layout.border(state.layout);
            let mut before = None;
            if let Some(scroll) = state.scroll.as_deref_mut() {
                let offset = scroll.logical_offset();
                let mut delta = crate::retained::scroll::LogicalAxes {
                    x: adjustment(
                        left - logical(border.left),
                        width,
                        logical(placement.width - border.left - border.right),
                        offset.x,
                    ),
                    y: adjustment(
                        top - logical(border.top),
                        height,
                        logical(placement.height - border.top - border.bottom),
                        offset.y,
                    ),
                };
                // The list decides its main axis itself: a pinned header shortens the
                // viewport, and a target inside that header keeps the offset.
                if let Some((horizontal, reveal)) = list_reveal {
                    let current = if horizontal { offset.x } else { offset.y };
                    let main = match reveal {
                        crate::retained::list::ListReveal::Offset(desired) => current - desired,
                        crate::retained::list::ListReveal::Pinned { .. } => 0.0,
                    };
                    if horizontal {
                        delta.x = main;
                    } else {
                        delta.y = main;
                    }
                }
                let mut revealed = *scroll;
                if list {
                    revealed.consume(&mut delta);
                } else {
                    revealed.consume_drawing(crate::retained::Axes {
                        x: crate::style::number(delta.x),
                        y: crate::style::number(delta.y),
                    });
                }
                // A View that a newer scroll request placed stays there. The containers
                // around it still bring the place into view where the target would show.
                if !self.animation.motions.outranks(target, state.id) {
                    *scroll = revealed;
                    before = Some(offset);
                }
                let offset = revealed.logical_offset();
                left -= offset.x;
                top -= offset.y;
            }
            left += logical(placement.x);
            top += logical(placement.y);
            parent = state.parent;
            child = slot;
            let moved = before.is_some_and(|before| self.scrolled(slot, before, Mover::Native));
            if moved && list {
                moved_lists.push(slot);
            }
        }
        moved_lists
    }
}

/// How far a scroll container at `offset` with a `viewport`-long view along one axis
/// moves so `length` points from `start` are in view: to the start when the range
/// begins before the view or is longer than it, to the end when it ends after it.
fn adjustment(start: f64, length: f64, viewport: f64, offset: f64) -> f64 {
    if start < offset || length > viewport {
        offset - start
    } else if start + length > offset + viewport {
        offset + viewport - start - length
    } else {
        0.0
    }
}
