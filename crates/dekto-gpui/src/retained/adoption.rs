//! What a renderer does with nodes a commit moves here from other windows (mw-5).
//!
//! Only a node that *arrives* is new to this renderer. What its subtree holds after the
//! commit may also be a node this window held all along and the commit moved there: that
//! one keeps its derived state, its scroll offset and its entries in every index, and the
//! commit's own changes bring those in step, as they do for a move within the window.
//!
//! So the two steps differ in what they visit. [`Renderer::adopt_subtrees`] enters each
//! arriving node into the indexes, before the commit is applied. `realize_adopted` gives
//! the subtrees derived state where the commit gives its created nodes theirs: after list
//! membership is final and what moved has left its old parent.
use super::nodes::Slot;
use super::{Pending, Renderer, live, props};
use crate::window_router::Adopted;
use dekto_core::{NodeRef, Tree};

impl Renderer {
    /// Takes in what the commit about to be applied moves here from other windows. `apply`
    /// with this window's share of that commit must follow.
    pub(crate) fn adopt_subtrees(&mut self, tree: &Tree, adopted: Adopted) {
        for id in adopted.nodes {
            self.adopt_node(tree, live(tree, id));
        }
        self.adopted = adopted.roots;
    }

    /// The bookkeeping that a created change would have driven for `node` and realisation
    /// does not: each list's index and selection, and each `inactive_style`,
    /// `default_action`, `selected_style`, outline and `stick_to_end` declaration.
    fn adopt_node(&mut self, tree: &Tree, node: NodeRef<'_>) {
        self.adopt_list(tree, node);
        if let Some(props) = props(node) {
            if !props.inactive_style.is_empty() {
                self.inactive_styled.insert(node.id());
            }
            if props.default_action {
                self.focus.default_actions.insert(node.id());
            }
            if let Some(declaration) = props.outline_row {
                self.declare_outline_row(node.id(), declaration);
            }
            if !props.selected_style.is_empty() {
                self.adopt_selected_style(node);
            }
        }
        self.declare_end(node, true);
    }

    /// Derives the adopted subtrees as a list row is realised, and returns the slots that
    /// gives, which are fresh and need nothing more until `finish` attaches them. It has to
    /// happen before the commit's other changes are read: a node this window held may have
    /// moved below one that arrives, and its change is read against its parent's state. A
    /// root this renderer gives no state of its own (inline text, or the row of a list that
    /// has not placed it) is left to its paragraph or list. O(subtree), once per move.
    pub(super) fn realize_adopted(&mut self, tree: &Tree, pending: &mut Pending) -> Vec<Slot> {
        debug_assert!(
            pending.fresh.is_empty(),
            "adopted subtrees are derived first"
        );
        for id in std::mem::take(&mut self.adopted) {
            debug_assert!(
                self.nodes.slot(id).is_none(),
                "what arrives was not held here"
            );
            if self.active_role(live(tree, id)).is_none() {
                continue;
            }
            // Its parent may have no state yet, so the window root stands in for it until
            // `finish` attaches the subtree.
            let root = self.root;
            let slot = self.queue_realize_row(tree, id, root, pending);
            self.nodes.get_mut(slot).parent = None;
        }
        std::mem::take(&mut pending.fresh)
    }
}
