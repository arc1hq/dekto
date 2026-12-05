//! Keyboard traversal across a windowed list's unmounted rows: waiting on the
//! adjacent logical row instead of skipping it.

use super::geometry::{row_extent, row_start};
use super::sticky::ListReveal;
use super::windowed::Windowed;
use super::{along, bound_row, list_row_of, main_axis};
use crate::retained::Renderer;
use crate::retained::list_logical::LogicalRow;
use crate::retained::scroll::LogicalAxes;
use dekto_core::{NodeId, NodeRef, Tree};

/// The adjacent logical row a traversal must wait on when it moves from mounted
/// direct `row` of windowed `list` to `following`, inside another mounted row that
/// is not logically adjacent. Mounted children are in logical order, so every row
/// strictly between the two is unmounted. O(depth of `following`).
fn traversal_gap(
    state: &Windowed,
    tree: &Tree,
    list: NodeId,
    row: NodeRef<'_>,
    following: NodeRef<'_>,
    reverse: bool,
) -> Option<u32> {
    let next = list_row_of(tree, list, Some(following.id()))
        .unwrap_or_else(|| unreachable!("`following` is a proper descendant of the list"));
    if next == row.id() {
        return None;
    }
    let from = bound_row(state, row.id()).0;
    let to = bound_row(state, next).0;
    debug_assert!(
        (to > from) != reverse,
        "mounted rows are bound in logical order"
    );
    if reverse {
        (from > to && from - to > 1).then(|| from - 1)
    } else {
        (to > from && to - from > 1).then(|| from + 1)
    }
}

impl Renderer {
    /// Intercepts traversal out of a mounted edge, and traversal between two mounted
    /// rows of one list whose logical indices are not adjacent (a distant sticky or
    /// focus pin beside the reservoir): either way it waits on the adjacent logical
    /// row instead of skipping the unmounted ones. Only while focus is in that list.
    /// The innermost list with a logical row to wait on wins; one left at its real
    /// edge defers to the lists enclosing it.
    pub(in crate::retained) fn traversal_at_edge(
        &self,
        tree: &Tree,
        mut cursor: NodeRef<'_>,
        following: NodeRef<'_>,
        reverse: bool,
    ) -> Option<crate::retained::focus::PendingTraversal> {
        // Tab visits many nodes per keystroke; without windowed lists skip the walk up.
        if self.lists.windowed.is_empty() {
            return None;
        }
        while let Some(parent) = cursor.parent() {
            if let Some(state) = self.lists.windowed.get(&parent.id())
                && list_row_of(tree, parent.id(), self.focus.target).is_some()
                && let Some(declaration) = tree.list_rows(parent.id())
            {
                let leaves = following.id() == parent.id()
                    || !crate::retained::focus::descendant_of(following, parent.id());
                let index = if leaves {
                    let mounted = declaration.mounted();
                    let beyond = if reverse {
                        mounted.first().and_then(|run| run.start.checked_sub(1))
                    } else {
                        mounted
                            .last()
                            .map(|run| run.start + run.count)
                            .filter(|&index| index < state.rows.count())
                    };
                    if let Some(index) = beyond {
                        index
                    } else {
                        // Leaving this list at its real edge: an enclosing list may
                        // still have unmounted rows between the row holding it and
                        // `following` (a gap beside a distant pin, or its own edge).
                        cursor = parent;
                        continue;
                    }
                } else if let Some(index) =
                    traversal_gap(state, tree, parent.id(), cursor, following, reverse)
                {
                    index
                } else {
                    // Same row or the adjacent row: an enclosing list cannot see a gap
                    // either, since both rows lie in one of its rows.
                    cursor = parent;
                    continue;
                };
                let traversal = crate::retained::focus::PendingTraversal {
                    list: parent.id(),
                    index: LogicalRow(index),
                    reverse,
                };
                return self.traversal_valid(traversal).then_some(traversal);
            }
            cursor = parent;
        }
        None
    }

    /// A pending destination must still name a declared row in a laid-out list.
    pub(in crate::retained) fn traversal_valid(
        &self,
        traversal: crate::retained::focus::PendingTraversal,
    ) -> bool {
        self.lists
            .windowed
            .get(&traversal.list)
            .is_some_and(|state| traversal.index.0 < state.rows.count() && state.geometry.is_some())
    }

    /// Resolve only mounted identities; an absent destination keeps waiting.
    pub(in crate::retained) fn traversal_row(
        &self,
        traversal: crate::retained::focus::PendingTraversal,
    ) -> Option<NodeId> {
        let state = self.lists.windowed.get(&traversal.list)?;
        let slot = state.binding.slot(traversal.index)?;
        Some(
            state
                .binding
                .node(slot)
                .unwrap_or_else(|| unreachable!("bound slots name mounted children")),
        )
    }

    /// Reveal placeholder geometry without manufacturing a host node or focus event.
    pub(in crate::retained) fn reveal_traversal(
        &mut self,
        tree: &Tree,
        traversal: crate::retained::focus::PendingTraversal,
    ) {
        let Some(slot) = self.nodes.slot(traversal.list) else {
            return;
        };
        let geometry = self.list_geometry(tree, slot, self.scale.unwrap_or(1.0));
        self.lists
            .windowed
            .get_mut(&traversal.list)
            .unwrap_or_else(|| unreachable!("pending traversal belongs to a windowed list"))
            .last_posted = None;
        let state = self
            .lists
            .windowed
            .get(&traversal.list)
            .unwrap_or_else(|| unreachable!("pending traversal belongs to a windowed list"));
        let start = row_start(&state.rows, traversal.index, geometry);
        let end = start + row_extent(&state.rows, traversal.index, geometry);
        let offset = main_axis(self.list_offset(traversal.list), geometry.axis);
        let desired = match self.sticky_reveal(
            tree,
            traversal.list,
            geometry,
            traversal.index,
            start,
            end,
            offset,
        ) {
            ListReveal::Offset(desired) => desired,
            ListReveal::Pinned { .. } => offset,
        };
        if let Some(scroll) = self.nodes.get_mut(slot).scroll.as_deref_mut() {
            let before = scroll.logical_offset();
            scroll.place_logical(along(geometry.axis, desired));
            if scroll.logical_offset() != before {
                self.animation.indicator_scrolled(traversal.list);
            }
        }
    }

    /// Captures only user scroll input, including deltas at a clamped edge;
    /// anchoring, layout and focus reveals never change the preferred direction.
    pub(in crate::retained) fn windowed_scrolled(&mut self, id: NodeId, delta: LogicalAxes) {
        self.focus.traversal = None;
        if let Some(state) = self.lists.windowed.get_mut(&id) {
            let delta = main_axis(delta, state.axis);
            if delta != 0.0 {
                state.direction = if delta < 0.0 { 1 } else { -1 };
            }
        }
    }
}
