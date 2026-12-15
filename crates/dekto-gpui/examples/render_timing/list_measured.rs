//! `-- --list-measured-only` runs only the List B shapes: estimated lists selected
//! through the test-support seam, beside lean fixed baselines. A measured step's first
//! frame (`*_frame`) is timed apart from the continuation frames it requests
//! (`*_max_continuation`, the slowest one) and from their sum (`*_convergence`).
//! `jump_*` rows are the `list_measured_jump` scenario of each shape: a wheel jump to the
//! middle of the list. Each `counters` row is deterministic evidence that every window
//! must reproduce: continuation frames to ready, the list's measured, realized and
//! candidate rows, surface computations so far and the anchor row's residual
//! displacement. `seam_selection` is the test-support estimated-mode selector's own
//! O(rows log rows) pass, excluded from `first_frame`, `first_mount` and
//! `mount_convergence`. The run fails when spacing, anchoring, determinism or the zero-cross
//! continuation check fails; timing is never asserted.

use crate::bench::{Result, print_row};
use crate::frames::{MOUNT_WARMUP, WINDOWS};
use crate::lists::visible_list_text;
use dekto_gpui::{headless::Headless, shapes};
use std::time::{Duration, Instant};

/// Continuation frames one convergence may draw before the harness reports a hang.
const MAX_CONTINUATIONS: usize = 4_096;

/// One frame-producing step and the continuation frames it requested.
struct Convergence {
    first: Duration,
    max_continuation: Duration,
    total: Duration,
    frames: usize,
}

/// Times `step`, which must draw exactly one frame, then runs requested continuation
/// frames until none is requested; each must draw exactly one frame.
fn converge(
    window: &mut Headless,
    step: impl FnOnce(&mut Headless) -> Result<()>,
) -> Result<Convergence> {
    let before = window.frames();
    let start = Instant::now();
    step(window)?;
    let first = start.elapsed();
    if window.frames() != before + 1 {
        return Err("a measured step must draw exactly one frame".into());
    }
    let mut convergence = Convergence {
        first,
        max_continuation: Duration::ZERO,
        total: first,
        frames: 0,
    };
    loop {
        let before = window.frames();
        let start = Instant::now();
        let callbacks = window.next_frame();
        let elapsed = start.elapsed();
        if callbacks == 0 {
            return Ok(convergence);
        }
        if window.frames() != before + 1 {
            return Err("a continuation must draw exactly one frame".into());
        }
        convergence.frames += 1;
        convergence.total += elapsed;
        convergence.max_continuation = convergence.max_continuation.max(elapsed);
        if convergence.frames > MAX_CONTINUATIONS {
            return Err("measurement did not converge".into());
        }
    }
}

/// How a measured benchmark list is built and selected.
#[derive(Clone, Copy)]
struct MeasuredShape {
    name: &'static str,
    /// Row heights of a lean list; `None` builds the wrapped rich-text list.
    extent: Option<shapes::RowExtent>,
    /// Estimated extent; `None` keeps the fixed item extent.
    estimate: Option<f64>,
    /// The list's fixed item extent.
    item_extent: f64,
}

impl MeasuredShape {
    fn build(self, window: &Headless, rows: usize) -> Result<shapes::ScrollList> {
        Ok(match self.extent {
            Some(extent) => shapes::lean_list(
                rows,
                window.root(),
                0,
                &shapes::LeanRows {
                    item_extent: self.item_extent,
                    ..shapes::LeanRows::new(extent)
                },
            )?,
            None => shapes::wrapped_list(rows, window.root(), 0)?,
        })
    }
}

/// Deterministic per-scenario evidence; identical in every window or reported.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Evidence {
    frames: usize,
    window: Option<dekto_gpui::headless::ListWindow>,
    displacement: f64,
}

#[derive(Default)]
struct MeasuredSamples {
    times: std::collections::BTreeMap<&'static str, Vec<Duration>>,
    evidence: std::collections::BTreeMap<&'static str, Evidence>,
}

impl MeasuredSamples {
    fn time(&mut self, keep: bool, metric: &'static str, elapsed: Duration) {
        if keep {
            self.times.entry(metric).or_default().push(elapsed);
        }
    }

