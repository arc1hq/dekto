//! The rows a list publishes to assistive technology, mounted, realized or not.

use super::geometry::{
    ListGeometry, device_position, list_cross, measured_bounds, row_extent, row_start,
};
use super::windowed::Windowed;
use super::{core_invariant, main_axis, row_props};
use crate::retained::Renderer;
use crate::retained::layout::{self};
use crate::retained::list_logical::LogicalRow;
use crate::retained::nodes::Slot;
use dekto_core::{NodeId, Tree};

impl Renderer {
    /// The direct rows list `slot` publishes to assistive technology, in visible order:
    /// every row intersecting the viewport, one more on each side, and the row holding
    /// `focused` wherever it is. Rows starting beyond the content length are never
    /// included; an empty viewport includes only the focused row. Costs one rank query
    /// for the realized window, one per row outside it and nothing per row count.
    ///
    /// The window's overscan rows are left out: the consumer filter drops every row
    /// outside a clipping list but the first on each side, so publishing them would
    /// cost a frame's work for nothing and hide the neighbours behind them.
    pub(in crate::retained) fn accessible_rows(
        &self,
        tree: &Tree,
        slot: Slot,
        focused: Option<NodeId>,
    ) -> AccessibleRows {
        let mut buffers = AccessibleRowBuffers::default();
        let visible = self.accessible_rows_into(tree, slot, focused, &mut buffers);
        AccessibleRows {
            visible,
            rows: buffers.rows,
        }
    }

    /// Publishes the same viewport geometry while retaining caller-owned allocations.
    pub(in crate::retained) fn accessible_rows_into(
        &self,
        tree: &Tree,
        slot: Slot,
        focused: Option<NodeId>,
        buffers: &mut AccessibleRowBuffers,
    ) -> usize {
        buffers.rows.clear();
        buffers.ranks.clear();
        #[cfg(test)]
        let capacity = buffers.capacity();
        let geometry = self.list_geometry(tree, slot, self.scale.unwrap_or(1.0));
        let state = self.nodes.get(slot);
        if let Some(logical) = self.lists.windowed.get(&state.id) {
            let visible =
                self.accessible_windowed_rows(tree, state.id, logical, geometry, focused, buffers);
            test_count!(buffers.growths, usize::from(buffers.capacity() > capacity));
            return visible;
        }
        let visible =
            self.accessible_mounted_rows(tree, slot, focused, geometry, &mut buffers.rows);
        test_count!(buffers.growths, usize::from(buffers.capacity() > capacity));
        visible
    }

    /// Validates a still-unmounted pin against current logical visibility and binding.
    pub(in crate::retained) fn pinned_placeholder(
        &self,
        list: NodeId,
        row: LogicalRow,
    ) -> Option<(Slot, crate::retained::list_sticky::StickyPlacement)> {
        let state = self.lists.windowed.get(&list)?;
        if state.binding.is_mounted(row) || !state.rows.row_info(row).is_ok_and(|info| info.visible)
        {
            return None;
        }
        let pin = self.list_indices.find(list)?.sticky_placement()?;
        (pin.row == row && pin.node.is_none()).then(|| {
            (
                self.nodes
                    .slot(list)
                    .unwrap_or_else(|| unreachable!("displayed list")),
                pin,
            )
        })
    }

