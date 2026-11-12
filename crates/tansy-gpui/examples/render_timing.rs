//! Release CPU benchmark:
//! `cargo run --release -p tansy-gpui --features test-support --example render_timing`,
//! optionally followed by `-- --platform-text`.
//! `-- --modal-only` measures per-keystroke controlled input apply, layout and paint
//! over a 10,000-row list, excluding mounting and the first two warm-up edits.
//! `-- --a11y` isolates snapshot build and modeled publication after each drawn
//! frame, with explicit active/inactive gating. It excludes GPUI subtree insertion,
//! repair, listener allocation, consumer diff and platform adapter work. Each shape
//! and frame type discards eight warm-up frames and prints 24 raw samples.
//!
//! Every timed sample is a whole notify-to-drawn frame. GPUI's test harness draws dirty
//! windows when an update returns, so timing `apply_next` covers commit application,
//! derived-state update, layout, prepaint and paint of exactly one frame; the harness
//! checks that one frame was drawn. "No change" times a forced redraw of an unchanged
//! tree. Excludes GPU presentation; glyph rasterization only with `--platform-text`.
//!
//! Text updates come in two kinds: one that changes the label's width but not its line
//! count, and one that adds or removes a wrapped line, which moves every later sibling
//! and, in the `app` shape, every child of a 1,392-child ancestor of the label.
//!
//! `scroll_frame` times one trackpad wheel event over a window-filling scroll list, from
//! input dispatch to the drawn frame, alternating 37pt down and up around the middle of
//! the list; the harness checks that each event drew exactly one frame. For the
//! `scroll_list` shape the `nodes` column counts rows, three nodes each.
//!
//! The `hover_list` shape is the same list with a paint-only hover background and
//! pressed background on every row. `hover_frame` times one pointer move from one row to
//! the next, from input dispatch to the drawn frame; `press_frame` times a press-down
//! or a release on the hovered row; `hover_scroll_frame` times the wheel events of
//! `scroll_frame` with the pointer resting over the list, so each also moves hover to
//! the row now under the pointer. The harness checks each input drew exactly one frame.
//! The `focus_siblings` rows isolate a native Tab transition or focus-visible style
//! change and exactly one drawn frame, excluding GPUI key dispatch. Behavior tests
//! exercise actual platform key dispatch separately.
//! `focus_siblings` is unculled, so every paint-only frame visits all N siblings; Tab restyles two nodes.
//!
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
use std::time::{Duration, Instant};
use tansy_gpui::{
    headless::Headless,
    shapes::{self, Labels, RowOverlays, Shape},
};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

/// Windows per configuration; each mounts once and then runs `UPDATES` of each kind.
const WINDOWS: usize = 25;
/// Windows whose mount is discarded as warm-up.
const MOUNT_WARMUP: usize = 5;
/// Updates of each kind per window; the first `UPDATE_WARMUP` are discarded.
const UPDATES: usize = 6;
const UPDATE_WARMUP: usize = 2;

#[derive(Default)]
struct Samples {
    mount: Vec<Duration>,
    recolour: Vec<Duration>,
    widen: Vec<Duration>,
    relabel: Vec<Duration>,
    unchanged: Vec<Duration>,
}

fn quantiles(samples: &mut [Duration]) -> Result<(f64, f64)> {
    samples.sort_unstable();
    let middle = samples.len() / 2;
    let median = (samples
        .get(middle - 1)
        .ok_or("no lower median")?
        .as_secs_f64()
        + samples.get(middle).ok_or("no upper median")?.as_secs_f64())
        * 500.0;
    let p95 = samples
        .get((samples.len() * 95).div_ceil(100) - 1)
        .ok_or("no p95")?
        .as_secs_f64()
        * 1000.0;
    Ok((median, p95))
}

/// Applies the next queued commit and returns the time to the drawn frame.
fn frame(window: &mut Headless) -> Result<Duration> {
    let before = window.frames();
    let start = Instant::now();
    window.apply_next()?;
    let elapsed = start.elapsed();
    if window.frames() != before + 1 {
        return Err("a commit must draw exactly one frame".into());
    }
    Ok(elapsed)
}

