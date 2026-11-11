//! Fixed-extent row order and visibility, and keyed anchoring across commits.
//! Geometry never walks omitted rows.
use super::layout::{self, TextLeaf};
use super::list_anchor::{self as anchor, Change, Configuration, Mode, Position};
use super::nodes::{Content, Slot};
use super::scroll::LogicalAxes;
use super::{Pending, Renderer, Role, live, props};
use gpui::Window;
use std::collections::HashSet;
use tansy_core::{ListAxis, MAX_MAGNITUDE, NodeId, NodeRef, Tree};

pub(super) use super::list_index::RowIndex;

impl Renderer {
    pub(super) fn initialize_list_indices(&mut self, tree: &Tree) {
        for node in tree.nodes() {
            if props(node).is_some_and(|props| props.list.is_some()) {
                self.lists.insert(node.id());
                self.rebuild_list_index(node);
            }
        }
    }

    fn rebuild_list_index(&mut self, node: NodeRef<'_>) {
        self.counters.list_rebuilds += 1;
        let extent = list_extent(node);
        let index = RowIndex::build_extents(node.children().map(|child| {
            self.counters.child_reads += 1;
            (
                child.id(),
                !props(child).is_some_and(|props| props.hidden),
                extent,
            )
        }));
        self.list_indices.insert(node.id(), index);
    }

    pub(super) fn is_list(&self, slot: Slot) -> bool {
        !self.lists.is_empty() && self.lists.contains(&self.nodes.get(slot).id)
    }

