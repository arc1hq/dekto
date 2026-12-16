//! Main-axis list geometry: `ListGeometry`, row starts and extents in either index,
//! and the renderer's lookups of a list's box, offset and mounted row positions.

use super::windowed::Windowed;
use super::{RowIndex, bound_row, core_invariant, row_u32};
use crate::retained::layout::{self};
use crate::retained::list_index::{ExtentMode, ListRows};
use crate::retained::list_logical::LogicalRow;
use crate::retained::nodes::Slot;
use crate::retained::scroll::LogicalAxes;
use crate::retained::{Renderer, live, props};
use dekto_core::{ListAxis, NodeId, NonNegative, Tree};

#[derive(Clone, Copy)]
pub(super) struct ListGeometry {
    pub(super) axis: ListAxis,
    pub(super) horizontal: bool,
    pub(super) placement: layout::Placement,
    pub(super) padding: taffy::Rect<f32>,
    pub(super) border: taffy::Rect<f32>,
    pub(super) viewport: f32,
    pub(super) start: f32,
    pub(super) end: f32,
    pub(super) gap: f64,
    pub(super) extent: f64,
    pub(super) stride: f64,
    pub(super) count: usize,
    pub(super) length: f64,
    pub(super) overscan: f64,
    /// Rows take their extents from the prefix index (estimated mode). Equals the
    /// mode of the index the geometry was read with, which only a commit changes, so
    /// geometry-generic helpers can branch on it instead of the index type's mode.
    pub(super) estimated: bool,
}

impl ListGeometry {
    /// List-local padding-box clip in logical coordinates relative to its leading
    /// padding edges. Push-up may occupy padding before being clipped at the border.
    pub(super) fn sticky_clip(self, scale: f32) -> crate::retained::list_sticky::OccupiedRect {
        let cross = f64::from(list_cross(self) / scale);
        if self.horizontal {
            crate::retained::list_sticky::OccupiedRect {
                x: -f64::from(self.start),
                y: -f64::from(self.padding.top / scale),
                width: f64::from(self.viewport),
                height: cross + f64::from((self.padding.top + self.padding.bottom) / scale),
            }
        } else {
            crate::retained::list_sticky::OccupiedRect {
                x: -f64::from(self.padding.left / scale),
                y: -f64::from(self.start),
                width: cross + f64::from((self.padding.left + self.padding.right) / scale),
                height: f64::from(self.viewport),
            }
        }
    }

