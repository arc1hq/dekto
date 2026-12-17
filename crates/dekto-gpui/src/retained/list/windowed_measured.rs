//! Estimated (measured) windowed lists: measuring mounted rows into the logical
//! store, remembered-extent caps, and the candidate order that measurement and
//! `place_measured_rows` walk.

use super::admission::MAX_ADMITTED_ROWS;
use super::emptied::Showing;
use super::geometry::{ListGeometry, list_cross, row_extent, row_start};
use super::measured::{
    Candidate, Computed, Kept, MeasuredMode, outside_viewport, phase_priority, prioritize_pin,
};
use super::windowed::Windowed;
use super::{RowIndex, bound_row, core_invariant, list_row_of, main_axis};
use crate::retained::Renderer;
use crate::retained::list_anchor::{self as anchor, Position};
use crate::retained::list_binding::RowSpan;
use crate::retained::list_logical::{LogicalRow, SURFACE_REMEMBERED_BYTES};
use crate::retained::nodes::Slot;
use dekto_core::{NodeId, NodeIdState, NodeSet, Tree};
use gpui::Window;

#[cfg(test)]
thread_local! {
    pub(super) static SURFACE_CAP: std::cell::Cell<usize> = const { std::cell::Cell::new(SURFACE_REMEMBERED_BYTES) };
}

/// `SURFACE_REMEMBERED_BYTES`, which tests on this thread may lower.
pub(super) fn surface_remembered_bytes() -> usize {
    #[cfg(test)]
    {
        SURFACE_CAP.with(std::cell::Cell::get)
    }
    #[cfg(not(test))]
    {
        SURFACE_REMEMBERED_BYTES
    }
}

impl Renderer {
    /// Measures a windowed list's admitted mounted rows under the shared surface
    /// budget, as `layout_measured_list` does, then remembers the pass's measurements
    /// in its logical rows with one batched write, enforces the remembered-extent caps
    /// and corrects the offset once, so the leading row (or a held reveal) keeps its
    /// screen position. Validity lives in the mounted-only `RowIndex`; a mounted row
    /// whose remembered extent is gone (evicted, or a kept node JS bound to an inserted
    /// row) is invalidated there, so it remeasures before it is placed again.
    /// Once every candidate is ready, a later measurement phase cannot change
    /// this sticky list unless row work or geometry invalidates its placement.
    pub(super) fn layout_windowed_measured(
        &mut self,
        tree: &Tree,
        slot: Slot,
        geometry: ListGeometry,
        window: &Window,
    ) {
        let id = self.nodes.get(slot).id;
        let offset = main_axis(self.list_offset(id), geometry.axis);
        if self.lists.row_phase > 0
            && self
                .list_indices
                .find(id)
                .is_some_and(|index| index.sticky.is_some())
            && let Some(inputs) = self.placement_inputs(tree, id, geometry, offset)
            && self
                .lists
                .placements
                .placed
                .get(&id)
                .is_some_and(|placed| placed.settled && placed.inputs == inputs)
        {
            #[cfg(test)]
            self.verify_skipped_measurement(tree, slot, geometry, window, offset);
            return;
        }
        let mut geometry = geometry;
        // A pass ranks its rows once, by the extents it starts with. Where those were far too
        // long, rows that are in the viewport now were not ranked for it. A list that keeps
        // its end asks again until it is filled, so that it opens there without placeholders.
        // Every repeat follows a measurement, which the frame's row budget bounds.
        while let Some(length) = self.measure_windowed_phase(tree, slot, geometry, window) {
            if !self.keeps_end(id) {
                break;
            }
            geometry.length = length;
        }
    }

