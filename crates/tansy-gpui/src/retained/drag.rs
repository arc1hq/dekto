//! A file drag from another app over the window, run natively on the main thread.
//!
//! GPUI turns an `AppKit` file drag into ordinary pointer input: entering and each move
//! arrive as a `MouseMoveEvent` with the primary button held while GPUI holds an
//! active drag, the drop arrives as a primary `MouseUpEvent`, and leaving or the end
//! of the platform session arrive as `FileDropEvent::Exited` or `Ended`. Tansy never
//! starts a GPUI drag itself, so an active drag over the surface is a file drag.
//!
//! While one runs, hover, the cursor and tooltips are off, as GPUI turns hover off in
//! its own elements during a drag, and moves change no input, slider or selection
//! drag. Each move resolves the drop target: the topmost hit region under the pointer
//! (so the topmost modal and an open popover's dismiss region hide targets behind
//! them), then the nearest ancestor-or-self that declares `drop` and is shown. Only
//! that node takes its `drop_style`, after every other overlay. A frame re-resolves
//! the target at the still pointer, so content that a commit moved, hid or stopped
//! declaring `drop` stops being the target. Under a native policy without
//! `file_drops` the session still suppresses hover but never resolves a target.
//!
//! The session ends on the drop, on `Exited` or `Ended`, and on the first move after
//! GPUI dropped its drag. With no session every hook is one `Option` check, and the
//! session itself holds no per-node state.
use super::{Renderer, interaction::Effect, props};
use crate::overlay::State;
use gpui::{Pixels, Point};
use tansy_core::{NodeId, NodeRef, Tree};

/// The state of one file drag over the window.
pub(super) struct FileDrag {
    /// Whether the native policy lets file drags resolve drop targets.
    resolves: bool,
    /// The node whose `drop_style` applies; `None` over no target.
    target: Option<NodeId>,
}

impl Renderer {
    /// Whether a file drag from another app is over the window.
    pub(crate) fn file_dragging(&self) -> bool {
        self.file_drag.is_some()
    }

    /// The node a file drag resolves to now, whose `drop_style` applies.
    pub(crate) fn drop_target(&self) -> Option<NodeId> {
        self.file_drag.as_ref().and_then(|drag| drag.target)
    }

    /// The pointer moved to `position` while GPUI holds a file drag. The first such
    /// move starts the session, which turns hover, the cursor and tooltips off. Every
    /// move resolves the drop target; `file_drops` is the native policy grant, read
    /// once per session. Returns whether a frame must be drawn.
    pub(crate) fn file_drag_moved(
        &mut self,
        tree: &Tree,
        position: Point<Pixels>,
        file_drops: bool,
    ) -> bool {
        let mut repaint = false;
        if self.file_drag.is_none() {
            self.file_drag = Some(FileDrag {
                resolves: file_drops,
                target: None,
            });
            repaint = self.clear_hover(tree);
            repaint |= self.hide_tooltip(false);
        }
        self.pointer_at(position);
        let hit = self.hits.hover_target(position);
        let effect = self.retarget_drop(tree, hit);
        repaint || effect.repaint || effect.relayout
    }

    /// Ends the file drag, if one runs, without delivering anything: its target loses
    /// `drop_style`, and the frame this asks for resolves hover again at the pointer.
    /// Returns whether a frame must be drawn, which is whenever a session ended.
    pub(crate) fn end_file_drag(&mut self, tree: &Tree) -> bool {
        let Some(drag) = self.file_drag.take() else {
            return false;
        };
        if let Some(target) = drag.target {
            let mut pending = super::Pending::default();
            let mut effect = Effect::default();
            self.restyle_state(tree, target, State::DropTarget, &mut pending, &mut effect);
            self.settle(tree, &pending, &mut effect);
        }
        true
    }

    /// Moves the drop target to the one `hit`, the node hover resolution found under
    /// the pointer, lies in. Restyles at most the old and the new target.
    pub(super) fn retarget_drop(&mut self, tree: &Tree, hit: Option<NodeId>) -> Effect {
        let target = self.resolve_drop_target(tree, hit);
        let Some(drag) = self.file_drag.as_mut() else {
            return Effect::default();
        };
        let old = std::mem::replace(&mut drag.target, target);
        if old == target {
            return Effect::default();
        }
        let mut pending = super::Pending::default();
        let mut effect = Effect::default();
        for id in [old, target].into_iter().flatten() {
            self.restyle_state(tree, id, State::DropTarget, &mut pending, &mut effect);
        }
        self.settle(tree, &pending, &mut effect);
        effect
    }

    /// The nearest ancestor-or-self of `hit` that declares `drop` and is shown, under a
    /// policy that permits file drops. O(depth), which core bounds.
    fn resolve_drop_target(&self, tree: &Tree, hit: Option<NodeId>) -> Option<NodeId> {
        if !self.file_drag.as_ref()?.resolves {
            return None;
        }
        let target = std::iter::successors(tree.get(hit?), |node| node.parent())
            .find(|node| props(*node).is_some_and(|props| props.drop.is_some()))
            .map(NodeRef::id)?;
        // Regions are a frame old: a target hidden since then takes no drop.
        self.shown(tree, target).then_some(target)
    }
}
