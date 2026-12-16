//! Commit-time list membership: which nodes are lists, the per-commit preparation
//! of their indices, and realizing and releasing rows.

use super::geometry::ModeRows;
use super::{list_config, list_mode, measured_extent};
use crate::retained::list_anchor::{Change, Configuration, Mode};
use crate::retained::list_index::ExtentMode;
use crate::retained::list_logical::Splice;
use crate::retained::nodes::{Content, Slot};
use crate::retained::scroll::{LogicalAxes, ScrollState};
use crate::retained::{Pending, Renderer, Role, live, props, scroll_axes};
use dekto_core::{NodeId, NodeMap, NodeRef, NodeSet, Scroll, Tree};
use std::collections::HashSet;

/// The changes that make a node a list, reconfigure it or make it a View again.
fn list_switches<'change, 'tree>(
    live_changes: &[(&'change dekto_core::NodeChange, NodeRef<'tree>)],
) -> Vec<(&'change dekto_core::NodeChange, NodeRef<'tree>)> {
    live_changes
        .iter()
        .copied()
        .filter(|&(change, node)| {
            change.list || (change.created && props(node).is_some_and(|props| props.list.is_some()))
        })
        .collect()
}

impl Renderer {
    pub(in crate::retained) fn is_list(&self, slot: Slot) -> bool {
        !self.lists.is_empty() && self.lists.contains(self.nodes.get(slot).id)
    }