    /// Reads section row identity, visibility prefixes and geometry without scanning siblings.
    pub(in crate::retained) fn section_accessibility(
        &self,
        slot: Slot,
    ) -> crate::retained::a11y::lists::SectionRows<'_> {
        let id = self.nodes.get(slot).id;
        crate::retained::a11y::lists::SectionRows {
            index: self.list_indices.get(id),
            logical: self.lists.windowed.get(&id).map(|state| &state.rows),
        }
    }

    fn accessible_mounted_rows(
        &self,
        tree: &Tree,
        slot: Slot,
        focused: Option<NodeId>,
        geometry: ListGeometry,
        rows: &mut Vec<AccessibleRow>,
    ) -> usize {
        let scale = self.scale.unwrap_or(1.0);
        let state = self.nodes.get(slot);
        let index = self.list_indices.get(state.id);
        let offset = main_axis(self.list_offset(state.id), geometry.axis);
        // `layout_list` realizes a run of consecutive visible ranks in order, so one
        // rank query places the whole window.
        let window = &state.children;
        let window_start = window
            .first()
            .map_or(0, |&row| index.rank(self.nodes.get(row).id));
        let span = if geometry.viewport <= 0.0 {
            0..0
        } else if geometry.estimated {
            let in_view = measured_bounds(
                index,
                ListGeometry {
                    overscan: 0.0,
                    ..geometry
                },
                offset,
            );
            in_view.start.saturating_sub(1)..in_view.end.saturating_add(1).min(geometry.count)
        } else {
            let (first, last) = geometry.rank_span(offset, 0.0);
            #[expect(clippy::cast_possible_truncation, reason = "bounded by the row count")]
            #[expect(clippy::cast_sign_loss, reason = "finite nonnegative ranks")]
            let (first, last) = (first as usize, last as usize);
            first.saturating_sub(1)..last.saturating_add(1).min(geometry.count)
        };
        let focused = focused
            .filter(|&row| {
                let visible = index.row_info(row).is_some_and(|(visible, _)| visible);
                debug_assert!(visible, "hiding a row clears focus inside it");
                visible
            })
            .map(|row| (index.rank(row), row))
            .filter(|(rank, _)| !span.contains(rank));
        rows.reserve(span.len() + 1);
        let mut publish = |rank: usize, known: Option<NodeId>| {
            let id = known
                .or_else(|| index.select(rank))
                .unwrap_or_else(|| unreachable!("ranks below the visible count select a row"));
            let position = row_start(index, id, geometry);
            if position >= geometry.length {
                return;
            }
            let realized = if geometry.estimated || index.sticky.is_some() {
                // Measured admission leaves holes, and a sticky island can precede
                // the window. Identity lookup still guarantees each slot names id.
                self.nodes.slot(id)
            } else {
                rank.checked_sub(window_start)
                    .and_then(|place| window.get(place))
                    .copied()
            };
            if let Some(row) = realized {
                debug_assert_eq!(id, self.nodes.get(row).id);
                rows.push(AccessibleRow {
                    id,
                    position: rank + 1,
                    layout: RowGeometry::Realized(row),
                });
                return;
            }
            let row_props = row_props(tree, id);
            let effective =
                crate::retained::overlay::effective(row_props, self.activity(id, row_props));
            let row_geometry = ListGeometry {
                extent: row_extent(index, id, geometry),
                ..geometry
            };
            rows.push(AccessibleRow {
                id,
                position: rank + 1,
                layout: RowGeometry::Estimated(row_geometry.row_placement(
                    &effective,
                    device_position(position, offset, scale),
                    scale,
                )),
            });
        };
        if let Some((rank, row)) = focused.filter(|&(rank, _)| rank < span.start) {
            publish(rank, Some(row));
        }
        for rank in span.clone() {
            publish(rank, None);
        }
        if let Some((rank, row)) = focused.filter(|&(rank, _)| rank >= span.end) {
            publish(rank, Some(row));
        }
        geometry.count
    }

    /// Selects logical viewport ranks and their immediate neighbours without walking
    /// collapsed rows or the mounted reservoir.
    fn accessible_windowed_rows(
        &self,
        tree: &Tree,
        list: NodeId,
        logical: &Windowed,
        geometry: ListGeometry,
        focused: Option<NodeId>,
        buffers: &mut AccessibleRowBuffers,
    ) -> usize {
        let AccessibleRowBuffers { rows, ranks, .. } = buffers;
        let offset = main_axis(self.list_offset(list), geometry.axis);
        let scale = self.scale.unwrap_or(1.0);
        let count = logical.rows.visible_count();
        let span = if geometry.viewport <= 0.0 || list_cross(geometry) <= 0.0 {
            0..0
        } else {
            let bounds =
                logical.point_range(geometry, offset, offset + f64::from(geometry.viewport));
            let rank_at = |row: u32| {
                if row == logical.rows.count() {
                    count
                } else {
                    core_invariant(logical.rows.rank(LogicalRow(row)))
                }
            };
            rank_at(bounds.start).saturating_sub(1)
                ..rank_at(bounds.end).saturating_add(1).min(count)
        };
        ranks.extend(span);
        if let Some(row) = focused.map(|id| {
            logical
                .identities
                .get(&id)
                .unwrap_or_else(|| unreachable!("focused direct rows are bound"))
        }) {
            let rank = core_invariant(logical.rows.rank(*row));
            if let Err(place) = ranks.binary_search(&rank) {
                ranks.insert(place, rank);
            }
        }
        rows.extend(ranks.iter().copied().filter_map(|rank| {
            let row = logical
                .rows
                .select(rank)
                .unwrap_or_else(|| unreachable!("visible ranks select a logical row"));
            let start = row_start(&logical.rows, row, geometry);
            if start >= geometry.length {
                return None;
            }
            let position = device_position(start, offset, scale);
            // Measured windowed rows (estimated mode) each take their own extent.
            let geometry = ListGeometry {
                extent: row_extent(&logical.rows, row, geometry),
                ..geometry
            };
            let mounted = logical.binding.slot(row).map(|slot| {
                logical
                    .binding
                    .node(slot)
                    .unwrap_or_else(|| unreachable!("mounted slots name live nodes"))
            });
            let (id, layout) = if let Some(id) = mounted {
                let layout = self.nodes.slot(id).map_or_else(
                    || {
                        let row_props = row_props(tree, id);
                        let effective = crate::retained::overlay::effective(
                            row_props,
                            self.activity(id, row_props),
                        );
                        RowGeometry::Estimated(geometry.row_placement(&effective, position, scale))
                    },
                    RowGeometry::Realized,
                );
                (id, layout)
            } else {
                (
                    list,
                    RowGeometry::Placeholder {
                        row,
                        placement: geometry.row_placement(
                            &dekto_core::Style::default(),
                            position,
                            scale,
                        ),
                    },
                )
            };
            Some(AccessibleRow {
                id,
                position: rank as usize + 1,
                layout,
            })
        }));
        count as usize
    }
}