    fn converged(&mut self, keep: bool, scenario: &'static str, convergence: &Convergence) {
        let names: [&'static str; 3] = match scenario {
            "mount" => ["first_frame", "mount_max_continuation", "mount_convergence"],
            "jump" => ["jump_frame", "jump_max_continuation", "jump_convergence"],
            "window_change" => [
                "window_change_frame",
                "window_change_max_continuation",
                "window_change_convergence",
            ],
            "anchor" => [
                "anchor_frame",
                "anchor_max_continuation",
                "anchor_convergence",
            ],
            _ => ["frame", "max_continuation", "convergence"],
        };
        let [first, max, total] = names;
        self.time(keep, first, convergence.first);
        if convergence.frames > 0 {
            self.time(keep, max, convergence.max_continuation);
        }
        self.time(keep, total, convergence.total);
    }

    /// Records `evidence`; every window must reproduce the first window's evidence.
    fn evidence(&mut self, scenario: &'static str, evidence: Evidence) -> Result<()> {
        match self.evidence.get(scenario) {
            Some(first) if *first != evidence => {
                Err(format!("{scenario} is not deterministic: {first:?} then {evidence:?}").into())
            }
            Some(_) => Ok(()),
            None => {
                self.evidence.insert(scenario, evidence);
                Ok(())
            }
        }
    }
}

/// Mounts `list`, selecting `estimate` in the final batch's frame when given. Returns
/// the whole mount, its convergence and the selection seam's own time, which the
/// first frame and both totals exclude.
fn mount_measured(
    window: &mut Headless,
    list: &shapes::ScrollList,
    estimate: Option<f64>,
) -> Result<(Duration, Convergence, Duration)> {
    let (final_batch, earlier) = list.batches.split_last().ok_or("a list has a batch")?;
    let mut mount = Duration::ZERO;
    for batch in earlier {
        window.handle().submit(batch.clone())?;
        let start = Instant::now();
        window.apply_next()?;
        mount += start.elapsed();
    }
    window.handle().submit(final_batch.clone())?;
    let mut selection = Duration::ZERO;
    let mut convergence = converge(window, |window| {
        match estimate {
            Some(estimate) => selection = window.apply_next_estimated(list.viewport, estimate)?,
            None => window.apply_next()?,
        }
        Ok(())
    })?;
    convergence.first = convergence.first.saturating_sub(selection);
    convergence.total = convergence.total.saturating_sub(selection);
    Ok((mount + convergence.first, convergence, selection))
}

/// The row containing the viewport's top edge, which keyed anchoring holds in place,
/// and its painted top; searches the rows near `around`.
fn anchor_row(
    window: &mut Headless,
    list: &shapes::ScrollList,
    around: usize,
) -> Result<(dekto_core::NodeId, f32)> {
    let top = window
        .painted_bounds(list.viewport)
        .ok_or("list was not painted")?
        .y;
    let first = around.saturating_sub(64);
    for &row in list.rows.iter().skip(first).take(256) {
        if let Some(bounds) = window.painted_bounds(row)
            && bounds.y <= top
            && top < bounds.y + bounds.height
        {
            return Ok((row, bounds.y));
        }
    }
    Err("no row is painted at the viewport's top edge".into())
}

/// Checks every painted row in the window is placed one measured extent after the
/// previous painted row; returns how many consecutive pairs were checked.
fn check_spacing(
    window: &mut Headless,
    list: &shapes::ScrollList,
    extent: shapes::RowExtent,
    around: usize,
) -> Result<usize> {
    let mut previous: Option<(usize, f32)> = None;
    let mut pairs = 0;
    let first = around.saturating_sub(128);
    for (index, &row) in list.rows.iter().enumerate().skip(first).take(512) {
        let Some(bounds) = window.painted_bounds(row) else {
            continue;
        };
        if let Some((before, y)) = previous
            && before + 1 == index
        {
            let expected = extent(before);
            // Rows snap to device pixels; the headless window has scale 1.
            let error = (f64::from(bounds.y - y) - expected).abs();
            if error > 1.0 {
                return Err(format!(
                    "row {index} starts {} after row {before}, expected {expected}",
                    bounds.y - y
                )
                .into());
            }
            pairs += 1;
        }
        previous = Some((index, bounds.y));
    }
    Ok(pairs)
}

