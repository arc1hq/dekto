//! Estimated (measured) windowed lists: measuring mounted rows into the logical
//! store, remembered-extent caps, and placing ready rows.

use super::admission::{MAX_ADMITTED_ROWS, Placed};
use super::geometry::{ListGeometry, list_cross, row_cross, row_extent, row_start};
use super::measured::MeasuredPlacement;
use super::pass::RowLayout;
use super::windowed::Windowed;
use super::{RowIndex, bound_row, core_invariant, list_row_of, main_axis, row_props};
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
        self.measure_windowed_phase(tree, slot, geometry, window);
    }

    #[expect(clippy::too_many_lines, reason = "one ordered measurement transaction")]
    pub(super) fn measure_windowed_phase(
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
            .lists
            .windowed
            .remove(&id)
            .unwrap_or_else(|| unreachable!("measured windowed list state"));
        // A settling programmatic scroll, mounted or not, or else a reveal, pending or
        // settling, overrides the leading-row anchor. An end request keeps the end.
        let scroll_hold = self.focus.scroll_holds.get(&id).copied();
        let held = match scroll_hold {
            Some(crate::retained::focus::ScrollHold::Index(target)) => {
                state.rows.count().checked_sub(1).map(|last| {
                    let logical = LogicalRow(target.row().min(last));
                    (logical, row_start(&state.rows, logical, geometry) - offset)
                })
            }
            Some(crate::retained::focus::ScrollHold::End) => None,
            None => list_row_of(tree, id, self.focus.reveal.or(self.focus.revealed)).map(|row| {
                let logical = bound_row(&state, row);
                debug_assert!(
                    core_invariant(state.rows.row_info(logical)).visible,
                    "a revealable target's row is shown"
                );
                (logical, row_start(&state.rows, logical, geometry) - offset)
            }),
        };
        let keeps_end = scroll_hold == Some(crate::retained::focus::ScrollHold::End);
        let index = self.list_indices.get_mut(id);
        if self.lists.row_phase == 0 {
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
                .find(id)
                .and_then(RowIndex::sticky_placement)
                .and_then(|placement| placement.node),
            self.lists.row_work.sticky_phase,
        );
        let mut measured = Vec::new();
        let mut processed =
            NodeSet::with_capacity_and_hasher(candidates.len(), NodeIdState::default());
        for candidate in candidates {
            if candidate.priority != self.lists.row_phase || !processed.insert(candidate.id) {
                continue;
            }
            if !self.lists.row_work.admit(id, candidate.id) {
                break;
            }
            let row_props = row_props(tree, candidate.id);
            let effective = crate::retained::overlay::effective(
                row_props,
                self.activity(candidate.id, row_props),
            );
            let cross = row_cross(geometry, &effective, window.scale_factor());
            let remembered = core_invariant(state.rows.row_info(candidate.row)).remembered;
            let index = self.list_indices.get_mut(id);
            if !remembered {
                index.invalidate(candidate.id);
            }
            let needs_measurement =
                index.needs_measurement(candidate.id, cross, self.lists.measurement.frame);
            let valid = index.measured(candidate.id);
            let existing = self.nodes.slot(candidate.id);
            let dirty = existing.is_none_or(|row| self.layout.dirty(self.nodes.get(row).layout));
            if !needs_measurement && (!valid || !dirty) {
                continue;
            }
            if !self.lists.row_work.take() {
                continue;
            }
            #[cfg(test)]
            {
                self.lists.row_work.computations.push(candidate.id);
            }
            let row = self.realize_row(tree, candidate.id, slot);
            self.convert_styles(tree, window.scale_factor());
            if needs_measurement {
                self.list_indices
                    .get_mut(id)
                    .attempted(candidate.id, self.lists.measurement.frame);
                let extent = self
                    .layout_row(tree, row, RowLayout::Measure, geometry, window)
                    .unwrap_or_else(|| unreachable!("intrinsic extent"));
                let index = self.list_indices.get_mut(id);
                index.intrinsic_layouts += 1;
                #[cfg(any(test, feature = "test-support"))]
                {
                    self.lists.measurement_work.list_measurements += 1;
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
        self.place_windowed_measured(tree, slot, ListGeometry { length, ..geometry }, window);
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

    /// Places the ready rows of measured windowed list `slot` (see
    /// `place_windowed_rows`), unless `PlacementMemo` shows that this pass already
    /// placed them from the same inputs. Test builds place anyway and assert that the
    /// skipped placement would have changed nothing.
    pub(super) fn place_windowed_measured(
        &mut self,
        tree: &Tree,
        slot: Slot,
        geometry: ListGeometry,
        window: &Window,
    ) {
        let id = self.nodes.get(slot).id;
        let offset = main_axis(self.list_offset(id), geometry.axis);
        let inputs = self.placement_inputs(tree, id, geometry, offset);
        if self.lists.placements.placed.get(&id).is_some_and(|placed| {
            Some(placed.inputs) == inputs
                && (self.lists.row_phase < self.lists.row_work.final_phase() || placed.settled)
        }) {
            #[cfg(test)]
            self.verify_skipped_placement(tree, slot, geometry, window);
            return;
        }
        let settled = self.place_windowed_rows(tree, slot, geometry, offset, window);
        self.invalidate_placements(|_| slot);
        if let Some(inputs) = self.placement_inputs(tree, id, geometry, offset) {
            self.lists
                .placements
                .placed
                .insert(id, Placed { inputs, settled });
        }
    }

    /// Places the ready rows of measured windowed list `slot` at `offset`: mounted
    /// candidates whose measurement is valid, remembered and laid out. In the final
    /// phase the rest are released and a missing ready row asks for another frame.
    /// Returns whether the window is settled (see `Placed`).
    pub(super) fn place_windowed_rows(
        &mut self,
        tree: &Tree,
        slot: Slot,
        geometry: ListGeometry,
        offset: f64,
        window: &Window,
    ) -> bool {
        let id = self.nodes.get(slot).id;
        let state = self
            .lists
            .windowed
            .get(&id)
            .unwrap_or_else(|| unreachable!("measured windowed list state"));
        let index = self.list_indices.get(id);
        let candidates = windowed_candidates(
            state,
            geometry,
            offset,
            self.measurement_destination(tree, id, Some(state)),
            self.list_indices
                .find(id)
                .and_then(RowIndex::sticky_placement)
                .and_then(|placement| placement.node),
            self.lists.row_work.sticky_phase,
        );
        let mut ready = Vec::new();
        let mut settled = true;
        for candidate in candidates {
            if !self.lists.row_work.admit(id, candidate.id) {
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
                if self.lists.row_phase == self.lists.row_work.final_phase() {
                    self.lists.measurement.pending = true;
                }
            }
        }
        if let Some(source) = self.reorder_source(id) {
            self.keep_measured_reorder_source(id, source, geometry, &mut ready);
        }
        self.publish_ready_rows(tree, slot, ready, geometry, offset, window) && settled
    }
}

/// One mounted row of a measured windowed list's layout window; see
/// `windowed_candidates`.
#[derive(Clone, Copy)]
pub(super) struct WindowedCandidate {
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
pub(super) fn windowed_candidates(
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
