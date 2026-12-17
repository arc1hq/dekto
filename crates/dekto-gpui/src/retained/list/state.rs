//! Storage of the renderer's list state: the row indices and the per-list maps that only
//! list code writes. The list algorithms live in the other `list` modules; this file only owns the
//! containers and the lookups whose invariants every caller shares.

#[cfg(any(test, feature = "test-support"))]
use super::MeasurementCounters;
use super::RowIndex;
use super::admission::{PlacementMemo, RowWorkBudget};
use super::emptied::Showing;
use super::restore::{Presented, Restore};
use super::windowed::Windowed;
use dekto_core::{NodeId, NodeMap, NodeSet};

/// An accepted `scroll_list` request that waits for its list's next layout.
#[derive(Clone, Copy)]
pub(in crate::retained) struct WaitingScroll {
    pub(in crate::retained) target: dekto_core::ScrollTarget,
    /// Whether a measured list goes on holding the target while its rows settle. A focus
    /// request for something in the list ends that, as it ends a hold that has begun: the
    /// hold would scroll the revealed target away again (CTL-1).
    pub(in crate::retained) holds: bool,
}

/// Row order and visibility of each declared list whose index has been built.
///
/// Invariant: commit preparation builds the index of every node that declares `list`
/// (`initialize_list_indices` at creation, `rebuild_list_index` in `prepare_lists` for
/// each created or re-declared list) and removes it only in `prepare_list_membership`,
/// in the same commit that drops the declaration or destroys the node. Between commits,
/// then, a list has an index exactly when it is declared, and every list that layout,
/// row work, scrolling, restores or accessibility reach is a declared list. `get` and
/// `get_mut` serve those callers; code that may hold a node that is not a list uses
/// `find`.
#[derive(Default)]
pub(in crate::retained) struct ListIndices(NodeMap<RowIndex>);

impl ListIndices {
    /// The index of declared list `id`.
    pub(in crate::retained) fn get(&self, id: NodeId) -> &RowIndex {
        self.0
            .get(&id)
            .unwrap_or_else(|| unreachable!("every declared list is indexed (`ListIndices`)"))
    }

    /// The index of declared list `id`, for an edit.
    pub(in crate::retained) fn get_mut(&mut self, id: NodeId) -> &mut RowIndex {
        self.0
            .get_mut(&id)
            .unwrap_or_else(|| unreachable!("every declared list is indexed (`ListIndices`)"))
    }

    /// The index of `id` when it is an indexed list; `None` for any other node.
    pub(in crate::retained) fn find(&self, id: NodeId) -> Option<&RowIndex> {
        self.0.get(&id)
    }

    /// The index of `id` for an edit when it is an indexed list; `None` for any other node.
    pub(in crate::retained) fn find_mut(&mut self, id: NodeId) -> Option<&mut RowIndex> {
        self.0.get_mut(&id)
    }

    /// Stores the index of list `id`, returning the one it replaces.
    pub(in crate::retained) fn insert(&mut self, id: NodeId, index: RowIndex) -> Option<RowIndex> {
        self.0.insert(id, index)
    }

    /// Drops the index of `id`, returning it if `id` was indexed.
    pub(in crate::retained) fn remove(&mut self, id: NodeId) -> Option<RowIndex> {
        self.0.remove(&id)
    }

    /// Every list and its index, for edits that visit all lists.
    pub(in crate::retained) fn iter_mut(
        &mut self,
    ) -> std::collections::hash_map::IterMut<'_, NodeId, RowIndex> {
        self.0.iter_mut()
    }
}