fn measure(shape: Shape, count: usize, labels: Labels, platform_text: bool) -> Result<Samples> {
    let mut samples = Samples::default();
    for sample in 0..WINDOWS {
        let mut window = if platform_text {
            Headless::with_platform_text()?
        } else {
            Headless::new()?
        };
        let mounted = shapes::mount_labelled(shape, count, window.root(), labels)?;
        window.handle().submit(mounted.batch.clone())?;
        let mount = frame(&mut window)?;
        if sample >= MOUNT_WARMUP {
            samples.mount.push(mount);
        }
        for update in 0..UPDATES {
            let keep = update >= UPDATE_WARMUP;
            window
                .handle()
                .submit(shapes::recolour(&mounted, u8::try_from(update)?))?;
            let recolour = frame(&mut window)?;
            let mut text = |text| -> Result<Duration> {
                window
                    .handle()
                    .submit(shapes::relabel(mounted.label, text))?;
                frame(&mut window)
            };
            let widen = [text(shapes::WIDER_LABEL)?, text(shapes::SHORT_LABEL)?];
            let relabel = [text(shapes::LONG_LABEL)?, text(shapes::SHORT_LABEL)?];
            let unchanged = window.render_pass();
            if keep {
                samples.recolour.push(recolour);
                samples.widen.extend(widen);
                samples.relabel.extend(relabel);
                samples.unchanged.push(unchanged);
            }
        }
    }
    Ok(samples)
}

/// Scroll frames over a list of `rows` rows.
fn measure_scroll(rows: usize) -> Result<Vec<Duration>> {
    let mut samples = Vec::new();
    for sample in 0..WINDOWS {
        let mut window = Headless::new()?;
        let list = shapes::scroll_list(rows, window.root(), 0)?;
        for batch in list.batches {
            window.handle().submit(batch)?;
            window.apply_next()?;
        }
        // Start in the middle so both directions move.
        let middle = f32::from(u16::try_from(rows / 2)?) * 20.0;
        if !window.scroll_node(list.viewport, 0.0, -middle) {
            return Err("scroll list was not painted".into());
        }
        for update in 0..2 * UPDATES {
            let delta = if update % 2 == 0 { -37.0 } else { 37.0 };
            let before = window.frames();
            let start = Instant::now();
            window.scroll_node(list.viewport, 0.0, delta);
            let elapsed = start.elapsed();
            if window.frames() != before + 1 {
                return Err("a scroll event must draw exactly one frame".into());
            }
            if sample >= MOUNT_WARMUP && update >= 2 * UPDATE_WARMUP {
                samples.push(elapsed);
            }
        }
    }
    Ok(samples)
}

/// Hover, press and hover-while-scrolling frames over a hoverable list of `rows` rows.
#[derive(Default)]
struct HoverSamples {
    hover: Vec<Duration>,
    press: Vec<Duration>,
    scroll: Vec<Duration>,
}

/// Times `input`, which must draw exactly one frame.
fn input_frame(window: &mut Headless, input: impl FnOnce(&mut Headless)) -> Result<Duration> {
    let before = window.frames();
    let start = Instant::now();
    input(window);
    let elapsed = start.elapsed();
    if window.frames() != before + 1 {
        return Err(format!(
            "an input must draw exactly one frame: before {before}, after {}",
            window.frames()
        )
        .into());
    }
    Ok(elapsed)
}

fn measure_hover(rows: usize) -> Result<HoverSamples> {
    let mut samples = HoverSamples::default();
    for sample in 0..WINDOWS {
        let mut window = Headless::new()?;
        let list = shapes::hover_list(rows, window.root(), 0, &RowOverlays::paint_only())?;
        for batch in list.batches {
            window.handle().submit(batch)?;
            window.apply_next()?;
        }
        let middle = f32::from(u16::try_from(rows / 2)?) * 20.0;
        if !window.scroll_node(list.viewport, 0.0, -middle) {
            return Err("hover list was not painted".into());
        }
        let viewport = window
            .painted_bounds(list.viewport)
            .ok_or("hover list was not painted")?;
        // Two points 25pt apart are always over different rows of about 25pt.
        let left = viewport.x + 40.0;
        let (upper, lower) = ((left, viewport.y + 100.0), (left, viewport.y + 125.0));
        window.move_pointer(lower);
        let keep = sample >= MOUNT_WARMUP;
        for update in 0..2 * UPDATES {
            let point = if update % 2 == 0 { upper } else { lower };
            let hover = input_frame(&mut window, |window| window.move_pointer(point))?;
            let down = input_frame(&mut window, |window| window.press_down(point))?;
            let up = input_frame(&mut window, |window| window.release(point))?;
            let delta = if update % 2 == 0 { -37.0 } else { 37.0 };
            let scroll = input_frame(&mut window, |window| window.scroll_at(point, 0.0, delta))?;
            if keep && update >= 2 * UPDATE_WARMUP {
                samples.hover.push(hover);
                samples.press.extend([down, up]);
                samples.scroll.push(scroll);
            }
        }
    }
    Ok(samples)
}