fn middle_offset(rows: usize, extent: shapes::RowExtent) -> Result<f32> {
    let middle = (0..rows / 2).map(extent).sum::<f64>();
    #[expect(
        clippy::cast_possible_truncation,
        reason = "list lengths are below 2^24"
    )]
    let middle = middle as f32;
    if middle.is_finite() {
        Ok(middle)
    } else {
        Err("middle offset overflow".into())
    }
}

/// Runs one measured shape: mount, jump, warmed scroll, window change, text edits
/// for rich rows, structural edits and a hidden toggle, with convergence evidence.
#[expect(
    clippy::too_many_lines,
    reason = "one linear benchmark script per window"
)]
fn measure_measured(shape: MeasuredShape, rows: usize) -> Result<MeasuredSamples> {
    use dekto_core::{Batch, Kind, Op, PROTOCOL_VERSION, Patch, Props, PropsPatch};
    let mut samples = MeasuredSamples::default();
    for sample in 0..WINDOWS {
        let keep = sample >= MOUNT_WARMUP;
        let mut window = Headless::new()?;
        let list = shape.build(&window, rows)?;
        let (mount, convergence, selection) = mount_measured(&mut window, &list, shape.estimate)?;
        samples.time(keep, "first_mount", mount);
        if shape.estimate.is_some() {
            samples.time(keep, "seam_selection", selection);
        }
        samples.converged(keep, "mount", &convergence);
        let state = window.list_window(list.viewport);
        samples.evidence(
            "mount",
            Evidence {
                frames: convergence.frames,
                window: state,
                displacement: 0.0,
            },
        )?;
        if let Some(extent) = shape.extent {
            check_spacing(&mut window, &list, extent, 0)?;
        }
        samples.time(keep, "no_change_frame", window.render_pass());
        let extent = shape.extent.unwrap_or(shapes::uniform_extent);
        let middle = middle_offset(rows, extent)?;
        let jump = converge(&mut window, |window| {
            if window.scroll_node(list.viewport, 0.0, -middle - 7.0) {
                Ok(())
            } else {
                Err("list was not painted".into())
            }
        })?;
        samples.converged(keep, "jump", &jump);
        samples.evidence(
            "jump",
            Evidence {
                frames: jump.frames,
                window: window.list_window(list.viewport),
                displacement: 0.0,
            },
        )?;
        if let Some(extent) = shape.extent {
            check_spacing(&mut window, &list, extent, rows / 2)?;
        }
        let scroll = converge(&mut window, |window| {
            window.scroll_node(list.viewport, 0.0, -1.0);
            Ok(())
        })?;
        samples.time(keep, "scroll_frame", scroll.first);
        let change = converge(&mut window, |window| {
            window.scroll_node(list.viewport, 0.0, -2_800.0);
            Ok(())
        })?;
        samples.converged(keep, "window_change", &change);
        samples.evidence(
            "window_change",
            Evidence {
                frames: change.frames,
                window: window.list_window(list.viewport),
                displacement: 0.0,
            },
        )?;
        if shape.extent.is_none() {
            let in_window = visible_list_text(&mut window, &list)?;
            for (metric, target) in [
                ("text_update_in_window", in_window),
                ("text_update_off_window", shapes::node(4)?),
            ] {
                window
                    .handle()
                    .submit(shapes::relabel(target, "New row content"))?;
                let edit = converge(&mut window, |window| Ok(window.apply_next()?))?;
                samples.time(keep, metric, edit.first);
            }
        }
        let inserted = shapes::node(3 * rows + 10)?;
        let before = *list.rows.get(rows / 2).ok_or("middle row missing")?;
        for (metric, ops) in [
            (
                "middle_insert",
                vec![
                    Op::Create {
                        id: inserted,
                        kind: Kind::View(Props::default()),
                    },
                    Op::Insert {
                        parent: list.content,
                        child: inserted,
                        before,
                    },
                ],
            ),
            (
                "middle_remove",
                vec![
                    Op::Remove {
                        parent: list.content,
                        child: inserted,
                    },
                    Op::Destroy { id: inserted },
                ],
            ),
            (
                "hidden_toggle",
                vec![Op::Patch {
                    id: before,
                    props: PropsPatch {
                        hidden: Patch::Set(true),
                        ..PropsPatch::default()
                    },
                }],
            ),
        ] {
            window.handle().submit(Batch {
                version: PROTOCOL_VERSION,
                ops,
            })?;
            let edit = converge(&mut window, |window| Ok(window.apply_next()?))?;
            samples.time(keep, metric, edit.first);
        }
    }
    Ok(samples)
}

