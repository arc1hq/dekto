//! Fixed and intrinsically measured row windows with keyed scroll anchoring.
//! Geometry never walks omitted rows.
use super::layout::{self, TextLeaf};
use super::list_anchor::{self as anchor, Change, Configuration, Mode, Position, Shape};
use super::list_binding::{MountedSlot, RowSpan, RunBinding};
use super::list_index::{Constraints, ExtentMode, ListRows, RowMetrics, WindowKey};
use super::list_logical::{
    LIST_REMEMBERED_BYTES, LogicalRow, LogicalRows, Mapped, SURFACE_REMEMBERED_BYTES, Splice,
    SpliceMap,
};
use super::nodes::{Content, Slot};
use super::scroll::LogicalAxes;
use super::{Pending, Renderer, Role, live, props};
use gpui::Window;
use std::collections::{HashMap, HashSet, VecDeque};
use tansy_core::{ListAxis, NodeId, NodeMap, NodeRef, Tree};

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
    sticky_phase: bool,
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
            sticky_phase: false,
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

    fn final_phase(&self) -> u8 {
        if self.sticky_phase { 4 } else { 3 }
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
/// Invalidation: an entry is reused only while (1) it is still present: the rules
/// below drop it whenever the slots, Taffy dirtiness, forced row bounds or
/// remembered extents it read may have changed; (2) the index `revision` is
/// unchanged, so visibility, extents and measurement validity are; (3) the window
/// key and list geometry bits are equal; and (4) admission is not full, since full
/// admission changes the candidate order. Entries live for one pass. The final phase
/// also releases rows and requests continuations, so it skips only after a placement
/// that kept no stale row and found every admitted row ready.
///
/// A placement of list L reads only L's own rows (their slots, dirtiness and forced
/// bounds), L's children and admission, and, when windowed, L's remembered extents.
/// The tree is immutable during a pass and `convert_styles` runs before it, so inside
/// a pass these change only through the events below, each of which drops exactly the
/// entries that can read what it changed:
///
/// - Realizing, laying out or releasing a row of L, and executing L's placement
///   (which forces its rows' bounds), change derived state of L's rows only: a
///   realization stops at nested lists and every row is its own Taffy root, so no
///   other list's row is created, dirtied or cleaned. They drop L's entry, and the
///   entry of every list enclosing L, because L's rows are derived descendants of an
///   enclosing list's row; that keeps the enclosing placement from trusting a row
///   whose subtree just changed.
/// - Releasing a row also retires every list nested inside it together with that
///   list's rows, so it drops the entry of each list it retires as well.
/// - Surface-cap eviction from list L changes only L's remembered extents, which no
///   other placement reads, so it drops L's entry alone.
///
/// Placing two sibling lists therefore leaves each other's entries in place. Outside
/// a pass, row work drops every entry instead: commit-time releases may run while a
/// moved row's former parent is already retired, so no parent chain is read there.
#[derive(Default)]
pub(super) struct PlacementMemo {
    placed: HashMap<NodeId, Placed>,
    /// A `layout_list_set` pass is running.
    in_pass: bool,
    /// Nearest enclosing list of each list that row work touched in this pass. The
    /// tree is immutable during a pass, so a list's enclosing list is too.
    enclosing: HashMap<NodeId, Option<NodeId>>,
    /// Placements skipped (and verified as no-ops) so far.
    #[cfg(test)]
    skipped: usize,
    #[cfg(test)]
    sticky_skipped: usize,
    #[cfg(test)]
    measurement_skipped: usize,
    #[cfg(test)]
    fast_admissions: usize,
    #[cfg(test)]
    reused_admissions: usize,
}

impl PlacementMemo {
    /// Starts a pass: no list has been placed in it yet.
    fn begin_pass(&mut self) {
        self.placed.clear();
        self.enclosing.clear();
        self.in_pass = true;
    }
}

/// Inputs of one executed placement; see `PlacementMemo`.
#[derive(Clone, Copy, PartialEq)]
struct PlacementInputs {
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

/// Logical rows are independent of the mounted reservoir. In measured mode `rows`
/// remembers every accepted measurement, mounted or not, until a splice removes the
/// row, an axis change or mode switch resets the list, or the remembered-extent caps
/// evict it; measurement validity (signature, attempted frame) lives in the
/// mounted-only `RowIndex`, so it costs nothing per unmounted row.
pub(super) struct Windowed {
    axis: ListAxis,
    pub(super) rows: LogicalRows,
    /// Remembered-extent cap of this list: `LIST_REMEMBERED_BYTES` outside tests.
    remembered_cap: usize,
    /// Leading row of the latest measurement pass, which surface-cap eviction keeps
    /// nearest. Splices do not remap it: it only orders what to forget first.
    leading: LogicalRow,
    binding: RunBinding,
    /// Bounded by mounted children, for focus/hit coordinate conversion only.
    identities: NodeMap<LogicalRow>,
    geometry: Option<anchor::Geometry>,
    config: WindowedConfig,
    direction: i8,
    shown: bool,
    request_viewport: f64,
    last_posted: Option<PostedRange>,
}

// Reservoir range history tracks geometry; sparse metadata identity lives on RowIndex.
#[derive(Clone, Copy, PartialEq)]
struct WindowedConfig {
    axis: ListAxis,
    extent: tansy_core::ListExtent,
    overscan: Option<tansy_core::Overscan>,
}

impl From<&tansy_core::ListConfig> for WindowedConfig {
    fn from(config: &tansy_core::ListConfig) -> Self {
        Self {
            axis: config.axis,
            extent: config.extent,
            overscan: config.overscan,
        }
    }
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
    fn new(config: WindowedConfig, count: u32) -> Self {
        Self {
            axis: config.axis,
            rows: core_invariant(LogicalRows::new(count, config.extent.get())),
            remembered_cap: LIST_REMEMBERED_BYTES,
            leading: LogicalRow(0),
            binding: core_invariant(RunBinding::new(0, &[], [])),
            identities: NodeMap::default(),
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
        pins: RequestPins,
        declaration: &tansy_core::ListRowsState,
        destination: Option<LogicalRow>,
        sticky: Option<&super::list_sticky::StickyIndex>,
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
        let governing = sticky.and_then(|index| index.active(LogicalRow(visible.start)));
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
        let std::ops::Range { start, end } =
            include_destination(start..end, destination, visible.start);
        let focus = pin_outside(pins.focus, start..end);
        let range = core_invariant(
            tansy_core::ListRange::new(declaration.revision(), start, end, focus)
                .and_then(|range| range.with_drag(pin_outside(pins.drag, start..end))),
        );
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
                .any(|run| run_needs_trim(*run, &trim, pins, governing))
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
                && last.range.drag() == range.drag()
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

/// Rows a range request keeps mounted beside its range: the row holding focus and the
/// source row of a reorder drag.
#[derive(Clone, Copy)]
struct RequestPins {
    focus: Option<LogicalRow>,
    drag: Option<LogicalRow>,
}

/// A pinned row the request must name because its range leaves it out.
fn pin_outside(row: Option<LogicalRow>, range: std::ops::Range<u32>) -> Option<u32> {
    row.map(|row| row.0).filter(|row| !range.contains(row))
}

fn run_needs_trim(
    run: tansy_core::ListRun,
    trim: &std::ops::Range<u32>,
    pins: RequestPins,
    governing: Option<LogicalRow>,
) -> bool {
    // Deliberate singleton pins do not enlarge the reservoir. A stale pin must
    // still trigger trimming when its ownership changes.
    let row = Some(LogicalRow(run.start));
    let pinned = run.count == 1 && (row == pins.focus || row == pins.drag || row == governing);
    !pinned && (run.start < trim.start || run.start + run.count > trim.end)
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

#[cfg(test)]
thread_local! {
    static SURFACE_CAP: std::cell::Cell<usize> = const { std::cell::Cell::new(SURFACE_REMEMBERED_BYTES) };
}

/// `SURFACE_REMEMBERED_BYTES`, which tests on this thread may lower.
fn surface_remembered_bytes() -> usize {
    #[cfg(test)]
    {
        SURFACE_CAP.with(std::cell::Cell::get)
    }
    #[cfg(not(test))]
    {
        SURFACE_REMEMBERED_BYTES
    }
}

/// How a commit's new `binding` changes collapse state, in ascending row order:
/// rows `old` mounted that survive `map` unmounted are uncollapsed (collapse is known
/// only while mounted), and every mounted row takes its node's hidden state. Also
/// returns the mounted-only node identities. O(old + new mounted rows).
fn rebind(
    tree: &Tree,
    old: &RunBinding,
    binding: &RunBinding,
    map: &SpliceMap,
    mut sticky: Option<&mut super::list_sticky::StickyIndex>,
) -> (Vec<(LogicalRow, bool)>, NodeMap<LogicalRow>) {
    let mut unmounted = Vec::new();
    for slot in 0..old.mounted() {
        let row = old
            .row(MountedSlot(slot))
            .unwrap_or_else(|| unreachable!("binding slots are dense"));
        if let Some(sticky) = &mut sticky {
            sticky.set_collapsed(row, false);
        }
        if let Mapped::Kept(mapped) = map.map_row(row)
            && !binding.is_mounted(mapped)
        {
            unmounted.push((mapped, false));
        }
    }
    let mut unmounted = unmounted.into_iter().peekable();
    let mut collapse_edits = Vec::new();
    let mut identities = NodeMap::default();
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
        let collapsed = props(live(tree, id)).is_some_and(|props| props.hidden);
        if let Some(sticky) = &mut sticky {
            sticky.set_collapsed(row, collapsed);
        }
        collapse_edits.push((row, collapsed));
    }
    collapse_edits.extend(unmounted);
    (collapse_edits, identities)
}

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

/// How a reveal moves one list along its main axis.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum ListReveal {
    /// Scroll to this logical offset; the current one when the target is in view.
    Offset(f64),
    /// The target lies in the header pinned at the current offset, presented
    /// `translation` logical points after its natural position. The offset stays, so
    /// the header is never scrolled back to its natural position.
    Pinned { translation: f64 },
}

/// The rule every reveal shares without sticky headers: a span that starts before
/// the viewport or is longer than it aligns its start, one that ends after it its end.
fn natural_reveal(start: f64, end: f64, current: f64, viewport: f64) -> f64 {
    if start < current || end - start > viewport {
        start
    } else if end > current + viewport {
        end - viewport
    } else {
        current
    }
}

/// Main-axis leading coordinate and length of a placement's clipped occupancy.
fn occupied_main(placement: super::list_sticky::StickyPlacement, horizontal: bool) -> (f64, f64) {
    let occupied = placement.occupied;
    if horizontal {
        (occupied.x, occupied.width)
    } else {
        (occupied.y, occupied.height)
    }
}

/// Natural start of logical `row`, mounted or not; metadata rows are validated.
fn logical_start(
    index: &RowIndex,
    windowed: Option<&Windowed>,
    row: LogicalRow,
    geometry: ListGeometry,
) -> f64 {
    windowed.map_or_else(
        || {
            let node = index
                .logical_node(row)
                .unwrap_or_else(|| unreachable!("mounted lists index every logical row"));
            row_start(index, node, geometry)
        },
        |state| row_start(&state.rows, row, geometry),
    )
}

/// Layout extent of logical `row`, mounted or not (remembered or estimated if not).
fn logical_extent(
    index: &RowIndex,
    windowed: Option<&Windowed>,
    row: LogicalRow,
    geometry: ListGeometry,
) -> f64 {
    windowed.map_or_else(
        || {
            let node = index
                .logical_node(row)
                .unwrap_or_else(|| unreachable!("mounted lists index every logical row"));
            row_extent(index, node, geometry)
        },
        |state| row_extent(&state.rows, row, geometry),
    )
}

/// Logical row of mounted direct row `id` of a windowed list.
fn bound_row(state: &Windowed, id: NodeId) -> LogicalRow {
    *state
        .identities
        .get(&id)
        .unwrap_or_else(|| unreachable!("core children are bound"))
}

/// Whether a windowed list's rows take measured extents (an estimate) or the
/// declared fixed extent.
fn measured_extent(extent: tansy_core::ListExtent) -> bool {
    matches!(extent, tansy_core::ListExtent::Estimated(_))
}

fn core_invariant<T, E: std::fmt::Display>(result: Result<T, E>) -> T {
    result.unwrap_or_else(|error| unreachable!("core validates logical rows at batch end: {error}"))
}

/// Index-space work of the latest `scroll_destination` on this test thread: logical
/// chunk steps, mounted prefix walks and sticky placement evaluations.
#[cfg(any(test, feature = "test-support"))]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct ScrollWork {
    pub(crate) chunk_steps: usize,
    pub(crate) prefix_walks: usize,
    pub(crate) placements: usize,
}

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    static SCROLL_WORK: std::cell::Cell<ScrollWork> = const {
        std::cell::Cell::new(ScrollWork { chunk_steps: 0, prefix_walks: 0, placements: 0 })
    };
    static SCROLL_PLACEMENTS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

// Each waiting request is one map value; keep it as small as core's target.
const _: () = assert!(size_of::<tansy_core::ScrollTarget>() <= 24);

impl super::focus::ScrollHold {
    /// The request this hold keeps solving.
    fn target(self) -> tansy_core::ScrollTarget {
        match self {
            Self::Index(target) => tansy_core::ScrollTarget::Index(target),
            Self::End => tansy_core::ScrollTarget::End,
        }
    }
}

impl Renderer {
    /// Records this commit's accepted `scroll_list` requests, latest per list, and
    /// drops waiting requests and settling holds the commit made stale. A request
    /// supersedes older native intents in its own list only: a pending or settling
    /// focus reveal of one of its rows, a Tab waiting on one of its rows and its hold.
    /// Keyboard focus itself never moves.
    pub(super) fn prepare_list_scrolls(&mut self, tree: &Tree, changes: &tansy_core::ChangeSet) {
        if !self.list_scrolls.is_empty() || !self.focus.scroll_holds.is_empty() {
            for id in &changes.destroyed {
                self.list_scrolls.remove(id);
                self.focus.scroll_holds.remove(id);
            }
            for change in &changes.live {
                // A `list` change may switch mode, axis or windowing, and a mounted
                // list's child change is a structural edit: keyed anchoring takes over.
                if change.list || (change.children && !self.windowed_lists.contains_key(&change.id))
                {
                    self.focus.scroll_holds.remove(&change.id);
                }
                if change.list && !self.lists.contains(&change.id) {
                    self.list_scrolls.remove(&change.id);
                }
            }
            for (id, _) in &changes.list_splices {
                self.focus.scroll_holds.remove(id);
            }
        }
        if changes.list_scrolls.is_empty() {
            return;
        }
        // A scroll-only change set names no live node, so nothing else republishes.
        self.a11y_dirty = true;
        for request in &changes.list_scrolls {
            let list = request.id;
            debug_assert!(self.lists.contains(&list), "core accepts list targets only");
            self.list_scrolls.insert(list, request.target);
            self.focus.scroll_holds.remove(&list);
            if list_row_of(tree, list, self.focus.reveal).is_some() {
                self.focus.reveal = None;
            }
            if list_row_of(tree, list, self.focus.revealed).is_some() {
                self.focus.revealed = None;
            }
            if self
                .focus
                .traversal
                .is_some_and(|traversal| traversal.list == list)
            {
                self.focus.traversal = None;
            }
        }
    }

    /// Applies list `slot`'s waiting request, or re-solves its settling hold, as an
    /// absolute offset clamped into the content. Runs after keyed anchoring, so the
    /// request wins over the anchor, and before the focus reveal, which only a reveal
    /// started after the commit can still hold. A windowed list posts its next range
    /// without travel hysteresis; a measured list holds an index or end request.
    fn apply_list_scroll(&mut self, tree: &Tree, slot: Slot, geometry: ListGeometry) {
        let id = self.nodes.get(slot).id;
        let target = if let Some(target) = self.list_scrolls.remove(&id) {
            if let Some(state) = self.windowed_lists.get_mut(&id) {
                state.last_posted = None;
            }
            if geometry.estimated {
                let hold = match target {
                    tansy_core::ScrollTarget::Index(index) => {
                        Some(super::focus::ScrollHold::Index(index))
                    }
                    tansy_core::ScrollTarget::End => Some(super::focus::ScrollHold::End),
                    // The leading keyed anchor already keeps the content near an
                    // absolute offset still while it is measured.
                    tansy_core::ScrollTarget::Offset(_) => None,
                };
                if let Some(hold) = hold {
                    self.focus.scroll_holds.insert(id, hold);
                }
            }
            target
        } else if let Some(hold) = self.focus.scroll_holds.get(&id) {
            hold.target()
        } else {
            return;
        };
        self.place_list_scroll(tree, slot, geometry, target);
    }

    /// Moves list `slot` to `target`; returns whether its offset changed.
    fn place_list_scroll(
        &mut self,
        tree: &Tree,
        slot: Slot,
        geometry: ListGeometry,
        target: tansy_core::ScrollTarget,
    ) -> bool {
        let desired = self.scroll_destination(tree, slot, geometry, target);
        let scroll = self
            .nodes
            .get_mut(slot)
            .scroll
            .as_mut()
            .unwrap_or_else(|| unreachable!("lists scroll"));
        let before = scroll.logical_offset();
        scroll.place_logical(along(geometry.axis, desired));
        let moved = scroll.logical_offset() != before;
        self.a11y_dirty |= moved;
        if moved {
            let id = self.nodes.get(slot).id;
            self.animation.indicator_scrolled(id);
        }
        moved
    }

    /// Unclamped main-axis offset for `target` in list `slot`. An index aligns
    /// `start - view_position * (viewport - extent) - view_offset`, where a hidden row
    /// has no extent and starts where the next shown row does; sticky headers move
    /// the row out from under the header that pins over it. An index that a later
    /// commit put past the end aligns the last row. O(log N) on fixed lists.
    fn scroll_destination(
        &mut self,
        tree: &Tree,
        slot: Slot,
        geometry: ListGeometry,
        target: tansy_core::ScrollTarget,
    ) -> f64 {
        #[cfg(any(test, feature = "test-support"))]
        let before = (
            super::list_logical::work_counters().0,
            RowIndex::prefix_walks(),
            SCROLL_PLACEMENTS.with(|count| count.replace(0)),
        );
        #[cfg(feature = "test-support")]
        let tree_before = super::list_logical::tree_visits();
        let viewport = f64::from(geometry.viewport);
        let id = self.nodes.get(slot).id;
        let desired = match target {
            tansy_core::ScrollTarget::Offset(offset) => offset.get(),
            tansy_core::ScrollTarget::End => (geometry.length - viewport).max(0.0),
            tansy_core::ScrollTarget::Index(request) => {
                let index = self
                    .list_indices
                    .get(&id)
                    .unwrap_or_else(|| unreachable!("list index"));
                let windowed = self.windowed_lists.get(&id);
                let count = windowed.map_or_else(
                    || {
                        u32::try_from(index.row_count())
                            .unwrap_or_else(|_| unreachable!("core caps list rows below 2^24"))
                    },
                    |state| state.rows.count(),
                );
                // Core checked the index against the batch's final count; a later
                // commit may have shrunk the list while this request waited.
                if let Some(last) = count.checked_sub(1) {
                    let row = LogicalRow(request.row().min(last));
                    let start = logical_start(index, windowed, row, geometry);
                    let visible = windowed.map_or_else(
                        || {
                            index
                                .logical_node(row)
                                .and_then(|node| index.row_info(node))
                                .is_some_and(|(visible, _)| visible)
                        },
                        |state| core_invariant(state.rows.row_info(row)).visible,
                    );
                    let extent = if visible {
                        logical_extent(index, windowed, row, geometry)
                    } else {
                        0.0
                    };
                    let natural = start - request.view_position() * (viewport - extent);
                    let sticky = props(live(tree, id))
                        .and_then(|props| props.list.as_deref())
                        .is_some_and(|config| !config.row_metadata.is_empty());
                    let aligned = if sticky {
                        self.sticky_aligned(
                            tree,
                            id,
                            geometry,
                            row,
                            start,
                            natural,
                            request.view_position(),
                        )
                    } else {
                        natural
                    };
                    aligned - request.view_offset()
                } else {
                    0.0
                }
            }
        };
        #[cfg(any(test, feature = "test-support"))]
        SCROLL_WORK.with(|work| {
            work.set(ScrollWork {
                chunk_steps: super::list_logical::work_counters().0 - before.0,
                prefix_walks: RowIndex::prefix_walks() - before.1,
                placements: SCROLL_PLACEMENTS.with(|count| count.replace(before.2)),
            });
        });
        #[cfg(feature = "test-support")]
        crate::headless::record_scroll_work(
            Self::last_scroll_work().prefix_walks,
            Self::last_scroll_work().placements,
            super::list_logical::tree_visits() - tree_before,
        );
        desired
    }

    /// Aligns logical `row` of sticky list `id` (natural offset `natural`, before the
    /// caller subtracts `view_offset`) so that no other row's pinned header covers it.
    /// At `view_position` 0 this is `sticky_reveal`'s leading alignment: a header aligns
    /// its own start, an item starts at the trailing edge of its section's header. A
    /// positive `view_position` keeps `natural` unless the header pinned there covers
    /// the row, and then aligns it the same way. At most two placement evaluations,
    /// each O(log H + log N). A header that fills the viewport leaves the natural row
    /// start, with no claim that the row is visible.
    #[allow(clippy::too_many_arguments)] // Each argument is a distinct alignment input.
    fn sticky_aligned(
        &mut self,
        tree: &Tree,
        id: NodeId,
        geometry: ListGeometry,
        row: LogicalRow,
        start: f64,
        natural: f64,
        view_position: f64,
    ) -> f64 {
        let viewport = f64::from(geometry.viewport);
        let metadata = &props(live(tree, id))
            .and_then(|props| props.list.as_deref())
            .unwrap_or_else(|| unreachable!("realized list config"))
            .row_metadata;
        let index = self
            .list_indices
            .get_mut(&id)
            .unwrap_or_else(|| unreachable!("list index"));
        super::list_sticky::StickyState::synchronize(&mut index.sticky, metadata);
        let Some(mut sticky) = index.sticky.take() else {
            return natural;
        };
        let index = self
            .list_indices
            .get(&id)
            .unwrap_or_else(|| unreachable!("list index"));
        let windowed = self.windowed_lists.get(&id);
        let scale = self.scale.unwrap_or(1.0);
        let padding_start = f64::from(geometry.start);
        let marker = sticky.index.active(row);
        let mut at = |offset: f64| {
            #[cfg(any(test, feature = "test-support"))]
            SCROLL_PLACEMENTS.with(|count| count.set(count.get() + 1));
            sticky_placement(&mut sticky.index, index, windowed, geometry, offset, scale)
        };
        let clear_of_header = view_position > 0.0
            && at(natural)
                .filter(|placement| placement.row != row)
                .map(|placement| occupied_main(placement, geometry.horizontal))
                .filter(|&(_, length)| length > 0.0)
                .is_none_or(|(leading, length)| {
                    start >= natural + padding_start + leading + length
                });
        let aligned = if clear_of_header {
            natural
        } else {
            match marker {
                Some(marker) if marker == row => start - padding_start,
                Some(marker) => {
                    let extent = logical_extent(index, windowed, marker, geometry);
                    let below = start - padding_start - extent;
                    if padding_start + extent < viewport
                        && at(below).is_some_and(|placement| placement.row == marker)
                    {
                        below
                    } else {
                        start
                    }
                }
                None => start,
            }
        };
        self.list_indices
            .get_mut(&id)
            .unwrap_or_else(|| unreachable!("list index"))
            .sticky = Some(sticky);
        aligned
    }

    /// Resolves this list's one held destination with bounded index lookups. An
    /// unmounted windowed destination consumes no admission or measurement token.
    fn measurement_destination(
        &self,
        tree: &Tree,
        id: NodeId,
        windowed: Option<&Windowed>,
    ) -> Option<NodeId> {
        let held =
            self.focus.scroll_holds.get(&id).and_then(|hold| {
                let index = self
                    .list_indices
                    .get(&id)
                    .unwrap_or_else(|| unreachable!("list index"));
                let count = windowed.map_or_else(
                    || {
                        u32::try_from(index.row_count())
                            .unwrap_or_else(|_| unreachable!("core row cap"))
                    },
                    |state| state.rows.count(),
                );
                let last = count.checked_sub(1)?;
                let row = LogicalRow(match hold {
                    super::focus::ScrollHold::Index(target) => target.row().min(last),
                    super::focus::ScrollHold::End => last,
                });
                windowed.map_or_else(
                    || {
                        Some(index.logical_node(row).unwrap_or_else(|| {
                            unreachable!("mounted lists index every logical row")
                        }))
                    },
                    |state| {
                        state.binding.slot(row).map(|slot| {
                            state
                                .binding
                                .node(slot)
                                .unwrap_or_else(|| unreachable!("bound slots name mounted nodes"))
                        })
                    },
                )
            });
        held.or_else(|| list_row_of(tree, id, self.focus.reveal))
    }

    /// Re-solves after a measurement pass, before placement and hold release, so
    /// the destination's own extent contributes `view_position * delta_extent`.
    fn resolve_measured_scroll(&mut self, tree: &Tree, slot: Slot, geometry: ListGeometry) {
        let id = self.nodes.get(slot).id;
        if let Some(hold) = self.focus.scroll_holds.get(&id).copied() {
            self.place_list_scroll(tree, slot, geometry, hold.target());
        }
    }

    /// Ends the holds whose target is mounted, called once every window is ready: a
    /// mounted list's rows are all mounted, and a windowed list keeps waiting, without
    /// asking for frames, until JS mounts the target row (the last row for an end).
    pub(super) fn release_settled_list_scrolls(&mut self) {
        if self.focus.scroll_holds.is_empty() {
            return;
        }
        let windowed_lists = &self.windowed_lists;
        self.focus.scroll_holds.retain(|id, hold| {
            windowed_lists.get(id).is_some_and(|state| {
                let row = match hold {
                    super::focus::ScrollHold::Index(target) => target.row(),
                    super::focus::ScrollHold::End => u32::MAX,
                };
                state
                    .rows
                    .count()
                    .checked_sub(1)
                    .is_some_and(|last| state.binding.slot(LogicalRow(row.min(last))).is_none())
            })
        });
    }

    /// Logical index storage size for benchmark bounds, in O(1).
    #[cfg(feature = "test-support")]
    pub(crate) fn logical_chunks(&self, id: NodeId) -> Option<crate::headless::LogicalChunks> {
        Some(self.windowed_lists.get(&id)?.rows.benchmark_chunks())
    }

    /// Index-space work of the latest scroll destination on this test thread.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn last_scroll_work() -> ScrollWork {
        SCROLL_WORK.with(std::cell::Cell::get)
    }

    /// Requests waiting for layout and holds settling, for tests.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn list_scroll_state(&self, id: NodeId) -> (bool, bool) {
        (
            self.list_scrolls.contains_key(&id),
            self.focus.scroll_holds.contains_key(&id),
        )
    }
}

impl Renderer {
    /// Intercepts traversal out of a mounted edge, and traversal between two mounted
    /// rows of one list whose logical indices are not adjacent (a distant sticky or
    /// focus pin beside the reservoir): either way it waits on the adjacent logical
    /// row instead of skipping the unmounted ones. Only while focus is in that list.
    /// The innermost list with a logical row to wait on wins; one left at its real
    /// edge defers to the lists enclosing it.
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
                && let Some(declaration) = tree.list_rows(parent.id())
            {
                let leaves = following.id() == parent.id()
                    || !super::focus::descendant_of(following, parent.id());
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
                let traversal = super::focus::PendingTraversal {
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
    pub(super) fn traversal_valid(&self, traversal: super::focus::PendingTraversal) -> bool {
        self.windowed_lists
            .get(&traversal.list)
            .is_some_and(|state| traversal.index.0 < state.rows.count() && state.geometry.is_some())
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
            let drag_row = self.reorder_source(id);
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
            let pins = RequestPins {
                focus: focus_row.and_then(|row| state.identities.get(&row).copied()),
                drag: drag_row.and_then(|row| state.identities.get(&row).copied()),
            };
            let declaration = tree
                .list_rows(id)
                .unwrap_or_else(|| unreachable!("windowed declaration"));
            let destination = self
                .focus
                .traversal
                .filter(|traversal| traversal.list == id)
                .map(|traversal| traversal.index);
            let sticky = self
                .list_indices
                .get(&id)
                .and_then(|index| index.sticky.as_ref())
                .map(|state| &state.index);
            if let Some(range) =
                state.request(geometry, offset, pins, declaration, destination, sticky)
            {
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

    /// Frame budget usage and cumulative thread-local query work, without tree walks.
    #[cfg(feature = "test-support")]
    pub(crate) fn sticky_benchmark_work(&self) -> crate::headless::StickyWork {
        let counts = super::list_sticky::SelectionWork::counts();
        crate::headless::StickyWork {
            selections: counts.selections,
            max_comparisons: counts.max_comparisons,
            prefix_walks: RowIndex::prefix_walks(),
            logical_prefix_queries: super::list_logical::prefix_queries(),
            computations: ROW_COMPUTATIONS_PER_FRAME - self.row_work.remaining,
            admitted: self
                .row_work
                .admitted
                .values()
                .map(HashSet::len)
                .max()
                .unwrap_or(0),
        }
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

    /// Bytes windowed list `id` remembers for measured extents and collapsed rows, as
    /// charged against its cap; `None` when `id` has no windowed state. O(1).
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn remembered_bytes(&self, id: NodeId) -> Option<usize> {
        Some(self.windowed_lists.get(&id)?.rows.remembered_bytes())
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
            match self.windowed_lists.get(&id) {
                Some(state) => windowed_candidates(
                    state,
                    geometry,
                    offset,
                    list_row_of(tree, id, self.focus.reveal),
                    index
                        .sticky_placement()
                        .and_then(|placement| placement.node),
                    self.row_work.sticky_phase,
                )
                .len(),
                None => self.measured_candidates(tree, id, geometry, offset).len(),
            }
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

    /// Windowed list `list`'s logical extent of `row`, whether it is a remembered
    /// measurement, and the bytes the list remembers.
    #[cfg(test)]
    pub(crate) fn logical_row(&self, list: NodeId, row: u32) -> Option<(f64, bool, usize)> {
        let state = self.windowed_lists.get(&list)?;
        let info = state.rows.row_info(LogicalRow(row)).ok()?;
        Some((info.extent, info.remembered, state.rows.remembered_bytes()))
    }

    /// Lowers the surface-wide remembered-extent cap for this test thread.
    #[cfg(test)]
    pub(crate) fn cap_surface_remembered_extents(cap: usize) {
        SURFACE_CAP.with(|surface| surface.set(cap));
    }

    /// Logical-index chunk steps and batched measurement writes on this test thread.
    #[cfg(test)]
    pub(crate) fn logical_work() -> (usize, usize) {
        super::list_logical::work_counters()
    }

    /// Whole logical-index snapshots taken on this test thread.
    #[cfg(test)]
    pub(crate) fn logical_snapshots() -> usize {
        super::list_logical::snapshot_count()
    }

    /// Lowers windowed list `list`'s remembered-extent cap, so eviction is testable
    /// without megabytes of rows.
    #[cfg(test)]
    pub(crate) fn cap_remembered_extents(&mut self, list: NodeId, cap: usize) {
        self.windowed_lists
            .get_mut(&list)
            .unwrap_or_else(|| unreachable!("test windowed list exists"))
            .remembered_cap = cap;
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
        let Some(config) = config.filter(|config| config.windowed) else {
            if self.windowed_lists.remove(&node.id()).is_some() {
                self.reset_list_offset(node.id());
            }
            return;
        };
        // Fixed and measured logical rows mean different things, so switching discards
        // every remembered extent and the offset, as a toggle does.
        if self.windowed_lists.get(&node.id()).is_some_and(|state| {
            measured_extent(state.config.extent) != measured_extent(config.extent)
        }) {
            self.windowed_lists.remove(&node.id());
        }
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
            Windowed::new(WindowedConfig::from(config), declaration.count())
        });
        debug_assert_eq!(
            measured_extent(state.config.extent),
            measured_extent(config.extent)
        );
        if state.config != WindowedConfig::from(config) {
            state.last_posted = None;
            state.config = WindowedConfig::from(config);
        }
        if state.axis != config.axis {
            self.reset_list_offset(node.id());
            state.geometry = None;
            state.direction = 0;
            state.axis = config.axis;
            // Remembered extents were measured along the old axis; as v17 resets every
            // hint on an axis patch, every logical row takes the estimate again. Other
            // constraint changes (cross size, scale, inherited text) keep them as hints:
            // they invalidate mounted rows only, which remeasure under the anchor.
            state.rows = core_invariant(LogicalRows::new(state.rows.count(), config.extent.get()));
        }
        let map = core_invariant(state.rows.splice_map(splices));
        let sticky = self
            .list_indices
            .get_mut(&node.id())
            .and_then(|index| index.sticky.as_mut())
            .map(|state| &mut state.index);
        let (collapse_edits, identities) = rebind(tree, &state.binding, &binding, &map, sticky);
        let estimate = config.extent.get();
        let offset = main_axis(self.list_offset(node.id()), config.axis);
        // Every commit (range answers, hides and unhides, estimate patches, splices)
        // edits the rows in place, and the restore reads what it needs from the old
        // rows before the edits apply. A copy of the index would cost O(C) with two
        // allocations per Dense chunk, twice what `apply`'s rebuild of a splice costs.
        let restored = if let Some(geometry) = state.geometry {
            let position = Position::capture(&state.rows, geometry, offset);
            Some((
                geometry,
                core_invariant(position.restore_edited(
                    &mut state.rows,
                    geometry,
                    &map,
                    &collapse_edits,
                    estimate,
                    Shape::of(config.outline),
                )),
            ))
        } else {
            core_invariant(state.rows.edit(&map, &collapse_edits, estimate));
            None
        };
        debug_assert_eq!(state.rows.count(), declaration.count());
        if let Some((geometry, restored)) = restored {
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
        let mut sticky = self
            .list_indices
            .get_mut(&node.id())
            .and_then(|index| index.sticky.take());
        if sticky.is_none()
            && let Some(restore) = self.list_restores.get_mut(&node.id())
            && let PresentedRows::Snapshot(old) = &mut restore.old
        {
            sticky = old.sticky.take();
        }
        let previous = self.list_indices.get(&node.id()).or_else(|| {
            self.list_restores
                .get(&node.id())
                .and_then(|restore| match &restore.old {
                    PresentedRows::Snapshot(index) => Some(index.as_ref()),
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
        // One lookup per rebuild, not per row: the list's windowed state is fixed
        // while its children are read.
        let windowed = self.windowed_lists.get(&node.id());
        let mut index = RowIndex::rebuild(
            node.children().enumerate().map(|(position, child)| {
                self.counters.child_reads += 1;
                let visible = !props(child).is_some_and(|props| props.hidden);
                let logical = windowed.map_or_else(
                    || {
                        LogicalRow(
                            u32::try_from(position)
                                .unwrap_or_else(|_| unreachable!("core row cap")),
                        )
                    },
                    |state| bound_row(state, child.id()),
                );
                if let Some(sticky) = &mut sticky {
                    sticky.index.set_collapsed(logical, !visible);
                }
                (child.id(), visible)
            }),
            mode,
            retained,
        );
        if matches!(mode, ExtentMode::Estimated(_)) {
            self.estimated_lists.insert(node.id());
        } else {
            self.estimated_lists.remove(&node.id());
        }
        index.sticky = sticky;
        let metadata = &props(node)
            .and_then(|props| props.list.as_deref())
            .unwrap_or_else(|| unreachable!("list config"))
            .row_metadata;
        let mut sticky = index.sticky.take();
        super::list_sticky::StickyState::synchronize_visibility(&mut sticky, metadata, |row| {
            self.windowed_lists.get(&node.id()).map_or_else(
                || {
                    index
                        .logical_node(row)
                        .and_then(|id| index.row_info(id))
                        .is_none_or(|info| info.0)
                },
                |state| core_invariant(state.rows.row_info(row)).visible,
            )
        });
        index.sticky = sticky;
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
            } else if change.list {
                let metadata = &props(node)
                    .and_then(|props| props.list.as_deref())
                    .unwrap_or_else(|| unreachable!("list config"))
                    .row_metadata;
                let index = self
                    .list_indices
                    .get_mut(&node.id())
                    .unwrap_or_else(|| unreachable!("list index"));
                let mut sticky = index.sticky.take();
                super::list_sticky::StickyState::synchronize_visibility(
                    &mut sticky,
                    metadata,
                    |row| {
                        self.windowed_lists.get(&node.id()).map_or_else(
                            || {
                                index
                                    .logical_node(row)
                                    .and_then(|id| index.row_info(id))
                                    .is_none_or(|info| info.0)
                            },
                            |state| core_invariant(state.rows.row_info(row)).visible,
                        )
                    },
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
        // After membership, so a request's list and a removed config are both known.
        self.prepare_list_scrolls(tree, changes);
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
        let logical = self.windowed_lists.get(&list).map_or_else(
            || {
                LogicalRow(
                    u32::try_from(
                        index
                            .core_position(row)
                            .unwrap_or_else(|| unreachable!("indexed row")),
                    )
                    .unwrap_or_else(|_| unreachable!("core row cap")),
                )
            },
            |state| bound_row(state, row),
        );
        if let Some(sticky) = self
            .list_indices
            .get_mut(&list)
            .and_then(|index| index.sticky.as_mut())
        {
            sticky.index.set_collapsed(logical, !visible);
        }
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
                restore.old = PresentedRows::Snapshot(Box::new(presented));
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
                restore.old = PresentedRows::Snapshot(Box::new(index));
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
            PresentedRows::Snapshot(Box::new(
                self.list_indices
                    .remove(&id)
                    .unwrap_or_else(|| unreachable!("presented lists are indexed")),
            ))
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
    /// A list whose chosen offset is zero stays at zero. `shape` is the list's current
    /// declaration's.
    fn restored_offset(
        &self,
        id: NodeId,
        restore: &Restore,
        current: Presented,
        offset: f64,
        shape: Shape,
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
                PresentedRows::Snapshot(index) => index.as_ref(),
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
                shape,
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
        self.invalidate_placements(|renderer| renderer.row_list(root));
        let mut slots = Vec::new();
        let mut stack = vec![self.nodes.get(root).id];
        let mut seen = HashSet::new();
        while let Some(id) = stack.pop() {
            if !seen.insert(id) {
                continue;
            }
            if let Some(slot) = self.nodes.slot(id) {
                slots.push(slot);
                // Retires any list nested in the row; ids of other nodes have no entry.
                if !self.placements.placed.is_empty() {
                    self.placements.placed.remove(&id);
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

    pub(super) fn realize_row(&mut self, tree: &Tree, id: NodeId, parent: Slot) -> Slot {
        self.invalidate_placements(|_| parent);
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
        self.placements.begin_pass();
        self.row_work.sticky_phase = self.estimated_lists.iter().any(|id| {
            props(live(tree, *id))
                .and_then(|props| props.list.as_deref())
                .is_some_and(|config| !config.row_metadata.is_empty())
        });
        let phases = if self.estimated_lists.is_empty() {
            1
        } else if self.row_work.sticky_phase {
            5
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
        // Entries stay readable until the next pass clears them.
        self.placements.in_pass = false;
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
        let length = (f64::from(start) + f64::from(end))
            + count_points(count) * extent
            + count_points(count.saturating_sub(1)) * gap;
        let estimated = matches!(index.mode, ExtentMode::Estimated(_));
        let length = match (estimated, self.windowed_lists.get(&state.id)) {
            (true, Some(windowed)) => windowed.rows.total(gap, f64::from(start), f64::from(end)),
            (true, None) => index.total(gap, f64::from(start), f64::from(end)),
            (false, _) => length,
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
    /// the row starts beyond the content length, the viewport is empty, float precision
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
                let extent = self.mounted_row_extent(parent.id(), child.id(), index, geometry);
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
            |state| row_start(&state.rows, bound_row(state, row), geometry),
        )
    }

    /// Layout extent of mounted direct `row` of `list`: logical in a windowed list,
    /// whose remembered extents outlive the mounted index's, else from `index`.
    fn mounted_row_extent(
        &self,
        list: NodeId,
        row: NodeId,
        index: &RowIndex,
        geometry: ListGeometry,
    ) -> f64 {
        self.windowed_lists.get(&list).map_or_else(
            || row_extent(index, row, geometry),
            |state| row_extent(&state.rows, bound_row(state, row), geometry),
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
    /// targets outside this list leave the offset unchanged. A pinned sticky header
    /// shortens the viewport as `sticky_reveal` describes.
    fn reveal_list_row(&mut self, tree: &Tree, slot: Slot, geometry: ListGeometry) {
        let Some(target) = self.focus.reveal else {
            return;
        };
        let id = self.nodes.get(slot).id;
        let Some(child) = list_row_of(tree, id, Some(target)) else {
            return;
        };
        let index = self
            .list_indices
            .get(&id)
            .unwrap_or_else(|| unreachable!("list index"));
        let start = self.mounted_row_start(id, child, index, geometry);
        let end = start + self.mounted_row_extent(id, child, index, geometry);
        let row = self.mounted_logical_row(id, child);
        let current = main_axis(self.list_offset(id), geometry.axis);
        let desired = match self.sticky_reveal(tree, id, geometry, row, start, end, current) {
            ListReveal::Offset(desired) => desired,
            ListReveal::Pinned { .. } => current,
        };
        let scroll = self
            .nodes
            .get_mut(slot)
            .scroll
            .as_mut()
            .unwrap_or_else(|| unreachable!("lists scroll"));
        if scroll.consume(&mut along(geometry.axis, current - desired)) {
            self.animation.indicator_scrolled(id);
        }
    }

    /// Logical row of mounted direct row `row` of list `list`: its binding in a
    /// windowed list, its core position otherwise (the row metadata's index space).
    fn mounted_logical_row(&self, list: NodeId, row: NodeId) -> LogicalRow {
        self.windowed_lists.get(&list).map_or_else(
            || {
                let position = self
                    .list_indices
                    .get(&list)
                    .and_then(|index| index.core_position(row))
                    .unwrap_or_else(|| unreachable!("mounted rows are indexed"));
                LogicalRow(u32::try_from(position).unwrap_or_else(|_| unreachable!("core row cap")))
            },
            |state| bound_row(state, row),
        )
    }

    /// Main-axis reveal of `list` for a span at `start` with `length` inside its
    /// direct `row`, in row-prefix coordinates, so the laid-out reveal agrees with
    /// `reveal_list_row`. `None` for a list without row metadata, whose caller keeps
    /// its own unchanged rule.
    pub(super) fn list_reveal(
        &mut self,
        tree: &Tree,
        list: Slot,
        row: Slot,
        start: f64,
        length: f64,
    ) -> Option<ListReveal> {
        let id = self.nodes.get(list).id;
        if props(live(tree, id))
            .and_then(|props| props.list.as_deref())
            .is_none_or(|config| config.row_metadata.is_empty())
        {
            return None;
        }
        let geometry = self.list_geometry(tree, list, self.scale.unwrap_or(1.0));
        let logical = self.mounted_logical_row(id, self.nodes.get(row).id);
        let current = main_axis(self.list_offset(id), geometry.axis);
        Some(self.sticky_reveal(tree, id, geometry, logical, start, start + length, current))
    }

    /// Offset that reveals main-axis span `[start, end)` of logical `row` of list `id`
    /// (row-prefix coordinates) from offset `current`.
    ///
    /// Without row metadata this is exactly the natural rule. With it, the header
    /// pinned at a candidate offset reserves its clipped occupied leading length:
    /// the target must start at or after the header's trailing edge. Each candidate
    /// recomputes the header that applies at *that* offset (current, end-aligned,
    /// leading-aligned), so a reveal across a section boundary uses the proposed
    /// position's header. The leading-aligned offset is closed form inside the
    /// target's section `h`: `start - padding_start - extent(h)`, where `h` pins at
    /// origin zero because the next boundary starts after the target. At most three
    /// placement evaluations, each O(log H + log N); never a walk across headers.
    /// A target inside the pinned header keeps the offset (`Pinned`); a header that
    /// fills the viewport leaves the natural leading alignment, with no claim that the
    /// target becomes visible.
    #[allow(clippy::too_many_arguments)] // Each argument is a distinct reveal input.
    fn sticky_reveal(
        &mut self,
        tree: &Tree,
        id: NodeId,
        geometry: ListGeometry,
        row: LogicalRow,
        start: f64,
        end: f64,
        current: f64,
    ) -> ListReveal {
        #[cfg(feature = "test-support")]
        let reveal_work = crate::headless::RevealWork::default();
        let viewport = f64::from(geometry.viewport);
        let natural = natural_reveal(start, end, current, viewport);
        let metadata = &props(live(tree, id))
            .and_then(|props| props.list.as_deref())
            .unwrap_or_else(|| unreachable!("realized list config"))
            .row_metadata;
        let index = self
            .list_indices
            .get_mut(&id)
            .unwrap_or_else(|| unreachable!("list index"));
        // A commit may have replaced the table since the last placement; synchronizing
        // here is the same identity check `update_sticky` repeats after the reveal.
        super::list_sticky::StickyState::synchronize(&mut index.sticky, metadata);
        let Some(mut sticky) = index.sticky.take() else {
            return ListReveal::Offset(natural);
        };
        let index = self
            .list_indices
            .get(&id)
            .unwrap_or_else(|| unreachable!("list index"));
        let windowed = self.windowed_lists.get(&id);
        let scale = self.scale.unwrap_or(1.0);
        let padding_start = f64::from(geometry.start);
        let marker = sticky.index.active(row);
        let mut at = |offset: f64| {
            #[cfg(feature = "test-support")]
            reveal_work.placement();
            sticky_placement(&mut sticky.index, index, windowed, geometry, offset, scale)
        };
        // First point at or after which a target is not under another row's header.
        let usable = |placement: Option<super::list_sticky::StickyPlacement>, offset: f64| {
            placement
                .filter(|placement| placement.row != row)
                .map(|placement| occupied_main(placement, geometry.horizontal))
                .filter(|&(_, length)| length > 0.0)
                .map_or(offset, |(leading, length)| {
                    offset + padding_start + leading + length
                })
        };
        let now = at(current);
        let reveal = if let Some(pinned) = now.filter(|placement| {
            placement.row == row && occupied_main(*placement, geometry.horizontal).1 > 0.0
        }) {
            ListReveal::Pinned {
                translation: current + padding_start + pinned.origin
                    - logical_start(index, windowed, row, geometry),
            }
        } else if start >= usable(now, current) && end <= current + viewport {
            ListReveal::Offset(current)
        } else {
            let leading = match marker {
                // The marker itself: its natural start is its pinned origin.
                Some(marker) if marker == row => {
                    logical_start(index, windowed, row, geometry) - padding_start
                }
                Some(marker) => {
                    let extent = logical_extent(index, windowed, marker, geometry);
                    let aligned = start - padding_start - extent;
                    // Verifies the closed form: a hidden, empty or viewport-filling
                    // header cannot reserve space, so the natural alignment remains.
                    if padding_start + extent < viewport
                        && at(aligned).is_some_and(|placement| placement.row == marker)
                    {
                        aligned
                    } else {
                        start
                    }
                }
                None => start,
            };
            if start < usable(now, current) {
                ListReveal::Offset(leading)
            } else {
                let trailing = end - viewport;
                if start >= usable(at(trailing), trailing) {
                    ListReveal::Offset(trailing)
                } else {
                    ListReveal::Offset(leading)
                }
            }
        };
        self.list_indices
            .get_mut(&id)
            .unwrap_or_else(|| unreachable!("list index"))
            .sticky = Some(sticky);
        reveal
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
        let shape = list_shape(tree, id);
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
                        shape,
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
            .map(|restore| self.restored_offset(id, &restore, presented, current, shape));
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
        if !self.list_scrolls.is_empty() || !self.focus.scroll_holds.is_empty() {
            self.apply_list_scroll(tree, slot, geometry);
        }
        self.reveal_list_row(tree, slot, geometry);
        if matches!(presented.configuration.mode, Mode::Measured) {
            self.update_sticky(
                tree,
                id,
                geometry,
                main_axis(self.list_offset(id), geometry.axis),
                scale,
            );
            if self.windowed_lists.contains_key(&id) {
                self.layout_windowed_measured(tree, slot, geometry, window);
            } else {
                self.layout_measured_list(tree, slot, geometry, window);
            }
            self.update_sticky(
                tree,
                id,
                geometry,
                main_axis(self.list_offset(id), geometry.axis),
                scale,
            );
            self.refresh_measured_sticky(id);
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
        let id = self.nodes.get(slot).id;
        self.update_sticky(tree, id, geometry, offset, scale);
        let sticky = self
            .list_indices
            .get(&id)
            .is_some_and(|index| index.sticky.is_some());
        if sticky
            && let Some(placed) = self.placements.placed.get(&id)
            && let Some(inputs) = self.placement_inputs(tree, id, geometry, offset)
            && placed.inputs == inputs
        {
            #[cfg(test)]
            self.verify_skipped_placement(tree, slot, geometry, window);
            return;
        }
        self.place_fixed_rows(tree, slot, geometry, scale, window);
    }

    /// Executes fixed placement without consulting the memo, so test builds can
    /// replay a skipped placement through exactly the same path.
    fn place_fixed_rows(
        &mut self,
        tree: &Tree,
        slot: Slot,
        geometry: ListGeometry,
        scale: f32,
        window: &Window,
    ) {
        let id = self.nodes.get(slot).id;
        let offset = main_axis(self.list_offset(id), geometry.axis);
        let sticky = self
            .list_indices
            .get(&id)
            .is_some_and(|index| index.sticky.is_some());
        let fresh_admission = sticky
            && self
                .row_work
                .admitted
                .get(&id)
                .is_none_or(HashSet::is_empty);
        let desired = if sticky {
            let mut desired = self.fixed_desired(id, geometry, offset, scale, MAX_ADMITTED_ROWS);
            // With room for both pins, every candidate fits: viewport-first
            // gathering would only repeat the same prefix queries and rows.
            let already_admitted = self.row_work.admitted.get(&id).map_or(0, HashSet::len);
            if desired.len() + already_admitted > MAX_ADMITTED_ROWS - 2 {
                let mut visible_geometry = geometry;
                visible_geometry.overscan = 0.0;
                let mut visible =
                    self.fixed_desired(id, visible_geometry, offset, scale, MAX_ADMITTED_ROWS);
                visible.append(&mut desired);
                desired = visible;
            }
            desired
        } else {
            self.fixed_desired(id, geometry, offset, scale, usize::MAX)
        };
        let mut desired = self.admit_fixed_sticky(tree, id, geometry, offset, scale, desired);
        if let Some(source) = self.reorder_source(id) {
            self.keep_reorder_source(id, source, geometry, offset, scale, sticky, &mut desired);
        }
        let pin = if sticky {
            self.list_indices
                .get(&id)
                .and_then(RowIndex::sticky_placement)
                .and_then(|placement| placement.node)
        } else {
            None
        };
        let mut previous = std::mem::take(&mut self.nodes.get_mut(slot).children);
        let pin_ready;
        // Rows are independent Taffy roots: the list has no attached children to
        // detach here. Writing its empty child list would dirty ordinary ancestors.
        if sticky && fresh_admission {
            let wanted = self
                .row_work
                .admitted
                .get(&id)
                .unwrap_or_else(|| unreachable!("sticky admission records its accepted rows"));
            // Before this first admission the set was empty, so it is exactly the
            // desired set, including pins. Later phases may retain older admissions
            // and must build their own wanted set instead.
            #[cfg(test)]
            {
                self.placements.reused_admissions += 1;
                assert_eq!(wanted.len(), desired.len());
                assert!(desired.iter().all(|&(row, _)| wanted.contains(&row)));
            }
            previous.retain(|&row| !wanted.contains(&self.nodes.get(row).id));
            pin_ready = pin.is_some_and(|node| wanted.contains(&node));
            for row in previous {
                self.release_row(tree, row);
            }
        } else {
            let wanted: HashSet<NodeId> = desired.iter().map(|&(id, _)| id).collect();
            pin_ready = pin.is_some_and(|node| wanted.contains(&node));
            for row in previous {
                if !wanted.contains(&self.nodes.get(row).id) {
                    self.release_row(tree, row);
                }
            }
        }
        for (id, position) in desired {
            let row = self.realize_row(tree, id, slot);
            self.convert_styles(tree, scale);
            self.layout_row(tree, row, RowLayout::Place(position), geometry, window);
            self.nodes.get_mut(slot).children.push(row);
        }
        if let Some(state) = self
            .list_indices
            .get_mut(&id)
            .and_then(|index| index.sticky.as_mut())
            && let Some(placement) = state.placement.as_mut()
        {
            placement.ready = pin_ready;
        }
        if sticky && let Some(inputs) = self.placement_inputs(tree, id, geometry, offset) {
            self.placements.placed.insert(
                id,
                Placed {
                    inputs,
                    settled: true,
                },
            );
        }
    }

    /// Keeps the source row of a reorder drag over fixed list `list` realized and laid
    /// out while it lies outside the layout window, as one extra row in core order, so
    /// the drag's preview has its subtree to paint. Paint culls it like any row outside
    /// the viewport. Only while a drag runs: the first placement after the drag ends
    /// releases it with the other rows outside the window. O(log k) over `desired`.
    #[cold]
    #[inline(never)]
    #[allow(clippy::too_many_arguments)] // The placement's own inputs, passed through.
    fn keep_reorder_source(
        &mut self,
        list: NodeId,
        row: NodeId,
        geometry: ListGeometry,
        offset: f64,
        scale: f32,
        sticky: bool,
        desired: &mut Vec<(NodeId, f32)>,
    ) {
        let index = self
            .list_indices
            .get(&list)
            .unwrap_or_else(|| unreachable!("list index"));
        // A commit since the last frame may have detached or hidden the source; that
        // frame's revalidation ends the drag, and until then nothing is kept.
        let Some(position) = index.core_position(row) else {
            return;
        };
        if !index.row_info(row).is_some_and(|(visible, _)| visible) {
            return;
        }
        // `desired` is unique and in core order (see `admit_fixed_sticky`).
        let Err(at) =
            desired.binary_search_by_key(&Some(position), |&(node, _)| index.core_position(node))
        else {
            return;
        };
        let start = self.mounted_row_start(list, row, index, geometry);
        // A sticky list releases what its admission set leaves out; a full admission
        // keeps the source out, and its preview is then a placeholder.
        if sticky && !self.row_work.admit(list, row) {
            return;
        }
        desired.insert(at, (row, device_position(start, offset, scale)));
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
        // A settling programmatic scroll, or else a reveal, pending or settling,
        // overrides the leading-row anchor: corrections keep its row at the screen
        // position this pass starts with. An end request keeps the end instead.
        let scroll_hold = self.focus.scroll_holds.get(&id).copied();
        let held = match scroll_hold {
            Some(super::focus::ScrollHold::Index(target)) => {
                let index = self
                    .list_indices
                    .get(&id)
                    .unwrap_or_else(|| unreachable!("list index"));
                // Core rows never exceed 2^24, so the conversion is exact.
                let last = index.row_count().checked_sub(1).map(|last| {
                    u32::try_from(last).unwrap_or_else(|_| unreachable!("core row cap"))
                });
                last.map(|last| {
                    let row = index
                        .logical_node(LogicalRow(target.row().min(last)))
                        .unwrap_or_else(|| unreachable!("mounted lists index every logical row"));
                    (
                        row,
                        index.start(row, geometry.gap, f64::from(geometry.start)) - offset,
                    )
                })
            }
            Some(super::focus::ScrollHold::End) => None,
            None => list_row_of(tree, id, self.focus.reveal.or(self.focus.revealed)).map(|row| {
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
            }),
        };
        let keeps_end = scroll_hold == Some(super::focus::ScrollHold::End);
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
        let mut measured_any = false;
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
                measured_any = true;
                let length = index.total(
                    geometry.gap,
                    f64::from(geometry.start),
                    f64::from(geometry.end),
                );
                let corrected = if keeps_end {
                    (length - f64::from(geometry.viewport)).max(0.0)
                } else if let Some((held_row, screen)) = held {
                    // `place_logical` below clamps this into the corrected content.
                    index.start(held_row, geometry.gap, f64::from(geometry.start)) - screen
                } else if offset == 0.0 {
                    0.0
                } else {
                    position.measured_offset(index, anchor_geometry, old_extent)
                };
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
                    self.update_sticky(tree, id, geometry, corrected, window.scale_factor());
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
        if measured_any && self.focus.scroll_holds.contains_key(&id) {
            let length = self
                .list_indices
                .get(&id)
                .unwrap_or_else(|| unreachable!("list index"))
                .total(
                    geometry.gap,
                    f64::from(geometry.start),
                    f64::from(geometry.end),
                );
            self.resolve_measured_scroll(tree, slot, ListGeometry { length, ..geometry });
        }
        self.place_measured_window(tree, slot, geometry, window);
    }

    /// Measures a windowed list's admitted mounted rows under the shared surface
    /// budget, as `layout_measured_list` does, then remembers the pass's measurements
    /// in its logical rows with one batched write, enforces the remembered-extent caps
    /// and corrects the offset once, so the leading row (or a held reveal) keeps its
    /// screen position. Validity lives in the mounted-only `RowIndex`; a mounted row
    /// whose remembered extent is gone (evicted, or a kept node JS bound to an inserted
    /// row) is invalidated there, so it remeasures before it is placed again.
    /// Once every candidate is ready, a later measurement phase cannot change
    /// this sticky list unless row work or geometry invalidates its placement.
    fn layout_windowed_measured(
        &mut self,
        tree: &Tree,
        slot: Slot,
        geometry: ListGeometry,
        window: &Window,
    ) {
        let id = self.nodes.get(slot).id;
        let offset = main_axis(self.list_offset(id), geometry.axis);
        if self.row_phase > 0
            && self
                .list_indices
                .get(&id)
                .is_some_and(|index| index.sticky.is_some())
            && let Some(inputs) = self.placement_inputs(tree, id, geometry, offset)
            && self
                .placements
                .placed
                .get(&id)
                .is_some_and(|placed| placed.settled && placed.inputs == inputs)
        {
            #[cfg(test)]
            {
                self.placements.measurement_skipped += 1;
                let snapshot = |renderer: &Self| {
                    (
                        renderer.placement_inputs(tree, id, geometry, offset),
                        renderer
                            .nodes
                            .get(slot)
                            .children
                            .iter()
                            .map(|&row| {
                                (
                                    row,
                                    renderer
                                        .layout
                                        .forced_row_bounds(renderer.nodes.get(row).layout),
                                )
                            })
                            .collect::<Vec<_>>(),
                        renderer.row_work.admitted.clone(),
                        renderer.row_work.remaining,
                        renderer.counters,
                        renderer.measurement_pending,
                        renderer.list_offset(id),
                        renderer
                            .windowed_lists
                            .get(&id)
                            .map(|state| state.rows.remembered_bytes()),
                    )
                };
                let before = snapshot(self);
                self.measure_windowed_phase(tree, slot, geometry, window);
                assert!(
                    before == snapshot(self),
                    "a skipped sticky measurement phase must be a no-op"
                );
            }
            return;
        }
        self.measure_windowed_phase(tree, slot, geometry, window);
    }

    // Keep token acquisition, measurement, anchoring and publication in one ordered transaction.
    #[allow(clippy::too_many_lines)]
    fn measure_windowed_phase(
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
        let mut state = self
            .windowed_lists
            .remove(&id)
            .unwrap_or_else(|| unreachable!("measured windowed list state"));
        // A settling programmatic scroll, mounted or not, or else a reveal, pending or
        // settling, overrides the leading-row anchor. An end request keeps the end.
        let scroll_hold = self.focus.scroll_holds.get(&id).copied();
        let held = match scroll_hold {
            Some(super::focus::ScrollHold::Index(target)) => {
                state.rows.count().checked_sub(1).map(|last| {
                    let logical = LogicalRow(target.row().min(last));
                    (logical, row_start(&state.rows, logical, geometry) - offset)
                })
            }
            Some(super::focus::ScrollHold::End) => None,
            None => list_row_of(tree, id, self.focus.reveal.or(self.focus.revealed)).map(|row| {
                let logical = bound_row(&state, row);
                debug_assert!(
                    core_invariant(state.rows.row_info(logical)).visible,
                    "a revealable target's row is shown"
                );
                (logical, row_start(&state.rows, logical, geometry) - offset)
            }),
        };
        let keeps_end = scroll_hold == Some(super::focus::ScrollHold::End);
        let index = self
            .list_indices
            .get_mut(&id)
            .unwrap_or_else(|| unreachable!("list index"));
        if self.row_phase == 0 {
            index.intrinsic_layouts = 0;
        }
        let position = Position::capture(&state.rows, anchor_geometry, offset);
        let leading = match position {
            Position::Row(anchor) => Some(anchor.key.0),
            Position::Absolute(_) => None,
        };
        // The stored f32-rounded extent, so the within-row bound matches the index's.
        let old_extent = leading.map_or(0.0, |row| core_invariant(state.rows.row_info(row)).extent);
        let candidates = windowed_candidates(
            &state,
            geometry,
            offset,
            self.measurement_destination(tree, id, Some(&state)),
            self.list_indices
                .get(&id)
                .and_then(RowIndex::sticky_placement)
                .and_then(|placement| placement.node),
            self.row_work.sticky_phase,
        );
        let mut measured = Vec::new();
        let mut processed = HashSet::with_capacity(candidates.len());
        for candidate in candidates {
            if candidate.priority != self.row_phase || !processed.insert(candidate.id) {
                continue;
            }
            if !self.row_work.admit(id, candidate.id) {
                break;
            }
            let row_props =
                props(live(tree, candidate.id)).unwrap_or_else(|| unreachable!("row props"));
            let effective =
                super::overlay::effective(row_props, self.activity(candidate.id, row_props));
            let cross = row_cross(geometry, &effective, window.scale_factor());
            let remembered = core_invariant(state.rows.row_info(candidate.row)).remembered;
            let index = self
                .list_indices
                .get_mut(&id)
                .unwrap_or_else(|| unreachable!("list index"));
            if !remembered {
                index.invalidate(candidate.id);
            }
            let needs_measurement =
                index.needs_measurement(candidate.id, cross, self.measurement_frame);
            let valid = index.measured(candidate.id);
            let existing = self.nodes.slot(candidate.id);
            let dirty = existing.is_none_or(|row| self.layout.dirty(self.nodes.get(row).layout));
            if !needs_measurement && (!valid || !dirty) {
                continue;
            }
            if !self.row_work.take() {
                continue;
            }
            #[cfg(test)]
            {
                self.row_work.computations.push(candidate.id);
            }
            let row = self.realize_row(tree, candidate.id, slot);
            self.convert_styles(tree, window.scale_factor());
            if needs_measurement {
                self.list_indices
                    .get_mut(&id)
                    .unwrap_or_else(|| unreachable!("list index"))
                    .attempted(candidate.id, self.measurement_frame);
                let extent = self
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
                if index.accept_measurement(candidate.id, extent) {
                    measured.push((candidate.row, extent));
                } else {
                    // The diagnostic is queued. Remembering the current extent keeps
                    // the row valid, so it is placed there instead of remeasured.
                    measured.push((
                        candidate.row,
                        core_invariant(state.rows.row_info(candidate.row)).extent,
                    ));
                    self.nodes
                        .get_mut(slot)
                        .children
                        .retain(|&child| child != row);
                    self.release_row(tree, row);
                    continue;
                }
            } else {
                let extent = row_extent(&state.rows, candidate.row, geometry);
                self.layout_row(
                    tree,
                    row,
                    RowLayout::Place(0.0),
                    ListGeometry { extent, ..geometry },
                    window,
                );
            }
            if !self.nodes.get(slot).children.contains(&row) {
                self.nodes.get_mut(slot).children.push(row);
            }
        }
        if !measured.is_empty() {
            // Candidates are distinct mounted rows, so the sorted rows are distinct.
            measured.sort_unstable_by_key(|&(row, _)| row);
            core_invariant(state.rows.set_extents(&measured));
            state.leading = leading.unwrap_or(LogicalRow(0));
            state.rows.enforce_cap(state.leading, state.remembered_cap);
            self.enforce_surface_cap(state.rows.remembered_bytes());
            let corrected = if keeps_end {
                (state.rows.total(
                    geometry.gap,
                    f64::from(geometry.start),
                    f64::from(geometry.end),
                ) - f64::from(geometry.viewport))
                .max(0.0)
            } else if let Some((held_row, screen)) = held {
                row_start(&state.rows, held_row, geometry) - screen
            } else if offset == 0.0 {
                0.0
            } else {
                position.measured_offset(&state.rows, anchor_geometry, old_extent)
            };
            self.place_windowed_offset(id, axis, &state.rows, anchor_geometry, corrected);
        }
        let length = state.rows.total(
            geometry.gap,
            f64::from(geometry.start),
            f64::from(geometry.end),
        );
        self.windowed_lists.insert(id, state);
        if !measured.is_empty() {
            self.resolve_measured_scroll(tree, slot, ListGeometry { length, ..geometry });
        }
        self.update_sticky(
            tree,
            id,
            geometry,
            main_axis(self.list_offset(id), axis),
            window.scale_factor(),
        );
        self.place_windowed_measured(tree, slot, ListGeometry { length, ..geometry }, window);
    }

    /// Brings the remembered extents of every windowed list on this surface under
    /// `SURFACE_REMEMBERED_BYTES`, given `active` bytes held by the list being laid
    /// out (taken out of `windowed_lists`). The excess is evicted from the other
    /// lists, farthest from each one's latest leading row first, so the active list
    /// never loses the window it is measuring: shrinking its own cap instead would let
    /// full neighbours evict its viewport every pass and remeasure it forever. Costs
    /// O(lists) when under budget and one O(C) eviction per list it trims otherwise.
    fn enforce_surface_cap(&mut self, active: usize) {
        let held: usize = self
            .windowed_lists
            .values()
            .map(|other| other.rows.remembered_bytes())
            .sum();
        let mut excess = (active + held).saturating_sub(surface_remembered_bytes());
        if excess == 0 {
            return;
        }
        let mut lists: Vec<_> = self.windowed_lists.keys().copied().collect();
        lists.sort_unstable();
        for id in lists {
            let other = self
                .windowed_lists
                .get_mut(&id)
                .unwrap_or_else(|| unreachable!("collected windowed list"));
            let bytes = other.rows.remembered_bytes();
            let freed = other
                .rows
                .enforce_cap(other.leading, bytes.saturating_sub(excess));
            if freed > 0 {
                // Eviction can change prefixes without changing the mounted index.
                self.placements.placed.remove(&id);
            }
            excess = excess.saturating_sub(freed);
            if excess == 0 {
                return;
            }
        }
    }

    /// Places the ready rows of measured windowed list `slot` (see
    /// `place_windowed_rows`), unless `PlacementMemo` shows that this pass already
    /// placed them from the same inputs. Test builds place anyway and assert that the
    /// skipped placement would have changed nothing.
    fn place_windowed_measured(
        &mut self,
        tree: &Tree,
        slot: Slot,
        geometry: ListGeometry,
        window: &Window,
    ) {
        let id = self.nodes.get(slot).id;
        let offset = main_axis(self.list_offset(id), geometry.axis);
        let inputs = self.placement_inputs(tree, id, geometry, offset);
        if self.placements.placed.get(&id).is_some_and(|placed| {
            Some(placed.inputs) == inputs
                && (self.row_phase < self.row_work.final_phase() || placed.settled)
        }) {
            #[cfg(test)]
            self.verify_skipped_placement(tree, slot, geometry, window);
            return;
        }
        let settled = self.place_windowed_rows(tree, slot, geometry, offset, window);
        self.invalidate_placements(|_| slot);
        if let Some(inputs) = self.placement_inputs(tree, id, geometry, offset) {
            self.placements
                .placed
                .insert(id, Placed { inputs, settled });
        }
    }

    /// Places the ready rows of measured windowed list `slot` at `offset`: mounted
    /// candidates whose measurement is valid, remembered and laid out. In the final
    /// phase the rest are released and a missing ready row asks for another frame.
    /// Returns whether the window is settled (see `Placed`).
    fn place_windowed_rows(
        &mut self,
        tree: &Tree,
        slot: Slot,
        geometry: ListGeometry,
        offset: f64,
        window: &Window,
    ) -> bool {
        let id = self.nodes.get(slot).id;
        let state = self
            .windowed_lists
            .get(&id)
            .unwrap_or_else(|| unreachable!("measured windowed list state"));
        let index = self
            .list_indices
            .get(&id)
            .unwrap_or_else(|| unreachable!("list index"));
        let candidates = windowed_candidates(
            state,
            geometry,
            offset,
            self.measurement_destination(tree, id, Some(state)),
            self.list_indices
                .get(&id)
                .and_then(RowIndex::sticky_placement)
                .and_then(|placement| placement.node),
            self.row_work.sticky_phase,
        );
        let mut ready = Vec::new();
        let mut settled = true;
        for candidate in candidates {
            if !self.row_work.admit(id, candidate.id) {
                continue;
            }
            let info = core_invariant(state.rows.row_info(candidate.row));
            let laid_out = self
                .nodes
                .slot(candidate.id)
                .is_some_and(|row| !self.layout.dirty(self.nodes.get(row).layout));
            if info.remembered && index.measured(candidate.id) && laid_out {
                ready.push(MeasuredPlacement {
                    row: candidate.id,
                    start: row_start(&state.rows, candidate.row, geometry),
                    extent: info.extent,
                });
            } else {
                settled = false;
                if self.row_phase == self.row_work.final_phase() {
                    self.measurement_pending = true;
                }
            }
        }
        if let Some(source) = self.reorder_source(id) {
            self.keep_measured_reorder_source(id, source, geometry, &mut ready);
        }
        self.publish_ready_rows(tree, slot, ready, geometry, offset, window) && settled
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
        let key = window_key(
            self.row_work.sticky_phase,
            tree,
            id,
            geometry,
            offset,
            self.measurement_destination(tree, id, None),
            self.list_indices
                .get(&id)
                .and_then(RowIndex::sticky_placement),
        );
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
        prioritize_measured_pin(
            candidates,
            index
                .sticky_placement()
                .and_then(|placement| placement.node),
            self.measurement_destination(tree, id, None),
            self.row_work.sticky_phase,
        )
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
        let focus_row = self.measurement_destination(tree, id, None);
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
        let focus_row = self.measurement_destination(tree, id, None);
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
            Some(placed.inputs) == inputs
                && (self.row_phase < self.row_work.final_phase() || placed.settled)
        });
        if unchanged {
            #[cfg(test)]
            self.verify_skipped_placement(tree, slot, geometry, window);
            return;
        }
        let settled = self.place_window_rows(tree, slot, geometry, offset, window);
        self.invalidate_placements(|_| slot);
        // Recorded after the invalidation, so the next phase compares against this state.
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
            revision: index.revision(),
            key: window_key(
                self.row_work.sticky_phase,
                tree,
                id,
                geometry,
                offset,
                self.focus.reveal,
                self.list_indices
                    .get(&id)
                    .and_then(RowIndex::sticky_placement),
            ),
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
                renderer
                    .list_indices
                    .get(&id)
                    .and_then(RowIndex::sticky_placement),
            )
        };
        let before = snapshot(self);
        // Release builds run nothing here, so the memo they keep is the one restored
        // below once the run is shown to have changed nothing.
        let memo = self.placements.placed.clone();
        let enclosing = self.placements.enclosing.clone();
        let counters = self.counters;
        let offset = main_axis(self.list_offset(id), geometry.axis);
        if !geometry.estimated {
            self.place_fixed_rows(tree, slot, geometry, window.scale_factor(), window);
        } else if self.windowed_lists.contains_key(&id) {
            self.place_windowed_rows(tree, slot, geometry, offset, window);
        } else {
            self.place_window_rows(tree, slot, geometry, offset, window);
        }
        assert!(
            before == snapshot(self),
            "a skipped placement must be a no-op"
        );
        self.placements.placed = memo;
        self.placements.enclosing = enclosing;
        self.counters = counters;
        self.placements.skipped += 1;
    }

    /// Drops the memo entries of `list` and of every list enclosing it, after row work
    /// under `list` (see `PlacementMemo`); outside a pass `list` is not evaluated and
    /// every entry is dropped. O(1) per list on the enclosing chain; the chain itself
    /// is walked once per list per pass.
    fn invalidate_placements(&mut self, list: impl FnOnce(&Self) -> Slot) {
        if self.placements.placed.is_empty() {
            return;
        }
        if !self.placements.in_pass {
            self.placements.placed.clear();
            return;
        }
        let mut current = self.nodes.get(list(self)).id;
        loop {
            self.placements.placed.remove(&current);
            // A lone list's own row work ends here, at one map operation.
            if self.placements.placed.is_empty() {
                return;
            }
            let enclosing = if let Some(&enclosing) = self.placements.enclosing.get(&current) {
                enclosing
            } else {
                let enclosing = self.enclosing_list(current);
                self.placements.enclosing.insert(current, enclosing);
                enclosing
            };
            match enclosing {
                Some(next) => current = next,
                None => return,
            }
        }
    }

    /// The list a realized row `row` was realized under.
    fn row_list(&self, row: Slot) -> Slot {
        self.nodes
            .get(row)
            .parent
            .unwrap_or_else(|| unreachable!("inside a pass a row's parent is its list"))
    }

    /// The nearest list above list `id` on its layout-parent chain.
    fn enclosing_list(&self, id: NodeId) -> Option<NodeId> {
        let slot = self
            .nodes
            .slot(id)
            .unwrap_or_else(|| unreachable!("row work happens under a realized list"));
        std::iter::successors(self.nodes.get(slot).parent, |&slot| {
            self.nodes.get(slot).parent
        })
        .find(|&slot| self.is_list(slot))
        .map(|slot| self.nodes.get(slot).id)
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
                if self.row_phase == self.row_work.final_phase() {
                    self.measurement_pending = true;
                }
            }
        }
        if let Some(source) = self.reorder_source(id) {
            self.keep_measured_reorder_source(id, source, geometry, &mut ready);
        }
        self.publish_ready_rows(tree, slot, ready, geometry, offset, window) && settled
    }

    /// Keeps the source row of a reorder drag over measured list `list` placed while it
    /// lies outside the window, as `keep_reorder_source` does for fixed lists: one extra
    /// ready row, so the drag's preview has its subtree to paint, and paint culls it like
    /// any row outside the viewport. Only a source that is still realized, measured
    /// (remembered, in a windowed list) and laid out is kept. It is not remeasured
    /// outside the window, because that would put it in the cached candidate order
    /// (`window_candidates`); a source that lost its measurement or layout is released
    /// with the rest and previews as a placeholder. Only while a drag runs: the first
    /// placement after the drag ends releases it. O(k) over `ready`, at most
    /// `MAX_ADMITTED_ROWS`.
    #[cold]
    #[inline(never)]
    fn keep_measured_reorder_source(
        &mut self,
        list: NodeId,
        row: NodeId,
        geometry: ListGeometry,
        ready: &mut Vec<MeasuredPlacement>,
    ) {
        if ready.iter().any(|placement| placement.row == row) {
            return;
        }
        let Some(slot) = self.nodes.slot(row) else {
            return;
        };
        if self.layout.dirty(self.nodes.get(slot).layout) {
            return;
        }
        let index = self
            .list_indices
            .get(&list)
            .unwrap_or_else(|| unreachable!("list index"));
        // A commit since the last frame may have detached or hidden the source; that
        // frame's revalidation ends the drag, and until then nothing is kept.
        if index.core_position(row).is_none()
            || !index.measured(row)
            || !index.row_info(row).is_some_and(|(visible, _)| visible)
        {
            return;
        }
        if let Some(state) = self.windowed_lists.get(&list)
            && !core_invariant(state.rows.row_info(bound_row(state, row))).remembered
        {
            return;
        }
        let start = self.mounted_row_start(list, row, index, geometry);
        let extent = self.mounted_row_extent(list, row, index, geometry);
        // A full admission keeps the source out; its preview is then a placeholder.
        if !self.row_work.admit(list, row) {
            return;
        }
        ready.push(MeasuredPlacement { row, start, extent });
    }

    /// Places `ready` rows of list `slot` at their logical starts, in order, and drops
    /// every other realized row from the window: released in the final phase, kept
    /// linked before it so a later phase can still place it. Returns whether no other
    /// row was realized.
    fn publish_ready_rows(
        &mut self,
        tree: &Tree,
        slot: Slot,
        mut ready: Vec<MeasuredPlacement>,
        geometry: ListGeometry,
        offset: f64,
        window: &Window,
    ) -> bool {
        let mut settled = true;
        let mut wanted = HashSet::with_capacity(ready.len());
        wanted.extend(ready.iter().map(|placement| placement.row));
        for row in std::mem::take(&mut self.nodes.get_mut(slot).children) {
            if !wanted.contains(&self.nodes.get(row).id) {
                settled = false;
                if self.row_phase == self.row_work.final_phase() {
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
    /// `focused` wherever it is. Rows starting beyond the content length are never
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
        let mut buffers = AccessibleRowBuffers::default();
        let visible = self.accessible_rows_into(tree, slot, focused, &mut buffers);
        AccessibleRows {
            visible,
            rows: buffers.rows,
        }
    }

    /// Publishes the same viewport geometry while retaining caller-owned allocations.
    pub(super) fn accessible_rows_into(
        &self,
        tree: &Tree,
        slot: Slot,
        focused: Option<NodeId>,
        buffers: &mut AccessibleRowBuffers,
    ) -> usize {
        buffers.rows.clear();
        buffers.ranks.clear();
        #[cfg(test)]
        let capacity = buffers.capacity();
        let geometry = self.list_geometry(tree, slot, self.scale.unwrap_or(1.0));
        let state = self.nodes.get(slot);
        if let Some(logical) = self.windowed_lists.get(&state.id) {
            let visible =
                self.accessible_windowed_rows(tree, state.id, logical, geometry, focused, buffers);
            #[cfg(test)]
            buffers.note_growth(capacity);
            return visible;
        }
        let visible =
            self.accessible_mounted_rows(tree, slot, focused, geometry, &mut buffers.rows);
        #[cfg(test)]
        buffers.note_growth(capacity);
        visible
    }

    /// Validates a still-unmounted pin against current logical visibility and binding.
    pub(super) fn pinned_placeholder(
        &self,
        list: NodeId,
        row: LogicalRow,
    ) -> Option<(Slot, super::list_sticky::StickyPlacement)> {
        let state = self.windowed_lists.get(&list)?;
        if state.binding.is_mounted(row) || !state.rows.row_info(row).is_ok_and(|info| info.visible)
        {
            return None;
        }
        let pin = self.list_indices.get(&list)?.sticky_placement()?;
        (pin.row == row && pin.node.is_none()).then(|| {
            (
                self.nodes
                    .slot(list)
                    .unwrap_or_else(|| unreachable!("displayed list")),
                pin,
            )
        })
    }

    /// Reads section row identity, visibility prefixes and geometry without scanning siblings.
    pub(super) fn section_accessibility(&self, slot: Slot) -> super::a11y::lists::SectionRows<'_> {
        let id = self.nodes.get(slot).id;
        super::a11y::lists::SectionRows {
            index: self
                .list_indices
                .get(&id)
                .unwrap_or_else(|| unreachable!("list index")),
            logical: self.windowed_lists.get(&id).map(|state| &state.rows),
        }
    }

    fn accessible_mounted_rows(
        &self,
        tree: &Tree,
        slot: Slot,
        focused: Option<NodeId>,
        geometry: ListGeometry,
        rows: &mut Vec<AccessibleRow>,
    ) -> usize {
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
        rows.reserve(span.len() + 1);
        let mut publish = |rank: usize, known: Option<NodeId>| {
            let id = known
                .or_else(|| index.select(rank))
                .unwrap_or_else(|| unreachable!("ranks below the visible count select a row"));
            let position = row_start(index, id, geometry);
            if position >= geometry.length {
                return;
            }
            let realized = if geometry.estimated || index.sticky.is_some() {
                // Measured admission leaves holes, and a sticky island can precede
                // the window. Identity lookup still guarantees each slot names id.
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
        geometry.count
    }

    /// Selects logical viewport ranks and their immediate neighbours without walking
    /// collapsed rows or the mounted reservoir.
    fn accessible_windowed_rows(
        &self,
        tree: &Tree,
        list: NodeId,
        logical: &Windowed,
        geometry: ListGeometry,
        focused: Option<NodeId>,
        buffers: &mut AccessibleRowBuffers,
    ) -> usize {
        let AccessibleRowBuffers { rows, ranks, .. } = buffers;
        let offset = main_axis(self.list_offset(list), geometry.axis);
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
        ranks.extend(span);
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
        rows.extend(ranks.iter().copied().filter_map(|rank| {
            let row = logical
                .rows
                .select(rank)
                .unwrap_or_else(|| unreachable!("visible ranks select a logical row"));
            let start = row_start(&logical.rows, row, geometry);
            if start >= geometry.length {
                return None;
            }
            let position = device_position(start, offset, scale);
            // Measured windowed rows (estimated mode) each take their own extent.
            let geometry = ListGeometry {
                extent: row_extent(&logical.rows, row, geometry),
                ..geometry
            };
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
                        RowGeometry::Estimated(geometry.row_placement(&effective, position, scale))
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
        }));
        count as usize
    }

    /// Reveals the cursor by retained row geometry, including unmounted placeholders.
    pub(super) fn reveal_selection_cursor(&mut self, tree: &Tree, list: NodeId, row: LogicalRow) {
        let Some(slot) = self.nodes.slot(list) else {
            return;
        };
        let geometry = self.list_geometry(tree, slot, self.scale.unwrap_or(1.0));
        if geometry.viewport <= 0.0 || list_cross(geometry) <= 0.0 {
            return;
        }
        let (start, extent) = if let Some(logical) = self.windowed_lists.get(&list) {
            (
                row_start(&logical.rows, row, geometry),
                row_extent(&logical.rows, row, geometry),
            )
        } else {
            let index = self
                .list_indices
                .get(&list)
                .unwrap_or_else(|| unreachable!("laid-out list index"));
            let node = index
                .logical_node(row)
                .unwrap_or_else(|| unreachable!("bounded selection row"));
            (
                row_start(index, node, geometry),
                row_extent(index, node, geometry),
            )
        };
        let current = main_axis(self.list_offset(list), geometry.axis);
        let desired =
            match self.sticky_reveal(tree, list, geometry, row, start, start + extent, current) {
                ListReveal::Offset(desired) => desired,
                ListReveal::Pinned { .. } => current,
            };
        if self
            .nodes
            .get_mut(slot)
            .scroll
            .as_mut()
            .unwrap_or_else(|| unreachable!("lists scroll"))
            .consume(&mut along(geometry.axis, current - desired))
        {
            self.animation.indicator_scrolled(list);
        }
        self.focus.reveal = Some(list);
        self.a11y_dirty = true;
    }

    /// Scroll-only list navigation leaves selection, anchor and cursor unchanged.
    pub(super) fn scroll_selection_list(&mut self, tree: &Tree, list: NodeId, name: &str) {
        let Some(slot) = self.nodes.slot(list) else {
            return;
        };
        let geometry = self.list_geometry(tree, slot, self.scale.unwrap_or(1.0));
        let current = main_axis(self.list_offset(list), geometry.axis);
        let desired = match name {
            "home" => 0.0,
            "end" => geometry.length,
            "pageup" => current - f64::from(geometry.viewport),
            "pagedown" => current + f64::from(geometry.viewport),
            _ => return,
        };
        if self
            .nodes
            .get_mut(slot)
            .scroll
            .as_mut()
            .unwrap_or_else(|| unreachable!("lists scroll"))
            .consume(&mut along(geometry.axis, current - desired))
        {
            self.animation.indicator_scrolled(list);
        }
        self.a11y_dirty = true;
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
        let desired = match self.sticky_reveal(tree, list, geometry, row, start, end, current) {
            ListReveal::Offset(desired) => desired,
            ListReveal::Pinned { .. } => current,
        };
        let scroll = self
            .nodes
            .get_mut(slot)
            .scroll
            .as_deref_mut()
            .unwrap_or_else(|| unreachable!("lists scroll"));
        let mut delta = along(geometry.axis, current - desired);
        if scroll.consume(&mut delta) {
            self.animation.indicator_scrolled(list);
        }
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
        self.invalidate_placements(|renderer| renderer.row_list(row));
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
        // Outline lists are vertical, so the row's width is its cross size.
        if let Some(outline) = row_props.outline_row {
            let gutter = layout::device(super::outline::gutter(outline), scale);
            layout::outline_gutter_style(&mut row_style, gutter, local.width);
        }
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
    limit: usize,
) -> Vec<(NodeId, f32)> {
    if geometry.viewport <= 0.0 || list_cross(geometry) <= 0.0 {
        return Vec::new();
    }
    let lower = (offset - geometry.overscan).max(0.0);
    let upper = offset + f64::from(geometry.viewport) + geometry.overscan;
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
    for span in spans.take(limit) {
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

/// Insert before truncating, so a distant pin cannot be starved by viewport rows.
/// The separate pin phase preserves surface-wide focus > pin > anchor > viewport
/// > overscan priority while all five phases share one computation budget.
fn prioritize_measured_pin(
    mut candidates: Vec<(NodeId, u8)>,
    pin: Option<NodeId>,
    focus: Option<NodeId>,
    sticky_phase: bool,
) -> Vec<(NodeId, u8)> {
    for (_, priority) in &mut candidates {
        if sticky_phase && *priority > 0 {
            *priority += 1;
        }
    }
    if let Some(pin) = pin {
        candidates.retain(|&(row, _)| row != pin);
        let position = usize::from(
            candidates
                .first()
                .is_some_and(|&(row, _)| Some(row) == focus),
        );
        candidates.insert(position, (pin, u8::from(Some(pin) != focus)));
        candidates.truncate(MAX_ADMITTED_ROWS);
    }
    candidates
}

/// One mounted row of a measured windowed list's layout window; see
/// `windowed_candidates`.
#[derive(Clone, Copy)]
struct WindowedCandidate {
    id: NodeId,
    row: LogicalRow,
    /// The layout phase that measures it, as in `candidate_order`: 0 holds the focus
    /// reveal, 1 is the sticky pin, 2 is the leading row, 3 intersects the viewport,
    /// and 4 is overscan.
    priority: u8,
}

/// Measurement and placement order of a measured windowed list at `offset`: at most
/// `MAX_ADMITTED_ROWS` of its mounted, shown, positive rows inside the layout window,
/// by phase priority, then viewport distance, then logical order. Mounted spans are
/// walked from the leading row forward until the cap, and backward over at most
/// `MAX_ADMITTED_ROWS` logical rows before it, so the cost is bounded by the cap,
/// never by the mounted rows of the window. Overscan rows farther above that stretch
/// wait until they come nearer.
fn windowed_candidates(
    state: &Windowed,
    geometry: ListGeometry,
    offset: f64,
    focus: Option<NodeId>,
    pin: Option<NodeId>,
    sticky_phase: bool,
) -> Vec<WindowedCandidate> {
    let rows = &state.rows;
    if geometry.viewport <= 0.0 || list_cross(geometry) <= 0.0 {
        return Vec::new();
    }
    let gap = geometry.gap;
    let padding = f64::from(geometry.start);
    let viewport = f64::from(geometry.viewport);
    let lower = (offset - geometry.overscan).max(0.0);
    let upper = offset + viewport + geometry.overscan;
    let first = rows
        .seek(lower, gap, padding)
        .unwrap_or(LogicalRow(rows.count()));
    let end = rows.seek(upper, gap, padding).map_or(rows.count(), |row| {
        row.0 + u32::from(row_start(rows, row, geometry) < upper)
    });
    let anchor = rows
        .seek(offset.max(0.0), gap, padding)
        .filter(|row| row.0 < end);
    let leading = anchor.map_or(end, |row| row.0).clamp(first.0, end);
    // A shown, positive row starting inside the window, with its viewport distance.
    let distance = |row: LogicalRow| {
        let info = core_invariant(rows.row_info(row));
        let start = row_start(rows, row, geometry);
        (info.visible && info.extent > 0.0 && start < upper && start < geometry.length).then(|| {
            (offset - (start + info.extent))
                .max(start - offset - viewport)
                .max(0.0)
        })
    };
    let mut keyed = Vec::new();
    let walk = |from: u32, to: u32, limit: usize, keyed: &mut Vec<_>| {
        let spans = core_invariant(rows.spans(&state.binding, LogicalRow(from)..LogicalRow(to)));
        for span in spans {
            if keyed.len() >= limit {
                break;
            }
            let RowSpan::Mounted { row, slot } = span else {
                continue;
            };
            let id = state
                .binding
                .node(slot)
                .unwrap_or_else(|| unreachable!("mounted spans name bound slots"));
            if let Some(distance) = distance(row) {
                keyed.push((distance, row, id));
            }
        }
    };
    walk(leading, end, MAX_ADMITTED_ROWS, &mut keyed);
    let before = leading
        .saturating_sub(u32::try_from(MAX_ADMITTED_ROWS).unwrap_or(u32::MAX))
        .max(first.0);
    walk(before, leading, usize::MAX, &mut keyed);
    let priority = |row: LogicalRow, distance: f64, id: NodeId| {
        if Some(id) == focus {
            0
        } else if Some(row) == anchor {
            1
        } else if distance == 0.0 {
            2
        } else {
            3
        }
    };
    keyed.sort_by(|left, right| {
        priority(left.1, left.0, left.2)
            .cmp(&priority(right.1, right.0, right.2))
            .then_with(|| left.0.total_cmp(&right.0))
            .then_with(|| left.1.cmp(&right.1))
    });
    let mut candidates: Vec<_> = keyed
        .into_iter()
        .take(MAX_ADMITTED_ROWS)
        .map(|(distance, row, id)| WindowedCandidate {
            id,
            row,
            priority: priority(row, distance, id),
        })
        .collect();
    // A focus reveal outside both walks still leads, as `candidate_order` puts it.
    if let Some(id) = focus
        && let Some(&row) = state.identities.get(&id)
        && (first.0..end).contains(&row.0)
        && !candidates.iter().any(|candidate| candidate.id == id)
        && distance(row).is_some()
    {
        candidates.truncate(MAX_ADMITTED_ROWS - 1);
        candidates.insert(
            0,
            WindowedCandidate {
                id,
                row,
                priority: 0,
            },
        );
    }
    prioritize_windowed_pin(candidates, state, pin, focus, sticky_phase)
}

/// Adds the active mounted pin without walking any part of its intervening gap.
fn prioritize_windowed_pin(
    mut candidates: Vec<WindowedCandidate>,
    state: &Windowed,
    pin: Option<NodeId>,
    focus: Option<NodeId>,
    sticky_phase: bool,
) -> Vec<WindowedCandidate> {
    if sticky_phase {
        for candidate in &mut candidates {
            if candidate.priority > 0 {
                candidate.priority += 1;
            }
        }
    }
    if let Some(id) = pin
        && let Some(&row) = state.identities.get(&id)
        && core_invariant(state.rows.row_info(row)).visible
        && core_invariant(state.rows.row_info(row)).extent > 0.0
    {
        candidates.retain(|candidate| candidate.id != id);
        let position = usize::from(
            candidates
                .first()
                .is_some_and(|candidate| Some(candidate.id) == focus),
        );
        candidates.insert(
            position,
            WindowedCandidate {
                id,
                row,
                priority: u8::from(Some(id) != focus),
            },
        );
        candidates.truncate(MAX_ADMITTED_ROWS);
    }
    candidates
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
    sticky_phase: bool,
    tree: &Tree,
    id: NodeId,
    geometry: ListGeometry,
    offset: f64,
    reveal: Option<NodeId>,
    sticky: Option<super::list_sticky::StickyPlacement>,
) -> WindowKey {
    WindowKey {
        sticky_phase,
        offset: offset.to_bits(),
        gap: geometry.gap.to_bits(),
        padding_start: geometry.start.to_bits(),
        viewport: geometry.viewport.to_bits(),
        overscan: geometry.overscan.to_bits(),
        measurable: list_cross(geometry) > 0.0,
        focus_row: list_row_of(tree, id, reveal),
        sticky_marker: sticky.map(|placement| {
            (
                placement.row,
                if geometry.horizontal {
                    placement.occupied.width
                } else {
                    placement.occupied.height
                }
                .to_bits(),
            )
        }),
        metadata_identity: props(live(tree, id))
            .and_then(|props| props.list.as_deref())
            .map_or(0, |config| config.row_metadata.entries().as_ptr() as usize),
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
    let upper = offset + f64::from(geometry.viewport) + geometry.overscan;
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

/// Caller-owned viewport storage retained between selection paint recordings.
#[derive(Default)]
pub(super) struct AccessibleRowBuffers {
    pub(super) rows: Vec<AccessibleRow>,
    ranks: Vec<u32>,
    #[cfg(test)]
    pub(super) growths: usize,
}

#[cfg(test)]
impl AccessibleRowBuffers {
    fn note_growth(&mut self, capacity: usize) {
        if self.capacity() > capacity {
            self.growths += 1;
        }
    }

    /// Counts retained row/rank slots so tests detect fresh recording allocations.
    pub(super) fn capacity(&self) -> usize {
        self.rows.capacity() + self.ranks.capacity()
    }
}

/// What a list publishes to assistive technology; see `Renderer::accessible_rows`.
pub(super) struct AccessibleRows {
    /// Visible rows, hidden ones excluded.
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

impl Renderer {
    fn fixed_desired(
        &self,
        id: NodeId,
        geometry: ListGeometry,
        offset: f64,
        scale: f32,
        limit: usize,
    ) -> Vec<(NodeId, f32)> {
        let ListGeometry {
            start,
            stride,
            length,
            overscan,
            ..
        } = geometry;
        if let Some(state) = self.windowed_lists.get(&id) {
            windowed_desired(state, geometry, offset, scale, limit)
        } else {
            let (first, last) = geometry.rank_span(offset, overscan);
            let index = self
                .list_indices
                .get(&id)
                .unwrap_or_else(|| unreachable!("list index"));
            let mut desired = Vec::new();
            // Finite nonnegative ranks are bounded by the number of core children.
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            for (rank_offset, id) in index
                .range(
                    first as usize,
                    (last as usize).saturating_sub(first as usize),
                )
                .take(limit)
                .enumerate()
            {
                let position = f64::from(start) + (first + count_points(rank_offset)) * stride;
                if position >= length {
                    break;
                }
                desired.push((id, device_position(position, offset, scale)));
            }
            desired
        }
    }

    fn update_sticky(
        &mut self,
        tree: &Tree,
        id: NodeId,
        geometry: ListGeometry,
        offset: f64,
        scale: f32,
    ) {
        if let Some(placed) = self.placements.placed.get(&id)
            && self
                .list_indices
                .get(&id)
                .is_some_and(|index| index.sticky.is_some())
            && let Some(inputs) = self.placement_inputs(tree, id, geometry, offset)
            && placed.inputs == inputs
        {
            // Row work and remembered-extent eviction invalidate this same memo.
            // Reuse only within its pass; geometry, metadata, offset and revision
            // are all part of the inputs, including changes hidden by clipping.
            #[cfg(test)]
            {
                self.placements.sticky_skipped += 1;
                let previous = self
                    .list_indices
                    .get(&id)
                    .and_then(RowIndex::sticky_placement);
                self.compute_sticky(tree, id, geometry, offset, scale);
                assert_eq!(
                    previous,
                    self.list_indices
                        .get(&id)
                        .and_then(RowIndex::sticky_placement),
                    "a skipped sticky selection must be a no-op"
                );
            }
            return;
        }
        self.compute_sticky(tree, id, geometry, offset, scale);
    }

    fn compute_sticky(
        &mut self,
        tree: &Tree,
        id: NodeId,
        geometry: ListGeometry,
        offset: f64,
        scale: f32,
    ) {
        let metadata = &props(live(tree, id))
            .and_then(|props| props.list.as_deref())
            .unwrap_or_else(|| unreachable!("realized list config"))
            .row_metadata;
        let index = self
            .list_indices
            .get_mut(&id)
            .unwrap_or_else(|| unreachable!("list index"));
        super::list_sticky::StickyState::synchronize(&mut index.sticky, metadata);
        let Some(mut state) = index.sticky.take() else {
            return;
        };
        let previous = state.placement;
        state.placement = sticky_placement(
            &mut state.index,
            index,
            self.windowed_lists.get(&id),
            geometry,
            offset,
            scale,
        );
        if let Some(placement) = state.placement.as_mut()
            && let Some(node) = placement.node
        {
            let row_props =
                props(live(tree, node)).unwrap_or_else(|| unreachable!("list row props"));
            let effective = super::overlay::effective(row_props, self.activity(node, row_props));
            let (before, after) = effective.margin.map_or((0.0, 0.0), |margin| {
                if geometry.horizontal {
                    (margin.top.get(), margin.bottom.get())
                } else {
                    (margin.left.get(), margin.right.get())
                }
            });
            placement.clip_cross(
                before,
                after,
                f64::from(list_cross(geometry) / scale),
                geometry.sticky_clip(scale),
                geometry.horizontal,
            );
        }
        if let (Some(previous), Some(current)) = (previous, state.placement.as_mut()) {
            let mut unready = previous;
            unready.ready = false;
            if unready == *current {
                current.ready = previous.ready;
            }
        }
        self.list_indices
            .get_mut(&id)
            .unwrap_or_else(|| unreachable!("list index"))
            .sticky = Some(state);
    }

    /// A measured pin is ready only after its ordinary budgeted layout succeeds.
    fn refresh_measured_sticky(&mut self, id: NodeId) {
        let ready = self
            .list_indices
            .get(&id)
            .and_then(RowIndex::sticky_placement)
            .and_then(|placement| placement.node)
            .is_some_and(|node| {
                let index = self
                    .list_indices
                    .get(&id)
                    .unwrap_or_else(|| unreachable!("list index"));
                index.measured(node)
                    && self
                        .nodes
                        .slot(node)
                        .is_some_and(|row| !self.layout.dirty(self.nodes.get(row).layout))
                    && self.nodes.slot(id).is_some_and(|list| {
                        self.nodes
                            .slot(node)
                            .is_some_and(|row| self.nodes.get(list).children.contains(&row))
                    })
            });
        if let Some(placement) = self
            .list_indices
            .get_mut(&id)
            .and_then(|index| index.sticky.as_mut())
            .and_then(|state| state.placement.as_mut())
        {
            placement.ready = ready;
        }
    }

    fn admit_fixed_sticky(
        &mut self,
        tree: &Tree,
        id: NodeId,
        geometry: ListGeometry,
        offset: f64,
        scale: f32,
        desired: Vec<(NodeId, f32)>,
    ) -> Vec<(NodeId, f32)> {
        let index = self
            .list_indices
            .get(&id)
            .unwrap_or_else(|| unreachable!("list index"));
        if index.sticky.is_none() {
            return desired;
        }
        let pin = index
            .sticky_placement()
            .and_then(|placement| placement.node);
        let focus = list_row_of(tree, id, self.focus.reveal.or(self.focus.revealed));
        let already_admitted = self.row_work.admitted.get(&id).map_or(0, HashSet::len);
        if desired.len() + already_admitted <= MAX_ADMITTED_ROWS - 2 {
            // fixed_desired is already unique and in core order. Only the two
            // priority pins can duplicate it; avoid a second deduplication set
            // and sorting all rows.
            #[cfg(test)]
            let reference = {
                self.placements.fast_admissions += 1;
                let budget = self.row_work.admitted.clone();
                let mut visible_geometry = geometry;
                visible_geometry.overscan = 0.0;
                let mut candidates =
                    self.fixed_desired(id, visible_geometry, offset, scale, MAX_ADMITTED_ROWS);
                candidates.extend(desired.iter().copied());
                let expected = self
                    .admit_fixed_sticky_prioritized(tree, id, geometry, offset, scale, candidates);
                self.row_work.admitted = budget;
                expected
            };
            let index = self
                .list_indices
                .get(&id)
                .unwrap_or_else(|| unreachable!("list index"));
            let mut admitted = desired;
            for row in focus.into_iter().chain(pin) {
                let position = admitted
                    .binary_search_by_key(&index.core_position(row), |&(node, _)| {
                        index.core_position(node)
                    });
                if let Err(position) = position {
                    let start = self.mounted_row_start(id, row, index, geometry);
                    admitted.insert(position, (row, device_position(start, offset, scale)));
                }
            }
            // The conservative fit check includes every previously admitted row,
            // so the union cannot hit the cap, regardless of overlap or priority.
            self.row_work
                .admitted
                .entry(id)
                .or_default()
                .extend(admitted.iter().map(|&(row, _)| row));
            #[cfg(test)]
            assert_eq!(
                admitted, reference,
                "fast admission must match viewport-first admission"
            );
            return admitted;
        }
        self.admit_fixed_sticky_prioritized(tree, id, geometry, offset, scale, desired)
    }

    fn admit_fixed_sticky_prioritized(
        &mut self,
        tree: &Tree,
        id: NodeId,
        geometry: ListGeometry,
        offset: f64,
        scale: f32,
        desired: Vec<(NodeId, f32)>,
    ) -> Vec<(NodeId, f32)> {
        let index = self
            .list_indices
            .get(&id)
            .unwrap_or_else(|| unreachable!("list index"));
        let pin = index
            .sticky_placement()
            .and_then(|placement| placement.node);
        let focus = list_row_of(tree, id, self.focus.reveal.or(self.focus.revealed));
        let mut admitted = Vec::new();
        let mut seen = HashSet::new();
        for row in focus.into_iter().chain(pin) {
            if seen.insert(row) && self.row_work.admit(id, row) {
                let position = self.mounted_row_start(id, row, index, geometry);
                admitted.push((row, device_position(position, offset, scale)));
            }
        }
        for entry in desired {
            if seen.insert(entry.0) && self.row_work.admit(id, entry.0) {
                admitted.push(entry);
            }
        }
        // Preserve ordinary tree/paint order. Sticky translation is consumed only
        // by later presentation stages, never written into the row's Taffy layout.
        admitted.sort_unstable_by_key(|&(row, _)| index.core_position(row));
        admitted
    }
}

/// Maps a point to the last logical start that has reached it, including hidden
/// boundaries and the last row when trailing padding extends beyond all row ends.
fn sticky_leading_row(
    index: &RowIndex,
    windowed: Option<&Windowed>,
    geometry: ListGeometry,
    edge: f64,
) -> Option<LogicalRow> {
    let leading = windowed
        .map_or_else(
            || {
                index
                    .seek(edge, geometry.gap, f64::from(geometry.start))
                    .map(|node| {
                        index
                            .core_position(node)
                            .unwrap_or_else(|| unreachable!("seek names an indexed row"))
                    })
                    .map(|position| {
                        LogicalRow(
                            u32::try_from(position)
                                .unwrap_or_else(|_| unreachable!("core row cap")),
                        )
                    })
            },
            |state| {
                state
                    .rows
                    .seek(edge, geometry.gap, f64::from(geometry.start))
            },
        )
        .or_else(|| {
            let count = windowed.map_or_else(
                || {
                    u32::try_from(index.row_count())
                        .unwrap_or_else(|_| unreachable!("core row cap"))
                },
                |state| state.rows.count(),
            );
            count.checked_sub(1).map(LogicalRow)
        })?;
    let leading_start = windowed.map_or_else(
        || {
            row_start(
                index,
                index
                    .logical_node(leading)
                    .unwrap_or_else(|| unreachable!("seek row")),
                geometry,
            )
        },
        |state| row_start(&state.rows, leading, geometry),
    );
    if leading_start > edge {
        leading.0.checked_sub(1).map(LogicalRow)
    } else {
        Some(leading)
    }
}

fn sticky_placement(
    sticky: &mut super::list_sticky::StickyIndex,
    index: &RowIndex,
    windowed: Option<&Windowed>,
    geometry: ListGeometry,
    offset: f64,
    scale: f32,
) -> Option<super::list_sticky::StickyPlacement> {
    #[cfg(feature = "test-support")]
    let _selection_work = super::list_sticky::SelectionWork::begin();
    if geometry.viewport <= 0.0 || list_cross(geometry) <= 0.0 {
        return None;
    }
    let edge = offset + f64::from(geometry.start);
    let leading = sticky_leading_row(index, windowed, geometry, edge)?;
    let interval = sticky.interval(leading)?;
    let row = interval.row;
    let node = windowed.map_or_else(
        || index.logical_node(row),
        |state| {
            state.binding.slot(row).map(|slot| {
                state
                    .binding
                    .node(slot)
                    .unwrap_or_else(|| unreachable!("bound slots name mounted nodes"))
            })
        },
    );
    let (visible, natural, extent) = windowed.map_or_else(
        || {
            let node = node.unwrap_or_else(|| unreachable!("validated mounted metadata"));
            (
                index
                    .row_info(node)
                    .unwrap_or_else(|| unreachable!("logical nodes are indexed"))
                    .0,
                row_start(index, node, geometry),
                row_extent(index, node, geometry),
            )
        },
        |state| {
            (
                core_invariant(state.rows.row_info(row)).visible,
                row_start(&state.rows, row, geometry),
                row_extent(&state.rows, row, geometry),
            )
        },
    );
    sticky.set_drawable(row, visible && extent > 0.0);
    if !visible || extent <= 0.0 || natural > edge {
        return None;
    }
    let next = interval.next.map(|next| {
        windowed.map_or_else(
            || {
                row_start(
                    index,
                    index
                        .logical_node(next)
                        .unwrap_or_else(|| unreachable!("validated metadata")),
                    geometry,
                )
            },
            |state| row_start(&state.rows, next, geometry),
        )
    });
    let origin = super::list_sticky::sticky_origin(
        natural - f64::from(geometry.start),
        offset,
        extent,
        next.map(|start| start - f64::from(geometry.start)),
    );
    Some(super::list_sticky::StickyPlacement::fixed(
        row,
        node,
        origin,
        extent,
        geometry.sticky_clip(scale),
        f64::from(list_cross(geometry) / scale),
        geometry.horizontal,
    ))
}

/// How a commit that removes list `id`'s anchor row restores its offset, from the
/// list's current declaration.
fn list_shape(tree: &Tree, id: NodeId) -> Shape {
    Shape::of(
        props(live(tree, id))
            .and_then(|props| props.list.as_deref())
            .is_some_and(|config| config.outline),
    )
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
    /// List-local padding-box clip in logical coordinates relative to its leading
    /// padding edges. Push-up may occupy padding before being clipped at the border.
    fn sticky_clip(self, scale: f32) -> super::list_sticky::OccupiedRect {
        let cross = f64::from(list_cross(self) / scale);
        if self.horizontal {
            super::list_sticky::OccupiedRect {
                x: -f64::from(self.start),
                y: -f64::from(self.padding.top / scale),
                width: f64::from(self.viewport),
                height: cross + f64::from((self.padding.top + self.padding.bottom) / scale),
            }
        } else {
            super::list_sticky::OccupiedRect {
                x: -f64::from(self.padding.left / scale),
                y: -f64::from(self.start),
                width: cross + f64::from((self.padding.left + self.padding.right) / scale),
                height: f64::from(self.viewport),
            }
        }
    }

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
    /// the visible row count.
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
    Snapshot(Box<RowIndex>),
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

/// Where a reorder drag over a list would insert its row: between the nearest
/// positive visible rows on either side of the pointer. Hidden and zero-extent rows
/// never bound a gap, so every gap is one the user sees.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct ReorderGap {
    /// Logical index of the row before the gap; `None` before the first row.
    pub(super) before: Option<u32>,
    /// Logical index of the row after the gap; `None` after the last row.
    pub(super) after: Option<u32>,
    /// Leading main-axis edge of the 2-point indicator, in logical points from the
    /// list's leading padding edge at its current offset.
    pub(super) line: f64,
    /// Cross-axis start and length of the list's content box, in logical points from
    /// its padding box.
    pub(super) cross: (f64, f64),
    /// The list's axis is horizontal, so `line` is an x offset.
    pub(super) horizontal: bool,
}

/// Thickness of the reorder insertion indicator, in logical points.
pub(super) const REORDER_LINE: f64 = 2.0;

/// A gap found in one index's key space; see `gap_at`.
struct KeyedGap<Key> {
    /// The positive row nearest the content coordinate, which bounds the gap.
    row: Key,
    before: Option<Key>,
    after: Option<Key>,
    /// The indicator's main-axis start in content coordinates.
    line: f64,
}

/// The positive rows around content coordinate `content` of a list held by `index`,
/// and the indicator's main-axis start in content coordinates. Past either end the
/// first or last row bounds the gap. O(log n): the index's seek, or rank arithmetic
/// and its select in fixed mode.
fn gap_at<R: ListRows>(
    index: &R,
    geometry: ListGeometry,
    content: f64,
    visible: usize,
    select: impl Fn(usize) -> Option<R::Key>,
) -> Option<KeyedGap<R::Key>>
where
    R::Key: Copy,
{
    let (row, rank) = if geometry.estimated {
        let row = index
            .seek(content, geometry.gap, f64::from(geometry.start))
            .or_else(|| index.last_positive())?;
        (row, None)
    } else {
        let last = visible.checked_sub(1)?;
        let steps = (content - f64::from(geometry.start)) / geometry.stride;
        // A NaN (zero stride) or negative quotient lands on the first row.
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        // Saturating float conversion; the result is clamped to the row count.
        let rank = (steps.floor().max(0.0) as usize).min(last);
        (select(rank)?, Some(rank))
    };
    let neighbor = |after: bool| match rank {
        Some(rank) if after => select(rank + 1),
        Some(rank) => rank.checked_sub(1).and_then(&select),
        None => index.positive_neighbor(row, after),
    };
    let start = row_start(index, row, geometry);
    let end = start + row_extent(index, row, geometry);
    let (before, after) = if content < f64::midpoint(start, end) {
        (neighbor(false), Some(row))
    } else {
        (Some(row), neighbor(true))
    };
    let before_end =
        before.map(|row| row_start(index, row, geometry) + row_extent(index, row, geometry));
    let after_start = after.map(|row| row_start(index, row, geometry));
    // Centred in the gap between two rows; inside the content at either end.
    let line = match (before_end, after_start) {
        (Some(end), Some(start)) => f64::midpoint(end, start) - REORDER_LINE / 2.0,
        (None, Some(start)) => start,
        (Some(end), None) => end - REORDER_LINE,
        (None, None) => return None,
    };
    Some(KeyedGap {
        row,
        before,
        after,
        line,
    })
}

impl Renderer {
    /// The list's content coordinate under window point `position`, clamped to its
    /// viewport on the main axis, with its geometry and offset; `None` when the list
    /// was not painted in the latest frame or the point is outside its cross extent.
    fn list_point(
        &self,
        tree: &Tree,
        list: NodeId,
        position: gpui::Point<gpui::Pixels>,
    ) -> Option<(ListGeometry, f64, f64)> {
        let slot = self.nodes.slot(list)?;
        let state = self.nodes.get(slot);
        let painted = state
            .painted
            .filter(|painted| painted.frame == self.frame)?;
        let scale = self.scale.unwrap_or(1.0);
        let padding =
            super::paint::padding_box(painted.bounds, self.layout.border(state.layout), scale);
        let geometry = self.list_geometry(tree, slot, scale);
        let (main, cross, main_start, cross_start, cross_length) = if geometry.horizontal {
            (
                position.x,
                position.y,
                padding.left(),
                padding.top(),
                padding.size.height,
            )
        } else {
            (
                position.y,
                position.x,
                padding.top(),
                padding.left(),
                padding.size.width,
            )
        };
        if cross < cross_start || cross >= cross_start + cross_length {
            return None;
        }
        let offset = main_axis(self.list_offset(list), geometry.axis);
        let along = f64::from(main - main_start).clamp(0.0, f64::from(geometry.viewport));
        Some((geometry, along + offset, offset))
    }

    /// The insertion gap of reorderable `list` under window point `position`, and the
    /// logical row nearest the point, which bounds it. O(log n) in the list's logical
    /// rows, placeholders of a windowed list included.
    pub(super) fn reorder_gap(
        &self,
        tree: &Tree,
        list: NodeId,
        position: gpui::Point<gpui::Pixels>,
    ) -> Option<(ReorderGap, u32)> {
        let (geometry, content, offset) = self.list_point(tree, list, position)?;
        let gap = if let Some(state) = self.windowed_lists.get(&list) {
            let rows = &state.rows;
            let gap = gap_at(
                rows,
                geometry,
                content,
                rows.visible_count() as usize,
                |rank| u32::try_from(rank).ok().and_then(|rank| rows.select(rank)),
            )?;
            KeyedGap {
                row: gap.row.0,
                before: gap.before.map(|row| row.0),
                after: gap.after.map(|row| row.0),
                line: gap.line,
            }
        } else {
            let index = self.list_indices.get(&list)?;
            let gap = gap_at(index, geometry, content, index.len(), |rank| {
                index.select(rank)
            })?;
            let logical = |row: NodeId| {
                index
                    .core_position(row)
                    .and_then(|position| u32::try_from(position).ok())
                    .unwrap_or_else(|| unreachable!("indexed rows have core positions"))
            };
            KeyedGap {
                row: logical(gap.row),
                before: gap.before.map(logical),
                after: gap.after.map(logical),
                line: gap.line,
            }
        };
        // Padding and border are device pixels, as `list_cross` returns them.
        let scale = f64::from(self.scale.unwrap_or(1.0));
        let leading = if geometry.horizontal {
            geometry.padding.top
        } else {
            geometry.padding.left
        };
        let reorder = ReorderGap {
            before: gap.before,
            after: gap.after,
            line: gap.line - offset,
            cross: (
                f64::from(leading) / scale,
                (f64::from(list_cross(geometry)) / scale).max(0.0),
            ),
            horizontal: geometry.horizontal,
        };
        Some((reorder, gap.row))
    }

    /// The mounted direct row of `list` under window point `position`, for a press on
    /// a row that has no hit region of its own; `None` over a gap or a placeholder.
    pub(super) fn list_row_at(
        &self,
        tree: &Tree,
        list: NodeId,
        position: gpui::Point<gpui::Pixels>,
    ) -> Option<NodeId> {
        let (geometry, content, _) = self.list_point(tree, list, position)?;
        let (_, row) = self.reorder_gap(tree, list, position)?;
        let node = match self.windowed_lists.get(&list) {
            Some(state) => state
                .binding
                .slot(LogicalRow(row))
                .and_then(|slot| state.binding.node(slot)),
            None => self
                .list_indices
                .get(&list)
                .and_then(|index| index.logical_node(LogicalRow(row))),
        }?;
        let index = self.list_indices.get(&list)?;
        let start = self.mounted_row_start(list, node, index, geometry);
        let extent = self.mounted_row_extent(list, node, index, geometry);
        (start <= content && content < start + extent).then_some(node)
    }

    /// Logical index of direct row `row` of `list`: its binding in a windowed list,
    /// its core position otherwise. `None` for a row the list does not mount.
    pub(super) fn list_row_index(&self, list: NodeId, row: NodeId) -> Option<u32> {
        match self.windowed_lists.get(&list) {
            Some(state) => state.identities.get(&row).map(|row| row.0),
            None => self
                .list_indices
                .get(&list)?
                .core_position(row)
                .and_then(|position| u32::try_from(position).ok()),
        }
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
    fn distant_row_positions_subtract_before_narrowing() {
        for scale in [1.0, 1.25, 2.0] {
            for prefix in [25_000_000.0, 281_474_976_710_600.0] {
                assert_eq!(
                    device_position(prefix + 0.25, prefix, scale).to_bits(),
                    (0.25 * scale).to_bits()
                );
            }
        }
    }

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

    #[test]
    fn sticky_fixed_gap_hidden_and_zero_extent_do_not_resurrect()
    -> Result<(), tansy_core::ValueError> {
        use super::super::list_sticky::StickyIndex;
        use tansy_core::{ListMetadata, ListRowKind, ListRowMetadata};
        let metadata = ListMetadata::new(&[
            ListRowMetadata::new(0, ListRowKind::Header, true)?,
            ListRowMetadata::new(3, ListRowKind::Header, true)?,
        ])?;
        let mut sticky = StickyIndex::new(&metadata);
        let mut index = RowIndex::build_extents((0..10).map(|row| (id(row), true, ITEM)));
        let geometry = geometry(false);
        let pushed = sticky_placement(&mut sticky, &index, None, geometry, 69.0, 1.0)
            .unwrap_or_else(|| unreachable!("expected test placement"));
        assert_eq!(pushed.row, LogicalRow(0));
        assert_eq!(pushed.origin, -17.0);
        index.set_visible(id(3), false);
        assert!(sticky_placement(&mut sticky, &index, None, geometry, 72.0, 1.0).is_none());
        index.set_visible(id(3), true);
        assert_eq!(
            sticky_placement(&mut sticky, &index, None, geometry, 72.0, 1.0)
                .unwrap_or_else(|| unreachable!("expected test placement"))
                .row,
            LogicalRow(3)
        );
        let mut zero = geometry;
        zero.extent = 0.0;
        assert!(sticky_placement(&mut sticky, &index, None, zero, 72.0, 1.0).is_none());
        assert!(sticky_placement(&mut sticky, &index, None, geometry, 72.0, 1.0).is_some());
        // Trailing padding can scroll the leading edge beyond every row's end.
        let mut padded = geometry;
        padded.end = 1_000.0;
        padded.length = 1_240.0;
        assert_eq!(
            sticky_placement(&mut sticky, &index, None, padded, 1_000.0, 1.0)
                .map(|placement| placement.row),
            Some(LogicalRow(3))
        );
        Ok(())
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

#[cfg(test)]
mod sticky_tests {
    // Geometry expectations use exact dyadic/whole-point inputs.
    #![allow(clippy::float_cmp)]
    use super::*;
    use crate::application::Surface;
    use crate::tests::OpenActive;
    use gpui::{Entity, TestAppContext, VisualTestContext};
    use std::{error::Error, rc::Rc};
    use tansy_core::{
        Batch, ItemExtent, Kind, Length, ListConfig, ListExtent, ListMetadata, ListRowKind,
        ListRowMetadata, ListRowsRequest, ListRun, NonNegative, Op, Patch, Props, PropsPatch,
        Style,
    };

    type TestResult = Result<(), Box<dyn Error>>;
    const LIST: u64 = 65_536;
    const FIRST: u64 = 65_537;

    fn id(value: u64) -> NodeId {
        NodeId::new(value).unwrap_or_else(|error| unreachable!("valid test fixture: {error}"))
    }

    fn metadata(entries: &[(u32, bool)]) -> ListMetadata {
        ListMetadata::new(
            &entries
                .iter()
                .map(|&(row, sticky)| {
                    ListRowMetadata::new(row, ListRowKind::Header, sticky)
                        .unwrap_or_else(|error| unreachable!("valid test fixture: {error}"))
                })
                .collect::<Vec<_>>(),
        )
        .unwrap_or_else(|error| unreachable!("valid test fixture: {error}"))
    }

    fn config(horizontal: bool, windowed: bool) -> ListConfig {
        ListConfig {
            outline: false,
            reorder: false,
            selection: None,
            axis: if horizontal {
                ListAxis::Horizontal
            } else {
                ListAxis::Vertical
            },
            extent: ListExtent::Fixed(
                ItemExtent::new(20.0)
                    .unwrap_or_else(|error| unreachable!("valid test fixture: {error}")),
            ),
            overscan: Some(
                tansy_core::Overscan::new(0.0)
                    .unwrap_or_else(|error| unreachable!("valid test fixture: {error}")),
            ),
            row_metadata: metadata(&[(0, true), (10_000, true)]),
            windowed,
        }
    }

    fn apply(cx: &mut VisualTestContext, entity: &Entity<Surface>, ops: Vec<Op>) -> TestResult {
        cx.update(|_, cx| {
            entity.update(cx, |surface, cx| {
                surface.apply(
                    Batch {
                        version: tansy_core::PROTOCOL_VERSION,
                        ops,
                    },
                    cx,
                )
            })
        })?;
        Ok(())
    }

    fn with_list(
        config: ListConfig,
        count: u32,
        runs: &[ListRun],
        test: impl FnOnce(&mut VisualTestContext, &Entity<Surface>) -> TestResult,
    ) -> TestResult {
        let windowed = config.windowed;
        let measured = measured_extent(config.extent);
        let intrinsic_extent = match config.extent {
            tansy_core::ListExtent::Estimated(extent) => extent.get(),
            tansy_core::ListExtent::Fixed(_) => 20.0,
        };
        let horizontal = config.axis == ListAxis::Horizontal;
        let mut app = TestAppContext::single();
        let (entity, cx) = app.add_active_window_view(|window, cx| {
            let mut tree = Tree::default();
            tree.add_root(id(0))
                .unwrap_or_else(|error| unreachable!("valid test fixture: {error}"));
            Surface::new(
                tree,
                id(0),
                crate::Options::default().background,
                Rc::new(|_| {}),
                window,
                cx,
            )
        });
        let mut ops = vec![
            Op::Create {
                id: id(LIST),
                kind: Kind::View(Props {
                    style: Style {
                        width: Some(Length::Points(NonNegative::new(100.0)?)),
                        height: Some(Length::Points(NonNegative::new(100.0)?)),
                        ..Style::default()
                    }
                    .into(),
                    list: Some(Box::new(config)),
                    ..Props::default()
                }),
            },
            Op::Append {
                parent: id(0),
                child: id(LIST),
            },
        ];
        for run in runs {
            for row in run.start..run.start + run.count {
                let child = id(FIRST + u64::from(row));
                ops.extend([
                    Op::Create {
                        id: child,
                        kind: Kind::View(Props {
                            press: true,
                            style: if measured {
                                Style {
                                    width: horizontal.then(|| {
                                        Length::Points(
                                            NonNegative::new(intrinsic_extent)
                                                .unwrap_or_else(|_| unreachable!("test extent")),
                                        )
                                    }),
                                    height: (!horizontal).then(|| {
                                        Length::Points(
                                            NonNegative::new(intrinsic_extent)
                                                .unwrap_or_else(|_| unreachable!("test extent")),
                                        )
                                    }),
                                    ..Style::default()
                                }
                            } else {
                                Style::default()
                            }
                            .into(),
                            ..Props::default()
                        }),
                    },
                    Op::Append {
                        parent: id(LIST),
                        child,
                    },
                ]);
            }
        }
        if windowed {
            ops.push(Op::ListRows(Box::new(ListRowsRequest::new(
                id(LIST),
                1,
                count,
                runs.into(),
                Box::new([tansy_core::ListSplice {
                    at: 0,
                    remove: 0,
                    insert: count,
                }]),
            )?)));
        }
        apply(cx, &entity, ops)?;
        test(cx, &entity)
    }

    fn scroll(cx: &mut VisualTestContext, entity: &Entity<Surface>, offset: f64) {
        cx.update(|window, cx| {
            entity.update(cx, |surface, _| {
                let slot = surface
                    .renderer
                    .nodes
                    .slot(id(LIST))
                    .unwrap_or_else(|| unreachable!("expected test state"));
                let axis = live_axis(&surface.tree, id(LIST));
                surface
                    .renderer
                    .nodes
                    .get_mut(slot)
                    .scroll
                    .as_mut()
                    .unwrap_or_else(|| unreachable!("expected test state"))
                    .place_logical(along(axis, offset));
                window.refresh();
            });
        });
    }

    fn placement(
        cx: &mut VisualTestContext,
        entity: &Entity<Surface>,
    ) -> Option<super::super::list_sticky::StickyPlacement> {
        cx.update(|_, cx| {
            entity
                .read(cx)
                .renderer
                .list_indices
                .get(&id(LIST))
                .unwrap_or_else(|| unreachable!("expected test state"))
                .sticky_placement()
        })
    }

    fn measured_config(horizontal: bool, windowed: bool) -> ListConfig {
        let mut declaration = config(horizontal, windowed);
        declaration.extent = ListExtent::Estimated(
            tansy_core::EstimatedItemExtent::new(20.0)
                .unwrap_or_else(|_| unreachable!("test estimate")),
        );
        declaration
    }

    #[test]
    fn each_measurement_pass_resolves_its_held_targets_own_extent() -> TestResult {
        assert_eq!(size_of::<tansy_core::ListScroll>(), 32);
        assert_eq!(size_of::<super::super::NodeState>(), 200);
        for windowed in [false, true] {
            let mut declaration = measured_config(false, windowed);
            declaration.row_metadata = ListMetadata::default();
            with_list(
                declaration,
                2_000,
                &[ListRun {
                    start: 0,
                    count: 2_000,
                }],
                |cx, entity| {
                    cx.update(|window, cx| {
                        entity.update(cx, |surface, cx| -> TestResult {
                            let target = tansy_core::IndexTarget::new(1_000, 0.5, 0.0)?;
                            surface.apply(
                                Batch {
                                    version: tansy_core::PROTOCOL_VERSION,
                                    ops: vec![Op::Patch {
                                        id: id(FIRST + 1_000),
                                        props: PropsPatch {
                                            style: Patch::Set(
                                                Style {
                                                    height: Some(Length::Points(NonNegative::new(
                                                        30.0,
                                                    )?)),
                                                    ..Style::default()
                                                }
                                                .into(),
                                            ),
                                            ..PropsPatch::default()
                                        },
                                    }],
                                },
                                cx,
                            )?;
                            let renderer = &mut surface.renderer;
                            let slot = renderer
                                .nodes
                                .slot(id(LIST))
                                .unwrap_or_else(|| unreachable!("test list"));
                            let geometry =
                                renderer.list_geometry(&surface.tree, slot, window.scale_factor());
                            renderer
                                .focus
                                .scroll_holds
                                .insert(id(LIST), super::super::focus::ScrollHold::Index(target));
                            renderer.row_work.reset();
                            renderer.row_phase = 0;
                            renderer.measurement_frame += 1;
                            renderer.apply_list_scroll(&surface.tree, slot, geometry);
                            // Stop after one measurement phase: later phases must not
                            // be needed to repair this phase's target-extent change.
                            if windowed {
                                renderer.measure_windowed_phase(
                                    &surface.tree,
                                    slot,
                                    geometry,
                                    window,
                                );
                            } else {
                                renderer.layout_measured_list(
                                    &surface.tree,
                                    slot,
                                    geometry,
                                    window,
                                );
                            }
                            assert!(
                                renderer
                                    .list_indices
                                    .get(&id(LIST))
                                    .is_some_and(|index| index.measured(id(FIRST + 1_000)))
                            );
                            let expected = renderer.scroll_destination(
                                &surface.tree,
                                slot,
                                geometry,
                                tansy_core::ScrollTarget::Index(target),
                            );
                            assert_eq!(
                                main_axis(renderer.list_offset(id(LIST)), geometry.axis),
                                expected,
                                "windowed {windowed}"
                            );
                            Ok(())
                        })
                    })
                },
            )?;
        }
        Ok(())
    }

    fn resize_header(
        cx: &mut VisualTestContext,
        entity: &Entity<Surface>,
        row: u32,
        extent: f64,
        horizontal: bool,
    ) -> TestResult {
        let dimension = Some(Length::Points(NonNegative::new(extent)?));
        apply(
            cx,
            entity,
            vec![Op::Patch {
                id: id(FIRST + u64::from(row)),
                props: PropsPatch {
                    style: Patch::Set(
                        Style {
                            width: if horizontal { dimension } else { None },
                            height: if horizontal { None } else { dimension },
                            ..Style::default()
                        }
                        .into(),
                    ),
                    ..PropsPatch::default()
                },
            }],
        )
    }

    #[test]
    fn measured_pin_off_window_tall_resize_anchor_and_quiet_both_modes_axes() -> TestResult {
        for horizontal in [false, true] {
            for windowed in [false, true] {
                let mut declaration = measured_config(horizontal, windowed);
                declaration.row_metadata = metadata(&[(0, true), (900, true)]);
                let runs = if windowed {
                    vec![
                        ListRun { start: 0, count: 1 },
                        ListRun {
                            start: 500,
                            count: 100,
                        },
                    ]
                } else {
                    vec![ListRun {
                        start: 0,
                        count: 1000,
                    }]
                };
                with_list(declaration, 1000, &runs, |cx, entity| {
                    scroll(cx, entity, 10_000.0);
                    let pin = placement(cx, entity).unwrap_or_else(|| unreachable!("measured pin"));
                    assert_eq!(pin.row, LogicalRow(0));
                    assert!(pin.ready);
                    assert_eq!(pin.origin, 0.0);
                    resize_header(cx, entity, 0, 240.0, horizontal)?;
                    let taller =
                        placement(cx, entity).unwrap_or_else(|| unreachable!("tall measured pin"));
                    assert!(taller.ready);
                    assert_eq!(
                        if horizontal {
                            taller.occupied.width
                        } else {
                            taller.occupied.height
                        },
                        100.0
                    );
                    cx.update(|_, cx| {
                        let surface = entity.read(cx);
                        let renderer = &surface.renderer;
                        let offset = main_axis(
                            renderer.list_offset(id(LIST)),
                            live_axis(&surface.tree, id(LIST)),
                        );
                        assert_eq!(
                            offset, 10_220.0,
                            "natural leading row stays at the same screen position"
                        );
                        assert!(
                            renderer
                                .row_work
                                .admitted
                                .get(&id(LIST))
                                .is_some_and(|rows| rows.len() <= MAX_ADMITTED_ROWS
                                    && rows.contains(&id(FIRST)))
                        );
                        assert!(renderer.row_work.computations.len() <= ROW_COMPUTATIONS_PER_FRAME);
                    });
                    for _ in 0..3 {
                        cx.update(|window, _| window.refresh());
                    }
                    cx.update(|_, cx| {
                        let renderer = &entity.read(cx).renderer;
                        assert!(!renderer.measurement_pending, "pin correction converges");
                        assert!(renderer.placements.skipped > 0);
                        assert!(renderer.row_work.computations.is_empty());
                    });
                    for hidden in [true, false] {
                        apply(
                            cx,
                            entity,
                            vec![Op::Patch {
                                id: id(FIRST),
                                props: PropsPatch {
                                    hidden: Patch::Set(hidden),
                                    ..PropsPatch::default()
                                },
                            }],
                        )?;
                        assert_eq!(placement(cx, entity).is_none(), hidden);
                    }
                    resize_header(cx, entity, 0, 0.0, horizontal)?;
                    assert!(
                        placement(cx, entity).is_none(),
                        "zero header must not fall back"
                    );
                    Ok(())
                })?;
            }
        }
        Ok(())
    }

    #[test]
    fn measured_pin_first_measurement_corrects_once_and_unmounted_successor_pushes() -> TestResult {
        let mut declaration = measured_config(false, true);
        declaration.row_metadata = metadata(&[(1000, true), (2000, true)]);
        with_list(
            declaration,
            10_000,
            &[
                ListRun {
                    start: 1000,
                    count: 1,
                },
                ListRun {
                    start: 1990,
                    count: 10,
                },
            ],
            |cx, entity| {
                resize_header(cx, entity, 1000, 80.0, false)?;
                scroll(cx, entity, 39_990.0);
                let pin =
                    placement(cx, entity).unwrap_or_else(|| unreachable!("first measured pin"));
                assert!(pin.ready);
                assert_eq!(pin.origin, -70.0);
                assert_eq!(pin.occupied.height, 10.0);
                let mut pin_computations = cx.update(|_, cx| {
                    entity
                        .read(cx)
                        .renderer
                        .row_work
                        .computations
                        .iter()
                        .filter(|&&row| row == id(FIRST + 1000))
                        .count()
                });
                let mut continuations = 0;
                for _ in 0..3 {
                    continuations += usize::from(
                        cx.update(|_, cx| entity.read(cx).renderer.measurement_pending),
                    );
                    cx.update(|window, _| window.refresh());
                    pin_computations += cx.update(|_, cx| {
                        entity
                            .read(cx)
                            .renderer
                            .row_work
                            .computations
                            .iter()
                            .filter(|&&row| row == id(FIRST + 1000))
                            .count()
                    });
                }
                assert_eq!(pin_computations, 1);
                assert!(continuations <= 1);
                assert_eq!(placement(cx, entity), Some(pin));
                cx.update(|_, cx| assert!(!entity.read(cx).renderer.measurement_pending));
                Ok(())
            },
        )
    }

    #[test]
    fn measured_hidden_or_zero_successor_never_falls_back_to_previous_header() -> TestResult {
        for windowed in [false, true] {
            let mut declaration = measured_config(false, windowed);
            declaration.row_metadata = metadata(&[(0, true), (10, true)]);
            with_list(
                declaration,
                30,
                &[ListRun {
                    start: 0,
                    count: 30,
                }],
                |cx, entity| {
                    scroll(cx, entity, 250.0);
                    assert!(placement(cx, entity).is_some_and(|pin| pin.row == LogicalRow(10)));
                    apply(
                        cx,
                        entity,
                        vec![Op::Patch {
                            id: id(FIRST + 10),
                            props: PropsPatch {
                                hidden: Patch::Set(true),
                                ..PropsPatch::default()
                            },
                        }],
                    )?;
                    assert!(placement(cx, entity).is_none());
                    apply(
                        cx,
                        entity,
                        vec![Op::Patch {
                            id: id(FIRST + 10),
                            props: PropsPatch {
                                hidden: Patch::Set(false),
                                ..PropsPatch::default()
                            },
                        }],
                    )?;
                    resize_header(cx, entity, 10, 0.0, false)?;
                    assert!(placement(cx, entity).is_none());
                    Ok(())
                },
            )?;
        }
        Ok(())
    }

    #[test]
    fn measured_windowed_remembers_unmounted_header_and_successor_geometry() -> TestResult {
        let mut declaration = measured_config(false, true);
        declaration.row_metadata = metadata(&[(0, true), (1000, true)]);
        with_list(
            declaration,
            2000,
            &[
                ListRun { start: 0, count: 1 },
                ListRun {
                    start: 1000,
                    count: 1,
                },
            ],
            |cx, entity| {
                resize_header(cx, entity, 0, 80.0, false)?;
                scroll(cx, entity, 20_060.0);
                resize_header(cx, entity, 1000, 60.0, false)?;
                // Replacing the reservoir must preserve both valid extents in LogicalRows.
                apply(
                    cx,
                    entity,
                    vec![
                        Op::Remove {
                            parent: id(LIST),
                            child: id(FIRST),
                        },
                        Op::Destroy { id: id(FIRST) },
                        Op::Remove {
                            parent: id(LIST),
                            child: id(FIRST + 1000),
                        },
                        Op::Destroy {
                            id: id(FIRST + 1000),
                        },
                        Op::ListRows(Box::new(ListRowsRequest::new(
                            id(LIST),
                            1,
                            2000,
                            Box::new([]),
                            Box::new([]),
                        )?)),
                    ],
                )?;
                scroll(cx, entity, 20_050.0);
                let pin =
                    placement(cx, entity).unwrap_or_else(|| unreachable!("remembered placeholder"));
                assert_eq!(pin.row, LogicalRow(0));
                assert_eq!(pin.node, None);
                assert!(!pin.ready);
                assert_eq!(pin.origin, -70.0);
                assert_eq!(pin.occupied.height, 10.0);
                scroll(cx, entity, 20_070.0);
                let next =
                    placement(cx, entity).unwrap_or_else(|| unreachable!("remembered successor"));
                assert_eq!(next.row, LogicalRow(1000));
                assert_eq!(next.occupied.height, 60.0);
                cx.update(|_, cx| assert!(!entity.read(cx).renderer.measurement_pending));
                Ok(())
            },
        )
    }

    #[test]
    fn measured_invalid_pin_uses_bounded_existing_extent_rejection() -> TestResult {
        for windowed in [false, true] {
            let mut declaration = measured_config(false, windowed);
            declaration.row_metadata = metadata(&[(0, true)]);
            let runs = if windowed {
                vec![
                    ListRun { start: 0, count: 1 },
                    ListRun {
                        start: 500,
                        count: 10,
                    },
                ]
            } else {
                vec![ListRun {
                    start: 0,
                    count: 1000,
                }]
            };
            with_list(declaration, 1000, &runs, |cx, entity| {
                scroll(cx, entity, 10_000.0);
                let mut ops = vec![Op::Patch {
                    id: id(FIRST),
                    props: PropsPatch {
                        style: Patch::Set(Style::default().into()),
                        ..PropsPatch::default()
                    },
                }];
                for child in [FIRST + 5000, FIRST + 5001] {
                    ops.extend([
                        Op::Create {
                            id: id(child),
                            kind: Kind::View(Props {
                                style: Style {
                                    height: Some(Length::Points(NonNegative::new(
                                        tansy_core::MAX_MAGNITUDE,
                                    )?)),
                                    width: Some(Length::Points(NonNegative::new(10.0)?)),
                                    ..Style::default()
                                }
                                .into(),
                                ..Props::default()
                            }),
                        },
                        Op::Append {
                            parent: id(FIRST),
                            child: id(child),
                        },
                    ]);
                }
                apply(cx, entity, ops)?;
                cx.update(|_, cx| {
                    assert_eq!(
                        entity
                            .read(cx)
                            .renderer
                            .list_indices
                            .get(&id(LIST))
                            .unwrap_or_else(|| unreachable!("test index"))
                            .intrinsic_layouts,
                        1
                    );
                });
                for _ in 0..3 {
                    cx.update(|window, _| window.refresh());
                }
                cx.update(|_, cx| {
                    let renderer = &entity.read(cx).renderer;
                    assert!(!renderer.measurement_pending);
                    assert!(renderer.row_work.computations.is_empty());
                });
                assert!(placement(cx, entity).is_some_and(|pin| pin.occupied.height == 20.0));
                Ok(())
            })?;
        }
        Ok(())
    }

    #[test]
    fn measured_evicted_pin_remeasures_once_and_settles() -> TestResult {
        let mut declaration = measured_config(false, true);
        declaration.row_metadata = metadata(&[(0, true)]);
        with_list(
            declaration,
            2000,
            &[
                ListRun { start: 0, count: 1 },
                ListRun {
                    start: 500,
                    count: 10,
                },
            ],
            |cx, entity| {
                resize_header(cx, entity, 0, 80.0, false)?;
                scroll(cx, entity, 10_060.0);
                cx.update(|window, cx| {
                    entity.update(cx, |surface, _| {
                        let state = surface
                            .renderer
                            .windowed_lists
                            .get_mut(&id(LIST))
                            .unwrap_or_else(|| unreachable!("test logical rows"));
                        state.rows.enforce_cap(LogicalRow(500), 0);
                        assert!(!core_invariant(state.rows.row_info(LogicalRow(0))).remembered);
                    });
                    window.refresh();
                });
                let corrected =
                    placement(cx, entity).unwrap_or_else(|| unreachable!("remeasured pin"));
                assert!(corrected.ready);
                assert_eq!(corrected.occupied.height, 80.0);
                for _ in 0..3 {
                    cx.update(|window, _| window.refresh());
                }
                assert_eq!(placement(cx, entity), Some(corrected));
                cx.update(|_, cx| {
                    let renderer = &entity.read(cx).renderer;
                    assert!(!renderer.measurement_pending);
                    assert!(renderer.row_work.computations.is_empty());
                });
                Ok(())
            },
        )
    }

    #[test]
    fn measured_pin_shares_real_admission_and_computation_caps() -> TestResult {
        for windowed in [false, true] {
            let mut declaration = measured_config(false, windowed);
            declaration.extent = ListExtent::Estimated(tansy_core::EstimatedItemExtent::new(1.0)?);
            declaration.row_metadata = metadata(&[(0, true)]);
            with_list(
                declaration,
                2000,
                &[ListRun {
                    start: 0,
                    count: 2000,
                }],
                |cx, entity| {
                    apply(
                        cx,
                        entity,
                        vec![Op::Patch {
                            id: id(LIST),
                            props: PropsPatch {
                                style: Patch::Set(
                                    Style {
                                        width: Some(Length::Points(NonNegative::new(100.0)?)),
                                        height: Some(Length::Points(NonNegative::new(1000.0)?)),
                                        ..Style::default()
                                    }
                                    .into(),
                                ),
                                ..PropsPatch::default()
                            },
                        }],
                    )?;
                    scroll(cx, entity, 500.0);
                    assert!(placement(cx, entity).is_some_and(|pin| pin.ready));
                    cx.update(|_, cx| {
                        let renderer = &entity.read(cx).renderer;
                        assert_eq!(
                            renderer.row_work.admitted.get(&id(LIST)).map(HashSet::len),
                            Some(MAX_ADMITTED_ROWS)
                        );
                        assert!(renderer.row_work.computations.len() <= ROW_COMPUTATIONS_PER_FRAME);
                        assert!(
                            renderer
                                .row_work
                                .admitted
                                .get(&id(LIST))
                                .is_some_and(|rows| rows.contains(&id(FIRST)))
                        );
                    });
                    Ok(())
                },
            )?;
        }
        Ok(())
    }

    #[test]
    fn measured_million_rows_ten_thousand_sections_selection_is_logarithmic() -> TestResult {
        let mut declaration = measured_config(false, true);
        declaration.row_metadata = metadata(
            &(0..10_000)
                .map(|section| (section * 100, true))
                .collect::<Vec<_>>(),
        );
        with_list(
            declaration,
            1_000_000,
            &[
                ListRun {
                    start: 500_000,
                    count: 1,
                },
                ListRun {
                    start: 500_050,
                    count: 10,
                },
            ],
            |cx, entity| {
                scroll(cx, entity, 10_001_000.0);
                assert!(
                    placement(cx, entity)
                        .is_some_and(|pin| pin.row == LogicalRow(500_000) && pin.ready)
                );
                for _ in 0..8 {
                    cx.update(|window, cx| {
                        entity.update(cx, |surface, _| {
                            let slot = surface
                                .renderer
                                .nodes
                                .slot(id(LIST))
                                .unwrap_or_else(|| unreachable!("test list"));
                            let geometry = surface.renderer.list_geometry(
                                &surface.tree,
                                slot,
                                window.scale_factor(),
                            );
                            let offset =
                                main_axis(surface.renderer.list_offset(id(LIST)), geometry.axis);
                            let comparisons = super::super::list_sticky::comparison_count();
                            let (chunks, _) = super::super::list_logical::work_counters();
                            surface.renderer.update_sticky(
                                &surface.tree,
                                id(LIST),
                                geometry,
                                offset,
                                window.scale_factor(),
                            );
                            assert!(
                                super::super::list_sticky::comparison_count() - comparisons <= 64
                            );
                            assert!(super::super::list_logical::work_counters().0 - chunks <= 512);
                        });
                    });
                }
                Ok(())
            },
        )
    }

    #[test]
    fn measured_pin_priority_deduplicates_before_cap() {
        let focus = id(FIRST);
        let pin = id(FIRST + 1000);
        let rows = (0..MAX_ADMITTED_ROWS)
            .map(|row| (id(FIRST + row as u64), if row == 0 { 0 } else { 2 }))
            .collect();
        let candidates = prioritize_measured_pin(rows, Some(pin), Some(focus), true);
        assert_eq!(candidates.len(), MAX_ADMITTED_ROWS);
        assert_eq!(candidates.first(), Some(&(focus, 0)));
        assert_eq!(candidates.get(1), Some(&(pin, 1)));
        assert_eq!(candidates.iter().filter(|&&(row, _)| row == pin).count(), 1);
    }

    #[test]
    fn fixed_sticky_off_window_and_next_unmounted_push_up_both_axes() -> TestResult {
        for horizontal in [false, true] {
            for windowed in [false, true] {
                let runs = if windowed {
                    vec![
                        ListRun { start: 0, count: 1 },
                        ListRun {
                            start: 9_995,
                            count: 5,
                        },
                    ]
                } else {
                    vec![ListRun {
                        start: 0,
                        count: 10_010,
                    }]
                };
                with_list(config(horizontal, windowed), 10_010, &runs, |cx, entity| {
                    scroll(cx, entity, 199_900.0);
                    let pinned = placement(cx, entity)
                        .unwrap_or_else(|| unreachable!("expected test state"));
                    assert_eq!(pinned.row, LogicalRow(0));
                    assert_eq!(pinned.origin, 0.0);
                    assert!(pinned.ready);
                    cx.update(|_, cx| {
                        let renderer = &entity.read(cx).renderer;
                        assert!(renderer.nodes.slot(id(FIRST)).is_some());
                        assert_eq!(
                            renderer.painted_bounds(id(FIRST)),
                            Some(gpui::Bounds {
                                origin: gpui::point(gpui::px(0.0), gpui::px(0.0)),
                                size: if horizontal {
                                    gpui::size(gpui::px(20.0), gpui::px(100.0))
                                } else {
                                    gpui::size(gpui::px(100.0), gpui::px(20.0))
                                },
                            })
                        );
                        // Five ordinary rows, one occluder and exactly one header hit.
                        assert_eq!(renderer.hit_regions(), 7);
                        assert_eq!(
                            renderer
                                .hits
                                .hover_target_scan(gpui::point(gpui::px(10.0), gpui::px(10.0))),
                            Some(id(FIRST))
                        );
                        assert_eq!(renderer.row_work.remaining, 32);
                        assert!(
                            renderer
                                .row_work
                                .admitted
                                .get(&id(LIST))
                                .unwrap_or_else(|| unreachable!("expected test state"))
                                .len()
                                <= 512
                        );
                    });
                    scroll(cx, entity, 199_990.0);
                    let pushed = placement(cx, entity)
                        .unwrap_or_else(|| unreachable!("expected test state"));
                    assert_eq!(pushed.origin, -10.0);
                    assert_eq!(
                        if horizontal {
                            pushed.occupied.width
                        } else {
                            pushed.occupied.height
                        },
                        10.0
                    );
                    if windowed {
                        scroll(cx, entity, 200_020.0);
                        let placeholder = placement(cx, entity)
                            .unwrap_or_else(|| unreachable!("expected test state"));
                        assert_eq!(placeholder.row, LogicalRow(10_000));
                        assert_eq!(placeholder.node, None);
                        assert!(!placeholder.ready);
                    } else {
                        scroll(cx, entity, 200_020.0);
                        assert_eq!(
                            placement(cx, entity)
                                .unwrap_or_else(|| unreachable!("expected test state"))
                                .origin,
                            0.0
                        );
                    }
                    Ok(())
                })?;
            }
        }
        Ok(())
    }

    fn builds(cx: &mut VisualTestContext, entity: &Entity<Surface>) -> usize {
        cx.update(|_, cx| {
            entity
                .read(cx)
                .renderer
                .list_indices
                .get(&id(LIST))
                .and_then(|index| index.sticky.as_ref())
                .map_or(0, |state| state.builds)
        })
    }

    fn repeat_fixed_layout(cx: &mut VisualTestContext, entity: &Entity<Surface>) {
        cx.update(|window, cx| {
            entity.update(cx, |surface, _| {
                let slot = surface
                    .renderer
                    .nodes
                    .slot(id(LIST))
                    .unwrap_or_else(|| unreachable!("test list"));
                let geometry =
                    surface
                        .renderer
                        .list_geometry(&surface.tree, slot, window.scale_factor());
                surface.renderer.layout_fixed_list(
                    &surface.tree,
                    slot,
                    geometry,
                    window.scale_factor(),
                    window,
                );
            });
        });
    }

    #[test]
    fn metadata_replacement_hidden_boundary_toggle_and_quiet_memo() -> TestResult {
        let mut declaration = config(false, false);
        declaration.row_metadata = metadata(&[(2, true), (10, false), (15, true)]);
        with_list(
            declaration.clone(),
            50,
            &[ListRun {
                start: 0,
                count: 50,
            }],
            |cx, entity| {
                assert!(placement(cx, entity).is_none());
                scroll(cx, entity, 100.0);
                assert_eq!(
                    placement(cx, entity).map(|placement| placement.row),
                    Some(LogicalRow(2))
                );
                for _ in 0..2 {
                    scroll(cx, entity, 100.0);
                }
                repeat_fixed_layout(cx, entity);
                assert_eq!(builds(cx, entity), 1);
                cx.update(|_, cx| assert!(entity.read(cx).renderer.placements.skipped > 0));
                for hidden in [true, false] {
                    apply(
                        cx,
                        entity,
                        vec![Op::Patch {
                            id: id(FIRST + 2),
                            props: PropsPatch {
                                hidden: Patch::Set(hidden),
                                ..PropsPatch::default()
                            },
                        }],
                    )?;
                    assert_eq!(placement(cx, entity).is_none(), hidden);
                }
                scroll(cx, entity, 220.0);
                assert!(placement(cx, entity).is_none());
                declaration.row_metadata = metadata(&[(2, true), (10, true), (15, true)]);
                apply(
                    cx,
                    entity,
                    vec![Op::Patch {
                        id: id(LIST),
                        props: PropsPatch {
                            list: Some(Box::new(Patch::Set(declaration.clone()))),
                            ..PropsPatch::default()
                        },
                    }],
                )?;
                assert_eq!(
                    placement(cx, entity).map(|placement| placement.row),
                    Some(LogicalRow(10))
                );
                assert_eq!(builds(cx, entity), 2);
                // A child-order rebuild must move the sparse index, not rebuild it.
                apply(
                    cx,
                    entity,
                    vec![
                        Op::Create {
                            id: id(FIRST + 50),
                            kind: Kind::View(Props::default()),
                        },
                        Op::Append {
                            parent: id(LIST),
                            child: id(FIRST + 50),
                        },
                    ],
                )?;
                assert_eq!(builds(cx, entity), 2);
                Ok(())
            },
        )
    }

    #[test]
    fn fixed_sticky_large_prefix_and_giant_header_clipping() -> TestResult {
        let mut declaration = config(false, true);
        declaration.row_metadata = metadata(&[(1_000_000, true), (1_000_010, true)]);
        with_list(
            declaration,
            1_000_100,
            &[ListRun {
                start: 1_000_000,
                count: 1,
            }],
            |cx, entity| {
                scroll(cx, entity, 20_000_199.75);
                assert_eq!(
                    placement(cx, entity)
                        .unwrap_or_else(|| unreachable!("expected test state"))
                        .origin,
                    -19.75
                );
                assert_eq!(
                    placement(cx, entity)
                        .unwrap_or_else(|| unreachable!("expected test state"))
                        .occupied
                        .height,
                    0.25
                );
                Ok(())
            },
        )?;
        let mut declaration = config(true, false);
        declaration.extent = ListExtent::Fixed(ItemExtent::new(200.0)?);
        declaration.row_metadata = metadata(&[(0, true)]);
        with_list(
            declaration,
            20,
            &[ListRun {
                start: 0,
                count: 20,
            }],
            |cx, entity| {
                scroll(cx, entity, 1_000.0);
                let pinned =
                    placement(cx, entity).unwrap_or_else(|| unreachable!("expected test state"));
                assert_eq!(pinned.origin, 0.0);
                assert_eq!(pinned.occupied.width, 100.0);
                assert!(pinned.ready);
                let margin = [NonNegative::new(10.0)?.get(), 0.0, 20.0, 0.0];
                apply(
                    cx,
                    entity,
                    vec![Op::Patch {
                        id: id(FIRST),
                        props: PropsPatch {
                            style: Patch::Set(
                                Style {
                                    margin: Some(
                                        margin
                                            .map(|value| {
                                                tansy_core::Finite::new(value).unwrap_or_else(
                                                    |error| unreachable!("test margin: {error}"),
                                                )
                                            })
                                            .into(),
                                    ),
                                    ..Style::default()
                                }
                                .into(),
                            ),
                            ..PropsPatch::default()
                        },
                    }],
                )?;
                let clipped =
                    placement(cx, entity).unwrap_or_else(|| unreachable!("pinned header"));
                assert_eq!(clipped.occupied.y, 10.0);
                assert_eq!(clipped.occupied.height, 70.0);
                Ok(())
            },
        )
    }

    #[test]
    fn switching_to_measured_clears_fixed_placement_without_rebuilding_metadata() -> TestResult {
        let mut declaration = config(false, false);
        declaration.row_metadata = metadata(&[(0, true)]);
        with_list(
            declaration.clone(),
            20,
            &[ListRun {
                start: 0,
                count: 20,
            }],
            |cx, entity| {
                scroll(cx, entity, 100.0);
                assert!(placement(cx, entity).is_some());
                declaration.extent =
                    ListExtent::Estimated(tansy_core::EstimatedItemExtent::new(20.0)?);
                apply(
                    cx,
                    entity,
                    vec![Op::Patch {
                        id: id(LIST),
                        props: PropsPatch {
                            list: Some(Box::new(Patch::Set(declaration.clone()))),
                            ..PropsPatch::default()
                        },
                    }],
                )?;
                assert!(placement(cx, entity).is_none());
                assert_eq!(builds(cx, entity), 1);
                Ok(())
            },
        )
    }

    #[test]
    fn sticky_metadata_leaves_existing_painted_quads_unchanged() -> TestResult {
        let mut declaration = config(false, false);
        declaration.row_metadata = metadata(&[(0, true)]);
        with_list(
            declaration.clone(),
            100,
            &[ListRun {
                start: 0,
                count: 100,
            }],
            |cx, entity| {
                apply(
                    cx,
                    entity,
                    vec![Op::Patch {
                        id: id(FIRST + 50),
                        props: PropsPatch {
                            style: Patch::Set(
                                Style {
                                    background: Some(tansy_core::Color::from([255, 0, 0, 255])),
                                    ..Style::default()
                                }
                                .into(),
                            ),
                            ..PropsPatch::default()
                        },
                    }],
                )?;
                scroll(cx, entity, 1_000.0);
                let quads = |cx: &mut VisualTestContext| {
                    cx.update(|window, _| window.painted_quads())
                        .iter()
                        .map(|quad| {
                            format!(
                                "{:?}",
                                (
                                    quad.bounds,
                                    quad.content_mask.bounds,
                                    quad.background,
                                    quad.border_color,
                                    quad.corner_radii,
                                    quad.border_widths,
                                    quad.border_style
                                )
                            )
                        })
                        .collect::<Vec<_>>()
                };
                let before = quads(cx);
                let before_bounds =
                    cx.update(|_, cx| entity.read(cx).renderer.painted_bounds(id(FIRST + 50)));
                assert!(before_bounds.is_some());
                declaration.row_metadata = ListMetadata::default();
                apply(
                    cx,
                    entity,
                    vec![Op::Patch {
                        id: id(LIST),
                        props: PropsPatch {
                            list: Some(Box::new(Patch::Set(declaration.clone()))),
                            ..PropsPatch::default()
                        },
                    }],
                )?;
                assert_eq!(before, quads(cx));
                assert_eq!(
                    before_bounds,
                    cx.update(|_, cx| entity.read(cx).renderer.painted_bounds(id(FIRST + 50)))
                );
                assert!(placement(cx, entity).is_none());
                Ok(())
            },
        )
    }

    #[test]
    fn sticky_pin_shares_admission_with_dense_viewport() -> TestResult {
        let mut declaration = config(false, false);
        declaration.extent = ListExtent::Fixed(ItemExtent::new(0.125)?);
        declaration.row_metadata = metadata(&[(0, true)]);
        with_list(
            declaration,
            3_000,
            &[ListRun {
                start: 0,
                count: 3_000,
            }],
            |cx, entity| {
                scroll(cx, entity, 200.0);
                assert!(
                    placement(cx, entity)
                        .unwrap_or_else(|| unreachable!("expected test state"))
                        .ready
                );
                cx.update(|_, cx| {
                    let renderer = &entity.read(cx).renderer;
                    let slot = renderer
                        .nodes
                        .slot(id(LIST))
                        .unwrap_or_else(|| unreachable!("expected test state"));
                    assert_eq!(renderer.nodes.get(slot).children.len(), 512);
                    assert_eq!(
                        renderer
                            .row_work
                            .admitted
                            .get(&id(LIST))
                            .unwrap_or_else(|| unreachable!("expected test state"))
                            .len(),
                        512
                    );
                    assert_eq!(renderer.row_work.remaining, 32);
                });
                Ok(())
            },
        )
    }
}

#[cfg(test)]
mod placement_memo_tests {
    use super::*;
    use crate::application::Surface;
    use crate::tests::OpenActive;
    use gpui::{Entity, TestAppContext, VisualTestContext};
    use std::{error::Error, rc::Rc};
    use tansy_core::{
        Batch, EstimatedItemExtent, Kind, Length, ListConfig, ListExtent, ListMetadata,
        ListRowsRequest, ListRun, ListSplice, NonNegative, Op, Props, Style,
    };

    type TestResult = Result<(), Box<dyn Error>>;

    /// Rows per list; every row is mounted.
    const ROWS: u32 = 40;
    /// Phases of a pass with an estimated list and no sticky metadata.
    const PHASES: usize = 4;

    /// List `list` holds rows `list + 1 ..= list + ROWS`.
    const FIRST_LIST: u64 = 70_000;
    const SECOND_LIST: u64 = 80_000;
    const NESTED_LIST: u64 = 75_000;

    fn id(value: u64) -> NodeId {
        NodeId::new(value).unwrap_or_else(|error| unreachable!("valid test fixture: {error}"))
    }

    fn row(list: u64, index: u32) -> NodeId {
        id(list + 1 + u64::from(index))
    }

    fn points(value: f64) -> Length {
        Length::Points(
            NonNegative::new(value).unwrap_or_else(|error| unreachable!("test length: {error}")),
        )
    }

    fn sized(width: f64, height: f64) -> Style {
        Style {
            width: Some(points(width)),
            height: Some(points(height)),
            ..Style::default()
        }
    }

    /// Ops that create measured list `list` under `parent`, with `ROWS` mounted rows of
    /// 20 points; row 0 is 100 points tall and holds `nested` when given.
    fn measured_list(list: u64, parent: NodeId, windowed: bool, nested: Option<u64>) -> Vec<Op> {
        let config = ListConfig {
            outline: false,
            reorder: false,
            selection: None,
            axis: ListAxis::Vertical,
            extent: ListExtent::Estimated(
                EstimatedItemExtent::new(20.0).unwrap_or_else(|_| unreachable!("test estimate")),
            ),
            overscan: None,
            row_metadata: ListMetadata::default(),
            windowed,
        };
        let mut ops = vec![
            Op::Create {
                id: id(list),
                kind: Kind::View(Props {
                    style: sized(100.0, 100.0).into(),
                    list: Some(Box::new(config)),
                    ..Props::default()
                }),
            },
            Op::Append {
                parent,
                child: id(list),
            },
        ];
        for index in 0..ROWS {
            let height = if index == 0 && nested.is_some() {
                100.0
            } else {
                20.0
            };
            ops.extend([
                Op::Create {
                    id: row(list, index),
                    kind: Kind::View(Props {
                        style: Style {
                            height: Some(points(height)),
                            ..Style::default()
                        }
                        .into(),
                        ..Props::default()
                    }),
                },
                Op::Append {
                    parent: id(list),
                    child: row(list, index),
                },
            ]);
        }
        if let Some(inner) = nested {
            ops.extend(measured_list(inner, row(list, 0), false, None));
        }
        if windowed {
            let runs = [ListRun {
                start: 0,
                count: ROWS,
            }];
            ops.push(Op::ListRows(Box::new(
                ListRowsRequest::new(
                    id(list),
                    1,
                    ROWS,
                    Box::new(runs),
                    Box::new([ListSplice {
                        at: 0,
                        remove: 0,
                        insert: ROWS,
                    }]),
                )
                .unwrap_or_else(|error| unreachable!("valid test fixture: {error}")),
            )));
        }
        ops
    }

    /// Mounts `ops` under a 400-point root and draws until measurement settles.
    fn with_surface(
        ops: Vec<Op>,
        test: impl FnOnce(&mut VisualTestContext, &Entity<Surface>) -> TestResult,
    ) -> TestResult {
        let mut app = TestAppContext::single();
        let (entity, cx) = app.add_active_window_view(|window, cx| {
            let mut tree = Tree::default();
            tree.add_root(id(0))
                .unwrap_or_else(|error| unreachable!("valid test fixture: {error}"));
            Surface::new(
                tree,
                id(0),
                crate::Options::default().background,
                Rc::new(|_| {}),
                window,
                cx,
            )
        });
        let mut all = vec![
            Op::Create {
                id: container(),
                kind: Kind::View(Props {
                    style: sized(400.0, 400.0).into(),
                    ..Props::default()
                }),
            },
            Op::Append {
                parent: id(0),
                child: container(),
            },
        ];
        all.extend(ops);
        cx.update(|_, cx| {
            entity.update(cx, |surface, cx| {
                surface.apply(
                    Batch {
                        version: tansy_core::PROTOCOL_VERSION,
                        ops: all,
                    },
                    cx,
                )
            })
        })?;
        for _ in 0..8 {
            cx.update(|window, _| window.refresh());
        }
        cx.update(|_, cx| {
            let renderer = &entity.read(cx).renderer;
            assert!(!renderer.measurement_pending, "the fixture settles");
            assert!(renderer.row_work.computations.is_empty());
        });
        test(cx, &entity)
    }

    fn container() -> NodeId {
        id(65_536)
    }

    fn skipped(cx: &mut VisualTestContext, entity: &Entity<Surface>) -> usize {
        cx.update(|_, cx| entity.read(cx).renderer.placements.skipped)
    }

    fn placed(cx: &mut VisualTestContext, entity: &Entity<Surface>, list: u64) -> bool {
        cx.update(|_, cx| {
            entity
                .read(cx)
                .renderer
                .placements
                .placed
                .contains_key(&id(list))
        })
    }

    /// Runs `work` on the renderer as if inside a pass, after the last pass's entries.
    fn in_pass(
        cx: &mut VisualTestContext,
        entity: &Entity<Surface>,
        work: impl FnOnce(&mut Renderer, &Tree),
    ) {
        cx.update(|_, cx| {
            entity.update(cx, |surface, _| {
                surface.renderer.placements.in_pass = true;
                work(&mut surface.renderer, &surface.tree);
                surface.renderer.placements.in_pass = false;
            });
        });
    }

    fn realize_existing(renderer: &mut Renderer, tree: &Tree, list: u64) {
        let parent = renderer
            .nodes
            .slot(id(list))
            .unwrap_or_else(|| unreachable!("realized test list"));
        renderer.realize_row(tree, row(list, 1), parent);
    }

    #[test]
    fn sibling_measured_lists_skip_every_later_phase() -> TestResult {
        for (first_windowed, second_windowed) in [(false, false), (true, true), (false, true)] {
            let mut ops = measured_list(FIRST_LIST, container(), first_windowed, None);
            ops.extend(measured_list(
                SECOND_LIST,
                container(),
                second_windowed,
                None,
            ));
            with_surface(ops, |cx, entity| {
                let before = skipped(cx, entity);
                cx.update(|window, _| window.refresh());
                // A surface-wide epoch made each list's placement invalidate the
                // other's entry, so a quiet frame skipped nothing.
                assert_eq!(
                    skipped(cx, entity) - before,
                    2 * (PHASES - 1),
                    "windowed: {first_windowed}, {second_windowed}"
                );
                assert!(placed(cx, entity, FIRST_LIST) && placed(cx, entity, SECOND_LIST));
                Ok(())
            })?;
        }
        Ok(())
    }

    #[test]
    fn row_work_invalidates_its_list_and_enclosing_lists_only() -> TestResult {
        let mut ops = measured_list(FIRST_LIST, container(), false, Some(NESTED_LIST));
        ops.extend(measured_list(SECOND_LIST, container(), true, None));
        with_surface(ops, |cx, entity| {
            for list in [FIRST_LIST, NESTED_LIST, SECOND_LIST] {
                assert!(placed(cx, entity, list), "list {list} was placed");
            }
            in_pass(cx, entity, |renderer, tree| {
                realize_existing(renderer, tree, NESTED_LIST);
            });
            assert!(!placed(cx, entity, NESTED_LIST));
            assert!(
                !placed(cx, entity, FIRST_LIST),
                "nested row work invalidates the enclosing list"
            );
            assert!(placed(cx, entity, SECOND_LIST));

            cx.update(|window, _| window.refresh());
            in_pass(cx, entity, |renderer, tree| {
                realize_existing(renderer, tree, FIRST_LIST);
            });
            assert!(!placed(cx, entity, FIRST_LIST));
            assert!(placed(cx, entity, NESTED_LIST) && placed(cx, entity, SECOND_LIST));

            cx.update(|window, _| window.refresh());
            in_pass(cx, entity, |renderer, tree| {
                let slot = renderer
                    .nodes
                    .slot(row(SECOND_LIST, 1))
                    .unwrap_or_else(|| unreachable!("realized test row"));
                let list = renderer
                    .nodes
                    .slot(id(SECOND_LIST))
                    .unwrap_or_else(|| unreachable!("realized test list"));
                renderer
                    .nodes
                    .get_mut(list)
                    .children
                    .retain(|&child| child != slot);
                renderer.release_row(tree, slot);
            });
            assert!(!placed(cx, entity, SECOND_LIST));
            assert!(placed(cx, entity, FIRST_LIST) && placed(cx, entity, NESTED_LIST));

            cx.update(|window, _| window.refresh());
            in_pass(cx, entity, |renderer, tree| {
                let slot = renderer
                    .nodes
                    .slot(row(FIRST_LIST, 0))
                    .unwrap_or_else(|| unreachable!("realized test row"));
                let list = renderer
                    .nodes
                    .slot(id(FIRST_LIST))
                    .unwrap_or_else(|| unreachable!("realized test list"));
                renderer
                    .nodes
                    .get_mut(list)
                    .children
                    .retain(|&child| child != slot);
                renderer.release_row(tree, slot);
            });
            assert!(!placed(cx, entity, FIRST_LIST));
            assert!(
                !placed(cx, entity, NESTED_LIST),
                "releasing a row retires the list nested in it"
            );
            assert!(placed(cx, entity, SECOND_LIST));
            Ok(())
        })
    }

    #[test]
    fn row_work_outside_a_pass_drops_every_entry() -> TestResult {
        let mut ops = measured_list(FIRST_LIST, container(), false, None);
        ops.extend(measured_list(SECOND_LIST, container(), false, None));
        with_surface(ops, |cx, entity| {
            cx.update(|_, cx| {
                entity.update(cx, |surface, _| {
                    assert!(!surface.renderer.placements.in_pass);
                    realize_existing(&mut surface.renderer, &surface.tree, FIRST_LIST);
                });
            });
            assert!(!placed(cx, entity, FIRST_LIST) && !placed(cx, entity, SECOND_LIST));
            Ok(())
        })
    }

    #[test]
    fn surface_cap_eviction_invalidates_the_evicted_list_only() -> TestResult {
        let mut ops = measured_list(FIRST_LIST, container(), true, None);
        ops.extend(measured_list(SECOND_LIST, container(), true, None));
        with_surface(ops, |cx, entity| {
            in_pass(cx, entity, |renderer, _| {
                let held: usize = renderer
                    .windowed_lists
                    .values()
                    .map(|state| state.rows.remembered_bytes())
                    .sum();
                assert!(held > 0);
                // One byte over the cap: eviction trims the lowest list id only.
                renderer.enforce_surface_cap(surface_remembered_bytes() - held + 1);
            });
            assert!(!placed(cx, entity, FIRST_LIST), "evicted list is replaced");
            assert!(placed(cx, entity, SECOND_LIST));
            cx.update(|window, _| window.refresh());
            cx.update(|_, cx| assert!(!entity.read(cx).renderer.measurement_pending));
            Ok(())
        })
    }

    fn fixed_sticky_list(windowed: bool) -> Vec<Op> {
        let mut ops = measured_list(FIRST_LIST, container(), windowed, None);
        for operation in &mut ops {
            if let Op::Create {
                id: node,
                kind: Kind::View(props),
            } = operation
                && *node == id(FIRST_LIST)
            {
                let config = props
                    .list
                    .as_mut()
                    .unwrap_or_else(|| unreachable!("test list"));
                config.extent = ListExtent::Fixed(
                    tansy_core::ItemExtent::new(20.0)
                        .unwrap_or_else(|_| unreachable!("test extent")),
                );
                config.row_metadata = ListMetadata::new(&[tansy_core::ListRowMetadata::new(
                    0,
                    tansy_core::ListRowKind::Header,
                    true,
                )
                .unwrap_or_else(|_| unreachable!("test header"))])
                .unwrap_or_else(|_| unreachable!("test metadata"));
            }
        }
        ops
    }

    #[test]
    fn small_fixed_sticky_windows_use_ordered_admission() -> TestResult {
        for windowed in [false, true] {
            with_surface(fixed_sticky_list(windowed), |cx, entity| {
                cx.update(|window, _| window.refresh());
                cx.update(|_, cx| {
                    assert!(entity.read(cx).renderer.placements.fast_admissions > 0);
                    assert!(entity.read(cx).renderer.placements.reused_admissions > 0);
                });
                Ok(())
            })?;
        }
        Ok(())
    }

    #[test]
    fn settled_sticky_measurement_phases_are_skipped() -> TestResult {
        let mut ops = fixed_sticky_list(true);
        for operation in &mut ops {
            if let Op::Create {
                id: node,
                kind: Kind::View(props),
            } = operation
                && *node == id(FIRST_LIST)
            {
                props
                    .list
                    .as_mut()
                    .unwrap_or_else(|| unreachable!("test list"))
                    .extent = ListExtent::Estimated(tansy_core::EstimatedItemExtent::new(20.0)?);
            }
        }
        with_surface(ops, |cx, entity| {
            cx.update(|window, _| window.refresh());
            cx.update(|_, cx| assert!(entity.read(cx).renderer.placements.measurement_skipped > 0));
            Ok(())
        })
    }

    #[test]
    fn sticky_selection_reuses_placement_memo_and_invalidates_offset_and_row_work() -> TestResult {
        for windowed in [false, true] {
            with_surface(fixed_sticky_list(windowed), |cx, entity| {
                cx.update(|window, cx| {
                    entity.update(cx, |surface, _| {
                        let renderer = &mut surface.renderer;
                        let slot = renderer
                            .nodes
                            .slot(id(FIRST_LIST))
                            .unwrap_or_else(|| unreachable!("test list"));
                        let geometry =
                            renderer.list_geometry(&surface.tree, slot, window.scale_factor());
                        let offset = main_axis(renderer.list_offset(id(FIRST_LIST)), geometry.axis);
                        let before = renderer.placements.sticky_skipped;
                        renderer.update_sticky(
                            &surface.tree,
                            id(FIRST_LIST),
                            geometry,
                            offset,
                            window.scale_factor(),
                        );
                        assert_eq!(renderer.placements.sticky_skipped, before + 1);
                        renderer.update_sticky(
                            &surface.tree,
                            id(FIRST_LIST),
                            geometry,
                            offset + 1.0,
                            window.scale_factor(),
                        );
                        assert_eq!(renderer.placements.sticky_skipped, before + 1);
                        renderer.placements.in_pass = true;
                        renderer.invalidate_placements(|_| slot);
                        renderer.update_sticky(
                            &surface.tree,
                            id(FIRST_LIST),
                            geometry,
                            offset,
                            window.scale_factor(),
                        );
                        assert_eq!(renderer.placements.sticky_skipped, before + 1);
                    });
                });
                Ok(())
            })?;
        }
        Ok(())
    }

    #[test]
    fn fixed_skip_preserves_state_and_cross_size_invalidates_it() -> TestResult {
        for windowed in [false, true] {
            with_surface(fixed_sticky_list(windowed), |cx, entity| {
                cx.update(|window, cx| {
                    entity.update(cx, |surface, _| {
                        let renderer = &mut surface.renderer;
                        let slot = renderer
                            .nodes
                            .slot(id(FIRST_LIST))
                            .unwrap_or_else(|| unreachable!("test list"));
                        let geometry =
                            renderer.list_geometry(&surface.tree, slot, window.scale_factor());
                        let counters = renderer.counters;
                        let skipped = renderer.placements.skipped;
                        renderer.layout_fixed_list(
                            &surface.tree,
                            slot,
                            geometry,
                            window.scale_factor(),
                            window,
                        );
                        assert_eq!(renderer.placements.skipped, skipped + 1);
                        assert_eq!(
                            renderer.counters, counters,
                            "verification restores work counters"
                        );
                        let row = *renderer
                            .nodes
                            .get(slot)
                            .children
                            .first()
                            .unwrap_or_else(|| unreachable!("test list has rows"));
                        let before = renderer
                            .layout
                            .forced_row_bounds(renderer.nodes.get(row).layout);
                        let mut resized = geometry;
                        resized.placement.width += 10.0;
                        renderer.layout_fixed_list(
                            &surface.tree,
                            slot,
                            resized,
                            window.scale_factor(),
                            window,
                        );
                        assert_eq!(
                            renderer.placements.skipped,
                            skipped + 1,
                            "cross size is part of the key"
                        );
                        assert_ne!(
                            before,
                            renderer
                                .layout
                                .forced_row_bounds(renderer.nodes.get(row).layout)
                        );
                    });
                });
                Ok(())
            })?;
        }
        Ok(())
    }

    #[test]
    #[should_panic(expected = "a skipped placement must be a no-op")]
    fn fixed_skip_is_verified_in_tests() {
        let result = with_surface(fixed_sticky_list(false), |cx, entity| {
            cx.update(|window, cx| {
                entity.update(cx, |surface, _| {
                    let renderer = &mut surface.renderer;
                    let slot = renderer
                        .nodes
                        .slot(id(FIRST_LIST))
                        .unwrap_or_else(|| unreachable!("test list"));
                    let geometry =
                        renderer.list_geometry(&surface.tree, slot, window.scale_factor());
                    // A stale entry must not silently leave the list without its rows.
                    renderer.nodes.get_mut(slot).children.clear();
                    renderer.layout_fixed_list(
                        &surface.tree,
                        slot,
                        geometry,
                        window.scale_factor(),
                        window,
                    );
                });
            });
            Ok(())
        });
        assert!(result.is_ok());
    }

    #[test]
    #[should_panic(expected = "a skipped placement must be a no-op")]
    fn windowed_skip_is_verified_in_tests() {
        let ops = measured_list(FIRST_LIST, container(), true, None);
        let result = with_surface(ops, |cx, entity| {
            cx.update(|window, cx| {
                entity.update(cx, |surface, _| {
                    let renderer = &mut surface.renderer;
                    let slot = renderer
                        .nodes
                        .slot(id(FIRST_LIST))
                        .unwrap_or_else(|| unreachable!("realized test list"));
                    let geometry =
                        renderer.list_geometry(&surface.tree, slot, window.scale_factor());
                    let length = renderer
                        .windowed_lists
                        .get(&id(FIRST_LIST))
                        .unwrap_or_else(|| unreachable!("windowed test list"))
                        .rows
                        .total(
                            geometry.gap,
                            f64::from(geometry.start),
                            f64::from(geometry.end),
                        );
                    // State the memo inputs do not cover: a skip that trusted the entry
                    // would leave the window empty, and the verification must catch it.
                    renderer.nodes.get_mut(slot).children.clear();
                    renderer.placements.in_pass = true;
                    renderer.place_windowed_measured(
                        &surface.tree,
                        slot,
                        ListGeometry { length, ..geometry },
                        window,
                    );
                });
            });
            Ok(())
        });
        assert!(result.is_ok());
    }
}