fn measure_focus(rows: usize) -> Result<(Vec<Duration>, Vec<Duration>)> {
    use tansy_core::{Batch, Kind, NodeId, Op, Overlay, PROTOCOL_VERSION, Props, Style};
    let mut tab = Vec::new();
    let mut visible = Vec::new();
    for _ in 0..WINDOWS {
        let mut window = Headless::new()?;
        let mut operations = Vec::new();
        for index in 0..rows {
            let id = NodeId::new(65536 + u64::try_from(index)?)?;
            operations.push(Op::Create {
                id,
                kind: Kind::View(Props {
                    focusable: true,
                    style: Style {
                        height: Some(tansy_core::Length::Points(tansy_core::NonNegative::new(
                            1.0,
                        )?)),
                        shrink: Some(tansy_core::NonNegative::new(0.0)?),
                        ..Style::default()
                    }
                    .into(),
                    focus_style: Overlay::new(Style {
                        background: Some(tansy_core::Color::from([255, 0, 0, 255])),
                        ..Style::default()
                    }),
                    ..Props::default()
                }),
            });
            operations.push(Op::Append {
                parent: window.root(),
                child: id,
            });
        }
        window.handle().submit(Batch {
            version: PROTOCOL_VERSION,
            ops: operations,
        })?;
        window.apply_next()?;
        window.render_pass();
        for _ in 0..UPDATES {
            window.key("tab", tansy_core::Modifiers::default(), false, false);
            tab.push(input_frame(&mut window, |window| {
                window.native_key_frame("tab");
            })?);
            window.press_down((0.5, 0.5));
            window.release((0.5, 0.5));
            window.render_pass();
            visible.push(input_frame(&mut window, |window| {
                window.native_key_frame("a");
            })?);
        }
    }
    Ok((tab, visible))
}

/// Uses the scroll benchmark's geometry, adding only focusability and a paint overlay.
fn measure_scroll_focus(rows: usize) -> Result<(Vec<Duration>, Vec<Duration>)> {
    use std::collections::HashSet;
    use tansy_core::{Color, Kind, Op, Overlay, Style};
    let mut tab = Vec::new();
    let mut visible = Vec::new();
    for sample in 0..WINDOWS {
        let mut window = Headless::new()?;
        let mut list = shapes::scroll_list(rows, window.root(), 0)?;
        let row_ids: HashSet<_> = list.rows.iter().copied().collect();
        for batch in &mut list.batches {
            for operation in &mut batch.ops {
                if let Op::Create {
                    id,
                    kind: Kind::View(props),
                } = operation
                    && row_ids.contains(id)
                {
                    props.focusable = true;
                    props.focus_style = Overlay::new(Style {
                        background: Some(Color::from([255, 0, 0, 255])),
                        ..Style::default()
                    });
                }
            }
            window.handle().submit(batch.clone())?;
            window.apply_next()?;
        }
        window.native_key_frame("tab");
        // Include both transitions inside the viewport and reveals beyond its edge.
        for update in 0..4 * UPDATES {
            let elapsed = input_frame(&mut window, |window| window.native_key_frame("tab"))?;
            let row = *list.rows.get(update + 1).ok_or("missing focus row")?;
            let bounds = window
                .painted_bounds(row)
                .ok_or("focused row was not revealed")?;
            let point = (bounds.x + 2.0, bounds.y + bounds.height - 2.0);
            window.press_down(point);
            window.release((639.0, 479.0));
            let ring = input_frame(&mut window, |window| window.native_key_frame("a"))?;
            if sample >= MOUNT_WARMUP && update >= UPDATE_WARMUP {
                tab.push(elapsed);
                visible.push(ring);
            }
        }
        if window
            .scroll_offset(list.viewport)
            .is_none_or(|offset| offset.y <= 0.0)
        {
            return Err("Tab must reveal rows beyond the viewport".into());
        }
    }
    Ok((tab, visible))
}