/// A keyed-anchor scenario: from a settled middle position, one commit changes rows
/// above the anchor row (the row containing the viewport's top edge), and a second
/// commit undoes it. Rows below the anchor may move; the anchor row may not.
#[derive(Clone, Copy)]
enum AnchorEdit {
    /// Prepends ten rows at the list start and inserts three 40-point rows directly
    /// above the anchor row, then removes all thirteen.
    PrependRemove,
    /// Grows the three rows above the anchor row from 25 to 60 points, then shrinks
    /// them back.
    ResizeAbove,
}

fn anchor_ops(
    edit: AnchorEdit,
    list: &shapes::ScrollList,
    anchor: usize,
    rows: usize,
    undo: bool,
) -> Result<Vec<dekto_core::Op>> {
    use dekto_core::{Kind, Length, NonNegative, Op, Patch, Props, PropsPatch, Style};
    let sized = |height: f64| -> Result<Style> {
        Ok(Style {
            height: Some(Length::Points(NonNegative::new(height)?)),
            ..Style::default()
        })
    };
    let mut ops = Vec::new();
    match edit {
        AnchorEdit::PrependRemove => {
            let first = *list.rows.first().ok_or("list has rows")?;
            let above = *list.rows.get(anchor).ok_or("the anchor row exists")?;
            for extra in 0..13 {
                let id = shapes::node(rows + 100 + extra)?;
                let before = if extra < 10 { first } else { above };
                if undo {
                    ops.extend([
                        Op::Remove {
                            parent: list.content,
                            child: id,
                        },
                        Op::Destroy { id },
                    ]);
                } else {
                    ops.extend([
                        Op::Create {
                            id,
                            kind: Kind::View(Props {
                                style: (sized(40.0)?).into(),
                                ..Props::default()
                            }),
                        },
                        Op::Insert {
                            parent: list.content,
                            child: id,
                            before,
                        },
                    ]);
                }
            }
        }
        AnchorEdit::ResizeAbove => {
            for row in anchor.saturating_sub(3)..anchor {
                let id = *list.rows.get(row).ok_or("row above exists")?;
                let mut style = sized(if undo { 25.0 } else { 60.0 })?;
                style.background = Some(dekto_core::Color::from([240, 242, 246, 255]).into());
                ops.push(Op::Patch {
                    id,
                    props: PropsPatch {
                        style: Patch::Set(style.into()),
                        ..PropsPatch::default()
                    },
                });
            }
        }
    }
    Ok(ops)
}

fn measure_anchor(name: &'static str, edit: AnchorEdit, rows: usize) -> Result<MeasuredSamples> {
    let mut samples = MeasuredSamples::default();
    for sample in 0..WINDOWS {
        let keep = sample >= MOUNT_WARMUP;
        let mut window = Headless::new()?;
        let list = shapes::lean_list(
            rows,
            window.root(),
            0,
            &shapes::LeanRows::new(shapes::uniform_extent),
        )?;
        mount_measured(&mut window, &list, Some(25.0))?;
        let middle = middle_offset(rows, shapes::uniform_extent)?;
        converge(&mut window, |window| {
            window.scroll_node(list.viewport, 0.0, -middle - 7.0);
            Ok(())
        })?;
        let (anchor, start) = anchor_row(&mut window, &list, rows / 2)?;
        let rank = list
            .rows
            .iter()
            .position(|&row| row == anchor)
            .ok_or("the anchor row is a list row")?;
        let mut worst = 0.0_f64;
        let computed = |window: &mut Headless| {
            window
                .list_window(list.viewport)
                .map_or(0, |state| state.computations)
        };
        let before = computed(&mut window);
        for (scenario, undo) in [("anchor_apply", false), ("anchor_undo", true)] {
            window.handle().submit(dekto_core::Batch {
                version: dekto_core::PROTOCOL_VERSION,
                ops: anchor_ops(edit, &list, rank, rows, undo)?,
            })?;
            let convergence = converge(&mut window, |window| Ok(window.apply_next()?))?;
            samples.converged(keep, "anchor", &convergence);
            let moved = window
                .painted_bounds(anchor)
                .ok_or("the anchor row must stay painted")?
                .y;
            let displacement = f64::from(moved - start);
            worst = worst.max(displacement.abs());
            samples.evidence(
                scenario,
                Evidence {
                    frames: convergence.frames,
                    window: window.list_window(list.viewport),
                    displacement,
                },
            )?;
        }
        // Rows snap to device pixels at scale 1; anything larger moved the anchor.
        if worst >= 1.0 {
            return Err(format!("{name}: anchor row moved {worst} points").into());
        }
        if computed(&mut window) == before {
            return Err(format!("{name}: the edits measured no row").into());
        }
    }
    Ok(samples)
}

