//! Test-build oracles for list layout: reference implementations and no-op checks
//! that production paths call under `cfg(test)`, one line at each call site.

use super::admission::{CandidateOrderWork, MAX_ADMITTED_ROWS, ROW_COMPUTATIONS_PER_FRAME};
use super::geometry::{ListGeometry, list_cross, measured_bounds, row_extent, row_start};
use super::measured::MeasuredMode;
use super::*;
use crate::retained::Renderer;
use gpui::Window;
use std::collections::HashSet;

/// The last row before position `end` that has an extent.
fn last_positive_reference(index: &RowIndex, end: usize) -> Option<NodeId> {
    let last = index.select(end - 1)?;
    if index.row_info(last).is_some_and(|(_, extent)| extent > 0.0) {
        return Some(last);
    }
    index.positive_neighbor(last, false)
}

/// The order of two rows equally near the viewport: from the start, or from the end.
fn rank_order_reference(
    index: &RowIndex,
    left: NodeId,
    right: NodeId,
    from_end: bool,
) -> std::cmp::Ordering {
    let order = index.rank(left).cmp(&index.rank(right));
    if from_end { order.reverse() } else { order }
}

/// The owed rows of no extent of a candidate order, from a walk over every row.
fn owed_empty_rows_reference(
    index: &RowIndex,
    geometry: ListGeometry,
    offset: f64,
    keeps_end: bool,
) -> Vec<(NodeId, u8)> {
    let viewport = f64::from(geometry.viewport);
    if viewport <= 0.0 || list_cross(geometry) <= 0.0 {
        return Vec::new();
    }
    let edge = if keeps_end { offset + viewport } else { offset };
    let shown = |row: &NodeId| index.row_info(*row).is_some_and(|(visible, _)| visible);
    let positive = |row: &NodeId| index.row_info(*row).is_some_and(|(_, extent)| extent > 0.0);
    let from = index
        .seek(edge, geometry.gap, f64::from(geometry.start))
        .or_else(|| {
            let shown = || index.identities().filter(shown);
            let last = shown().filter(positive).last().or_else(|| shown().next());
            last.filter(|_| !keeps_end)
        });
    let mut sides = [Vec::new(), Vec::new()];
    let mut after = false;
    for row in index.identities() {
        after |= Some(row) == from;
        let start = row_start(index, row, geometry);
        let window = (offset - geometry.overscan).max(0.0)..=offset + viewport + geometry.overscan;
        let owed = index.row_info(row) == Some((true, 0.0)) && !index.measured(row);
        // Only the far bound of each side cuts it off.
        if owed
            && (if after {
                start <= *window.end()
            } else {
                start >= *window.start()
            })
        {
            let shown = (offset..=offset + viewport).contains(&start);
            sides[usize::from(after)].push((row, if shown { 2 } else { 3 }));
        }
    }
    sides[0].reverse();
    let [before, after] = sides;
    let (first, second) = if keeps_end {
        (before, after)
    } else {
        (after, before)
    };
    first
        .into_iter()
        .chain(second)
        .take(ROW_COMPUTATIONS_PER_FRAME)
        .collect()
}

