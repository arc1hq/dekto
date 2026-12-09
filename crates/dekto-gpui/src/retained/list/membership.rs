//! Commit-time list membership: which nodes are lists, the per-commit preparation
//! of their indices, and realizing and releasing rows.

use super::geometry::ModeRows;
use super::{list_config, list_mode};
use crate::retained::list_anchor::Change;
use crate::retained::list_index::ExtentMode;
use crate::retained::list_logical::Splice;
use crate::retained::nodes::{Content, Slot};
use crate::retained::scroll::LogicalAxes;
use crate::retained::{Pending, Renderer, Role, live, props};
use dekto_core::{NodeId, NodeMap, NodeRef, NodeSet, Tree};
use std::collections::HashSet;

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
        self.prepare_list_membership(tree, changes, live_changes);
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
        // Detach each old parent once before releasing any moved islands. This also
        // handles moving an ordinary subtree into an omitted row.
        let mut moving = Vec::new();
        let mut parents = HashSet::new();
        let mut moved_slots = HashSet::new();
        for &(change, node) in live_changes {
            if change.parent
                && let Some(slot) = self.nodes.slot(change.id)
                && let Some(parent) = self.nodes.get(slot).parent
                && node.parent().map(NodeRef::id) != Some(self.nodes.get(parent).id)
                && (self.is_list(parent) || self.active_role(node).is_none())
            {
                moving.push(change.id);
                parents.insert(parent);
                moved_slots.insert(slot);
            }
        }
        for parent in parents {
            self.layout.set_children(self.nodes.get(parent).layout, &[]);
            self.nodes
                .get_mut(parent)
                .children
                .retain(|child| !moved_slots.contains(child));
        }
        for id in moving {
            // An ancestor evicted earlier in this loop may already have released it.
            if let Some(slot) = self.nodes.slot(id) {
                self.release_row(tree, slot);
            }
        }
        self.queue_list_mode_growth(live_changes, pending);
    }

    fn prepare_list_membership(
        &mut self,
        tree: &Tree,
        changes: &dekto_core::ChangeSet,
        live_changes: &[(&dekto_core::NodeChange, NodeRef<'_>)],
    ) {
        for &(change, node) in live_changes {
            if change.created || change.list {
                if props(node).is_some_and(|props| props.list.is_some()) {
                    self.lists.declared.insert(change.id);
                    if !change.created
                        && let Some(slot) = self.nodes.slot(change.id)
                    {
                        self.release_former_children(tree, slot, node);
                    }
                } else if change.list {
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
        }
        for id in &changes.destroyed {
            self.lists.forget(*id);
            self.list_indices.remove(*id);
        }
        // After membership, so a request's list and a removed config are both known.
        self.prepare_list_scrolls(tree, changes);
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
        let retired: NodeSet = changes.retired_channels.iter().copied().collect();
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
                if change.list && retired.contains(&change.id) {
                    self.lists.windowed.remove(&change.id);
                }
                self.update_windowed(tree, node, splices);
                updated.insert(change.id);
            }
        }
        for id in hidden_parents.difference(&updated) {
            self.update_windowed(tree, live(tree, *id), &[]);
        }
    }

    /// A View that becomes a list drops the derived state of every former child,
    /// including hidden children that own slots but are absent from the stored
    /// child list. The list's window realizes rows afresh; without this, hidden
    /// children would keep slots no list window or release walk can reach.
    /// Linear in the children of the switched View, once per mode switch.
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
            debug_assert!(self.nodes.occupied(row));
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
                // Stored children include nodes destroyed or moved by this commit.
                let state = self.nodes.get(slot);
                stack.extend(state.children.iter().map(|&child| self.nodes.get(child).id));
                // A View's hidden and newly moved-in children own derived state that
                // its stored children omit. A list's rows have derived state only in
                // its stored window, and paragraph children never have any.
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
        if props(node).is_some_and(|props| props.list.is_some())
            && !self.list_indices.contains_key(&node.id())
        {
            self.lists.declared.insert(node.id());
            self.rebuild_list_index(node, false);
            self.update_windowed(tree, node, &[]);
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
