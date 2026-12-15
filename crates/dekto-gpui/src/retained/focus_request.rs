//! The `focus` ops of one commit, folded into at most one focus change (CTL-1).
use super::focus::{LastInput, passive};
use super::{Renderer, props};
use dekto_core::{FocusRequest, NodeId, NodeSet, Tree};

/// What a commit's focus requests come to, taken together.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Folded {
    /// No request took effect: focus goes where the commit puts it without them.
    Unchanged,
    /// This node takes focus. It may be the one focus was going to anyway.
    Focused(NodeId),
    /// Nothing keeps focus.
    Cleared,
}

/// The result of carrying out `requests` in order, starting with focus on `start`: a
/// `focused: true` gives focus to its target if that is `eligible`, and a `focused: false`
/// takes it from its target if that has it.
///
/// Only the last eligible `focused: true` and what follows it can matter, so this reads
/// from the back and stops there. Each node is judged at most once, however often a batch
/// names it.
pub(super) fn fold(
    start: Option<NodeId>,
    requests: &[FocusRequest],
    mut eligible: impl FnMut(NodeId) -> bool,
) -> Folded {
    let mut blurred = NodeSet::default();
    let mut judged = NodeSet::default();
    for &FocusRequest { id, focused } in requests.iter().rev() {
        if !focused {
            blurred.insert(id);
        } else if judged.insert(id) && eligible(id) {
            return if blurred.contains(&id) {
                Folded::Cleared
            } else {
                Folded::Focused(id)
            };
        }
    }
    if start.is_some_and(|id| blurred.contains(&id)) {
        Folded::Cleared
    } else {
        Folded::Unchanged
    }
}

impl Renderer {
    /// Moves focus once, to where the layer rule and then this commit's `requests` put it.
    /// Call it after the whole batch is applied, because a request may name a node that
    /// the same batch shows or enables. Without requests this is `settle_modal_focus`.
    pub(super) fn settle_commit_focus(&mut self, tree: &Tree, requests: &[FocusRequest]) {
        if requests.is_empty() {
            self.settle_modal_focus(tree);
            return;
        }
        let layer = self.choose_layer_focus(tree);
        let start = layer.map_or(self.focus.target, |choice| choice.target);
        let mut judged = 0;
        let folded = fold(start, requests, |id| {
            judged += 1;
            self.takes_focus_request(tree, id)
        });
        self.focus.visits += judged;
        match folded {
            Folded::Unchanged => {
                if let Some(choice) = layer {
                    self.apply_layer_focus(tree, choice);
                }
                return;
            }
            Folded::Cleared => self.move_focus(tree, None, false),
            Folded::Focused(target) => {
                // A focus that moves by program keeps the look of the one it replaces.
                let kept = if self.focus.target.is_some() {
                    self.focus.visible
                } else {
                    self.focus.last_input == LastInput::Keyboard
                };
                let visible = match layer {
                    Some(choice) if choice.target == Some(target) => choice.visible,
                    Some(_) => kept || self.is_sheet_input(tree, target),
                    None => kept,
                };
                self.move_focus(tree, Some(target), visible);
                self.end_holds_around(tree, target);
                self.focus.reveal = Some(target);
            }
        }
        // A Tab still waiting for its row is older than this commit, and finishing it
        // would move focus a second time. A date field the request focuses is not entered by
        // that Tab either.
        self.focus.traversal = None;
        self.date_fields.set_entry_reverse(false);
        // A commit of requests alone names no live node, so nothing else republishes.
        self.a11y_dirty = true;
    }

    /// Whether a request may focus `id`: what Tab could reach in the current scope. Tab
    /// never enters a passive popover, so a node inside one is refused here too.
    fn takes_focus_request(&self, tree: &Tree, id: NodeId) -> bool {
        self.eligible(tree, id)
            && !std::iter::successors(tree.get(id), |node| node.parent())
                .any(|node| props(node).is_some_and(passive))
    }

    /// Ends the settling scroll of every list `target` is inside, also one that only
    /// starts with the next layout. It would otherwise move the revealed target away
    /// again. Other lists go on settling.
    fn end_holds_around(&mut self, tree: &Tree, target: NodeId) {
        if self.focus.scroll_holds.is_empty() && self.lists.scrolls.is_empty() {
            return;
        }
        for node in std::iter::successors(tree.get(target), |node| node.parent()).skip(1) {
            self.focus.scroll_holds.remove(&node.id());
            if let Some(waiting) = self.lists.scrolls.get_mut(&node.id()) {
                waiting.holds = false;
            }
        }
    }
}
