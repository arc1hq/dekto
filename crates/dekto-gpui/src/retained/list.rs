//! Fixed and intrinsically measured row windows with keyed scroll anchoring.
//! Geometry never walks omitted rows.
//!
//! This file holds the helpers every part shares; each child module is one part of the
//! list: `geometry`, `admission`, the layout `pass` with its `fixed`, `measured` and
//! `windowed_measured` placements, `windowed` state, `indices`, `membership`,
//! `restore`, `scroll`, `reveal`, `sticky`, `traversal`, `accessibility` and
//! `reorder`. `state` owns the containers.
use super::list_anchor::Shape;
use super::list_index::ExtentMode;
use super::list_logical::LogicalRow;
use super::nodes::Slot;
use super::scroll::LogicalAxes;
use super::{live, props};
use dekto_core::{ListAxis, NodeId, NodeRef, Tree};
use windowed::Windowed;

pub(super) use super::list_index::RowIndex;
pub(super) use accessibility::{AccessibleRow, AccessibleRowBuffers, AccessibleRows, RowGeometry};
pub(super) use emptied::Showing;
pub(super) use reorder::{REORDER_LINE, ReorderGap};
pub(super) use state::{ListIndices, Lists};
pub(super) use sticky::ListReveal;

mod accessibility;
mod admission;
mod emptied;
mod fixed;
mod geometry;
mod indices;
mod measured;
mod membership;
mod pass;
mod reorder;
mod restore;
mod reveal;
mod scroll;
mod state;
mod sticky;
mod traversal;
mod windowed;
mod windowed_measured;

#[cfg(any(test, feature = "test-support"))]
#[derive(Clone, Copy, Default)]
/// Deterministic work for measurement invalidation assertions and benchmarks.
pub(crate) struct MeasurementCounters {
    /// Completed intrinsic row computations.
    pub(crate) list_measurements: u64,
    /// Changed core ancestors visited, deduplicated within each batch.
    pub(crate) measurement_ancestors: u64,
    /// Core children read by the renderer.
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "benchmarks read only computation counts")
    )]
    pub(crate) child_reads: u64,
}

fn live_axis(tree: &Tree, id: NodeId) -> ListAxis {
    list_config(live(tree, id)).axis
}

/// Logical row of mounted direct row `id` of a windowed list.
fn bound_row(state: &Windowed, id: NodeId) -> LogicalRow {
    *state
        .identities
        .get(&id)
        .unwrap_or_else(|| unreachable!("core children are bound"))
}

/// Whether a windowed list's rows take measured extents (an estimate) or the declared fixed extent.
fn measured_extent(extent: dekto_core::ListExtent) -> bool {
    matches!(extent, dekto_core::ListExtent::Estimated(_))
}

fn core_invariant<T, E: std::fmt::Display>(result: Result<T, E>) -> T {
    result.unwrap_or_else(|error| unreachable!("core validates logical rows at batch end: {error}"))
}

/// A list row position, rank or count from core as the `u32` of logical rows. Exact:
/// core caps a list's rows below 2^24, and every caller passes a value bounded by
/// one list's row count.
pub(super) fn row_u32(value: usize) -> u32 {
    u32::try_from(value).unwrap_or_else(|_| unreachable!("core caps list rows below 2^24"))
}

/// The list declaration of `node`, which declares one: callers pass a declared list
/// (indexed, windowed, realized or laid out), and `prepare_list_membership` forgets a
/// list in the commit that drops its declaration.
fn list_config(node: NodeRef<'_>) -> &dekto_core::ListConfig {
    props(node)
        .and_then(|props| props.list.as_deref())
        .unwrap_or_else(|| unreachable!("declared lists have a list config"))
}

/// The props of live list row `id`: a row has a layout role, and every node with one
/// except the root is an element with props.
fn row_props(tree: &Tree, id: NodeId) -> &dekto_core::Props {
    props(live(tree, id)).unwrap_or_else(|| unreachable!("list rows are elements"))
}

/// The scroll state of realized list `slot`: `scroll_axes` gives every node that
/// declares `list` a scroll axis, so its slot always has one.
fn list_scroll(nodes: &super::nodes::Nodes, slot: Slot) -> super::scroll::ScrollState {
    nodes
        .get(slot)
        .scroll
        .as_deref()
        .copied()
        .unwrap_or_else(|| unreachable!("lists scroll"))
}

/// `list_scroll` for an edit.
fn list_scroll_mut(nodes: &mut super::nodes::Nodes, slot: Slot) -> &mut super::scroll::ScrollState {
    nodes
        .get_mut(slot)
        .scroll
        .as_deref_mut()
        .unwrap_or_else(|| unreachable!("lists scroll"))
}

/// Exclusive native interpretation of a validated list declaration.
fn list_mode(node: NodeRef<'_>) -> ExtentMode {
    match list_config(node).extent {
        dekto_core::ListExtent::Fixed(value) => ExtentMode::Fixed(value.get()),
        dekto_core::ListExtent::Estimated(value) => ExtentMode::Estimated(value.get()),
    }
}

/// How a commit that removes list `id`'s anchor row restores its offset, from the
/// list's current declaration.
fn list_shape(tree: &Tree, id: NodeId) -> Shape {
    Shape::of(
        props(live(tree, id))
            .and_then(|props| props.list.as_deref())
            .is_some_and(|config| config.outline),
    )
}

fn main_axis(offset: LogicalAxes, axis: ListAxis) -> f64 {
    match axis {
        ListAxis::Horizontal => offset.x,
        ListAxis::Vertical => offset.y,
    }
}

fn along(axis: ListAxis, points: f64) -> LogicalAxes {
    match axis {
        ListAxis::Horizontal => LogicalAxes { x: points, y: 0.0 },
        ListAxis::Vertical => LogicalAxes { x: 0.0, y: points },
    }
}

/// The direct row of `list` that holds `target`, if `list` holds it at all.
fn list_row_of(tree: &Tree, list: NodeId, target: Option<NodeId>) -> Option<NodeId> {
    let mut child = live(tree, target?);
    while let Some(parent) = child.parent() {
        if parent.id() == list {
            return Some(child.id());
        }
        child = parent;
    }
    None
}

#[cfg(test)]
mod measurement_tests {
    use super::admission::RowWorkBudget;
    use super::geometry::device_position;
    use dekto_core::NodeId;

    #[test]
    fn distant_row_positions_subtract_before_narrowing() {
        for scale in [1.0, 1.25, 2.0] {
            for prefix in [25_000_000.0, 281_474_976_710_600.0] {
                assert_eq!(
                    device_position(prefix + 0.25, prefix, scale).to_bits(),
                    (0.25 * scale).to_bits()
                );
            }
        }
    }

    #[test]
    fn surface_tokens_are_shared_and_admission_is_per_list() -> Result<(), dekto_core::ValueError> {
        let mut budget = RowWorkBudget::default();
        for index in 0..512 {
            assert!(budget.admit(NodeId::new(1)?, NodeId::new(index + 10)?));
        }
        assert!(!budget.admit(NodeId::new(1)?, NodeId::new(999)?));
        assert!(budget.admit(NodeId::new(2)?, NodeId::new(999)?));
        for _ in 0..32 {
            assert!(budget.take());
        }
        assert!(!budget.take());
        assert!(!budget.take());
        Ok(())
    }
}

#[cfg(test)]
mod geometry_tests;

#[cfg(test)]
mod sticky_tests;

#[cfg(test)]
mod placement_memo_tests;

#[cfg(test)]
mod oracle_tests;

#[cfg(test)]
pub(crate) mod debug_tests;
