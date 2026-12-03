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
//! maps settle after mass removal, and every later cycle is within 8 KiB of it.
//! Before `Tree::apply` stopped reserving arena room that its free slots cover, the
//! first remount of the app alone also grew core's slot arena by about 2.4 MB, and the
//! app-only cycle needed two cycles to settle.
// Marks every item as test code for clippy; integration tests always build with cfg(test).
#![cfg(test)]
use dekto_core::{Batch, NodeId, NodeRef, Op, PROTOCOL_VERSION};
use dekto_gpui::{
    headless::Headless,
    shapes::{self, Labels, RowOverlays, Shape},
};
use stats_alloc::{INSTRUMENTED_SYSTEM, StatsAlloc};
use std::alloc::System;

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
/// Measured accessibility frames per workload.
const FRAMES: usize = 192;
/// Growth allowed after warm-up. Measured growth is tens of bytes per cycle; the slack
/// absorbs hash-map tombstone rehashing and stays far below one mounted tree (megabytes).
const SLACK_BYTES: i64 = 64 * 1024;

/// Same-phase frames in the accessibility workload: it alternates three operations, and
/// the scroll direction and label alternate every other frame.
const PERIOD: usize = 6;

// `stats_alloc` already folds each reallocation's size change into the allocated or
// deallocated totals; `bytes_reallocated` repeats it and must not be added again.
fn live_bytes() -> i64 {
    let stats = ALLOCATOR.stats();
    let allocated = i64::try_from(stats.bytes_allocated).expect("allocated bytes fit in i64");
    let freed = i64::try_from(stats.bytes_deallocated).expect("freed bytes fit in i64");
    allocated - freed
}

/// Counts-array length of each histogram GPUI's frame profiler keeps for one window:
/// dirty-to-present, draw duration, present interval, input latency and events per
/// frame, then draw duration, work and input work summed over refresh intervals.
type Bins = [usize; 8];

/// Live heap bytes and the GPUI profiler's histogram lengths, sampled together.
#[derive(Clone, Copy, Debug)]
struct Sample {
    bytes: i64,
    profiler: Bins,
}

/// Reads the histogram lengths of GPUI's frame profiler for `window`.
///
/// The `bench-support` dev-dependency enables GPUI's `profiler` feature, which records
/// wall-clock draw, present and input durations into auto-resizing HDR histograms on
/// this thread. A frame slower than every earlier one in a new power-of-two range
/// lengthens a histogram, and once its counts array outgrows its capacity the array
/// doubles: 128 KiB per histogram at the sizes seen here, and the two draw-duration
/// histograms grow together. Machine load decides when; it is the only nondeterminism
/// found in these samples above 1 KiB. Lengths never shrink, histograms are never
/// removed, and capacity changes only when a length grows, so two samples with equal
/// lengths hold byte-for-byte the same profiler heap.
fn profiler_bins(window: &gpui::Window) -> Bins {
    let frames = window.frame_duration_snapshot();
    let input = window.input_latency_snapshot();
    let mut bins = [
        frames.dirty_to_present_histogram.distinct_values(),
        frames.draw_duration_histogram.distinct_values(),
        frames.present_interval_histogram.distinct_values(),
        input.latency_histogram.distinct_values(),
        input.events_per_frame_histogram.distinct_values(),
        0,
        0,
        0,
    ];
    for interval in &frames.by_refresh_interval {
        let [.., draw, work, input_work] = &mut bins;
        *draw += interval.draw_duration.distinct_values();
        *work += interval.work.distinct_values();
        *input_work += interval.input_work.distinct_values();
    }
    bins
}

/// Reads the profiler first so its snapshot clones are freed before the heap is read.
fn heap_sample(read_window: impl FnOnce(fn(&gpui::Window) -> Bins) -> Bins) -> Sample {
    let profiler = read_window(profiler_bins);
    Sample {
        bytes: live_bytes(),
        profiler,
    }
}

fn sample_headless(window: &mut Headless) -> Sample {
    heap_sample(|bins| window.read_window(bins))
}

