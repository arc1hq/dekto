//! Sticky section headers: selecting and placing the pinned header, admitting it,
//! and the reveal that keeps a row clear of it.

use super::admission::MAX_ADMITTED_ROWS;
use super::geometry::{
    ListGeometry, device_position, list_cross, logical_extent, logical_start, row_extent, row_start,
};
use super::windowed::Windowed;
use super::{RowIndex, core_invariant, list_config, list_row_of, row_props, row_u32};
use crate::retained::layout::{self};
use crate::retained::list_logical::LogicalRow;
use crate::retained::{Renderer, live};
use dekto_core::{NodeId, Tree};
use std::collections::HashSet;

/// How a reveal moves one list along its main axis.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(in crate::retained) enum ListReveal {
    /// Scroll to this logical offset; the current one when the target is in view.
    Offset(f64),
    /// The target lies in the header pinned at the current offset, presented
    /// `translation` logical points after its natural position. The offset stays, so
    /// the header is never scrolled back to its natural position.
    Pinned { translation: f64 },
}

/// The rule every reveal shares without sticky headers: a span that starts before
/// the viewport or is longer than it aligns its start, one that ends after it its end.
fn natural_reveal(start: f64, end: f64, current: f64, viewport: f64) -> f64 {
    if start < current || end - start > viewport {
        start
    } else if end > current + viewport {
        end - viewport
    } else {
        current
    }
}

/// Main-axis leading coordinate and length of a placement's clipped occupancy.
pub(super) fn occupied_main(
    placement: crate::retained::list_sticky::StickyPlacement,
    horizontal: bool,
) -> (f64, f64) {
    let occupied = placement.occupied;
    if horizontal {
        (occupied.x, occupied.width)
    } else {
        (occupied.y, occupied.height)
    }
}

impl Renderer {
    pub(super) fn update_sticky(
        &mut self,
        tree: &Tree,
        id: NodeId,
        geometry: ListGeometry,
        offset: f64,
        scale: f32,
    ) {
        if let Some(placed) = self.lists.placements.placed.get(&id)
            && self
                .list_indices
                .find(id)
                .is_some_and(|index| index.sticky.is_some())
            && let Some(inputs) = self.placement_inputs(tree, id, geometry, offset)
            && placed.inputs == inputs
        {
            // Row work and remembered-extent eviction invalidate this same memo.
            // Reuse only within its pass; geometry, metadata, offset and revision
            // are all part of the inputs, including changes hidden by clipping.
            #[cfg(test)]
            self.verify_skipped_sticky(tree, id, geometry, offset, scale);
            return;
        }
        self.compute_sticky(tree, id, geometry, offset, scale);
    }

    pub(super) fn compute_sticky(
        &mut self,
        tree: &Tree,
        id: NodeId,
        geometry: ListGeometry,
        offset: f64,
        scale: f32,
    ) {
        let metadata = &list_config(live(tree, id)).row_metadata;
        let index = self.list_indices.get_mut(id);
        crate::retained::list_sticky::StickyState::synchronize(&mut index.sticky, metadata);
        let Some(mut state) = index.sticky.take() else {
            return;
        };
        let previous = state.placement;
        state.placement = sticky_placement(
            &mut state.index,
            index,
            self.lists.windowed.get(&id),
            geometry,
            offset,
            scale,
        );
        if let Some(placement) = state.placement.as_mut()
            && let Some(node) = placement.node
        {
            let row_props = row_props(tree, node);
            let effective =
                crate::retained::overlay::effective(row_props, self.activity(node, row_props));
            let (before, after) = layout::cross_margins(effective.margin, geometry.horizontal);
            placement.clip_cross(
                before,
                after,
                f64::from(list_cross(geometry) / scale),
                geometry.sticky_clip(scale),
                geometry.horizontal,
            );
        }
        if let (Some(previous), Some(current)) = (previous, state.placement.as_mut()) {
            let mut unready = previous;
            unready.ready = false;
            if unready == *current {
                current.ready = previous.ready;
            }
        }
        self.list_indices.get_mut(id).sticky = Some(state);
    }

