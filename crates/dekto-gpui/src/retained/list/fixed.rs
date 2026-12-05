//! Fixed-extent placement: the rows a fixed list's window holds, mounted or windowed.

use super::admission::{MAX_ADMITTED_ROWS, Placed};
use super::geometry::{ListGeometry, count_points, device_position, list_cross, row_start};
use super::pass::RowLayout;
use super::windowed::Windowed;
use super::{RowIndex, core_invariant, list_scroll, main_axis};
use crate::retained::Renderer;
use crate::retained::list_binding::RowSpan;
use crate::retained::list_logical::LogicalRow;
use crate::retained::nodes::Slot;
use dekto_core::{NodeId, Tree};
use gpui::Window;
use std::collections::HashSet;

#[cfg(test)]
thread_local! {
    pub(super) static WINDOW_SPANS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

impl Renderer {
    pub(super) fn layout_fixed_list(
        &mut self,
        tree: &Tree,
        slot: Slot,
        geometry: ListGeometry,
        scale: f32,
        window: &Window,
    ) {
        let scroll = list_scroll(&self.nodes, slot);
        let offset = if geometry.horizontal {
            scroll.logical_offset().x
        } else {
            scroll.logical_offset().y
        };
        let id = self.nodes.get(slot).id;
        self.update_sticky(tree, id, geometry, offset, scale);
        let sticky = self
            .list_indices
            .find(id)
            .is_some_and(|index| index.sticky.is_some());
        if sticky
            && let Some(placed) = self.lists.placements.placed.get(&id)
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
    pub(super) fn place_fixed_rows(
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
            .find(id)
            .is_some_and(|index| index.sticky.is_some());
        let fresh_admission = sticky
            && self
                .lists
                .row_work
                .admitted
                .get(&id)
                .is_none_or(HashSet::is_empty);
        let desired = if sticky {
            let mut desired = self.fixed_desired(id, geometry, offset, scale, MAX_ADMITTED_ROWS);
            // With room for both pins, every candidate fits: viewport-first
            // gathering would only repeat the same prefix queries and rows.
            let already_admitted = self
                .lists
                .row_work
                .admitted
                .get(&id)
                .map_or(0, HashSet::len);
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
                .find(id)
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
                .lists
                .row_work
                .admitted
                .get(&id)
                .unwrap_or_else(|| unreachable!("sticky admission records its accepted rows"));
            // Before this first admission the set was empty, so it is exactly the
            // desired set, including pins. Later phases may retain older admissions
            // and must build their own wanted set instead.
            #[cfg(test)]
            {
                self.lists.placements.reused_admissions += 1;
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
            .find_mut(id)
            .and_then(|index| index.sticky.as_mut())
            && let Some(placement) = state.placement.as_mut()
        {
            placement.ready = pin_ready;
        }
        if sticky && let Some(inputs) = self.placement_inputs(tree, id, geometry, offset) {
            self.lists.placements.placed.insert(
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
    #[expect(clippy::too_many_arguments, reason = "the placement's own inputs")]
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
        let index = self.list_indices.get(list);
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
        if sticky && !self.lists.row_work.admit(list, row) {
            return;
        }
        desired.insert(at, (row, device_position(start, offset, scale)));
    }

    pub(super) fn fixed_desired(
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
        if let Some(state) = self.lists.windowed.get(&id) {
            windowed_desired(state, geometry, offset, scale, limit)
        } else {
            let (first, last) = geometry.rank_span(offset, overscan);
            let index = self.list_indices.get(id);
            let mut desired = Vec::new();
            #[expect(clippy::cast_possible_truncation, reason = "at most the child count")]
            #[expect(clippy::cast_sign_loss, reason = "finite nonnegative ranks")]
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
        test_count!(WINDOW_SPANS);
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
