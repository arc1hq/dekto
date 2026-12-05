//! Arrow, Home and End navigation inside focus groups and grids.
use super::keys::plain;
use super::{Walk, activates, is_editing_control, is_group, next, previous, sibling};
use crate::retained::{Renderer, props};
use dekto_core::{
    Event, FocusGroup, FocusGroupActivation, FocusGroupOrientation, Modifiers, NodeId, NodeRef,
    Tree,
};

impl Renderer {
    /// Resolves orientation bubbling with one ancestor walk, bounded by the layer scope.
    pub(super) fn group_key(&mut self, tree: &Tree, key: &str, modifiers: Modifiers) -> bool {
        if !plain(modifiers) || !matches!(key, "left" | "right" | "up" | "down" | "home" | "end") {
            return false;
        }
        let Some(target) = self.focus.target.and_then(|id| tree.get(id)) else {
            return false;
        };
        if is_editing_control(target) {
            return false;
        }
        let scope = self
            .layers
            .topmost_blocking
            .unwrap_or(self.nodes.get(self.root).id);
        let mut ancestor = target;
        let mut stop = target;
        // The node on the path whose parent is `ancestor`: a grid's current cell.
        let mut below = None;
        loop {
            self.focus.visits += 1;
            if is_group(ancestor) {
                let declaration = props(ancestor)
                    .and_then(|props| props.focus_group)
                    .unwrap_or_else(|| unreachable!("is_group requires a declaration"));
                let accepts = matches!(key, "home" | "end")
                    || match declaration.orientation() {
                        FocusGroupOrientation::Both => true,
                        FocusGroupOrientation::Horizontal => matches!(key, "left" | "right"),
                        FocusGroupOrientation::Vertical => matches!(key, "up" | "down"),
                    };
                if accepts {
                    let destination = match (declaration.columns(), below) {
                        (Some(columns), Some(cell)) if !matches!(key, "home" | "end") => {
                            self.grid_destination(ancestor, cell, key, declaration, columns)
                        }
                        _ => self.group_destination(ancestor, stop, key, declaration),
                    };
                    if let Some(destination) = destination
                        && destination != target.id()
                    {
                        self.change_focus(tree, Some(destination), true);
                        self.focus.reveal = Some(destination);
                        if declaration.activation() == FocusGroupActivation::Automatic
                            && tree.get(destination).is_some_and(activates)
                        {
                            self.focus.events.push(Event {
                                node: destination,
                                kind: Self::activation(tree, destination),
                            });
                        }
                    }
                    return true;
                }
                stop = ancestor;
            }
            if ancestor.id() == scope {
                return false;
            }
            let Some(parent) = ancestor.parent() else {
                return false;
            };
            below = Some(ancestor);
            ancestor = parent;
        }
    }

    /// Arrow navigation in a grid group (protocol v47). Cells are the group's direct
    /// children, counted as positions even when hidden or without a stop. The target
    /// is `columns` cells away for Up/Down and one for Left/Right. A target past the
    /// grid's ends yields nothing; one with no stop yields the stop of the cell
    /// nearest to it strictly between `cell` and the target, else nothing (the key is
    /// still consumed either way). Only
    /// Left/Right from the first/last cell wrap, and only when the group does. Every
    /// step is a sibling link, so a key costs O(`columns`) visits, never a scan of the
    /// group.
    fn grid_destination(
        &mut self,
        group: NodeRef<'_>,
        cell: NodeRef<'_>,
        key: &str,
        declaration: FocusGroup,
        columns: std::num::NonZeroU16,
    ) -> Option<NodeId> {
        let forward = matches!(key, "right" | "down");
        let horizontal = matches!(key, "left" | "right");
        let distance = if horizontal { 1 } else { columns.get() };
        let mut reached = cell;
        let mut steps = 0;
        while steps < distance {
            let Some(sibling) = sibling(reached, forward) else {
                break;
            };
            self.focus.visits += 1;
            reached = sibling;
            steps += 1;
        }
        if steps == 0 {
            return if horizontal && declaration.wrap() {
                self.grid_wrap(group, cell, forward)
            } else {
                None
            };
        }
        // A target past the grid's outer edge consumes the key without a move: the
        // cells between would be a sideways move within the current row (Mar 3 Up
        // would land on Mar 1). Only an ineligible target inside the grid clamps.
        if steps < distance {
            return None;
        }
        // `reached` is the target, the nearest candidate.
        if let Some(destination) = self.cell_stop(reached) {
            return Some(destination);
        }
        let mut probe = sibling(reached, !forward);
        while let Some(candidate) = probe.filter(|candidate| candidate.id() != cell.id()) {
            self.focus.visits += 1;
            if let Some(destination) = self.cell_stop(candidate) {
                return Some(destination);
            }
            probe = sibling(candidate, !forward);
        }
        None
    }

    /// Left/Right wrap at a grid's edge cell: continue cell by cell from the opposite
    /// end, stopping before `cell`. With at most one stop per cell this reaches the
    /// same stop as the pre-order walk of a non-grid group.
    fn grid_wrap(
        &mut self,
        group: NodeRef<'_>,
        cell: NodeRef<'_>,
        forward: bool,
    ) -> Option<NodeId> {
        let mut probe = if forward {
            group.children().next()
        } else {
            group.children().next_back()
        };
        while let Some(candidate) = probe.filter(|candidate| candidate.id() != cell.id()) {
            self.focus.visits += 1;
            if let Some(destination) = self.cell_stop(candidate) {
                return Some(destination);
            }
            probe = sibling(candidate, forward);
        }
        None
    }

    /// The first stop of one grid cell in forward pre-order: the cell itself, a nested
    /// group's entry, or a descendant. Hidden, closed and passive subtrees have none.
    pub(super) fn cell_stop(&mut self, cell: NodeRef<'_>) -> Option<NodeId> {
        self.focus.visits += 1;
        if let Some(target) = self.stop_target(cell, false) {
            return Some(target);
        }
        if is_group(cell) {
            // `group_entry` already searched the whole nested group.
            return None;
        }
        let mut cursor = next(cell, cell, Walk::Stops);
        while cursor.id() != cell.id() {
            self.focus.visits += 1;
            if let Some(target) = self.stop_target(cursor, false) {
                return Some(target);
            }
            cursor = next(cursor, cell, Walk::Stops);
        }
        None
    }

    fn group_destination(
        &mut self,
        root: NodeRef<'_>,
        stop: NodeRef<'_>,
        key: &str,
        declaration: FocusGroup,
    ) -> Option<NodeId> {
        let reverse = matches!(key, "left" | "up" | "end");
        let endpoint = matches!(key, "home" | "end");
        let mut cursor = if endpoint { root } else { stop };
        let start = cursor.id();
        loop {
            cursor = if reverse {
                previous(cursor, root, Walk::Stops)
            } else {
                next(cursor, root, Walk::Stops)
            };
            self.focus.visits += 1;
            if cursor.id() == root.id() {
                if endpoint || !declaration.wrap() || start == root.id() {
                    return None;
                }
            } else if let Some(destination) = self.stop_target(cursor, reverse) {
                return Some(destination);
            }
            if cursor.id() == start {
                return None;
            }
        }
    }
}