/// An upper bound on the profiler's heap growth from `earlier` to `later`; zero when
/// no histogram grew. Each counts array is a `Vec<u64>` that starts at exactly its
/// length (resized from empty, or cloned) and grows only through `Vec::resize`, which
/// reallocates to at most twice the old capacity or the new length. So its capacity
/// stays below twice its length, and a histogram growing from `old` to `new` bins adds
/// less than `8 * (2 * new - old)` bytes. Summed lengths over refresh intervals only
/// loosen the bound.
fn profiler_growth_bound(earlier: Sample, later: Sample) -> i64 {
    let bytes: usize = earlier
        .profiler
        .iter()
        .zip(later.profiler)
        .filter(|&(&old, new)| new > old)
        .map(|(&old, new)| size_of::<u64>() * (2 * new - old))
        .sum();
    i64::try_from(bytes).expect("profiler bytes fit in i64")
}

/// Heap growth from `earlier` to `later`, or `None` when the profiler grew in between
/// and the difference mixes its load-dependent reallocation into the measurement.
fn comparable(earlier: Sample, later: Sample) -> Option<i64> {
    (earlier.profiler == later.profiler).then_some(later.bytes - earlier.bytes)
}

/// Growth over consecutive samples of one workload phase, summing only comparable
/// steps. Without profiler growth this is exactly `last - first`. A skipped step drops
/// that step's own heap change, which between same-phase samples is a few hundred
/// bytes to 8 KiB here, so the verdict does not depend on when the profiler grew; a
/// leak still accumulates over every other step.
fn drift(samples: impl IntoIterator<Item = Sample>) -> (i64, usize) {
    let mut samples = samples.into_iter();
    let Some(mut previous) = samples.next() else {
        return (0, 0);
    };
    let (mut growth, mut skipped) = (0, 0);
    for next in samples {
        match comparable(previous, next) {
            Some(step) => growth += step,
            None => skipped += 1,
        }
        previous = next;
    }
    (growth, skipped)
}

/// Growth from `baseline` to the last of `frames`, chained over the frames of its phase.
/// Without profiler growth this is exactly `last - baseline`. When the profiler grew
/// between the baseline and the phase's first frame that offset is unmeasurable and
/// counts as zero: here those offsets are between -1.6 MB (a frame that drops the
/// cached snapshot) and +1.5 KB, so zero can hide at most that transient and can never
/// fail a run.
fn phase_growth(baseline: Sample, frames: &[Sample]) -> (i64, usize) {
    let phase = frames.len().saturating_sub(1) % PERIOD;
    let mut chain = frames
        .iter()
        .copied()
        .skip(phase)
        .step_by(PERIOD)
        .peekable();
    let offset = chain
        .peek()
        .and_then(|&first| comparable(baseline, first))
        .unwrap_or(0);
    let (growth, skipped) = drift(chain);
    (offset + growth, skipped)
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
    let mut unmounted = Vec::with_capacity(CYCLES);
    let mut mounted = Vec::with_capacity(CYCLES);
    let mut scrolled = Vec::with_capacity(CYCLES);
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
        mounted.push(sample_headless(&mut window));
        unmount(&mut window)?;
        let viewport = scroll_with_hover(&mut window, cycle * STRIDE + NODES + 8)?;
        if window
            .scroll_offset(viewport)
            .is_none_or(|offset| offset.y <= 0.0)
        {
            return Err("the list did not scroll".into());
        }
        scrolled.push(sample_headless(&mut window));
        unmount(&mut window)?;
        // Two frames age the old tree's text out of GPUI's two-frame layout cache.
        window.render_pass();
        window.render_pass();
        unmounted.push(sample_headless(&mut window));
    }
    eprintln!("with {NODES} nodes mounted, per cycle: {mounted:?}");
    eprintln!("with a {ROWS}-row list scrolled, per cycle: {scrolled:?}");
    eprintln!("after unmount, per cycle: {unmounted:?}");
    for cycle in WARMUP..CYCLES {
        let (Some(list), Some(bytes), Some(peak)) = (
            scrolled.get(WARMUP..=cycle),
            unmounted.get(WARMUP..=cycle),
            mounted.get(WARMUP..=cycle),
        ) else {
            return Err("missing cycle".into());
        };
        let (list, list_skipped) = drift(list.iter().copied());
        let (bytes, bytes_skipped) = drift(bytes.iter().copied());
        let (peak, peak_skipped) = drift(peak.iter().copied());
        assert!(
            list.abs() <= SLACK_BYTES,
            "cycle {cycle}: scrolled list drifted {list} bytes ({list_skipped} steps skipped)"
        );
        assert!(
            bytes.abs() <= SLACK_BYTES,
            "cycle {cycle}: unmounted heap drifted {bytes} bytes ({bytes_skipped} steps skipped)"
        );
        assert!(
            peak.abs() <= SLACK_BYTES,
            "cycle {cycle}: mounted heap drifted {peak} bytes ({peak_skipped} steps skipped)"
        );
    }
    native_list_memory()?;
    accessibility_memory()?;
    tooltip_frames()?;
    tooltip_declaration_memory()?;
    windowed_tooltip_memory()?;
    selection_frames()?;
    selectable_core_memory()?;
    Ok(())
}