/// A zero-cross estimated list with focus inside schedules no candidates, so neither
/// its mount nor a Tab into it may request a continuation frame.
fn measure_zero_cross(rows: usize) -> Result<MeasuredSamples> {
    let mut samples = MeasuredSamples::default();
    for sample in 0..WINDOWS {
        let keep = sample >= MOUNT_WARMUP;
        let mut window = Headless::new()?;
        let list = shapes::lean_list(
            rows,
            window.root(),
            0,
            &shapes::LeanRows {
                cross: Some(0.0),
                focusable: true,
                ..shapes::LeanRows::new(shapes::uniform_extent)
            },
        )?;
        let (_, mount, _) = mount_measured(&mut window, &list, Some(25.0))?;
        samples.converged(keep, "mount", &mount);
        let tab = converge(&mut window, |window| {
            window.native_key_frame("tab");
            Ok(())
        })?;
        samples.time(keep, "tab_frame", tab.first);
        let state = window.list_window(list.viewport);
        if mount.frames != 0 || tab.frames != 0 {
            return Err(format!(
                "zero-cross list requested continuations: mount {}, tab {}",
                mount.frames, tab.frames
            )
            .into());
        }
        if state.is_none_or(|state| state.realized != 0 || state.candidates != 0) {
            return Err(format!("zero-cross list realized rows: {state:?}").into());
        }
        samples.evidence(
            "mount_and_tab",
            Evidence {
                frames: mount.frames + tab.frames,
                window: state,
                displacement: 0.0,
            },
        )?;
    }
    Ok(samples)
}

fn print_measured(rows: usize, shape: &str, samples: MeasuredSamples) -> Result<()> {
    for (metric, mut values) in samples.times {
        print_row(
            format_args!("test,{rows},{shape},distinct,{metric}"),
            3,
            &mut values,
        )?;
    }
    for (scenario, evidence) in samples.evidence {
        let window = evidence.window.unwrap_or(dekto_gpui::headless::ListWindow {
            estimated: false,
            measured: 0,
            realized: 0,
            candidates: 0,
            computations: 0,
        });
        println!(
            "counters,{rows},{shape},{scenario},{},{},{},{},{},{},{:.3}",
            evidence.frames,
            window.estimated,
            window.measured,
            window.realized,
            window.candidates,
            window.computations,
            evidence.displacement
        );
    }
    Ok(())
}

/// The fixed fractional item extent of `list_precision_50k`: 50k rows put row starts
/// past one million points, where f32 offsets would lose the quarter point.
const FRACTIONAL_EXTENT: f64 = 25.25;

fn fractional_extent(_row: usize) -> f64 {
    FRACTIONAL_EXTENT
}

