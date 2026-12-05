//! Estimated (measured) mounted lists: budgeted row measurement under the keyed
//! anchor, the candidate order and placement of ready rows.

use super::admission::{MAX_ADMITTED_ROWS, Placed, window_key};
use super::geometry::{
    ListGeometry, count_points, device_position, list_cross, measured_bounds, row_cross, row_extent,
};
use super::pass::RowLayout;
use super::restore::anchor_row;
use super::{
    RowIndex, along, bound_row, core_invariant, list_row_of, list_scroll_mut, main_axis, row_props,
    row_u32,
};
use crate::retained::list_anchor::{self as anchor, Position};
use crate::retained::list_index::{Constraints, ExtentMode, RowMetrics};
use crate::retained::list_logical::LogicalRow;
use crate::retained::nodes::Slot;
use crate::retained::{Renderer, live, props};
use dekto_core::{NodeId, NodeIdState, NodeSet, Tree};
use gpui::Window;
use std::collections::VecDeque;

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
        // position this pass starts with. An end request keeps the end instead.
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
            Some(crate::retained::focus::ScrollHold::End) => None,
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
        let keeps_end = scroll_hold == Some(crate::retained::focus::ScrollHold::End);
        let index = self.list_indices.get_mut(id);
        if self.lists.row_phase == 0 {
            index.intrinsic_layouts = 0;
        }
        let position = Position::capture(index, anchor_geometry, offset);
        let old_extent = anchor_row(position)
            .and_then(|row| index.row_info(row))
            .map_or(0.0, |(_, extent)| extent);
        let mut candidates: VecDeque<_> = self.window_candidates(tree, id, geometry, offset).into();
        let mut measured_any = false;
        let mut processed =
            NodeSet::with_capacity_and_hasher(candidates.len(), NodeIdState::default());
        while let Some((row_id, priority)) = candidates.pop_front() {
            if priority != self.lists.row_phase || !processed.insert(row_id) {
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
            let row_props = row_props(tree, row_id);
            let effective =
                crate::retained::overlay::effective(row_props, self.activity(row_id, row_props));
            let cross = row_cross(geometry, &effective, window.scale_factor());
            let index = self.list_indices.get_mut(id);
            let needs_measurement =
                index.needs_measurement(row_id, cross, self.lists.measurement.frame);
            let valid = index.measured(row_id);
            let existing = self.nodes.slot(row_id);
            let dirty = existing.is_none_or(|row| self.layout.dirty(self.nodes.get(row).layout));
            if !needs_measurement && (!valid || !dirty) {
                continue;
            }
            if !self.lists.row_work.take() {
                continue;
            }
            #[cfg(test)]
            {
                self.lists.row_work.computations.push(row_id);
            }
            let row = self.realize_row(tree, row_id, slot);
            self.convert_styles(tree, window.scale_factor());
            if needs_measurement {
                self.list_indices
                    .get_mut(id)
                    .attempted(row_id, self.lists.measurement.frame);
                let measured = self
                    .layout_row(tree, row, RowLayout::Measure, geometry, window)
                    .unwrap_or_else(|| unreachable!("intrinsic extent"));
                let index = self.list_indices.get_mut(id);
                index.intrinsic_layouts += 1;
                #[cfg(any(test, feature = "test-support"))]
                {
                    self.lists.measurement_work.list_measurements += 1;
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
                let scroll = list_scroll_mut(&mut self.nodes, slot);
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
                    .get(id)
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
            let length = self.list_indices.get(id).total(
                geometry.gap,
                f64::from(geometry.start),
                f64::from(geometry.end),
            );
            self.resolve_measured_scroll(tree, slot, ListGeometry { length, ..geometry });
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

    /// A bounded viewport-first cursor skips zero-extent subtrees in logarithmic work.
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
        prioritize_measured_pin(
            candidates,
            index
                .sticky_placement()
                .and_then(|placement| placement.node),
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
        let bounds = measured_bounds(index, geometry, offset);
        if bounds.is_empty() {
            return Vec::new();
        }
        let mut candidates = Vec::new();
        let mut selected = NodeSet::default();
        let focus_row = self.measurement_destination(tree, id, None);
        let anchor = index.seek(offset, geometry.gap, f64::from(geometry.start));
        let center = anchor.or_else(|| index.select(bounds.start));
        if let Some(admitted) = self
            .lists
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
        let unchanged = self.lists.placements.placed.get(&id).is_some_and(|placed| {
            Some(placed.inputs) == inputs
                && (self.lists.row_phase < self.lists.row_work.final_phase() || placed.settled)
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
                self.lists
                    .placements
                    .placed
                    .insert(id, Placed { inputs, settled });
            }
            None => {
                self.lists.placements.placed.remove(&id);
            }
        }
    }

    /// Places the ready rows of list `slot` at `offset` and, in the final phase,
    /// releases the rest. Returns whether the window is settled (see `Placed`).
    pub(super) fn place_window_rows(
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

/// Insert before truncating, so a distant pin cannot be starved by viewport rows.
/// The separate pin phase preserves surface-wide focus > pin > anchor > viewport
/// > overscan priority while all five phases share one computation budget.
pub(super) fn prioritize_measured_pin(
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

fn inherited_metrics(style: &dekto_core::Style) -> dekto_core::Style {
    dekto_core::Style {
        font_size: style.font_size,
        font_weight: style.font_weight,
        font_family: style.font_family,
        line_height: style.line_height,
        ..dekto_core::Style::default()
    }
}
