//! Fixed-extent row order and visibility. Geometry never walks omitted rows.
use super::layout::{self, TextLeaf};
use super::nodes::{Content, Slot};
use super::scroll::Axes;
use super::{Pending, Renderer, Role, live, props};
use gpui::Window;
use std::collections::{BTreeSet, HashMap, HashSet};
use tansy_core::{ListAxis, MAX_MAGNITUDE, NodeId, NodeRef, Tree};

/// Order and visibility of one list's rows, in core child order. Answers rank and
/// select queries in time logarithmic in the row count, and toggles one row's
/// visibility without enumerating its siblings.
///
/// Row identity and Fenwick counts share one order; positions always index `rows`.
#[derive(Default)]
pub(super) struct RowIndex {
    rows: Vec<NodeId>,
    positions: HashMap<NodeId, usize>,
    visible: Vec<bool>,
    counts: Vec<usize>,
    ordered: BTreeSet<usize>,
}

impl RowIndex {
    /// Indexes `rows` (identity, visible) in the given order, in linear time. Each
    /// identity appears at most once, as core child lists guarantee.
    pub(super) fn build(rows: impl Iterator<Item = (NodeId, bool)>) -> Self {
        let mut index = Self::default();
        for (id, visible) in rows {
            let previous = index.positions.insert(id, index.rows.len());
            debug_assert!(previous.is_none(), "core child identities are unique");
            index.rows.push(id);
            index.visible.push(visible);
            index.counts.push(usize::from(visible));
        }
        index.ordered = index
            .visible
            .iter()
            .enumerate()
            .filter(|(_, visible)| **visible)
            .map(|(position, _)| position)
            .collect();
        // Linear Fenwick construction, rather than one logarithmic update per row.
        for position in 0..index.rows.len() {
            let parent = position | (position + 1);
            if parent < index.rows.len() {
                let count = index.count(position);
                *index.count_mut(parent) += count;
            }
        }
        index
    }

    /// Makes indexed row `id` count, or stop counting, towards ranks and length. A
    /// repeated value is a no-op; any change costs time logarithmic in the row count.
    pub(super) fn set_visible(&mut self, id: NodeId, visible: bool) {
        let Some(&position) = self.positions.get(&id) else {
            unreachable!("visibility updates name indexed rows");
        };
        let previous = self.visible_mut(position);
        if *previous == visible {
            return;
        }
        *previous = visible;
        if visible {
            self.ordered.insert(position);
        } else {
            self.ordered.remove(&position);
        }
        let mut cursor = position;
        while cursor < self.rows.len() {
            if visible {
                *self.count_mut(cursor) += 1;
            } else {
                *self.count_mut(cursor) -= 1;
            }
            cursor |= cursor + 1;
        }
    }

