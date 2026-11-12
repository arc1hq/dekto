//! Popover layers in the accessibility snapshot: the placed box paint draws, and the
//! record that lets a quiet frame prove that box has not moved.
use super::{Realized, Snapshot, Work};
use crate::retained::{Renderer, layout::Origin, nodes::Slot};
use gpui::{Bounds, Pixels};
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

impl Snapshot {
    /// Queues root layer `slot` with `work` as its context. A popover layer is queued
    /// at the origin paint translates it to, so its box and every descendant's are the
    /// placed ones; a popover paint does not draw publishes nothing, consistently with
    /// paint, while it still blocks as the topmost layer.
    pub(super) fn queue_layer(
        &mut self,
        renderer: &Renderer,
        slot: Slot,
        work: Realized,
        scale: f32,
        pending: &mut Vec<Work>,
    ) {
        let id = renderer.nodes.get(slot).id;
        if !renderer.popovers.contains_key(&id) {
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