/// Window draws per `Headless::render_pass`: the refresh's update ends by drawing the
/// dirty window (`App::finish_update`), then the pass draws it again explicitly.
const DRAWS_PER_PASS: usize = 2;

/// Allocations each draw makes while a non-empty text selection enables the Copy and
/// Select All Edit items: `Surface::edit_items` (application.rs) registers one element
/// action listener per enabled item every frame, which GPUI boxes (`div.rs:485`) and
/// wraps in an `Rc` (`window.rs:7192`). Two items, two allocations each.
const SELECTION_EDIT_ITEM_ALLOCATIONS: usize = 2 * 2;

/// Allocations each draw makes once the scene holds more than 20 quads: GPUI's
/// `Scene::finish` stable-sorts them (`scene.rs:153`), and std's driftsort above 20
/// elements wants scratch for 48 quads of 160 bytes, more than its 4 KiB stack buffer.
const QUAD_SORT_SCRATCH_ALLOCATIONS: usize = 1;

/// Frames that keep a text selection shown and unchanged allocate exactly what the same
/// frames allocated before it existed, plus GPUI's per-draw costs named above: the box
/// reuses its cached fragments and painted geometry, nothing autoscrolls once the drag
/// is released, and Dekto's selection paint allocates nothing per frame.
fn selection_frames() -> TestResult {
    const FRAMES: usize = 64;
    let mut window = Headless::new()?;
    let owner = NodeId::new(65_536)?;
    let raw = NodeId::new(65_537)?;
    let root = window.root();
    let content = (0..40)
        .map(|line| format!("selectable line {line}"))
        .collect::<Vec<_>>()
        .join("\n");
    commit(
        &mut window,
        Batch {
            version: PROTOCOL_VERSION,
            ops: vec![
                Op::Create {
                    id: owner,
                    kind: dekto_core::Kind::Text(dekto_core::Props {
                        selectable: true,
                        ..dekto_core::Props::default()
                    }),
                },
                Op::Create {
                    id: raw,
                    kind: dekto_core::Kind::Raw(content.clone()),
                },
                Op::Append {
                    parent: owner,
                    child: raw,
                },
                Op::Append {
                    parent: root,
                    child: owner,
                },
            ],
        },
    )?;
    let leaf = window
        .painted_bounds(owner)
        .ok_or("owner was not painted")?;
    let start = (leaf.x + 0.5, leaf.y + 2.0);
    let end = (leaf.x + 40.0, leaf.y + leaf.height - 2.0);
    // The control rests the pointer where the drag will end, over the same hover
    // region and I-beam, so only the selection differs.
    window.move_pointer(end);
    for _ in 0..8 {
        window.render_pass();
    }
    let (plain, plain_profiler) = frame_allocations(&mut window, FRAMES);
    eprintln!(
        "selection: allocations per frame without {plain:?} (profiler grew: {plain_profiler})"
    );
    let baseline = plain.iter().copied().min().unwrap_or(0);
    assert!(
        plain.iter().filter(|&&count| count == baseline).count() >= FRAMES - 2,
        "unselected frames allocate {plain:?}"
    );
    // Two rows draw two quads, under GPUI's sort threshold: only the Edit items cost.
    let two_rows = (leaf.x + 40.0, leaf.y + 20.0);
    let selected = shown_selection(&mut window, start, two_rows, &content)?;
    if selected.matches('\n').count() != 1 {
        return Err(format!("expected two rows selected, got {selected:?}").into());
    }
    steady_selection_frames(
        &mut window,
        baseline + DRAWS_PER_PASS * SELECTION_EDIT_ITEM_ALLOCATIONS,
    );
    // Every row: 37 visible quads cross GPUI's sort threshold as well.
    let selected = shown_selection(&mut window, start, end, &content)?;
    if selected.len() < content.len() / 2 {
        return Err(format!("only {} bytes were selected", selected.len()).into());
    }
    steady_selection_frames(
        &mut window,
        baseline
            + DRAWS_PER_PASS * (SELECTION_EDIT_ITEM_ALLOCATIONS + QUAD_SORT_SCRATCH_ALLOCATIONS),
    );
    Ok(())
}

