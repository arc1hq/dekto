//! Tab traversal: the next or previous stop in the focus scope, a group's entry stop,
//! and a Tab that waits for a list to mount its next logical row.
use super::{Walk, can_focus, declares_selection, descendant_of, is_group, next, previous};
use crate::retained::{Renderer, props};
use dekto_core::{NodeId, NodeRef, Tree};

impl Renderer {
    pub(super) fn tab(&mut self, tree: &Tree, reverse: bool) {
        if self.focus.traversal.is_some() {
            return;
        }
        self.tab_from(tree, reverse, self.focus.target);
    }

    fn tab_from(&mut self, tree: &Tree, reverse: bool, start: Option<NodeId>) {
        let root_id = self
            .layers
            .topmost_blocking
            .unwrap_or(self.nodes.get(self.root).id);
        let Some(root) = tree.get(root_id) else {
            unreachable!("surface root remains registered");
        };
        // A scope that is itself a group has only one Tab stop. Its initial
        // entry is settled on open; Tab from a member must not walk its members.
        if is_group(root) {
            if self.focus.target.is_none() {
                let target = self.group_entry(root, reverse);
                self.change_focus(tree, target, true);
                self.focus.reveal = target;
            }
            return;
        }
        let mut start = start.and_then(|id| tree.get(id)).unwrap_or(root);
        let mut ancestor = start;
        loop {
            if is_group(ancestor) {
                start = ancestor;
            }
            if ancestor.id() == root.id() {
                break;
            }
            let Some(parent) = ancestor.parent() else {
                break;
            };
            ancestor = parent;
        }
        let mut cursor = start;
        loop {
            self.focus.visits += 1;
            let following = if reverse {
                previous(cursor, root, Walk::Stops)
            } else {
                next(cursor, root, Walk::Stops)
            };
            if let Some(traversal) = self.traversal_at_edge(tree, cursor, following, reverse) {
                self.focus.cancel_reveal();
                self.focus.traversal = Some(traversal);
                self.reveal_traversal(tree, traversal);
                return;
            }
            cursor = following;
            if cursor.id() == start.id() && is_group(start) && start.id() != root.id() {
                return;
            }
            if let Some(target) = self.stop_target(cursor, reverse) {
                self.change_focus(tree, Some(target), true);
                self.focus.reveal = Some(target);
                return;
            }
            if cursor.id() == start.id() {
                return;
            }
        }
    }

    /// Focuses the stop where Tab enters `group`, as a pointer does, unless the focus is in the
    /// group already or the group has no such stop in the focus scope.
    pub(in crate::retained) fn focus_group(&mut self, tree: &Tree, group: NodeId) {
        let Some(node) = tree.get(group) else {
            unreachable!("a group the pointer was found in is live");
        };
        let within = self
            .focus
            .target
            .and_then(|id| tree.get(id))
            .is_some_and(|target| descendant_of(target, group));
        if within {
            return;
        }
        if let Some(stop) = self
            .stop_target(node, false)
            .filter(|&id| self.eligible(tree, id))
        {
            self.change_focus(tree, Some(stop), false);
        }
    }

    /// Resolves one stop without retaining group state or consulting JS.
    pub(super) fn stop_target(&mut self, node: NodeRef<'_>, reverse: bool) -> Option<NodeId> {
        if is_group(node) {
            self.group_entry(node, reverse)
        } else {
            can_focus(node).then_some(node.id())
        }
    }

    fn group_entry(&mut self, root: NodeRef<'_>, reverse: bool) -> Option<NodeId> {
        if let Some(target) = self.declared_entry(root) {
            return Some(target);
        }
        // Selection always uses forward order, including on Shift+Tab. Nested
        // selections matter only if fallback actually enters that nested group.
        let mut cursor = next(root, root, Walk::Stops);
        while cursor.id() != root.id() {
            self.focus.visits += 1;
            if can_focus(cursor) && declares_selection(cursor) {
                return Some(cursor.id());
            }
            cursor = next(cursor, root, Walk::Stops);
        }
        cursor = if reverse {
            previous(root, root, Walk::Stops)
        } else {
            next(root, root, Walk::Stops)
        };
        while cursor.id() != root.id() {
            self.focus.visits += 1;
            if let Some(target) = self.stop_target(cursor, reverse) {
                return Some(target);
            }
            cursor = if reverse {
                previous(cursor, root, Walk::Stops)
            } else {
                next(cursor, root, Walk::Stops)
            };
        }
        can_focus(root).then_some(root.id())
    }

    /// The stop of the direct child `focus_entry` names (v52), for Tab and Shift+Tab
    /// alike: the cell itself, a nested group's entry or the first stop inside it, as
    /// for a grid cell. A group without the declaration costs no visit, so its entry
    /// walk is exactly the selection rule's. A position past the last child or a cell
    /// with no stop yields nothing, and the selection rule decides. Each hop is one
    /// sibling link and one visit, so the cost is linear in the position.
    fn declared_entry(&mut self, group: NodeRef<'_>) -> Option<NodeId> {
        let position = props(group)?.focus_entry?;
        let mut cell = group.children().next()?;
        for _ in 0..position {
            self.focus.visits += 1;
            cell = cell.next_sibling()?;
        }
        self.cell_stop(cell)
    }

    pub(super) fn finish_traversal(&mut self, tree: &Tree) {
        let Some(traversal) = self.focus.traversal else {
            return;
        };
        if !self.in_focus_scope(tree, traversal.list)
            || !self.shown(tree, traversal.list)
            || !self.traversal_valid(traversal)
        {
            self.focus.traversal = None;
            return;
        }
        let Some(row) = self.traversal_row(traversal) else {
            return;
        };
        let row = tree
            .get(row)
            .unwrap_or_else(|| unreachable!("committed bindings name live children"));
        self.focus.traversal = None;
        // Search only this row, then resume from its boundary without revisiting the
        // old focused row. Hidden subtrees obey the ordinary Tab rules.
        let mut cursor = row;
        let mut target = None;
        loop {
            if let Some(destination) = self.stop_target(cursor, traversal.reverse) {
                target = Some(destination);
                break;
            }
            let following = next(cursor, row, Walk::Stops);
            if following.id() == row.id() || !descendant_of(following, row.id()) {
                break;
            }
            cursor = following;
        }
        if let Some(target) = target {
            self.change_focus(tree, Some(target), true);
            self.focus.reveal = Some(target);
        } else if traversal.reverse {
            self.tab_from(tree, true, Some(row.id()));
        } else {
            self.tab_from(tree, false, Some(cursor.id()));
        }
    }
}
