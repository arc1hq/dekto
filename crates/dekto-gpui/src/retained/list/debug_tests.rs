//! Test-only accessors for list state, and the named-field values they return.

use super::admission::CandidateOrderWork;
use super::fixed::WINDOW_SPANS;
use super::windowed_measured::SURFACE_CAP;
use super::*;
use crate::retained::Renderer;
use std::collections::HashSet;

/// The pending reveal target and the completed one whose row is still held.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Reveal {
    pub(crate) pending: Option<NodeId>,
    pub(crate) held: Option<NodeId>,
}

impl Reveal {
    /// No reveal pending and none held.
    pub(crate) const IDLE: Self = Self {
        pending: None,
        held: None,
    };

    /// A reveal of `target` that has not completed.
    pub(crate) fn pending(target: NodeId) -> Self {
        Self {
            pending: Some(target),
            held: None,
        }
    }

    /// A completed reveal whose row `target` is still held.
    pub(crate) fn held(target: NodeId) -> Self {
        Self {
            pending: None,
            held: Some(target),
        }
    }
}

/// The focus target and whether it is keyboard-visible.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct FocusState {
    pub(crate) target: Option<NodeId>,
    pub(crate) visible: bool,
}

impl FocusState {
    /// Focus on `target`, shown because it is keyboard-visible.
    pub(crate) fn shown(target: NodeId) -> Self {
        Self {
            target: Some(target),
            visible: true,
        }
    }
}

/// Current frame island computations, and the largest per-list admission.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct RowWork {
    /// Rows whose islands this surface frame computed, in computation order.
    pub(crate) rows: Vec<NodeId>,
    pub(crate) admitted: usize,
}

/// A mounted row's extent and measurement, and its list's intrinsic layouts so far.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct MeasuredRow {
    pub(crate) extent: f64,
    pub(crate) measured: bool,
    pub(crate) intrinsic_layouts: usize,
}

/// A windowed list's logical extent of one row, whether it is a remembered
/// measurement, and the bytes the list remembers.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct LogicalRowState {
    pub(crate) extent: f64,
    pub(crate) remembered: bool,
    pub(crate) remembered_bytes: usize,
}

impl Renderer {
    /// Length of the visibility undo log of list `id`'s pending anchor restore.
    pub(crate) fn pending_visibility_edits(&self, id: NodeId) -> Option<usize> {
        self.lists
            .restores
            .get(&id)
            .map(super::restore::Restore::visibility_edits)
    }

    /// Takes the span-walk work since the preceding call on this test thread.
    pub(crate) fn take_windowed_span_work() -> usize {
        WINDOW_SPANS.with(|work| work.replace(0))
    }

    /// Records `rows` as measured and of no extent, without realizing them, for cursor tests.
    pub(crate) fn zero_row_hints(&mut self, list: NodeId, rows: impl Iterator<Item = NodeId>) {
        let index = self.list_indices.find_mut(list).expect("test list exists");
        for row in rows {
            assert!(index.accept_measurement(row, 0.0));
        }
    }

    /// Queues an explicit destination before the test frame starts.
    pub(crate) fn budget_focus(&mut self, tree: &Tree, target: NodeId) {
        self.change_focus(tree, Some(target), true);
        self.focus.reveal = Some(target);
    }

    /// Makes the next layout a retry of the current surface frame, as a paint-time
    /// rehover that changed layout does: it keeps this frame's spent tokens.
    pub(crate) fn queue_measurement_retry(&mut self) {
        self.lists.measurement.request_retry();
    }

    /// The pending reveal target and the completed one whose row is still held.
    pub(crate) fn reveal_state(&self) -> Reveal {
        Reveal {
            pending: self.focus.reveal,
            held: self.focus.revealed,
        }
    }

    /// Every node whose latest-frame hit region contains `position`, topmost first,
    /// without the focus and press side effects of a real press.
    pub(crate) fn hit_regions_at(&self, position: gpui::Point<gpui::Pixels>) -> Vec<NodeId> {
        self.hits.brute_force(position)
    }

    /// The focus target and whether it is keyboard-visible.
    pub(crate) fn focus_state(&self) -> FocusState {
        FocusState {
            target: self.focus.target,
            visible: self.focus.visible,
        }
    }

    /// Whether list `id` is still held to a scroll that its rows have not let it finish.
    pub(crate) fn holds_scroll(&self, id: NodeId) -> bool {
        self.focus.scroll_holds.contains_key(&id)
    }

    /// Current frame island computations and per-list admission, including retries.
    pub(crate) fn row_work(&self) -> RowWork {
        RowWork {
            rows: self.lists.row_work.computations.clone(),
            admitted: self
                .lists
                .row_work
                .admitted
                .values()
                .map(HashSet::len)
                .max()
                .unwrap_or(0),
        }
    }

    /// Estimated-window placements the memo skipped so far.
    pub(crate) fn skipped_placements(&self) -> usize {
        self.lists.placements.skipped
    }

    /// Index work of this frame's candidate orders.
    pub(crate) fn candidate_order_work(&self) -> CandidateOrderWork {
        self.lists.row_work.candidate_orders.get()
    }

    /// Returns cumulative measurement work without changing native state.
    pub(crate) fn measurement_counters(&self) -> MeasurementCounters {
        MeasurementCounters {
            child_reads: self.counters.child_reads,
            ..self.lists.measurement_work
        }
    }

    /// Mounted row `row` of list `list`: its extent, whether it is measured, and the
    /// list's intrinsic layouts so far.
    pub(crate) fn measured_row(&self, list: NodeId, row: NodeId) -> MeasuredRow {
        let index = self.list_indices.find(list).expect("test list exists");
        MeasuredRow {
            extent: index.row_info(row).expect("test row exists").1,
            measured: index.measured(row),
            intrinsic_layouts: index.intrinsic_layouts,
        }
    }

    /// Windowed list `list`'s logical extent of `row`, whether it is a remembered
    /// measurement, and the bytes the list remembers.
    pub(crate) fn logical_row(&self, list: NodeId, row: u32) -> Option<LogicalRowState> {
        let state = self.lists.windowed.get(&list)?;
        let info = state.rows.row_info(LogicalRow(row)).ok()?;
        Some(LogicalRowState {
            extent: info.extent,
            remembered: info.remembered,
            remembered_bytes: state.rows.remembered_bytes(),
        })
    }

    /// Lowers the surface-wide remembered-extent cap for this test thread.
    pub(crate) fn cap_surface_remembered_extents(cap: usize) {
        SURFACE_CAP.with(|surface| surface.set(cap));
    }

    /// Logical-index chunk steps and batched measurement writes on this test thread.
    pub(crate) fn logical_work() -> crate::headless::LogicalWork {
        super::super::list_logical::work_counters()
    }

    /// Whole logical-index snapshots taken on this test thread.
    pub(crate) fn logical_snapshots() -> usize {
        super::super::list_logical::snapshot_count()
    }

    /// Lowers windowed list `list`'s remembered-extent cap, so eviction is testable
    /// without megabytes of rows.
    pub(crate) fn cap_remembered_extents(&mut self, list: NodeId, cap: usize) {
        self.lists
            .windowed
            .get_mut(&list)
            .expect("test windowed list exists")
            .remembered_cap = cap;
    }

    /// Membership seam detects stale estimated state even after list mode removal.
    pub(crate) fn estimated_list_count(&self) -> usize {
        self.lists.estimated.len()
    }
}