    /// A measured pin is ready only after its ordinary budgeted layout succeeds.
    pub(super) fn refresh_measured_sticky(&mut self, id: NodeId) {
        let ready = self
            .list_indices
            .find(id)
            .and_then(RowIndex::sticky_placement)
            .and_then(|placement| placement.node)
            .is_some_and(|node| {
                let index = self.list_indices.get(id);
                index.measured(node)
                    && self
                        .nodes
                        .slot(node)
                        .is_some_and(|row| !self.layout.dirty(self.nodes.get(row).layout))
                    && self.nodes.slot(id).is_some_and(|list| {
                        self.nodes
                            .slot(node)
                            .is_some_and(|row| self.nodes.get(list).children.contains(&row))
                    })
            });
        if let Some(placement) = self
            .list_indices
            .find_mut(id)
            .and_then(|index| index.sticky.as_mut())
            .and_then(|state| state.placement.as_mut())
        {
            placement.ready = ready;
        }
    }

    pub(super) fn admit_fixed_sticky(
        &mut self,
        tree: &Tree,
        id: NodeId,
        geometry: ListGeometry,
        offset: f64,
        scale: f32,
        desired: Vec<(NodeId, f32)>,
    ) -> Vec<(NodeId, f32)> {
        let index = self.list_indices.get(id);
        if index.sticky.is_none() {
            return desired;
        }
        let pin = index
            .sticky_placement()
            .and_then(|placement| placement.node);
        let focus = list_row_of(tree, id, self.focus.reveal.or(self.focus.revealed));
        let already_admitted = self
            .lists
            .row_work
            .admitted
            .get(&id)
            .map_or(0, HashSet::len);
        if desired.len() + already_admitted <= MAX_ADMITTED_ROWS - 2 {
            // fixed_desired is already unique and in core order. Only the two
            // priority pins can duplicate it; avoid a second deduplication set
            // and sorting all rows.
            #[cfg(test)]
            let reference =
                self.fast_admission_reference(tree, id, geometry, offset, scale, &desired);
            let index = self.list_indices.get(id);
            let mut admitted = desired;
            for row in focus.into_iter().chain(pin) {
                let position = admitted
                    .binary_search_by_key(&index.core_position(row), |&(node, _)| {
                        index.core_position(node)
                    });
                if let Err(position) = position {
                    let start = self.mounted_row_start(id, row, index, geometry);
                    admitted.insert(position, (row, device_position(start, offset, scale)));
                }
            }
            // The conservative fit check includes every previously admitted row,
            // so the union cannot hit the cap, regardless of overlap or priority.
            self.lists
                .row_work
                .admitted
                .entry(id)
                .or_default()
                .extend(admitted.iter().map(|&(row, _)| row));
            #[cfg(test)]
            assert_eq!(
                admitted, reference,
                "fast admission must match viewport-first admission"
            );
            return admitted;
        }
        self.admit_fixed_sticky_prioritized(tree, id, geometry, offset, scale, desired)
    }

    pub(super) fn admit_fixed_sticky_prioritized(
        &mut self,
        tree: &Tree,
        id: NodeId,
        geometry: ListGeometry,
        offset: f64,
        scale: f32,
        desired: Vec<(NodeId, f32)>,
    ) -> Vec<(NodeId, f32)> {
        let index = self.list_indices.get(id);
        let pin = index
            .sticky_placement()
            .and_then(|placement| placement.node);
        let focus = list_row_of(tree, id, self.focus.reveal.or(self.focus.revealed));
        let mut admitted = Vec::new();
        let mut seen = HashSet::new();
        for row in focus.into_iter().chain(pin) {
            if seen.insert(row) && self.lists.row_work.admit(id, row) {
                let position = self.mounted_row_start(id, row, index, geometry);
                admitted.push((row, device_position(position, offset, scale)));
            }
        }
        for entry in desired {
            if seen.insert(entry.0) && self.lists.row_work.admit(id, entry.0) {
                admitted.push(entry);
            }
        }
        // Preserve ordinary tree/paint order. Sticky translation is consumed only
        // by later presentation stages, never written into the row's Taffy layout.
        admitted.sort_unstable_by_key(|&(row, _)| index.core_position(row));
        admitted
    }

