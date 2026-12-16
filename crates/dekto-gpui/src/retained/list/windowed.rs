//! Windowed lists' logical state: the row store and mounted binding, commit-time
//! updates with keyed restore, and the coalesced range requests JS answers.

use super::emptied::Showing;
use super::geometry::{ListGeometry, list_cross, row_start};
use super::{along, core_invariant, list_row_of, live_axis, main_axis, measured_extent};
use crate::retained::list_anchor::{self as anchor, Position, Shape};
use crate::retained::list_binding::{MountedSlot, RunBinding};
use crate::retained::list_logical::{
    LIST_REMEMBERED_BYTES, LogicalRow, LogicalRows, Mapped, Splice, SpliceMap,
};
use crate::retained::scroll::LogicalAxes;
use crate::retained::{Renderer, live, props};
use dekto_core::{ListAxis, NodeId, NodeMap, NodeRef, Tree};

/// Logical rows are independent of the mounted reservoir. In measured mode `rows`
/// remembers every accepted measurement, mounted or not, until a splice removes the
/// row, an axis change or mode switch resets the list, or the remembered-extent caps
/// evict it; measurement validity (signature, attempted frame) lives in the
/// mounted-only `RowIndex`, so it costs nothing per unmounted row.
pub(in crate::retained) struct Windowed {
    pub(super) axis: ListAxis,
    pub(in crate::retained) rows: LogicalRows,
    /// Revision of the declaration `rows` counts. A commit's splices lead from the one
    /// before it to its own, so they apply only to rows that are behind the declaration.
    revision: u64,
    /// Remembered-extent cap of this list: `LIST_REMEMBERED_BYTES` outside tests.
    pub(super) remembered_cap: usize,
    /// Leading row of the latest measurement pass, which surface-cap eviction keeps
    /// nearest. Splices do not remap it: it only orders what to forget first.
    pub(super) leading: LogicalRow,
    pub(super) binding: RunBinding,
    /// Bounded by mounted children, for focus/hit coordinate conversion only.
    pub(super) identities: NodeMap<LogicalRow>,
    pub(super) geometry: Option<anchor::Geometry>,
    /// The place the last frame showed, kept from a commit to the layout that knows the
    /// list's new size: the size the list had may cut its offset short.
    pub(super) held: Option<HeldPlace>,
    pub(super) showing: Showing,
    /// What it has just measured leaves rows to measure that no later phase of this frame
    /// would: see `Renderer::takes_another_turn`.
    pub(super) unfinished: bool,
    config: WindowedConfig,
    pub(super) direction: i8,
    shown: bool,
    request_viewport: f64,
    pub(super) last_posted: Option<PostedRange>,
}

/// A place in a windowed list's rows, and the offset that was made of it meanwhile. Any
/// other offset is a movement since then, and the place is out of date.
#[derive(Clone, Copy)]
pub(super) struct HeldPlace {
    pub(super) position: Position<LogicalRow>,
    pub(super) placed: f64,
}

// Reservoir range history tracks geometry; sparse metadata identity lives on RowIndex.
#[derive(Clone, Copy, PartialEq)]
struct WindowedConfig {
    axis: ListAxis,
    extent: dekto_core::ListExtent,
    overscan: Option<dekto_core::Overscan>,
}