    pub(in crate::retained) fn prepare_lists(
        &mut self,
        tree: &Tree,
        changes: &dekto_core::ChangeSet,
        live_changes: &[(&dekto_core::NodeChange, NodeRef<'_>)],
        pending: &mut Pending,
    ) {
        let switched = list_switches(live_changes);
        // Without a list, before this commit or after it, nothing below releases a node.
        if !self.lists.is_empty() || !switched.is_empty() {
            self.unlink_departed(tree, live_changes, &changes.destroyed);
        }
        self.prepare_list_membership(tree, changes, &switched);
        if self.lists.is_empty() {
            self.queue_list_mode_growth(live_changes, pending);
            return;
        }
        self.prepare_windowed_lists(tree, changes, live_changes);
        for &(change, node) in live_changes {
            if !self.lists.contains(change.id) {
                continue;
            }
            // One rebuild per list per commit, from its final children: the core
            // change set names each node once, however many sibling ops it took.
            // Mode and declared-value changes rebuild once; axis and overscan
            // preserve the index. Axis signatures invalidate incompatible measurements.
            let rebuild = change.created
                || change.children
                || self
                    .list_indices
                    .find(change.id)
                    .is_none_or(|index| change.list && index.mode != list_mode(node));
            if !change.created
                && !self.lists.windowed.contains_key(&change.id)
                && (rebuild || change.list || change.style)
            {
                // Only a child-list change can drop the anchor row from membership.
                let kind = if change.children {
                    Change::Structural
                } else {
                    Change::GeometryOnly
                };
                self.begin_restore(change.id, kind, rebuild);
            }
            if change.list
                && !rebuild
                && self
                    .lists
                    .presented
                    .get(&change.id)
                    .is_some_and(|presented| {
                        props(node)
                            .and_then(|props| props.list.as_deref())
                            .is_some_and(|config| config.axis != presented.configuration.axis)
                    })
                && let Some(index) = self.list_indices.find_mut(change.id)
                && let ExtentMode::Estimated(estimate) = index.mode
            {
                index.estimate(estimate);
            }
            if rebuild {
                self.rebuild_list_index(node, change.list);
            } else if change.list {
                let metadata = &list_config(node).row_metadata;
                let index = self.list_indices.get_mut(node.id());
                let mut sticky = index.sticky.take();
                let rows = ModeRows::of(index, self.lists.windowed.get(&node.id()));
                crate::retained::list_sticky::StickyState::synchronize_visibility(
                    &mut sticky,
                    metadata,
                    |row| rows.metadata_visible(row),
                );
                index.sticky = sticky;
            }
        }
        self.release_arrivals(tree, live_changes);
        self.queue_list_mode_growth(live_changes, pending);
    }

    /// Unlinks each derived node this commit moves, detaches or destroys from the parent
    /// it had, while that parent still holds its slot, and releases the rows among them
    /// that live on: their islands were laid out for the list they leave.
    ///
    /// Releasing finds a node through its parent's stored children or its core children.
    /// A hidden child is in neither once the commit has taken it away, so it would keep
    /// a link to a slot that is freed here and perhaps handed out again. After this no
    /// node outside a subtree links into it, and releasing the subtree leaves no link
    /// behind. A node unlinked here and still live gets its new parent when that
    /// attaches its children.
    pub(in crate::retained) fn unlink_departed(
        &mut self,
        tree: &Tree,
        live_changes: &[(&dekto_core::NodeChange, NodeRef<'_>)],
        destroyed: &[NodeId],
    ) {
        let mut departed = HashSet::new();
        let mut parents = HashSet::new();
        let mut rows = Vec::new();
        for &(change, node) in live_changes {
            // A created node was in no parent before this commit.
            if change.parent
                && !change.created
                && let Some(slot) = self.nodes.slot(change.id)
                && let Some(parent) = self.nodes.get(slot).parent
                && node.parent().map(NodeRef::id) != Some(self.nodes.get(parent).id)
            {
                self.nodes.get_mut(slot).parent = None;
                departed.insert(slot);
                parents.insert(parent);
                if self.is_list(parent) {
                    rows.push(change.id);
                }
            }
        }
        for &id in destroyed {
            if let Some(slot) = self.nodes.slot(id)
                && let Some(parent) = self.nodes.get_mut(slot).parent.take()
                // An ordinary parent may list a node that is gone until both are, or until
                // it attaches its children again: releasing the parent takes it along. One
                // that lives on in another window must leave at once. Its core children are
                // that window's, and some came from parents that stay here, so a release
                // that reached it would go on to slots those parents still list. And a
                // list's window is rebuilt from what is in it.
                && (self.is_list(parent) || tree.get(id).is_some())
            {
                departed.insert(slot);
                parents.insert(parent);
            }
        }
        for parent in parents {
            // Rows are layout roots, so a list has no layout children to detach.
            if !self.is_list(parent) {
                self.layout.set_children(self.nodes.get(parent).layout, &[]);
            }
            self.nodes
                .get_mut(parent)
                .children
                .retain(|child| !departed.contains(child));
        }
        for row in rows {
            // Releasing one row may already have released another that moved into it.
            if let Some(slot) = self.nodes.slot(row) {
                self.release_row(tree, slot);
            }
        }
    }

    /// Releases the nodes this commit moved to where their state belongs to a list: rows,
    /// which the list's window realizes, and what is inside a row that has no state.
    /// They are unlinked (`unlink_departed`), so nothing else holds their slots.
    fn release_arrivals(
        &mut self,
        tree: &Tree,
        live_changes: &[(&dekto_core::NodeChange, NodeRef<'_>)],
    ) {
        let mut arrived = Vec::new();
        for &(change, node) in live_changes {
            if change.parent
                && !change.created
                && let Some(slot) = self.nodes.slot(change.id)
                && self.nodes.get(slot).parent.is_none()
            {
                if node
                    .parent()
                    .is_some_and(|parent| self.lists.contains(parent.id()))
                {
                    self.release_row(tree, slot);
                } else {
                    arrived.push(node);
                }
            }
        }
        // Only now is it known which rows have no state.
        for node in arrived {
            if let Some(slot) = self.nodes.slot(node.id())
                && self.active_role(node).is_none()
            {
                self.release_row(tree, slot);
            }
        }
    }

    fn prepare_list_membership(
        &mut self,
        tree: &Tree,
        changes: &dekto_core::ChangeSet,
        switched: &[(&dekto_core::NodeChange, NodeRef<'_>)],
    ) {
        for &(change, node) in switched {
            if let Some(declared) = props(node).filter(|props| props.list.is_some()) {
                let new = self.lists.declared.insert(change.id);
                let relaid = new || self.relays_rows(node);
                self.start_list_scroll(change.id, scroll_axes(declared));
                self.declare_list_end(node, new);
                if relaid
                    && !change.created
                    && let Some(slot) = self.nodes.slot(change.id)
                {
                    self.release_former_children(tree, slot, node);
                }
            } else {
                if self.lists.contains(change.id) {
                    self.declare_list_end(node, true);
                }
                self.lists.forget(change.id);
                self.list_indices.remove(change.id);
                if let Some(slot) = self.nodes.slot(change.id) {
                    // Normal layout must replace the fixed row dimensions and insets.
                    for row in self.nodes.get(slot).children.clone() {
                        self.layout.clear_row_bounds(self.nodes.get(row).layout);
                        self.queue_restyle(row);
                    }
                }
            }
        }
        for id in &changes.destroyed {
            self.lists.forget(*id);
            self.list_indices.remove(*id);
        }
        // After membership, so a request's list and a removed config are both known.
        self.prepare_list_scrolls(tree, changes);
    }

    /// Gives a scroller that becomes list `id` the scroll state of a list, at its start:
    /// the rest of the commit places lists by logical offsets, before the node's props are
    /// read again, or while the node is in a row that has no derived state.
    fn start_list_scroll(&mut self, id: NodeId, axes: Scroll) {
        let realized = self
            .nodes
            .slot(id)
            .and_then(|slot| self.nodes.get_mut(slot).scroll.as_deref_mut());
        let dormant = self.dormant_scroll.get_mut(&id);
        for scroll in realized.into_iter().chain(dormant.map(Box::as_mut)) {
            // A list that only changes keeps its offset for the anchor taken below.
            if matches!(scroll, ScrollState::Ordinary(_)) {
                scroll.configure(axes, true);
            }
        }
    }

    fn prepare_windowed_lists(
        &mut self,
        tree: &Tree,
        changes: &dekto_core::ChangeSet,
        live_changes: &[(&dekto_core::NodeChange, NodeRef<'_>)],
    ) {
        // Apps without windowed lists must not pay a per-change lookup on every commit
        // (a 5k first mount carries 5k changes). Only a creation or a list patch can
        // make a list windowed, and that is visible in the node's own props.
        if self.lists.windowed_configs.is_empty()
            && !live_changes.iter().any(|&(change, node)| {
                (change.created || change.list)
                    && props(node)
                        .and_then(|props| props.list.as_deref())
                        .is_some_and(|config| config.windowed)
            })
        {
            return;
        }
        let splice_sets: NodeMap<Vec<_>> = changes
            .list_splices
            .iter()
            .map(|(id, splices)| {
                (
                    *id,
                    splices
                        .iter()
                        .map(|splice| Splice {
                            at: splice.at,
                            remove: splice.remove,
                            insert: splice.insert,
                        })
                        .collect(),
                )
            })
            .collect();
        let hidden_parents: NodeSet = live_changes
            .iter()
            .filter(|(change, _)| change.hidden)
            .filter_map(|(_, node)| node.parent().map(NodeRef::id))
            .filter(|id| self.lists.windowed.contains_key(id))
            .collect();
        for id in &changes.list_resets {
            self.lists.windowed.remove(id);
        }
        // A request that JS has not read is dropped with the list's channels, also when only
        // its selection starts over. Waiting for the answer would leave rows out for good.
        for id in &changes.retired_channels {
            if let Some(state) = self.lists.windowed.get_mut(id) {
                state.last_posted = None;
            }
        }
        let mut updated = NodeSet::default();
        for &(change, node) in live_changes {
            if !self.lists.contains(change.id) {
                continue;
            }
            if change.created
                || change.children
                || change.list
                || change.list_rows
                || hidden_parents.contains(&change.id)
            {
                let splices = splice_sets.get(&change.id).map_or(&[][..], Vec::as_slice);
                self.update_windowed(tree, node, splices);
                updated.insert(change.id);
            }
        }
        for id in hidden_parents.difference(&updated) {
            self.update_windowed(tree, live(tree, *id), &[]);
        }
    }

    /// Whether list `node`'s declaration lays its rows out in another way than the latest
    /// layout did, or in other sizes: along the other axis, at declared extents instead of
    /// measured ones or the reverse, or mounted by a window or not. Rows laid out for any
    /// other declaration stay as they are, and a measured list need not spend the row
    /// computations of a frame on them, which would leave all rows after those blank in it.
    fn relays_rows(&self, node: NodeRef<'_>) -> bool {
        let config = list_config(node);
        let declared = Configuration {
            axis: config.axis,
            mode: if measured_extent(config.extent) {
                Mode::Measured
            } else {
                Mode::Fixed
            },
        };
        let presented = self.lists.presented.get(&node.id());
        presented.is_none_or(|presented| presented.configuration != declared)
            || self.lists.windowed_configs.contains(&node.id()) != config.windowed
    }

    /// A View that becomes a list, or a list that lays its rows out in another way
    /// (`relays_rows`), drops the derived state of every former child, including hidden
    /// children that own slots but are absent from the stored child list. The list's window
    /// realizes rows afresh; without this, hidden children of a former View would keep slots
    /// no list window or release walk can reach. Linear in the children, once per switch.
    fn release_former_children(&mut self, tree: &Tree, list: Slot, node: NodeRef<'_>) {
        let former: Vec<Slot> = node
            .children()
            .filter_map(|child| {
                self.counters.child_reads += 1;
                self.nodes.slot(child.id())
            })
            .collect();
        self.layout.set_children(self.nodes.get(list).layout, &[]);
        self.nodes.get_mut(list).children.clear();
        for row in former {
            // Releasing an earlier child never retires a sibling's slot.
            self.release_row(tree, row);
        }
    }

    fn queue_list_mode_growth(
        &mut self,
        live_changes: &[(&dekto_core::NodeChange, NodeRef<'_>)],
        pending: &mut Pending,
    ) {
        for &(change, node) in live_changes {
            if change.list {
                // Row growth changes even when the list's own outgoing bound does not.
                // Core children exclude destroyed/moved-away rows; omitted rows get
                // their growth on realization. Queue only after moved rows are released.
                for row in node.children() {
                    if let Some(slot) = self.nodes.slot(row.id()) {
                        self.queue_growth(slot, pending);
                    }
                }
            }
        }
    }

    pub(in crate::retained) fn update_list_visibility(
        &mut self,
        tree: &Tree,
        changes: &dekto_core::ChangeSet,
    ) {
        // Visibility-only edits update the index without enumerating siblings.
        for change in &changes.live {
            if change.hidden
                && let Some(parent) = live(tree, change.id).parent()
                && self.list_indices.contains_key(&parent.id())
            {
                self.record_visibility(
                    parent.id(),
                    change.id,
                    !props(live(tree, change.id)).is_some_and(|props| props.hidden),
                );
            }
        }
    }

    /// A missing row root is a deliberate boundary of the derived forest.
    pub(in crate::retained) fn active_role(&self, node: NodeRef<'_>) -> Option<Role> {
        if self.lists.is_empty() {
            return crate::retained::role(node);
        }
        let mut child = node;
        while let Some(parent) = child.parent() {
            if props(parent).is_some_and(|props| props.list.is_some())
                && self.nodes.slot(child.id()).is_none()
            {
                return None;
            }
            child = parent;
        }
        crate::retained::role(node)
    }

    /// Retires the derived state of `root` and of every derived node below it, keeping
    /// nonzero scroll offsets dormant for re-entry. A nested list costs its realized
    /// window, never its row count.
    pub(in crate::retained) fn release_row(&mut self, tree: &Tree, root: Slot) {
        self.invalidate_placements(|renderer| renderer.row_list(root));
        let mut slots = Vec::new();
        let mut stack = vec![self.nodes.get(root).id];
        let mut seen = NodeSet::default();
        while let Some(id) = stack.pop() {
            if !seen.insert(id) {
                continue;
            }
            if let Some(slot) = self.nodes.slot(id) {
                slots.push(slot);
                // Retires any list nested in the row; ids of other nodes have no entry.
                if !self.lists.placements.placed.is_empty() {
                    self.lists.placements.placed.remove(&id);
                }
                // Stored children include nodes destroyed by this commit.
                let state = self.nodes.get(slot);
                stack.extend(state.children.iter().map(|&child| self.nodes.get(child).id));
                // A View's hidden and newly moved-in children own derived state that its
                // stored children omit; what left it is unlinked (`unlink_departed`). A
                // list's rows have derived state only in its stored window, and paragraph
                // children never have any.
                if matches!(state.content, Content::View | Content::Image(_))
                    && !self.is_list(slot)
                    && let Some(node) = tree.get(id)
                {
                    for child in node.children() {
                        self.counters.child_reads += 1;
                        stack.push(child.id());
                    }
                }
                self.layout.set_children(self.nodes.get(slot).layout, &[]);
            }
        }
        for slot in slots.into_iter().rev() {
            let state = self.nodes.get(slot);
            if let Some(scroll) = state.scroll.as_deref()
                && scroll.logical_offset() != LogicalAxes::ZERO
                // This commit destroyed it, and what was kept for it is dropped already.
                && tree.get(state.id).is_some()
            {
                self.dormant_scroll.insert(state.id, Box::new(*scroll));
            }
            self.retire(slot);
        }
    }

    /// Declares `node`'s list and builds its index when this renderer has none, as
    /// `initialize_list_indices` does for each list of a new renderer's tree: for a list
    /// another window's renderer kept until a commit moved it here (mw-5).
    pub(in crate::retained) fn adopt_list(&mut self, tree: &Tree, node: NodeRef<'_>) {
        if let Some(list) = props(node).and_then(|props| props.list.as_deref())
            && !self.list_indices.contains_key(&node.id())
        {
            self.lists.declared.insert(node.id());
            self.rebuild_list_index(node, false);
            self.update_windowed(tree, node, &[]);
            if list.selection.is_some() {
                self.adopt_selectable_list(node.id());
            }
        }
    }

    pub(in crate::retained) fn realize_row(
        &mut self,
        tree: &Tree,
        id: NodeId,
        parent: Slot,
    ) -> Slot {
        self.invalidate_placements(|_| parent);
        let mut pending = Pending::default();
        let root = self.queue_realize_row(tree, id, parent, &mut pending);
        self.finish(tree, pending, &[]);
        root
    }

    // Attachment contributes to its caller's worklist; it must never re-enter finish.
    pub(in crate::retained) fn queue_realize_row(
        &mut self,
        tree: &Tree,
        id: NodeId,
        parent: Slot,
        pending: &mut Pending,
    ) -> Slot {
        if let Some(slot) = self.nodes.slot(id) {
            self.nodes.get_mut(slot).parent = Some(parent);
            return slot;
        }
        let role = crate::retained::role(live(tree, id))
            .unwrap_or_else(|| unreachable!("rows have layout roles"));
        let root = self.create(live(tree, id), role);
        self.nodes.get_mut(root).parent = Some(parent);
        let mut cursor = pending.fresh.len();
        pending.fresh.push(root);
        while let Some(&slot) = pending.fresh.get(cursor) {
            let node = live(tree, self.nodes.get(slot).id);
            self.refresh_props(slot, node, true, pending);
            self.seed_input(tree, slot);
            self.queue_growth(slot, pending);
            match self.nodes.get(slot).content {
                Content::Paragraph(_) => self.queue_paragraph(slot, pending),
                Content::View | Content::Image(_) => {
                    if props(node).is_none_or(|props| props.list.is_none()) {
                        for child in node.children() {
                            let child_slot = if let Some(existing) = self.nodes.slot(child.id()) {
                                existing
                            } else {
                                let role = crate::retained::role(child).unwrap_or_else(|| {
                                    unreachable!("View children have layout roles")
                                });
                                let fresh = self.create(child, role);
                                pending.fresh.push(fresh);
                                fresh
                            };
                            self.nodes.get_mut(child_slot).parent = Some(slot);
                        }
                    }
                    self.queue_resync(slot, pending);
                }
                Content::Input(_) => {}
                Content::Root => unreachable!("rows are never roots"),
            }
            cursor += 1;
        }
        root
    }
}