    /// Every field's bits, so equal arrays mean bit-identical geometry.
    pub(super) fn bits(&self) -> [u64; GEOMETRY_BITS] {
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
    pub(super) fn rank_span(&self, offset: f64, overscan: f64) -> (f64, f64) {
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
    pub(super) fn row_placement(
        &self,
        row: &dekto_core::Style,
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
        let (before, after) = layout::cross_margins(row.margin, horizontal);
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

pub(super) const GEOMETRY_BITS: usize = 24;

pub(super) fn list_cross(geometry: ListGeometry) -> f32 {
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

pub(super) fn row_cross(geometry: ListGeometry, style: &dekto_core::Style, scale: f32) -> f32 {
    let placement = geometry.row_placement(style, 0.0, scale);
    if geometry.horizontal {
        placement.height
    } else {
        placement.width
    }
}

/// Viewport-relative main-axis placement in device pixels of a row starting at logical
/// `position`, with the list at logical `offset`.
pub(super) fn device_position(position: f64, offset: f64, scale: f32) -> f32 {
    crate::style::number((position - offset) * f64::from(scale))
}

pub(super) fn count_points(count: usize) -> f64 {
    f64::from(u32::try_from(count).unwrap_or_else(|_| unreachable!("core node budget fits u32")))
}

/// Uncapped logical start of `row`, which `index` holds: rank arithmetic in fixed
/// mode, the index's prefix sums in estimated mode. Generic so mounted (`RowIndex`)
/// and windowed (`LogicalRows`) lists share one monomorphized placement rule.
pub(super) fn row_start<R: ListRows>(index: &R, row: R::Key, geometry: ListGeometry) -> f64 {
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
pub(super) fn row_extent<R: ListRows>(index: &R, row: R::Key, geometry: ListGeometry) -> f64 {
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

/// Where one list's logical rows live: in its mounted `RowIndex`, which holds every
/// logical row at its core position, or in a windowed list's logical store, which
/// holds every row, mounted or not. The one place a logical-row query picks the store
/// for the list's mode; each method is one match, the branch the callers' own
/// `Option<&Windowed>` tests used to take.
#[derive(Clone, Copy)]
pub(super) enum ModeRows<'a> {
    Mounted(&'a RowIndex),
    Windowed(&'a Windowed),
}

impl<'a> ModeRows<'a> {
    /// The store of a list whose index is `index` and whose windowed state, when it has
    /// one, is `windowed`.
    pub(super) fn of(index: &'a RowIndex, windowed: Option<&'a Windowed>) -> Self {
        windowed.map_or(Self::Mounted(index), Self::Windowed)
    }

    /// Natural start of logical `row`, mounted or not; metadata rows are validated.
    pub(super) fn start(self, row: LogicalRow, geometry: ListGeometry) -> f64 {
        match self {
            Self::Mounted(index) => row_start(index, mounted_node(index, row), geometry),
            Self::Windowed(state) => row_start(&state.rows, row, geometry),
        }
    }

    /// Layout extent of logical `row`, mounted or not (remembered or estimated if not).
    pub(super) fn extent(self, row: LogicalRow, geometry: ListGeometry) -> f64 {
        match self {
            Self::Mounted(index) => row_extent(index, mounted_node(index, row), geometry),
            Self::Windowed(state) => row_extent(&state.rows, row, geometry),
        }
    }

    /// Natural start of mounted direct row `row`: logical in a windowed list, whose
    /// remembered extents outlive the mounted index's, else from the index.
    pub(super) fn node_start(self, row: NodeId, geometry: ListGeometry) -> f64 {
        match self {
            Self::Mounted(index) => row_start(index, row, geometry),
            Self::Windowed(state) => row_start(&state.rows, bound_row(state, row), geometry),
        }
    }

    /// Layout extent of mounted direct row `row`, from the same store as `node_start`.
    pub(super) fn node_extent(self, row: NodeId, geometry: ListGeometry) -> f64 {
        match self {
            Self::Mounted(index) => row_extent(index, row, geometry),
            Self::Windowed(state) => row_extent(&state.rows, bound_row(state, row), geometry),
        }
    }

    /// Logical rows of the list, shown or hidden.
    pub(super) fn count(self) -> u32 {
        match self {
            Self::Mounted(index) => row_u32(index.row_count()),
            Self::Windowed(state) => state.rows.count(),
        }
    }

    /// First positive logical row whose end is strictly after `point`, as
    /// [`ListRows::seek`] selects it, or `None` after all rows.
    pub(super) fn seek(self, point: f64, geometry: ListGeometry) -> Option<LogicalRow> {
        match self {
            Self::Mounted(index) => index
                .seek(point, geometry.gap, f64::from(geometry.start))
                .map(|node| {
                    index
                        .core_position(node)
                        .unwrap_or_else(|| unreachable!("seek names an indexed row"))
                })
                .map(|position| LogicalRow(row_u32(position))),
            Self::Windowed(state) => {
                state
                    .rows
                    .seek(point, geometry.gap, f64::from(geometry.start))
            }
        }
    }

    /// The node mounted at logical `row`, which the list holds: always one in a
    /// mounted list, `None` for an unmounted row of a windowed list.
    pub(super) fn node(self, row: LogicalRow) -> Option<NodeId> {
        match self {
            Self::Mounted(index) => index.logical_node(row),
            Self::Windowed(state) => state.binding.slot(row).map(|slot| {
                state
                    .binding
                    .node(slot)
                    .unwrap_or_else(|| unreachable!("bound slots name mounted nodes"))
            }),
        }
    }

    /// Whether row-metadata row `row` is shown, for `StickyState::synchronize_visibility`.
    /// Core validates a windowed list's metadata against its logical rows; a mounted
    /// list's metadata row past its children counts as shown.
    pub(super) fn metadata_visible(self, row: LogicalRow) -> bool {
        match self {
            Self::Mounted(index) => index
                .logical_node(row)
                .and_then(|id| index.row_info(id))
                .is_none_or(|info| info.0),
            Self::Windowed(state) => core_invariant(state.rows.row_info(row)).visible,
        }
    }
}

/// The node of logical `row` of a mounted list, which indexes every logical row.
pub(super) fn mounted_node(index: &RowIndex, row: LogicalRow) -> NodeId {
    index
        .logical_node(row)
        .unwrap_or_else(|| unreachable!("mounted lists index every logical row"))
}

pub(super) fn measured_bounds(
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

impl Renderer {
    /// Main-axis geometry of list `slot` from its laid-out box and current index, in
    /// logical points except where `ListGeometry` says otherwise.
    pub(super) fn list_geometry(&self, tree: &Tree, slot: Slot, scale: f32) -> ListGeometry {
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
        let style =
            crate::retained::overlay::effective(list_props, self.activity(state.id, list_props));
        let axis = config.axis;
        let gap = style.list_gap(axis).map_or(0.0, NonNegative::get);
        let extent = config.extent.get();
        let stride = extent + gap;
        let index = self.list_indices.get(self.nodes.get(slot).id);
        let count = self
            .lists
            .windowed
            .get(&state.id)
            .map_or_else(|| index.len(), |state| state.rows.visible_count() as usize);
        let length = (f64::from(start) + f64::from(end))
            + count_points(count) * extent
            + count_points(count.saturating_sub(1)) * gap;
        let estimated = matches!(index.mode, ExtentMode::Estimated(_));
        let length = match (estimated, self.lists.windowed.get(&state.id)) {
            (true, Some(windowed)) => windowed.rows.total(gap, f64::from(start), f64::from(end)),
            (true, None) => index.total(gap, f64::from(start), f64::from(end)),
            (false, _) => length,
        };
        let overscan = config
            .overscan
            .map_or(f64::from(viewport), dekto_core::Overscan::get);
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

    /// Logical offset of list `id`, whether its state is realized or dormant.
    pub(in crate::retained) fn list_offset(&self, id: NodeId) -> LogicalAxes {
        self.nodes
            .slot(id)
            .and_then(|slot| self.nodes.get(slot).scroll.as_deref())
            .or_else(|| self.dormant_scroll.get(&id).map(Box::as_ref))
            .map_or(LogicalAxes::ZERO, |scroll| scroll.logical_offset())
    }

    /// Natural start of mounted direct `row` of `list`, whose index is `index`; see
    /// `ModeRows::node_start`.
    pub(super) fn mounted_row_start(
        &self,
        list: NodeId,
        row: NodeId,
        index: &RowIndex,
        geometry: ListGeometry,
    ) -> f64 {
        ModeRows::of(index, self.lists.windowed.get(&list)).node_start(row, geometry)
    }

    /// Layout extent of mounted direct `row` of `list`: logical in a windowed list,
    /// whose remembered extents outlive the mounted index's, else from `index`.
    pub(super) fn mounted_row_extent(
        &self,
        list: NodeId,
        row: NodeId,
        index: &RowIndex,
        geometry: ListGeometry,
    ) -> f64 {
        ModeRows::of(index, self.lists.windowed.get(&list)).node_extent(row, geometry)
    }

    /// Logical row of mounted direct row `row` of list `list`: its binding in a
    /// windowed list, its core position otherwise (the row metadata's index space).
    pub(super) fn mounted_logical_row(&self, list: NodeId, row: NodeId) -> LogicalRow {
        self.lists.windowed.get(&list).map_or_else(
            || {
                let position = self
                    .list_indices
                    .find(list)
                    .and_then(|index| index.core_position(row))
                    .unwrap_or_else(|| unreachable!("mounted rows are indexed"));
                LogicalRow(row_u32(position))
            },
            |state| bound_row(state, row),
        )
    }

    /// Precise logical start and axis for a direct row crossing a list boundary.
    pub(in crate::retained) fn logical_row_start(
        &self,
        tree: &Tree,
        list: Slot,
        row: Slot,
    ) -> (bool, f64) {
        let geometry = self.list_geometry(tree, list, self.scale.unwrap_or(1.0));
        let index = self.list_indices.get(self.nodes.get(list).id);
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
}