impl Renderer {
    /// `measured_candidates` as first written, querying the index for both cursors
    /// on every step and for both rows on every comparison; test builds check every
    /// order against it.
    fn measured_candidates_reference(
        &self,
        tree: &Tree,
        id: NodeId,
        geometry: ListGeometry,
        offset: f64,
    ) -> Vec<(NodeId, u8)> {
        let index = self.list_indices.find(id).expect("list index");
        let bounds = measured_bounds(index, geometry, offset);
        let keeps_end = self.keeps_end(id);
        let empty = owed_empty_rows_reference(index, geometry, offset, keeps_end);
        if bounds.is_empty() {
            return empty;
        }
        let mut candidates = Vec::new();
        let mut selected = HashSet::new();
        let focus_row = self.measurement_destination(tree, id, None);
        let anchor = if keeps_end {
            last_positive_reference(index, bounds.end)
        } else {
            index.seek(offset, geometry.gap, f64::from(geometry.start))
        };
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
            let below = start - offset - f64::from(geometry.viewport);
            (offset - end).max(below).max(0.0)
        };
        if let Some(admitted) = self
            .lists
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
                    .then_with(|| rank_order_reference(index, left, right, keeps_end))
            });
            bounded.extend(empty.iter().filter(|(row, _)| admitted.contains(row)));
            return bounded;
        }
        let mut right = center;
        let mut left = center.and_then(|row| index.positive_neighbor(row, false));
        while candidates.len() < MAX_ADMITTED_ROWS - empty.len() {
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
        candidates.extend(empty.into_iter().filter(|(row, _)| selected.insert(*row)));
        candidates
    }

    /// Runs a placement the memo skipped and asserts it changed nothing.
    pub(super) fn verify_skipped_placement(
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
                renderer.lists.row_work.admitted.get(&id).map(HashSet::len),
                renderer.lists.measurement.pending,
                renderer
                    .list_indices
                    .find(id)
                    .and_then(RowIndex::sticky_placement),
            )
        };
        let before = snapshot(self);
        // Release builds run nothing here, so the memo they keep is the one restored
        // below once the run is shown to have changed nothing.
        let memo = self.lists.placements.placed.clone();
        let enclosing = self.lists.placements.enclosing.clone();
        let counters = self.counters;
        let offset = main_axis(self.list_offset(id), geometry.axis);
        if geometry.estimated {
            let mode = if self.lists.windowed.contains_key(&id) {
                MeasuredMode::Windowed
            } else {
                MeasuredMode::Mounted
            };
            self.place_measured_rows(tree, slot, geometry, offset, window, mode);
        } else {
            self.place_fixed_rows(tree, slot, geometry, window.scale_factor(), window);
        }
        assert!(
            before == snapshot(self),
            "a skipped placement must be a no-op"
        );
        self.lists.placements.placed = memo;
        self.lists.placements.enclosing = enclosing;
        self.counters = counters;
        self.lists.placements.skipped += 1;
    }

    /// Runs a sticky measurement phase the memo skipped and asserts it changed nothing.
    pub(super) fn verify_skipped_measurement(
        &mut self,
        tree: &Tree,
        slot: Slot,
        geometry: ListGeometry,
        window: &Window,
        offset: f64,
    ) {
        let id = self.nodes.get(slot).id;
        self.lists.placements.measurement_skipped += 1;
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
                renderer.lists.row_work.admitted.clone(),
                renderer.lists.row_work.remaining,
                renderer.counters,
                renderer.lists.measurement.pending,
                renderer.list_offset(id),
                renderer
                    .lists
                    .windowed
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

    /// Runs a sticky selection the memo skipped and asserts it changed nothing.
    pub(super) fn verify_skipped_sticky(
        &mut self,
        tree: &Tree,
        id: NodeId,
        geometry: ListGeometry,
        offset: f64,
        scale: f32,
    ) {
        self.lists.placements.sticky_skipped += 1;
        let previous = self
            .list_indices
            .find(id)
            .and_then(RowIndex::sticky_placement);
        self.compute_sticky(tree, id, geometry, offset, scale);
        assert_eq!(
            previous,
            self.list_indices
                .find(id)
                .and_then(RowIndex::sticky_placement),
            "a skipped sticky selection must be a no-op"
        );
    }

    /// The viewport-first admission that fast sticky admission must equal; leaves the
    /// admission budget as it found it.
    pub(super) fn fast_admission_reference(
        &mut self,
        tree: &Tree,
        id: NodeId,
        geometry: ListGeometry,
        offset: f64,
        scale: f32,
        desired: &[(NodeId, f32)],
    ) -> Vec<(NodeId, f32)> {
        self.lists.placements.fast_admissions += 1;
        let budget = self.lists.row_work.admitted.clone();
        let mut visible_geometry = geometry;
        visible_geometry.overscan = 0.0;
        let mut candidates =
            self.fixed_desired(id, visible_geometry, offset, scale, MAX_ADMITTED_ROWS);
        candidates.extend(desired.iter().copied());
        let expected =
            self.admit_fixed_sticky_prioritized(tree, id, geometry, offset, scale, candidates);
        self.lists.row_work.admitted = budget;
        expected
    }

    /// Records the index work of one candidate order and checks it against the reference
    /// order; `walks` is the prefix-walk count read before the order was computed.
    pub(super) fn check_candidate_order(
        &self,
        tree: &Tree,
        id: NodeId,
        geometry: ListGeometry,
        offset: f64,
        candidates: &[(NodeId, u8)],
        walks: usize,
    ) {
        let full = self
            .lists
            .row_work
            .admitted
            .get(&id)
            .map(HashSet::len)
            .filter(|&rows| rows == MAX_ADMITTED_ROWS);
        let work = self.lists.row_work.candidate_orders.get();
        self.lists
            .row_work
            .candidate_orders
            .set(CandidateOrderWork {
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
}