fn report_scroll_and_hover() -> Result<()> {
    for rows in [5_000, 20_000] {
        let (mut tab, mut visible) = measure_scroll_focus(rows)?;
        for (metric, values) in [
            ("tab_frame", &mut tab),
            ("focus_visible_frame", &mut visible),
        ] {
            let (median, p95) = quantiles(values)?;
            println!(
                "test,{rows},scroll_list,distinct,{metric},{median:.3},{p95:.3},{}",
                values.len()
            );
        }
        let mut samples = measure_scroll(rows)?;
        let (median, p95) = quantiles(&mut samples)?;
        println!(
            "test,{rows},scroll_list,distinct,scroll_frame,{median:.3},{p95:.3},{}",
            samples.len()
        );
    }
    for rows in [5_000, 20_000] {
        let mut samples = measure_hover(rows)?;
        for (metric, values) in [
            ("hover_frame", &mut samples.hover),
            ("press_frame", &mut samples.press),
            ("hover_scroll_frame", &mut samples.scroll),
        ] {
            let (median, p95) = quantiles(values)?;
            println!(
                "test,{rows},hover_list,distinct,{metric},{median:.3},{p95:.3},{}",
                values.len()
            );
        }
    }
    Ok(())
}

fn mount_list(window: &mut Headless, list: &shapes::ScrollList) -> Result<Duration> {
    let mut mount = Duration::ZERO;
    for batch in &list.batches {
        window.handle().submit(batch.clone())?;
        let start = Instant::now();
        window.apply_next()?;
        mount += start.elapsed();
    }
    Ok(mount)
}

fn visible_list_text(
    window: &mut Headless,
    list: &shapes::ScrollList,
) -> Result<tansy_core::NodeId> {
    for index in 0..list.rows.len() {
        if window
            .painted_bounds(shapes::node(3 + index * 3)?)
            .is_some()
        {
            return Ok(shapes::node(4 + index * 3)?);
        }
    }
    Err("text update requires a painted paragraph".into())
}

fn report_lists() -> Result<()> {
    use std::collections::BTreeMap;
    use tansy_core::{Batch, Kind, Op, PROTOCOL_VERSION, Patch, Props, PropsPatch};
    for rows in [5_000, 20_000] {
        for native in [false, true] {
            let mut samples: BTreeMap<&str, Vec<Duration>> = BTreeMap::new();
            for sample in 0..WINDOWS {
                let mut window = Headless::new()?;
                let list = if native {
                    shapes::list(rows, window.root(), 0)?
                } else {
                    shapes::scroll_list(rows, window.root(), 0)?
                };
                let mount = mount_list(&mut window, &list)?;
                let mut record = |metric, elapsed| {
                    if sample >= MOUNT_WARMUP {
                        samples.entry(metric).or_default().push(elapsed);
                    }
                };
                record("first_mount", mount);
                record("no_change_frame", window.render_pass());
                let middle = f32::from(u16::try_from(rows / 2)?) * 25.0;
                window.scroll_node(list.viewport, 0.0, -middle - 7.0);
                record(
                    "scroll_frame",
                    input_frame(&mut window, |window| {
                        window.scroll_node(list.viewport, 0.0, -1.0);
                    })?,
                );
                record(
                    "window_change_frame",
                    input_frame(&mut window, |window| {
                        window.scroll_node(list.viewport, 0.0, -2_800.0);
                    })?,
                );
                let in_window = visible_list_text(&mut window, &list)?;
                let off_window = shapes::node(4)?;
                for (metric, target) in [
                    ("text_update_in_window", in_window),
                    ("text_update_off_window", off_window),
                ] {
                    window
                        .handle()
                        .submit(shapes::relabel(target, "New row content"))?;
                    record(metric, frame(&mut window)?);
                }
                let inserted = shapes::node(3 * rows + 10)?;
                let before = *list.rows.get(rows / 2).ok_or("middle row missing")?;
                let mut commit = |metric, ops| -> Result<()> {
                    window.handle().submit(Batch {
                        version: PROTOCOL_VERSION,
                        ops,
                    })?;
                    record(metric, frame(&mut window)?);
                    Ok(())
                };
                commit(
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
                )?;
                commit(
                    "middle_remove",
                    vec![
                        Op::Remove {
                            parent: list.content,
                            child: inserted,
                        },
                        Op::Destroy { id: inserted },
                    ],
                )?;
                commit(
                    "hidden_toggle",
                    vec![Op::Patch {
                        id: before,
                        props: PropsPatch {
                            hidden: Patch::Set(true),
                            ..PropsPatch::default()
                        },
                    }],
                )?;
            }
            report_list_samples(rows, native, samples)?;
        }
    }
    Ok(())
}

