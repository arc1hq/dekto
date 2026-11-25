//! Placed root layers in the accessibility snapshot: the box paint draws a popover or
//! sheet at, and the record that lets a quiet frame prove a popover's box has not moved.
use super::{Realized, Snapshot, Work};
use crate::retained::{Renderer, layout::Origin, nodes::Slot, sheet};
use gpui::{Bounds, Pixels, px};
use tansy_core::NodeId;

/// One popover layer a snapshot walk visited, and where it placed it.
#[derive(Clone, Copy)]
pub(super) struct PlacedPopover {
    id: NodeId,
    /// The parent origin the placement was computed against.
    parent: Origin,
    /// The placed box, or `None` where paint draws nothing (a never-painted anchor).
    placed: Option<Bounds<Pixels>>,
}

impl PlacedPopover {
    /// Whether placing this layer again in `viewport` gives the same box. The box
    /// depends on the anchor's latest painted box, which moves without a commit or a
    /// layout change (a sliding modal under its anchor), so the cache key alone cannot
    /// prove it. A layer that no longer exists is not current.
    pub(super) fn current(
        &self,
        renderer: &Renderer,
        viewport: Bounds<Pixels>,
        scale: f32,
    ) -> bool {
        renderer.nodes.slot(self.id).is_some_and(|slot| {
            renderer
                .popover_placement(slot, self.parent, viewport, scale)
                .map(|placed| placed.bounds)
                == self.placed
        })
    }
}

/// The surface a build pass checked its popover records in, which the paint after
/// it checks them in again.
#[derive(Clone, Copy)]
pub(super) struct Validated {
    pub(super) viewport: Bounds<Pixels>,
    pub(super) scale: f32,
}

impl Renderer {
    /// Whether this frame's paint moved a popover the snapshot built in this frame's
    /// prepaint placed, so the published box is behind the drawn one. Prepaint places
    /// against the anchor's previous paint; when this paint moved the anchor, the next
    /// build must run against it. Marks the cache dirty and returns `true` so paint
    /// requests that frame. Bounded: that build records exactly this paint's boxes, so
    /// the frame after it asks again only if its own paint moved a popover again. A
    /// frame with no build pass since the last paint (assistive technology off) asks
    /// nothing, whatever the records say.
    pub(in crate::retained) fn a11y_popover_moved(&mut self) -> bool {
        let Some(validated) = self.a11y_cache.validated.take() else {
            return false;
        };
        let moved = !self
            .a11y_cache
            .popovers
            .iter()
            .all(|popover| popover.current(self, validated.viewport, validated.scale));
        self.a11y_dirty |= moved;
        moved
    }
}

impl Snapshot {
    /// Queues root layer `slot` with `work` as its context. A popover or sheet layer is
    /// queued at the origin paint translates it to, so its box and every descendant's
    /// are the placed ones; a popover paint does not draw publishes nothing, consistently
    /// with paint, while it still blocks as the topmost layer.
    pub(super) fn queue_layer(
        &mut self,
        renderer: &Renderer,
        slot: Slot,
        work: Realized,
        scale: f32,
        pending: &mut Vec<Work>,
    ) {
        let id = renderer.nodes.get(slot).id;
        if renderer.layers.sheets.contains(id) {
            pending.push(Work::Realized(placed_sheet(renderer, slot, work, scale)));
            return;
        }
        if !renderer.layers.popovers.contains_key(&id) {
            pending.push(Work::Realized(Realized { slot, ..work }));
            return;
        }
        let placed = renderer.popover_placement(slot, work.origin, self.viewport, scale);
        self.popovers.push(PlacedPopover {
            id,
            parent: work.origin,
            placed: placed.map(|placed| placed.bounds),
        });
        if let Some(placed) = placed {
            pending.push(Work::Realized(Realized {
                slot,
                origin: placed.origin,
                ..work
            }));
        }
    }
}

/// Sheet layer `slot`'s walk, from `work` at the root's child origin: the origin moved
/// by `sheet::place` and the subtree clipped to `sheet::clip`, exactly as paint's
/// `place_sheet` does. Both read the current layout and the window size that layout
/// used, never the motion sample, so a sheet publishes its final placed box during its
/// fade; the cache key's layout generation, bounds and scale cover every input.
fn placed_sheet(renderer: &Renderer, slot: Slot, work: Realized, scale: f32) -> Realized {
    let placement = renderer
        .layout
        .placed(renderer.nodes.get(slot).layout, false);
    let window = renderer.layers.sheets.window();
    let offset = sheet::place(gpui::size(placement.width, placement.height), window, scale);
    let area = Bounds {
        origin: gpui::point(px(work.origin.x / scale), px(work.origin.y / scale)),
        size: gpui::size(px(window.width / scale), px(window.height / scale)),
    };
    let margins = sheet::clip(area);
    Realized {
        slot,
        origin: Origin {
            x: work.origin.x + offset.x,
            y: work.origin.y + offset.y,
        },
        clip: Some(work.clip.map_or(margins, |clip| clip.intersect(&margins))),
        ancestor_clip: work.ancestor_clip.intersect(&margins),
        ..work
    }
}

#[cfg(test)]
impl Renderer {
    /// The box, in logical points, that the latest build published for popover layer
    /// `id`: the record the build placed the layer's walk at.
    pub(crate) fn a11y_published_popover(&self, id: NodeId) -> Option<Bounds<Pixels>> {
        self.a11y_cache
            .popovers
            .iter()
            .find(|popover| popover.id == id)
            .and_then(|popover| popover.placed)
    }
}
