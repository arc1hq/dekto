//! Focus and selection reveals by index arithmetic, mounted rows or placeholders.

use super::geometry::{ListGeometry, list_cross, row_extent, row_start};
use super::sticky::ListReveal;
use super::{along, list_row_of, list_scroll, list_scroll_mut, main_axis};
use crate::retained::list_logical::LogicalRow;
use crate::retained::nodes::Slot;
use crate::retained::{Renderer, live, props};
use dekto_core::{NodeId, Tree};

impl Renderer {
    /// Whether some list on the path from `target` to the root cannot lay out the row
    /// that holds `target`, so that a focus reveal must leave `target` without layout:
    /// the row starts beyond the content length, the viewport is empty, float precision
    /// collapses the viewport or a subnormal row extent to nothing, or an estimated
    /// list has no cross extent to measure its rows at.
    pub(in crate::retained) fn focus_unreachable(&self, tree: &Tree, target: NodeId) -> bool {
        let mut child = live(tree, target);
        while let Some(parent) = child.parent() {
            if let Some(slot) = self.nodes.slot(parent.id())
                && let Some(index) = self.list_indices.find(parent.id())
            {
                let geometry = self.list_geometry(tree, slot, self.scale.unwrap_or(1.0));
                let position = self.mounted_row_start(parent.id(), child.id(), index, geometry);
                let extent = self.mounted_row_extent(parent.id(), child.id(), index, geometry);
                let scroll = list_scroll(&self.nodes, slot);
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

    /// Scrolls list `slot` by index arithmetic so the row holding the pending
    /// reveal target is in view, with the rule `reveal` applies to laid-out
    /// boxes: a row that starts before the viewport or is longer than it is aligned
    /// to its start, a row that ends after it to its end. Rows already in view and
    /// targets outside this list leave the offset unchanged. A pinned sticky header
    /// shortens the viewport as `sticky_reveal` describes.
    pub(super) fn reveal_list_row(&mut self, tree: &Tree, slot: Slot, geometry: ListGeometry) {
        let Some(target) = self.focus.reveal else {
            return;
        };
        let id = self.nodes.get(slot).id;
        let Some(child) = list_row_of(tree, id, Some(target)) else {
            return;
        };
        let index = self.list_indices.get(id);
        let start = self.mounted_row_start(id, child, index, geometry);
        let end = start + self.mounted_row_extent(id, child, index, geometry);
        let row = self.mounted_logical_row(id, child);
        let current = main_axis(self.list_offset(id), geometry.axis);
        let desired = match self.sticky_reveal(tree, id, geometry, row, start, end, current) {
            ListReveal::Offset(desired) => desired,
            ListReveal::Pinned { .. } => current,
        };
        let scroll = list_scroll_mut(&mut self.nodes, slot);
        if scroll.consume(&mut along(geometry.axis, current - desired)) {
            self.animation.indicator_scrolled(id);
        }
    }

    /// Main-axis reveal of `list` for a span at `start` with `length` inside its
    /// direct `row`, in row-prefix coordinates, so the laid-out reveal agrees with
    /// `reveal_list_row`. `None` for a list without row metadata, whose caller keeps
    /// its own unchanged rule.
    pub(in crate::retained) fn list_reveal(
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

    /// Reveals the cursor by retained row geometry, including unmounted placeholders.
    pub(in crate::retained) fn reveal_selection_cursor(
        &mut self,
        tree: &Tree,
        list: NodeId,
        row: LogicalRow,
    ) {
        let Some(slot) = self.nodes.slot(list) else {
            return;
        };
        let geometry = self.list_geometry(tree, slot, self.scale.unwrap_or(1.0));
        if geometry.viewport <= 0.0 || list_cross(geometry) <= 0.0 {
            return;
        }
        let (start, extent) = if let Some(logical) = self.lists.windowed.get(&list) {
            (
                row_start(&logical.rows, row, geometry),
                row_extent(&logical.rows, row, geometry),
            )
        } else {
            let index = self.list_indices.get(list);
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
        if list_scroll_mut(&mut self.nodes, slot)
            .consume(&mut along(geometry.axis, current - desired))
        {
            self.animation.indicator_scrolled(list);
        }
        self.focus.reveal = Some(list);
        self.a11y_dirty = true;
    }

    /// Scroll-only list navigation leaves selection, anchor and cursor unchanged.
    pub(in crate::retained) fn scroll_selection_list(
        &mut self,
        tree: &Tree,
        list: NodeId,
        name: &str,
    ) {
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
        if list_scroll_mut(&mut self.nodes, slot)
            .consume(&mut along(geometry.axis, current - desired))
        {
            self.animation.indicator_scrolled(list);
        }
        self.a11y_dirty = true;
    }

    /// Reveals a still-unmounted logical row. Delayed requests cannot address a row
    /// that has since mounted, collapsed, disappeared or become inaccessible.
    pub(in crate::retained) fn reveal_placeholder(
        &mut self,
        tree: &Tree,
        list: NodeId,
        row: LogicalRow,
    ) -> bool {
        let Some(slot) = self.nodes.slot(list) else {
            return false;
        };
        let Some(logical) = self.lists.windowed.get(&list) else {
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
        let scroll = list_scroll_mut(&mut self.nodes, slot);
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
}
