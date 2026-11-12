//! Context-menu requests: a secondary press-down, Control + primary press-down, and
//! the `AccessKit` `ShowContextMenu` action post `context_menu {x, y}` to the innermost
//! interested node. None of them presses, focuses or moves a caret; JS decides what a
//! request opens.
use super::{Renderer, props};
use gpui::{Bounds, Pixels, Point};
use tansy_core::{Event, EventKind, Finite, NodeId, Tree, WindowPoint};

impl Renderer {
    /// Context-menu press-down at `position` in window coordinates. Resolves the
    /// innermost interested node under the pointer from the latest frame's regions,
    /// skipping nodes a commit since destroyed or stripped of `context_menu`, and
    /// queues one `context_menu` event there. Returns whether it queued one. Hover,
    /// press marks, focus and text selection are untouched, so the matching release
    /// completes nothing.
    pub(crate) fn context_press(&mut self, tree: &Tree, position: Point<Pixels>) -> bool {
        let target = self
            .hits
            .context_target(position, |id| interested(tree, id));
        target.is_some_and(|node| self.post_context_menu(node, position))
    }

    /// Queues `context_menu` on `node` at the bottom-left corner of the box the most
    /// recent frame painted it with, for an action target already revalidated.
    /// Returns whether it queued one: a node that frame did not paint (culled or
    /// never shown) has no position to report.
    pub(super) fn context_menu_at_box(&mut self, tree: &Tree, node: NodeId) -> bool {
        if !interested(tree, node) {
            return false;
        }
        let Some(painted) = self
            .nodes
            .slot(node)
            .and_then(|slot| self.nodes.get(slot).painted)
            .filter(|painted| painted.frame == self.frame)
        else {
            return false;
        };
        self.post_context_menu(node, bottom_left(painted.bounds))
    }

    fn post_context_menu(&mut self, node: NodeId, position: Point<Pixels>) -> bool {
        let Some(point) = window_point(position) else {
            return false;
        };
        self.focus.post(Event {
            node,
            kind: EventKind::ContextMenu(point),
        });
        true
    }
}

/// Whether `id` is live and declares `context_menu` now.
fn interested(tree: &Tree, id: NodeId) -> bool {
    tree.get(id)
        .and_then(props)
        .is_some_and(|props| props.context_menu)
}

fn bottom_left(bounds: Bounds<Pixels>) -> Point<Pixels> {
    gpui::point(bounds.left(), bounds.bottom())
}

/// The wire point for a window position. Platform positions and painted boxes are
/// finite and far inside 2^24 points; one that is not posts nothing rather than an
/// event the decoders would reject.
fn window_point(position: Point<Pixels>) -> Option<WindowPoint> {
    Some(WindowPoint {
        x: Finite::new(f64::from(f32::from(position.x))).ok()?,
        y: Finite::new(f64::from(f32::from(position.y))).ok()?,
    })
}
