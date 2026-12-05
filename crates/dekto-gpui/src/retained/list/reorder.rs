//! Reorder drags over a list: the insertion gap under the pointer and row hit tests.

use super::geometry::{ListGeometry, list_cross, row_extent, row_start};
use super::main_axis;
use crate::retained::Renderer;
use crate::retained::list_index::ListRows;
use crate::retained::list_logical::LogicalRow;
use dekto_core::{NodeId, Tree};

/// Where a reorder drag over a list would insert its row: between the nearest
/// positive visible rows on either side of the pointer. Hidden and zero-extent rows
/// never bound a gap, so every gap is one the user sees.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(in crate::retained) struct ReorderGap {
    /// Logical index of the row before the gap; `None` before the first row.
    pub(in crate::retained) before: Option<u32>,
    /// Logical index of the row after the gap; `None` after the last row.
    pub(in crate::retained) after: Option<u32>,
    /// Leading main-axis edge of the 2-point indicator, in logical points from the
    /// list's leading padding edge at its current offset.
    pub(in crate::retained) line: f64,
    /// Cross-axis start and length of the list's content box, in logical points from
    /// its padding box.
    pub(in crate::retained) cross: (f64, f64),
    /// The list's axis is horizontal, so `line` is an x offset.
    pub(in crate::retained) horizontal: bool,
}

/// Thickness of the reorder insertion indicator, in logical points.
pub(in crate::retained) const REORDER_LINE: f64 = 2.0;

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
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "a NaN (zero stride) or negative quotient lands on the first row; the saturating result is clamped to the row count"
        )]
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
        let padding = crate::retained::paint::padding_box(
            painted.bounds,
            self.layout.border(state.layout),
            scale,
        );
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
    pub(in crate::retained) fn reorder_gap(
        &self,
        tree: &Tree,
        list: NodeId,
        position: gpui::Point<gpui::Pixels>,
    ) -> Option<(ReorderGap, u32)> {
        let (geometry, content, offset) = self.list_point(tree, list, position)?;
        let gap = if let Some(state) = self.lists.windowed.get(&list) {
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
            let index = self.list_indices.find(list)?;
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
    pub(in crate::retained) fn list_row_at(
        &self,
        tree: &Tree,
        list: NodeId,
        position: gpui::Point<gpui::Pixels>,
    ) -> Option<NodeId> {
        let (geometry, content, _) = self.list_point(tree, list, position)?;
        let (_, row) = self.reorder_gap(tree, list, position)?;
        let node = match self.lists.windowed.get(&list) {
            Some(state) => state
                .binding
                .slot(LogicalRow(row))
                .and_then(|slot| state.binding.node(slot)),
            None => self
                .list_indices
                .find(list)
                .and_then(|index| index.logical_node(LogicalRow(row))),
        }?;
        let index = self.list_indices.find(list)?;
        let start = self.mounted_row_start(list, node, index, geometry);
        let extent = self.mounted_row_extent(list, node, index, geometry);
        (start <= content && content < start + extent).then_some(node)
    }

    /// Logical index of direct row `row` of `list`: its binding in a windowed list,
    /// its core position otherwise. `None` for a row the list does not mount.
    pub(in crate::retained) fn list_row_index(&self, list: NodeId, row: NodeId) -> Option<u32> {
        match self.lists.windowed.get(&list) {
            Some(state) => state.identities.get(&row).map(|row| row.0),
            None => self
                .list_indices
                .find(list)?
                .core_position(row)
                .and_then(|position| u32::try_from(position).ok()),
        }
    }
}