/// Read-only map view: `paint` borrows the indices as a plain `&NodeMap<RowIndex>`
/// (through this coercion) and looks up optional sticky placements for any node.
impl std::ops::Deref for ListIndices {
    type Target = NodeMap<RowIndex>;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

/// The renderer's list state that only list code writes, apart from the row indices
/// (`ListIndices`, which paint borrows by name) and `measurement` (see there). Each emptiness test below is one
/// container's `is_empty`, so ordinary paths pay what the loose fields cost.
#[derive(Default)]
pub(in crate::retained) struct Lists {
    /// Every live node whose props declare `list`, realized or not. Empty means no list
    /// work at all, which keeps list checks off the ordinary paths (`is_empty`).
    pub(in crate::retained) declared: NodeSet,
    /// Logical geometry and mounted binding for fixed windowed lists only.
    pub(in crate::retained) windowed: NodeMap<Windowed>,
    /// Declared mode, including estimated lists awaiting C7.
    pub(in crate::retained) windowed_configs: NodeSet,
    /// Main-axis geometry each list was last laid out with: what the user sees, and
    /// so what the next commit that changes the list's rows or geometry anchors to.
    pub(in crate::retained) presented: NodeMap<Presented>,
    /// Anchors captured by commits since the list's last layout, restored by its next
    /// layout against the final geometry of every such commit. Hidden lists keep theirs.
    pub(in crate::retained) restores: NodeMap<Restore>,
    /// What each measured list whose rows are all mounted last showed; a windowed list's is in
    /// its `Windowed`. One without an entry has shown nothing yet.
    pub(in crate::retained) showing: NodeMap<Showing>,
    /// Accepted `scroll_list` requests awaiting their list's next layout, latest per
    /// list. Empty unless a commit asked for one, so layout checks only `is_empty`.
    pub(in crate::retained) scrolls: NodeMap<WaitingScroll>,
    /// Lists in estimated mode; empty means no measurement bookkeeping runs at all.
    pub(in crate::retained) estimated: NodeSet,
    /// Row computation tokens and per-list admission of the current surface frame.
    pub(in crate::retained) row_work: RowWorkBudget,
    /// Priority of the rows the running `layout_list_set` phase computes.
    pub(in crate::retained) row_phase: u8,
    /// Placements one `layout_list_set` pass may skip; see `PlacementMemo`.
    pub(in crate::retained) placements: PlacementMemo,
    /// Measurement work counters for tests and benchmarks.
    #[cfg(any(test, feature = "test-support"))]
    pub(in crate::retained) measurement_work: MeasurementCounters,
    /// Identity and continuation of the estimated-row measurement frame.
    pub(in crate::retained) measurement: Measurement,
}

/// Estimated-row measurement bookkeeping across layouts. A layout runs under one
/// measurement `frame`: the surface frame, or the retried frame when paint-time
/// rehover asked to redo the layout it just ran, so a retry shares its prepaint's
/// identity and row budget. At most one continuation frame is requested per
/// measurement frame. Written by list layout and `Renderer::layout`, and also by
/// `rehover` (`request_retry`), `queue_image_extent` and `retire_resources`
/// (`resized_images`).
#[derive(Default)]
pub(in crate::retained) struct Measurement {
    /// Paint-time rehover shares the preceding prepaint's measurement identity.
    pub(in crate::retained) frame: u64,
    /// The measurement frame the next layout repeats; `None` starts a fresh one.
    pub(in crate::retained) retry: Option<u64>,
    /// Some estimated row this layout needed could not be made ready in its budget.
    pub(in crate::retained) pending: bool,
    /// The measurement frame that last requested a continuation frame.
    pub(in crate::retained) continuation: Option<u64>,
    /// Images whose natural size changed since the last layout; their owning estimated
    /// rows become stale there. Filled only while some list is estimated.
    pub(in crate::retained) resized_images: NodeSet,
}

impl Measurement {
    /// Makes the next layout repeat this measurement frame instead of starting one.
    pub(in crate::retained) fn request_retry(&mut self) {
        self.retry = Some(self.frame);
    }

    /// The rotation that puts a different one of `len` peers first in each successive
    /// measurement frame, so no list starves for row work. `len` is never zero: every
    /// caller rotates a non-empty slice.
    pub(in crate::retained) fn rotation(&self, len: usize) -> usize {
        usize::try_from(self.frame).unwrap_or(0) % len
    }
}

impl Lists {
    /// Whether no live node declares `list`: then the renderer does no list work, and
    /// this one set test is all an ordinary path pays.
    pub(in crate::retained) fn is_empty(&self) -> bool {
        self.declared.is_empty()
    }

    /// Whether live node `id` declares `list`.
    pub(in crate::retained) fn contains(&self, id: NodeId) -> bool {
        self.declared.contains(&id)
    }

    /// Whether live node `id` declares a list whose rows take a fixed extent. Such a row's
    /// size is declared in both axes, so none of its own percentages, insets or ratio
    /// sizes it and it passes its subtree the list's growth unchanged; a measured row's
    /// ratio derives its extent, so its factors count as any node's do.
    pub(in crate::retained) fn fixed(&self, id: NodeId) -> bool {
        !self.declared.is_empty() && self.declared.contains(&id) && !self.estimated.contains(&id)
    }

    /// Forgets list `id`, whose declaration was dropped or which was destroyed: its
    /// membership, windowed state, mode, estimate, presented geometry, what it showed and restore.
    /// Pending scroll requests, placements and row work are released elsewhere.
    pub(in crate::retained) fn forget(&mut self, id: NodeId) {
        self.windowed.remove(&id);
        self.windowed_configs.remove(&id);
        self.declared.remove(&id);
        self.estimated.remove(&id);
        self.presented.remove(&id);
        self.showing.remove(&id);
        self.restores.remove(&id);
    }
}
