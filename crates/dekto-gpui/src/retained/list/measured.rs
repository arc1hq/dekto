//! Estimated (measured) lists: budgeted row measurement under the keyed anchor, the
//! per-candidate step and offset correction both modes share, the mounted candidate
//! order, and placement of ready rows in either mode.

use super::admission::{MAX_ADMITTED_ROWS, Placed, ROW_COMPUTATIONS_PER_FRAME, window_key};
use super::emptied::Showing;
use super::geometry::{
    ListGeometry, count_points, device_position, list_cross, measured_bounds, row_cross,
    row_extent, row_start,
};
use super::pass::RowLayout;
use super::restore::anchor_row;
use super::windowed_measured::windowed_candidates;
use super::{
    RowIndex, along, bound_row, core_invariant, list_row_of, list_scroll_mut, main_axis, row_props,
    row_u32,
};
use crate::retained::list_anchor::{self as anchor, Position};
use crate::retained::list_index::{Constraints, ExtentMode, ListRows, RowMetrics};
use crate::retained::list_logical::LogicalRow;
use crate::retained::nodes::Slot;
use crate::retained::{Renderer, live, props};
use dekto_core::{NodeId, NodeIdState, NodeSet, Tree};
use gpui::Window;
use std::collections::VecDeque;

/// Where a measured list's rows live: all in its mounted `RowIndex`, or in a windowed
/// list's logical store (`Windowed`), whose mounted rows the index also holds.
#[derive(Clone, Copy)]
pub(super) enum MeasuredMode {
    Mounted,
    Windowed,
}

/// What `Renderer::compute_candidate` did with one admitted candidate row.
pub(super) enum Computed {
    /// The row needed no work this phase, or no row computation was left.
    Skipped,
    /// The row was realized and laid out at its retained extent.
    Placed(Slot),
    /// The row was realized and measured at `extent`, which the index `accepted` or
    /// rejected.
    Measured {
        row: Slot,
        extent: f64,
        accepted: bool,
    },
}

/// What a measured pass keeps on screen while its measurements change row extents,
/// in this order: the end when the list keeps that (`Renderer::keeps_end`), a held row at
/// its screen position at the start of the pass, offset 0, or the leading row `position`
/// captured before the pass with its `old_extent`. One rule for both correction
/// sites: per accepted row in mounted lists, once per pass over windowed logical
/// rows.
pub(super) struct Kept<K> {
    pub(super) position: Position<K>,
    pub(super) old_extent: f64,
    pub(super) offset: f64,
    pub(super) keeps_end: bool,
    pub(super) held: Option<(K, f64)>,
    pub(super) geometry: anchor::Geometry,
}

impl<K: Copy + PartialEq + std::fmt::Debug> Kept<K> {
    /// The same for a list that goes back to the edge it keeps, its start or its end.
    pub(super) fn at_edge(self) -> Self {
        Self {
            held: None,
            offset: 0.0,
            ..self
        }
    }

    /// The corrected logical offset over `rows`, after their extents changed;
    /// unclamped when it keeps a held row.
    pub(super) fn corrected<R: ListRows<Key = K>>(&self, rows: &R) -> f64 {
        let geometry = self.geometry;
        if self.keeps_end {
            (rows.total(geometry.gap, geometry.padding_start, geometry.padding_end)
                - geometry.viewport)
                .max(0.0)
        } else if let Some((held_row, screen)) = self.held {
            rows.start(held_row, geometry.gap, geometry.padding_start) - screen
        } else if self.offset == 0.0 {
            0.0
        } else {
            self.position
                .measured_offset(rows, geometry, self.old_extent)
        }
    }
}

pub(super) struct MeasuredPlacement {
    pub(super) row: NodeId,
    pub(super) start: f64,
    pub(super) extent: f64,
}