/// Caller-owned viewport storage retained between selection paint recordings.
#[derive(Default)]
pub(in crate::retained) struct AccessibleRowBuffers {
    pub(in crate::retained) rows: Vec<AccessibleRow>,
    ranks: Vec<u32>,
    #[cfg(test)]
    pub(in crate::retained) growths: usize,
}

#[cfg(test)]
impl AccessibleRowBuffers {
    /// Counts retained row/rank slots so tests detect fresh recording allocations.
    pub(in crate::retained) fn capacity(&self) -> usize {
        self.rows.capacity() + self.ranks.capacity()
    }
}

/// What a list publishes to assistive technology; see `Renderer::accessible_rows`.
pub(in crate::retained) struct AccessibleRows {
    /// Visible rows, hidden ones excluded.
    pub(in crate::retained) visible: usize,
    /// Published rows in visible order.
    pub(in crate::retained) rows: Vec<AccessibleRow>,
}

/// One direct row a list publishes.
pub(in crate::retained) struct AccessibleRow {
    pub(in crate::retained) id: NodeId,
    /// One-based visible rank: hidden rows before it do not count.
    pub(in crate::retained) position: usize,
    pub(in crate::retained) layout: RowGeometry,
}

/// Where a published row's geometry comes from.
pub(in crate::retained) enum RowGeometry {
    /// The row is in the realized window, laid out with its whole subtree.
    Realized(Slot),
    /// An unmounted logical row, with no core identity or semantic subtree.
    Placeholder {
        row: LogicalRow,
        placement: layout::Placement,
    },
    /// The row has no layout. Its box comes from index arithmetic, in device pixels
    /// relative to the list's border box, exactly where `layout_list` would place it.
    Estimated(layout::Placement),
}
