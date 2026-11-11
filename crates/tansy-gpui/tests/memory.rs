//! Live heap bytes return to a bounded baseline across mount, update, unmount cycles.
//!
//! This binary holds one test so the counting allocator sees no concurrent test.
//! Retained at high-water capacity and reused, not grown, once warm: the core tree's
//! slot arena, identity map and free list; the renderer's node arena, Taffy's slot maps,
//! scroll registry and per-frame scratch buffers; GPUI's scene buffers and element
//! arena. GPUI's line layout cache keeps only layouts used in the last two frames, so two
//! frames after an unmount it holds none of the old tree's text.
//!
//! Each cycle runs two workloads: a 5,000-node app mounted, updated and unmounted, then
//! a 1,500-row scroll list whose rows have hover and pressed overlays mounted, scrolled
//! under a moving pointer that hovers, presses and releases rows, and unmounted.
//!
//! Warm-up takes one cycle: the first remount grows the heap by about 0.4 MB while hash
//! maps settle after mass removal, and every later cycle is within 512 bytes of it.
//! Before `Tree::apply` stopped reserving arena room that its free slots cover, the
//! first remount of the app alone also grew core's slot arena by about 2.4 MB, and the
//! app-only cycle needed two cycles to settle.
use stats_alloc::{INSTRUMENTED_SYSTEM, StatsAlloc};
use std::alloc::System;
use tansy_core::{Batch, NodeId, NodeRef, Op, PROTOCOL_VERSION};
use tansy_gpui::{
    headless::Headless,
    shapes::{self, Labels, RowOverlays, Shape},
};

#[global_allocator]
static ALLOCATOR: &StatsAlloc<System> = &INSTRUMENTED_SYSTEM;

type TestResult = Result<(), Box<dyn std::error::Error>>;

const NODES: usize = 5_000;
const ROWS: usize = 1_500;
/// Identities each cycle consumes: the app's (plus its spare label) and the list's.
const STRIDE: usize = NODES + 8 + 3 * ROWS + 2;
const SCROLLS: usize = 32;
const CYCLES: usize = 8;
/// Cycles before the baseline is taken; see the module documentation.
const WARMUP: usize = 1;
const UPDATES: usize = 64;
/// Growth allowed after warm-up. Measured growth is tens of bytes per cycle; the slack
/// absorbs hash-map tombstone rehashing and stays far below one mounted tree (megabytes).
const SLACK_BYTES: i64 = 64 * 1024;

// `stats_alloc` already folds each reallocation's size change into the allocated or
// deallocated totals; `bytes_reallocated` repeats it and must not be added again.
fn live_bytes() -> i64 {
    let stats = ALLOCATOR.stats();
    let allocated = i64::try_from(stats.bytes_allocated).unwrap_or(i64::MAX);
    let freed = i64::try_from(stats.bytes_deallocated).unwrap_or(i64::MAX);
    allocated - freed
}

fn commit(window: &mut Headless, batch: Batch) -> TestResult {
    window.handle().submit(batch)?;
    window.apply_next()?;
    Ok(())
}

fn unmount(window: &mut Headless) -> TestResult {
    let root = window.root();
    let children: Vec<NodeId> = window.inspect(|tree| {
        tree.get(root)
            .map(|root| root.children().map(NodeRef::id).collect())
            .unwrap_or_default()
    });
    let mut ops: Vec<Op> = children
        .iter()
        .map(|&child| Op::Remove {
            parent: root,
            child,
        })
        .collect();
    ops.extend(children.iter().map(|&id| Op::Destroy { id }));
    commit(
        window,
        Batch {
            version: PROTOCOL_VERSION,
            ops,
        },
    )
}

/// Mounts the scroll list at identity offset `base` and scrolls it under a pointer that
/// hovers a different row each time and presses and releases some of them. Returns the
/// scroll container.
fn scroll_with_hover(
    window: &mut Headless,
    base: usize,
) -> Result<NodeId, Box<dyn std::error::Error>> {
    let shapes::ScrollList {
        batches, viewport, ..
    } = shapes::hover_list(ROWS, window.root(), base, &RowOverlays::paint_only())?;
    for batch in batches {
        commit(window, batch)?;
    }
    let bounds = window
        .painted_bounds(viewport)
        .ok_or("scroll list was not painted")?;
    for scroll in 0..SCROLLS {
        let delta = if scroll % 4 == 3 { 90.0 } else { -60.0 };
        // Hover a different row each time, and press and release some of them.
        let step = f32::from(u8::try_from(scroll % 16)?);
        let pointer = (bounds.x + 20.0, bounds.y + 10.0 + 25.0 * step);
        window.move_pointer(pointer);
        if scroll % 3 == 0 {
            window.press_down(pointer);
        }
        window.scroll_at(pointer, 0.0, delta);
        if scroll % 3 == 0 {
            window.release(pointer);
        }
    }
    if window.hovered().is_empty() {
        return Err("no row was hovered".into());
    }
    window.exit_pointer();
    Ok(viewport)
}