    /// One pass of `layout_windowed_measured`. Returns the content length it leaves if it
    /// measured a row.
    #[expect(clippy::too_many_lines, reason = "one ordered measurement transaction")]
    pub(super) fn measure_windowed_phase(
        &mut self,
        tree: &Tree,
        slot: Slot,
        geometry: ListGeometry,
        window: &Window,
    ) -> Option<f64> {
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
        // This asks the state that is taken out next what the list shows.
        let keeps_end = self.keeps_end(id);
        let mut state = self
            .lists
            .windowed
            .remove(&id)
            .unwrap_or_else(|| unreachable!("measured windowed list state"));
        // A settling programmatic scroll, mounted or not, or else a reveal, pending or
        // settling, overrides the leading-row anchor. A list that keeps its end does that.
        let scroll_hold = self.focus.scroll_holds.get(&id).copied();
        let held = match scroll_hold {
            Some(crate::retained::focus::ScrollHold::Index(target)) => {
                state.rows.count().checked_sub(1).map(|last| {
                    let logical = LogicalRow(target.row().min(last));
                    (logical, row_start(&state.rows, logical, geometry) - offset)
                })
            }
            Some(
                crate::retained::focus::ScrollHold::End
                | crate::retained::focus::ScrollHold::Offset(_)
                | crate::retained::focus::ScrollHold::Refill(_),
            ) => None,
            None => list_row_of(tree, id, self.focus.reveal.or(self.focus.revealed)).map(|row| {
                let logical = bound_row(&state, row);
                debug_assert!(
                    core_invariant(state.rows.row_info(logical)).visible,
                    "a revealable target's row is shown"
                );
                (logical, row_start(&state.rows, logical, geometry) - offset)
            }),
        };
        let refills = state.showing == Showing::Nothing
            && matches!(
                scroll_hold,
                Some(crate::retained::focus::ScrollHold::Refill(_))
            );
        let index = self.list_indices.get_mut(id);
        if self.lists.row_phase == 0 {
            index.intrinsic_layouts = 0;
        }
        let position = Position::capture(&state.rows, anchor_geometry, offset);
        let leading = match position {
            Position::Row(anchor) => Some(anchor.key.0),
            Position::Absolute(_) => None,
        };
        let mut kept = Kept {
            position,
            // The stored f32-rounded extent, so the within-row bound matches the index's.
            old_extent: leading.map_or(0.0, |row| core_invariant(state.rows.row_info(row)).extent),
            offset,
            keeps_end,
            held,
            geometry: anchor_geometry,
        };
        let candidates = windowed_candidates(
            &state,
            self.list_indices.get(id),
            geometry,
            offset,
            self.measurement_destination(tree, id, Some(&state)),
            keeps_end,
            self.lists.row_work.sticky_phase,
        );
        // Rows that all get their content may have been anywhere when the list showed none.
        // A scroll that is held decides after that.
        let returns =
            state.showing == Showing::Nothing && self.list_indices.get(id).owes_most_empty_rows();
        if returns && leading.is_none() && candidates.is_empty() {
            // They are out of reach of the edge, and the rows that JS mounts there next take
            // their place. None of these would know of the others.
            state.forget_unheard(self.list_indices.get(id));
            state.last_posted = None;
            kept = kept.at_edge();
            let edge = kept.corrected(&state.rows);
            self.place_windowed_offset(id, axis, &state.rows, anchor_geometry, edge);
        }
        // A list that goes back to its edge has another anchor, after its phase.
        let blank = !matches!(state.showing, Showing::Row(_));
        let has_empty_rows = self.list_indices.get(id).has_empty_rows();
        let mut filled = false;
        let mut measured = Vec::new();
        let mut gained = 0.0;
        let mut processed =
            NodeSet::with_capacity_and_hasher(candidates.len(), NodeIdState::default());
        for candidate in candidates {
            let phase = self.lists.row_phase;
            let late = candidate.priority < phase
                && (blank
                    || (has_empty_rows && state.is_beside_empty_row(candidate.row, keeps_end)));
            let due = candidate.priority == phase || late;
            if !due || !processed.insert(candidate.id) {
                continue;
            }
            // Any number of empty rows are in the viewport until those before them get an
            // extent. The rest wait for a later phase, and leave the frame's row
            // computations to the viewports of other lists.
            if candidate.empty && gained >= anchor_geometry.viewport {
                continue;
            }
            if !self.lists.row_work.admit(id, candidate.id) {
                break;
            }
            let remembered = core_invariant(state.rows.row_info(candidate.row)).remembered;
            let row = match self.compute_candidate(
                tree,
                slot,
                id,
                candidate.id,
                remembered,
                geometry,
                window,
                |_| row_extent(&state.rows, candidate.row, geometry),
            ) {
                Computed::Skipped => continue,
                Computed::Placed(row) => row,
                Computed::Measured {
                    row,
                    extent,
                    accepted: true,
                } => {
                    measured.push((candidate.row, extent));
                    filled |= extent > 0.0;
                    if candidate.empty {
                        gained += extent;
                    }
                    row
                }
                Computed::Measured {
                    row,
                    accepted: false,
                    ..
                } => {
                    // Remembering the current extent keeps the row valid, so it is
                    // placed there instead of remeasured.
                    measured.push((
                        candidate.row,
                        core_invariant(state.rows.row_info(candidate.row)).extent,
                    ));
                    self.reject_row(tree, slot, row);
                    continue;
                }
            };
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
            state.unfinished = state.showing == Showing::Nothing && !filled;
            let corrected = if returns && filled {
                state.forget_unheard(self.list_indices.get(id));
                state.showing = Showing::New;
                // The rows at that edge are not on their way, whatever was asked for last.
                state.last_posted = None;
                kept.at_edge().corrected(&state.rows)
            } else {
                if filled && refills {
                    // It has content, and so the offset that it was told is a place, where the
                    // hold takes it below. The other mounted rows that get theirs count above
                    // that, as in a list whose rows are all mounted.
                    state.forget_owed_empty_rows(self.list_indices.get(id));
                    state.showing = Showing::New;
                }
                kept.corrected(&state.rows)
            };
            self.place_windowed_offset(id, axis, &state.rows, anchor_geometry, corrected);
        }
        let length = state.rows.total(
            geometry.gap,
            f64::from(geometry.start),
            f64::from(geometry.end),
        );
        self.lists.windowed.insert(id, state);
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
        self.place_measured_window(
            tree,
            slot,
            ListGeometry { length, ..geometry },
            window,
            MeasuredMode::Windowed,
        );
        (!measured.is_empty()).then_some(length)
    }