    /// Up to `count` visible rows in order, starting at visible rank `first`.
    fn range(&self, first: usize, count: usize) -> impl Iterator<Item = NodeId> + '_ {
        let position = self
            .select(first)
            .and_then(|id| self.positions.get(&id).copied())
            .unwrap_or(self.rows.len());
        self.ordered.range(position..).take(count).map(|&position| {
            *self
                .rows
                .get(position)
                .unwrap_or_else(|| unreachable!("ordered positions index rows"))
        })
    }

    /// Visible rows before indexed row `id`, whether or not `id` itself is visible.
    pub(super) fn rank(&self, id: NodeId) -> usize {
        let Some(&position) = self.positions.get(&id) else {
            unreachable!("rank queries name indexed rows");
        };
        self.prefix(position)
    }

    /// Number of visible rows.
    pub(super) fn len(&self) -> usize {
        self.prefix(self.rows.len())
    }

    /// Visible rows among the first `end` indexed rows; `end` is at most the row count.
    pub(super) fn prefix(&self, end: usize) -> usize {
        debug_assert!(end <= self.rows.len());
        let mut cursor = end;
        let mut total = 0;
        while cursor > 0 {
            total += self.count(cursor - 1);
            cursor &= cursor - 1;
        }
        total
    }

    /// The visible row with exactly `rank` visible rows before it, or `None` when
    /// `rank` is at least `len()`.
    pub(super) fn select(&self, rank: usize) -> Option<NodeId> {
        let mut remaining = rank;
        let mut position = 0;
        let mut step = self
            .rows
            .len()
            .checked_next_power_of_two()
            .unwrap_or_else(|| unreachable!("core row budget fits the Fenwick search domain"));
        while step > 0 {
            let next = position + step;
            if next <= self.rows.len() && self.count(next - 1) <= remaining {
                remaining -= self.count(next - 1);
                position = next;
            }
            step >>= 1;
        }
        self.rows.get(position).copied()
    }

    // Private positions are built alongside counts and never escape this type.
    #[allow(clippy::indexing_slicing)]
    fn count(&self, position: usize) -> usize {
        debug_assert!(position < self.counts.len());
        self.counts[position]
    }

    // Same position invariant as `count`.
    #[allow(clippy::indexing_slicing)]
    fn count_mut(&mut self, position: usize) -> &mut usize {
        debug_assert!(position < self.counts.len());
        &mut self.counts[position]
    }

    // Visibility and counts are built together in exactly the same order.
    #[allow(clippy::indexing_slicing)]
    fn visible_mut(&mut self, position: usize) -> &mut bool {
        debug_assert!(position < self.visible.len());
        &mut self.visible[position]
    }
}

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
        let index = RowIndex::build(node.children().map(|child| {
            self.counters.child_reads += 1;
            (child.id(), !props(child).is_some_and(|props| props.hidden))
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
        }
        if self.lists.is_empty() {
            self.queue_list_mode_growth(live_changes, pending);
            return;
        }
        for &(change, node) in live_changes {
            if self.lists.contains(&change.id)
                && (change.created
                    || change.children
                    || !self.list_indices.contains_key(&change.id))
            {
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
                && let Some(index) = self.list_indices.get_mut(&parent.id())
            {
                index.set_visible(
                    change.id,
                    !props(live(tree, change.id)).is_some_and(|props| props.hidden),
                );
            }
        }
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
                if matches!(state.content, Content::View)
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
            if let Some(scroll) = state.scroll
                && scroll.offset() != Axes::ZERO
            {
                self.dormant_scroll.insert(state.id, scroll);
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
                Content::View => {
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
        let placement = self.layout.row_placement(state.layout);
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
            horizontal,
            placement,
            padding,
            border,
            viewport,
            start,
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
    /// precision collapses the viewport or the row to nothing at its position.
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
                    .unwrap_or_else(|| unreachable!("lists scroll"));
                let offset = if geometry.horizontal {
                    scroll.offset().x
                } else {
                    scroll.offset().y
                };
                // Near the 2^24 cap an f32 offset's spacing exceeds a small viewport,
                // so adding the viewport leaves the offset unchanged and the window
                // computed from it is empty. Likewise a tiny extent at a large
                // position rounds to the same f32 at both edges, so the row would
                // be laid out with no main-axis size.
                if position >= geometry.length
                    || geometry.viewport <= 0.0
                    || offset + geometry.viewport <= offset
                    || crate::style::number(position + geometry.extent)
                        <= crate::style::number(position)
                {
                    return true;
                }
            }
            child = parent;
        }
        false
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
                        scroll.offset().x
                    } else {
                        scroll.offset().y
                    };
                    let start = crate::style::number(position);
                    let end = crate::style::number(position + extent);
                    let desired = if start < current || end - start > viewport {
                        start
                    } else if end > current + viewport {
                        end - viewport
                    } else {
                        current
                    };
                    let mut delta = if horizontal {
                        Axes {
                            x: current - desired,
                            y: 0.0,
                        }
                    } else {
                        Axes {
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
            horizontal,
            viewport,
            start,
            extent,
            stride,
            count,
            length,
            overscan,
            ..
        } = geometry;
        let scroll = self
            .nodes
            .get_mut(slot)
            .scroll
            .as_mut()
            .unwrap_or_else(|| unreachable!("lists scroll"));
        let max = crate::style::number((length - f64::from(viewport)).max(0.0));
        scroll.clamp(if horizontal {
            Axes { x: max, y: 0.0 }
        } else {
            Axes { x: 0.0, y: max }
        });
        self.reveal_list_row(tree, slot, geometry);
        let scroll = self
            .nodes
            .get(slot)
            .scroll
            .unwrap_or_else(|| unreachable!("lists scroll"));
        let offset = if horizontal {
            scroll.offset().x
        } else {
            scroll.offset().y
        };
        let lower = (f64::from(offset) - overscan - f64::from(start) - extent) / stride;
        let upper = (f64::from(offset + viewport) + overscan - f64::from(start)) / stride;
        let first = (lower.floor().max(-1.0) + 1.0).min(count_points(count));
        let last = upper.ceil().max(0.0).min(count_points(count));
        let index = self
            .list_indices
            .get(&self.nodes.get(slot).id)
            .unwrap_or_else(|| unreachable!("list index"));
        let mut desired = Vec::new();
        // Finite nonnegative ranks are bounded by the number of core children.
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        for (offset, id) in index
            .range(
                first as usize,
                (last as usize).saturating_sub(first as usize),
            )
            .enumerate()
        {
            let position = f64::from(start) + (first + count_points(offset)) * stride;
            if position >= length {
                break;
            }
            desired.push((id, crate::style::number(position)));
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

    /// Lays out `row` as an independent Taffy root at `position` along the list's main
    /// axis, with exactly the declared extent and the list's cross size. The row's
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
        // Pinned Taffy applies a relative root's insets after laying out its subtree.
        // These index-computed offsets leave the ordinary placement read unchanged.
        row_style.position = taffy::Position::Relative;
        row_style.inset = taffy::Rect {
            left: taffy::LengthPercentageAuto::length(
                border.left
                    + if horizontal {
                        position * scale
                    } else {
                        padding.left + cross_start
                    },
            ),
            top: taffy::LengthPercentageAuto::length(
                border.top
                    + if horizontal {
                        padding.top + cross_start
                    } else {
                        position * scale
                    },
            ),
            right: taffy::LengthPercentageAuto::auto(),
            bottom: taffy::LengthPercentageAuto::auto(),
        };
        let node = row_state.layout;
        self.layout.set_style(node, row_style);
        // The row's style fixes its available size, so a clean root's cached layout is
        // already the result: a new style, child list or text measure dirties it.
        if self.layout.dirty(node) {
            self.layout
                .compute_island(node, width, height, |TextLeaf(owner), known, available| {
                    self.nodes
                        .get_mut(owner)
                        .paragraph_mut()
                        .unwrap_or_else(|| unreachable!("text owner"))
                        .measure(
                            known,
                            available,
                            scale,
                            window.text_system(),
                            &mut self.counters,
                        )
                });
            self.invalidate_island_order(row);
        }
        self.layout.force_row_bounds(node, width, height);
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
    horizontal: bool,
    placement: layout::Placement,
    padding: taffy::Rect<f32>,
    border: taffy::Rect<f32>,
    viewport: f32,
    start: f32,
    extent: f64,
    stride: f64,
    count: usize,
    length: f64,
    overscan: f64,
}

fn count_points(count: usize) -> f64 {
    f64::from(u32::try_from(count).unwrap_or_else(|_| unreachable!("core node budget fits u32")))
}
