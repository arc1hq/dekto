//! Fixed and intrinsically measured row windows with keyed scroll anchoring.
//! Geometry never walks omitted rows.
use super::layout::{self, TextLeaf};
use super::list_anchor::{self as anchor, Change, Configuration, Mode, Position};
use super::list_binding::{MountedSlot, RowSpan, RunBinding};
use super::list_index::{Constraints, ExtentMode, ListRows, RowMetrics, WindowKey};
use super::list_logical::{LogicalRow, LogicalRows, Mapped, Splice};
use super::nodes::{Content, Slot};
use super::scroll::LogicalAxes;
use super::{Pending, Renderer, Role, live, props};
use gpui::Window;
use std::collections::{HashMap, HashSet, VecDeque};
use tansy_core::{ListAxis, MAX_MAGNITUDE, NodeId, NodeRef, Tree};

pub(super) use super::list_index::RowIndex;

#[cfg(any(test, feature = "test-support"))]
#[derive(Clone, Copy, Default)]
/// Deterministic work for measurement invalidation assertions and benchmarks.
pub(crate) struct MeasurementCounters {
    /// Completed intrinsic row computations.
    pub(crate) list_measurements: u64,
    /// Changed core ancestors visited, deduplicated within each batch.
    pub(crate) measurement_ancestors: u64,
    /// Core children read by the renderer.
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "benchmarks read only computation counts")
    )]
    pub(crate) child_reads: u64,
}

/// Row island computations shared by every estimated list in one surface frame.
const ROW_COMPUTATIONS_PER_FRAME: usize = 32;

/// Candidate rows one estimated list may visit, and ready islands it may retain, per
/// frame; skipped spans become placeholders.
const MAX_ADMITTED_ROWS: usize = 512;

/// Surface-wide tokens and per-list admission survive focus and rehover retries.
pub(super) struct RowWorkBudget {
    remaining: usize,
    admitted: HashMap<NodeId, HashSet<NodeId>>,
    #[cfg(test)]
    computations: Vec<NodeId>,
    #[cfg(test)]
    candidate_orders: std::cell::Cell<CandidateOrderWork>,
}

impl Default for RowWorkBudget {
    fn default() -> Self {
        Self {
            remaining: ROW_COMPUTATIONS_PER_FRAME,
            admitted: HashMap::new(),
            #[cfg(test)]
            computations: Vec::new(),
            #[cfg(test)]
            candidate_orders: std::cell::Cell::default(),
        }
    }
}

impl RowWorkBudget {
    /// Starts a new surface frame: full tokens and empty admission, as `default`
    /// gives, but keeping the admission sets' storage. A list that admitted nothing
    /// in the ending frame drops its set, so destroyed lists hold no memory.
    pub(super) fn reset(&mut self) {
        self.remaining = ROW_COMPUTATIONS_PER_FRAME;
        self.admitted.retain(|_, rows| {
            let used = !rows.is_empty();
            rows.clear();
            used
        });
        #[cfg(test)]
        {
            self.computations.clear();
            self.candidate_orders.take();
        }
    }

    fn admit(&mut self, list: NodeId, row: NodeId) -> bool {
        let admitted = self.admitted.entry(list).or_default();
        if admitted.contains(&row) {
            return true;
        }
        admitted.len() < MAX_ADMITTED_ROWS && admitted.insert(row)
    }

    fn take(&mut self) -> bool {
        if self.remaining == 0 {
            return false;
        }
        self.remaining -= 1;
        true
    }
}

/// Lets a later phase of one `layout_list_set` pass skip re-placing an estimated
/// window when nothing the placement reads or writes changed since that list's
/// previous placement in the pass, so a quiet frame places each window once
/// instead of once per phase.
///
/// Invalidation: an entry is reused only while (1) the surface `epoch` is unchanged,
/// which every row realization, release and layout and every executed placement
/// bumps, so slots, Taffy dirtiness and forced row bounds are as recorded; (2) the
/// index `revision` is unchanged, so visibility, extents and measurement validity
/// are; (3) the window key and list geometry bits are equal; and (4) admission is
/// not full, since full admission changes the candidate order. Entries live for one
/// pass. The final phase also releases rows and requests continuations, so it skips
/// only after a placement that kept no stale row and found every admitted row ready.
#[derive(Default)]
pub(super) struct PlacementMemo {
    epoch: u64,
    placed: HashMap<NodeId, Placed>,
    /// Placements skipped (and verified as no-ops) so far.
    #[cfg(test)]
    skipped: usize,
}

impl PlacementMemo {
    fn touch(&mut self) {
        self.epoch = self.epoch.wrapping_add(1);
    }
}

/// Inputs of one executed placement; see `PlacementMemo`.
#[derive(Clone, Copy, PartialEq)]
struct PlacementInputs {
    epoch: u64,
    revision: u64,
    key: WindowKey,
    geometry: [u64; GEOMETRY_BITS],
}

#[derive(Clone, Copy)]
struct Placed {
    inputs: PlacementInputs,
    /// The placement kept no row outside the ready set and every admitted candidate
    /// was ready, so a final-phase placement would release nothing and request no
    /// continuation.
    settled: bool,
}

const GEOMETRY_BITS: usize = 24;