    /// Brings the remembered extents of every windowed list on this surface under
    /// `SURFACE_REMEMBERED_BYTES`, given `active` bytes held by the list being laid
    /// out (taken out of `windowed_lists`). The excess is evicted from the other
    /// lists, farthest from each one's latest leading row first, so the active list
    /// never loses the window it is measuring: shrinking its own cap instead would let
    /// full neighbours evict its viewport every pass and remeasure it forever. Costs
    /// O(lists) when under budget and one O(C) eviction per list it trims otherwise.
    pub(super) fn enforce_surface_cap(&mut self, active: usize) {
        let held: usize = self
            .lists
            .windowed
            .values()
            .map(|other| other.rows.remembered_bytes())
            .sum();
        let mut excess = (active + held).saturating_sub(surface_remembered_bytes());
        if excess == 0 {
            return;
        }
        let mut lists: Vec<_> = self.lists.windowed.keys().copied().collect();
        lists.sort_unstable();
        for id in lists {
            let other = self
                .lists
                .windowed
                .get_mut(&id)
                .unwrap_or_else(|| unreachable!("collected windowed list"));
            let bytes = other.rows.remembered_bytes();
            let freed = other
                .rows
                .enforce_cap(other.leading, bytes.saturating_sub(excess));
            if freed > 0 {
                // Eviction can change prefixes without changing the mounted index.
                self.lists.placements.placed.remove(&id);
            }
            excess = excess.saturating_sub(freed);
            if excess == 0 {
                return;
            }
        }
    }
}

/// One mounted row of a measured windowed list's layout window; see
/// `windowed_candidates`.
#[derive(Clone, Copy)]
pub(super) struct WindowedCandidate {
    pub(super) id: NodeId,
    pub(super) row: LogicalRow,
    /// It takes no room as yet.
    empty: bool,
    /// The layout phase that measures it, as in `candidate_order`: 0 holds the focus
    /// reveal, 1 is the sticky pin, 2 is the anchor row, 3 intersects the viewport, and 4
    /// is overscan.
    priority: u8,
}

/// Where a row of the layout window is, as `windowed_candidates` ranks it.
#[derive(Clone, Copy)]
struct Reach {
    /// It takes no room.
    empty: bool,
    /// How far outside the viewport it is.
    distance: f64,
}

impl Reach {
    /// The reach of shown `row`, whose node is `id`, if it starts inside the layout window of
    /// `state` at `offset`. One of no extent may do so at either edge of that, and only counts
    /// while it is owed a measurement.
    fn of(
        state: &Windowed,
        index: &RowIndex,
        geometry: ListGeometry,
        offset: f64,
        (row, id): (LogicalRow, NodeId),
    ) -> Option<Self> {
        let info = core_invariant(state.rows.row_info(row));
        let empty = info.extent <= 0.0;
        if !info.visible || (empty && index.measured(id)) {
            return None;
        }
        let viewport = f64::from(geometry.viewport);
        let upper = offset + viewport + geometry.overscan;
        let start = row_start(&state.rows, row, geometry);
        let inside = if empty {
            ((offset - geometry.overscan).max(0.0)..=upper).contains(&start)
        } else {
            start < upper && start < geometry.length
        };
        inside.then(|| Self {
            empty,
            distance: outside_viewport(start, info.extent, offset, viewport),
        })
    }
}