fn report_list_samples(
    rows: usize,
    native: bool,
    samples: std::collections::BTreeMap<&str, Vec<Duration>>,
) -> Result<()> {
    for (metric, mut values) in samples {
        let (median, p95) = quantiles(&mut values)?;
        println!(
            "test,{rows},{},distinct,{metric},{median:.3},{p95:.3},{}",
            if native { "list" } else { "scroll_list" },
            values.len()
        );
    }
    Ok(())
}

/// Isolates accessibility work after each production frame; excludes platform adapter work.
fn report_accessibility() -> Result<()> {
    println!("shape,frame,active,build_ms,publish_ms,total_ms,nodes,listeners,builds");
    for name in ["list", "scroll", "app"] {
        let mut harness = shapes::AccessibilityHarness::new()?;
        let shape = shapes::accessibility_shape(name)?;
        for batch in shape.batches {
            harness.apply(batch)?;
        }
        if !harness.scroll(shape.middle) {
            return Err("initial scroll did not move".into());
        }
        for active in [false, true] {
            for metric in ["no_change", "scroll", "text"] {
                for frame in 0..32 {
                    match metric {
                        "scroll" => {
                            if !harness.scroll(if frame % 2 == 0 { -37.0 } else { 37.0 }) {
                                return Err("measured scroll did not move".into());
                            }
                        }
                        "text" => harness.apply(shapes::relabel(
                            shape.label,
                            if frame % 2 == 0 {
                                shapes::WIDER_LABEL
                            } else {
                                shapes::SHORT_LABEL
                            },
                        ))?,
                        _ => harness.redraw(),
                    }
                    let sample = harness.publish(active);
                    if frame >= 8 {
                        println!(
                            "{name},{metric},{active},{:.6},{:.6},{:.6},{},{},{}",
                            sample.build.as_secs_f64() * 1000.0,
                            sample.emit.as_secs_f64() * 1000.0,
                            (sample.build + sample.emit).as_secs_f64() * 1000.0,
                            sample.nodes,
                            sample.listeners,
                            sample.builds
                        );
                    }
                }
            }
        }
    }
    Ok(())
}

fn report_modal_input() -> Result<()> {
    let mut samples = Vec::new();
    for _ in 0..WINDOWS {
        let mut window = Headless::new()?;
        let modal = shapes::modal_input(window.root())?;
        for batch in modal.batches {
            window.handle().submit(batch)?;
            window.apply_next()?;
        }
        for update in 0..2 * UPDATES {
            let revision = window
                .inspect(|tree| {
                    tree.edit_state(modal.input)
                        .map(tansy_core::editing::EditState::revision)
                })
                .ok_or("modal input has edit state")?;
            let text = "x".repeat(update + 1);
            window.handle().submit(tansy_core::Batch {
                version: tansy_core::PROTOCOL_VERSION,
                ops: vec![tansy_core::Op::SetInputState(
                    tansy_core::InputStateRequest::new(modal.input, revision, Some(text), None)?,
                )],
            })?;
            let elapsed = frame(&mut window)?;
            if update >= UPDATE_WARMUP {
                samples.push(elapsed);
            }
        }
    }
    let (median, p95) = quantiles(&mut samples)?;
    println!(
        "test,10000,modal_input,distinct,typing_frame,{median:.3},{p95:.3},{}",
        samples.len()
    );
    Ok(())
}