    /// Offset that reveals main-axis span `[start, end)` of logical `row` of list `id`
    /// (row-prefix coordinates) from offset `current`.
    ///
    /// Without row metadata this is exactly the natural rule. With it, the header
    /// pinned at a candidate offset reserves its clipped occupied leading length:
    /// the target must start at or after the header's trailing edge. Each candidate
    /// recomputes the header that applies at *that* offset (current, end-aligned,
    /// leading-aligned), so a reveal across a section boundary uses the proposed
    /// position's header. The leading-aligned offset is closed form inside the
    /// target's section `h`: `start - padding_start - extent(h)`, where `h` pins at
    /// origin zero because the next boundary starts after the target. At most three
    /// placement evaluations, each O(log H + log N); never a walk across headers.
    /// A target inside the pinned header keeps the offset (`Pinned`); a header that
    /// fills the viewport leaves the natural leading alignment, with no claim that the
    /// target becomes visible.
    #[expect(clippy::too_many_arguments, reason = "distinct reveal inputs")]
    pub(super) fn sticky_reveal(
        &mut self,
        tree: &Tree,
        id: NodeId,
        geometry: ListGeometry,
        row: LogicalRow,
        start: f64,
        end: f64,
        current: f64,
    ) -> ListReveal {
        #[cfg(feature = "test-support")]
        let reveal_work = crate::headless::RevealWork::default();
        let viewport = f64::from(geometry.viewport);
        let natural = natural_reveal(start, end, current, viewport);
        let metadata = &list_config(live(tree, id)).row_metadata;
        let index = self.list_indices.get_mut(id);
        // A commit may have replaced the table since the last placement; synchronizing
        // here is the same identity check `update_sticky` repeats after the reveal.
        crate::retained::list_sticky::StickyState::synchronize(&mut index.sticky, metadata);
        let Some(mut sticky) = index.sticky.take() else {
            return ListReveal::Offset(natural);
        };
        let index = self.list_indices.get(id);
        let windowed = self.lists.windowed.get(&id);
        let scale = self.scale.unwrap_or(1.0);
        let padding_start = f64::from(geometry.start);
        let marker = sticky.index.active(row);
        let mut at = |offset: f64| {
            #[cfg(feature = "test-support")]
            reveal_work.placement();
            sticky_placement(&mut sticky.index, index, windowed, geometry, offset, scale)
        };
        // First point at or after which a target is not under another row's header.
        let usable = |placement: Option<crate::retained::list_sticky::StickyPlacement>,
                      offset: f64| {
            placement
                .filter(|placement| placement.row != row)
                .map(|placement| occupied_main(placement, geometry.horizontal))
                .filter(|&(_, length)| length > 0.0)
                .map_or(offset, |(leading, length)| {
                    offset + padding_start + leading + length
                })
        };
        let now = at(current);
        let reveal = if let Some(pinned) = now.filter(|placement| {
            placement.row == row && occupied_main(*placement, geometry.horizontal).1 > 0.0
        }) {
            ListReveal::Pinned {
                translation: current + padding_start + pinned.origin
                    - logical_start(index, windowed, row, geometry),
            }
        } else if start >= usable(now, current) && end <= current + viewport {
            ListReveal::Offset(current)
        } else {
            let leading = match marker {
                // The marker itself: its natural start is its pinned origin.
                Some(marker) if marker == row => {
                    logical_start(index, windowed, row, geometry) - padding_start
                }
                Some(marker) => {
                    let extent = logical_extent(index, windowed, marker, geometry);
                    let aligned = start - padding_start - extent;
                    // Verifies the closed form: a hidden, empty or viewport-filling
                    // header cannot reserve space, so the natural alignment remains.
                    if padding_start + extent < viewport
                        && at(aligned).is_some_and(|placement| placement.row == marker)
                    {
                        aligned
                    } else {
                        start
                    }
                }
                None => start,
            };
            if start < usable(now, current) {
                ListReveal::Offset(leading)
            } else {
                let trailing = end - viewport;
                if start >= usable(at(trailing), trailing) {
                    ListReveal::Offset(trailing)
                } else {
                    ListReveal::Offset(leading)
                }
            }
        };
        self.list_indices.get_mut(id).sticky = Some(sticky);
        reveal
    }
}