/// Drags a fresh selection from `start` to `end`, releases, settles the frames, and
/// returns the selected text.
fn shown_selection<'a>(
    window: &mut Headless,
    start: (f32, f32),
    end: (f32, f32),
    content: &'a str,
) -> Result<&'a str, Box<dyn std::error::Error>> {
    window.press_down_with(start, 1, false);
    window.timed_drag(end);
    window.release(end);
    let range = window.text_selection().ok_or("no selection")?.1;
    for _ in 0..8 {
        window.render_pass();
    }
    Ok(content
        .get(range)
        .ok_or("selection is not a content range")?)
}

/// Every frame of the shown selection allocates exactly `expected`, except frames in
/// which GPUI's profiler histograms grew.
fn steady_selection_frames(window: &mut Headless, expected: usize) {
    const FRAMES: usize = 64;
    let (shown, shown_profiler) = frame_allocations(window, FRAMES);
    eprintln!(
        "selection: allocations per frame shown {shown:?} (profiler grew: {shown_profiler}), \
         expected {expected}"
    );
    let steady = shown.iter().copied().min().unwrap_or(0);
    assert_eq!(
        steady, expected,
        "a shown selection allocates {steady} per frame"
    );
    let over = shown.iter().filter(|&&count| count > steady).count();
    assert!(
        over == 0 || shown_profiler,
        "{over} shown frames allocated more than the steady {steady}"
    );
    assert!(
        shown.iter().filter(|&&count| count == steady).count() >= FRAMES - 2,
        "shown frames allocate {shown:?}"
    );
}

/// Core heap of 10,000 Text rows with one raw child each, `selectable` or not.
fn core_text_bytes(selectable: bool) -> Result<i64, Box<dyn std::error::Error>> {
    use dekto_core::{Kind, Props, Tree};
    let mut tree = Tree::default();
    let root = NodeId::new(0)?;
    tree.add_root(root)?;
    let baseline = live_bytes();
    let mut ops = Vec::with_capacity(40_000);
    for row in 0..10_000 {
        let text = shapes::node(2 * row)?;
        let raw = shapes::node(2 * row + 1)?;
        ops.extend([
            Op::Create {
                id: text,
                kind: Kind::Text(Props {
                    selectable,
                    ..Props::default()
                }),
            },
            Op::Create {
                id: raw,
                kind: Kind::Raw("12345678901234567890".to_owned()),
            },
            Op::Append {
                parent: text,
                child: raw,
            },
            Op::Append {
                parent: root,
                child: text,
            },
        ]);
    }
    tree.apply(Batch {
        version: PROTOCOL_VERSION,
        ops,
    })?;
    Ok(live_bytes() - baseline)
}

/// The `selectable` flag lives in padding: 10,000 selectable rows cost what plain
/// rows cost in the core tree.
fn selectable_core_memory() -> TestResult {
    let plain = core_text_bytes(false)?;
    let selectable = core_text_bytes(true)?;
    eprintln!("10k core Text rows: plain {plain}, selectable {selectable} bytes");
    assert_eq!(selectable, plain);
    Ok(())
}

/// Allocations of each of `frames` redraws, skipping none: the profiler histograms are
/// read before and after so a load-dependent histogram growth is reported, not hidden.
fn frame_allocations(window: &mut Headless, frames: usize) -> (Vec<usize>, bool) {
    let before = window.read_window(profiler_bins);
    let mut counts = Vec::with_capacity(frames);
    for _ in 0..frames {
        let allocations = ALLOCATOR.stats().allocations;
        window.render_pass();
        counts.push(ALLOCATOR.stats().allocations - allocations);
    }
    (counts, window.read_window(profiler_bins) != before)
}