#[test]
fn heap_returns_to_baseline_after_each_mount_update_unmount_cycle() -> TestResult {
    let mut window = Headless::new()?;
    let mut unmounted = Vec::new();
    let mut mounted = Vec::new();
    let mut scrolled = Vec::new();
    for cycle in 0..CYCLES {
        let shape = shapes::mount_from(
            Shape::App,
            NODES,
            window.root(),
            Labels::Distinct,
            cycle * STRIDE,
        )?;
        commit(&mut window, shape.batch.clone())?;
        for update in 0..UPDATES {
            let batch = if update % 2 == 0 {
                shapes::relabel(
                    shape.label,
                    if update % 4 == 0 {
                        shapes::LONG_LABEL
                    } else {
                        shapes::SHORT_LABEL
                    },
                )
            } else {
                shapes::recolour(&shape, u8::try_from(update % 251)?)
            };
            commit(&mut window, batch)?;
        }
        window.render_pass();
        mounted.push(live_bytes());
        unmount(&mut window)?;
        let viewport = scroll_with_hover(&mut window, cycle * STRIDE + NODES + 8)?;
        if window
            .scroll_offset(viewport)
            .is_none_or(|offset| offset.y <= 0.0)
        {
            return Err("the list did not scroll".into());
        }
        scrolled.push(live_bytes());
        unmount(&mut window)?;
        // Two frames age the old tree's text out of GPUI's two-frame layout cache.
        window.render_pass();
        window.render_pass();
        unmounted.push(live_bytes());
    }
    eprintln!("live bytes with {NODES} nodes mounted, per cycle: {mounted:?}");
    eprintln!("live bytes with a {ROWS}-row list scrolled, per cycle: {scrolled:?}");
    eprintln!("live bytes after unmount, per cycle: {unmounted:?}");
    let (Some(&baseline), Some(&mounted_baseline), Some(&scrolled_baseline)) = (
        unmounted.get(WARMUP),
        mounted.get(WARMUP),
        scrolled.get(WARMUP),
    ) else {
        return Err("too few cycles ran".into());
    };
    for cycle in WARMUP..CYCLES {
        let (Some(&bytes), Some(&peak), Some(&list)) = (
            unmounted.get(cycle),
            mounted.get(cycle),
            scrolled.get(cycle),
        ) else {
            return Err("missing cycle".into());
        };
        assert!(
            (list - scrolled_baseline).abs() <= SLACK_BYTES,
            "cycle {cycle}: {list} live bytes scrolled against {scrolled_baseline}"
        );
        assert!(
            (bytes - baseline).abs() <= SLACK_BYTES,
            "cycle {cycle}: {bytes} live bytes unmounted against a baseline of {baseline}"
        );
        assert!(
            (peak - mounted_baseline).abs() <= SLACK_BYTES,
            "cycle {cycle}: {peak} live bytes mounted against {mounted_baseline}"
        );
    }
    native_list_memory()?;
    accessibility_memory()?;
    Ok(())
}

fn native_list_memory() -> TestResult {
    let mut window = Headless::new()?;
    let shape = shapes::list(20_000, window.root(), 0)?;
    for batch in shape.batches {
        commit(&mut window, batch)?;
    }
    let baseline = live_bytes();
    // Advance by less than one default window, visiting every row in both directions.
    for direction in [-1.0, 1.0] {
        for _ in 0..1_168 {
            window.scroll_at((100.0, 100.0), 0.0, direction * 480.0);
        }
    }
    window.render_pass();
    window.render_pass();
    let growth = live_bytes() - baseline;
    eprintln!("20k native list after end-to-end-and-back scroll: {growth} bytes growth");
    assert!(growth < 512 * 1024, "derived rows grew by {growth} bytes");
    Ok(())
}

/// Uses the single allocator-observing test so no other test perturbs the baseline.
fn accessibility_memory() -> TestResult {
    for name in ["list", "scroll", "app"] {
        let mut harness = shapes::AccessibilityHarness::new()?;
        let shape = shapes::accessibility_shape(name)?;
        for batch in shape.batches {
            harness.apply(batch)?;
        }
        assert!(harness.scroll(shape.middle));
        let allocations = ALLOCATOR.stats().allocations;
        let inactive = harness.publish(false);
        assert_eq!(ALLOCATOR.stats().allocations, allocations);
        assert_eq!(
            (inactive.builds, inactive.nodes, inactive.listeners),
            (0, 0, 0)
        );
        assert_eq!(harness.retained_entries(), 0);
        for _ in 0..8 {
            harness.redraw();
            harness.publish(true);
        }
        let baseline = live_bytes();
        for frame in 0..192 {
            match frame % 3 {
                0 => harness.redraw(),
                1 => {
                    assert!(harness.scroll(if frame % 2 == 0 { -37.0 } else { 37.0 }));
                }
                _ => harness.apply(shapes::relabel(
                    shape.label,
                    if frame % 2 == 0 {
                        shapes::WIDER_LABEL
                    } else {
                        shapes::SHORT_LABEL
                    },
                ))?,
            }
            let sample = harness.publish(true);
            assert_eq!(sample.builds, usize::from(frame != 0));
            assert_eq!(
                sample.node_clones,
                if frame % 3 == 0 { sample.nodes } else { 0 }
            );
            assert!(sample.nodes > 0);
            assert!(sample.listeners >= sample.nodes);
            assert_eq!(
                harness.retained_entries(),
                if frame % 3 == 0 { 3 } else { 2 } * sample.nodes
            );
            if name == "list" {
                assert!(
                    sample.nodes < 100,
                    "native list publication must stay window bounded"
                );
            }
            let growth = live_bytes() - baseline;
            assert!(
                growth <= SLACK_BYTES,
                "{name} frame {frame}: accessibility heap grew by {growth} bytes"
            );
        }
        eprintln!(
            "{name}: active accessibility 192 frames, live growth {} bytes, retained entries {}",
            live_bytes() - baseline,
            harness.retained_entries()
        );
        // The last frame changed, so production has no reusable snapshot to retain.
        let cached_nodes = 0;
        harness.publish(false);
        assert_eq!(harness.retained_entries(), cached_nodes);
    }
    Ok(())
}
