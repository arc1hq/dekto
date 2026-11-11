//! Release CPU benchmark:
//! `cargo run --release -p tansy-gpui --features test-support --example render_timing`,
//! optionally followed by `-- --platform-text`.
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
                    },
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

fn main() -> Result<()> {
    if std::env::args().any(|argument| argument == "--a11y") {
        return report_accessibility();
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