/// Frames that keep a tooltip shown, after the first, allocate exactly what the same
/// frames allocated with the pointer resting on its owner before it showed: the box
/// reuses its shaped lines and the frame's scratch buffers.
fn tooltip_frames() -> TestResult {
    const FRAMES: usize = 64;
    let mut window = Headless::new()?;
    let owner = NodeId::new(65_536)?;
    let root = window.root();
    let text = "Bold (⌘B): makes the selection bold";
    commit(
        &mut window,
        Batch {
            version: PROTOCOL_VERSION,
            ops: vec![
                Op::Create {
                    id: owner,
                    kind: dekto_core::Kind::View(dekto_core::Props {
                        style: dekto_core::Style {
                            width: Some(dekto_core::Length::Points(dekto_core::NonNegative::new(
                                200.0,
                            )?)),
                            height: Some(dekto_core::Length::Points(dekto_core::NonNegative::new(
                                100.0,
                            )?)),
                            ..dekto_core::Style::default()
                        }
                        .into(),
                        accessibility: Some(Box::new(dekto_core::Accessibility {
                            tooltip: dekto_core::AccessibilityText::new(text.to_owned())?,
                            ..dekto_core::Accessibility::default()
                        })),
                        ..dekto_core::Props::default()
                    }),
                },
                Op::Append {
                    parent: root,
                    child: owner,
                },
            ],
        },
    )?;
    window.move_pointer((20.0, 20.0));
    for _ in 0..8 {
        window.render_pass();
    }
    let (resting, resting_profiler) = frame_allocations(&mut window, FRAMES);
    window.advance_clock(500);
    if window.tooltip().map(|(shown, _)| shown) != Some(owner) {
        return Err("the tooltip did not show".into());
    }
    window.render_pass();
    let (shown, shown_profiler) = frame_allocations(&mut window, FRAMES);
    eprintln!(
        "tooltip: allocations per frame resting {resting:?} (profiler grew: \
         {resting_profiler}), shown {shown:?} (profiler grew: {shown_profiler})"
    );
    let baseline = resting.iter().copied().min().unwrap_or(0);
    // The profiler's histograms grow on load-dependent new maxima; only a frame that
    // grew one may exceed the baseline, and only when the profiler reports growth.
    let over = shown.iter().filter(|&&count| count > baseline).count();
    assert!(
        over == 0 || shown_profiler,
        "{over} shown frames allocated more than the resting frames' {baseline}"
    );
    assert!(
        shown.iter().filter(|&&count| count == baseline).count() >= FRAMES - 2,
        "shown frames allocate {shown:?}, resting frames {resting:?}"
    );
    Ok(())
}

/// Visits every row of a 20,000-row native list down and back up, twice.
///
/// The first pass may grow the heap while the list's derived state warms; its bound is
/// one-sided, so when the profiler grew its whole possible growth is taken off and the
/// check can only become more lenient, by less than that bound, never fail because of
/// the profiler. The second pass revisits the same rows and must leave the heap within
/// the slack; measured second passes grew by 0 or 1,024 bytes. It is checked whenever
/// the profiler stayed unchanged (16 of 30 runs under load), and then catches a leak of
/// more than 28 bytes per scroll.
fn native_list_memory() -> TestResult {
    let mut window = Headless::new()?;
    let shape = shapes::list(20_000, window.root(), 0)?;
    for batch in shape.batches {
        commit(&mut window, batch)?;
    }
    let baseline = sample_headless(&mut window);
    let first = scroll_end_to_end_and_back(&mut window);
    let bound = profiler_growth_bound(baseline, first);
    let growth = first.bytes - baseline.bytes - bound;
    let second = scroll_end_to_end_and_back(&mut window);
    let revisit = comparable(first, second);
    eprintln!(
        "20k native list after end-to-end-and-back scroll: {growth} bytes growth \
         ({bound} bytes of possible profiler growth excluded); second pass: {revisit:?}"
    );
    assert!(
        growth < 512 * 1024,
        "derived rows grew by {growth} bytes ({bound} bytes of profiler growth excluded)"
    );
    if let Some(revisit) = revisit {
        assert!(
            revisit.abs() <= SLACK_BYTES,
            "revisiting every row grew the heap by {revisit} bytes"
        );
    }
    Ok(())
}

/// Advances by less than one default window, visiting every row in both directions.
fn scroll_end_to_end_and_back(window: &mut Headless) -> Sample {
    for direction in [-1.0, 1.0] {
        for _ in 0..1_168 {
            window.scroll_at((100.0, 100.0), 0.0, direction * 480.0);
        }
    }
    window.render_pass();
    window.render_pass();
    sample_headless(window)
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
        // Allocated before the baseline so its storage is not measured as growth.
        let mut frames = Vec::with_capacity(FRAMES);
        let baseline = heap_sample(|bins| harness.read_window(bins));
        let mut growth = (0, 0);
        for frame in 0..FRAMES {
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
            frames.push(heap_sample(|bins| harness.read_window(bins)));
            growth = phase_growth(baseline, &frames);
            assert!(
                growth.0 <= SLACK_BYTES,
                "{name} frame {frame}: accessibility heap grew by {} bytes ({} steps skipped)",
                growth.0,
                growth.1
            );
        }
        let profiler_growth = frames
            .last()
            .map_or(0, |&last| profiler_growth_bound(baseline, last));
        eprintln!(
            "{name}: active accessibility {FRAMES} frames, live growth {} bytes ({} steps \
             skipped, profiler growth bound {profiler_growth} bytes), retained entries {}",
            growth.0,
            growth.1,
            harness.retained_entries()
        );
        // The last frame changed, so production has no reusable snapshot to retain.
        let cached_nodes = 0;
        harness.publish(false);
        assert_eq!(harness.retained_entries(), cached_nodes);
    }
    Ok(())
}