/// Controlled and native keystrokes in a 10k-paragraph field with a 40-row viewport.
fn report_multiline_typing(native: bool) -> Result<()> {
    use tansy_core::editing::{ByteOffset, EditCommand};
    use tansy_core::{
        Batch, InputEnter, Kind, Length, Multiline, NodeId, NonNegative, Op, TextInputProps,
    };
    let mut samples = Vec::new();
    let mut edit_samples = Vec::new();
    let mut frame_samples = Vec::new();
    for _ in 0..WINDOWS {
        let mut window = Headless::new()?;
        let input = NodeId::new(65_536)?;
        let mut content =
            "abcdefghijklmnopqrstuvwxyz abcdefghijklmnopqrstuvwxyz abcde\n".repeat(10_000);
        let mut props = TextInputProps {
            value: Some(content.clone()),
            multiline: Some(Multiline::new(InputEnter::Newline, 40, Some(40))?),
            ..TextInputProps::default()
        };
        props.props.style.width = Some(Length::Points(NonNegative::new(500.)?));
        props.props.style.font_size = Some(NonNegative::new(8.)?);
        props.props.style.line_height = Some(NonNegative::new(10.)?);
        window.handle().submit(Batch {
            version: tansy_core::PROTOCOL_VERSION,
            ops: vec![
                Op::Create {
                    id: input,
                    kind: Kind::TextInput(Box::new(props)),
                },
                Op::Append {
                    parent: window.root(),
                    child: input,
                },
            ],
        })?;
        window.apply_next()?;
        if native {
            window.native_edit_frame(
                input,
                EditCommand::MoveTo {
                    offset: ByteOffset(1),
                    extend: false,
                },
            )?;
        }
        for update in 0..2 * UPDATES {
            let before = window.frames();
            let elapsed = if native {
                let start = Instant::now();
                let editing = window.native_edit_frame(
                    input,
                    EditCommand::Replace {
                        range: None,
                        text: "x",
                    },
                )?;
                let elapsed = start.elapsed();
                if update >= UPDATE_WARMUP {
                    edit_samples.push(editing);
                    frame_samples.push(elapsed.saturating_sub(editing));
                }
                elapsed
            } else {
                let revision = window
                    .inspect(|tree| {
                        tree.edit_state(input)
                            .map(tansy_core::editing::EditState::revision)
                    })
                    .ok_or("multiline edit state")?;
                content.insert(1, 'x');
                window.handle().submit(Batch {
                    version: tansy_core::PROTOCOL_VERSION,
                    ops: vec![Op::SetInputState(tansy_core::InputStateRequest::new(
                        input,
                        revision,
                        Some(content.clone()),
                        None,
                    )?)],
                })?;
                frame(&mut window)?
            };
            assert_eq!(window.frames(), before + 1, "one frame per edit");
            if update >= UPDATE_WARMUP {
                samples.push(elapsed);
            }
        }
    }
    let metric = if native {
        "multiline_native_typing"
    } else {
        "multiline_typing"
    };
    print_multiline_metric(metric, "typing_frame", &mut samples)?;
    if native {
        print_multiline_metric(metric, "core_edit", &mut edit_samples)?;
        print_multiline_metric(metric, "render_frame", &mut frame_samples)?;
    }
    Ok(())
}

fn print_multiline_metric(metric: &str, phase: &str, samples: &mut [Duration]) -> Result<()> {
    let (median, p95) = quantiles(samples)?;
    println!(
        "test,10000,{metric},distinct,{phase},{median:.3},{p95:.3},{}",
        samples.len()
    );
    Ok(())
}