/// Profiler target, selected by `DEKTO_PROFILE_MEASURED=<frames>`: a settled uniform
/// 20k estimated list at its middle, alternating no-change frames with 1pt wheel
/// scrolls so a sampling profiler sees only steady-state measured-list frames.
pub(crate) fn profile_measured(frames: usize) -> Result<()> {
    let rows = 20_000;
    let shape = MeasuredShape {
        name: "list_measured_uniform",
        extent: Some(shapes::uniform_extent),
        estimate: Some(25.0),
        item_extent: 25.0,
    };
    let mut window = Headless::new()?;
    let list = shape.build(&window, rows)?;
    mount_measured(&mut window, &list, shape.estimate)?;
    let middle = middle_offset(rows, shapes::uniform_extent)?;
    converge(&mut window, |window| {
        window.scroll_node(list.viewport, 0.0, -middle - 7.0);
        Ok(())
    })?;
    let start = Instant::now();
    for frame in 0..frames {
        if frame % 2 == 0 {
            window.render_pass();
        } else {
            let delta = if frame % 4 == 1 { -1.0 } else { 1.0 };
            converge(&mut window, |window| {
                window.scroll_node(list.viewport, 0.0, delta);
                Ok(())
            })?;
        }
    }
    println!(
        "profile,{frames},{:.3}",
        start.elapsed().as_secs_f64() * 1e3
    );
    Ok(())
}

/// Measured-extent List B shapes, beside lean fixed baselines with the same rows.
/// Timing rows use the main CSV columns; `counters` rows are deterministic evidence.
pub(crate) fn report_measured_lists() -> Result<()> {
    println!("text,nodes,shape,labels,metric,median_ms,p95_ms,samples");
    println!(
        "counters,rows,shape,scenario,continuation_frames,estimated,measured,realized,candidates,computations,anchor_displacement_pt"
    );
    let lean = |name, extent, estimate| MeasuredShape {
        name,
        extent: Some(extent),
        estimate,
        item_extent: 25.0,
    };
    let mut runs = Vec::new();
    for rows in [5_000, 20_000, 50_000] {
        runs.extend([
            (rows, lean("list_lean_fixed", shapes::uniform_extent, None)),
            (
                rows,
                lean("list_measured_uniform", shapes::uniform_extent, Some(25.0)),
            ),
            (
                rows,
                lean(
                    "list_measured_alternating",
                    shapes::alternating_extent,
                    Some(25.0),
                ),
            ),
        ]);
    }
    runs.extend([
        (
            20_000,
            MeasuredShape {
                name: "list_measured_wrapped",
                extent: None,
                estimate: Some(25.0),
                item_extent: 25.0,
            },
        ),
        (
            20_000,
            lean(
                "list_measured_bad_estimate_1",
                shapes::uniform_extent,
                Some(1.0),
            ),
        ),
        (
            20_000,
            lean(
                "list_measured_bad_estimate_1000",
                shapes::uniform_extent,
                Some(1_000.0),
            ),
        ),
        (
            50_000,
            lean("list_measured_50k", shapes::varied_extent, Some(25.0)),
        ),
        (
            50_000,
            MeasuredShape {
                item_extent: FRACTIONAL_EXTENT,
                ..lean("list_precision_50k", fractional_extent, None)
            },
        ),
    ]);
    // Profiler filter: `DEKTO_MEASURED_SHAPE=<name>` runs only that lean shape,
    // `DEKTO_MEASURED_REPEAT` times, so a sampling profiler sees nothing else.
    if let Ok(only) = std::env::var("DEKTO_MEASURED_SHAPE") {
        let repeat = match std::env::var("DEKTO_MEASURED_REPEAT") {
            Ok(count) => count.parse()?,
            Err(_) => 1,
        };
        for (rows, shape) in runs.into_iter().filter(|(_, shape)| shape.name == only) {
            for _ in 0..repeat {
                print_measured(rows, shape.name, measure_measured(shape, rows)?)?;
            }
        }
        return Ok(());
    }
    for (rows, shape) in runs {
        print_measured(rows, shape.name, measure_measured(shape, rows)?)?;
    }
    for (name, edit) in [
        ("list_anchor_prepend_remove", AnchorEdit::PrependRemove),
        ("list_anchor_resize_above", AnchorEdit::ResizeAbove),
    ] {
        print_measured(20_000, name, measure_anchor(name, edit, 20_000)?)?;
    }
    print_measured(
        1_000,
        "list_measured_zero_cross",
        measure_zero_cross(1_000)?,
    )?;
    Ok(())
}