/// Compare complete retained core heaps, including the declaration allocations.
fn core_tooltip_bytes(field: &str) -> Result<i64, Box<dyn std::error::Error>> {
    use dekto_core::{Accessibility, AccessibilityText, Kind, Props, Tree};
    let mut tree = Tree::default();
    let root = NodeId::new(0)?;
    tree.add_root(root)?;
    let baseline = live_bytes();
    let mut ops = Vec::with_capacity(20_000);
    for row in 0..10_000 {
        let id = shapes::node(row)?;
        let text = AccessibilityText::new("12345678901234567890".to_owned())?;
        let accessibility = match field {
            "tooltip" => Some(Box::new(Accessibility {
                tooltip: text,
                ..Accessibility::default()
            })),
            "hint" => Some(Box::new(Accessibility {
                hint: text,
                ..Accessibility::default()
            })),
            _ => None,
        };
        ops.extend([
            Op::Create {
                id,
                kind: Kind::View(Props {
                    accessibility,
                    ..Props::default()
                }),
            },
            Op::Append {
                parent: root,
                child: id,
            },
        ]);
    }
    tree.apply(Batch {
        version: PROTOCOL_VERSION,
        ops,
    })?;
    Ok(live_bytes() - baseline)
}

fn tooltip_declaration_memory() -> TestResult {
    let plain = core_tooltip_bytes("none")?;
    let hint = core_tooltip_bytes("hint")?;
    let tooltip = core_tooltip_bytes("tooltip")?;
    eprintln!(
        "10k core rows: plain {plain}, hint {hint}, tooltip {tooltip}; declaration delta {} bytes",
        tooltip - plain
    );
    assert_eq!(tooltip, hint);
    assert!(tooltip > plain);
    assert!(tooltip - plain <= 10_000 * 100);
    Ok(())
}

/// Model getItemAccessibility by decorating only creates in each range answer.
fn windowed_tooltip_memory() -> TestResult {
    for count in [10_000, 1_000_000] {
        let mut window = Headless::new()?;
        let mut list = shapes::windowed_lists(
            count,
            1,
            window.root(),
            0,
            shapes::WindowedExtent::Fixed(25.0),
        )?
        .pop()
        .ok_or("list missing")?;
        commit(&mut window, list.batch)?;
        for start in [0, count / 2, count - 100, 0] {
            list.responder.observe(&[dekto_core::Event {
                node: list.list,
                kind: dekto_core::EventKind::ListRange(dekto_core::ListRange::new(
                    1,
                    start,
                    start + 100,
                    None,
                )?),
            }]);
            let mut answer = list.responder.answer()?.ok_or("range answer missing")?;
            for op in &mut answer.ops {
                if let Op::Create {
                    kind: dekto_core::Kind::View(props),
                    ..
                } = op
                {
                    props.accessibility = Some(Box::new(dekto_core::Accessibility {
                        tooltip: dekto_core::AccessibilityText::new(
                            "12345678901234567890".to_owned(),
                        )?,
                        ..dekto_core::Accessibility::default()
                    }));
                }
            }
            commit(&mut window, answer)?;
            let declarations = window.inspect(|tree| {
                tree.get(list.list).map_or(0, |node| {
                    node.children()
                        .filter(|row| match row.kind() {
                            dekto_core::NodeKind::Element(dekto_core::Kind::View(props)) => props
                                .accessibility
                                .as_deref()
                                .is_some_and(|declaration| declaration.tooltip.is_some()),
                            _ => false,
                        })
                        .count()
                })
            });
            assert_eq!(declarations, 100);
            assert_eq!(list.responder.mounted().count(), 100);
        }
        eprintln!(
            "windowed {count} logical rows: exactly 100 tooltip declarations at each of four reservoirs"
        );
    }
    Ok(())
}
