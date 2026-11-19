//! A window's first mount sizes the renderer's derived storage once instead of growing it
//! by doubling, and sizes it only for nodes that get derived state.
//!
//! This binary holds one test so the counting allocator sees no concurrent test.
//! Taffy 0.15 sizes its per-node arrays only at construction. Before the renderer rebuilt
//! its root-only layout tree, and reserved its node arena, for the nodes a commit
//! creates, a first mount grew those arrays by doubling: each growth that moved a block
//! copied every node record made so far (Taffy's is about 1.3 KB).
// Marks every item as test code for clippy; integration tests always build with cfg(test).
#![cfg(test)]
use stats_alloc::{INSTRUMENTED_SYSTEM, Region, StatsAlloc};
use std::alloc::System;
use tansy_gpui::{
    headless::Headless,
    shapes::{self, Labels, Shape},
};

#[global_allocator]
static ALLOCATOR: &StatsAlloc<System> = &INSTRUMENTED_SYSTEM;

type TestResult = Result<(), Box<dyn std::error::Error>>;

const NODES: usize = 8_192;
/// Reallocation growth allowed per mounted node. Measured at 8,192 siblings: about
/// 1,120 bytes with the arena and layout tree presized (core's slot arena, per-commit
/// queues and GPUI's frame buffers still grow), about 2,440 bytes without.
const REALLOCATED_PER_NODE: usize = 1_536;
/// Reallocation growth allowed for one insert right after the mount, per mounted node.
/// Measured at 8,192 siblings: about 1,050 bytes per node (8.6 MB) once presized storage
/// rounds up to a power of two; storage outside the renderer (core's arena, GPUI's
/// frame buffers) can still double here. An exact-fit reserve doubles the layout tree
/// and node arena too, about 2,060 bytes per node (16.9 MB).
const INSERT_REALLOCATED_PER_NODE: usize = 1_536;
const ROWS: usize = 20_000;
/// Heap growth allowed per row for mounting a list whose rows are left unrealised.
/// Measured: about 450 bytes per row; sizing derived storage for every row, as if each
/// were realised, costs about 4 KB per row.
const LIVE_PER_ROW: usize = 1_024;

fn live(stats: stats_alloc::Stats) -> Result<i64, std::num::TryFromIntError> {
    Ok(i64::try_from(stats.bytes_allocated)? - i64::try_from(stats.bytes_deallocated)?)
}

#[test]
fn first_mount_sizes_derived_storage_once() -> TestResult {
    let mut window = Headless::new()?;
    // A frame before the first commit: the rebuilt layout root must replace one that
    // has already been laid out.
    window.render_pass();
    let mounted = shapes::mount_labelled(Shape::Siblings, NODES, window.root(), Labels::Repeated)?;
    window.handle().submit(mounted.batch.clone())?;
    let region = Region::new(ALLOCATOR);
    window.apply_next()?;
    let reallocated = region.change().bytes_reallocated;
    let limit = isize::try_from(NODES * REALLOCATED_PER_NODE)?;
    assert!(
        reallocated <= limit,
        "first mount grew blocks by {reallocated} bytes, more than {limit}"
    );
    // The mount is laid out under the rebuilt root, and a later commit, which keeps the
    // populated tree, leaves the geometry as it was.
    let label = mounted.label;
    let paragraph = window
        .inspect(|tree| {
            tree.get(label)
                .and_then(tansy_core::NodeRef::parent)
                .map(tansy_core::NodeRef::id)
        })
        .ok_or("the label has a paragraph")?;
    let bounds = window
        .painted_bounds(paragraph)
        .ok_or("the paragraph is painted")?;
    assert!(
        bounds.width > 0.0 && bounds.height > 0.0,
        "laid-out text: {bounds:?}"
    );
    window.handle().submit(shapes::recolour(&mounted, 1))?;
    window.apply_next()?;
    assert_eq!(window.painted_bounds(paragraph), Some(bounds));

    // Presized storage keeps slack, as doubling would have: the first node created after
    // the mount must not grow, and so copy, every node record made by the mount.
    let inserted = shapes::node(NODES * 8)?;
    window.handle().submit(tansy_core::Batch {
        version: tansy_core::PROTOCOL_VERSION,
        ops: vec![
            tansy_core::Op::Create {
                id: inserted,
                kind: tansy_core::Kind::View(tansy_core::Props::default()),
            },
            tansy_core::Op::Append {
                parent: window.root(),
                child: inserted,
            },
        ],
    })?;
    let region = Region::new(ALLOCATOR);
    window.apply_next()?;
    let reallocated = region.change().bytes_reallocated;
    assert!(
        reallocated <= isize::try_from(NODES * INSERT_REALLOCATED_PER_NODE)?,
        "one insert after the mount grew blocks by {reallocated} bytes"
    );

    // Rows a list leaves unrealised get no derived state, so none is reserved for them.
    let mut list_window = Headless::new()?;
    let list = shapes::list(ROWS, list_window.root(), 0)?;
    let first_row = *list.rows.first().ok_or("the list has rows")?;
    let region = Region::new(ALLOCATOR);
    for batch in list.batches {
        list_window.handle().submit(batch)?;
        list_window.apply_next()?;
    }
    let grown = live(region.change())?;
    let limit = i64::try_from(ROWS * LIVE_PER_ROW)?;
    assert!(
        grown <= limit,
        "mounting {ROWS} unrealised rows grew the heap by {grown} bytes, more than {limit}"
    );
    assert!(
        list_window.painted_bounds(first_row).is_some(),
        "the list realises its first rows"
    );
    Ok(())
}