fn main() -> Result<()> {
    if std::env::args().any(|argument| argument == "--multiline-only") {
        report_multiline_typing(false)?;
        return report_multiline_typing(true);
    }
    if std::env::args().any(|argument| argument == "--modal-only") {
        return report_modal_input();
    }
    if std::env::args().any(|argument| argument == "--a11y") {
        return report_accessibility();
    }
    if let Ok(frames) = std::env::var("TANSY_PROFILE_MEASURED") {
        return profile_measured(frames.parse()?);
    }
    if std::env::args().any(|argument| argument == "--list-measured-only") {
        return report_measured_lists();
    }
    if std::env::args().any(|argument| argument == "--list-only") {
        return report_lists();
    }
    if std::env::args().any(|argument| argument == "--focus-only") {
        for rows in [5_000, 20_000] {
            let (mut tab, mut visible) = measure_focus(rows)?;
            for (metric, values) in [
                ("tab_frame", &mut tab),
                ("focus_visible_frame", &mut visible),
            ] {
                let (median, p95) = quantiles(values)?;
                println!(
                    "test,{rows},focus_siblings,repeated,{metric},{median:.3},{p95:.3},{}",
                    values.len()
                );
            }
        }
        return Ok(());
    }
    let platform_text = std::env::args().any(|argument| argument == "--platform-text");
    println!("text,nodes,shape,labels,metric,median_ms,p95_ms,samples");
    let configurations: Vec<(usize, Shape, Labels)> = if platform_text {
        vec![
            (5_000, Shape::App, Labels::Repeated),
            (5_000, Shape::App, Labels::Distinct),
            (20_000, Shape::App, Labels::Repeated),
            (20_000, Shape::App, Labels::Distinct),
        ]
    } else {
        [5_000, 20_000]
            .into_iter()
            .flat_map(|count| {
                [
                    (count, Shape::Siblings, Labels::Repeated),
                    (count, Shape::App, Labels::Repeated),
                    (count, Shape::Reflow, Labels::Distinct),
                ]
            })
            .collect()
    };
    for (count, shape, labels) in configurations {
        let mut samples = measure(shape, count, labels, platform_text)?;
        for (metric, values) in [
            ("first_mount", &mut samples.mount),
            ("paint_only_update", &mut samples.recolour),
            ("text_width_update", &mut samples.widen),
            ("text_reflow_update", &mut samples.relabel),
            ("no_change_frame", &mut samples.unchanged),
        ] {
            let (median, p95) = quantiles(values)?;
            println!(
                "{},{count},{},{},{metric},{median:.3},{p95:.3},{}",
                if platform_text { "platform" } else { "test" },
                shape.name(),
                match labels {
                    Labels::Repeated => "repeated",
                    Labels::Distinct => "distinct",
                },
                values.len()
            );
        }
    }
    if !platform_text {
        report_scroll_and_hover()?;
        if !std::env::args().any(|argument| argument == "--existing-only") {
            report_lists()?;
        }
    }
    if !platform_text {
        for rows in [5_000, 20_000] {
            let (mut tab, mut visible) = measure_focus(rows)?;
            for (metric, values) in [
                ("tab_frame", &mut tab),
                ("focus_visible_frame", &mut visible),
            ] {
                let (median, p95) = quantiles(values)?;
                println!(
                    "test,{rows},focus_siblings,repeated,{metric},{median:.3},{p95:.3},{}",
                    values.len()
                );
            }
        }
    }
    Ok(())
}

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
    window: Option<tansy_gpui::headless::ListWindow>,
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
) -> Result<(tansy_core::NodeId, f32)> {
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
    #[allow(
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
#[allow(
    clippy::too_many_lines,
    reason = "one linear benchmark script per window"
)]
fn measure_measured(shape: MeasuredShape, rows: usize) -> Result<MeasuredSamples> {
    use tansy_core::{Batch, Kind, Op, PROTOCOL_VERSION, Patch, Props, PropsPatch};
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
) -> Result<Vec<tansy_core::Op>> {
    use tansy_core::{Kind, Length, NonNegative, Op, Patch, Props, PropsPatch, Style};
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
                style.background = Some(tansy_core::Color::from([240, 242, 246, 255]));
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
            window.handle().submit(tansy_core::Batch {
                version: tansy_core::PROTOCOL_VERSION,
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
        let (median, p95) = quantiles(&mut values)?;
        println!(
            "test,{rows},{shape},distinct,{metric},{median:.3},{p95:.3},{}",
            values.len()
        );
    }
    for (scenario, evidence) in samples.evidence {
        let window = evidence.window.unwrap_or(tansy_gpui::headless::ListWindow {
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

/// Profiler target, selected by `TANSY_PROFILE_MEASURED=<frames>`: a settled uniform
/// 20k estimated list at its middle, alternating no-change frames with 1pt wheel
/// scrolls so a sampling profiler sees only steady-state measured-list frames.
fn profile_measured(frames: usize) -> Result<()> {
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
fn report_measured_lists() -> Result<()> {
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
    // Profiler filter: `TANSY_MEASURED_SHAPE=<name>` runs only that lean shape,
    // `TANSY_MEASURED_REPEAT` times, so a sampling profiler sees nothing else.
    if let Ok(only) = std::env::var("TANSY_MEASURED_SHAPE") {
        let repeat = match std::env::var("TANSY_MEASURED_REPEAT") {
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