    pub(super) fn prepare_lists(
        &mut self,
        tree: &Tree,
        changes: &tansy_core::ChangeSet,
        live_changes: &[(&tansy_core::NodeChange, NodeRef<'_>)],
        pending: &mut Pending,
    ) {
        for &(change, node) in live_changes {
            if change.created || change.list {
                if props(node).is_some_and(|props| props.list.is_some()) {
                    self.lists.insert(change.id);
                    if !change.created
                        && let Some(slot) = self.nodes.slot(change.id)
                    {
                        self.release_former_children(tree, slot, node);
                    }
                } else if change.list {
                    self.lists.remove(&change.id);
                    self.list_indices.remove(&change.id);
                    self.list_presented.remove(&change.id);
                    self.list_restores.remove(&change.id);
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
            self.lists.remove(id);
            self.list_indices.remove(id);
            self.list_presented.remove(id);
            self.list_restores.remove(id);
        }
        if self.lists.is_empty() {
            self.queue_list_mode_growth(live_changes, pending);
            return;
        }
        for &(change, node) in live_changes {
            if !self.lists.contains(&change.id) {
                continue;
            }
            // One rebuild per list per commit, from its final children: the core
            // change set names each node once, however many sibling ops it took.
            // Every row stores `item_extent`, so only a list patch that changes it
            // rebuilds; an axis or overscan patch keeps the index.
            let rebuild = change.created
                || change.children
                || self.list_indices.get(&change.id).is_none_or(|index| {
                    change.list && indexed_extent(index) != Some(list_extent(node).to_bits())
                });
            if !change.created && (rebuild || change.list || change.style) {
                // Only a child-list change can drop the anchor row from membership.
                let kind = if change.children {
                    Change::Structural
                } else {
                    Change::GeometryOnly
                };
                self.begin_restore(change.id, kind, rebuild);
            }
            if rebuild {
                self.rebuild_list_index(node);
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
        live_changes: &[(&tansy_core::NodeChange, NodeRef<'_>)],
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

    pub(super) fn update_list_visibility(&mut self, tree: &Tree, changes: &tansy_core::ChangeSet) {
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

    /// Applies one row's visibility edit in O(log n), capturing the list's anchor
    /// first. The live index keeps the presented order and extents, so an undo log
    /// replaces a copy, except when the edit hides the anchor row itself: its
    /// fallback needs presented starts, so the presented index is copied once, in
    /// O(n). Amortized over the log, any other edit costs O(log n).
    fn record_visibility(&mut self, list: NodeId, row: NodeId, visible: bool) {
        let index = self
            .list_indices
            .get(&list)
            .unwrap_or_else(|| unreachable!("list index"));
        let (previous, _) = index
            .row_info(row)
            .unwrap_or_else(|| unreachable!("a list's core children are indexed"));
        // A rebuild earlier in this commit already read the final visibility.
        if previous == visible {
            return;
        }
        self.begin_restore(list, Change::GeometryOnly, false);
        let index = self
            .list_indices
            .get_mut(&list)
            .unwrap_or_else(|| unreachable!("list index"));
        // A list never laid out has no restore, and a snapshot needs no undo log.
        if let Some(restore) = self.list_restores.get_mut(&list)
            && let PresentedRows::Edited(edits) = &mut restore.old
        {
            // A hidden list can take edits for many commits; past one per row a copy
            // is cheaper than the log, which keeps it bounded by the row count.
            if (!visible && anchor_row(restore.position) == Some(row))
                || edits.len() >= index.row_count()
            {
                let mut presented = index.clone();
                undo(&mut presented, edits);
                restore.old = PresentedRows::Snapshot(presented);
            } else {
                edits.push(VisibilityEdit { row, previous });
            }
        }
        index.set_visible(row, visible);
    }

    /// Captures list `id`'s anchor before a commit changes its rows or geometry, unless
    /// an earlier commit since its last layout already did: that capture still names
    /// what the user sees. `rebuild` means the caller replaces the index next, so the
    /// presented one is moved out rather than copied. Lists never laid out show
    /// nothing to keep.
    fn begin_restore(&mut self, id: NodeId, change: Change, rebuild: bool) {
        let Some(&presented) = self.list_presented.get(&id) else {
            return;
        };
        if let Some(restore) = self.list_restores.get_mut(&id) {
            if matches!(change, Change::Structural) {
                restore.change = Change::Structural;
            }
            if rebuild && let PresentedRows::Edited(edits) = &mut restore.old {
                let mut index = self
                    .list_indices
                    .remove(&id)
                    .unwrap_or_else(|| unreachable!("presented lists are indexed"));
                undo(&mut index, edits);
                restore.old = PresentedRows::Snapshot(index);
            }
            return;
        }
        let offset = main_axis(self.list_offset(id), presented.configuration.axis);
        let index = self
            .list_indices
            .get(&id)
            .unwrap_or_else(|| unreachable!("presented lists are indexed"));
        let position = Position::capture(index, presented.geometry, offset);
        let old = if rebuild {
            PresentedRows::Snapshot(
                self.list_indices
                    .remove(&id)
                    .unwrap_or_else(|| unreachable!("presented lists are indexed")),
            )
        } else {
            PresentedRows::Edited(Vec::new())
        };
        self.list_restores.insert(
            id,
            Restore {
                position,
                captured_offset: offset,
                presented,
                old,
                change,
            },
        );
    }

    /// Logical offset of list `id`, whether its state is realized or dormant.
    fn list_offset(&self, id: NodeId) -> LogicalAxes {
        self.nodes
            .slot(id)
            .and_then(|slot| self.nodes.get(slot).scroll.as_deref())
            .or_else(|| self.dormant_scroll.get(&id).map(Box::as_ref))
            .map_or(LogicalAxes::ZERO, |scroll| scroll.logical_offset())
    }

    /// Final offset of a pending restore against `current` geometry, before clamping
    /// to the list's own content length. An axis change starts at zero; an offset that
    /// moved since capture is a user scroll of the presented rows, so it is recaptured.
    /// A list whose chosen offset is zero stays at zero.
    fn restored_offset(
        &self,
        id: NodeId,
        restore: &Restore,
        current: Presented,
        offset: f64,
    ) -> f64 {
        let live = self
            .list_indices
            .get(&id)
            .unwrap_or_else(|| unreachable!("restored lists are indexed"));
        if let Some(reset) = anchor::reset(
            Some(restore.presented.configuration),
            Some(current.configuration),
            live,
            current.geometry,
        ) {
            return reset.offset;
        }
        let scrolled = offset.to_bits() != restore.captured_offset.to_bits();
        // At the start, stay at the start: rows inserted at the top become visible,
        // as CSS `overflow-anchor` behaves at the scroll origin. The restore is still
        // kept, because a user scroll after the commit chooses a row anchor.
        let chosen = if scrolled {
            offset
        } else {
            restore.captured_offset
        };
        if chosen == 0.0 {
            return 0.0;
        }
        let materialized;
        let old =
            match &restore.old {
                PresentedRows::Snapshot(index) => index,
                PresentedRows::Edited(edits) if scrolled && !edits.is_empty() => {
                    let mut presented = live.clone();
                    undo(&mut presented, edits);
                    materialized = presented;
                    &materialized
                }
                // Visibility edits keep every row's extent, and none hid the anchor
                // row: a surviving anchor's only old-index query, its extent, agrees.
                PresentedRows::Edited(_) => {
                    debug_assert!(anchor_row(restore.position).is_none_or(|row| {
                        live.row_info(row).is_some_and(|(visible, _)| visible)
                    }));
                    live
                }
            };
        let position = if scrolled {
            Position::capture(old, restore.presented.geometry, offset)
        } else {
            restore.position
        };
        position
            .restore(
                old,
                restore.presented.geometry,
                live,
                current.geometry,
                restore.change,
            )
            .offset
    }

    /// A missing row root is a deliberate boundary of the derived forest.
    pub(super) fn active_role(&self, node: NodeRef<'_>) -> Option<Role> {
        if self.lists.is_empty() {
            return super::role(node);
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
        super::role(node)
    }

    /// Retires the derived state of `root` and of every derived node below it, keeping
    /// nonzero scroll offsets dormant for re-entry. A nested list costs its realized
    /// window, never its row count.
    pub(super) fn release_row(&mut self, tree: &Tree, root: Slot) {
        let mut slots = Vec::new();
        let mut stack = vec![self.nodes.get(root).id];
        let mut seen = HashSet::new();
        while let Some(id) = stack.pop() {
            if !seen.insert(id) {
                continue;
            }
            if let Some(slot) = self.nodes.slot(id) {
                slots.push(slot);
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

    pub(super) fn realize_row(&mut self, tree: &Tree, id: NodeId, parent: Slot) -> Slot {
        let mut pending = Pending::default();
        let root = self.queue_realize_row(tree, id, parent, &mut pending);
        self.finish(tree, pending, &[]);
        root
    }

    // Attachment contributes to its caller's worklist; it must never re-enter finish.
    pub(super) fn queue_realize_row(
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
        let role =
            super::role(live(tree, id)).unwrap_or_else(|| unreachable!("rows have layout roles"));
        let root = self.create(live(tree, id), role);
        self.nodes.get_mut(root).parent = Some(parent);
        let mut cursor = pending.fresh.len();
        pending.fresh.push(root);
        while let Some(&slot) = pending.fresh.get(cursor) {
            let node = live(tree, self.nodes.get(slot).id);
            self.refresh_props(slot, node, true, pending);
            self.queue_growth(slot, pending);
            match self.nodes.get(slot).content {
                Content::Paragraph(_) => self.queue_paragraph(slot, pending),
                Content::View | Content::Image(_) => {
                    if props(node).is_none_or(|props| props.list.is_none()) {
                        for child in node.children() {
                            let child_slot = if let Some(existing) = self.nodes.slot(child.id()) {
                                existing
                            } else {
                                let role = super::role(child).unwrap_or_else(|| {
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

    /// Clamps every shown list's offset, applies a pending focus reveal by index
    /// arithmetic, and realizes and lays out exactly its window; hidden or detached
    /// lists release theirs. Lists inside newly realized rows are laid out in the same
    /// call. Work follows the realized windows, not the row counts.
    pub(super) fn layout_lists(&mut self, tree: &Tree, scale: f32, window: &Window) {
        let lists = self
            .scrollers
            .iter()
            .copied()
            .filter(|&slot| self.is_list(slot))
            .collect();
        self.layout_list_set(tree, lists, scale, window);
    }

    /// Lays out `lists` as `layout_lists` does, plus any list realized inside their rows.
    pub(super) fn layout_list_set(
        &mut self,
        tree: &Tree,
        mut lists: Vec<Slot>,
        scale: f32,
        window: &Window,
    ) {
        let mut visited = HashSet::new();
        while !lists.is_empty() {
            // Outer lists must realize and lay out rows before nested viewports are known.
            lists.sort_by_cached_key(|&slot| {
                std::iter::successors(Some(live(tree, self.nodes.get(slot).id)), |node| {
                    node.parent()
                })
                .count()
            });
            let tickets: Vec<_> = lists
                .drain(..)
                .map(|slot| self.nodes.ticket(slot))
                .collect();
            for ticket in tickets {
                // An outer list laid out earlier in this pass may have released it.
                let Some(slot) = self.nodes.redeem(ticket) else {
                    continue;
                };
                if !visited.insert(self.nodes.get(slot).id) {
                    continue;
                }
                if self.shown(tree, self.nodes.get(slot).id) {
                    self.layout_list(tree, slot, scale, window);
                } else {
                    // Explicit overscan must not realize rows of a hidden or detached list.
                    for row in std::mem::take(&mut self.nodes.get_mut(slot).children) {
                        self.release_row(tree, row);
                    }
                }
            }
            // Only rows realized above can hold lists not yet laid out in this call.
            lists = self
                .scrollers
                .iter()
                .copied()
                .filter(|&slot| self.is_list(slot) && !visited.contains(&self.nodes.get(slot).id))
                .collect();
        }
    }

    /// Main-axis geometry of list `slot` from its laid-out box and current index, in
    /// logical points except where `ListGeometry` says otherwise.
    fn list_geometry(&self, tree: &Tree, slot: Slot, scale: f32) -> ListGeometry {
        let state = self.nodes.get(slot);
        let list_props = props(live(tree, state.id)).unwrap_or_else(|| unreachable!("list props"));
        let config = list_props
            .list
            .as_deref()
            .unwrap_or_else(|| unreachable!("list state has configuration"));
        let horizontal = config.axis == ListAxis::Horizontal;
        let placement = self.placement(slot);
        let padding = self.layout.padding(state.layout);
        let border = self.layout.border(state.layout);
        let viewport = (if horizontal {
            placement.width - border.left - border.right
        } else {
            placement.height - border.top - border.bottom
        })
        .max(0.0)
            / scale;
        let start = if horizontal {
            padding.left
        } else {
            padding.top
        } / scale;
        let end = if horizontal {
            padding.right
        } else {
            padding.bottom
        } / scale;
        let style = super::overlay::effective(list_props, self.activity(state.id, list_props));
        let gap = style.gap.map_or(0.0, tansy_core::NonNegative::get);
        let axis = config.axis;
        let extent = config.item_extent.get();
        let stride = extent + gap;
        let index = self
            .list_indices
            .get(&self.nodes.get(slot).id)
            .unwrap_or_else(|| unreachable!("list index"));
        let count = index.len();
        let length = ((f64::from(start) + f64::from(end))
            + count_points(count) * extent
            + count_points(count.saturating_sub(1)) * gap)
            .min(MAX_MAGNITUDE);
        let overscan = config
            .overscan
            .map_or(f64::from(viewport), tansy_core::Overscan::get);
        ListGeometry {
            axis,
            horizontal,
            placement,
            padding,
            border,
            viewport,
            start,
            end,
            gap,
            extent,
            stride,
            count,
            length,
            overscan,
        }
    }

    /// Whether some list on the path from `target` to the root cannot lay out the row
    /// that holds `target`, so that a focus reveal must leave `target` without layout:
    /// the row starts beyond the content cap, the viewport is empty, or float
    /// precision collapses the viewport or a subnormal row extent to nothing.
    pub(super) fn focus_unreachable(&self, tree: &Tree, target: NodeId) -> bool {
        let mut child = live(tree, target);
        while let Some(parent) = child.parent() {
            if let Some(slot) = self.nodes.slot(parent.id())
                && let Some(index) = self.list_indices.get(&parent.id())
            {
                let geometry = self.list_geometry(tree, slot, self.scale.unwrap_or(1.0));
                let position = f64::from(geometry.start)
                    + count_points(index.rank(child.id())) * geometry.stride;
                let scroll = self
                    .nodes
                    .get(slot)
                    .scroll
                    .as_deref()
                    .copied()
                    .unwrap_or_else(|| unreachable!("lists scroll"));
                let offset = if geometry.horizontal {
                    scroll.logical_offset().x
                } else {
                    scroll.logical_offset().y
                };
                // Subnormal extents can still disappear in f64 range selection or
                // narrow to zero even though large f32 prefix cancellation is gone.
                if position >= geometry.length
                    || geometry.viewport <= 0.0
                    || offset + f64::from(geometry.viewport) <= offset
                    || position + geometry.extent <= position
                    || crate::style::number(geometry.extent) == 0.0
                {
                    return true;
                }
            }
            child = parent;
        }
        false
    }

    /// Precise logical start and axis for a direct row crossing a list boundary.
    pub(super) fn logical_row_start(&self, tree: &Tree, list: Slot, row: Slot) -> (bool, f64) {
        let geometry = self.list_geometry(tree, list, self.scale.unwrap_or(1.0));
        let index = self
            .list_indices
            .get(&self.nodes.get(list).id)
            .unwrap_or_else(|| unreachable!("list index"));
        (
            geometry.horizontal,
            f64::from(geometry.start)
                + count_points(index.rank(self.nodes.get(row).id)) * geometry.stride,
        )
    }

    /// Scrolls list `slot` by index arithmetic so the row holding the pending focus
    /// reveal target is in view, with the rule `reveal_focus` applies to laid-out
    /// boxes: a row that starts before the viewport or is longer than it is aligned
    /// to its start, a row that ends after it to its end. Rows already in view and
    /// targets outside this list leave the offset unchanged.
    fn reveal_list_row(&mut self, tree: &Tree, slot: Slot, geometry: ListGeometry) {
        let ListGeometry {
            horizontal,
            start,
            stride,
            extent,
            viewport,
            ..
        } = geometry;
        if let Some(target) = self.focus.reveal {
            let mut child = live(tree, target);
            while let Some(parent) = child.parent() {
                if parent.id() == self.nodes.get(slot).id {
                    let index = self
                        .list_indices
                        .get(&self.nodes.get(slot).id)
                        .unwrap_or_else(|| unreachable!("list index"));
                    let position = f64::from(start) + count_points(index.rank(child.id())) * stride;
                    let scroll = self
                        .nodes
                        .get_mut(slot)
                        .scroll
                        .as_mut()
                        .unwrap_or_else(|| unreachable!("lists scroll"));
                    let current = if horizontal {
                        scroll.logical_offset().x
                    } else {
                        scroll.logical_offset().y
                    };
                    let start = position;
                    let end = position + extent;
                    let desired = if start < current || end - start > f64::from(viewport) {
                        start
                    } else if end > current + f64::from(viewport) {
                        end - f64::from(viewport)
                    } else {
                        current
                    };
                    let mut delta = if horizontal {
                        LogicalAxes {
                            x: current - desired,
                            y: 0.0,
                        }
                    } else {
                        LogicalAxes {
                            x: 0.0,
                            y: current - desired,
                        }
                    };
                    scroll.consume(&mut delta);
                    break;
                }
                child = parent;
            }
        }
    }

    /// Clamps list `slot`'s offset, applies a pending reveal into it, then releases
    /// the rows that left its window and realizes and lays out the rows inside it, in
    /// order. The list's own paint-order cache is invalidated, since its child list
    /// and row positions may change.
    fn layout_list(&mut self, tree: &Tree, slot: Slot, scale: f32, window: &Window) {
        self.nodes.get_mut(slot).order = None;
        let geometry = self.list_geometry(tree, slot, scale);
        let ListGeometry {
            axis,
            horizontal,
            viewport,
            start,
            end,
            gap,
            extent,
            stride,
            count,
            length,
            overscan,
            ..
        } = geometry;
        let id = self.nodes.get(slot).id;
        let presented = Presented {
            geometry: anchor::Geometry {
                gap,
                padding_start: f64::from(start),
                padding_end: f64::from(end),
                viewport: f64::from(viewport),
            },
            configuration: Configuration {
                axis,
                mode: Mode::Fixed,
            },
        };
        // Restore before clamping, so the old maximum never limits the anchored offset.
        let current = main_axis(self.list_offset(id), axis);
        let anchored = self
            .list_restores
            .remove(&id)
            .map(|restore| self.restored_offset(id, &restore, presented, current));
        let scroll = self
            .nodes
            .get_mut(slot)
            .scroll
            .as_mut()
            .unwrap_or_else(|| unreachable!("lists scroll"));
        let max = (length - f64::from(viewport)).max(0.0);
        scroll.clamp_logical(along(axis, max));
        if let Some(anchored) = anchored {
            scroll.place_logical(along(axis, anchored));
        }
        self.list_presented.insert(id, presented);
        self.reveal_list_row(tree, slot, geometry);
        let scroll = self
            .nodes
            .get(slot)
            .scroll
            .as_deref()
            .copied()
            .unwrap_or_else(|| unreachable!("lists scroll"));
        let offset = if horizontal {
            scroll.logical_offset().x
        } else {
            scroll.logical_offset().y
        };
        let lower = (offset - overscan - f64::from(start) - extent) / stride;
        let upper = ((offset + f64::from(viewport)) + overscan - f64::from(start)) / stride;
        let first = (lower.floor().max(-1.0) + 1.0).min(count_points(count));
        let last = upper.ceil().max(0.0).min(count_points(count));
        let index = self
            .list_indices
            .get(&self.nodes.get(slot).id)
            .unwrap_or_else(|| unreachable!("list index"));
        let mut desired = Vec::new();
        // Finite nonnegative ranks are bounded by the number of core children.
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        for (rank_offset, id) in index
            .range(
                first as usize,
                (last as usize).saturating_sub(first as usize),
            )
            .enumerate()
        {
            let position = f64::from(start) + (first + count_points(rank_offset)) * stride;
            if position >= length {
                break;
            }
            desired.push((
                id,
                crate::style::number((position - offset) * f64::from(scale)),
            ));
        }
        let wanted: HashSet<NodeId> = desired.iter().map(|&(id, _)| id).collect();
        let previous = std::mem::take(&mut self.nodes.get_mut(slot).children);
        // Rows are independent Taffy roots: the list has no attached children to
        // detach here. Writing its empty child list would dirty ordinary ancestors.
        for row in previous {
            if !wanted.contains(&self.nodes.get(row).id) {
                self.release_row(tree, row);
            }
        }
        for (id, position) in desired {
            let row = self.realize_row(tree, id, slot);
            self.convert_styles(tree, scale);
            self.layout_row(tree, row, position, geometry, window);
            self.nodes.get_mut(slot).children.push(row);
        }
    }

    /// Lays out `row` at origin zero with the declared extent and list cross size.
    /// `position` is its viewport-relative main-axis placement in device pixels. The row's
    /// island is recomputed only when Taffy has it dirty, and only then are the paint
    /// order caches inside it invalidated.
    fn layout_row(
        &mut self,
        tree: &Tree,
        row: Slot,
        position: f32,
        geometry: ListGeometry,
        window: &Window,
    ) {
        self.counters.list_rows += 1;
        let scale = window.scale_factor();
        let ListGeometry {
            horizontal,
            placement,
            padding,
            border,
            extent,
            ..
        } = geometry;
        let id = self.nodes.get(row).id;
        let row_state = self.nodes.get(row);
        let row_props = props(live(tree, id)).unwrap_or_else(|| unreachable!("row props"));
        let effective = super::overlay::effective(row_props, self.activity(id, row_props));
        let mut row_style = layout::container_style(
            &effective,
            layout::overflow(row_state.clips, super::scroll_axes(row_props)),
            row_state.growth,
            scale,
        );
        let margins = effective.margin;
        let (before, after) = margins.map_or((0.0, 0.0), |margin| {
            if horizontal {
                (margin.top.get(), margin.bottom.get())
            } else {
                (margin.left.get(), margin.right.get())
            }
        });
        let cross = if horizontal {
            placement.height - padding.top - padding.bottom - border.top - border.bottom
        } else {
            placement.width - padding.left - padding.right - border.left - border.right
        };
        let cross = (cross - crate::style::number(before + after) * scale).max(0.0);
        let main = crate::style::number(extent) * scale;
        let (width, height) = if horizontal {
            (main, cross)
        } else {
            (cross, main)
        };
        row_style.size = taffy::Size {
            width: taffy::Dimension::length(width),
            height: taffy::Dimension::length(height),
        };
        row_style.min_size = taffy::Size {
            width: taffy::LengthPercentageAuto::length(width),
            height: taffy::LengthPercentageAuto::length(height),
        };
        row_style.max_size = row_style.min_size;
        row_style.margin = taffy::Rect::zero();
        let cross_start = crate::style::number(before) * scale;
        // Placement is independent of the island's style so wheel input preserves
        // Taffy's cached layout even at large logical prefixes.
        row_style.position = taffy::Position::Relative;
        row_style.inset = taffy::Rect::auto();
        let local = layout::Placement {
            x: border.left
                + if horizontal {
                    position
                } else {
                    padding.left + cross_start
                },
            y: border.top
                + if horizontal {
                    padding.top + cross_start
                } else {
                    position
                },
            width,
            height,
        };
        let node = row_state.layout;
        self.layout.set_style(node, row_style);
        // The row's style fixes its available size, so a clean root's cached layout is
        // already the result: a new style, child list or text measure dirties it.
        if self.layout.dirty(node) {
            self.counters.layout_writes += 1;
            self.layout
                .compute_island(node, width, height, |TextLeaf(owner), known, available| {
                    self.nodes.get_mut(owner).measure(
                        known,
                        available,
                        scale,
                        window.text_system(),
                        &mut self.counters,
                    )
                });
            self.invalidate_island_order(row);
        }
        self.layout.force_row_bounds(node, local);
    }

    /// Drops the paint-order caches of `row` and its realized descendants. They are
    /// keyed by the outer layout generation, which an island recompute leaves alone.
    /// Nested lists are islands of their own and invalidate their rows themselves.
    fn invalidate_island_order(&mut self, row: Slot) {
        let mut stack = vec![row];
        while let Some(slot) = stack.pop() {
            let state = self.nodes.get_mut(slot);
            state.order = None;
            if !self.is_list(slot) {
                stack.extend_from_slice(&self.nodes.get(slot).children);
            }
        }
    }
}

#[derive(Clone, Copy)]
struct ListGeometry {
    axis: ListAxis,
    horizontal: bool,
    placement: layout::Placement,
    padding: taffy::Rect<f32>,
    border: taffy::Rect<f32>,
    viewport: f32,
    start: f32,
    end: f32,
    gap: f64,
    extent: f64,
    stride: f64,
    count: usize,
    length: f64,
    overscan: f64,
}

/// Declared `item_extent` of list `node`.
fn list_extent(node: NodeRef<'_>) -> f64 {
    props(node)
        .and_then(|props| props.list.as_deref())
        .unwrap_or_else(|| unreachable!("indexed nodes are lists"))
        .item_extent
        .get()
}

/// Bits of the extent a fixed list's index was built with, or None for no rows.
/// `rebuild_list_index` is the only writer of fixed lists' extents and gives every
/// row the same one, so the first row speaks for all of them.
fn indexed_extent(index: &RowIndex) -> Option<u64> {
    let first = index.identities().next()?;
    let (_, extent) = index
        .row_info(first)
        .unwrap_or_else(|| unreachable!("indexed identities have rows"));
    Some(extent.to_bits())
}

fn count_points(count: usize) -> f64 {
    f64::from(u32::try_from(count).unwrap_or_else(|_| unreachable!("core node budget fits u32")))
}

/// What a list showed at its latest layout, in logical points along its axis.
#[derive(Clone, Copy)]
pub(super) struct Presented {
    geometry: anchor::Geometry,
    configuration: Configuration,
}

/// An anchor captured by the first commit since a list's latest layout that changes
/// its rows or geometry. Later commits before that layout only widen `change`.
pub(super) struct Restore {
    position: Position,
    /// Offset at capture. A different offset at restore is a user scroll of the
    /// presented rows after the commit, which then chooses the anchor instead.
    captured_offset: f64,
    presented: Presented,
    old: PresentedRows,
    change: Change,
}

impl Restore {
    /// Undo log length; zero once the presented index is a snapshot.
    #[cfg(test)]
    pub(super) fn visibility_edits(&self) -> usize {
        match &self.old {
            PresentedRows::Snapshot(_) => 0,
            PresentedRows::Edited(edits) => edits.len(),
        }
    }
}

/// The presented row index, kept until the restore that needs it.
enum PresentedRows {
    /// Moved out by a rebuild; the live index replaced it.
    Snapshot(RowIndex),
    /// The live index, after these visibility edits, oldest first, none of which hid
    /// the anchor row. Undoing them in reverse recovers the presented index. Never
    /// longer than the list's row count.
    Edited(Vec<VisibilityEdit>),
}

struct VisibilityEdit {
    row: NodeId,
    previous: bool,
}

fn undo(index: &mut RowIndex, edits: &[VisibilityEdit]) {
    for edit in edits.iter().rev() {
        index.set_visible(edit.row, edit.previous);
    }
}

fn anchor_row(position: Position) -> Option<NodeId> {
    match position {
        Position::Row(anchor) => Some(anchor.key.0),
        Position::Absolute(_) => None,
    }
}

fn main_axis(offset: LogicalAxes, axis: ListAxis) -> f64 {
    match axis {
        ListAxis::Horizontal => offset.x,
        ListAxis::Vertical => offset.y,
    }
}

fn along(axis: ListAxis, points: f64) -> LogicalAxes {
    match axis {
        ListAxis::Horizontal => LogicalAxes { x: points, y: 0.0 },
        ListAxis::Vertical => LogicalAxes { x: 0.0, y: points },
    }
}