impl From<&dekto_core::ListConfig> for WindowedConfig {
    fn from(config: &dekto_core::ListConfig) -> Self {
        Self {
            axis: config.axis,
            extent: config.extent,
            overscan: config.overscan,
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct PostedRange {
    range: dekto_core::ListRange,
    offset: f64,
    lead: f64,
}

impl PostedRange {
    /// Whether JS has answered: it mounts exactly the rows it is asked for, beside pins.
    /// One that has them mounted already sends nothing.
    fn answered(self, declaration: &dekto_core::ListRowsState) -> bool {
        self.range.start() == self.range.end() || declaration.mounted().contains(&self.run())
    }

    fn run(self) -> dekto_core::ListRun {
        dekto_core::ListRun {
            start: self.range.start(),
            count: self.range.end() - self.range.start(),
        }
    }
}

/// What a request begins with if JS has answered the `last` one and the list lacks some of the
/// `wanted` rows without having moved, its rows being shorter than it took them to be: twice
/// as many rows as that one named, if `core` is not as many, up to what a request can name.
/// They are added where `last` falls short. The list cannot know how short the next rows are,
/// and to name only those that fill it at their estimate would take a request for every few.
fn widened(
    core: std::ops::Range<u32>,
    wanted: &std::ops::Range<u32>,
    last: dekto_core::ListRange,
    count: u32,
) -> std::ops::Range<u32> {
    let rows = (2 * (last.end() - last.start())).min(dekto_core::MAX_REQUEST_ROWS);
    let more = rows.saturating_sub(core.end - core.start);
    let before = match (wanted.start < last.start(), wanted.end > last.end()) {
        (true, true) => more / 2,
        (true, false) => more,
        (false, _) => 0,
    };
    core.start.saturating_sub(before)..core.end.saturating_add(more - before).min(count)
}

/// The rows a list needs and what a request for them begins with.
struct Demand {
    /// Rows that must be mounted, or on their way, wherever the list comes to rest: those of
    /// the layout window, or of the viewport where a request cannot name all of the former.
    wanted: std::ops::Range<u32>,
    /// What every request names: `wanted` and half a viewport more on either side, so that
    /// the list has to move that far before it lacks a row again. It is less than that only
    /// where a request has no room for it, and not all of `wanted` only where that alone is
    /// longer than a request.
    core: std::ops::Range<u32>,
}

/// How many of the rows without any extent that come right before or after the rows in view
/// are wanted too, if a request has room for them: an unmounted one could not get an extent.
/// It names more of them where it can.
const EMPTY_ROWS_WANTED: u32 = 64;

impl Windowed {
    /// All the rows `declaration` counts, with no measurement and none mounted yet.
    fn new(config: WindowedConfig, declaration: &dekto_core::ListRowsState) -> Self {
        Self {
            axis: config.axis,
            rows: core_invariant(LogicalRows::new(declaration.count(), config.extent.get())),
            revision: declaration.revision(),
            remembered_cap: LIST_REMEMBERED_BYTES,
            leading: LogicalRow(0),
            binding: core_invariant(RunBinding::new(0, &[], [])),
            identities: NodeMap::default(),
            geometry: None,
            held: None,
            showing: Showing::New,
            unfinished: false,
            config,
            direction: 0,
            shown: false,
            request_viewport: 0.0,
            last_posted: None,
        }
    }

    /// The anchor of what the list shows at `offset` in `geometry`: the place it holds, if
    /// nothing has moved it since.
    pub(super) fn place(&self, geometry: anchor::Geometry, offset: f64) -> Position<LogicalRow> {
        let held = self
            .held
            .filter(|held| held.placed.to_bits() == offset.to_bits());
        held.map_or_else(
            || Position::capture(&self.rows, geometry, offset),
            |held| held.position,
        )
    }

    pub(super) fn point_range(
        &self,
        geometry: ListGeometry,
        lower: f64,
        upper: f64,
    ) -> std::ops::Range<u32> {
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

    /// The first row at the place of `found`, the first row with an extent there, or of the
    /// list's end without one: shown rows of no extent may come right before it, which no
    /// seek finds and which have to be mounted to get one.
    pub(super) fn first_at(&self, found: Option<LogicalRow>) -> u32 {
        let before = match found {
            Some(row) => core_invariant(self.rows.positive_neighbor(row, false)),
            None => self.rows.last_positive(),
        };
        before.map_or(0, |row| row.0 + 1)
    }

    /// [`Self::point_range`] with the measured rows of no extent right before it, as far as a
    /// request has room for them.
    fn mounted_range(
        &self,
        geometry: ListGeometry,
        lower: f64,
        upper: f64,
    ) -> std::ops::Range<u32> {
        let range = self.point_range(geometry, lower, upper);
        if !geometry.estimated {
            return range;
        }
        let found = (range.start < self.rows.count()).then_some(LogicalRow(range.start));
        let first = self.first_at(found);
        first.max(range.start.saturating_sub(dekto_core::MAX_REQUEST_ROWS))..range.end
    }

    /// The rows between two offsets that a list lacks if they are not mounted:
    /// [`Self::mounted_range`] with at most `empty` rows of no extent at either end of it.
    fn wanted_range(
        &self,
        geometry: ListGeometry,
        (lower, upper): (f64, f64),
        empty: u32,
    ) -> std::ops::Range<u32> {
        let range = self.point_range(geometry, lower, upper);
        if !geometry.estimated || range.is_empty() {
            return range;
        }
        let first = self.first_at(Some(LogicalRow(range.start)));
        let last = LogicalRow(range.end - 1);
        let shown = if core_invariant(self.rows.row_info(last)).extent > 0.0 {
            range.end
        } else {
            self.first_at((range.end < self.rows.count()).then_some(LogicalRow(range.end)))
        };
        first.max(range.start.saturating_sub(empty))..range.end.min(shown.saturating_add(empty))
    }

    /// What the list needs at `offset`.
    fn demand(&self, geometry: ListGeometry, offset: f64, keeps_end: bool) -> Demand {
        const ROOM: u32 = dekto_core::MAX_REQUEST_ROWS;
        let viewport = f64::from(geometry.viewport);
        let count = self.rows.count();
        if geometry.estimated && self.rows.last_positive().is_none() {
            // No row has a place of its own, so the rows at the edge the list keeps are those
            // that come into view once they have an extent. Native hears of that only while
            // the row is mounted, and there is nowhere to scroll to, so it wants all it can.
            let rows = if keeps_end {
                count.saturating_sub(ROOM)..count
            } else {
                0..count.min(ROOM)
            };
            return Demand {
                wanted: rows.clone(),
                core: rows,
            };
        }
        let within = |points: f64, empty: u32| {
            let points = (offset - points, offset + viewport + points);
            self.wanted_range(geometry, points, empty)
        };
        let around = |points: f64| within(points, EMPTY_ROWS_WANTED);
        let core = around(geometry.overscan + viewport / 2.0);
        if core.end - core.start <= ROOM {
            return Demand {
                wanted: around(geometry.overscan),
                core,
            };
        }
        let mut wanted = around(0.0);
        if wanted.end - wanted.start > ROOM {
            // Rows without an extent must not take the place of one that has one.
            wanted = within(0.0, 0);
        }
        let Some(spare) = ROOM.checked_sub(wanted.end - wanted.start) else {
            let core = if keeps_end {
                wanted.end - ROOM..wanted.end
            } else {
                wanted.start..wanted.start + ROOM
            };
            return Demand { wanted, core };
        };
        let near = around(viewport / 2.0);
        let core = near.start.max(wanted.start.saturating_sub(spare / 2))
            ..near.end.min(wanted.end + spare / 2);
        Demand { wanted, core }
    }

    /// The rows a request names for `core`: that, then as many as it has room for ahead, then
    /// behind, as far as `reservoir` goes.
    fn requested(
        &self,
        std::ops::Range { start, end }: std::ops::Range<u32>,
        reservoir: &std::ops::Range<u32>,
    ) -> std::ops::Range<u32> {
        const ROOM: u32 = dekto_core::MAX_REQUEST_ROWS;
        let first = |end: u32| start.min(reservoir.start.max(end.saturating_sub(ROOM)));
        let last = |start: u32| end.max(reservoir.end.min(start + ROOM));
        if self.direction < 0 {
            let start = first(end);
            start..last(start)
        } else {
            let end = last(start);
            first(end)..end
        }
    }

    /// The request to post for the frame that shows rows `visible` at `offset`, if one is due. All
    /// its work is in a few seeks and the mounted runs, and none is proportional to the rows.
    fn request(
        &mut self,
        geometry: ListGeometry,
        offset: f64,
        visible: &std::ops::Range<u32>,
        declaration: &dekto_core::ListRowsState,
        inputs: RequestInputs<'_>,
    ) -> Option<dekto_core::ListRange> {
        let RequestInputs { pins, .. } = inputs;
        let viewport = f64::from(geometry.viewport);
        let ahead = (3.0 * viewport).max(geometry.overscan + viewport);
        let behind = (1.5 * viewport).max(geometry.overscan + 0.5 * viewport);
        let (before, after) = match self.direction {
            1 => (behind, ahead),
            -1 => (ahead, behind),
            _ => (2.25 * viewport, 2.25 * viewport),
        };
        let Demand { wanted, core } = self.demand(geometry, offset, inputs.keeps_end);
        let last = self
            .last_posted
            .filter(|last| last.range.revision() == declaration.revision());
        // What JS has mounted once it has answered: that takes away every row that the last
        // request does not name.
        let awaited = last.filter(|last| !last.answered(declaration));
        let awaited_run = awaited.map(|last| [last.run()]);
        let mounted = awaited_run
            .as_ref()
            .map_or_else(|| declaration.mounted(), |run| run.as_slice());
        let lacks = missing(mounted, &wanted);
        let runs_low = || {
            let (before, after) = match self.direction {
                -1 => (1.5 * viewport, geometry.overscan),
                1 => (geometry.overscan, 1.5 * viewport),
                _ => (1.5 * viewport, 1.5 * viewport),
            };
            let coverage = self.mounted_range(geometry, offset - before, offset + viewport + after);
            missing(mounted, &coverage)
        };
        let holds_too_many = || {
            let governing = inputs
                .sticky
                .and_then(|index| index.active(LogicalRow(visible.start)));
            let trim = self.mounted_range(
                geometry,
                offset - before - viewport,
                offset + viewport + after + viewport,
            );
            let mut runs = mounted.iter();
            runs.any(|run| run_needs_trim(*run, &trim, pins, governing))
        };
        let pins_differ = awaited.is_some_and(|last| {
            let rows = last.range.start()..last.range.end();
            pin_outside(pins.focus, rows.clone()) != last.range.focus()
                || pin_outside(pins.drag, rows) != last.range.drag()
        });
        if !(lacks || pins_differ || runs_low() || holds_too_many()) {
            return None;
        }
        // Where a list shows nothing, the rows that it finds empty move it and the reader does
        // not: it waits for each answer.
        let moved = last
            .filter(|_| self.showing != Showing::Nothing)
            .map_or(0.0, |last| (offset - last.offset).abs());
        let core = match last {
            Some(last) if lacks && awaited.is_none() && moved < viewport / 2.0 => {
                widened(core, &wanted, last.range, self.rows.count())
            }
            _ => core,
        };
        let reservoir = self.mounted_range(geometry, offset - before, offset + viewport + after);
        let std::ops::Range { start, end } = include_destination(
            self.requested(core, &reservoir),
            inputs.destination,
            visible.start,
        );
        let focus = pin_outside(pins.focus, start..end);
        let range = core_invariant(
            dekto_core::ListRange::new(declaration.revision(), start, end, focus)
                .and_then(|range| range.with_drag(pin_outside(pins.drag, start..end))),
        );
        let lead = self.edge(if self.direction < 0 { start } else { end }, geometry);
        if let Some(last) = last {
            if last.range == range {
                return None;
            }
            // Measure reservoir translation, so switching its directional margins
            // cannot manufacture a viewport of travel on a one-point reversal.
            let due = moved >= viewport && (lead - last.lead).abs() >= viewport;
            // A list that lacks a row would stay without it if it stopped here. Either it has
            // moved half a viewport since the last request, or its rows have another length,
            // or it shows as many as a request can name. The latter two wait for the answer
            // to that request, so that there is no more than one for each.
            let owed = lacks && (moved >= viewport / 2.0 || awaited.is_none());
            let same_pins =
                last.range.focus() == range.focus() && last.range.drag() == range.drag();
            if !due && !owed && same_pins {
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

    /// Where logical `row` starts, or the list ends if it has no such row.
    fn edge(&self, row: u32, geometry: ListGeometry) -> f64 {
        if row < self.rows.count() {
            row_start(&self.rows, LogicalRow(row), geometry)
        } else {
            geometry.length
        }
    }
}

/// What a request depends on beside the rows and the place of the list.
#[derive(Clone, Copy)]
struct RequestInputs<'a> {
    pins: RequestPins,
    /// The row a pending Tab waits for.
    destination: Option<LogicalRow>,
    sticky: Option<&'a crate::retained::list_sticky::StickyIndex>,
    keeps_end: bool,
}

/// Whether one of `rows` is in none of the `mounted` runs. At most sixteen wire runs, even
/// for a million tiny mounted rows.
fn missing(mounted: &[dekto_core::ListRun], rows: &std::ops::Range<u32>) -> bool {
    let mut covered = rows.start;
    for run in mounted {
        if run.start > covered {
            break;
        }
        covered = covered.max(run.start + run.count);
        if covered >= rows.end {
            return false;
        }
    }
    covered < rows.end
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
    run: dekto_core::ListRun,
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
        if range.end - range.start > dekto_core::MAX_REQUEST_ROWS {
            if destination.0 < visible_start {
                range.end = range.start + dekto_core::MAX_REQUEST_ROWS;
            } else {
                range.start = range.end - dekto_core::MAX_REQUEST_ROWS;
            }
        }
    }
    range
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
    mut sticky: Option<&mut crate::retained::list_sticky::StickyIndex>,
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

impl Renderer {
    /// Evaluates final frame geometry once, after paint's possible rehover layout.
    /// The caller defers delivery until the surface lease and frame have ended.
    pub(crate) fn list_requests(&mut self, tree: &Tree) -> Vec<dekto_core::Event> {
        let mut lists: Vec<_> = self.lists.windowed.keys().copied().collect();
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
            let keeps_end = self.keeps_end(id);
            let state = self
                .lists
                .windowed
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
            let visible = state.point_range(geometry, offset, offset + viewport);
            if geometry.estimated {
                state.note_shown(self.list_indices.get(id), &visible);
            }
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
                .find(id)
                .and_then(|index| index.sticky.as_ref())
                .map(|state| &state.index);
            let inputs = RequestInputs {
                pins,
                destination,
                sticky,
                keeps_end,
            };
            if let Some(range) = state.request(geometry, offset, &visible, declaration, inputs) {
                events.push(dekto_core::Event {
                    node: id,
                    kind: dekto_core::EventKind::ListRange(range),
                });
            }
        }
        events
    }

    /// Restores each commit separately, so splice maps never need composition and
    /// multiple commits before layout retain the same logical content.
    pub(super) fn update_windowed(&mut self, tree: &Tree, node: NodeRef<'_>, splices: &[Splice]) {
        let config = props(node).and_then(|props| props.list.as_deref());
        let windowed = config.is_some_and(|config| config.windowed);
        let was_windowed = self.lists.windowed_configs.contains(&node.id());
        if windowed {
            self.lists.windowed_configs.insert(node.id());
        } else {
            self.lists.windowed_configs.remove(&node.id());
        }
        if was_windowed != windowed {
            self.reset_list_offset(node.id());
        }
        let Some(config) = config.filter(|config| config.windowed) else {
            if self.lists.windowed.remove(&node.id()).is_some() {
                self.reset_list_offset(node.id());
            }
            return;
        };
        // Fixed and measured logical rows mean different things, so switching discards
        // every remembered extent and the offset, as a toggle does.
        if self.lists.windowed.get(&node.id()).is_some_and(|state| {
            measured_extent(state.config.extent) != measured_extent(config.extent)
        }) {
            self.lists.windowed.remove(&node.id());
        }
        let declaration = tree
            .list_rows(node.id())
            .unwrap_or_else(|| unreachable!("windowed lists have declarations"));
        let binding = core_invariant(RunBinding::new(
            declaration.count(),
            declaration.mounted(),
            node.children().map(NodeRef::id),
        ));
        let mut state = self.lists.windowed.remove(&node.id()).unwrap_or_else(|| {
            self.reset_list_offset(node.id());
            Windowed::new(WindowedConfig::from(config), declaration)
        });
        // Rows made from this declaration count its splices already: the ones made here,
        // and those `adopt_list` made of a list this commit moves here from another window.
        let splices = if state.revision == declaration.revision() {
            &[]
        } else {
            splices
        };
        state.revision = declaration.revision();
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
            state.held = None;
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
            .find_mut(node.id())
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
            let position = state.place(geometry, offset);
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
            state.held = Some(HeldPlace {
                position: Position::at(&state.rows, geometry, restored.requested),
                placed: main_axis(self.list_offset(node.id()), config.axis),
            });
        }
        state.binding = binding;
        state.identities = identities;
        self.lists.windowed.insert(node.id(), state);
    }

    fn reset_list_offset(&mut self, id: NodeId) {
        self.lists.restores.remove(&id);
        self.lists.presented.remove(&id);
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

    pub(super) fn place_windowed_offset(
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
        // Between a commit and its layout input may come, which must find the list there.
        self.pull_list(id);
    }
}

#[cfg(test)]
mod tests;