/// Maps a point to the last logical start that has reached it, including hidden
/// boundaries and the last row when trailing padding extends beyond all row ends.
fn sticky_leading_row(
    index: &RowIndex,
    windowed: Option<&Windowed>,
    geometry: ListGeometry,
    edge: f64,
) -> Option<LogicalRow> {
    let leading = windowed
        .map_or_else(
            || {
                index
                    .seek(edge, geometry.gap, f64::from(geometry.start))
                    .map(|node| {
                        index
                            .core_position(node)
                            .unwrap_or_else(|| unreachable!("seek names an indexed row"))
                    })
                    .map(|position| LogicalRow(row_u32(position)))
            },
            |state| {
                state
                    .rows
                    .seek(edge, geometry.gap, f64::from(geometry.start))
            },
        )
        .or_else(|| {
            let count =
                windowed.map_or_else(|| row_u32(index.row_count()), |state| state.rows.count());
            count.checked_sub(1).map(LogicalRow)
        })?;
    let leading_start = windowed.map_or_else(
        || {
            row_start(
                index,
                index
                    .logical_node(leading)
                    .unwrap_or_else(|| unreachable!("seek row")),
                geometry,
            )
        },
        |state| row_start(&state.rows, leading, geometry),
    );
    if leading_start > edge {
        leading.0.checked_sub(1).map(LogicalRow)
    } else {
        Some(leading)
    }
}

pub(super) fn sticky_placement(
    sticky: &mut crate::retained::list_sticky::StickyIndex,
    index: &RowIndex,
    windowed: Option<&Windowed>,
    geometry: ListGeometry,
    offset: f64,
    scale: f32,
) -> Option<crate::retained::list_sticky::StickyPlacement> {
    #[cfg(feature = "test-support")]
    let _selection_work = crate::retained::list_sticky::SelectionWork::begin();
    if geometry.viewport <= 0.0 || list_cross(geometry) <= 0.0 {
        return None;
    }
    let edge = offset + f64::from(geometry.start);
    let leading = sticky_leading_row(index, windowed, geometry, edge)?;
    let interval = sticky.interval(leading)?;
    let row = interval.row;
    let node = windowed.map_or_else(
        || index.logical_node(row),
        |state| {
            state.binding.slot(row).map(|slot| {
                state
                    .binding
                    .node(slot)
                    .unwrap_or_else(|| unreachable!("bound slots name mounted nodes"))
            })
        },
    );
    let (visible, natural, extent) = windowed.map_or_else(
        || {
            let node = node.unwrap_or_else(|| unreachable!("validated mounted metadata"));
            (
                index
                    .row_info(node)
                    .unwrap_or_else(|| unreachable!("logical nodes are indexed"))
                    .0,
                row_start(index, node, geometry),
                row_extent(index, node, geometry),
            )
        },
        |state| {
            (
                core_invariant(state.rows.row_info(row)).visible,
                row_start(&state.rows, row, geometry),
                row_extent(&state.rows, row, geometry),
            )
        },
    );
    sticky.set_drawable(row, visible && extent > 0.0);
    if !visible || extent <= 0.0 || natural > edge {
        return None;
    }
    let next = interval.next.map(|next| {
        windowed.map_or_else(
            || {
                row_start(
                    index,
                    index
                        .logical_node(next)
                        .unwrap_or_else(|| unreachable!("validated metadata")),
                    geometry,
                )
            },
            |state| row_start(&state.rows, next, geometry),
        )
    });
    let origin = crate::retained::list_sticky::sticky_origin(
        natural - f64::from(geometry.start),
        offset,
        extent,
        next.map(|start| start - f64::from(geometry.start)),
    );
    Some(crate::retained::list_sticky::StickyPlacement::fixed(
        row,
        node,
        origin,
        extent,
        geometry.sticky_clip(scale),
        f64::from(list_cross(geometry) / scale),
        geometry.horizontal,
    ))
}