/// Measurement and placement order of a measured windowed list at `offset`: at most
/// `MAX_ADMITTED_ROWS` of its mounted, shown rows inside the layout window that have an
/// extent, or none that `index` has measured as they are now. They come by phase priority,
/// then those with an extent first, then by viewport distance, then in logical order, which
/// a list that `keeps_end` reverses: its anchor is its last row. Mounted spans are
/// walked from the leading row forward until the cap, and backward over at most
/// `MAX_ADMITTED_ROWS` logical rows before it, so the cost is bounded by the cap,
/// never by the mounted rows of the window. Overscan rows farther above that stretch
/// wait until they come nearer. A list that keeps its end is walked backward from it.
pub(super) fn windowed_candidates(
    state: &Windowed,
    index: &RowIndex,
    geometry: ListGeometry,
    offset: f64,
    focus: Option<NodeId>,
    keeps_end: bool,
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
    let first = LogicalRow(state.first_at(rows.seek(lower, gap, padding)));
    let end = rows.seek(upper, gap, padding).map_or(rows.count(), |row| {
        row.0 + u32::from(row_start(rows, row, geometry) < upper)
    });
    let (anchor, leading) = if keeps_end {
        // Any number of empty rows may follow the last that has an extent. Those before that
        // one are in view with it and come within the walk backward from here.
        let shown = state.first_at((end < rows.count()).then_some(LogicalRow(end)));
        let leading = if shown == 0 { end } else { shown };
        (end.checked_sub(1).map(LogicalRow), leading)
    } else {
        let found = rows.seek(offset.max(0.0), gap, padding);
        // Without a row that has an extent there, those that may get one come after the last
        // that has: in a list of empty rows alone, all of them from the first on.
        let leading = found.map_or_else(|| state.first_at(None), |row| row.0);
        (found.filter(|row| row.0 < end), leading)
    };
    let leading = leading.clamp(first.0, end);
    let reach = |row, id| Reach::of(state, index, geometry, offset, (row, id));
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
            if let Some(reach) = reach(row, id) {
                keyed.push((reach, row, id));
            }
        }
    };
    walk(leading, end, MAX_ADMITTED_ROWS, &mut keyed);
    let before = leading
        .saturating_sub(u32::try_from(MAX_ADMITTED_ROWS).unwrap_or(u32::MAX))
        .max(first.0);
    walk(before, leading, usize::MAX, &mut keyed);
    let priority = |row: LogicalRow, reach: Reach, id: NodeId| {
        phase_priority(Some(id) == focus, Some(row) == anchor, reach.distance)
    };
    keyed.sort_by(|left, right| {
        priority(left.1, left.0, left.2)
            .cmp(&priority(right.1, right.0, right.2))
            .then_with(|| left.0.empty.cmp(&right.0.empty))
            .then_with(|| left.0.distance.total_cmp(&right.0.distance))
            .then_with(|| {
                if keeps_end {
                    right.1.cmp(&left.1)
                } else {
                    left.1.cmp(&right.1)
                }
            })
    });
    let mut candidates: Vec<_> = keyed
        .into_iter()
        .take(MAX_ADMITTED_ROWS)
        .map(|(reach, row, id)| WindowedCandidate {
            id,
            row,
            empty: reach.empty,
            priority: priority(row, reach, id),
        })
        .collect();
    // A focus reveal outside both walks still leads, as `candidate_order` puts it.
    if let Some(id) = focus
        && let Some(&row) = state.identities.get(&id)
        && (first.0..end).contains(&row.0)
        && !candidates.iter().any(|candidate| candidate.id == id)
        && reach(row, id).is_some()
    {
        candidates.truncate(MAX_ADMITTED_ROWS - 1);
        candidates.insert(
            0,
            WindowedCandidate {
                id,
                row,
                empty: false,
                priority: 0,
            },
        );
    }
    prioritize_pin(
        candidates,
        index
            .sticky_placement()
            .and_then(|placement| placement.node)
            .and_then(|id| windowed_pin(state, id)),
        focus,
        sticky_phase,
    )
}

/// The candidate for active pin `id`, added without walking any part of its
/// intervening gap: only a bound, shown, positive pin has one.
fn windowed_pin(state: &Windowed, id: NodeId) -> Option<WindowedCandidate> {
    let &row = state.identities.get(&id)?;
    let info = core_invariant(state.rows.row_info(row));
    (info.visible && info.extent > 0.0).then_some(WindowedCandidate {
        id,
        row,
        empty: false,
        priority: 0,
    })
}

impl Candidate for WindowedCandidate {
    #[inline]
    fn id(self) -> NodeId {
        self.id
    }

    #[inline]
    fn priority_mut(&mut self) -> &mut u8 {
        &mut self.priority
    }
}