impl Renderer {
    pub(super) fn constrain_list(
        &mut self,
        tree: &Tree,
        id: NodeId,
        geometry: ListGeometry,
        window: &Window,
    ) {
        let mut inherited = Vec::new();
        let mut ancestor = Some(live(tree, id));
        while let Some(node) = ancestor {
            if let Some(props) = props(node) {
                let effective =
                    crate::retained::overlay::effective(props, self.activity(node.id(), props));
                inherited.push(inherited_metrics(&effective));
            }
            ancestor = node.parent();
        }
        let index = self.list_indices.get_mut(id);
        index.constrain(Constraints {
            axis: Some(geometry.axis),
            cross: list_cross(geometry).to_bits(),
            scale: window.scale_factor().to_bits(),
            inherited,
            fonts: self.font_revision,
        });
    }

    /// Measures admitted rows in surface priority order, preserving the keyed anchor.
    #[expect(clippy::too_many_lines, reason = "one ordered measurement transaction")]
    pub(super) fn layout_measured_list(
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
        // position this pass starts with. A list that keeps its end does that instead.
        let scroll_hold = self.focus.scroll_holds.get(&id).copied();
        let held = match scroll_hold {
            Some(crate::retained::focus::ScrollHold::Index(target)) => {
                let index = self.list_indices.get(id);
                let last = index.row_count().checked_sub(1).map(row_u32);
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
            Some(
                crate::retained::focus::ScrollHold::End
                | crate::retained::focus::ScrollHold::Offset(_)
                | crate::retained::focus::ScrollHold::Refill(_),
            ) => None,
            None => list_row_of(tree, id, self.focus.reveal.or(self.focus.revealed)).map(|row| {
                let index = self.list_indices.get(id);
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
        let keeps_end = self.keeps_end(id);
        let showing = self.lists.showing.get(&id).copied().unwrap_or_default();
        let index = self.list_indices.get_mut(id);
        // As in a windowed list, rows that all get their content may have been anywhere when the
        // list showed none. A scroll that is held decides after that.
        let mut returns = showing == Showing::Nothing && index.owes_most_empty_rows();
        let mut refills = showing == Showing::Nothing
            && matches!(
                scroll_hold,
                Some(crate::retained::focus::ScrollHold::Refill(_))
            );
        if self.lists.row_phase == 0 {
            index.intrinsic_layouts = 0;
        }
        let position = Position::capture(index, anchor_geometry, offset);
        let mut kept = Kept {
            position,
            old_extent: anchor_row(position)
                .and_then(|row| index.row_info(row))
                .map_or(0.0, |(_, extent)| extent),
            offset,
            keeps_end,
            held,
            geometry: anchor_geometry,
        };
        let mut candidates: VecDeque<_> = self.window_candidates(tree, id, geometry, offset).into();
        let mut measured_any = false;
        let mut processed =
            NodeSet::with_capacity_and_hasher(candidates.len(), NodeIdState::default());
        while let Some((row_id, priority)) = candidates.pop_front() {
            // A list that goes back to its edge has another anchor, after the phase of that. A
            // row whose measurement was refused in its own phase is not drawn in a later one.
            let late = priority < self.lists.row_phase
                && !matches!(showing, Showing::Row(_))
                && !self.list_indices.get(id).measured(row_id);
            let due = priority == self.lists.row_phase || late;
            if !due || !processed.insert(row_id) {
                continue;
            }
            let previous_extent = self
                .list_indices
                .get(id)
                .row_info(row_id)
                .unwrap_or_else(|| unreachable!("indexed row"))
                .1;
            if !self.lists.row_work.admit(id, row_id) {
                break;
            }
            let retained_extent = |renderer: &Self| {
                renderer
                    .list_indices
                    .get(id)
                    .row_info(row_id)
                    .unwrap_or_else(|| unreachable!("indexed row"))
                    .1
            };
            let row = match self.compute_candidate(
                tree,
                slot,
                id,
                row_id,
                true,
                geometry,
                window,
                retained_extent,
            ) {
                Computed::Skipped => continue,
                Computed::Placed(row) => row,
                Computed::Measured {
                    row,
                    accepted: false,
                    ..
                } => {
                    self.reject_row(tree, slot, row);
                    continue;
                }
                Computed::Measured {
                    row,
                    extent: measured,
                    accepted: true,
                } => {
                    measured_any = true;
                    let mut reordered = previous_extent.to_bits() != measured.to_bits();
                    if returns && measured > 0.0 {
                        (returns, reordered) = (false, true);
                        self.start_over(tree, id);
                        kept = kept.at_edge();
                    }
                    if refills && measured > 0.0 {
                        // It has content, and so the offset that it was told is a place, where
                        // the hold takes it below. The other rows that get theirs count above
                        // that too, where none of them would be measured: fewer may be doing so
                        // than makes it start over.
                        (refills, reordered) = (false, true);
                        self.list_indices.get_mut(id).forget_owed_empty_rows();
                        self.lists.showing.insert(id, Showing::New);
                    }
                    let index = self.list_indices.get(id);
                    let length = index.total(
                        geometry.gap,
                        f64::from(geometry.start),
                        f64::from(geometry.end),
                    );
                    // `place_logical` below clamps a held row's offset into the
                    // corrected content.
                    let corrected = kept.corrected(index);
                    let scroll = list_scroll_mut(&mut self.nodes, slot);
                    scroll.clamp_logical(along(
                        axis,
                        (length - f64::from(geometry.viewport)).max(0.0),
                    ));
                    scroll.place_logical(along(axis, corrected));
                    if reordered {
                        self.update_sticky(tree, id, geometry, corrected, window.scale_factor());
                        candidates = self.window_candidates(tree, id, geometry, corrected).into();
                    }
                    row
                }
            };
            // Publish readiness immediately; subsequent phases can discover nested lists.
            if !self.nodes.get(slot).children.contains(&row) {
                self.nodes.get_mut(slot).children.push(row);
            }
        }
        if measured_any {
            if self.focus.scroll_holds.contains_key(&id) {
                let length = self.list_indices.get(id).total(
                    geometry.gap,
                    f64::from(geometry.start),
                    f64::from(geometry.end),
                );
                self.resolve_measured_scroll(tree, slot, ListGeometry { length, ..geometry });
            }
            // The rows are placed under the header that is pinned where the list is now. That
            // costs one comparison unless it has moved since the last measurement.
            let placed = main_axis(self.list_offset(id), axis);
            self.update_sticky(tree, id, geometry, placed, window.scale_factor());
        }
        self.place_measured_window(tree, slot, geometry, window, MeasuredMode::Mounted);
        if self.lists.row_phase == self.lists.row_work.final_phase() {
            self.note_mounted_shown(id, geometry);
        }
    }

    /// One admitted candidate `candidate` of measured list `list` (laid out in `slot`),
    /// as both measurement loops compute it. An un-`remembered` row (windowed lists
    /// only) is invalidated first, so it remeasures. A row whose measurement is still
    /// valid at its cross size and whose layout is clean needs nothing; otherwise one
    /// row computation realizes it and either measures it, recording the attempt and
    /// the index's verdict, or lays it out at `retained_extent`. Linking the row into
    /// the window, and what follows a verdict, are the caller's.
    #[expect(
        clippy::too_many_arguments,
        reason = "the measurement pass's own inputs"
    )]
    pub(super) fn compute_candidate(
        &mut self,
        tree: &Tree,
        slot: Slot,
        list: NodeId,
        candidate: NodeId,
        remembered: bool,
        geometry: ListGeometry,
        window: &Window,
        retained_extent: impl FnOnce(&Self) -> f64,
    ) -> Computed {
        let row_props = row_props(tree, candidate);
        let effective =
            crate::retained::overlay::effective(row_props, self.activity(candidate, row_props));
        let cross = row_cross(geometry, &effective, window.scale_factor());
        let index = self.list_indices.get_mut(list);
        if !remembered {
            index.invalidate(candidate);
        }
        let needs_measurement =
            index.needs_measurement(candidate, cross, self.lists.measurement.frame);
        let valid = index.measured(candidate);
        let existing = self.nodes.slot(candidate);
        let dirty = existing.is_none_or(|row| self.layout.dirty(self.nodes.get(row).layout));
        if !needs_measurement && (!valid || !dirty) {
            return Computed::Skipped;
        }
        if !self.lists.row_work.take() {
            return Computed::Skipped;
        }
        #[cfg(test)]
        {
            self.lists.row_work.computations.push(candidate);
        }
        let row = self.realize_row(tree, candidate, slot);
        self.convert_styles(tree, window.scale_factor());
        if !needs_measurement {
            let extent = retained_extent(self);
            self.layout_row(
                tree,
                row,
                RowLayout::Place(0.0),
                ListGeometry { extent, ..geometry },
                window,
            );
            return Computed::Placed(row);
        }
        self.list_indices
            .get_mut(list)
            .attempted(candidate, self.lists.measurement.frame);
        let extent = self
            .layout_row(tree, row, RowLayout::Measure, geometry, window)
            .unwrap_or_else(|| unreachable!("intrinsic extent"));
        let index = self.list_indices.get_mut(list);
        index.intrinsic_layouts += 1;
        #[cfg(any(test, feature = "test-support"))]
        {
            self.lists.measurement_work.list_measurements += 1;
        }
        let accepted = index.accept_measurement(candidate, extent);
        Computed::Measured {
            row,
            extent,
            accepted,
        }
    }

    /// Unlinks and releases computed `row` of list `slot` after the index rejected its
    /// measurement (the diagnostic is queued). A row realized by an earlier pass is
    /// still linked in the window; releasing its slot there would leave a dangling
    /// child.
    pub(super) fn reject_row(&mut self, tree: &Tree, slot: Slot, row: Slot) {
        self.nodes
            .get_mut(slot)
            .children
            .retain(|&child| child != row);
        self.release_row(tree, row);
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
            .lists
            .row_work
            .admitted
            .get(&id)
            .is_some_and(|rows| rows.len() == MAX_ADMITTED_ROWS);
        if bounded {
            return self.measured_candidates(tree, id, geometry, offset);
        }
        let key = window_key(
            self.lists.row_work.sticky_phase,
            tree,
            id,
            geometry,
            offset,
            self.measurement_destination(tree, id, None),
            self.keeps_end(id),
            self.list_indices
                .find(id)
                .and_then(RowIndex::sticky_placement),
        );
        let index = self.list_indices.get(id);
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
            .get_mut(id)
            .cache_window(key, candidates.clone());
        candidates
    }

    /// A bounded viewport-first cursor skips zero-extent subtrees in logarithmic work; the
    /// rows of those that are owed a measurement follow (`owed_empty_rows`). It starts at
    /// the leading row, or at the last one of a list that keeps its end, whose rows grow
    /// upwards: there a leading row that takes more than its estimate only leaves the
    /// viewport, and measuring it first would spend the frame's budget on such rows.
    /// Each row costs one metrics query when its cursor reaches it, so an order of k
    /// rows makes O(k) index queries; a full admission is ranked by `admitted_order`.
    pub(super) fn measured_candidates(
        &self,
        tree: &Tree,
        id: NodeId,
        geometry: ListGeometry,
        offset: f64,
    ) -> Vec<(NodeId, u8)> {
        let index = self.list_indices.get(id);
        #[cfg(test)]
        let walks = RowIndex::prefix_walks();
        let candidates = self.candidate_order(tree, id, index, geometry, offset);
        #[cfg(test)]
        self.check_candidate_order(tree, id, geometry, offset, &candidates, walks);
        prioritize_pin(
            candidates,
            index
                .sticky_placement()
                .and_then(|placement| placement.node)
                .map(|pin| (pin, 0)),
            self.measurement_destination(tree, id, None),
            self.lists.row_work.sticky_phase,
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
        let keeps_end = self.keeps_end(id);
        let empty = owed_empty_rows(index, geometry, offset, keeps_end);
        let bounds = measured_bounds(index, geometry, offset);
        if bounds.is_empty() {
            return empty;
        }
        let mut candidates = Vec::new();
        let mut selected = NodeSet::default();
        let focus_row = self.measurement_destination(tree, id, None);
        let anchor = if keeps_end {
            index.select(bounds.end - 1).and_then(|last| {
                let positive = index.row_info(last).is_some_and(|(_, extent)| extent > 0.0);
                if positive {
                    Some(last)
                } else {
                    index.positive_neighbor(last, false)
                }
            })
        } else {
            index.seek(offset, geometry.gap, f64::from(geometry.start))
        };
        let center = anchor.or_else(|| index.select(bounds.start));
        if let Some(admitted) = self
            .lists
            .row_work
            .admitted
            .get(&id)
            .filter(|rows| rows.len() == MAX_ADMITTED_ROWS)
        {
            let mut candidates = admitted_order(
                index,
                admitted,
                &AdmittedWindow {
                    bounds,
                    geometry,
                    offset,
                    focus_row,
                    anchor,
                    keeps_end,
                },
            );
            candidates.extend(empty.iter().filter(|(row, _)| admitted.contains(row)));
            return candidates;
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
        while candidates.len() < MAX_ADMITTED_ROWS - empty.len() {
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
        candidates.extend(empty.into_iter().filter(|(row, _)| selected.insert(*row)));
        candidates
    }

    /// Places measured list `slot`'s ready rows (see `place_measured_rows`), unless
    /// `PlacementMemo` shows that this pass already placed them from the same inputs.
    /// Test builds place anyway and assert that the skipped placement would have
    /// changed nothing. `mode` says where the list's rows live.
    pub(super) fn place_measured_window(
        &mut self,
        tree: &Tree,
        slot: Slot,
        geometry: ListGeometry,
        window: &Window,
        mode: MeasuredMode,
    ) {
        let id = self.nodes.get(slot).id;
        let offset = main_axis(self.list_offset(id), geometry.axis);
        let inputs = self.placement_inputs(tree, id, geometry, offset);
        let unchanged = self.lists.placements.placed.get(&id).is_some_and(|placed| {
            Some(placed.inputs) == inputs
                && (self.lists.row_phase < self.lists.row_work.final_phase() || placed.settled)
        });
        if unchanged {
            #[cfg(test)]
            self.verify_skipped_placement(tree, slot, geometry, window);
            return;
        }
        let settled = self.place_measured_rows(tree, slot, geometry, offset, window, mode);
        // This drops `id`'s own entry, so without inputs (a full admission) there is
        // nothing left to remove. Recorded after the invalidation, so the next phase
        // compares against this state.
        self.invalidate_placements(|_| slot);
        if let Some(inputs) = self.placement_inputs(tree, id, geometry, offset) {
            self.lists
                .placements
                .placed
                .insert(id, Placed { inputs, settled });
        }
    }

    /// Places the ready rows of measured list `slot` at `offset`: admitted candidates
    /// whose measurement is valid (and, in a windowed list, remembered) and whose
    /// layout is clean. In the final phase the rest are released and a missing ready
    /// row asks for another frame. Returns whether the window is settled (see
    /// `Placed`).
    pub(super) fn place_measured_rows(
        &mut self,
        tree: &Tree,
        slot: Slot,
        geometry: ListGeometry,
        offset: f64,
        window: &Window,
        mode: MeasuredMode,
    ) -> bool {
        let id = self.nodes.get(slot).id;
        let mut ready = Vec::new();
        let mut settled = true;
        match mode {
            MeasuredMode::Mounted => {
                let candidates = self.window_candidates(tree, id, geometry, offset);
                for (row_id, _) in candidates {
                    if !self.lists.row_work.admit(id, row_id) {
                        continue;
                    }
                    let index = self.list_indices.get(id);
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
                    }
                }
            }
            MeasuredMode::Windowed => {
                let state = self
                    .lists
                    .windowed
                    .get(&id)
                    .unwrap_or_else(|| unreachable!("measured windowed list state"));
                let index = self.list_indices.get(id);
                let candidates = windowed_candidates(
                    state,
                    index,
                    geometry,
                    offset,
                    self.measurement_destination(tree, id, Some(state)),
                    self.keeps_end(id),
                    self.lists.row_work.sticky_phase,
                );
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
                    }
                }
            }
        }
        if !settled && self.lists.row_phase == self.lists.row_work.final_phase() {
            self.lists.measurement.pending = true;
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
    pub(super) fn keep_measured_reorder_source(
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
        let index = self.list_indices.get(list);
        // A commit since the last frame may have detached or hidden the source; that
        // frame's revalidation ends the drag, and until then nothing is kept.
        if index.core_position(row).is_none()
            || !index.measured(row)
            || !index.row_info(row).is_some_and(|(visible, _)| visible)
        {
            return;
        }
        if let Some(state) = self.lists.windowed.get(&list)
            && !core_invariant(state.rows.row_info(bound_row(state, row))).remembered
        {
            return;
        }
        let start = self.mounted_row_start(list, row, index, geometry);
        let extent = self.mounted_row_extent(list, row, index, geometry);
        // A full admission keeps the source out; its preview is then a placeholder.
        if !self.lists.row_work.admit(list, row) {
            return;
        }
        ready.push(MeasuredPlacement { row, start, extent });
    }

    /// Places `ready` rows of list `slot` at their logical starts, in order, and drops
    /// every other realized row from the window: released in the final phase, kept
    /// linked before it so a later phase can still place it. Returns whether no other
    /// row was realized.
    pub(super) fn publish_ready_rows(
        &mut self,
        tree: &Tree,
        slot: Slot,
        mut ready: Vec<MeasuredPlacement>,
        geometry: ListGeometry,
        offset: f64,
        window: &Window,
    ) -> bool {
        let mut settled = true;
        let mut wanted = NodeSet::with_capacity_and_hasher(ready.len(), NodeIdState::default());
        wanted.extend(ready.iter().map(|placement| placement.row));
        for row in std::mem::take(&mut self.nodes.get_mut(slot).children) {
            if !wanted.contains(&self.nodes.get(row).id) {
                settled = false;
                if self.lists.row_phase == self.lists.row_work.final_phase() {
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
            let row_props = row_props(tree, placement.row);
            let effective = crate::retained::overlay::effective(
                row_props,
                self.activity(placement.row, row_props),
            );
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
}

/// The shown rows of no extent in the layout window that are owed a measurement, with
/// their phase priority: the candidates that the cursors of `candidate_order` pass over.
/// They come after the rows that have an extent, from the leading edge of the viewport
/// outwards, or from its trailing edge in a list that `keeps_end`, and no more of them than
/// one frame can measure. Each costs one metrics query, and a list without any nothing.
fn owed_empty_rows(
    index: &RowIndex,
    geometry: ListGeometry,
    offset: f64,
    keeps_end: bool,
) -> Vec<(NodeId, u8)> {
    if !index.owes_empty_rows() || geometry.viewport <= 0.0 || list_cross(geometry) <= 0.0 {
        return Vec::new();
    }
    let padding = f64::from(geometry.start);
    let viewport = f64::from(geometry.viewport);
    let lower = (offset - geometry.overscan).max(0.0);
    let upper = offset + viewport + geometry.overscan;
    let edge = if keeps_end { offset + viewport } else { offset };
    // Without a row that has an extent there, a list that keeps its start begins after the
    // last that has one, or with its first row if all are empty.
    let from = index.seek(edge, geometry.gap, padding).or_else(|| {
        let last = || index.last_positive().or_else(|| index.select(0));
        (!keeps_end).then(last).flatten()
    });
    // Such a row is in the window while it is at either edge of it: there it has no less of
    // a place in the list than one between two others.
    let start = |row: NodeId| {
        index
            .row_metrics(row, geometry.gap, padding)
            .unwrap_or_else(|| unreachable!("owed rows are indexed"))
            .start
    };
    let side = |after: bool| {
        index
            .owed_empty_rows(from, after)
            .map(|row| (row, start(row)))
            .take_while(move |&(_, start)| {
                if after {
                    start <= upper
                } else {
                    start >= lower
                }
            })
    };
    let (first, second) = (side(!keeps_end), side(keeps_end));
    first
        .chain(second)
        .take(ROW_COMPUTATIONS_PER_FRAME)
        .map(|(row, start)| {
            let distance = outside_viewport(start, 0.0, offset, viewport);
            (row, phase_priority(false, false, distance))
        })
        .collect()
}

/// What `admitted_order` ranks admitted rows against.
struct AdmittedWindow {
    bounds: std::ops::Range<usize>,
    geometry: ListGeometry,
    offset: f64,
    focus_row: Option<NodeId>,
    anchor: Option<NodeId>,
    /// Whether rows equally near come from the end upwards.
    keeps_end: bool,
}

/// The candidate order of a list whose admission is full: its admitted rows that are
/// shown, positive and inside `bounds`, by priority, then viewport distance, then
/// rank. Each row's key is computed once from one index lookup and prefix walk, so a
/// full window costs O(k log n) index work instead of a comparator that walks the
/// index for both rows on each of O(k log k) comparisons. Ranks of shown rows are
/// distinct, so the keys are totally ordered and the order matches the comparator's.
fn admitted_order(
    index: &RowIndex,
    admitted: &NodeSet,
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
            let priority = phase_priority(
                Some(row) == window.focus_row,
                Some(row) == window.anchor,
                distance,
            );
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
            .then_with(|| {
                let downwards = left.rank.cmp(&right.rank);
                if window.keeps_end {
                    downwards.reverse()
                } else {
                    downwards
                }
            })
    });
    keyed
        .into_iter()
        .map(|key| (key.row, key.priority))
        .collect()
}

/// One entry of a measured list's candidate order: a row and the layout phase that
/// computes it. Mounted orders hold `(NodeId, u8)` pairs, the type `RowIndex` caches;
/// windowed orders hold `WindowedCandidate`s, which also carry the logical row.
pub(super) trait Candidate: Copy {
    /// The row's node.
    fn id(self) -> NodeId;
    /// The row's phase priority, for `prioritize_pin` to rewrite.
    fn priority_mut(&mut self) -> &mut u8;
}

impl Candidate for (NodeId, u8) {
    #[inline]
    fn id(self) -> NodeId {
        self.0
    }

    #[inline]
    fn priority_mut(&mut self) -> &mut u8 {
        &mut self.1
    }
}

/// Insert before truncating, so a distant pin cannot be starved by viewport rows.
/// The separate pin phase preserves surface-wide focus > pin > anchor > viewport >
/// overscan priority while all five phases share one computation budget. `pin` is
/// the caller's candidate for the active pin, whose priority this sets; a windowed
/// caller passes one only for a bound, shown, positive pin (`windowed_pin`).
pub(super) fn prioritize_pin<C: Candidate>(
    mut candidates: Vec<C>,
    pin: Option<C>,
    focus: Option<NodeId>,
    sticky_phase: bool,
) -> Vec<C> {
    if sticky_phase {
        for candidate in &mut candidates {
            let priority = candidate.priority_mut();
            if *priority > 0 {
                *priority += 1;
            }
        }
    }
    if let Some(mut pin) = pin {
        let id = pin.id();
        candidates.retain(|candidate| candidate.id() != id);
        let position = usize::from(
            candidates
                .first()
                .is_some_and(|candidate| Some(candidate.id()) == focus),
        );
        *pin.priority_mut() = u8::from(Some(id) != focus);
        candidates.insert(position, pin);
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
    outside_viewport(start, extent, offset, f64::from(geometry.viewport))
}

/// How far a row at logical `start` with `extent` lies outside a `viewport` at
/// `offset`, zero when it intersects it. Both candidate orders rank by it.
#[inline]
pub(super) fn outside_viewport(start: f64, extent: f64, offset: f64, viewport: f64) -> f64 {
    (offset - (start + extent))
        .max(start - offset - viewport)
        .max(0.0)
}

/// The layout phase of a candidate before the sticky pin phase is inserted
/// (`prioritize_pin`): 0 for the focus destination, 1 for the anchor row, which is the
/// leading one or the last one of a list that keeps its end, 2 inside the viewport, 3 in
/// overscan. Both candidate orders rank by it.
#[inline]
pub(super) fn phase_priority(focus: bool, anchor: bool, distance: f64) -> u8 {
    if focus {
        0
    } else if anchor {
        1
    } else if distance == 0.0 {
        2
    } else {
        3
    }
}

/// One admitted row's sort key; see `admitted_order`.
struct AdmittedKey {
    row: NodeId,
    priority: u8,
    distance: f64,
    rank: usize,
}

fn inherited_metrics(style: &dekto_core::Style) -> dekto_core::Style {
    dekto_core::Style {
        font_size: style.font_size,
        font_weight: style.font_weight,
        font_family: style.font_family,
        line_height: style.line_height,
        ..dekto_core::Style::default()
    }
}