#[cfg(test)]
thread_local! {
    static WINDOW_SPANS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Logical rows are independent of the mounted reservoir. No measured extents are
/// written here; estimated windowed lists keep the mounted v17 path until C7.
pub(super) struct Windowed {
    axis: ListAxis,
    rows: LogicalRows,
    binding: RunBinding,
    /// Bounded by mounted children, for focus/hit coordinate conversion only.
    identities: HashMap<NodeId, LogicalRow>,
    geometry: Option<anchor::Geometry>,
    config: tansy_core::ListConfig,
    direction: i8,
    shown: bool,
    request_viewport: f64,
    last_posted: Option<PostedRange>,
}

#[derive(Clone, Copy)]
struct PostedRange {
    range: tansy_core::ListRange,
    offset: f64,
    lead: f64,
}

fn live_axis(tree: &Tree, id: NodeId) -> ListAxis {
    props(live(tree, id))
        .and_then(|props| props.list.as_deref())
        .unwrap_or_else(|| unreachable!("windowed list config"))
        .axis
}

impl Windowed {
    fn new(config: tansy_core::ListConfig, count: u32) -> Self {
        Self {
            axis: config.axis,
            rows: core_invariant(LogicalRows::new(count, config.extent.get())),
            binding: core_invariant(RunBinding::new(0, &[], [])),
            identities: HashMap::new(),
            geometry: None,
            config,
            direction: 0,
            shown: false,
            request_viewport: 0.0,
            last_posted: None,
        }
    }

    fn point_range(&self, geometry: ListGeometry, lower: f64, upper: f64) -> std::ops::Range<u32> {
        let count = self.rows.count();
        let first = self
            .rows
            .seek(lower.max(0.0), geometry.gap, f64::from(geometry.start))
            .map_or(count, |row| row.0);
        let end = self
            .rows
            .seek(upper.max(0.0), geometry.gap, f64::from(geometry.start))
            .map_or(count, |row| {
                row.0 + u32::from(row_start(&self.rows, row, geometry) < upper)
            });
        first..end.max(first)
    }

    fn request(
        &mut self,
        geometry: ListGeometry,
        offset: f64,
        focus: Option<LogicalRow>,
        declaration: &tansy_core::ListRowsState,
        destination: Option<LogicalRow>,
    ) -> Option<tansy_core::ListRange> {
        let viewport = f64::from(geometry.viewport);
        let ahead = (3.0 * viewport).max(geometry.overscan + viewport);
        let behind = (1.5 * viewport).max(geometry.overscan + 0.5 * viewport);
        let (before, after) = match self.direction {
            1 => (behind, ahead),
            -1 => (ahead, behind),
            _ => (2.25 * viewport, 2.25 * viewport),
        };
        let target = self.point_range(geometry, offset - before, offset + viewport + after);
        let visible = self.point_range(geometry, offset, offset + viewport);
        let mut start = visible.start;
        let mut end = visible.end.min(start + tansy_core::MAX_REQUEST_ROWS);
        let remaining = tansy_core::MAX_REQUEST_ROWS - (end - start);
        // Viewport first, then ahead, then behind. No work is proportional to N.
        if self.direction < 0 {
            start = start.saturating_sub(remaining).max(target.start);
            end = (end + tansy_core::MAX_REQUEST_ROWS - (end - start)).min(target.end);
        } else {
            end = (end + remaining).min(target.end);
            start = start
                .saturating_sub(tansy_core::MAX_REQUEST_ROWS - (end - start))
                .max(target.start);
        }
        let requested = include_destination(start..end, destination, visible.start);
        let start = requested.start;
        let end = requested.end;
        let focus = focus
            .map(|row| row.0)
            .filter(|&row| row < start || row >= end);
        let range = core_invariant(tansy_core::ListRange::new(
            declaration.revision(),
            start,
            end,
            focus,
        ));
        let (trigger_before, trigger_after) = match self.direction {
            -1 => (1.5 * viewport, geometry.overscan),
            1 => (geometry.overscan, 1.5 * viewport),
            _ => (1.5 * viewport, 1.5 * viewport),
        };
        let coverage = self.point_range(
            geometry,
            offset - trigger_before,
            offset + viewport + trigger_after,
        );
        let layout = self.point_range(
            geometry,
            offset - geometry.overscan,
            offset + viewport + geometry.overscan,
        );
        let missing = |range: std::ops::Range<u32>| {
            let mut covered = range.start;
            // At most sixteen wire runs, even for a million tiny mounted rows.
            for run in declaration.mounted() {
                if run.start > covered {
                    break;
                }
                covered = covered.max(run.start + run.count);
                if covered >= range.end {
                    return false;
                }
            }
            covered < range.end
        };
        let trim = self.point_range(
            geometry,
            offset - before - viewport,
            offset + viewport + after + viewport,
        );
        let need = missing(coverage)
            || missing(layout)
            || declaration
                .mounted()
                .iter()
                .any(|run| run.start < trim.start || run.start + run.count > trim.end)
            || focus.is_some_and(|row| !self.binding.is_mounted(LogicalRow(row)));
        if !need {
            return None;
        }
        let lead_row = if self.direction < 0 { start } else { end };
        let lead = if lead_row < self.rows.count() {
            row_start(&self.rows, LogicalRow(lead_row), geometry)
        } else {
            geometry.length
        };
        if let Some(last) = self.last_posted {
            if last.range == range {
                return None;
            }
            // Measure reservoir translation, so switching its directional margins
            // cannot manufacture a viewport of travel on a one-point reversal.
            if last.range.revision() == range.revision()
                && last.range.focus() == range.focus()
                && ((offset - last.offset).abs() < viewport || (lead - last.lead).abs() < viewport)
            {
                return None;
            }
        }
        self.last_posted = Some(PostedRange {
            range,
            offset,
            lead,
        });
        Some(range)
    }
}

/// Preserve the mounted focus as an independent pin by putting the placeholder in
/// the range, even when tiny rows exhaust the viewport-first row cap.
fn include_destination(
    mut range: std::ops::Range<u32>,
    destination: Option<LogicalRow>,
    visible_start: u32,
) -> std::ops::Range<u32> {
    if let Some(destination) = destination {
        range.start = range.start.min(destination.0);
        range.end = range.end.max(destination.0 + 1);
        if range.end - range.start > tansy_core::MAX_REQUEST_ROWS {
            if destination.0 < visible_start {
                range.end = range.start + tansy_core::MAX_REQUEST_ROWS;
            } else {
                range.start = range.end - tansy_core::MAX_REQUEST_ROWS;
            }
        }
    }
    range
}

fn core_invariant<T, E: std::fmt::Display>(result: Result<T, E>) -> T {
    result.unwrap_or_else(|error| unreachable!("core validates logical rows at batch end: {error}"))
}

impl Renderer {
    /// Intercepts only traversal out of a mounted edge, never gaps between runs.
    pub(super) fn traversal_at_edge(
        &self,
        tree: &Tree,
        mut cursor: NodeRef<'_>,
        following: NodeRef<'_>,
        reverse: bool,
    ) -> Option<super::focus::PendingTraversal> {
        // Tab visits many nodes per keystroke; without windowed lists skip the walk up.
        if self.windowed_lists.is_empty() {
            return None;
        }
        while let Some(parent) = cursor.parent() {
            if let Some(state) = self.windowed_lists.get(&parent.id())
                && list_row_of(tree, parent.id(), self.focus.target).is_some()
                && (following.id() == parent.id()
                    || !super::focus::descendant_of(following, parent.id()))
                && let Some(declaration) = tree.list_rows(parent.id())
            {
                let index = if reverse {
                    declaration.mounted().first()?.start.checked_sub(1)?
                } else {
                    let run = declaration.mounted().last()?;
                    run.start + run.count
                };
                let traversal = super::focus::PendingTraversal {
                    list: parent.id(),
                    index: LogicalRow(index),
                    reverse,
                };
                return (index < state.rows.count() && self.traversal_valid(traversal))
                    .then_some(traversal);
            }
            cursor = parent;
        }
        None
    }

    /// A pending destination must still exist and be reachable below the content cap.
    pub(super) fn traversal_valid(&self, traversal: super::focus::PendingTraversal) -> bool {
        self.windowed_lists
            .get(&traversal.list)
            .is_some_and(|state| {
                traversal.index.0 < state.rows.count()
                    && state.geometry.is_some_and(|geometry| {
                        core_invariant(state.rows.start(
                            traversal.index,
                            geometry.gap,
                            geometry.padding_start,
                        )) < MAX_MAGNITUDE
                    })
            })
    }

    /// Resolve only mounted identities; an absent destination keeps waiting.
    pub(super) fn traversal_row(
        &self,
        traversal: super::focus::PendingTraversal,
    ) -> Option<NodeId> {
        let state = self.windowed_lists.get(&traversal.list)?;
        let slot = state.binding.slot(traversal.index)?;
        Some(
            state
                .binding
                .node(slot)
                .unwrap_or_else(|| unreachable!("bound slots name mounted children")),
        )
    }

    /// Reveal placeholder geometry without manufacturing a host node or focus event.
    pub(super) fn reveal_traversal(
        &mut self,
        tree: &Tree,
        traversal: super::focus::PendingTraversal,
    ) {
        let Some(slot) = self.nodes.slot(traversal.list) else {
            return;
        };
        let geometry = self.list_geometry(tree, slot, self.scale.unwrap_or(1.0));
        self.windowed_lists
            .get_mut(&traversal.list)
            .unwrap_or_else(|| unreachable!("pending traversal belongs to a windowed list"))
            .last_posted = None;
        let state = self
            .windowed_lists
            .get(&traversal.list)
            .unwrap_or_else(|| unreachable!("pending traversal belongs to a windowed list"));
        let start = row_start(&state.rows, traversal.index, geometry);
        let end = start + row_extent(&state.rows, traversal.index, geometry);
        let offset = main_axis(self.list_offset(traversal.list), geometry.axis);
        let viewport = f64::from(geometry.viewport);
        let desired = if start < offset || end - start > viewport {
            start
        } else {
            offset.max(end - viewport)
        };
        if let Some(scroll) = self.nodes.get_mut(slot).scroll.as_deref_mut() {
            scroll.place_logical(along(geometry.axis, desired));
        }
    }

    /// Captures only user scroll input, including deltas at a clamped edge;
    /// anchoring, layout and focus reveals never change the preferred direction.
    pub(super) fn windowed_scrolled(&mut self, id: NodeId, delta: LogicalAxes) {
        self.focus.traversal = None;
        if let Some(state) = self.windowed_lists.get_mut(&id) {
            let delta = main_axis(delta, state.axis);
            if delta != 0.0 {
                state.direction = if delta < 0.0 { 1 } else { -1 };
            }
        }
    }

    /// Evaluates final frame geometry once, after paint's possible rehover layout.
    /// The caller defers delivery until the surface lease and frame have ended.
    pub(crate) fn list_requests(&mut self, tree: &Tree) -> Vec<tansy_core::Event> {
        let mut lists: Vec<_> = self.windowed_lists.keys().copied().collect();
        lists.sort_unstable();
        let mut events = Vec::new();
        for id in lists {
            let mut ancestor = Some(live(tree, id));
            let mut shown = true;
            while let Some(node) = ancestor {
                shown &= !props(node).is_some_and(|props| props.hidden);
                ancestor = node.parent();
            }
            let geometry = self
                .nodes
                .slot(id)
                .filter(|_| shown)
                .map(|slot| self.list_geometry(tree, slot, self.scale.unwrap_or(1.0)));
            let offset = main_axis(self.list_offset(id), live_axis(tree, id));
            let focus_row = list_row_of(tree, id, self.focus.target);
            let state = self
                .windowed_lists
                .get_mut(&id)
                .unwrap_or_else(|| unreachable!("collected live windowed list"));
            let Some(geometry) =
                geometry.filter(|geometry| geometry.viewport > 0.0 && list_cross(*geometry) > 0.0)
            else {
                state.shown = false;
                continue;
            };
            let viewport = f64::from(geometry.viewport);
            if !state.shown
                || (viewport - state.request_viewport).abs() > state.request_viewport / 2.0
            {
                state.last_posted = None;
            }
            state.shown = true;
            state.request_viewport = viewport;
            let focus = focus_row.and_then(|row| state.identities.get(&row).copied());
            let declaration = tree
                .list_rows(id)
                .unwrap_or_else(|| unreachable!("windowed declaration"));
            let destination = self
                .focus
                .traversal
                .filter(|traversal| traversal.list == id)
                .map(|traversal| traversal.index);
            if let Some(range) = state.request(geometry, offset, focus, declaration, destination) {
                events.push(tansy_core::Event {
                    node: id,
                    kind: tansy_core::EventKind::ListRange(range),
                });
            }
        }
        events
    }

    /// Takes the span-walk work since the preceding call on this test thread.
    #[cfg(test)]
    pub(crate) fn take_windowed_span_work() -> usize {
        WINDOW_SPANS.with(|work| work.replace(0))
    }

    /// Seeds a retained zero run without realizing its rows for cursor tests.
    #[cfg(test)]
    pub(crate) fn zero_row_hints(&mut self, list: NodeId, rows: impl Iterator<Item = NodeId>) {
        let index = self
            .list_indices
            .get_mut(&list)
            .unwrap_or_else(|| unreachable!("test list exists"));
        for row in rows {
            assert!(index.set_extent(row, 0.0));
        }
    }

    /// Queues an explicit destination before the test frame starts.
    #[cfg(test)]
    pub(crate) fn budget_focus(&mut self, tree: &Tree, target: NodeId) {
        self.change_focus(tree, Some(target), true);
        self.focus.reveal = Some(target);
    }

    /// Makes the next layout a retry of the current surface frame, as a paint-time
    /// rehover that changed layout does: it keeps this frame's spent tokens.
    #[cfg(test)]
    pub(crate) fn queue_measurement_retry(&mut self) {
        self.measurement_retry = Some(self.measurement_frame);
    }

    /// The pending reveal target and the completed one whose row is still held.
    #[cfg(test)]
    pub(crate) fn reveal_state(&self) -> (Option<NodeId>, Option<NodeId>) {
        (self.focus.reveal, self.focus.revealed)
    }

    /// Every node whose latest-frame hit region contains `position`, topmost first,
    /// without the focus and press side effects of a real press.
    #[cfg(test)]
    pub(crate) fn hit_regions_at(&self, position: gpui::Point<gpui::Pixels>) -> Vec<NodeId> {
        self.hits.brute_force(position)
    }

    /// The focus target and whether it is keyboard-visible.
    #[cfg(test)]
    pub(crate) fn focus_state(&self) -> (Option<NodeId>, bool) {
        (self.focus.target, self.focus.visible)
    }

    /// Current frame island computations and per-list admission, including retries.
    #[cfg(test)]
    pub(crate) fn row_work(&self) -> (Vec<NodeId>, usize) {
        (
            self.row_work.computations.clone(),
            self.row_work
                .admitted
                .values()
                .map(HashSet::len)
                .max()
                .unwrap_or(0),
        )
    }

    /// Estimated-window placements the memo skipped so far.
    #[cfg(test)]
    pub(crate) fn skipped_placements(&self) -> usize {
        self.placements.skipped
    }

    /// Index work of this frame's candidate orders.
    #[cfg(test)]
    pub(crate) fn candidate_order_work(&self) -> CandidateOrderWork {
        self.row_work.candidate_orders.get()
    }

    /// Returns cumulative measurement work without changing native state.
    #[cfg(test)]
    pub(crate) fn measurement_counters(&self) -> MeasurementCounters {
        MeasurementCounters {
            child_reads: self.counters.child_reads,
            ..self.measurement_work
        }
    }

    /// Selects native estimated mode for headless tests and benchmarks until the
    /// protocol exposes it.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn estimate_list(&mut self, id: NodeId, estimate: f64) {
        self.list_indices
            .get_mut(&id)
            .unwrap_or_else(|| unreachable!("test list exists"))
            .estimate(estimate);
        self.estimated_lists.insert(id);
        self.list_presented.remove(&id);
        self.list_restores.remove(&id);
    }

    /// Whether `id` is a list with a row index, which `estimate_list` requires.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn has_list_index(&self, id: NodeId) -> bool {
        self.list_indices.contains_key(&id)
    }

    /// Window state of list `id` after the latest frame; `None` when `id` has no
    /// realized list state. Counting measured rows costs O(rows); test support only.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn measurement_window(
        &self,
        tree: &Tree,
        id: NodeId,
    ) -> Option<crate::headless::ListWindow> {
        let slot = self.nodes.slot(id)?;
        let index = self.list_indices.get(&id)?;
        let estimated = matches!(index.mode, ExtentMode::Estimated(_));
        let candidates = if estimated {
            let geometry = self.list_geometry(tree, slot, self.scale.unwrap_or(1.0));
            let offset = main_axis(self.list_offset(id), geometry.axis);
            self.measured_candidates(tree, id, geometry, offset).len()
        } else {
            0
        };
        Some(crate::headless::ListWindow {
            estimated,
            measured: index
                .identities()
                .filter(|&row| index.measured(row))
                .count(),
            realized: self.nodes.get(slot).children.len(),
            candidates,
            computations: self.measurement_work.list_measurements,
        })
    }

    #[cfg(test)]
    pub(crate) fn measured_row(&self, list: NodeId, row: NodeId) -> (f64, bool, usize) {
        let index = self
            .list_indices
            .get(&list)
            .unwrap_or_else(|| unreachable!("test list exists"));
        (
            index
                .row_info(row)
                .unwrap_or_else(|| unreachable!("test row exists"))
                .1,
            index.measured(row),
            index.intrinsic_layouts,
        )
    }

    /// Membership seam detects stale estimated state even after list mode removal.
    #[cfg(test)]
    pub(crate) fn estimated_list_count(&self) -> usize {
        self.estimated_lists.len()
    }

    /// Follows only changed ancestry, including nodes without realized slots.
    pub(super) fn invalidate_measurements(
        &mut self,
        changes: &[(&tansy_core::NodeChange, NodeRef<'_>)],
    ) {
        if self.estimated_lists.is_empty() {
            return;
        }
        let mut visited = HashSet::new();
        for &(change, node) in changes {
            // Core classifies the net change of the style and of every overlay, active
            // or not, so paint-only edits keep off-window measurements without a
            // remembered copy of each measured node's style. Overlays becoming active
            // or inactive are native interaction changes, invalidated by `restyle_state`.
            let children_changed = change.children && !self.lists.contains(&node.id());
            let hidden_changed = change.hidden
                && !node
                    .parent()
                    .is_some_and(|parent| self.lists.contains(&parent.id()));
            if change.text
                || children_changed
                || hidden_changed
                || change.input
                || change.image
                || change.layout_style
            {
                self.invalidate_row_ancestry(node, &mut visited);
            }
        }
    }

    /// Invalidates the nearest owning island and stops at nested list boundaries.
    pub(super) fn invalidate_row_ancestry(
        &mut self,
        mut node: NodeRef<'_>,
        visited: &mut HashSet<NodeId>,
    ) {
        if self.estimated_lists.is_empty() {
            return;
        }
        while visited.insert(node.id()) {
            #[cfg(any(test, feature = "test-support"))]
            {
                self.measurement_work.measurement_ancestors += 1;
            }
            let Some(parent) = node.parent() else { break };
            if let Some(index) = self.list_indices.get_mut(&parent.id()) {
                if matches!(index.mode, ExtentMode::Estimated(_)) {
                    index.invalidate(node.id());
                }
                // A nested list owns a fixed viewport; its rows cannot resize the outer row.
                break;
            }
            node = parent;
        }
    }

    /// Makes the estimated rows that own a resized Image stale, so the next window
    /// layout re-measures them under the shared budget. Costs the queued Images' depth.
    pub(super) fn invalidate_resized_images(&mut self, tree: &Tree) {
        if self.resized_images.is_empty() {
            return;
        }
        let mut visited = HashSet::new();
        for id in std::mem::take(&mut self.resized_images) {
            // A commit removes destroyed Images from the queue, so each one is live.
            self.invalidate_row_ancestry(live(tree, id), &mut visited);
        }
    }

    /// Whether some estimated list holds `target`, so that its row can be pending.
    pub(super) fn in_estimated_list(&self, tree: &Tree, target: NodeId) -> bool {
        !self.estimated_lists.is_empty()
            && std::iter::successors(live(tree, target).parent(), |node| node.parent())
                .any(|node| self.estimated_lists.contains(&node.id()))
    }

    pub(super) fn initialize_list_indices(&mut self, tree: &Tree) {
        for node in tree.nodes() {
            if props(node).is_some_and(|props| props.list.is_some()) {
                self.lists.insert(node.id());
                self.rebuild_list_index(node, false);
                self.update_windowed(tree, node, &[]);
            }
        }
    }

    /// Restores each commit separately, so splice maps never need composition and
    /// multiple commits before layout retain the same logical content.
    fn update_windowed(&mut self, tree: &Tree, node: NodeRef<'_>, splices: &[Splice]) {
        let config = props(node).and_then(|props| props.list.as_deref());
        let windowed = config.is_some_and(|config| config.windowed);
        let was_windowed = self.windowed_configs.contains(&node.id());
        if windowed {
            self.windowed_configs.insert(node.id());
        } else {
            self.windowed_configs.remove(&node.id());
        }
        if was_windowed != windowed {
            self.reset_list_offset(node.id());
        }
        let fixed = config.filter(|config| {
            config.windowed && matches!(config.extent, tansy_core::ListExtent::Fixed(_))
        });
        let Some(config) = fixed else {
            if self.windowed_lists.remove(&node.id()).is_some() {
                self.reset_list_offset(node.id());
            }
            return;
        };
        let declaration = tree
            .list_rows(node.id())
            .unwrap_or_else(|| unreachable!("windowed lists have declarations"));
        let binding = core_invariant(RunBinding::new(
            declaration.count(),
            declaration.mounted(),
            node.children().map(NodeRef::id),
        ));
        let fresh = !self.windowed_lists.contains_key(&node.id());
        let splices = if fresh { &[] } else { splices };
        let mut state = self.windowed_lists.remove(&node.id()).unwrap_or_else(|| {
            self.reset_list_offset(node.id());
            Windowed::new(*config, declaration.count())
        });
        if state.config != *config {
            state.last_posted = None;
            state.config = *config;
        }
        if state.axis != config.axis {
            self.reset_list_offset(node.id());
            state.geometry = None;
            state.direction = 0;
            state.axis = config.axis;
        }
        let old = state.rows.clone();
        let map = core_invariant(old.splice_map(splices));
        core_invariant(state.rows.splice(splices));
        debug_assert_eq!(state.rows.count(), declaration.count());
        core_invariant(state.rows.set_estimate(config.extent.get()));
        let mut unmounted = Vec::new();
        for slot in 0..state.binding.mounted() {
            let row = state
                .binding
                .row(MountedSlot(slot))
                .unwrap_or_else(|| unreachable!("binding slots are dense"));
            if let Mapped::Kept(mapped) = map.map_row(row)
                && !binding.is_mounted(mapped)
            {
                unmounted.push((mapped, false));
            }
        }
        let mut unmounted = unmounted.into_iter().peekable();
        let mut collapse_edits = Vec::new();
        let mut identities = HashMap::new();
        for slot in 0..binding.mounted() {
            let slot = MountedSlot(slot);
            let row = binding
                .row(slot)
                .unwrap_or_else(|| unreachable!("binding slots are dense"));
            let id = binding
                .node(slot)
                .unwrap_or_else(|| unreachable!("binding slots have children"));
            identities.insert(id, row);
            while unmounted
                .peek()
                .is_some_and(|(old_row, _)| old_row.0 < row.0)
            {
                collapse_edits.extend(unmounted.next());
            }
            collapse_edits.push((row, props(live(tree, id)).is_some_and(|props| props.hidden)));
        }
        collapse_edits.extend(unmounted);
        core_invariant(state.rows.set_collapsed_many(collapse_edits));
        if let Some(geometry) = state.geometry {
            let offset = main_axis(self.list_offset(node.id()), config.axis);
            let position = Position::capture(&old, geometry, offset);
            let restored = position.restore_spliced(&old, geometry, &state.rows, geometry, &map);
            self.place_windowed_offset(
                node.id(),
                config.axis,
                &state.rows,
                geometry,
                restored.offset,
            );
        }
        state.binding = binding;
        state.identities = identities;
        self.windowed_lists.insert(node.id(), state);
    }

    fn reset_list_offset(&mut self, id: NodeId) {
        self.list_restores.remove(&id);
        self.list_presented.remove(&id);
        if let Some(scroll) = self
            .nodes
            .slot(id)
            .and_then(|slot| self.nodes.get_mut(slot).scroll.as_deref_mut())
        {
            scroll.place_logical(LogicalAxes::ZERO);
        }
        if let Some(scroll) = self.dormant_scroll.get_mut(&id) {
            scroll.place_logical(LogicalAxes::ZERO);
        }
    }

    fn place_windowed_offset(
        &mut self,
        id: NodeId,
        axis: ListAxis,
        rows: &LogicalRows,
        geometry: anchor::Geometry,
        offset: f64,
    ) {
        let max = (rows.total(geometry.gap, geometry.padding_start, geometry.padding_end)
            - geometry.viewport)
            .max(0.0);
        let scroll = if let Some(slot) = self.nodes.slot(id) {
            self.nodes.get_mut(slot).scroll.as_deref_mut()
        } else {
            self.dormant_scroll.get_mut(&id).map(Box::as_mut)
        };
        if let Some(scroll) = scroll {
            scroll.clamp_logical(along(axis, max));
            scroll.place_logical(along(axis, offset));
        }
    }

    fn rebuild_list_index(&mut self, node: NodeRef<'_>, configuration_changed: bool) {
        self.counters.list_rebuilds += 1;
        let previous = self.list_indices.get(&node.id()).or_else(|| {
            self.list_restores
                .get(&node.id())
                .and_then(|restore| match &restore.old {
                    PresentedRows::Snapshot(index) => Some(index),
                    PresentedRows::Edited(_) => None,
                })
        });
        let mode = list_mode(node);
        // Structural edits preserve native sizing; explicit config patches select
        // the declared mode. This also keeps the legacy headless selector useful.
        let mode = if configuration_changed {
            mode
        } else {
            previous.map_or(mode, |index| index.mode)
        };
        let axis = props(node)
            .and_then(|props| props.list.as_deref())
            .unwrap_or_else(|| unreachable!("list config"))
            .axis;
        let compatible = self
            .list_restores
            .get(&node.id())
            .is_none_or(|restore| restore.presented.configuration.axis == axis);
        let retained = previous.filter(|index| {
            compatible
                && matches!(mode, ExtentMode::Estimated(_))
                && matches!(index.mode, ExtentMode::Estimated(_))
        });
        let index = RowIndex::rebuild(
            node.children().map(|child| {
                self.counters.child_reads += 1;
                (child.id(), !props(child).is_some_and(|props| props.hidden))
            }),
            mode,
            retained,
        );
        if matches!(mode, ExtentMode::Estimated(_)) {
            self.estimated_lists.insert(node.id());
        } else {
            self.estimated_lists.remove(&node.id());
        }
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
        self.prepare_list_membership(tree, changes, live_changes);
        if self.lists.is_empty() {
            self.queue_list_mode_growth(live_changes, pending);
            return;
        }
        self.prepare_windowed_lists(tree, changes, live_changes);
        for &(change, node) in live_changes {
            if !self.lists.contains(&change.id) {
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
                    .get(&change.id)
                    .is_none_or(|index| change.list && index.mode != list_mode(node));
            if !change.created
                && !self.windowed_lists.contains_key(&change.id)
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
                    .list_presented
                    .get(&change.id)
                    .is_some_and(|presented| {
                        props(node)
                            .and_then(|props| props.list.as_deref())
                            .is_some_and(|config| config.axis != presented.configuration.axis)
                    })
                && let Some(index) = self.list_indices.get_mut(&change.id)
                && let ExtentMode::Estimated(estimate) = index.mode
            {
                index.estimate(estimate);
            }
            if rebuild {
                self.rebuild_list_index(node, change.list);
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
        changes: &tansy_core::ChangeSet,
        live_changes: &[(&tansy_core::NodeChange, NodeRef<'_>)],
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
                    self.windowed_lists.remove(&change.id);
                    self.windowed_configs.remove(&change.id);
                    self.lists.remove(&change.id);
                    self.estimated_lists.remove(&change.id);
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
            self.windowed_configs.remove(id);
            self.windowed_lists.remove(id);
            self.lists.remove(id);
            self.estimated_lists.remove(id);
            self.list_indices.remove(id);
            self.list_presented.remove(id);
            self.list_restores.remove(id);
        }
    }

    fn prepare_windowed_lists(
        &mut self,
        tree: &Tree,
        changes: &tansy_core::ChangeSet,
        live_changes: &[(&tansy_core::NodeChange, NodeRef<'_>)],
    ) {
        // Apps without windowed lists must not pay a per-change lookup on every commit
        // (a 5k first mount carries 5k changes). Only a creation or a list patch can
        // make a list windowed, and that is visible in the node's own props.
        if self.windowed_configs.is_empty()
            && !live_changes.iter().any(|&(change, node)| {
                (change.created || change.list)
                    && props(node)
                        .and_then(|props| props.list.as_deref())
                        .is_some_and(|config| config.windowed)
            })
        {
            return;
        }
        let splice_sets: HashMap<_, Vec<_>> = changes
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
        let hidden_parents: HashSet<_> = live_changes
            .iter()
            .filter(|(change, _)| change.hidden)
            .filter_map(|(_, node)| node.parent().map(NodeRef::id))
            .filter(|id| self.windowed_lists.contains_key(id))
            .collect();
        let retired: HashSet<_> = changes.retired_channels.iter().copied().collect();
        let mut updated = HashSet::new();
        for &(change, node) in live_changes {
            if !self.lists.contains(&change.id) {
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
                    self.windowed_lists.remove(&change.id);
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
        if self.windowed_lists.contains_key(&list) {
            // The logical index already restored this visibility change in prepare.
            self.list_indices
                .get_mut(&list)
                .unwrap_or_else(|| unreachable!("list index"))
                .set_visible(row, visible);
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
        self.placements.touch();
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
        self.placements.touch();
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
    // Rotation slices are bounded by the current vector length and peer count.
    #[allow(clippy::indexing_slicing)]
    pub(super) fn layout_list_set(
        &mut self,
        tree: &Tree,
        mut lists: Vec<Slot>,
        scale: f32,
        window: &Window,
    ) {
        let initial: Vec<_> = lists.iter().map(|&slot| self.nodes.ticket(slot)).collect();
        self.placements.placed.clear();
        let phases = if self.estimated_lists.is_empty() {
            1
        } else {
            4
        };
        let mut fixed_visited = HashSet::new();
        for phase in 0..phases {
            self.row_phase = phase;
            lists = initial
                .iter()
                .filter_map(|&ticket| self.nodes.redeem(ticket))
                .collect();
            let mut visited = HashSet::new();
            while !lists.is_empty() {
                // Outer lists must realize and lay out rows before nested viewports are known.
                lists.sort_by_cached_key(|&slot| {
                    let identity = self.nodes.get(slot).id;
                    let depth =
                        std::iter::successors(Some(live(tree, self.nodes.get(slot).id)), |node| {
                            node.parent()
                        })
                        .count();
                    (depth, identity)
                });
                if phase >= 2 {
                    // Discovery already ran outer-first; rotate all known viewports now,
                    // including nested ones, so depth cannot starve visible row work.
                    lists.sort_by_key(|&slot| self.nodes.get(slot).id);
                    let rotation =
                        usize::try_from(self.measurement_frame).unwrap_or(0) % lists.len();
                    lists.rotate_left(rotation);
                }
                // Rotate peers at each depth without allowing children ahead of discovery.
                let mut start = 0;
                while phase < 2 && !self.estimated_lists.is_empty() && start < lists.len() {
                    let depth = self.list_depth(tree, lists[start]);
                    let end = start
                        + lists[start..]
                            .iter()
                            .take_while(|&&slot| self.list_depth(tree, slot) == depth)
                            .count();
                    let peers = &mut lists[start..end];
                    let rotation =
                        usize::try_from(self.measurement_frame).unwrap_or(0) % peers.len();
                    peers.rotate_left(rotation);
                    start = end;
                }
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
                        let id = self.nodes.get(slot).id;
                        if self.estimated_lists.contains(&id) || fixed_visited.insert(id) {
                            self.layout_list(tree, slot, scale, window);
                        }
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
                    .filter(|&slot| {
                        self.is_list(slot) && !visited.contains(&self.nodes.get(slot).id)
                    })
                    .collect();
            }
        }
    }

    fn list_depth(&self, tree: &Tree, slot: Slot) -> usize {
        std::iter::successors(Some(live(tree, self.nodes.get(slot).id)), |node| {
            node.parent()
        })
        .count()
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
        let extent = config.extent.get();
        let stride = extent + gap;
        let index = self
            .list_indices
            .get(&self.nodes.get(slot).id)
            .unwrap_or_else(|| unreachable!("list index"));
        let count = self
            .windowed_lists
            .get(&state.id)
            .map_or_else(|| index.len(), |state| state.rows.visible_count() as usize);
        let length = ((f64::from(start) + f64::from(end))
            + count_points(count) * extent
            + count_points(count.saturating_sub(1)) * gap)
            .min(MAX_MAGNITUDE);
        let estimated = matches!(index.mode, ExtentMode::Estimated(_));
        let length = if estimated {
            index.total(gap, f64::from(start), f64::from(end))
        } else {
            length
        };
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
            estimated,
        }
    }

    /// Whether some list on the path from `target` to the root cannot lay out the row
    /// that holds `target`, so that a focus reveal must leave `target` without layout:
    /// the row starts beyond the content cap, the viewport is empty, float precision
    /// collapses the viewport or a subnormal row extent to nothing, or an estimated
    /// list has no cross extent to measure its rows at.
    pub(super) fn focus_unreachable(&self, tree: &Tree, target: NodeId) -> bool {
        let mut child = live(tree, target);
        while let Some(parent) = child.parent() {
            if let Some(slot) = self.nodes.slot(parent.id())
                && let Some(index) = self.list_indices.get(&parent.id())
            {
                let geometry = self.list_geometry(tree, slot, self.scale.unwrap_or(1.0));
                let position = self.mounted_row_start(parent.id(), child.id(), index, geometry);
                let extent = row_extent(index, child.id(), geometry);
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
                    || position + extent <= position
                    || crate::style::number(extent) == 0.0
                    // An estimated list schedules no candidates without a cross extent
                    // (`measured_bounds`), so its row could never become ready and a
                    // pending reveal would request continuation frames forever.
                    || (geometry.estimated && list_cross(geometry) <= 0.0)
                {
                    return true;
                }
            }
            child = parent;
        }
        false
    }

    fn mounted_row_start(
        &self,
        list: NodeId,
        row: NodeId,
        index: &RowIndex,
        geometry: ListGeometry,
    ) -> f64 {
        self.windowed_lists.get(&list).map_or_else(
            || row_start(index, row, geometry),
            |state| {
                let logical = *state
                    .identities
                    .get(&row)
                    .unwrap_or_else(|| unreachable!("core children are bound"));
                row_start(&state.rows, logical, geometry)
            },
        )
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
            self.mounted_row_start(
                self.nodes.get(list).id,
                self.nodes.get(row).id,
                index,
                geometry,
            ),
        )
    }

    /// Scrolls list `slot` by index arithmetic so the row holding the pending
    /// reveal target is in view, with the rule `reveal` applies to laid-out
    /// boxes: a row that starts before the viewport or is longer than it is aligned
    /// to its start, a row that ends after it to its end. Rows already in view and
    /// targets outside this list leave the offset unchanged.
    fn reveal_list_row(&mut self, tree: &Tree, slot: Slot, geometry: ListGeometry) {
        let ListGeometry {
            horizontal,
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
                    let position = self.mounted_row_start(parent.id(), child.id(), index, geometry);
                    let extent = row_extent(index, child.id(), geometry);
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
            viewport,
            start,
            end,
            gap,
            length,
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
                mode: match self
                    .list_indices
                    .get(&id)
                    .unwrap_or_else(|| unreachable!("list index"))
                    .mode
                {
                    ExtentMode::Fixed(_) => Mode::Fixed,
                    ExtentMode::Estimated(_) => Mode::Measured,
                },
            },
        };
        if let Some(mut state) = self.windowed_lists.remove(&id) {
            let offset = main_axis(self.list_offset(id), axis);
            let restored = state.geometry.map_or(offset, |old_geometry| {
                let map = core_invariant(state.rows.splice_map(&[]));
                Position::capture(&state.rows, old_geometry, offset)
                    .restore_spliced(
                        &state.rows,
                        old_geometry,
                        &state.rows,
                        presented.geometry,
                        &map,
                    )
                    .offset
            });
            self.place_windowed_offset(id, axis, &state.rows, presented.geometry, restored);
            state.geometry = Some(presented.geometry);
            self.windowed_lists.insert(id, state);
        }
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
            // A commit re-establishes this list's keyed anchor, which supersedes a
            // completed reveal's hold: holding a row the commit moved, possibly out of
            // view, would let later corrections slide the visible rows instead.
            if list_row_of(tree, id, self.focus.revealed).is_some() {
                self.focus.revealed = None;
            }
        }
        self.list_presented.insert(id, presented);
        self.reveal_list_row(tree, slot, geometry);
        if matches!(presented.configuration.mode, Mode::Measured) {
            self.layout_measured_list(tree, slot, geometry, window);
            return;
        }

        self.layout_fixed_list(tree, slot, geometry, scale, window);
    }

    fn layout_fixed_list(
        &mut self,
        tree: &Tree,
        slot: Slot,
        geometry: ListGeometry,
        scale: f32,
        window: &Window,
    ) {
        let ListGeometry {
            horizontal,
            start,
            stride,
            length,
            overscan,
            ..
        } = geometry;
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
        let id = self.nodes.get(slot).id;
        let desired = if let Some(state) = self.windowed_lists.get(&id) {
            windowed_desired(state, geometry, offset, scale)
        } else {
            let (first, last) = geometry.rank_span(offset, overscan);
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
                desired.push((id, device_position(position, offset, scale)));
            }
            desired
        };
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
            self.layout_row(tree, row, RowLayout::Place(position), geometry, window);
            self.nodes.get_mut(slot).children.push(row);
        }
    }

    fn constrain_list(&mut self, tree: &Tree, id: NodeId, geometry: ListGeometry, window: &Window) {
        let mut inherited = Vec::new();
        let mut ancestor = Some(live(tree, id));
        while let Some(node) = ancestor {
            if let Some(props) = props(node) {
                let effective = super::overlay::effective(props, self.activity(node.id(), props));
                inherited.push(inherited_metrics(&effective));
            }
            ancestor = node.parent();
        }
        let index = self
            .list_indices
            .get_mut(&id)
            .unwrap_or_else(|| unreachable!("list index"));
        index.constrain(Constraints {
            axis: Some(geometry.axis),
            cross: list_cross(geometry).to_bits(),
            scale: window.scale_factor().to_bits(),
            inherited,
        });
    }

    /// Measures admitted rows in surface priority order, preserving the keyed anchor.
    // Keep token acquisition, measurement, anchoring and publication in one ordered transaction.
    #[allow(clippy::too_many_lines)]
    fn layout_measured_list(
        &mut self,
        tree: &Tree,
        slot: Slot,
        geometry: ListGeometry,
        window: &Window,
    ) {
        let id = self.nodes.get(slot).id;
        let axis = geometry.axis;
        let anchor_geometry = anchor::Geometry {
            gap: geometry.gap,
            padding_start: f64::from(geometry.start),
            padding_end: f64::from(geometry.end),
            viewport: f64::from(geometry.viewport),
        };
        let offset = main_axis(self.list_offset(id), axis);
        self.constrain_list(tree, id, geometry, window);
        // A reveal, pending or settling, overrides the leading-row anchor: corrections
        // keep its row at the screen position this pass starts with.
        let held = list_row_of(tree, id, self.focus.reveal.or(self.focus.revealed)).map(|row| {
            let index = self
                .list_indices
                .get(&id)
                .unwrap_or_else(|| unreachable!("list index"));
            debug_assert!(
                index.row_info(row).is_some_and(|(visible, _)| visible),
                "a revealable target's row is shown"
            );
            (
                row,
                index.start(row, geometry.gap, f64::from(geometry.start)) - offset,
            )
        });
        let index = self
            .list_indices
            .get_mut(&id)
            .unwrap_or_else(|| unreachable!("list index"));
        if self.row_phase == 0 {
            index.intrinsic_layouts = 0;
        }
        let position = Position::capture(index, anchor_geometry, offset);
        let old_extent = anchor_row(position)
            .and_then(|row| index.row_info(row))
            .map_or(0.0, |(_, extent)| extent);
        let mut candidates: VecDeque<_> = self.window_candidates(tree, id, geometry, offset).into();
        let mut processed = HashSet::with_capacity(candidates.len());
        while let Some((row_id, priority)) = candidates.pop_front() {
            if priority != self.row_phase || !processed.insert(row_id) {
                continue;
            }
            let previous_extent = self
                .list_indices
                .get(&id)
                .unwrap_or_else(|| unreachable!("list index"))
                .row_info(row_id)
                .unwrap_or_else(|| unreachable!("indexed row"))
                .1;
            if !self.row_work.admit(id, row_id) {
                break;
            }
            let row_props = props(live(tree, row_id)).unwrap_or_else(|| unreachable!("row props"));
            let effective = super::overlay::effective(row_props, self.activity(row_id, row_props));
            let cross = row_cross(geometry, &effective, window.scale_factor());
            let index = self
                .list_indices
                .get_mut(&id)
                .unwrap_or_else(|| unreachable!("list index"));
            let needs_measurement = index.needs_measurement(row_id, cross, self.measurement_frame);
            let valid = index.measured(row_id);
            let existing = self.nodes.slot(row_id);
            let dirty = existing.is_none_or(|row| self.layout.dirty(self.nodes.get(row).layout));
            if !needs_measurement && (!valid || !dirty) {
                continue;
            }
            if !self.row_work.take() {
                continue;
            }
            #[cfg(test)]
            {
                self.row_work.computations.push(row_id);
            }
            let row = self.realize_row(tree, row_id, slot);
            self.convert_styles(tree, window.scale_factor());
            if needs_measurement {
                self.list_indices
                    .get_mut(&id)
                    .unwrap_or_else(|| unreachable!("list index"))
                    .attempted(row_id, self.measurement_frame);
                let measured = self
                    .layout_row(tree, row, RowLayout::Measure, geometry, window)
                    .unwrap_or_else(|| unreachable!("intrinsic extent"));
                let index = self
                    .list_indices
                    .get_mut(&id)
                    .unwrap_or_else(|| unreachable!("list index"));
                index.intrinsic_layouts += 1;
                #[cfg(any(test, feature = "test-support"))]
                {
                    self.measurement_work.list_measurements += 1;
                }
                if !index.accept_measurement(row_id, measured) {
                    // A row realized by an earlier pass is still linked in the window;
                    // releasing its slot there would leave a dangling child.
                    self.nodes
                        .get_mut(slot)
                        .children
                        .retain(|&child| child != row);
                    self.release_row(tree, row);
                    continue;
                }
                let corrected = if let Some((held_row, screen)) = held {
                    // `place_logical` below clamps this into the corrected content.
                    index.start(held_row, geometry.gap, f64::from(geometry.start)) - screen
                } else if offset == 0.0 {
                    0.0
                } else {
                    position.measured_offset(index, anchor_geometry, old_extent)
                };
                let length = index.total(
                    geometry.gap,
                    f64::from(geometry.start),
                    f64::from(geometry.end),
                );
                let scroll = self
                    .nodes
                    .get_mut(slot)
                    .scroll
                    .as_mut()
                    .unwrap_or_else(|| unreachable!("lists scroll"));
                scroll.clamp_logical(along(
                    axis,
                    (length - f64::from(geometry.viewport)).max(0.0),
                ));
                scroll.place_logical(along(axis, corrected));
                if previous_extent.to_bits() != measured.to_bits() {
                    candidates = self.window_candidates(tree, id, geometry, corrected).into();
                }
            } else {
                let extent = self
                    .list_indices
                    .get(&id)
                    .unwrap_or_else(|| unreachable!("list index"))
                    .row_info(row_id)
                    .unwrap_or_else(|| unreachable!("indexed row"))
                    .1;
                self.layout_row(
                    tree,
                    row,
                    RowLayout::Place(0.0),
                    ListGeometry { extent, ..geometry },
                    window,
                );
            }
            // Publish readiness immediately; subsequent phases can discover nested lists.
            if !self.nodes.get(slot).children.contains(&row) {
                self.nodes.get_mut(slot).children.push(row);
            }
        }
        self.place_measured_window(tree, slot, geometry, window);
    }

    /// `measured_candidates`, reused while its inputs are unchanged. Every layout phase
    /// of every frame asks for the window, but a quiet frame changes none of them.
    /// The order is cached in the list's index against a `WindowKey` of every input
    /// outside the index; any visibility or extent change drops it (see `RowIndex`).
    /// A list whose admission is full ranks only its admitted rows, which the key
    /// does not cover, so its order is never cached or reused.
    fn window_candidates(
        &mut self,
        tree: &Tree,
        id: NodeId,
        geometry: ListGeometry,
        offset: f64,
    ) -> Vec<(NodeId, u8)> {
        let bounded = self
            .row_work
            .admitted
            .get(&id)
            .is_some_and(|rows| rows.len() == MAX_ADMITTED_ROWS);
        if bounded {
            return self.measured_candidates(tree, id, geometry, offset);
        }
        let key = window_key(tree, id, geometry, offset, self.focus.reveal);
        let index = self
            .list_indices
            .get(&id)
            .unwrap_or_else(|| unreachable!("list index"));
        if let Some(cached) = index.cached_window(key) {
            #[cfg(test)]
            {
                debug_assert_eq!(
                    cached,
                    self.measured_candidates(tree, id, geometry, offset),
                    "a cached window order matches a fresh one"
                );
            }
            return cached.to_vec();
        }
        let candidates = self.measured_candidates(tree, id, geometry, offset);
        self.list_indices
            .get_mut(&id)
            .unwrap_or_else(|| unreachable!("list index"))
            .cache_window(key, candidates.clone());
        candidates
    }

    /// A bounded viewport-first cursor skips zero-extent subtrees in logarithmic work.
    /// Each row costs one metrics query when its cursor reaches it, so an order of k
    /// rows makes O(k) index queries; a full admission is ranked by `admitted_order`.
    fn measured_candidates(
        &self,
        tree: &Tree,
        id: NodeId,
        geometry: ListGeometry,
        offset: f64,
    ) -> Vec<(NodeId, u8)> {
        let index = self
            .list_indices
            .get(&id)
            .unwrap_or_else(|| unreachable!("list index"));
        #[cfg(test)]
        let walks = RowIndex::prefix_walks();
        let candidates = self.candidate_order(tree, id, index, geometry, offset);
        #[cfg(test)]
        {
            let full = self
                .row_work
                .admitted
                .get(&id)
                .map(HashSet::len)
                .filter(|&rows| rows == MAX_ADMITTED_ROWS);
            let work = self.row_work.candidate_orders.get();
            self.row_work.candidate_orders.set(CandidateOrderWork {
                orders: work.orders + 1,
                full: work.full + usize::from(full.is_some()),
                rows: work.rows + full.unwrap_or(candidates.len()),
                prefix_walks: work.prefix_walks + (RowIndex::prefix_walks() - walks),
            });
            debug_assert_eq!(
                candidates,
                self.measured_candidates_reference(tree, id, geometry, offset),
                "a candidate order matches the reference order"
            );
        }
        candidates
    }

    /// The order `measured_candidates` returns, without its test-build accounting.
    fn candidate_order(
        &self,
        tree: &Tree,
        id: NodeId,
        index: &RowIndex,
        geometry: ListGeometry,
        offset: f64,
    ) -> Vec<(NodeId, u8)> {
        let bounds = measured_bounds(index, geometry, offset);
        if bounds.is_empty() {
            return Vec::new();
        }
        let mut candidates = Vec::new();
        let mut selected = HashSet::new();
        let focus_row = list_row_of(tree, id, self.focus.reveal);
        let anchor = index.seek(offset, geometry.gap, f64::from(geometry.start));
        let center = anchor.or_else(|| index.select(bounds.start));
        if let Some(admitted) = self
            .row_work
            .admitted
            .get(&id)
            .filter(|rows| rows.len() == MAX_ADMITTED_ROWS)
        {
            return admitted_order(
                index,
                admitted,
                &AdmittedWindow {
                    bounds,
                    geometry,
                    offset,
                    focus_row,
                    anchor,
                },
            );
        }
        let mut append = |row, priority| {
            if bounds.contains(&index.rank(row)) && selected.insert(row) {
                candidates.push((row, priority));
            }
        };
        if let Some(row) = focus_row {
            append(row, 0);
        }
        if let Some(row) = anchor {
            append(row, 1);
        }
        // A cursor row inside the bounds with its distance from the viewport. Index
        // state and the offset are fixed for this call, so each is computed once.
        let reach = |row: Option<NodeId>| {
            row.and_then(|row| {
                let metrics = index
                    .row_metrics(row, geometry.gap, f64::from(geometry.start))
                    .unwrap_or_else(|| unreachable!("cursors visit indexed rows"));
                bounds
                    .contains(&metrics.rank)
                    .then(|| (row, viewport_distance(index, metrics, geometry, offset)))
            })
        };
        let mut right = reach(center);
        let mut left = reach(center.and_then(|row| index.positive_neighbor(row, false)));
        while candidates.len() < MAX_ADMITTED_ROWS {
            let (row, distance) = match (left, right) {
                (None, None) => break,
                (Some(before), Some(after)) if before.1 < after.1 => {
                    left = reach(index.positive_neighbor(before.0, false));
                    before
                }
                (_, Some(after)) => {
                    right = reach(index.positive_neighbor(after.0, true));
                    after
                }
                (Some(before), None) => {
                    left = reach(index.positive_neighbor(before.0, false));
                    before
                }
            };
            let priority = if distance == 0.0 { 2 } else { 3 };
            if selected.insert(row) {
                candidates.push((row, priority));
            }
        }
        candidates
    }

    /// `measured_candidates` as first written, querying the index for both cursors
    /// on every step and for both rows on every comparison; test builds check every
    /// order against it.
    #[cfg(test)]
    fn measured_candidates_reference(
        &self,
        tree: &Tree,
        id: NodeId,
        geometry: ListGeometry,
        offset: f64,
    ) -> Vec<(NodeId, u8)> {
        let index = self
            .list_indices
            .get(&id)
            .unwrap_or_else(|| unreachable!("list index"));
        let bounds = measured_bounds(index, geometry, offset);
        if bounds.is_empty() {
            return Vec::new();
        }
        let mut candidates = Vec::new();
        let mut selected = HashSet::new();
        let focus_row = list_row_of(tree, id, self.focus.reveal);
        let anchor = index.seek(offset, geometry.gap, f64::from(geometry.start));
        let center = anchor.or_else(|| index.select(bounds.start));
        let mut append = |row, priority| {
            if bounds.contains(&index.rank(row)) && selected.insert(row) {
                candidates.push((row, priority));
            }
        };
        if let Some(row) = focus_row {
            append(row, 0);
        }
        if let Some(row) = anchor {
            append(row, 1);
        }
        let distance = |row| {
            let start = row_start(index, row, geometry);
            let end = start + row_extent(index, row, geometry);
            (offset - end)
                .max(start - offset - f64::from(geometry.viewport))
                .max(0.0)
        };
        if let Some(admitted) = self
            .row_work
            .admitted
            .get(&id)
            .filter(|rows| rows.len() == MAX_ADMITTED_ROWS)
        {
            let mut bounded: Vec<_> = admitted
                .iter()
                .copied()
                .filter(|&row| {
                    index
                        .row_info(row)
                        .is_some_and(|(visible, extent)| visible && extent > 0.0)
                        && bounds.contains(&index.rank(row))
                })
                .map(|row| {
                    (
                        row,
                        if Some(row) == focus_row {
                            0
                        } else if Some(row) == anchor {
                            1
                        } else if distance(row) == 0.0 {
                            2
                        } else {
                            3
                        },
                    )
                })
                .collect();
            bounded.sort_by(|&(left, left_priority), &(right, right_priority)| {
                left_priority
                    .cmp(&right_priority)
                    .then_with(|| distance(left).total_cmp(&distance(right)))
                    .then_with(|| index.rank(left).cmp(&index.rank(right)))
            });
            return bounded;
        }
        let mut right = center;
        let mut left = center.and_then(|row| index.positive_neighbor(row, false));
        while candidates.len() < MAX_ADMITTED_ROWS {
            right = right.filter(|&row| bounds.contains(&index.rank(row)));
            left = left.filter(|&row| bounds.contains(&index.rank(row)));
            let row = match (left, right) {
                (None, None) => break,
                (Some(before), Some(after)) if distance(before) < distance(after) => {
                    left = index.positive_neighbor(before, false);
                    before
                }
                (_, Some(after)) => {
                    right = index.positive_neighbor(after, true);
                    after
                }
                (Some(before), None) => {
                    left = index.positive_neighbor(before, false);
                    before
                }
            };
            let priority = if distance(row) == 0.0 { 2 } else { 3 };
            if selected.insert(row) {
                candidates.push((row, priority));
            }
        }
        candidates
    }

    /// Places list `slot`'s ready rows, unless `PlacementMemo` shows that this pass
    /// already placed them from the same inputs. Test builds place anyway and assert
    /// that the skipped placement would have changed nothing.
    fn place_measured_window(
        &mut self,
        tree: &Tree,
        slot: Slot,
        geometry: ListGeometry,
        window: &Window,
    ) {
        let id = self.nodes.get(slot).id;
        let offset = main_axis(self.list_offset(id), geometry.axis);
        let inputs = self.placement_inputs(tree, id, geometry, offset);
        let unchanged = self.placements.placed.get(&id).is_some_and(|placed| {
            Some(placed.inputs) == inputs && (self.row_phase < 3 || placed.settled)
        });
        if unchanged {
            #[cfg(test)]
            self.verify_skipped_placement(tree, slot, geometry, window);
            return;
        }
        let settled = self.place_window_rows(tree, slot, geometry, offset, window);
        self.placements.touch();
        // Recomputed after the bump, so the next phase compares against this state.
        match self.placement_inputs(tree, id, geometry, offset) {
            Some(inputs) => {
                self.placements
                    .placed
                    .insert(id, Placed { inputs, settled });
            }
            None => {
                self.placements.placed.remove(&id);
            }
        }
    }

    /// Everything a placement of list `id` at `offset` reads besides admission, or
    /// nothing when admission is full and so no placement may be skipped.
    fn placement_inputs(
        &self,
        tree: &Tree,
        id: NodeId,
        geometry: ListGeometry,
        offset: f64,
    ) -> Option<PlacementInputs> {
        if self
            .row_work
            .admitted
            .get(&id)
            .is_some_and(|rows| rows.len() == MAX_ADMITTED_ROWS)
        {
            return None;
        }
        let index = self
            .list_indices
            .get(&id)
            .unwrap_or_else(|| unreachable!("list index"));
        Some(PlacementInputs {
            epoch: self.placements.epoch,
            revision: index.revision(),
            key: window_key(tree, id, geometry, offset, self.focus.reveal),
            geometry: geometry.bits(),
        })
    }

    /// Runs a placement the memo skipped and asserts it changed nothing.
    #[cfg(test)]
    fn verify_skipped_placement(
        &mut self,
        tree: &Tree,
        slot: Slot,
        geometry: ListGeometry,
        window: &Window,
    ) {
        let id = self.nodes.get(slot).id;
        let snapshot = |renderer: &Self| {
            let state = renderer.nodes.get(slot);
            (
                state.children.clone(),
                state
                    .children
                    .iter()
                    .map(|&row| {
                        renderer
                            .layout
                            .forced_row_bounds(renderer.nodes.get(row).layout)
                    })
                    .collect::<Vec<_>>(),
                renderer.row_work.admitted.get(&id).map(HashSet::len),
                renderer.measurement_pending,
            )
        };
        let before = snapshot(self);
        let offset = main_axis(self.list_offset(id), geometry.axis);
        self.place_window_rows(tree, slot, geometry, offset, window);
        assert!(
            before == snapshot(self),
            "a skipped placement must be a no-op"
        );
        self.placements.skipped += 1;
    }

    /// Places the ready rows of list `slot` at `offset` and, in the final phase,
    /// releases the rest. Returns whether the window is settled (see `Placed`).
    fn place_window_rows(
        &mut self,
        tree: &Tree,
        slot: Slot,
        geometry: ListGeometry,
        offset: f64,
        window: &Window,
    ) -> bool {
        let id = self.nodes.get(slot).id;
        let candidates = self.window_candidates(tree, id, geometry, offset);
        let mut ready = Vec::new();
        let mut settled = true;
        for (row_id, _) in candidates {
            if !self.row_work.admit(id, row_id) {
                continue;
            }
            let index = self
                .list_indices
                .get(&id)
                .unwrap_or_else(|| unreachable!("list index"));
            let row = self.nodes.slot(row_id);
            if index.measured(row_id)
                && row.is_some_and(|row| !self.layout.dirty(self.nodes.get(row).layout))
            {
                ready.push(MeasuredPlacement {
                    row: row_id,
                    start: index.start(row_id, geometry.gap, f64::from(geometry.start)),
                    extent: row_extent(index, row_id, geometry),
                });
            } else {
                settled = false;
                if self.row_phase == 3 {
                    self.measurement_pending = true;
                }
            }
        }
        let mut wanted = HashSet::with_capacity(ready.len());
        wanted.extend(ready.iter().map(|placement| placement.row));
        for row in std::mem::take(&mut self.nodes.get_mut(slot).children) {
            if !wanted.contains(&self.nodes.get(row).id) {
                settled = false;
                if self.row_phase == 3 {
                    self.release_row(tree, row);
                } else {
                    self.nodes.get_mut(slot).children.push(row);
                }
            }
        }
        ready.sort_by(|left, right| left.start.total_cmp(&right.start));
        for placement in ready {
            let row = self
                .nodes
                .slot(placement.row)
                .unwrap_or_else(|| unreachable!("ready island exists"));
            let row_props =
                props(live(tree, placement.row)).unwrap_or_else(|| unreachable!("row props"));
            let effective =
                super::overlay::effective(row_props, self.activity(placement.row, row_props));
            let local = ListGeometry {
                extent: placement.extent,
                ..geometry
            }
            .row_placement(
                &effective,
                device_position(placement.start, offset, window.scale_factor()),
                window.scale_factor(),
            );
            self.layout
                .force_row_bounds(self.nodes.get(row).layout, local);
            self.nodes.get_mut(slot).children.push(row);
        }
        settled
    }

    /// The direct rows list `slot` publishes to assistive technology, in visible order:
    /// every row intersecting the viewport, one more on each side, and the row holding
    /// `focused` wherever it is. Rows starting beyond the content cap are never
    /// included; an empty viewport includes only the focused row. Costs one rank query
    /// for the realized window, one per row outside it and nothing per row count.
    ///
    /// The window's overscan rows are left out: the consumer filter drops every row
    /// outside a clipping list but the first on each side, so publishing them would
    /// cost a frame's work for nothing and hide the neighbours behind them.
    pub(super) fn accessible_rows(
        &self,
        tree: &Tree,
        slot: Slot,
        focused: Option<NodeId>,
    ) -> AccessibleRows {
        let geometry = self.list_geometry(tree, slot, self.scale.unwrap_or(1.0));
        let state = self.nodes.get(slot);
        if let Some(logical) = self.windowed_lists.get(&state.id) {
            let offset = main_axis(self.list_offset(state.id), geometry.axis);
            return self
                .accessible_windowed_rows(tree, state.id, logical, geometry, offset, focused);
        }
        self.accessible_mounted_rows(tree, slot, focused, geometry)
    }

    fn accessible_mounted_rows(
        &self,
        tree: &Tree,
        slot: Slot,
        focused: Option<NodeId>,
        geometry: ListGeometry,
    ) -> AccessibleRows {
        let scale = self.scale.unwrap_or(1.0);
        let state = self.nodes.get(slot);
        let index = self
            .list_indices
            .get(&state.id)
            .unwrap_or_else(|| unreachable!("list index"));
        let offset = main_axis(self.list_offset(state.id), geometry.axis);
        // `layout_list` realizes a run of consecutive visible ranks in order, so one
        // rank query places the whole window.
        let window = &state.children;
        let window_start = window
            .first()
            .map_or(0, |&row| index.rank(self.nodes.get(row).id));
        let span = if geometry.viewport <= 0.0 {
            0..0
        } else if geometry.estimated {
            let in_view = measured_bounds(
                index,
                ListGeometry {
                    overscan: 0.0,
                    ..geometry
                },
                offset,
            );
            in_view.start.saturating_sub(1)..in_view.end.saturating_add(1).min(geometry.count)
        } else {
            let (first, last) = geometry.rank_span(offset, 0.0);
            // Finite nonnegative ranks are bounded by the visible row count.
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            let (first, last) = (first as usize, last as usize);
            first.saturating_sub(1)..last.saturating_add(1).min(geometry.count)
        };
        let focused = focused
            .filter(|&row| {
                let visible = index.row_info(row).is_some_and(|(visible, _)| visible);
                debug_assert!(visible, "hiding a row clears focus inside it");
                visible
            })
            .map(|row| (index.rank(row), row))
            .filter(|(rank, _)| !span.contains(rank));
        let mut rows = Vec::with_capacity(span.len() + 1);
        let mut publish = |rank: usize, known: Option<NodeId>| {
            let id = known
                .or_else(|| index.select(rank))
                .unwrap_or_else(|| unreachable!("ranks below the visible count select a row"));
            let position = row_start(index, id, geometry);
            if position >= geometry.length {
                return;
            }
            let realized = if geometry.estimated {
                // Admission leaves holes; a rank offset no longer identifies an island.
                self.nodes.slot(id)
            } else {
                rank.checked_sub(window_start)
                    .and_then(|place| window.get(place))
                    .copied()
            };
            if let Some(row) = realized {
                debug_assert_eq!(id, self.nodes.get(row).id);
                rows.push(AccessibleRow {
                    id,
                    position: rank + 1,
                    layout: RowGeometry::Realized(row),
                });
                return;
            }
            let row_props = props(live(tree, id)).unwrap_or_else(|| unreachable!("row props"));
            let effective = super::overlay::effective(row_props, self.activity(id, row_props));
            let row_geometry = ListGeometry {
                extent: row_extent(index, id, geometry),
                ..geometry
            };
            rows.push(AccessibleRow {
                id,
                position: rank + 1,
                layout: RowGeometry::Estimated(row_geometry.row_placement(
                    &effective,
                    device_position(position, offset, scale),
                    scale,
                )),
            });
        };
        if let Some((rank, row)) = focused.filter(|&(rank, _)| rank < span.start) {
            publish(rank, Some(row));
        }
        for rank in span.clone() {
            publish(rank, None);
        }
        if let Some((rank, row)) = focused.filter(|&(rank, _)| rank >= span.end) {
            publish(rank, Some(row));
        }
        AccessibleRows {
            visible: geometry.count,
            rows,
        }
    }

    /// Selects logical viewport ranks and their immediate neighbours without walking
    /// collapsed rows or the mounted reservoir.
    fn accessible_windowed_rows(
        &self,
        tree: &Tree,
        list: NodeId,
        logical: &Windowed,
        geometry: ListGeometry,
        offset: f64,
        focused: Option<NodeId>,
    ) -> AccessibleRows {
        let scale = self.scale.unwrap_or(1.0);
        let count = logical.rows.visible_count();
        let span = if geometry.viewport <= 0.0 || list_cross(geometry) <= 0.0 {
            0..0
        } else {
            let bounds =
                logical.point_range(geometry, offset, offset + f64::from(geometry.viewport));
            let rank_at = |row: u32| {
                if row == logical.rows.count() {
                    count
                } else {
                    core_invariant(logical.rows.rank(LogicalRow(row)))
                }
            };
            rank_at(bounds.start).saturating_sub(1)
                ..rank_at(bounds.end).saturating_add(1).min(count)
        };
        let mut ranks: Vec<_> = span.collect();
        if let Some(row) = focused.map(|id| {
            logical
                .identities
                .get(&id)
                .unwrap_or_else(|| unreachable!("focused direct rows are bound"))
        }) {
            let rank = core_invariant(logical.rows.rank(*row));
            if let Err(place) = ranks.binary_search(&rank) {
                ranks.insert(place, rank);
            }
        }
        let rows = ranks
            .into_iter()
            .filter_map(|rank| {
                let row = logical
                    .rows
                    .select(rank)
                    .unwrap_or_else(|| unreachable!("visible ranks select a logical row"));
                let start = row_start(&logical.rows, row, geometry);
                if start >= geometry.length {
                    return None;
                }
                let position = device_position(start, offset, scale);
                let mounted = logical.binding.slot(row).map(|slot| {
                    logical
                        .binding
                        .node(slot)
                        .unwrap_or_else(|| unreachable!("mounted slots name live nodes"))
                });
                let (id, layout) = if let Some(id) = mounted {
                    let layout = self.nodes.slot(id).map_or_else(
                        || {
                            let row_props =
                                props(live(tree, id)).unwrap_or_else(|| unreachable!("row props"));
                            let effective =
                                super::overlay::effective(row_props, self.activity(id, row_props));
                            RowGeometry::Estimated(
                                geometry.row_placement(&effective, position, scale),
                            )
                        },
                        RowGeometry::Realized,
                    );
                    (id, layout)
                } else {
                    (
                        list,
                        RowGeometry::Placeholder {
                            row,
                            placement: geometry.row_placement(
                                &tansy_core::Style::default(),
                                position,
                                scale,
                            ),
                        },
                    )
                };
                Some(AccessibleRow {
                    id,
                    position: rank as usize + 1,
                    layout,
                })
            })
            .collect();
        AccessibleRows {
            visible: count as usize,
            rows,
        }
    }

    /// Reveals a still-unmounted logical row. Delayed requests cannot address a row
    /// that has since mounted, collapsed, disappeared or become inaccessible.
    pub(super) fn reveal_placeholder(
        &mut self,
        tree: &Tree,
        list: NodeId,
        row: LogicalRow,
    ) -> bool {
        let Some(slot) = self.nodes.slot(list) else {
            return false;
        };
        let Some(logical) = self.windowed_lists.get(&list) else {
            return false;
        };
        if logical.binding.is_mounted(row)
            || !logical.rows.row_info(row).is_ok_and(|info| info.visible)
        {
            return false;
        }
        let geometry = self.list_geometry(tree, slot, self.scale.unwrap_or(1.0));
        let start = row_start(&logical.rows, row, geometry);
        if geometry.viewport <= 0.0 || list_cross(geometry) <= 0.0 || start >= geometry.length {
            return false;
        }
        let current = main_axis(self.list_offset(list), geometry.axis);
        let end = start + row_extent(&logical.rows, row, geometry);
        let desired = if start < current || end - start > f64::from(geometry.viewport) {
            start
        } else if end > current + f64::from(geometry.viewport) {
            end - f64::from(geometry.viewport)
        } else {
            current
        };
        let scroll = self
            .nodes
            .get_mut(slot)
            .scroll
            .as_deref_mut()
            .unwrap_or_else(|| unreachable!("lists scroll"));
        let mut delta = along(geometry.axis, current - desired);
        scroll.consume(&mut delta);
        // The arithmetic row has no core path; the list supplies the path through
        // outer scroll ancestors without changing keyboard focus.
        self.focus.reveal = Some(list);
        self.a11y_dirty = true;
        true
    }

    /// Lays out `row` at origin zero with the declared extent and list cross size.
    /// `position` is its viewport-relative main-axis placement in device pixels. The row's
    /// island is recomputed only when Taffy has it dirty, and only then are the paint
    /// order caches inside it invalidated.
    fn layout_row(
        &mut self,
        tree: &Tree,
        row: Slot,
        operation: RowLayout,
        geometry: ListGeometry,
        window: &Window,
    ) -> Option<f64> {
        self.placements.touch();
        self.counters.list_rows += 1;
        let scale = window.scale_factor();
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
        let horizontal = geometry.horizontal;
        let position = match operation {
            RowLayout::Place(position) => position,
            RowLayout::Measure => 0.0,
        };
        let local = geometry.row_placement(&effective, position, scale);
        if matches!(operation, RowLayout::Measure) {
            let cross = if horizontal {
                local.height
            } else {
                local.width
            };
            constrain_intrinsic_cross(&mut row_style, cross, horizontal);
            return Some(self.measure_row(row, row_style, cross, horizontal, window));
        }
        let layout::Placement { width, height, .. } = local;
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
        // Placement is independent of the island's style so wheel input preserves
        // Taffy's cached layout even at large logical prefixes.
        row_style.position = taffy::Position::Relative;
        row_style.inset = taffy::Rect::auto();
        self.place_row(row, row_style, local, geometry.estimated, window);
        None
    }

    fn place_row(
        &mut self,
        row: Slot,
        row_style: taffy::Style,
        local: layout::Placement,
        estimated: bool,
        window: &Window,
    ) {
        let node = self.nodes.get(row).layout;
        let scale = window.scale_factor();
        // An accepted intrinsic compute already produced the descendants' geometry.
        // Preserve it instead of doing a second definite-size layout in this pass.
        if estimated && !self.layout.dirty(node) && {
            let size = self.layout.placement(node);
            size.width.to_bits() == local.width.to_bits()
                && size.height.to_bits() == local.height.to_bits()
        } {
            self.layout.force_row_bounds(node, local);
            return;
        }
        self.layout.set_style(node, row_style);
        // The row's style fixes its available size, so a clean root's cached layout is
        // already the result: a new style, child list or text measure dirties it.
        if self.layout.dirty(node) {
            self.counters.layout_writes += 1;
            self.layout.compute_island(
                node,
                local.width,
                local.height,
                |TextLeaf(owner), known, available| {
                    self.nodes.get_mut(owner).measure(
                        known,
                        available,
                        scale,
                        window.text_system(),
                        &mut self.counters,
                    )
                },
            );
            self.invalidate_island_order(row);
        }
        self.layout.force_row_bounds(node, local);
    }

    fn measure_row(
        &mut self,
        row: Slot,
        row_style: taffy::Style,
        cross: f32,
        horizontal: bool,
        window: &Window,
    ) -> f64 {
        let node = self.nodes.get(row).layout;
        self.layout.set_style(node, row_style);
        self.counters.layout_writes += 1;
        let scale = window.scale_factor();
        let extent = self.layout.compute_intrinsic_island(
            node,
            cross,
            horizontal,
            scale,
            |TextLeaf(owner), known, available| {
                self.nodes.get_mut(owner).measure(
                    known,
                    available,
                    scale,
                    window.text_system(),
                    &mut self.counters,
                )
            },
        );
        self.invalidate_island_order(row);
        extent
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

struct MeasuredPlacement {
    row: NodeId,
    start: f64,
    extent: f64,
}

#[derive(Clone, Copy)]
enum RowLayout {
    Place(f32),
    Measure,
}

// Cross stretch matches fixed islands; authored main constraints and percentages
// remain intact because the estimate must never become a layout constraint.
fn constrain_intrinsic_cross(style: &mut taffy::Style, cross: f32, horizontal: bool) {
    if horizontal {
        style.size.height = taffy::Dimension::length(cross);
        style.min_size.height = taffy::LengthPercentageAuto::length(cross);
        style.max_size.height = style.min_size.height;
    } else {
        style.size.width = taffy::Dimension::length(cross);
        style.min_size.width = taffy::LengthPercentageAuto::length(cross);
        style.max_size.width = style.min_size.width;
    }
    style.margin = taffy::Rect::zero();
    style.position = taffy::Position::Relative;
    style.inset = taffy::Rect::auto();
}

/// What `admitted_order` ranks admitted rows against.
struct AdmittedWindow {
    bounds: std::ops::Range<usize>,
    geometry: ListGeometry,
    offset: f64,
    focus_row: Option<NodeId>,
    anchor: Option<NodeId>,
}

/// The candidate order of a list whose admission is full: its admitted rows that are
/// shown, positive and inside `bounds`, by priority, then viewport distance, then
/// rank. Each row's key is computed once from one index lookup and prefix walk, so a
/// full window costs O(k log n) index work instead of a comparator that walks the
/// index for both rows on each of O(k log k) comparisons. Ranks of shown rows are
/// distinct, so the keys are totally ordered and the order matches the comparator's.
fn admitted_order(
    index: &RowIndex,
    admitted: &HashSet<NodeId>,
    window: &AdmittedWindow,
) -> Vec<(NodeId, u8)> {
    let geometry = window.geometry;
    let mut keyed: Vec<_> = admitted
        .iter()
        .filter_map(|&row| {
            let metrics = index.row_metrics(row, geometry.gap, f64::from(geometry.start))?;
            if !(metrics.visible && metrics.extent > 0.0 && window.bounds.contains(&metrics.rank)) {
                return None;
            }
            let distance = viewport_distance(index, metrics, geometry, window.offset);
            let priority = if Some(row) == window.focus_row {
                0
            } else if Some(row) == window.anchor {
                1
            } else if distance == 0.0 {
                2
            } else {
                3
            };
            Some(AdmittedKey {
                row,
                priority,
                distance,
                rank: metrics.rank,
            })
        })
        .collect();
    keyed.sort_by(|left, right| {
        left.priority
            .cmp(&right.priority)
            .then_with(|| left.distance.total_cmp(&right.distance))
            .then_with(|| left.rank.cmp(&right.rank))
    });
    keyed
        .into_iter()
        .map(|key| (key.row, key.priority))
        .collect()
}

/// Only mounted spans produce derived nodes. Placeholder stretches are inert and
/// show the list background; they allocate no paint, hit or interaction state.
fn windowed_desired(
    state: &Windowed,
    geometry: ListGeometry,
    offset: f64,
    scale: f32,
) -> Vec<(NodeId, f32)> {
    if geometry.viewport <= 0.0 || list_cross(geometry) <= 0.0 {
        return Vec::new();
    }
    let lower = (offset - geometry.overscan).max(0.0);
    let upper = (offset + f64::from(geometry.viewport) + geometry.overscan).min(MAX_MAGNITUDE);
    let Some(first) = state
        .rows
        .seek(lower, geometry.gap, f64::from(geometry.start))
    else {
        return Vec::new();
    };
    let end = state
        .rows
        .seek(upper, geometry.gap, f64::from(geometry.start))
        .map_or(state.rows.count(), |row| {
            row.0 + u32::from(row_start(&state.rows, row, geometry) < upper)
        });
    let spans = core_invariant(state.rows.spans(&state.binding, first..LogicalRow(end)));
    let mut desired = Vec::new();
    for span in spans {
        #[cfg(test)]
        WINDOW_SPANS.with(|work| work.set(work.get() + 1));
        if let RowSpan::Mounted { row, slot } = span {
            let position = row_start(&state.rows, row, geometry);
            if position >= upper || position >= geometry.length {
                break;
            }
            if core_invariant(state.rows.row_info(row)).visible {
                let id = state
                    .binding
                    .node(slot)
                    .unwrap_or_else(|| unreachable!("mounted spans name bound slots"));
                desired.push((id, device_position(position, offset, scale)));
            }
        }
    }
    desired
}

/// How far outside the viewport at `offset` a row lies, zero when it intersects it;
/// bit-identical to computing it from `row_start` and `row_extent`.
fn viewport_distance(
    index: &RowIndex,
    metrics: RowMetrics,
    geometry: ListGeometry,
    offset: f64,
) -> f64 {
    let (start, extent) = match index.mode {
        ExtentMode::Fixed(_) => (
            f64::from(geometry.start) + count_points(metrics.rank) * geometry.stride,
            geometry.extent,
        ),
        ExtentMode::Estimated(_) => (metrics.start, metrics.extent),
    };
    (offset - (start + extent))
        .max(start - offset - f64::from(geometry.viewport))
        .max(0.0)
}

/// One admitted row's sort key; see `admitted_order`.
struct AdmittedKey {
    row: NodeId,
    priority: u8,
    distance: f64,
    rank: usize,
}

/// Index work of this frame's candidate orders, for complexity tests.
#[cfg(test)]
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct CandidateOrderWork {
    /// Orders computed.
    pub(crate) orders: usize,
    /// Orders of a list whose admission was full.
    pub(crate) full: usize,
    /// Rows each order considered, summed: the admitted rows of a full admission,
    /// otherwise the rows it returned.
    pub(crate) rows: usize,
    /// Index prefix walks those orders made, the reference check excluded.
    pub(crate) prefix_walks: usize,
}

/// The inputs outside the index of list `id`'s candidate order at `offset`, with
/// `reveal` the pending focus reveal target.
fn window_key(
    tree: &Tree,
    id: NodeId,
    geometry: ListGeometry,
    offset: f64,
    reveal: Option<NodeId>,
) -> WindowKey {
    WindowKey {
        offset: offset.to_bits(),
        gap: geometry.gap.to_bits(),
        padding_start: geometry.start.to_bits(),
        viewport: geometry.viewport.to_bits(),
        overscan: geometry.overscan.to_bits(),
        measurable: list_cross(geometry) > 0.0,
        focus_row: list_row_of(tree, id, reveal),
    }
}

/// Uncapped logical start of `row`, which `index` holds: rank arithmetic in fixed
/// mode, the index's prefix sums in estimated mode. Generic so mounted (`RowIndex`)
/// and windowed (`LogicalRows`) lists share one monomorphized placement rule.
fn row_start<R: ListRows>(index: &R, row: R::Key, geometry: ListGeometry) -> f64 {
    debug_assert!(
        index
            .records_estimated()
            .is_none_or(|estimated| estimated == geometry.estimated),
        "list geometry was read with another index mode"
    );
    if geometry.estimated {
        index.start(row, geometry.gap, f64::from(geometry.start))
    } else {
        f64::from(geometry.start) + count_points(index.rank(row)) * geometry.stride
    }
}

/// Layout extent of `row`, which `index` holds: `item_extent` in fixed mode, the
/// retained extent in estimated mode.
fn row_extent<R: ListRows>(index: &R, row: R::Key, geometry: ListGeometry) -> f64 {
    debug_assert!(
        index
            .records_estimated()
            .is_none_or(|estimated| estimated == geometry.estimated),
        "list geometry was read with another index mode"
    );
    if geometry.estimated {
        index.extent(row)
    } else {
        geometry.extent
    }
}

fn measured_bounds(
    index: &RowIndex,
    geometry: ListGeometry,
    offset: f64,
) -> std::ops::Range<usize> {
    if geometry.viewport <= 0.0 || list_cross(geometry) <= 0.0 {
        return 0..0;
    }
    let lower = (offset - geometry.overscan).max(0.0);
    let upper = (offset + f64::from(geometry.viewport) + geometry.overscan).min(MAX_MAGNITUDE);
    let Some(first) = index.seek(lower, geometry.gap, f64::from(geometry.start)) else {
        return 0..0;
    };
    if row_start(index, first, geometry) >= upper {
        return 0..0;
    }
    let last = index
        .seek(upper, geometry.gap, f64::from(geometry.start))
        .map_or(index.len(), |row| {
            index.rank(row) + usize::from(row_start(index, row, geometry) < upper)
        });
    index.rank(first)..last
}

/// What a list publishes to assistive technology; see `Renderer::accessible_rows`.
pub(super) struct AccessibleRows {
    /// Visible rows, hidden ones excluded and rows beyond the content cap included.
    pub(super) visible: usize,
    /// Published rows in visible order.
    pub(super) rows: Vec<AccessibleRow>,
}

/// One direct row a list publishes.
pub(super) struct AccessibleRow {
    pub(super) id: NodeId,
    /// One-based visible rank: hidden rows before it do not count.
    pub(super) position: usize,
    pub(super) layout: RowGeometry,
}

/// Where a published row's geometry comes from.
pub(super) enum RowGeometry {
    /// The row is in the realized window, laid out with its whole subtree.
    Realized(Slot),
    /// An unmounted logical row, with no core identity or semantic subtree.
    Placeholder {
        row: LogicalRow,
        placement: layout::Placement,
    },
    /// The row has no layout. Its box comes from index arithmetic, in device pixels
    /// relative to the list's border box, exactly where `layout_list` would place it.
    Estimated(layout::Placement),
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
    /// Rows take their extents from the prefix index (estimated mode). Equals the
    /// mode of the index the geometry was read with, which only a commit changes, so
    /// geometry-generic helpers can branch on it instead of the index type's mode.
    estimated: bool,
}

impl ListGeometry {
    /// Every field's bits, so equal arrays mean bit-identical geometry.
    fn bits(&self) -> [u64; GEOMETRY_BITS] {
        let Self {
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
            estimated,
        } = *self;
        let rect = |rect: taffy::Rect<f32>| {
            [rect.left, rect.right, rect.top, rect.bottom].map(|side| u64::from(side.to_bits()))
        };
        let [padding_left, padding_right, padding_top, padding_bottom] = rect(padding);
        let [border_left, border_right, border_top, border_bottom] = rect(border);
        [
            u64::from(axis == ListAxis::Horizontal),
            u64::from(horizontal),
            u64::from(placement.x.to_bits()),
            u64::from(placement.y.to_bits()),
            u64::from(placement.width.to_bits()),
            u64::from(placement.height.to_bits()),
            padding_left,
            padding_right,
            padding_top,
            padding_bottom,
            border_left,
            border_right,
            border_top,
            border_bottom,
            u64::from(viewport.to_bits()),
            u64::from(start.to_bits()),
            u64::from(end.to_bits()),
            gap.to_bits(),
            extent.to_bits(),
            stride.to_bits(),
            u64::try_from(count).unwrap_or(u64::MAX),
            length.to_bits(),
            overscan.to_bits(),
            u64::from(estimated),
        ]
    }

    /// Fractional visible ranks `[first, last)` of the rows intersecting the viewport
    /// at logical `offset`, extended by `overscan` points on both sides, clamped to
    /// the visible row count. Rows past the content cap are still inside the span;
    /// callers stop at `length`.
    fn rank_span(&self, offset: f64, overscan: f64) -> (f64, f64) {
        let lower = (offset - overscan - f64::from(self.start) - self.extent) / self.stride;
        let upper =
            ((offset + f64::from(self.viewport)) + overscan - f64::from(self.start)) / self.stride;
        let first = (lower.floor().max(-1.0) + 1.0).min(count_points(self.count));
        let last = upper.ceil().max(0.0).min(count_points(self.count));
        (first, last)
    }

    /// Device-pixel box of a row with effective style `row` at viewport-relative
    /// device `position`, relative to the list's border box: the declared extent on
    /// the main axis, the content box less the row's cross-axis margins across it.
    fn row_placement(
        &self,
        row: &tansy_core::Style,
        position: f32,
        scale: f32,
    ) -> layout::Placement {
        let Self {
            horizontal,
            placement,
            padding,
            border,
            extent,
            ..
        } = *self;
        let (before, after) = row.margin.map_or((0.0, 0.0), |margin| {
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
        let cross_start = crate::style::number(before) * scale;
        if horizontal {
            layout::Placement {
                x: border.left + position,
                y: border.top + padding.top + cross_start,
                width: main,
                height: cross,
            }
        } else {
            layout::Placement {
                x: border.left + padding.left + cross_start,
                y: border.top + position,
                width: cross,
                height: main,
            }
        }
    }
}

/// Viewport-relative main-axis placement in device pixels of a row starting at logical
/// `position`, with the list at logical `offset`.
fn device_position(position: f64, offset: f64, scale: f32) -> f32 {
    crate::style::number((position - offset) * f64::from(scale))
}

/// Exclusive native interpretation of a validated list declaration.
fn list_mode(node: NodeRef<'_>) -> ExtentMode {
    match props(node)
        .and_then(|props| props.list.as_deref())
        .unwrap_or_else(|| unreachable!("indexed nodes are lists"))
        .extent
    {
        tansy_core::ListExtent::Fixed(value) => ExtentMode::Fixed(value.get()),
        tansy_core::ListExtent::Estimated(value) => ExtentMode::Estimated(value.get()),
    }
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

fn inherited_metrics(style: &tansy_core::Style) -> tansy_core::Style {
    tansy_core::Style {
        font_size: style.font_size,
        font_weight: style.font_weight,
        line_height: style.line_height,
        ..tansy_core::Style::default()
    }
}

fn list_cross(geometry: ListGeometry) -> f32 {
    let ListGeometry {
        horizontal,
        placement,
        padding,
        border,
        ..
    } = geometry;
    if horizontal {
        placement.height - padding.top - padding.bottom - border.top - border.bottom
    } else {
        placement.width - padding.left - padding.right - border.left - border.right
    }
}

fn row_cross(geometry: ListGeometry, style: &tansy_core::Style, scale: f32) -> f32 {
    let placement = geometry.row_placement(style, 0.0, scale);
    if geometry.horizontal {
        placement.height
    } else {
        placement.width
    }
}

/// The direct row of `list` that holds `target`, if `list` holds it at all.
fn list_row_of(tree: &Tree, list: NodeId, target: Option<NodeId>) -> Option<NodeId> {
    let mut child = live(tree, target?);
    while let Some(parent) = child.parent() {
        if parent.id() == list {
            return Some(child.id());
        }
        child = parent;
    }
    None
}

#[cfg(test)]
mod measurement_tests {
    use super::*;

    #[test]
    fn surface_tokens_are_shared_and_admission_is_per_list() -> Result<(), tansy_core::ValueError> {
        let mut budget = RowWorkBudget::default();
        for index in 0..512 {
            assert!(budget.admit(NodeId::new(1)?, NodeId::new(index + 10)?));
        }
        assert!(!budget.admit(NodeId::new(1)?, NodeId::new(999)?));
        assert!(budget.admit(NodeId::new(2)?, NodeId::new(999)?));
        for _ in 0..32 {
            assert!(budget.take());
        }
        assert!(!budget.take());
        assert!(!budget.take());
        Ok(())
    }
}

#[cfg(test)]
mod geometry_tests {
    // Expected values are short dyadic sums, so float equality is exact by design.
    #![allow(clippy::float_cmp)]
    use super::super::list_logical::{LogicalRow, LogicalRows, LogicalRowsError};
    use super::*;

    const GAP: f64 = 4.0;
    const PADDING: f32 = 8.0;
    const ITEM: f64 = 20.0;

    fn geometry(estimated: bool) -> ListGeometry {
        let none = taffy::Rect {
            left: 0.0,
            right: 0.0,
            top: 0.0,
            bottom: 0.0,
        };
        ListGeometry {
            axis: ListAxis::Vertical,
            horizontal: false,
            placement: layout::Placement {
                x: 0.0,
                y: 0.0,
                width: 100.0,
                height: 100.0,
            },
            padding: none,
            border: none,
            viewport: 100.0,
            start: PADDING,
            end: 0.0,
            gap: GAP,
            extent: ITEM,
            stride: ITEM + GAP,
            count: 0,
            length: 0.0,
            overscan: 0.0,
            estimated,
        }
    }

    /// Hidden rows, and estimated-mode extents, of the shared row model.
    fn model() -> Vec<(bool, f64)> {
        (0..40)
            .map(|row| (row % 7 != 3, 10.0 + f64::from(row % 5) * 2.5))
            .collect()
    }

    fn id(row: u32) -> NodeId {
        NodeId::new(u64::from(row) + 2).unwrap_or_else(|_| unreachable!("bounded test id"))
    }

    fn logical(estimated: bool) -> Result<LogicalRows, LogicalRowsError> {
        let model = model();
        let count = u32::try_from(model.len()).unwrap_or_else(|_| unreachable!("40 rows"));
        let mut rows = LogicalRows::new(count, ITEM)?;
        for (row, &(visible, extent)) in (0..).zip(&model) {
            if estimated {
                rows.set_extent(LogicalRow(row), extent)?;
            }
            rows.set_collapsed(LogicalRow(row), !visible)?;
        }
        Ok(rows)
    }

    fn mounted(estimated: bool) -> RowIndex {
        let mut index =
            RowIndex::build_extents((0..).zip(model()).map(|(row, (visible, extent))| {
                (id(row), visible, if estimated { extent } else { ITEM })
            }));
        index.mode = if estimated {
            ExtentMode::Estimated(ITEM)
        } else {
            ExtentMode::Fixed(ITEM)
        };
        index
    }

    #[test]
    fn helpers_place_windowed_rows_as_mounted_rows_in_both_modes() -> Result<(), LogicalRowsError> {
        for estimated in [false, true] {
            let geometry = geometry(estimated);
            let rows = logical(estimated)?;
            let index = mounted(estimated);
            let mut expected_start = f64::from(PADDING);
            for (row, (visible, extent)) in (0..).zip(model()) {
                let extent = if estimated { extent } else { ITEM };
                let logical_start = row_start(&rows, LogicalRow(row), geometry);
                assert_eq!(
                    logical_start, expected_start,
                    "row {row} estimated {estimated}"
                );
                assert_eq!(row_start(&index, id(row), geometry), expected_start);
                assert_eq!(row_extent(&rows, LogicalRow(row), geometry), extent);
                assert_eq!(row_extent(&index, id(row), geometry), extent);
                // Fixed rank arithmetic and the logical index's own sums agree.
                assert_eq!(
                    rows.start(LogicalRow(row), GAP, f64::from(PADDING))?,
                    expected_start
                );
                if visible {
                    expected_start += extent + GAP;
                }
            }
        }
        Ok(())
    }

    #[test]
    fn fixed_mode_ignores_remembered_extents_and_estimated_mode_reads_them()
    -> Result<(), LogicalRowsError> {
        let mut rows = LogicalRows::new(4, ITEM)?;
        rows.set_extent(LogicalRow(0), 50.0)?;
        rows.set_extent(LogicalRow(2), 30.0)?;
        let fixed = geometry(false);
        let estimated = geometry(true);
        assert_eq!(row_extent(&rows, LogicalRow(2), fixed), ITEM);
        assert_eq!(
            row_start(&rows, LogicalRow(2), fixed),
            8.0 + 2.0 * (ITEM + GAP)
        );
        assert_eq!(row_extent(&rows, LogicalRow(2), estimated), 30.0);
        assert_eq!(
            row_start(&rows, LogicalRow(2), estimated),
            8.0 + 50.0 + GAP + ITEM + GAP
        );
        Ok(())
    }
}
