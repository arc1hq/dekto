//! `-- --table-only` measures a 100k-row windowed Table beside a plain flow List:
//! 8 Text cells, 24pt rows, 28pt header, 1pt rule, stripes off. Runs 600pt and
//! 1829pt windows (about 75 rows), no overscan, 256 rows mounted, no responder.
//! CSV is `table,shape,metric,median_ms,p95_ms,samples`, 100 samples after 20 warmups.
//! Quiet forces one frame; scroll steps 24pt; first/last dividers move 1pt; window
//! width alternates by 10pt under lastColumn/uniform priorities. Input timings
//! include dispatch and exactly one drawn frame; counters/assertions are untimed.
//! Fails on unexpected frame counts or mirror restyles (2 per realized row on drag,
//! 1 on lastColumn resize, 8 on uniform resize, zero on quiet/control; the lastDrag
//! shape's header uses drag "last", so divider k restyles (8 - k) per row). Timing is
//! observational: compare quiet (+3%), scroll (equal), and drag (2ms) design targets.
//!
//! `-- --list-scroll-only` runs bounded imperative list-scroll shapes (SC5).
//! `-- --sticky-focus-only` adds four alternating control/sticky rounds for
//! production key dispatch, adjacent Tab, forward/reverse gap waits and separate
//! mounting/landing frames, plus native accessibility Focus reveals. CSV counters
//! distinguish whole-frame selections from per-decision work (not isolated here).
//!
//! `-- --sticky-only` runs fixed/measured sectioned List C scripts at 10k/100k/1M
//! rows, 100/1k/10k headers, both backing scales and horizontal 10k controls.
//! Four rounds alternate metadata-free and sticky runs with identical scripted
//! reservoir pins. CSV includes median/p95 whole frames, isolated a11y publication,
//! selection comparisons, mounted/logical prefix queries, budgets and requests.
//! Gates fail on repeated identical requests, more than three reservoir runs,
//! more than 32 intrinsic computations or 512 admissions, logarithmic selection
//! work, or a stalled responder that does not answer exactly once on release.
//! Timings exclude GPU presentation and remain observational, with no timing gate.
//! `-- --sticky-extra-row` restricts this to ordinary vertical scale-1 shapes and
//! paints an equivalent absolute row in metadata-free controls. Measured controls
//! retain the initial 35pt height; subtree and quad counts match later headers.
//!
//! `-- --selection-only` runs the selectable Text cost shapes (SEL-S6): quiet frames
//! over 5,000 and 20,000 Text siblings that are plain, selectable or carry a
//! `hover_style` instead; a quiet frame with a select-all of a 1 MiB, 20,000-row
//! paragraph in a `ScrollView` beside the same frame with no selection; one drag step
//! over a 100,000-line paragraph; a double click in a 1 MiB line with no spaces; and
//! Cmd+C of a 1 MiB selection. Rows are `selection,<shape>,<metric>,<median ms>,<p95
//! ms>,<samples>`; each sample includes the one frame it draws. Timing is never asserted.
//!
//! `-- --drag-only` runs the reorder move dispatch shapes (DND-R4): one held pointer
//! move while a row of a reorderable fixed 20,000-row list, or of a windowed
//! 100,000-row list with 64 rows mounted and no responder, is dragged, alternating
//! between two insertion gaps. Rows are `drag,<shape>,<metric>,<median ms>,<p95 ms>,
//! <samples>`; a sample is `Window::dispatch_event` alone, without the frame it causes.
//! Then (DND-R5) a quiet frame of a fixed 20,000-row list whose dragged row is a
//! 50-node subtree, without a session (`quiet_frame`) and with the pointer still during
//! the drag (`frame_with_preview`). Then (DND-R6) one drawn frame of the first drag
//! after 16 ms of executor time, with the pointer still mid-list (`drag_frame`) and 31
//! points into the bottom auto-scroll band (`autoscroll_frame`). Then (DESIGN §7) a file
//! drag from another app over 5,000 absolutely placed sibling drop targets
//! (`file_5000_siblings`): a quiet frame without a session, moves alternating between
//! two targets and one-point moves inside one target, each as its dispatch
//! (`file_move_dispatch`, `file_move_same_target_dispatch`) and the one frame it draws
//! (`..._frame`, the whole step minus the dispatch), and a quiet frame with the session
//! still (`file_drag_frame`). The run fails when the press does not become a drag, a
//! frame scrolls other than as named, a file-drag move draws other than one frame,
//! resolves the wrong target, or restyles other than two nodes (a target change) or
//! none (the same target). Timing is never asserted.
//!
//! Release CPU benchmark:
//! `cargo run --release -p tansy-gpui --features test-support --example render_timing`,
//! optionally followed by `-- --platform-text`.
//! `-- --modal-only` measures per-keystroke controlled input apply, layout and paint
//! over a 10,000-row list, excluding mounting and the first two warm-up edits.
//! `-- --sheet-only` measures frames of an open sheet over 5,000 siblings, mid-entry
//! (`fade`, the clock held 100 ms in) and after it (`quiet`).
//! `-- --window-drag-only` times a primary press-down and release, each with its
//! drawn frame, at the bottom of a depth-64 chain under a `window_drag` View (the
//! claim walks all 65 nodes) and under a plain View (the ordinary press pipeline).
//! CSV is `shape,depth,metric,median_ms,p95_ms,samples`, 100 samples after 20
//! warmups. Each claimed sample asserts that a paragraph selection survived it and
//! each plain one that it was cleared, so a claim that silently fails is an error.
//!
//! `-- --stepper-only` measures native Stepper chrome (ST-4): quiet frames of 1,000 idle
//! Steppers in 40 non-shrinking rows of 25 (about 450 on screen) beside the same grid of
//! plain Views with one rounded 20 x 26 background each (`views_1000`), with a
//! check that 5 s of clock then draws no frame and queues none (no timer work), and one
//! held Stepper over 5,000 plain siblings: `tick` is one 100 ms repeat wake plus the
//! frame it draws, `held_quiet` a full frame of that held state with no wake. Fails
//! unless every tick changes the value and draws exactly one frame.
//! `-- --date-keys-only` measures the date picker field (DP-9a, DESIGN §7). A focused
//! Stepper alone in an active window, entered by Tab: `steppers_up` presses Up on a
//! numeric one, `date_up` on an en-US date one (`M/d/y`, month segment), and
//! `date_digit` / `date_digit_commit` type a day digit that buffers, then a second that
//! commits day 12 or 13 in turn. `key_frame` is GPUI key dispatch plus the one frame it
//! draws; `dispatch` is the dispatch alone. A key fails the run unless it draws exactly
//! one frame, changes the value (Up, the committing digit) or leaves it (the buffering
//! digit), and, on a date key, converts no style, writes no layout, measures no text
//! and shapes at most one line. `max_shapes_per_key` rows repeat one count in the value
//! columns: the date line's reshapes. The `*_ratio` rows are `date_up` / `steppers_up`
//! at the median and p99 of `key_frame` and of `dispatch` (DESIGN §7's key-to-frame-
//! request), beside its p99 target of 1.2; they are printed, never asserted. Then 5 s of clock over the
//! focused field must draw nothing (A1). Quiet frames cover the `--stepper-only` grid of
//! numeric Steppers (`steppers_1000`) and of date Steppers (`date_quiet_1000`; and
//! `_wide`, a 2,500-point window where as many date leaves show as numeric ones in
//! 640 points; `visible_leaves` counts the leaves whose box meets the window). A quiet
//! frame that shapes a line or writes layout fails the run, as does an idle clock that
//! draws.
//! CSV is `date,shape,metric,median_ms,p95_ms,p99_ms,samples`, 100 samples after 20
//! warmups.
//! `-- --calendar-keys-only` measures grid focus groups (DP-9a): a 42-cell grid of
//! `columns: 7` (cells are focusable, pressable Views placed absolutely on an 18-point
//! pitch with a `focus_style` ring, as DP-8's calendar), entered by Tab, then Down,
//! Right, Up and Left in turn, each as dispatch plus one frame (`grid_42_<key>`). Then
//! 100 keys over 1,000 cells 7 and 100 wide (`grid_1000_c<columns>`), a net-zero walk.
//! Every key fails the run unless it draws one frame, focuses the expected cell and
//! makes at most 4 x (columns + 3) focus visits; `visits` rows give the largest and
//! the total. No JS responder.
//! `-- --outline-only` measures a 10,000-row windowed outline (levels 1 to 4, every
//! third row expandable) with its first 256 rows mounted: a `quiet` frame and a
//! `scroll` frame (a 40-point wheel step inside the mounted rows plus its frame). It
//! fails unless the native gutter placed row content.
//! `-- --multiline-only` measures a 10,000-paragraph field with a 40-row viewport:
//! controlled and native typing, then a row move with the caret's rows unpainted,
//! Page Down, Cmd+Backspace mid-row and a drag step into a row out of view, each
//! through GPUI input dispatch plus its one drawn frame, excluding two warm-up samples
//! per window.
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
//!
//! `-- --windowed-only` runs only the List C shapes: windowed lists of 10k, 100k and 1M
//! logical rows with no row mounted until native asks, answered by an in-process
//! scripted responder that commits what the JS `List` would (row creates and destroys
//! plus one `list_rows` at the request's revision) before the next wheel step. Each
//! wheel step is one viewport (`fling_frame`, `jump_frame`); the answer's commit is
//! `mount_frame` and measurement continuations are `continuation_frame`. `wcounters`
//! rows count native posts apart from responder deliveries and answers, and count
//! wheel frames whose viewport showed a placeholder, both right after the wheel frame
//! and after the step's answers settled. `TANSY_WINDOWED_SHAPE=<name>` runs one shape.
//! The run fails when a shape exceeds the mounted reservoir's node count, a prepend
//! moves the anchor row, held JS is not answered exactly once on release, or the
//! surface keeps requesting frames after settling; timing is never asserted.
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
            let delta = if update.is_multiple_of(2) {
                -37.0
            } else {
                37.0
            };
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
            let point = if update.is_multiple_of(2) {
                upper
            } else {
                lower
            };
            let hover = input_frame(&mut window, |window| window.move_pointer(point))?;
            let down = input_frame(&mut window, |window| window.press_down(point))?;
            let up = input_frame(&mut window, |window| window.release(point))?;
            let delta = if update.is_multiple_of(2) {
                -37.0
            } else {
                37.0
            };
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

/// The multiline benchmark field: 10,000 one-row paragraphs, 500 points wide, with a
/// fixed 40-row viewport of 10-point rows; its first frame is drawn.
struct MultilineField {
    window: Headless,
    input: tansy_core::NodeId,
    content: String,
}

/// Row height of `MultilineField`.
const FIELD_ROW: f32 = 10.0;

/// UTF-8 bytes per paragraph of `MultilineField`, its newline included.
const PARAGRAPH: usize = 60;

/// Viewport rows of `MultilineField`.
const FIELD_ROWS: u64 = 40;

impl MultilineField {
    fn new() -> Result<Self> {
        use tansy_core::{
            Batch, InputEnter, Kind, Length, Multiline, NodeId, NonNegative, Op, TextInputProps,
        };
        let mut window = Headless::new()?;
        let input = NodeId::new(65_536)?;
        let content =
            "abcdefghijklmnopqrstuvwxyz abcdefghijklmnopqrstuvwxyz abcde\n".repeat(10_000);
        debug_assert_eq!(content.len(), PARAGRAPH * 10_000);
        let mut props = TextInputProps {
            value: Some(content.clone()),
            multiline: Some(Multiline::new(
                InputEnter::Newline,
                FIELD_ROWS,
                Some(FIELD_ROWS),
            )?),
            ..TextInputProps::default()
        };
        props.props.style.width = Some(Length::Points(NonNegative::new(500.)?));
        props.props.style.font_size = Some(NonNegative::new(8.)?);
        props.props.style.line_height = Some(NonNegative::new(f64::from(FIELD_ROW))?);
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
        Ok(Self {
            window,
            input,
            content,
        })
    }
}

/// Controlled and native keystrokes in a 10k-paragraph field with a 40-row viewport.
fn report_multiline_typing(native: bool) -> Result<()> {
    use tansy_core::editing::{ByteOffset, EditCommand};
    use tansy_core::{Batch, Op};
    let mut samples = Vec::new();
    let mut edit_samples = Vec::new();
    let mut frame_samples = Vec::new();
    for _ in 0..WINDOWS {
        let MultilineField {
            mut window,
            input,
            mut content,
        } = MultilineField::new()?;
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

/// A multiline key or pointer path measured by `report_multiline_navigation`.
#[derive(Clone, Copy)]
enum Navigation {
    /// Up and Down alternately, each pressed with the view scrolled to the top, so the
    /// caret's row and its neighbours, about 5,000 rows down, are not painted.
    RowMove,
    /// Page Down from a painted caret row about 5,000 rows down.
    PageDown,
    /// Cmd+Backspace in the middle of a row about 5,000 rows down; an untimed undo
    /// restores the row before the next sample.
    DeleteToLineStart,
    /// One drag step, alternately 1.5 and 4.5 rows below the viewport, to a row it
    /// does not show, extending a selection that began about 5,000 rows down. The
    /// frame's caret reveal scrolls the head's row into view, so the selection grows.
    Drag,
}

/// The Command modifier alone.
const COMMAND: tansy_core::Modifiers = tansy_core::Modifiers {
    control: false,
    alt: false,
    shift: false,
    platform: true,
    function: false,
};

impl Navigation {
    /// Sends the timed input of sample `update` and draws its frame; returns the
    /// dispatch alone.
    fn step(
        self,
        window: &mut Headless,
        update: usize,
        bounds: tansy_gpui::headless::PaintedBounds,
    ) -> Duration {
        let plain = tansy_core::Modifiers::default();
        match self {
            Self::RowMove => window.timed_key_down(
                if update.is_multiple_of(2) {
                    "down"
                } else {
                    "up"
                },
                plain,
            ),
            Self::PageDown => window.timed_key_down("pagedown", plain),
            Self::DeleteToLineStart => window.timed_key_down("backspace", COMMAND),
            Self::Drag => {
                let rows_below = if update.is_multiple_of(2) { 1.5 } else { 4.5 };
                let (centre_x, _) = bounds.center();
                window.timed_drag((centre_x, bounds.y + bounds.height + rows_below * FIELD_ROW))
            }
        }
    }

    /// Whether a sample moved the field from `before` to `after` as this path must,
    /// given where the click placed the caret.
    fn took_effect(
        self,
        placed: FieldState,
        before: Observation,
        after: Observation,
    ) -> Result<bool> {
        Ok(match self {
            // The keyed reveal brings the far caret row back into view.
            Self::RowMove => after.state.head != before.state.head && after.offset > 0.0,
            Self::PageDown => after.state.head > before.state.head && after.offset > before.offset,
            Self::DeleteToLineStart => {
                after.state.length < placed.length && after.state.head < before.state.head
            }
            // The head lands in a row the viewport did not show; the frame's caret
            // reveal then scrolls it into view.
            Self::Drag => {
                let row = f64::from(u32::try_from(after.state.head / PARAGRAPH)?);
                let last_shown = f64::from(before.offset) / f64::from(FIELD_ROW)
                    + f64::from(u32::try_from(FIELD_ROWS)?);
                after.state.anchor == placed.head
                    && after.state.head != before.state.head
                    && row >= last_shown
                    && after.offset > before.offset
            }
        })
    }

    fn metric(self) -> &'static str {
        match self {
            Self::RowMove => "multiline_row_move",
            Self::PageDown => "multiline_page_down",
            Self::DeleteToLineStart => "multiline_delete_to_line_start",
            Self::Drag => "multiline_drag",
        }
    }
}

/// Selection and text length of the field's input, in UTF-8 bytes.
#[derive(Clone, Copy, PartialEq, Eq)]
struct FieldState {
    anchor: usize,
    head: usize,
    length: usize,
}

fn field_state(window: &mut Headless, input: tansy_core::NodeId) -> Result<FieldState> {
    window
        .inspect(|tree| {
            tree.edit_state(input).map(|edit| {
                let selection = edit.selection();
                FieldState {
                    anchor: selection.anchor.0,
                    head: selection.head.0,
                    length: edit.text().len(),
                }
            })
        })
        .ok_or_else(|| "multiline edit state".into())
}

/// The field's edit state and vertical scroll offset, in points.
#[derive(Clone, Copy)]
struct Observation {
    state: FieldState,
    offset: f32,
}

impl Observation {
    fn of(window: &mut Headless, input: tansy_core::NodeId) -> Result<Self> {
        Ok(Self {
            state: field_state(window, input)?,
            offset: window
                .scroll_offset(input)
                .ok_or("multiline scroll offset")?
                .y,
        })
    }
}

/// The MTI-6 key and pointer paths in the typing benchmark's field. Each sample is one
/// key-down or drag step through GPUI's input dispatch to the production handler, plus
/// the one frame it draws (`*_frame`); `command` is the dispatch alone (GPUI routing,
/// renderer caret planning or hit testing, the core command and its snapshot) and
/// `render_frame` the rest. Positioning between samples (wheel scrolls, the undo) is
/// untimed and draws its own frames.
fn report_multiline_navigation(navigation: Navigation) -> Result<()> {
    let mut samples = Vec::new();
    let mut command_samples = Vec::new();
    let mut frame_samples = Vec::new();
    for _ in 0..WINDOWS {
        let MultilineField {
            mut window, input, ..
        } = MultilineField::new()?;
        // Every path starts about halfway into the text: snapshot and core costs grow
        // with the caret's byte offset.
        if !window.scroll_node(input, 0.0, -5_000.0 * FIELD_ROW) {
            return Err("multiline field was not painted".into());
        }
        // Focuses the field and places the caret mid-row, 20 rows into the viewport.
        if !window.click_node(input) {
            return Err("multiline field was not painted".into());
        }
        let bounds = window.painted_bounds(input).ok_or("multiline bounds")?;
        let placed = field_state(&mut window, input)?;
        if matches!(navigation, Navigation::Drag) {
            window.press_down(bounds.center());
        } else {
            // GPUI redraws before dispatching the first key after pointer input, to
            // switch to keyboard modality; that draw belongs to no sample. The pair
            // returns the caret to where the click put it.
            window.timed_key_down("down", tansy_core::Modifiers::default());
            window.timed_key_down("up", tansy_core::Modifiers::default());
            if field_state(&mut window, input)? != placed {
                return Err("the modality keys did not return the caret".into());
            }
        }
        for update in 0..2 * UPDATES {
            if matches!(navigation, Navigation::RowMove) {
                window.scroll_node(input, 0.0, 1.0e9);
                if Observation::of(&mut window, input)?.offset != 0.0 {
                    return Err("the view did not scroll to the top".into());
                }
            }
            let before = Observation::of(&mut window, input)?;
            let frames = window.frames();
            let start_time = Instant::now();
            let command = navigation.step(&mut window, update, bounds);
            let elapsed = start_time.elapsed();
            if window.frames() != frames + 1 {
                return Err(format!("{} must draw exactly one frame", navigation.metric()).into());
            }
            let after = Observation::of(&mut window, input)?;
            if !navigation.took_effect(placed, before, after)? {
                return Err(format!("{} did not take effect", navigation.metric()).into());
            }
            if update >= UPDATE_WARMUP {
                samples.push(elapsed);
                command_samples.push(command);
                frame_samples.push(elapsed.saturating_sub(command));
            }
            if matches!(navigation, Navigation::DeleteToLineStart) {
                window.timed_key_down("z", COMMAND);
                if field_state(&mut window, input)? != placed {
                    return Err("undo did not restore the row".into());
                }
            }
            window.take_events();
        }
    }
    let metric = navigation.metric();
    let total = if matches!(navigation, Navigation::Drag) {
        "drag_frame"
    } else {
        "key_frame"
    };
    print_multiline_metric(metric, total, &mut samples)?;
    print_multiline_metric(metric, "command", &mut command_samples)?;
    print_multiline_metric(metric, "render_frame", &mut frame_samples)
}

fn main() -> Result<()> {
    if std::env::args().any(|argument| argument == "--drag-only") {
        return report_drag();
    }
    if std::env::args().any(|argument| argument == "--selection-only") {
        return report_selection();
    }
    if std::env::args().any(|argument| argument == "--group-keys-only") {
        return report_group_navigation(false);
    }
    if std::env::args().any(|argument| argument == "--group-tab-only") {
        return report_group_navigation(true);
    }
    if std::env::args().any(|argument| argument == "--list-scroll-only") {
        return report_list_scroll();
    }
    if std::env::args().any(|argument| argument == "--table-only") {
        return report_tables();
    }
    if std::env::args().any(|argument| argument == "--stepper-only") {
        return report_steppers();
    }
    if std::env::args().any(|argument| argument == "--date-keys-only") {
        return report_date_keys();
    }
    if std::env::args().any(|argument| argument == "--calendar-keys-only") {
        return report_calendar_keys();
    }
    if std::env::args().any(|argument| argument == "--window-drag-only") {
        return report_window_drag();
    }
    run_existing_shapes()
}

fn run_existing_shapes() -> Result<()> {
    if std::env::args().any(|argument| argument == "--sticky-focus-only") {
        return report_sticky_focus();
    }
    if std::env::args()
        .any(|argument| matches!(argument.as_str(), "--sticky-only" | "--sticky-extra-row"))
    {
        return report_sticky_lists();
    }
    if placement_benchmark_requested() {
        return report_placement_benchmarks();
    }
    if std::env::args().any(|argument| argument == "--multiline-only") {
        report_multiline_typing(false)?;
        report_multiline_typing(true)?;
        for navigation in [
            Navigation::RowMove,
            Navigation::PageDown,
            Navigation::DeleteToLineStart,
            Navigation::Drag,
        ] {
            report_multiline_navigation(navigation)?;
        }
        return Ok(());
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
    if std::env::args().any(|argument| argument == "--windowed-only") {
        return report_windowed_lists();
    }
    if std::env::args().any(|argument| argument == "--list-only") {
        return report_lists();
    }
    if std::env::args().any(|argument| argument == "--focus-only") {
        return report_focus();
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
        report_focus()?;
    }
    Ok(())
}

/// Tab and focus-visible frame costs over 5k and 20k focusable siblings.
fn report_focus() -> Result<()> {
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

/// Logical row counts of every windowed shape.
const WINDOWED_ROWS: [u32; 3] = [10_000, 100_000, 1_000_000];
/// Windows per windowed configuration; the first is discarded as warm-up.
const WINDOWED_WINDOWS: usize = 3;
/// Wheel steps of one fling, and their length: one 480pt viewport per frame.
const FLING_STEPS: usize = 200;
const FLING_STEP: f32 = 480.0;
/// Fling frames with JS held, before it is released.
const HELD_STEPS: usize = 300;
/// Scrollbar-style jumps per window.
const JUMPS: usize = 48;
/// Prepend edits per window, and rows each prepends.
const PREPENDS: usize = 12;
const PREPEND_ROWS: u32 = 1_000;
/// Hide-and-unhide pairs of `list_windowed_hide`.
const HIDE_TOGGLES: usize = 40;
/// Prepend commits of `list_windowed_splice`, and rows each prepends.
const SPLICE_COMMITS: usize = 40;
const SPLICE_ROWS: u32 = 10;
/// Quiet frames sampled per window after a fling settles.
const QUIET_FRAMES: usize = 24;
/// Frames one settle may draw before the harness reports a livelock.
const MAX_SETTLE_FRAMES: usize = 4_096;
/// The windowed lists' estimate; fixed lists use it as their item extent.
const WINDOWED_EXTENT: f64 = 25.0;

fn windowed_extent(measured: bool) -> shapes::WindowedExtent {
    if measured {
        shapes::WindowedExtent::Measured {
            estimate: WINDOWED_EXTENT,
            extent: shapes::varied_extent,
        }
    } else {
        shapes::WindowedExtent::Fixed(WINDOWED_EXTENT)
    }
}

/// Timings by metric, in first-recorded order, and deterministic counts of one shape.
#[derive(Default)]
struct WindowedMetrics {
    times: Vec<(&'static str, Vec<Duration>)>,
    /// Wheel frames, and those whose viewport showed a placeholder after the frame.
    wheel_frames: usize,
    placeholder_wheel_frames: usize,
    /// Wheel steps whose viewport still showed a placeholder after every answer and
    /// continuation of the step had been applied.
    placeholder_after_answer: usize,
    continuation_frames: usize,
    max_settle_frames: usize,
    max_nodes: usize,
    stats: shapes::ResponderStats,
    /// Shape-specific evidence, printed verbatim.
    extra: String,
}

impl WindowedMetrics {
    fn push(&mut self, metric: &'static str, sample: Duration) {
        match self.times.iter_mut().find(|(name, _)| *name == metric) {
            Some((_, samples)) => samples.push(sample),
            None => self.times.push((metric, vec![sample])),
        }
    }

    fn add_stats(&mut self, stats: shapes::ResponderStats) {
        self.stats.posts += stats.posts;
        self.stats.deliveries += stats.deliveries;
        self.stats.answers += stats.answers;
        self.stats.created += stats.created;
        self.stats.destroyed += stats.destroyed;
    }
}

/// One headless window of windowed lists, each answered by its scripted responder.
struct WindowedBench {
    window: Headless,
    lists: Vec<shapes::WindowedList>,
    /// Whether timings are recorded; false in the warm-up window.
    keep: bool,
}

impl WindowedBench {
    /// Mounts `lists` windowed lists of `rows` logical rows, stacked in the window,
    /// and settles them: the first request of each is answered and measured.
    fn new(rows: u32, measured: bool, lists: usize, metrics: &mut WindowedMetrics) -> Result<Self> {
        let mut window = Headless::new()?;
        let built =
            shapes::windowed_lists(rows, lists, window.root(), 0, windowed_extent(measured))?;
        for shape in &built {
            window.handle().submit(shape.batch.clone())?;
            frame(&mut window)?;
        }
        let mut bench = Self {
            window,
            lists: built,
            keep: false,
        };
        bench.settle(metrics)?;
        Ok(bench)
    }

    fn list(&self, index: usize) -> Result<&shapes::WindowedList> {
        Ok(self.lists.get(index).ok_or("no such windowed list")?)
    }

    fn record(&self, metrics: &mut WindowedMetrics, metric: &'static str, sample: Duration) {
        if self.keep {
            metrics.push(metric, sample);
        }
    }

    /// Delivers posted requests to the responders and applies every answer, each as
    /// one timed `mount_frame`, until no responder has anything to commit.
    fn deliver(&mut self, metrics: &mut WindowedMetrics) -> Result<usize> {
        let mut applied = 0;
        loop {
            let events = self.window.take_events();
            let mut answers = Vec::new();
            for list in &mut self.lists {
                list.responder.observe(&events);
                if let Some(batch) = list.responder.answer()? {
                    answers.push(batch);
                }
            }
            if answers.is_empty() {
                return Ok(applied);
            }
            for batch in answers {
                self.window.handle().submit(batch)?;
                let sample = frame(&mut self.window)?;
                self.record(metrics, "mount_frame", sample);
                applied += 1;
            }
            self.count_nodes(metrics)?;
        }
    }

    /// Answers requests and runs requested frames until nothing is posted or
    /// requested; each continuation frame is timed. Fails as a livelock after
    /// `MAX_SETTLE_FRAMES` continuation frames.
    fn settle(&mut self, metrics: &mut WindowedMetrics) -> Result<usize> {
        let mut frames = 0;
        loop {
            self.deliver(metrics)?;
            let before = self.window.frames();
            let start = Instant::now();
            let callbacks = self.window.next_frame();
            let elapsed = start.elapsed();
            if callbacks == 0 {
                if self.window.take_events().is_empty() {
                    if self.keep {
                        metrics.max_settle_frames = metrics.max_settle_frames.max(frames);
                    }
                    return Ok(frames);
                }
                return Err("a frame-less callback posted an event".into());
            }
            if self.window.frames() != before + 1 {
                return Err("a continuation must draw exactly one frame".into());
            }
            frames += 1;
            if self.keep {
                metrics.continuation_frames += 1;
            }
            self.record(metrics, "continuation_frame", elapsed);
            if frames > MAX_SETTLE_FRAMES {
                return Err(format!(
                    "windowed lists did not settle within {MAX_SETTLE_FRAMES} frames (livelock)"
                )
                .into());
            }
        }
    }

    /// One wheel event of `delta` points down list `index`, which must draw one frame.
    fn wheel(&mut self, index: usize, delta: f32) -> Result<Duration> {
        let list = self.list(index)?.list;
        input_frame(&mut self.window, |window| {
            window.scroll_node(list, 0.0, -delta);
        })
    }

    /// The list's exact main-axis offset.
    fn offset(&mut self, index: usize) -> Result<f64> {
        let list = self.list(index)?.list;
        Ok(self
            .window
            .precise_scroll_offset(list)
            .ok_or("windowed list does not scroll")?
            .y)
    }

    /// Whether the latest frame left any part of list `index`'s viewport without a
    /// painted mounted row, which is where it drew a placeholder.
    fn placeholder_visible(&mut self, index: usize) -> Result<bool> {
        let list = self.list(index)?;
        let id = list.list;
        let rows: Vec<_> = list.responder.mounted().collect();
        let viewport = self
            .window
            .painted_bounds(id)
            .ok_or("windowed list was not painted")?;
        let bottom = viewport.y + viewport.height;
        let mut covered = viewport.y;
        for row in rows {
            if let Some(bounds) = self.window.painted_bounds(row)
                && bounds.y <= covered + 0.01
            {
                covered = covered.max(bounds.y + bounds.height);
                if covered >= bottom - 0.01 {
                    return Ok(false);
                }
            }
        }
        Ok(true)
    }

    fn count_nodes(&mut self, metrics: &mut WindowedMetrics) -> Result<()> {
        let nodes = self.window.inspect(|tree| tree.nodes().count());
        // The root, each list, and at most 512 rows plus one pin per list.
        if nodes > 1 + self.lists.len() * 514 {
            return Err(format!("{nodes} nodes exceed the mounted reservoir").into());
        }
        metrics.max_nodes = metrics.max_nodes.max(nodes);
        Ok(())
    }

    /// A timed wheel step on list `index`, then every answer and continuation it
    /// causes, counting placeholder frames.
    fn step(
        &mut self,
        index: usize,
        delta: f32,
        metric: &'static str,
        metrics: &mut WindowedMetrics,
    ) -> Result<()> {
        let sample = self.wheel(index, delta)?;
        self.record(metrics, metric, sample);
        let placeholder = self.placeholder_visible(index)?;
        self.settle(metrics)?;
        let after = self.placeholder_visible(index)?;
        if self.keep {
            metrics.wheel_frames += 1;
            metrics.placeholder_wheel_frames += usize::from(placeholder);
            metrics.placeholder_after_answer += usize::from(after);
        }
        Ok(())
    }

    fn finish(self, metrics: &mut WindowedMetrics) {
        if self.keep {
            for list in &self.lists {
                metrics.add_stats(list.responder.stats());
            }
        }
    }
}

/// Where a fling of `steps` wheel steps starts: the middle of the estimated content,
/// moved up so that the fling ends at least two viewports before the end.
fn fling_start(rows: u32, steps: usize) -> Result<f32> {
    let total = f64::from(rows) * WINDOWED_EXTENT;
    let travel = f64::from(u32::try_from(steps)?) * f64::from(FLING_STEP);
    let start = (total / 2.0)
        .min(total - travel - 4.0 * f64::from(FLING_STEP))
        .max(0.0);
    // Offsets are below 2^25 points, which f32 holds to a quarter point at worst.
    #[allow(clippy::cast_possible_truncation, reason = "offsets fit f32 as stated")]
    Ok(start as f32)
}

/// `list_windowed_fixed` / `list_windowed_measured`: a fling of one viewport per frame
/// from the middle, then quiet frames over the settled list.
fn windowed_fling(rows: u32, measured: bool) -> Result<WindowedMetrics> {
    let mut metrics = WindowedMetrics::default();
    for sample in 0..WINDOWED_WINDOWS {
        let mut bench = WindowedBench::new(rows, measured, 1, &mut metrics)?;
        bench.wheel(0, fling_start(rows, FLING_STEPS)?)?;
        bench.settle(&mut metrics)?;
        bench.keep = sample > 0;
        for _ in 0..FLING_STEPS {
            bench.step(0, FLING_STEP, "fling_frame", &mut metrics)?;
        }
        for _ in 0..QUIET_FRAMES {
            let quiet = bench.window.render_pass();
            bench.record(&mut metrics, "quiet_frame", quiet);
        }
        let list = bench.list(0)?.list;
        if bench.keep
            && let Some(state) = bench.window.list_window(list)
        {
            metrics.extra = format!(
                "settled measured={} realized={} candidates={}",
                state.measured, state.realized, state.candidates
            );
        }
        bench.finish(&mut metrics);
    }
    Ok(metrics)
}

/// `list_windowed_jump`: scrollbar-style jumps to spread offsets across the list.
fn windowed_jump(rows: u32, measured: bool) -> Result<WindowedMetrics> {
    let mut metrics = WindowedMetrics::default();
    let span = f64::from(rows) * WINDOWED_EXTENT - 2.0 * f64::from(FLING_STEP);
    for sample in 0..WINDOWED_WINDOWS {
        let mut bench = WindowedBench::new(rows, measured, 1, &mut metrics)?;
        bench.keep = sample > 0;
        for jump in 1..=JUMPS {
            // Golden-ratio steps visit the whole list without repeating a region.
            let target = (f64::from(u32::try_from(jump)?) * 0.618_033_988_75).fract() * span;
            let delta = target - bench.offset(0)?;
            #[allow(clippy::cast_possible_truncation, reason = "offsets fit f32")]
            bench.step(0, delta as f32, "jump_frame", &mut metrics)?;
        }
        bench.finish(&mut metrics);
    }
    Ok(metrics)
}

/// `list_windowed_prepend`: prepends 1,000 rows above the viewport while scrolled to
/// the middle; times apply, layout and paint of the edit commit and checks that the
/// first painted row stays still.
fn windowed_prepend(rows: u32, measured: bool) -> Result<WindowedMetrics> {
    let mut metrics = WindowedMetrics::default();
    let mut displacement: f32 = 0.0;
    for sample in 0..WINDOWED_WINDOWS {
        let mut bench = WindowedBench::new(rows, measured, 1, &mut metrics)?;
        bench.wheel(0, fling_start(rows, 0)?)?;
        bench.settle(&mut metrics)?;
        bench.keep = sample > 0;
        for _ in 0..PREPENDS {
            let list = bench.list(0)?;
            let (id, rows): (_, Vec<_>) = (list.list, list.responder.mounted().collect());
            let top = bench
                .window
                .painted_bounds(id)
                .ok_or("windowed list was not painted")?
                .y;
            let mut anchor = None;
            for row in rows {
                if let Some(bounds) = bench.window.painted_bounds(row)
                    && bounds.y + bounds.height > top
                {
                    anchor = Some((row, bounds.y));
                    break;
                }
            }
            let (anchor, before) = anchor.ok_or("no painted row in the viewport")?;
            let edit = bench
                .lists
                .first_mut()
                .ok_or("no windowed list")?
                .responder
                .prepend(PREPEND_ROWS)?;
            bench.window.handle().submit(edit)?;
            let sample = frame(&mut bench.window)?;
            bench.record(&mut metrics, "prepend_frame", sample);
            let after = bench
                .window
                .painted_bounds(anchor)
                .ok_or("the anchor row left the window after a prepend")?
                .y;
            displacement = displacement.max((after - before).abs());
            if (after - before).abs() > 0.5 {
                return Err(format!("prepend moved the anchor row by {}pt", after - before).into());
            }
            bench.settle(&mut metrics)?;
        }
        bench.finish(&mut metrics);
    }
    metrics.extra = format!("max_anchor_displacement_pt={displacement:.3}");
    Ok(metrics)
}

/// `two_windowed_lists`: two measured windowed lists in one surface, flung in turn;
/// the surface must settle (no frame requested) after measuring.
fn two_windowed_lists(rows: u32) -> Result<WindowedMetrics> {
    let mut metrics = WindowedMetrics::default();
    for sample in 0..WINDOWED_WINDOWS {
        let mut bench = WindowedBench::new(rows, true, 2, &mut metrics)?;
        let start = fling_start(rows, FLING_STEPS)?;
        bench.wheel(0, start)?;
        bench.wheel(1, start / 2.0)?;
        bench.settle(&mut metrics)?;
        bench.keep = sample > 0;
        for step in 0..FLING_STEPS {
            bench.step(step % 2, FLING_STEP, "fling_frame", &mut metrics)?;
        }
        bench.settle(&mut metrics)?;
        if bench.window.next_frame() != 0 {
            return Err("two windowed lists still request frames after settling".into());
        }
        bench.finish(&mut metrics);
    }
    "settled next_frame()=0".clone_into(&mut metrics.extra);
    Ok(metrics)
}

/// The held-JS case: the responder is held for 300 fling frames, then released;
/// exactly one request must be delivered on release.
fn windowed_held(rows: u32, measured: bool) -> Result<WindowedMetrics> {
    let mut metrics = WindowedMetrics::default();
    let mut evidence = String::new();
    for sample in 0..WINDOWED_WINDOWS {
        let mut bench = WindowedBench::new(rows, measured, 1, &mut metrics)?;
        bench.wheel(0, fling_start(rows, HELD_STEPS)?)?;
        bench.settle(&mut metrics)?;
        bench.keep = sample > 0;
        let held = bench.list(0)?.responder.stats();
        bench
            .lists
            .first_mut()
            .ok_or("no windowed list")?
            .responder
            .hold(true);
        for _ in 0..HELD_STEPS {
            bench.step(0, FLING_STEP, "held_fling_frame", &mut metrics)?;
        }
        let during = bench.list(0)?.responder.stats();
        let responder = &mut bench.lists.first_mut().ok_or("no windowed list")?.responder;
        if during.deliveries != held.deliveries || !responder.pending() {
            return Err("a held responder must deliver nothing and keep the latest post".into());
        }
        responder.hold(false);
        let Some(batch) = responder.answer()? else {
            return Err("the latest held request must be answered on release".into());
        };
        if responder.pending() {
            return Err("release must deliver exactly one request".into());
        }
        bench.window.handle().submit(batch)?;
        let release = frame(&mut bench.window)?;
        bench.record(&mut metrics, "release_mount_frame", release);
        let released = bench.list(0)?.responder.stats();
        bench.settle(&mut metrics)?;
        let after = bench.list(0)?.responder.stats();
        if bench.keep {
            evidence = format!(
                "held_posts={} held_deliveries=0 release_deliveries={} posts_after_release={} deliveries_after_release={} placeholder_after_release={}",
                during.posts - held.posts,
                released.deliveries - during.deliveries,
                after.posts - released.posts,
                after.deliveries - released.deliveries,
                bench.placeholder_visible(0)?,
            );
        }
        bench.finish(&mut metrics);
    }
    metrics.extra = evidence;
    Ok(metrics)
}

/// Scroll-through: one window flings one viewport per frame from the top to the end
/// of a measured list, measuring every row it passes. Early and late frames are timed
/// apart, so a cost that grows with the remembered chunks shows as a gap. The
/// content length at the end is printed beside the style and estimate totals.
fn windowed_scroll_through(rows: u32) -> Result<WindowedMetrics> {
    let mut metrics = WindowedMetrics::default();
    let mut bench = WindowedBench::new(rows, true, 1, &mut metrics)?;
    bench.keep = true;
    let total_estimated = f64::from(rows) * WINDOWED_EXTENT;
    // Rows measure at most 29 points, so the end is reached within this many steps.
    let limit = usize::try_from(rows)? * 30 / 480;
    let list = bench.list(0)?.list;
    let mut steps = 0;
    let mut samples = Vec::new();
    let mut lengths = Vec::new();
    // Remembered bytes after each settled step: the largest seen, and per eighth of
    // the run, so a plateau under the 4 MiB list cap shows in the report.
    let mut remembered_max = 0;
    let mut remembered = Vec::new();
    let started = Instant::now();
    loop {
        let before = bench.window.frames();
        let start = Instant::now();
        bench.window.scroll_node(list, 0.0, -FLING_STEP);
        let sample = start.elapsed();
        if bench.window.frames() == before {
            break;
        }
        if bench.window.frames() != before + 1 {
            return Err("a wheel step must draw exactly one frame".into());
        }
        samples.push(sample);
        metrics.wheel_frames += 1;
        bench.settle(&mut metrics)?;
        steps += 1;
        let bytes = bench
            .window
            .list_remembered_bytes(list)
            .ok_or("windowed list has no remembered state")?;
        remembered_max = remembered_max.max(bytes);
        if steps % (limit / 8).max(1) == 0 {
            lengths.push(format!("{steps}:{:.0}", bench.offset(0)?));
            remembered.push(format!("{steps}:{bytes}"));
        }
        if steps > limit {
            return Err("scroll-through never reached the end".into());
        }
    }
    let elapsed = started.elapsed();
    // The first and last 2.5% of steps, apart from the rest.
    let edge = (samples.len() / 40).max(2);
    for (index, sample) in samples.iter().enumerate() {
        let metric = if index < edge {
            "through_early_frame"
        } else if index + edge >= samples.len() {
            "through_late_frame"
        } else {
            "through_frame"
        };
        bench.record(&mut metrics, metric, *sample);
    }
    let viewport = f64::from(
        bench
            .window
            .painted_bounds(list)
            .ok_or("windowed list was not painted")?
            .height,
    );
    bench.window.scroll_node(list, 0.0, -1.0e9);
    bench.settle(&mut metrics)?;
    let length = bench.offset(0)? + viewport;
    // Style heights summed, for comparison with the content length native reports.
    let styled: f64 = (0..usize::try_from(rows)?).map(shapes::varied_extent).sum();
    if bench.window.next_frame() != 0 {
        return Err("the scrolled-through list still requests frames".into());
    }
    metrics.extra = format!(
        "steps={steps} offsets={} wall_s={:.1} content_pt={length:.1} styled_rows_pt={styled:.1} estimated_pt={total_estimated:.1} remembered_max={remembered_max} remembered={} settled",
        lengths.join("/"),
        elapsed.as_secs_f64(),
        remembered.join("/")
    );
    bench.finish(&mut metrics);
    Ok(metrics)
}

/// `list_windowed_hide`: a measured list scrolled through to its end first, so its
/// remembered extents sit at the list cap, then ten steps back up; then
/// `HIDE_TOGGLES` pairs of commits that hide and unhide one mounted row
/// (`hide_frame`, `unhide_frame`), alternately the first row painted in the viewport
/// (the anchor: the next row keeps its place, and the row comes back there) and the
/// second (the first row stays still). Each is a commit that collapses or restores
/// one logical row and splices none. Fails when a row moves from where the anchor
/// keeps it.
fn windowed_hide(rows: u32) -> Result<WindowedMetrics> {
    use tansy_core::{Batch, Op, PROTOCOL_VERSION, Patch, PropsPatch};
    let mut metrics = WindowedMetrics::default();
    let (mut bench, steps, remembered) = scrolled_through(rows, &mut metrics)?;
    let list = bench.list(0)?.list;
    bench.keep = true;
    let mut displacement: f32 = 0.0;
    for toggle in 0..HIDE_TOGGLES {
        let top = bench
            .window
            .painted_bounds(list)
            .ok_or("windowed list was not painted")?
            .y;
        let mounted: Vec<_> = bench.list(0)?.responder.mounted().collect();
        let mut painted: Vec<_> = mounted
            .into_iter()
            .filter_map(|row| bench.window.painted_bounds(row).map(|bounds| (row, bounds)))
            .filter(|(_, bounds)| bounds.y + bounds.height > top)
            .collect();
        painted.sort_by(|(_, left), (_, right)| left.y.total_cmp(&right.y));
        let [(first, first_bounds), (second, second_bounds), ..] = painted[..] else {
            return Err("fewer than two rows painted in the viewport".into());
        };
        let (hidden, still, before) = if toggle % 2 == 0 {
            (first, second, second_bounds.y)
        } else {
            (second, first, first_bounds.y)
        };
        for (hide, metric) in [(true, "hide_frame"), (false, "unhide_frame")] {
            bench.window.handle().submit(Batch {
                version: PROTOCOL_VERSION,
                ops: vec![Op::Patch {
                    id: hidden,
                    props: PropsPatch {
                        hidden: Patch::Set(hide),
                        ..PropsPatch::default()
                    },
                }],
            })?;
            let sample = frame(&mut bench.window)?;
            bench.record(&mut metrics, metric, sample);
            // Hiding the anchor row moves the viewport's top into the row before
            // it, which then stays still when the row comes back, so the row comes
            // back where the next row was.
            let watched = if hide || toggle % 2 == 1 {
                still
            } else {
                hidden
            };
            let after = bench
                .window
                .painted_bounds(watched)
                .ok_or("the watched row left the window after a hide")?
                .y;
            displacement = displacement.max((after - before).abs());
            if (after - before).abs() > 0.5 {
                return Err(format!(
                    "toggle {toggle} (hide {hide}): a row moved by {}pt from where the anchor keeps it; first {first_bounds:?}, second {second_bounds:?}, viewport top {top}",
                    after - before
                )
                .into());
            }
            bench.settle(&mut metrics)?;
        }
    }
    metrics.extra = format!(
        "through_steps={steps} remembered={remembered} max_still_displacement_pt={displacement:.3}"
    );
    bench.finish(&mut metrics);
    Ok(metrics)
}

/// A measured windowed list scrolled through to its end, so its remembered extents
/// sit at the list cap, then ten steps back up and settled; with the steps taken and
/// the remembered bytes. Nothing is recorded.
fn scrolled_through(
    rows: u32,
    metrics: &mut WindowedMetrics,
) -> Result<(WindowedBench, usize, usize)> {
    let mut bench = WindowedBench::new(rows, true, 1, metrics)?;
    let list = bench.list(0)?.list;
    let limit = usize::try_from(rows)? * 30 / 480;
    let mut steps = 0;
    loop {
        let before = bench.window.frames();
        bench.window.scroll_node(list, 0.0, -FLING_STEP);
        if bench.window.frames() == before {
            break;
        }
        bench.settle(metrics)?;
        steps += 1;
        if steps > limit {
            return Err("scroll-through never reached the end".into());
        }
    }
    for _ in 0..10 {
        bench.wheel(0, -FLING_STEP)?;
        bench.settle(metrics)?;
    }
    let remembered = bench
        .window
        .list_remembered_bytes(list)
        .ok_or("windowed list has no remembered state")?;
    Ok((bench, steps, remembered))
}

/// `list_windowed_splice`: a measured list scrolled through to its end first, so its
/// remembered extents sit at the list cap, then ten steps back up; then
/// `SPLICE_COMMITS` commits that each prepend `SPLICE_ROWS` rows (`splice_frame`),
/// so every one splices a store of thousands of chunks. Fails when the first row
/// painted in the viewport moves.
fn windowed_splice(rows: u32) -> Result<WindowedMetrics> {
    let mut metrics = WindowedMetrics::default();
    let (mut bench, steps, remembered) = scrolled_through(rows, &mut metrics)?;
    let list = bench.list(0)?.list;
    bench.keep = true;
    let mut displacement: f32 = 0.0;
    for _ in 0..SPLICE_COMMITS {
        let top = bench
            .window
            .painted_bounds(list)
            .ok_or("windowed list was not painted")?
            .y;
        let mounted: Vec<_> = bench.list(0)?.responder.mounted().collect();
        let (anchor, before) = mounted
            .into_iter()
            .filter_map(|row| bench.window.painted_bounds(row).map(|bounds| (row, bounds)))
            .filter(|(_, bounds)| bounds.y + bounds.height > top)
            .min_by(|(_, left), (_, right)| left.y.total_cmp(&right.y))
            .map(|(row, bounds)| (row, bounds.y))
            .ok_or("no painted row in the viewport")?;
        let edit = bench
            .lists
            .first_mut()
            .ok_or("no windowed list")?
            .responder
            .prepend(SPLICE_ROWS)?;
        bench.window.handle().submit(edit)?;
        let sample = frame(&mut bench.window)?;
        bench.record(&mut metrics, "splice_frame", sample);
        let after = bench
            .window
            .painted_bounds(anchor)
            .ok_or("the anchor row left the window after a prepend")?
            .y;
        displacement = displacement.max((after - before).abs());
        if (after - before).abs() > 0.5 {
            return Err(format!("a prepend moved the anchor row by {}pt", after - before).into());
        }
        bench.settle(&mut metrics)?;
    }
    metrics.extra = format!(
        "through_steps={steps} remembered={remembered} max_anchor_displacement_pt={displacement:.3}"
    );
    bench.finish(&mut metrics);
    Ok(metrics)
}

fn print_windowed(
    rows: u32,
    shape: &str,
    metrics: &mut WindowedMetrics,
    p95s: &mut Vec<(String, &'static str, u32, f64)>,
) -> Result<()> {
    for (metric, samples) in &mut metrics.times {
        if samples.len() < 2 {
            continue;
        }
        let (median, p95) = quantiles(samples)?;
        println!(
            "test,{rows},{shape},windowed,{metric},{median:.3},{p95:.3},{}",
            samples.len()
        );
        p95s.push((shape.to_owned(), metric, rows, p95));
    }
    let stats = metrics.stats;
    println!(
        "wcounters,{rows},{shape},{},{},{},{},{},{},{},{},{},{},{}",
        stats.posts,
        stats.deliveries,
        stats.answers,
        metrics.wheel_frames,
        metrics.placeholder_wheel_frames,
        metrics.placeholder_after_answer,
        metrics.continuation_frames,
        metrics.max_settle_frames,
        metrics.max_nodes,
        stats.created,
        metrics.extra
    );
    Ok(())
}

/// Runs one windowed shape at a logical row count.
type WindowedShape = fn(u32) -> Result<WindowedMetrics>;

/// List C windowed shapes at 10k, 100k and 1M logical rows, answered in process.
fn report_windowed_lists() -> Result<()> {
    println!("text,nodes,shape,labels,metric,median_ms,p95_ms,samples");
    println!(
        "wcounters,rows,shape,posts,deliveries,answers,wheel_frames,placeholder_wheel_frames,placeholder_after_answer,continuation_frames,max_settle_frames,max_nodes,rows_created,evidence"
    );
    let only = std::env::var("TANSY_WINDOWED_SHAPE").ok();
    let wanted = |shape: &str| only.as_deref().is_none_or(|only| only == shape);
    let mut p95s = Vec::new();
    for rows in WINDOWED_ROWS {
        let runs: [(&str, WindowedShape); 8] = [
            ("list_windowed_fixed", |rows| windowed_fling(rows, false)),
            ("list_windowed_measured", |rows| windowed_fling(rows, true)),
            ("list_windowed_jump_fixed", |rows| {
                windowed_jump(rows, false)
            }),
            ("list_windowed_jump", |rows| windowed_jump(rows, true)),
            ("list_windowed_prepend_fixed", |rows| {
                windowed_prepend(rows, false)
            }),
            ("list_windowed_prepend", |rows| windowed_prepend(rows, true)),
            ("two_windowed_lists", two_windowed_lists),
            ("list_windowed_held", |rows| windowed_held(rows, true)),
        ];
        for (shape, run) in runs {
            if wanted(shape) {
                print_windowed(rows, shape, &mut run(rows)?, &mut p95s)?;
            }
        }
        if wanted("list_windowed_held_fixed") {
            print_windowed(
                rows,
                "list_windowed_held_fixed",
                &mut windowed_held(rows, false)?,
                &mut p95s,
            )?;
        }
        if wanted("list_windowed_hide") {
            print_windowed(
                rows,
                "list_windowed_hide",
                &mut windowed_hide(rows)?,
                &mut p95s,
            )?;
        }
        if wanted("list_windowed_splice") {
            print_windowed(
                rows,
                "list_windowed_splice",
                &mut windowed_splice(rows)?,
                &mut p95s,
            )?;
        }
        if wanted("list_windowed_through") {
            print_windowed(
                rows,
                "list_windowed_through",
                &mut windowed_scroll_through(rows)?,
                &mut p95s,
            )?;
        }
    }
    println!("ratio,shape,metric,p95_10k_ms,p95_1m_ms,1m_over_10k");
    for (shape, metric, rows, large) in &p95s {
        if *rows != 1_000_000 {
            continue;
        }
        if let Some((_, _, _, small)) = p95s
            .iter()
            .find(|(name, other, size, _)| name == shape && other == metric && *size == 10_000)
        {
            println!(
                "ratio,{shape},{metric},{small:.3},{large:.3},{:.2}",
                large / small
            );
        }
    }
    Ok(())
}

/// Ten thousand children make accidental linear culling visible.
const POSITION_ROWS: usize = 10_000;

fn measure_position(mode: shapes::PositionedRows) -> Result<[Vec<Duration>; 3]> {
    let (mut mount, mut unchanged, mut scroll) = (Vec::new(), Vec::new(), Vec::new());
    for sample in 0..WINDOWS {
        let mut window = Headless::new()?;
        let list = shapes::position_list(POSITION_ROWS, window.root(), mode)?;
        let start = Instant::now();
        for batch in list.batches {
            window.handle().submit(batch)?;
            window.apply_next()?;
        }
        let mounted = start.elapsed();
        let middle = f32::from(u16::try_from(POSITION_ROWS / 2)?) * 20.0;
        if !window.scroll_node(list.viewport, 0.0, -middle) {
            return Err("not painted".into());
        }
        for update in 0..UPDATES {
            let delta = if update.is_multiple_of(2) {
                -37.0
            } else {
                37.0
            };
            let before = window.frames();
            let start = Instant::now();
            window.scroll_node(list.viewport, 0.0, delta);
            let elapsed = start.elapsed();
            if window.frames() != before + 1 {
                return Err("scroll must draw one frame".into());
            }
            let still = window.render_pass();
            if sample >= MOUNT_WARMUP && update >= UPDATE_WARMUP {
                scroll.push(elapsed);
                unchanged.push(still);
            }
        }
        if sample >= MOUNT_WARMUP {
            mount.push(mounted);
        }
    }
    Ok([mount, unchanged, scroll])
}
fn report_position() -> Result<()> {
    for (shape, mode) in [
        ("plain", shapes::PositionedRows::Plain),
        ("one_absolute", shapes::PositionedRows::OneAbsolute),
        ("many_absolute", shapes::PositionedRows::ManyAbsolute),
    ] {
        let [mut mount, mut unchanged, mut scroll] = measure_position(mode)?;
        for (metric, values) in [
            ("first_mount", &mut mount),
            ("no_change_frame", &mut unchanged),
            ("scroll_frame", &mut scroll),
        ] {
            let (median, p95) = quantiles(values)?;
            println!(
                "{POSITION_ROWS},{shape},{metric},{median:.3},{p95:.3},{}",
                values.len()
            );
        }
    }
    Ok(())
}

/// Section scripts share the List C responder; the synthetic focus slot carries the
/// predecessor pin because these scripts never request keyboard focus.
#[derive(Clone, Copy, Debug)]
struct StickyShape {
    rows: u32,
    measured: bool,
    horizontal: bool,
    variant: &'static str,
    scale: u8,
}

impl StickyShape {
    fn headers(self) -> Vec<u32> {
        if self.variant == "empty_sections" {
            (0..5_000).chain((5_000..self.rows).step_by(100)).collect()
        } else {
            (0..self.rows).step_by(100).collect()
        }
    }

    fn config(self, sticky: bool, headers: &[u32]) -> Result<tansy_core::ListConfig> {
        use tansy_core::{ListAxis, ListConfig, ListRowKind, ListRowMetadata};
        let mut config = ListConfig {
            outline: false,
            reorder: false,
            selection: None,
            windowed: true,
            axis: if self.horizontal {
                ListAxis::Horizontal
            } else {
                ListAxis::Vertical
            },
            extent: if self.measured {
                tansy_core::ListExtent::Estimated(tansy_core::EstimatedItemExtent::new(25.0)?)
            } else {
                tansy_core::ListExtent::Fixed(tansy_core::ItemExtent::new(
                    if self.variant == "tall_header" {
                        900.0
                    } else {
                        25.0
                    },
                )?)
            },
            overscan: None,
            row_metadata: tansy_core::ListMetadata::default(),
        };
        if sticky {
            let entries = headers
                .iter()
                .map(|&row| ListRowMetadata::new(row, ListRowKind::Header, true))
                .collect::<std::result::Result<Vec<_>, _>>()?;
            config.row_metadata = tansy_core::ListMetadata::new(&entries)?;
        }
        Ok(config)
    }
}

struct StickyBench {
    bench: WindowedBench,
    shape: StickyShape,
    sticky: bool,
    headers: Vec<u32>,
    previous_request: Option<tansy_core::ListRange>,
    mounted_runs: usize,
    mounted_rows: usize,
    mounted_logical: std::collections::BTreeMap<u32, tansy_core::NodeId>,
    max_realized: usize,
    max_admitted: usize,
    max_comparisons: usize,
    max_computations: usize,
    prefix_start: usize,
    selection_start: usize,
    logical_prefix_start: usize,
}

impl StickyBench {
    fn new(shape: StickyShape, sticky: bool) -> Result<Self> {
        let mut window = Headless::new()?;
        window.set_scale_factor(f32::from(shape.scale))?;
        let mut lists = shapes::windowed_lists(
            shape.rows,
            1,
            window.root(),
            usize::from(
                !sticky && std::env::args().any(|argument| argument == "--sticky-extra-row"),
            ),
            windowed_extent(shape.measured),
        )?;
        let list = lists.first_mut().ok_or("missing scripted list")?;
        let headers = shape.headers();
        for op in &mut list.batch.ops {
            if let tansy_core::Op::Create {
                kind: tansy_core::Kind::View(props),
                ..
            } = op
            {
                props.list = Some(Box::new(shape.config(sticky, &headers)?));
            }
        }
        if !sticky && std::env::args().any(|argument| argument == "--sticky-extra-row") {
            add_sticky_probe_row(&mut list.batch, window.root(), shape)?;
        }
        let work = window.sticky_work();
        window.handle().submit(list.batch.clone())?;
        frame(&mut window)?;
        let mut result = Self {
            bench: WindowedBench {
                window,
                lists,
                keep: true,
            },
            shape,
            sticky,
            headers,
            previous_request: None,
            mounted_runs: 0,
            mounted_rows: 0,
            mounted_logical: std::collections::BTreeMap::new(),
            max_realized: 0,
            max_admitted: 0,
            max_comparisons: 0,
            max_computations: 0,
            prefix_start: work.prefix_walks,
            selection_start: work.selections,
            logical_prefix_start: work.logical_prefix_queries,
        };
        result.settle(&mut WindowedMetrics::default())?;
        Ok(result)
    }

    fn gates(&mut self) -> Result<()> {
        let work = self.bench.window.sticky_work();
        let logarithm = (self.headers.len() + 1).next_power_of_two().ilog2() as usize;
        // Two partition_point calls, each at most ceil(log2(H + 1)) + 1.
        if work.max_comparisons > 2 * logarithm + 2 || work.computations > 32 || work.admitted > 512
        {
            return Err(format!(
                "sticky work gate failed: {work:?}, H={}",
                self.headers.len()
            )
            .into());
        }
        self.max_comparisons = self.max_comparisons.max(work.max_comparisons);
        self.max_admitted = self.max_admitted.max(work.admitted);
        self.max_computations = self.max_computations.max(work.computations);
        let id = self.bench.list(0)?.list;
        if let Some(window) = self.bench.window.list_window(id) {
            if window.realized > 512 {
                return Err("sticky realization exceeded 512 rows".into());
            }
            self.max_realized = self.max_realized.max(window.realized);
        }
        Ok(())
    }

    fn answer(&mut self, metrics: &mut WindowedMetrics) -> Result<bool> {
        use tansy_core::{EventKind, ListRange, Op};
        let mut events = self.bench.window.take_events();
        for event in &mut events {
            if let EventKind::ListRange(range) = event.kind
                && event.node == self.bench.list(0)?.list
            {
                if self.previous_request == Some(range) {
                    return Err(format!("identical consecutive native request: {range:?}").into());
                }
                self.previous_request = Some(range);
                // Keep identical reservoir work in the control, including the pin.
                let predecessor = self.headers.partition_point(|&row| row <= range.start());
                let pin = predecessor
                    .checked_sub(1)
                    .and_then(|index| self.headers.get(index))
                    .copied();
                event.kind = EventKind::ListRange(ListRange::new(
                    range.revision(),
                    range.start(),
                    range.end(),
                    pin,
                )?);
            }
        }
        let list = self.bench.lists.first_mut().ok_or("missing list")?;
        list.responder.observe(&events);
        let Some(mut batch) = list.responder.answer()? else {
            return Ok(false);
        };
        let runs = batch
            .ops
            .iter()
            .find_map(|op| match op {
                Op::ListRows(rows) => Some(rows.mounted()),
                _ => None,
            })
            .ok_or("answer has no row declaration")?;
        if runs.len() > 3 {
            return Err("section reservoir exceeded three runs".into());
        }
        self.mounted_runs = self.mounted_runs.max(runs.len());
        let logical: Vec<_> = runs
            .iter()
            .flat_map(|run| run.start..run.start + run.count)
            .collect();
        self.mounted_rows = self.mounted_rows.max(logical.len());
        let identities: std::collections::HashMap<_, _> =
            list.responder.mounted().zip(logical).collect();
        self.mounted_logical = identities.iter().map(|(&id, &row)| (row, id)).collect();
        self.decorate_answer(&mut batch, &identities)?;
        self.bench.window.handle().submit(batch)?;
        let sample = frame(&mut self.bench.window)?;
        metrics.push("mount_frame", sample);
        self.gates()?;
        Ok(true)
    }

    fn decorate_answer(
        &self,
        batch: &mut tansy_core::Batch,
        identities: &std::collections::HashMap<tansy_core::NodeId, u32>,
    ) -> Result<()> {
        use tansy_core::Op;
        let mut nested = Vec::new();
        for op in &mut batch.ops {
            if let Op::Create {
                id,
                kind: tansy_core::Kind::View(props),
            } = op
            {
                let row = *identities
                    .get(id)
                    .ok_or("created row has no logical index")?;
                let header = self.headers.binary_search(&row).is_ok();
                let extent = if self.shape.measured && header {
                    if self.shape.variant == "zero_header" {
                        0.0
                    } else if self.shape.variant == "tall_header" {
                        900.0
                    } else {
                        35.0 + f64::from(row % 3) * 13.0
                    }
                } else if self.shape.measured {
                    shapes::varied_extent(usize::try_from(row)?)
                } else if self.shape.variant == "tall_header" {
                    900.0
                } else {
                    25.0
                };
                props.style = tansy_core::Style {
                    width: self
                        .shape
                        .horizontal
                        .then(|| {
                            tansy_core::NonNegative::new(extent).map(tansy_core::Length::Points)
                        })
                        .transpose()?,
                    height: (!self.shape.horizontal)
                        .then(|| {
                            tansy_core::NonNegative::new(extent).map(tansy_core::Length::Points)
                        })
                        .transpose()?,
                    background: Some(tansy_core::Color::from([220, 230, 245, 255])),
                    ..tansy_core::Style::default()
                }
                .into();
                props.hidden = header && self.shape.variant == "hidden_header";
                if header && row == 100 && self.shape.variant == "nested" {
                    props.list = Some(Box::new(
                        StickyShape {
                            rows: 100,
                            ..self.shape
                        }
                        .config(self.sticky, &[0])?,
                    ));
                    nested.push(Op::ListRows(Box::new(tansy_core::ListRowsRequest::new(
                        *id,
                        1,
                        100,
                        Box::new([]),
                        Box::new([tansy_core::ListSplice {
                            at: 0,
                            remove: 0,
                            insert: 100,
                        }]),
                    )?)));
                }
            }
        }
        batch.ops.extend(nested);
        Ok(())
    }

    fn settle(&mut self, metrics: &mut WindowedMetrics) -> Result<()> {
        for _ in 0..MAX_SETTLE_FRAMES {
            if self.answer(metrics)? {
                continue;
            }
            let start = Instant::now();
            if self.bench.window.next_frame() == 0 {
                return Ok(());
            }
            metrics.push("continuation_frame", start.elapsed());
            metrics.continuation_frames += 1;
            self.gates()?;
        }
        Err("sticky script did not settle".into())
    }

    fn wheel(&mut self, delta: f32) -> Result<Duration> {
        let id = self.bench.list(0)?.list;
        let horizontal = self.shape.horizontal;
        let elapsed = input_frame(&mut self.bench.window, |window| {
            window.scroll_node(
                id,
                if horizontal { -delta } else { 0.0 },
                if horizontal { 0.0 } else { -delta },
            );
        })?;
        self.gates()?;
        Ok(elapsed)
    }

    fn run(&mut self) -> Result<WindowedMetrics> {
        let mut metrics = WindowedMetrics::default();
        self.wheel(if self.shape.variant == "empty_sections" {
            125_010.0
        } else {
            1_900.0
        })?;
        self.settle(&mut WindowedMetrics::default())?;
        for step in 0..32 {
            let delta = if step % 2 == 0 { 1.0 } else { -1.0 };
            let sample = self.wheel(delta)?;
            if step >= 8 {
                metrics.push("quiet_pinned", sample);
            }
            self.settle(&mut metrics)?;
        }
        // Fixed mode crosses row 100 at 2,500pt. Measured mode exercises the
        // corresponding estimated boundary and its corrections during the sweep.
        if self.shape.variant == "tall_header" && self.shape.measured {
            self.wheel(1_000.0)?;
            self.settle(&mut metrics)?;
        }
        if self.shape.variant == "empty_sections" {
            self.wheel(1_900.0)?;
            self.settle(&mut metrics)?;
        }
        for _ in 0..160 {
            let sample = self.wheel(5.0)?;
            metrics.push("boundary_step", sample);
            self.settle(&mut metrics)?;
        }
        for direction in [1.0, -1.0] {
            for _ in 0..20 {
                let sample = self.wheel(direction * 480.0)?;
                metrics.push(
                    if direction > 0.0 {
                        "forward_fling"
                    } else {
                        "reverse_fling"
                    },
                    sample,
                );
                self.settle(&mut metrics)?;
            }
        }
        if self.shape.variant == "stalled" {
            self.stalled(&mut metrics)?;
        }
        if self.shape.variant == "prepend" {
            self.prepend(&mut metrics)?;
        }
        if self.shape.variant == "correction" && self.shape.measured {
            self.correct_header(&mut metrics)?;
        }
        if self.shape.variant == "delete_active" {
            self.delete_sections(&mut metrics)?;
        }
        let work = self.bench.window.sticky_work();
        let list = self.bench.list(0)?;
        let edit_posts = metrics.stats.posts;
        metrics.stats = list.responder.stats();
        metrics.stats.posts += edit_posts;
        let remembered = self
            .bench
            .window
            .list_remembered_bytes(list.list)
            .ok_or("no remembered state")?;
        metrics.extra = format!(
            "H={} sticky={} selections={} max_comparisons={} prefix_walks={} logical_prefix_queries={} realized={} admitted={} computations={} runs={} mounted={} requests={} remembered_bytes={remembered}",
            self.headers.len(),
            self.sticky,
            work.selections - self.selection_start,
            self.max_comparisons,
            work.prefix_walks - self.prefix_start,
            work.logical_prefix_queries - self.logical_prefix_start,
            self.max_realized,
            self.max_admitted,
            self.max_computations,
            self.mounted_runs,
            self.mounted_rows,
            metrics.stats.posts
        );
        Ok(metrics)
    }

    fn stalled(&mut self, metrics: &mut WindowedMetrics) -> Result<()> {
        self.bench
            .lists
            .first_mut()
            .ok_or("missing list")?
            .responder
            .hold(true);
        for _ in 0..24 {
            metrics.push("stalled_frame", self.wheel(480.0)?);
            self.answer(metrics)?;
        }
        let responder = &mut self
            .bench
            .lists
            .first_mut()
            .ok_or("missing list")?
            .responder;
        let before = responder.stats().answers;
        if !responder.pending() {
            return Err("held responder has no newest request".into());
        }
        responder.hold(false);
        self.settle(metrics)?;
        let after = self.bench.list(0)?.responder.stats().answers;
        if after != before + 1 {
            return Err("newest held range was not answered exactly once".into());
        }
        Ok(())
    }

    fn prepend(&mut self, metrics: &mut WindowedMetrics) -> Result<()> {
        for _ in 0..12 {
            let list = self.bench.lists.first_mut().ok_or("missing list")?;
            let mut batch = list.responder.prepend(100)?;
            self.headers.iter_mut().for_each(|row| *row += 100);
            self.headers.insert(0, 0);
            batch.ops.push(sticky_config_patch(
                list.list,
                self.shape.config(self.sticky, &self.headers)?,
            ));
            self.bench.window.handle().submit(batch)?;
            metrics.push("prepend_frame", frame(&mut self.bench.window)?);
            self.gates()?;
            self.settle(metrics)?;
        }
        Ok(())
    }

    fn return_to_first_section(&mut self, metrics: &mut WindowedMetrics) -> Result<()> {
        let list = self.bench.list(0)?.list;
        let offset = self
            .bench
            .window
            .scroll_offset(list)
            .ok_or("list has no offset")?
            .y;
        self.wheel(200.0 - offset)?;
        self.settle(metrics)
    }

    /// Deletes the active section while keeping the remaining reservoir mapped.
    /// Replies stay stalled during this edit sequence, exposing native placeholders.
    fn delete_sections(&mut self, metrics: &mut WindowedMetrics) -> Result<()> {
        use tansy_core::{
            Batch, EventKind, ListRowsRequest, ListRun, ListSplice, Op, PROTOCOL_VERSION,
        };
        let id = self.bench.list(0)?.list;
        self.return_to_first_section(metrics)?;
        let mut count = self.shape.rows;
        for edit in 0..12 {
            let position = 0;
            let first = *self.headers.first().ok_or("no active marker")?;
            let end = self.headers.get(position + 1).copied().unwrap_or(count);
            let removed = end - first;
            let mut ops = Vec::new();
            let mut kept = std::collections::BTreeMap::new();
            for (&row, &node) in &self.mounted_logical {
                if (first..end).contains(&row) {
                    ops.extend([
                        Op::Remove {
                            parent: id,
                            child: node,
                        },
                        Op::Destroy { id: node },
                    ]);
                } else {
                    kept.insert(if row >= end { row - removed } else { row }, node);
                }
            }
            self.mounted_logical = kept;
            self.headers.remove(position);
            for row in &mut self.headers {
                if *row >= end {
                    *row -= removed;
                }
            }
            count -= removed;
            let mut runs: Vec<ListRun> = Vec::new();
            for &row in self.mounted_logical.keys() {
                if let Some(last) = runs.last_mut()
                    && last.start + last.count == row
                {
                    last.count += 1;
                } else {
                    runs.push(ListRun {
                        start: row,
                        count: 1,
                    });
                }
            }
            ops.push(Op::ListRows(Box::new(ListRowsRequest::new(
                id,
                edit + 2,
                count,
                runs.into_boxed_slice(),
                Box::new([ListSplice {
                    at: first,
                    remove: removed,
                    insert: 0,
                }]),
            )?)));
            ops.push(sticky_config_patch(
                id,
                self.shape.config(self.sticky, &self.headers)?,
            ));
            self.bench.window.handle().submit(Batch {
                version: PROTOCOL_VERSION,
                ops,
            })?;
            metrics.push("delete_active_frame", frame(&mut self.bench.window)?);
            self.gates()?;
            let mut settled = false;
            for _ in 0..MAX_SETTLE_FRAMES {
                for event in self.bench.window.take_events() {
                    if event.node == id
                        && let EventKind::ListRange(range) = event.kind
                    {
                        if self.previous_request == Some(range) {
                            return Err("delete repeated a native range".into());
                        }
                        self.previous_request = Some(range);
                        metrics.stats.posts += 1;
                    }
                }
                if self.bench.window.next_frame() == 0 {
                    settled = true;
                    break;
                }
                metrics.continuation_frames += 1;
                self.gates()?;
            }
            if !settled {
                return Err("deleted section did not settle".into());
            }
        }
        Ok(())
    }

    fn correct_header(&mut self, metrics: &mut WindowedMetrics) -> Result<()> {
        use tansy_core::{Op, Patch, PropsPatch};
        self.return_to_first_section(metrics)?;
        for step in 0..12 {
            let id = *self
                .mounted_logical
                .get(&0)
                .ok_or("no mounted active section-zero header")?;
            let extent =
                tansy_core::Length::Points(tansy_core::NonNegative::new(if step % 2 == 0 {
                    90.0
                } else {
                    45.0
                })?);
            let style = tansy_core::Style {
                height: (!self.shape.horizontal).then_some(extent),
                width: self.shape.horizontal.then_some(extent),
                ..tansy_core::Style::default()
            };
            self.bench.window.handle().submit(tansy_core::Batch {
                version: tansy_core::PROTOCOL_VERSION,
                ops: vec![Op::Patch {
                    id,
                    props: PropsPatch {
                        style: Patch::Set(style.into()),
                        ..PropsPatch::default()
                    },
                }],
            })?;
            metrics.push("correction_frame", frame(&mut self.bench.window)?);
            self.gates()?;
            self.settle(metrics)?;
        }
        Ok(())
    }
}

fn sticky_config_patch(id: tansy_core::NodeId, config: tansy_core::ListConfig) -> tansy_core::Op {
    tansy_core::Op::Patch {
        id,
        props: tansy_core::PropsPatch {
            list: Some(Box::new(tansy_core::Patch::Set(config))),
            ..tansy_core::PropsPatch::default()
        },
    }
}

/// Adds the same one-node colored subtree as a ready header, independently of
/// metadata. This isolates painting an extra row from native sticky bookkeeping.
/// Measured controls use the initial 35pt header; later headers vary 35–61pt but
/// retain exactly the same subtree and quad count.
fn add_sticky_probe_row(
    batch: &mut tansy_core::Batch,
    root: tansy_core::NodeId,
    shape: StickyShape,
) -> Result<()> {
    use tansy_core::{Edges, Kind, Length, NonNegative, Op, Position, Props, SignedLength, Style};
    let id = shapes::node(0)?;
    let extent = Length::Points(NonNegative::new(if shape.measured { 35.0 } else { 25.0 })?);
    let cross = Length::Percent(NonNegative::new(100.0)?);
    let zero = SignedLength::Points(tansy_core::Finite::new(0.0)?);
    batch.ops.insert(
        0,
        Op::Create {
            id,
            kind: Kind::View(Props {
                style: Style {
                    position: Some(Position::Absolute),
                    inset: Some(Edges {
                        top: zero,
                        left: zero,
                        right: SignedLength::Auto,
                        bottom: SignedLength::Auto,
                    }),
                    width: Some(if shape.horizontal { extent } else { cross }),
                    height: Some(if shape.horizontal { cross } else { extent }),
                    background: Some(tansy_core::Color::from([220, 230, 245, 255])),
                    ..Style::default()
                }
                .into(),
                ..Props::default()
            }),
        },
    );
    batch.ops.push(Op::Append {
        parent: root,
        child: id,
    });
    Ok(())
}

fn report_sticky_lists() -> Result<()> {
    let extra_row = std::env::args().any(|argument| argument == "--sticky-extra-row");
    println!(
        "sticky,round,rows,measured,horizontal,scale,shape,enabled,metric,median_ms,p95_ms,samples"
    );
    for rows in WINDOWED_ROWS {
        for measured in [false, true] {
            for horizontal in [false, true] {
                if horizontal && rows != 10_000 {
                    continue;
                }
                for variant in [
                    "ordinary",
                    "tall_header",
                    "hidden_header",
                    "zero_header",
                    "empty_sections",
                    "stalled",
                    "prepend",
                    "correction",
                    "nested",
                    "delete_active",
                ] {
                    if extra_row && (variant != "ordinary" || horizontal) {
                        continue;
                    }
                    if horizontal && variant != "ordinary" {
                        continue;
                    }
                    if matches!(variant, "correction" | "zero_header") && !measured {
                        continue;
                    }
                    for scale in [1, 2] {
                        if extra_row && scale != 1 {
                            continue;
                        }
                        let shape = StickyShape {
                            rows,
                            measured,
                            horizontal,
                            variant,
                            scale,
                        };
                        for round in 0..4 {
                            let load = std::process::Command::new("sysctl")
                                .args(["-n", "vm.loadavg"])
                                .output()?;
                            if !load.status.success() {
                                return Err("sysctl vm.loadavg failed".into());
                            }
                            println!(
                                "sticky_load,{round},{rows},{measured},{horizontal},{scale},{variant},{}",
                                String::from_utf8(load.stdout)?.trim()
                            );
                            for sticky in if round % 2 == 0 {
                                [false, true]
                            } else {
                                [true, false]
                            } {
                                if variant == "ordinary" && !horizontal && scale == 2 {
                                    sticky_accessibility(shape, sticky, round)?;
                                }
                                let mut bench = StickyBench::new(shape, sticky)?;
                                let mut metrics = bench.run()?;
                                for (metric, values) in &mut metrics.times {
                                    if values.len() < 2 {
                                        continue;
                                    }
                                    let (median, p95) = quantiles(values)?;
                                    println!(
                                        "sticky,{round},{rows},{measured},{horizontal},{scale},{variant},{sticky},{metric},{median:.6},{p95:.6},{}",
                                        values.len()
                                    );
                                }
                                println!(
                                    "sticky_counters,{round},{rows},{measured},{horizontal},{scale},{variant},{sticky},continuations={} {}",
                                    metrics.continuation_frames, metrics.extra
                                );
                            }
                        }
                    }
                }
            }
        }
    }
    Ok(())
}

/// Publication is isolated after a drawn frame, as in the existing a11y shapes.
/// It measures a mounted off-window pin and a bounded reservoir, not adapter work.
fn sticky_accessibility(shape: StickyShape, sticky: bool, round: usize) -> Result<()> {
    use tansy_core::{Event, EventKind, ListRange};
    let mut harness = shapes::AccessibilityHarness::new()?;
    let root = tansy_core::NodeId::new(0)?;
    let mut lists =
        shapes::windowed_lists(shape.rows, 1, root, 0, windowed_extent(shape.measured))?;
    let list = lists.first_mut().ok_or("missing a11y list")?;
    let headers = shape.headers();
    for op in &mut list.batch.ops {
        if let tansy_core::Op::Create {
            kind: tansy_core::Kind::View(props),
            ..
        } = op
        {
            props.list = Some(Box::new(shape.config(sticky, &headers)?));
        }
    }
    harness.apply(list.batch.clone())?;
    list.responder.observe(&[Event {
        node: list.list,
        kind: EventKind::ListRange(ListRange::new(1, 50, 100, Some(0))?),
    }]);
    harness.apply(list.responder.answer()?.ok_or("no a11y reservoir answer")?)?;
    if !harness.scroll(-1_500.0) {
        return Err("a11y setup did not scroll".into());
    }
    for active in [false, true] {
        let mut samples = Vec::new();
        let mut nodes = 0;
        for sample in 0..32 {
            if !harness.scroll(if sample % 2 == 0 { -1.0 } else { 1.0 }) {
                return Err("a11y sample did not scroll".into());
            }
            let publication = harness.publish(active);
            if !active && publication.builds != 0 {
                return Err("inactive a11y built a snapshot".into());
            }
            nodes = nodes.max(publication.nodes);
            if sample >= 8 {
                samples.push(publication.build + publication.emit);
            }
        }
        let (median, p95) = quantiles(&mut samples)?;
        println!(
            "sticky,{round},{},{},{},2,a11y_{active},{sticky},publication,{median:.6},{p95:.6},{}",
            shape.rows,
            shape.measured,
            shape.horizontal,
            samples.len()
        );
        println!(
            "sticky_a11y_nodes,{round},{},{},{sticky},{active},{nodes}",
            shape.rows, shape.measured
        );
    }
    Ok(())
}

#[cfg(test)]
mod sticky_benchmark_tests {
    use super::*;

    #[test]
    fn extra_row_probe_paints_one_header_sized_subtree() -> Result<()> {
        for measured in [false, true] {
            for horizontal in [false, true] {
                let mut window = Headless::new()?;
                let mut batch = tansy_core::Batch {
                    version: tansy_core::PROTOCOL_VERSION,
                    ops: Vec::new(),
                };
                add_sticky_probe_row(
                    &mut batch,
                    window.root(),
                    StickyShape {
                        rows: 10_000,
                        measured,
                        horizontal,
                        variant: "ordinary",
                        scale: 1,
                    },
                )?;
                window.handle().submit(batch)?;
                frame(&mut window)?;
                let bounds = window
                    .painted_bounds(shapes::node(0)?)
                    .ok_or("probe row was not painted")?;
                assert_eq!(
                    if horizontal {
                        bounds.width
                    } else {
                        bounds.height
                    },
                    if measured { 35.0 } else { 25.0 }
                );
                assert_eq!((bounds.x, bounds.y), (0.0, 0.0));
            }
        }
        Ok(())
    }

    #[test]
    fn section_shapes_keep_bounded_work_and_coalesce_stalled_replies() -> Result<()> {
        for measured in [false, true] {
            let shape = StickyShape {
                rows: 10_000,
                measured,
                horizontal: false,
                variant: "stalled",
                scale: 1,
            };
            let mut bench = StickyBench::new(shape, true)?;
            let metrics = bench.run()?;
            assert!(metrics.stats.posts > metrics.stats.answers);
            assert!(bench.max_computations <= 32);
            assert!(bench.max_admitted <= 512);
            assert!(bench.mounted_runs <= 3);
        }
        Ok(())
    }

    #[test]
    fn section_edits_and_nested_placeholder_scripts_complete() -> Result<()> {
        for measured in [false, true] {
            for variant in ["prepend", "delete_active", "correction", "nested"] {
                let mut bench = StickyBench::new(
                    StickyShape {
                        rows: 10_000,
                        measured,
                        horizontal: false,
                        variant,
                        scale: 2,
                    },
                    true,
                )?;
                bench.run()?;
                assert!(bench.max_admitted <= 512);
            }
        }
        Ok(())
    }

    #[test]
    fn hidden_and_empty_boundaries_remain_bounded() -> Result<()> {
        for variant in ["hidden_header", "zero_header", "empty_sections"] {
            let mut bench = StickyBench::new(
                StickyShape {
                    rows: 10_000,
                    measured: true,
                    horizontal: false,
                    variant,
                    scale: 1,
                },
                true,
            )?;
            bench.run()?;
            assert!(
                bench.max_comparisons
                    <= 2 * (bench.headers.len() + 1).next_power_of_two().ilog2() as usize + 32
            );
        }
        Ok(())
    }
}

/// Focus fixtures keep a distant header and a six-row reservoir in logical order.
/// Monotonic identities let mounting batches preserve every existing focus target.
struct FocusIdentity {
    row: tansy_core::NodeId,
    target: tansy_core::NodeId,
}

struct StickyFocusBench {
    window: Headless,
    shape: StickyShape,
    sticky: bool,
    header: u32,
    mounted: std::collections::BTreeSet<u32>,
    max_frame_selections: usize,
    max_key_frames: u64,
    identities: std::collections::BTreeMap<u32, FocusIdentity>,
    next_id: u64,
}

impl StickyFocusBench {
    fn list() -> Result<tansy_core::NodeId> {
        Ok(tansy_core::NodeId::new(65_536)?)
    }

    fn target(&self, row: u32) -> Result<tansy_core::NodeId> {
        Ok(self
            .identities
            .get(&row)
            .ok_or("missing focus fixture row")?
            .target)
    }

    fn allocate(&mut self) -> Result<tansy_core::NodeId> {
        self.next_id += 1;
        Ok(tansy_core::NodeId::new(self.next_id)?)
    }

    fn size(&self, main: f64, cross: f64) -> Result<tansy_core::Style> {
        use tansy_core::{Length, NonNegative, Style};
        let main = Length::Points(NonNegative::new(main)?);
        let cross = Length::Points(NonNegative::new(cross)?);
        Ok(Style {
            width: Some(if self.shape.horizontal { main } else { cross }),
            height: Some(if self.shape.horizontal { cross } else { main }),
            ..Style::default()
        })
    }

    fn new(shape: StickyShape, sticky: bool, boundary: bool) -> Result<Self> {
        use tansy_core::{Kind, Op, Props};
        let mut bench = Self {
            window: Headless::new()?,
            shape,
            sticky,
            header: (shape.rows / 2 / 100) * 100,
            mounted: std::collections::BTreeSet::new(),
            max_frame_selections: 0,
            max_key_frames: 0,
            identities: std::collections::BTreeMap::new(),
            next_id: 100_000,
        };
        let mut config = shape.config(sticky, &shape.headers())?;
        config.overscan = Some(tansy_core::Overscan::new(0.0)?);
        // Equal actual and estimated extents isolate focus from convergence; the
        // estimated backend still measures each newly admitted row through layout.
        config.extent = if shape.measured {
            tansy_core::ListExtent::Estimated(tansy_core::EstimatedItemExtent::new(20.0)?)
        } else {
            tansy_core::ListExtent::Fixed(tansy_core::ItemExtent::new(20.0)?)
        };
        let mut ops = vec![
            Op::Create {
                id: Self::list()?,
                kind: Kind::View(Props {
                    list: Some(Box::new(config)),
                    style: bench.size(100.0, 200.0)?.into(),
                    ..Props::default()
                }),
            },
            Op::Append {
                parent: bench.window.root(),
                child: Self::list()?,
            },
        ];
        let rows: Vec<_> = std::iter::once(bench.header)
            .chain(bench.header + 30..bench.header + 36)
            .chain((bench.header + 100..bench.header + 102).filter(|_| boundary))
            .collect();
        bench.add_rows(&rows, &mut ops)?;
        ops.push(bench.declaration(true)?);
        bench.commit(ops)?;
        bench.settle()?;
        bench.scroll_to(f64::from(bench.header + 30) * 20.0)?;
        bench.window.take_events();
        Ok(bench)
    }

    fn declaration(&self, initial: bool) -> Result<tansy_core::Op> {
        use tansy_core::{ListRowsRequest, ListRun, ListSplice, Op};
        let mut runs: Vec<ListRun> = Vec::new();
        for &row in &self.mounted {
            if let Some(last) = runs.last_mut()
                && last.start + last.count == row
            {
                last.count += 1;
            } else {
                runs.push(ListRun {
                    start: row,
                    count: 1,
                });
            }
        }
        if runs.len() > 3 || self.mounted.len() > 512 {
            return Err("focus fixture exceeded reservoir bounds".into());
        }
        Ok(Op::ListRows(Box::new(ListRowsRequest::new(
            Self::list()?,
            1,
            self.shape.rows,
            runs.into(),
            if initial {
                vec![ListSplice {
                    at: 0,
                    remove: 0,
                    insert: self.shape.rows,
                }]
                .into()
            } else {
                Box::default()
            },
        )?)))
    }

    fn add_rows(&mut self, rows: &[u32], ops: &mut Vec<tansy_core::Op>) -> Result<()> {
        use tansy_core::{Kind, Op, Props};
        for &row in rows {
            if !self.mounted.insert(row) {
                continue;
            }
            let id = self.allocate()?;
            let target = if row.is_multiple_of(100) {
                self.allocate()?
            } else {
                id
            };
            self.identities
                .insert(row, FocusIdentity { row: id, target });
            let header = row.is_multiple_of(100);
            ops.push(Op::Create {
                id,
                kind: Kind::View(Props {
                    focusable: !header,
                    style: self.size(20.0, 200.0)?.into(),
                    ..Props::default()
                }),
            });
            if header {
                let button = target;
                ops.extend([
                    Op::Create {
                        id: button,
                        kind: Kind::View(Props {
                            focusable: true,
                            style: self.size(10.0, 10.0)?.into(),
                            ..Props::default()
                        }),
                    },
                    Op::Append {
                        parent: id,
                        child: button,
                    },
                ]);
            }
            ops.push(match self.mounted.range(row + 1..).next() {
                Some(&next) => Op::Insert {
                    parent: Self::list()?,
                    child: id,
                    before: self
                        .identities
                        .get(&next)
                        .ok_or("missing next fixture row")?
                        .row,
                },
                None => Op::Append {
                    parent: Self::list()?,
                    child: id,
                },
            });
        }
        Ok(())
    }

    fn commit(&mut self, ops: Vec<tansy_core::Op>) -> Result<Duration> {
        self.window.handle().submit(tansy_core::Batch {
            version: tansy_core::PROTOCOL_VERSION,
            ops,
        })?;
        frame(&mut self.window)
    }

    fn settle(&mut self) -> Result<()> {
        for _ in 0..MAX_SETTLE_FRAMES {
            if self.window.next_frame() == 0 {
                return Ok(());
            }
        }
        Err("focus fixture did not settle".into())
    }

    fn offset(&mut self) -> Result<f64> {
        let offset = self
            .window
            .precise_scroll_offset(Self::list()?)
            .ok_or("no focus list offset")?;
        Ok(if self.shape.horizontal {
            offset.x
        } else {
            offset.y
        })
    }

    fn scroll_to(&mut self, offset: f64) -> Result<()> {
        let delta = offset - self.offset()?;
        // Fixture offsets are exact integer points inside the f32 exact range.
        #[allow(clippy::cast_possible_truncation)] // Exact integer deltas below 2^24.
        let delta = delta as f32;
        let horizontal = self.shape.horizontal;
        let list = Self::list()?;
        input_frame(&mut self.window, |window| {
            window.scroll_node(
                list,
                if horizontal { -delta } else { 0.0 },
                if horizontal { 0.0 } else { -delta },
            );
        })?;
        self.settle()
    }

    fn focus(&mut self, row: u32) -> Result<Duration> {
        let target = self.target(row)?;
        let before = self.window.frames();
        let selections = self.window.sticky_work().selections;
        let elapsed = self.window.timed_focus_reveal(target);
        if self.window.frames() <= before {
            return Err(
                format!("focus reveal drew {} frames", self.window.frames() - before).into(),
            );
        }
        let work = self.window.sticky_work();
        self.max_frame_selections = self.max_frame_selections.max(work.selections - selections);
        let events = self.window.take_events();
        if !events
            .iter()
            .any(|event| event.node == target && event.kind == tansy_core::EventKind::Focus)
        {
            return Err(format!("focus request did not land on row {row}: {events:?}").into());
        }
        Ok(elapsed)
    }

    fn key(&mut self, reverse: bool) -> Result<FocusKeySample> {
        let modifiers = tansy_core::Modifiers {
            shift: reverse,
            ..Default::default()
        };
        let before = self.window.frames();
        let start = Instant::now();
        let dispatch = self.window.timed_key_down("tab", modifiers);
        let whole = start.elapsed();
        if self.window.frames() <= before {
            return Err(format!("Tab drew {} frames", self.window.frames() - before).into());
        }
        self.max_key_frames = self.max_key_frames.max(self.window.frames() - before);
        Ok(FocusKeySample { dispatch, whole })
    }
}

struct FocusKeySample {
    dispatch: Duration,
    whole: Duration,
}

fn sticky_focus_adjacent(
    bench: &mut StickyFocusBench,
    metrics: &mut WindowedMetrics,
) -> Result<()> {
    use tansy_core::EventKind;
    bench.focus(bench.header + 31)?;
    let sample = bench.key(false)?;
    metrics.push("adjacent_key", sample.whole);
    metrics.push("adjacent_dispatch", sample.dispatch);
    let target = bench.target(bench.header + 32)?;
    let events = bench.window.take_events();
    if !events
        .iter()
        .any(|event| event.node == target && event.kind == EventKind::Focus)
        || events
            .iter()
            .any(|event| matches!(event.kind, EventKind::ListRange(_)))
    {
        return Err(format!("adjacent Tab did not land without a request: {events:?}").into());
    }
    Ok(())
}

fn sticky_focus_gap(
    bench: &mut StickyFocusBench,
    reverse: bool,
    metrics: &mut WindowedMetrics,
) -> Result<()> {
    use tansy_core::EventKind;
    let source = if reverse {
        bench.header + 30
    } else {
        bench.header
    };
    let destination = if reverse { source - 1 } else { source + 1 };
    bench.focus(source)?;
    // Metadata-free focus naturally reveals the far pin. Restore the same scroll
    // geometry as sticky without changing focus before timing its gap traversal.
    if !reverse && !bench.sticky {
        bench.scroll_to(f64::from(bench.header + 30) * 20.0)?;
        bench.window.take_events();
    }
    let sample = bench.key(reverse)?;
    let label = if reverse {
        "reverse_gap_key"
    } else {
        "forward_gap_key"
    };
    metrics.push(label, sample.whole);
    metrics.push(
        if reverse {
            "reverse_gap_dispatch"
        } else {
            "forward_gap_dispatch"
        },
        sample.dispatch,
    );
    let events = bench.window.take_events();
    let ranges: Vec<_> = events
        .iter()
        .filter_map(|event| match event.kind {
            EventKind::ListRange(range) => Some(range),
            _ => None,
        })
        .collect();
    let [range] = ranges.as_slice() else {
        return Err(format!("gap must post exactly one request: {events:?}").into());
    };
    if range.start() > destination
        || range.end() <= destination
        || events
            .iter()
            .any(|event| matches!(event.kind, EventKind::Focus | EventKind::Blur))
    {
        return Err(format!("gap failed to wait for row {destination}: {events:?}").into());
    }
    sticky_focus_repeats(bench, source, reverse)?;
    let rows: Vec<_> = (range.start()..range.end()).collect();
    let mut ops = Vec::new();
    bench.add_rows(&rows, &mut ops)?;
    ops.push(bench.declaration(false)?);
    metrics.push(
        if reverse {
            "reverse_gap_landing"
        } else {
            "forward_gap_landing"
        },
        bench.commit(ops)?,
    );
    let landed = bench.window.take_events();
    let target = bench.target(destination)?;
    if !landed
        .iter()
        .any(|event| event.node == target && event.kind == EventKind::Focus)
        || landed
            .iter()
            .any(|event| matches!(event.kind, EventKind::ListRange(_)))
    {
        return Err(format!("mount did not land once without another range: {landed:?}").into());
    }
    bench.window.key(
        "tab",
        tansy_core::Modifiers {
            shift: reverse,
            ..Default::default()
        },
        false,
        false,
    );
    let source_id = bench.target(source)?;
    if !bench
        .window
        .take_events()
        .iter()
        .any(|event| event.node == source_id && matches!(event.kind, EventKind::KeyUp { .. }))
    {
        return Err("gap key-up lost original target".into());
    }
    metrics.stats.posts += 1;
    metrics.stats.answers += 1;
    Ok(())
}

fn sticky_focus_repeats(bench: &mut StickyFocusBench, source: u32, reverse: bool) -> Result<()> {
    use tansy_core::{EventKind, Modifiers};
    let modifiers = Modifiers {
        shift: reverse,
        ..Default::default()
    };
    for _ in 0..3 {
        let before = bench.window.frames();
        bench.window.key("tab", modifiers, true, true);
        let repeated = bench.window.take_events();
        let source_id = bench.target(source)?;
        if bench.window.frames() <= before
            || !repeated.iter().any(|event| {
                event.node == source_id && matches!(event.kind, EventKind::KeyDown { .. })
            })
            || repeated.iter().any(|event| {
                matches!(
                    event.kind,
                    EventKind::ListRange(_) | EventKind::Focus | EventKind::Blur
                )
            })
        {
            return Err(format!("repeat Tab did not stay consumed: {repeated:?}").into());
        }
    }
    Ok(())
}

fn sticky_focus_reveals(bench: &mut StickyFocusBench, metrics: &mut WindowedMetrics) -> Result<()> {
    bench.scroll_to(f64::from(bench.header + 31) * 20.0 + 10.0)?;
    bench.window.take_events();
    let elapsed = bench.focus(bench.header + 31)?;
    metrics.push("reveal_covered", elapsed);
    let expected = f64::from(bench.header + 31) * 20.0 - if bench.sticky { 20.0 } else { 0.0 };
    if (bench.offset()? - expected).abs() > 0.01 {
        return Err(format!(
            "covered reveal offset {}, expected {expected}",
            bench.offset()?
        )
        .into());
    }
    let elapsed = bench.focus(bench.header + 101)?;
    metrics.push("reveal_boundary", elapsed);
    let bounds = bench
        .window
        .painted_bounds(bench.target(bench.header + 101)?)
        .ok_or("boundary target was not painted")?;
    let start = if bench.shape.horizontal {
        bounds.x
    } else {
        bounds.y
    };
    let length = if bench.shape.horizontal {
        bounds.width
    } else {
        bounds.height
    };
    if start < 20.0 || start + length > 100.0 {
        return Err(format!("boundary reveal is outside usable viewport: {bounds:?}").into());
    }
    bench.scroll_to(f64::from(bench.header + 130) * 20.0)?;
    bench.window.take_events();
    let before = bench.offset()?;
    let elapsed = bench.focus(bench.header + 100)?;
    metrics.push("reveal_header", elapsed);
    if bench.sticky && (bench.offset()? - before).abs() > 0.01 {
        return Err("focus inside pinned header changed offset".into());
    }
    Ok(())
}

fn sticky_placeholder_reveal(bench: &mut StickyFocusBench) -> Result<Duration> {
    use tansy_core::EventKind;
    let row = bench.header + 10;
    if bench.mounted.contains(&row) {
        return Err("placeholder fixture unexpectedly mounted".into());
    }
    bench.window.take_events();
    let before = bench.window.frames();
    let elapsed = bench
        .window
        .timed_placeholder_reveal(StickyFocusBench::list()?, row);
    if bench.window.frames() <= before {
        return Err("placeholder ScrollIntoView drew no frame".into());
    }
    let expected = f64::from(row) * 20.0 - if bench.sticky { 20.0 } else { 0.0 };
    // The unmounted row has arithmetic geometry: this places its entire 20pt span
    // below the pinned 20pt header (at the viewport start for the plain control).
    if (bench.offset()? - expected).abs() > 0.01 {
        return Err(format!(
            "placeholder offset {}, expected {expected}",
            bench.offset()?
        )
        .into());
    }
    if bench.sticky {
        let bounds = bench
            .window
            .painted_bounds(bench.target(bench.header)?)
            .ok_or("placeholder reveal did not paint the pinned header descendant")?;
        let leading = if bench.shape.horizontal {
            bounds.x
        } else {
            bounds.y
        };
        if leading.abs() > 0.01 {
            return Err(format!("placeholder header was not pinned: {bounds:?}").into());
        }
    }
    let events = bench.window.take_events();
    let ranges: Vec<_> = events
        .iter()
        .filter_map(|event| match event.kind {
            EventKind::ListRange(range) => Some(range),
            _ => None,
        })
        .collect();
    let [range] = ranges.as_slice() else {
        return Err(format!("placeholder must post once: {events:?}").into());
    };
    if range.start() > row
        || range.end() <= row
        || events
            .iter()
            .any(|event| matches!(event.kind, EventKind::Focus | EventKind::Blur))
    {
        return Err(format!("placeholder request missed row or changed focus: {events:?}").into());
    }
    bench.settle()?;
    if bench
        .window
        .take_events()
        .iter()
        .any(|event| matches!(event.kind, EventKind::ListRange(_)))
    {
        return Err("placeholder repeated its request while unanswered".into());
    }
    Ok(elapsed)
}

fn sticky_reveal_gate(window: &Headless) -> Result<usize> {
    let work = window.sticky_reveal_work();
    if work.decisions == 0 || work.maximum > 3 {
        return Err(format!(
            "reveal decisions={} max placements={}",
            work.decisions, work.maximum
        )
        .into());
    }
    Ok(work.maximum)
}

fn sticky_focus_samples(shape: StickyShape, sticky: bool) -> Result<WindowedMetrics> {
    let mut kept = WindowedMetrics::default();
    let mut max_selections = 0;
    let mut max_key_frames = 0;
    let mut max_reveal_placements = 0;
    let mut max_placeholder_placements = 0;
    for sample in 0..16 {
        let mut metrics = WindowedMetrics::default();
        let mut bench = StickyFocusBench::new(shape, sticky, false)?;
        sticky_focus_adjacent(&mut bench, &mut metrics)?;
        max_key_frames = max_key_frames.max(bench.max_key_frames);
        max_reveal_placements = max_reveal_placements.max(sticky_reveal_gate(&bench.window)?);
        // Independent surfaces prevent a previous gap answer from filling this gap.
        for reverse in [false, true] {
            let mut bench = StickyFocusBench::new(shape, sticky, false)?;
            sticky_focus_gap(&mut bench, reverse, &mut metrics)?;
            max_key_frames = max_key_frames.max(bench.max_key_frames);
            max_reveal_placements = max_reveal_placements.max(sticky_reveal_gate(&bench.window)?);
        }
        let mut bench = StickyFocusBench::new(shape, sticky, true)?;
        sticky_focus_reveals(&mut bench, &mut metrics)?;
        max_selections = max_selections.max(bench.max_frame_selections);
        max_reveal_placements = max_reveal_placements.max(sticky_reveal_gate(&bench.window)?);
        let mut bench = StickyFocusBench::new(shape, sticky, false)?;
        // Reset setup's high-water mark to isolate the placeholder decision.
        let _ = bench.window.sticky_reveal_work();
        metrics.push("reveal_placeholder", sticky_placeholder_reveal(&mut bench)?);
        max_placeholder_placements =
            max_placeholder_placements.max(sticky_reveal_gate(&bench.window)?);
        if sample >= 4 {
            for (metric, values) in metrics.times {
                for value in values {
                    kept.push(metric, value);
                }
            }
            kept.stats.posts += metrics.stats.posts;
            kept.stats.answers += metrics.stats.answers;
        }
    }
    if sticky && (max_reveal_placements == 0 || max_placeholder_placements == 0) {
        return Err("sticky probes did not evaluate a placement".into());
    }
    kept.extra = format!(
        "requests={} answers={} consumed_repeats={} max_reveal_frame_selections={max_selections} max_key_frames={max_key_frames} max_reveal_decision_placements={max_reveal_placements} max_placeholder_decision_placements={max_placeholder_placements} placeholder_requests=12",
        kept.stats.posts,
        kept.stats.answers,
        kept.stats.answers * 3
    );
    Ok(kept)
}

fn report_sticky_focus() -> Result<()> {
    println!("focus,round,rows,measured,horizontal,sticky,metric,median_ms,p95_ms,samples");
    for rows in WINDOWED_ROWS {
        for measured in [false, true] {
            for horizontal in [false, true] {
                if horizontal && rows != 10_000 {
                    continue;
                }
                let shape = StickyShape {
                    rows,
                    measured,
                    horizontal,
                    variant: "ordinary",
                    scale: 1,
                };
                for round in 0..4 {
                    let load = std::process::Command::new("sysctl")
                        .args(["-n", "vm.loadavg"])
                        .output()?;
                    if !load.status.success() {
                        return Err("sysctl vm.loadavg failed".into());
                    }
                    println!(
                        "focus_load,{round},{rows},{measured},{horizontal},{}",
                        String::from_utf8(load.stdout)?.trim()
                    );
                    for sticky in if round % 2 == 0 {
                        [false, true]
                    } else {
                        [true, false]
                    } {
                        let mut metrics = sticky_focus_samples(shape, sticky)?;
                        for (metric, samples) in &mut metrics.times {
                            let (median, p95) = quantiles(samples)?;
                            println!(
                                "focus,{round},{rows},{measured},{horizontal},{sticky},{metric},{median:.6},{p95:.6},{}",
                                samples.len()
                            );
                        }
                        println!(
                            "focus_counters,{round},{rows},{measured},{horizontal},{sticky},{}",
                            metrics.extra
                        );
                    }
                }
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod sticky_focus_benchmark_tests {
    use super::*;

    #[test]
    fn rejected_focus_probe_does_not_force_a_frame() -> Result<()> {
        let mut window = Headless::new()?;
        let before = window.frames();
        window.timed_focus_reveal(tansy_core::NodeId::new(999_999)?);
        assert_eq!(window.frames(), before);
        assert!(window.take_events().is_empty());
        Ok(())
    }

    #[test]
    fn rejected_placeholder_probe_does_not_force_a_frame() -> Result<()> {
        let shape = StickyShape {
            rows: 10_000,
            measured: false,
            horizontal: false,
            variant: "ordinary",
            scale: 1,
        };
        let mut bench = StickyFocusBench::new(shape, true, false)?;
        for row in [bench.header + 30, shape.rows] {
            bench.window.take_events();
            let before = bench.window.frames();
            bench
                .window
                .timed_placeholder_reveal(StickyFocusBench::list()?, row);
            assert_eq!(bench.window.frames(), before);
            assert!(bench.window.take_events().is_empty());
        }
        Ok(())
    }

    #[test]
    fn production_tab_waits_for_each_gap_and_reveals_under_headers() -> Result<()> {
        for measured in [false, true] {
            for horizontal in [false, true] {
                for sticky in [false, true] {
                    let shape = StickyShape {
                        rows: 10_000,
                        measured,
                        horizontal,
                        variant: "ordinary",
                        scale: 1,
                    };
                    let metrics = sticky_focus_samples(shape, sticky)?;
                    assert_eq!(metrics.stats.posts, 24);
                    assert_eq!(metrics.stats.answers, 24);
                }
            }
        }
        Ok(())
    }
}

/// Quiet popover frames and a conservative whole structural-frame validation probe.
// One sequential benchmark script keeps setup outside the timed samples.
#[allow(clippy::too_many_lines)]
fn report_popovers() -> Result<()> {
    use tansy_core::{
        Batch, Finite, Kind, Layer, Length, NonNegative, Op, PROTOCOL_VERSION, PopoverAlign,
        PopoverAnchor, PopoverInitialFocus, PopoverLayer, PopoverNavigation, PopoverSide, Props,
        Style,
    };
    let control = std::env::var_os("TANSY_POPOVER_CONTROL").is_some();
    let sized = |width, height| -> Result<Style> {
        Ok(Style {
            width: Some(Length::Points(NonNegative::new(width)?)),
            height: Some(Length::Points(NonNegative::new(height)?)),
            ..Style::default()
        })
    };
    let declaration = PopoverLayer {
        anchor: PopoverAnchor::Point([Finite::new(50.0)?, Finite::new(50.0)?]),
        side: PopoverSide::Bottom,
        align: PopoverAlign::Start,
        offset: NonNegative::ZERO,
        match_width: false,
        navigation: PopoverNavigation::Tab,
        initial_focus: PopoverInitialFocus::First,
    };
    let batch = |ops| Batch {
        version: PROTOCOL_VERSION,
        ops,
    };
    println!("popover,shape,metric,median_ms,p95_ms,samples");
    for count in [5000, 20000] {
        let mut native = Headless::new()?;
        native.handle().submit(
            shapes::mount_labelled(Shape::Siblings, count, native.root(), Labels::Repeated)?.batch,
        )?;
        native.apply_next()?;
        let mut samples: Vec<_> = (0..120).map(|_| native.render_pass()).skip(20).collect();
        let (median, p95) = quantiles(&mut samples)?;
        println!(
            "popover,siblings_{count},quiet,{median:.6},{p95:.6},{}",
            samples.len()
        );
    }
    let mut native = Headless::new()?;
    let mut list = shapes::windowed_lists(
        10_000,
        1,
        native.root(),
        0,
        shapes::WindowedExtent::Fixed(25.0),
    )?
    .pop()
    .ok_or("list missing")?;
    native.handle().submit(list.batch.clone())?;
    native.apply_next()?;
    list.responder.observe(&native.take_events());
    if let Some(answer) = list.responder.answer()? {
        native.handle().submit(answer)?;
        native.apply_next()?;
    }
    let menu = shapes::node(1_000_000)?;
    if !control {
        let mut ops = vec![
            Op::Create {
                id: menu,
                kind: Kind::View(Props {
                    view: Layer::Popover(declaration).into(),
                    style: sized(150.0, 400.0)?.into(),
                    ..Props::default()
                }),
            },
            Op::Append {
                parent: native.root(),
                child: menu,
            },
        ];
        for index in 1..=20 {
            let item = shapes::node(1_000_000 + index)?;
            ops.extend([
                Op::Create {
                    id: item,
                    kind: Kind::View(Props {
                        press: true,
                        style: sized(150.0, 20.0)?.into(),
                        ..Props::default()
                    }),
                },
                Op::Append {
                    parent: menu,
                    child: item,
                },
            ]);
        }
        native.handle().submit(batch(ops))?;
        native.apply_next()?;
    }
    let mut samples: Vec<_> = (0..120).map(|_| native.render_pass()).skip(20).collect();
    let (median, p95) = quantiles(&mut samples)?;
    println!(
        "popover,windowed_10000_menu20,quiet,{median:.6},{p95:.6},{}",
        samples.len()
    );
    let mut native = Headless::new()?;
    let anchor = shapes::node(0)?;
    let mut ops = vec![
        Op::Create {
            id: anchor,
            kind: Kind::View(Props {
                style: sized(20.0, 20.0)?.into(),
                ..Props::default()
            }),
        },
        Op::Append {
            parent: native.root(),
            child: anchor,
        },
    ];
    for index in 1..=1000 {
        let menu = shapes::node(index)?;
        ops.extend([
            Op::Create {
                id: menu,
                kind: Kind::View(Props {
                    view: Layer::Popover(PopoverLayer {
                        anchor: PopoverAnchor::Node(anchor),
                        ..declaration
                    })
                    .into(),
                    style: sized(10.0, 10.0)?.into(),
                    ..Props::default()
                }),
            },
            Op::Append {
                parent: native.root(),
                child: menu,
            },
        ]);
    }
    native.handle().submit(batch(ops))?;
    native.apply_next()?;
    let mut samples = Vec::new();
    for index in 0..120 {
        native.handle().submit(batch(vec![
            Op::Remove {
                parent: native.root(),
                child: anchor,
            },
            Op::Append {
                parent: native.root(),
                child: anchor,
            },
        ]))?;
        let start = Instant::now();
        native.apply_next()?;
        if index >= 20 {
            samples.push(start.elapsed());
        }
    }
    let (median, p95) = quantiles(&mut samples)?;
    println!(
        "popover,anchors_1000,structural_whole_frame,{median:.6},{p95:.6},{}",
        samples.len()
    );
    Ok(())
}

/// The alpha of the sheet backdrop in the latest scene: the full-window `#aaaaaa` wash.
fn sheet_backdrop_alpha(native: &mut Headless) -> Option<f32> {
    native.read_window(|window| {
        let size = window.viewport_size().scale(window.scale_factor());
        window.painted_quads().into_iter().find_map(|quad| {
            let color = quad.background.as_solid()?;
            (color.s == 0.0 && (color.l - 2.0 / 3.0).abs() < 1e-6 && quad.bounds.size == size)
                .then_some(color.a)
        })
    })
}

/// An open sheet over 5k siblings: frames mid-entry (the fade) and after it (quiet).
/// Fails unless the fade frames draw a partial backdrop and the quiet ones a full one.
fn report_sheets() -> Result<()> {
    use tansy_core::{
        Batch, Kind, Layer, Length, NonNegative, Op, PROTOCOL_VERSION, Props, SheetLayer, Style,
    };
    println!("sheet,shape,metric,median_ms,p95_ms,samples");
    let mut native = Headless::new()?;
    native.handle().submit(
        shapes::mount_labelled(Shape::Siblings, 5000, native.root(), Labels::Repeated)?.batch,
    )?;
    native.apply_next()?;
    let sheet = shapes::node(1_000_000)?;
    native.handle().submit(Batch {
        version: PROTOCOL_VERSION,
        ops: vec![
            Op::Create {
                id: sheet,
                kind: Kind::View(Props {
                    view: Layer::Sheet(SheetLayer { open: true }).into(),
                    style: Style {
                        width: Some(Length::Points(NonNegative::new(300.0)?)),
                        height: Some(Length::Points(NonNegative::new(200.0)?)),
                        ..Style::default()
                    }
                    .into(),
                    ..Props::default()
                }),
            },
            Op::Append {
                parent: native.root(),
                child: sheet,
            },
        ],
    })?;
    // The entry starts at this first drawn frame; the clock then stops mid-fade.
    native.apply_next()?;
    native.advance_clock(100);
    let mut samples: Vec<_> = (0..120).map(|_| native.render_pass()).skip(20).collect();
    let alpha = sheet_backdrop_alpha(&mut native).ok_or("fade frame drew no backdrop")?;
    if !(alpha > 0.0 && alpha < 0.6) {
        return Err(format!("fade frame backdrop alpha {alpha} is not mid-entry").into());
    }
    let (median, p95) = quantiles(&mut samples)?;
    println!(
        "sheet,siblings_5000,fade,{median:.6},{p95:.6},{}",
        samples.len()
    );
    native.advance_clock(200);
    let mut samples: Vec<_> = (0..120).map(|_| native.render_pass()).skip(20).collect();
    let alpha = sheet_backdrop_alpha(&mut native).ok_or("quiet frame drew no backdrop")?;
    if (alpha - 0.6).abs() > 1e-6 {
        return Err(format!("quiet frame backdrop alpha {alpha} is not the full wash").into());
    }
    let (median, p95) = quantiles(&mut samples)?;
    println!(
        "sheet,siblings_5000,quiet,{median:.6},{p95:.6},{}",
        samples.len()
    );
    Ok(())
}

/// The leaves of the `--stepper-only` and `--date-keys-only` grids.
#[derive(Clone, Copy)]
enum GridLeaf {
    /// A plain View with one rounded 20 x 26 background.
    Plain,
    /// A numeric Stepper with its default declaration.
    Stepper,
    /// An en-US date Stepper with arrows, on `NOV_15`.
    Date,
}

/// Sunday 15 November 2026 as an epoch day, the date fixtures' value.
const NOV_15: i32 = 20_772;

/// An en-US date Stepper with arrows on `value`, posting `value_change`.
fn date_stepper(value: i32) -> tansy_core::StepperProps {
    tansy_core::StepperProps {
        date: Some(Box::new(tansy_core::DateMode { arrows: true })),
        min: f64::from(tansy_core::MIN_DAY),
        max: f64::from(tansy_core::MAX_DAY),
        default_value: Some(f64::from(value)),
        value_change: true,
        ..tansy_core::StepperProps::default()
    }
}

/// 40 rows of 25 `leaf`s under `root`, none shrinking. With 20-point leaves about 450
/// show in the 640 x 480 window and none overlap.
fn stepper_grid(root: tansy_core::NodeId, leaf: GridLeaf) -> Result<tansy_core::Batch> {
    use tansy_core::{
        Batch, Color, Direction, Kind, Length, NonNegative, Op, PROTOCOL_VERSION, Props,
        StepperProps, Style,
    };
    let fixed = |direction: Option<Direction>| -> Result<Style> {
        Ok(Style {
            direction,
            shrink: Some(NonNegative::ZERO),
            ..Style::default()
        })
    };
    let mut ops = Vec::with_capacity(2100);
    for row in 0..40 {
        let row_id = shapes::node(row * 26)?;
        ops.extend([
            Op::Create {
                id: row_id,
                kind: Kind::View(Props {
                    style: fixed(Some(Direction::Row))?.into(),
                    ..Props::default()
                }),
            },
            Op::Append {
                parent: root,
                child: row_id,
            },
        ]);
        for column in 1..=25 {
            let id = shapes::node(row * 26 + column)?;
            let kind = match leaf {
                GridLeaf::Stepper | GridLeaf::Date => {
                    let mut props = if matches!(leaf, GridLeaf::Date) {
                        date_stepper(NOV_15)
                    } else {
                        StepperProps::default()
                    };
                    *props.props.style = fixed(None)?;
                    Kind::Stepper(Box::new(props))
                }
                GridLeaf::Plain => Kind::View(Props {
                    style: Style {
                        width: Some(Length::Points(NonNegative::new(20.0)?)),
                        height: Some(Length::Points(NonNegative::new(26.0)?)),
                        background: Some(Color {
                            r: 236,
                            g: 236,
                            b: 236,
                            a: 255,
                        }),
                        border_radius: Some(NonNegative::new(5.0)?),
                        ..fixed(None)?
                    }
                    .into(),
                    ..Props::default()
                }),
            };
            ops.extend([
                Op::Create { id, kind },
                Op::Append {
                    parent: row_id,
                    child: id,
                },
            ]);
        }
    }
    Ok(Batch {
        version: PROTOCOL_VERSION,
        ops,
    })
}

/// See the module documentation for `--stepper-only`.
fn report_steppers() -> Result<()> {
    println!("stepper,shape,metric,median_ms,p95_ms,samples");
    for (shape, leaf) in [
        ("views_1000", GridLeaf::Plain),
        ("steppers_1000", GridLeaf::Stepper),
    ] {
        let mut native = Headless::new()?;
        native.handle().submit(stepper_grid(native.root(), leaf)?)?;
        native.apply_next()?;
        let mut samples: Vec<_> = (0..120).map(|_| native.render_pass()).skip(20).collect();
        let (median, p95) = quantiles(&mut samples)?;
        println!(
            "stepper,{shape},quiet,{median:.6},{p95:.6},{}",
            samples.len()
        );
        let frames = native.frames();
        native.advance_clock(5000);
        let queued = native.next_frame();
        if native.frames() != frames || queued != 0 {
            return Err(format!("{shape}: idle clock drew or queued a frame").into());
        }
        println!("stepper,{shape},idle_timer_frames,0,0,1");
    }
    report_held_stepper()
}

/// One held Stepper at the window origin over 5,000 plain siblings: repeat ticks.
fn report_held_stepper() -> Result<()> {
    use tansy_core::{Batch, Kind, Op, PROTOCOL_VERSION, StepperProps};
    let mut native = Headless::new()?;
    let held = shapes::node(0)?;
    native.handle().submit(Batch {
        version: PROTOCOL_VERSION,
        ops: vec![
            Op::Create {
                id: held,
                kind: Kind::Stepper(Box::new(StepperProps {
                    max: 1_000_000.0,
                    ..StepperProps::default()
                })),
            },
            Op::Append {
                parent: native.root(),
                child: held,
            },
        ],
    })?;
    native.apply_next()?;
    native.handle().submit(
        shapes::mount_from(Shape::Siblings, 5000, native.root(), Labels::Repeated, 1)?.batch,
    )?;
    native.apply_next()?;
    native.render_pass();
    let value = |native: &mut Headless| {
        native.inspect(|tree| {
            tree.stepper_state(held)
                .map(tansy_core::StepperState::value)
        })
    };
    // The upper half of the native 20 x 26 frame at the window origin.
    native.press_down((10.0, 6.0));
    native.next_frame();
    native.advance_clock(500);
    native.next_frame();
    let mut ticks = Vec::new();
    for index in 0..140 {
        let (before, frames) = (value(&mut native), native.frames());
        let start = Instant::now();
        native.advance_clock(100);
        native.next_frame();
        let elapsed = start.elapsed();
        if value(&mut native) == before || native.frames() != frames + 1 {
            return Err(format!("tick {index} did not change the value in one frame").into());
        }
        if index >= 20 {
            ticks.push(elapsed);
        }
    }
    // Full frames of the same held, pressed state, for comparison with a tick.
    let mut frames: Vec<_> = (0..120).map(|_| native.render_pass()).skip(20).collect();
    native.release((10.0, 6.0));
    for (metric, samples) in [("tick", &mut ticks), ("held_quiet", &mut frames)] {
        let (median, p95) = quantiles(samples)?;
        println!(
            "stepper,held_over_siblings_5000,{metric},{median:.6},{p95:.6},{}",
            samples.len()
        );
    }
    Ok(())
}

/// Timed samples per key or quiet shape in `--date-keys-only` and `--calendar-keys-only`.
const KEY_SAMPLES: usize = 100;

/// Discarded samples before `KEY_SAMPLES`.
const KEY_WARMUP: usize = 20;

/// Median, p95 and p99 of `samples` in milliseconds, nearest rank above the median.
fn percentiles(samples: &mut [Duration]) -> Result<(f64, f64, f64)> {
    let (median, p95) = quantiles(samples)?;
    let p99 = samples
        .get((samples.len() * 99).div_ceil(100) - 1)
        .ok_or("no p99")?
        .as_secs_f64()
        * 1000.0;
    Ok((median, p95, p99))
}

/// Renderer work between two readings, `later - earlier`.
fn work_since(
    later: tansy_gpui::headless::RenderWork,
    earlier: tansy_gpui::headless::RenderWork,
) -> tansy_gpui::headless::RenderWork {
    tansy_gpui::headless::RenderWork {
        styled: later.styled - earlier.styled,
        layout_writes: later.layout_writes - earlier.layout_writes,
        measures: later.measures - earlier.measures,
        shapes: later.shapes - earlier.shapes,
    }
}

/// One key of a keyboard benchmark: dispatch plus its drawn frame, dispatch alone, and
/// the renderer work and focus visits it cost.
struct KeyFrame {
    total: Duration,
    dispatch: Duration,
    frames: u64,
    work: tansy_gpui::headless::RenderWork,
    visits: u64,
    events: Vec<tansy_core::Event>,
}

impl KeyFrame {
    /// Whether the key moved Tansy focus to `id`.
    fn focused(&self, id: tansy_core::NodeId) -> bool {
        self.events
            .iter()
            .any(|event| event.node == id && event.kind == tansy_core::EventKind::Focus)
    }
}

/// Presses `key` through GPUI dispatch and runs until parked, which draws the frame
/// the key notified. Counter reads and event draining stay outside the timing.
fn key_frame(window: &mut Headless, key: &str) -> KeyFrame {
    let (frames, work, visits) = (window.frames(), window.render_work(), window.focus_visits());
    let start = Instant::now();
    let dispatch = window.timed_key_down(key, tansy_core::Modifiers::default());
    let total = start.elapsed();
    KeyFrame {
        total,
        dispatch,
        frames: window.frames() - frames,
        work: work_since(window.render_work(), work),
        visits: window.focus_visits() - visits,
        events: window.take_events(),
    }
}

/// Median and p99 of a keyboard shape's two timings, in milliseconds.
#[derive(Clone, Copy, Default)]
struct KeyTails {
    key_frame_median: f64,
    key_frame_p99: f64,
    dispatch_median: f64,
    dispatch_p99: f64,
}

/// Per-key timings and the largest per-key counters of one keyboard shape.
#[derive(Default)]
struct KeyShape {
    total: Vec<Duration>,
    dispatch: Vec<Duration>,
    shapes: u64,
    visits: u64,
}

impl KeyShape {
    /// Records `key` unless it is a warm-up sample.
    fn record(&mut self, sample: usize, key: &KeyFrame) {
        if sample >= KEY_WARMUP {
            self.total.push(key.total);
            self.dispatch.push(key.dispatch);
            self.shapes = self.shapes.max(key.work.shapes);
            self.visits = self.visits.max(key.visits);
        }
    }

    /// Prints the `key_frame` and `dispatch` rows and returns their medians and p99s.
    fn print(&mut self, mode: &str, shape: &str) -> Result<KeyTails> {
        let mut tails = KeyTails::default();
        for (metric, samples) in [
            ("key_frame", &mut self.total),
            ("dispatch", &mut self.dispatch),
        ] {
            let (median, p95, p99) = percentiles(samples)?;
            if metric == "key_frame" {
                (tails.key_frame_median, tails.key_frame_p99) = (median, p99);
            } else {
                (tails.dispatch_median, tails.dispatch_p99) = (median, p99);
            }
            println!(
                "{mode},{shape},{metric},{median:.6},{p95:.6},{p99:.6},{}",
                samples.len()
            );
        }
        Ok(tails)
    }
}

/// A key that drew other than one frame fails the run, as does a `layout_free` (date)
/// key that did layout work or shaped more than one line.
fn gate_key(label: &str, key: &KeyFrame, layout_free: bool) -> Result<()> {
    if key.frames != 1 {
        return Err(format!("{label} drew {} frames, not one", key.frames).into());
    }
    let work = key.work;
    if layout_free && (work.layout_writes != 0 || work.styled != 0 || work.measures != 0) {
        return Err(format!(
            "{label} did layout work: {} writes, {} styled, {} measures",
            work.layout_writes, work.styled, work.measures
        )
        .into());
    }
    // A date key reshapes at most its one line (DESIGN §7).
    if layout_free && work.shapes > 1 {
        return Err(format!("{label} shaped {} lines", work.shapes).into());
    }
    Ok(())
}

/// One focused Stepper alone in an active window, entered by Tab: numeric (max one
/// million) or `date_stepper(NOV_15)` with its cursor on the month segment.
fn focused_stepper(date: bool) -> Result<(Headless, tansy_core::NodeId)> {
    use tansy_core::{Batch, EventKind, Kind, Modifiers, Op, PROTOCOL_VERSION, StepperProps};
    let mut window = Headless::new()?;
    // The selected-segment fill paints only in the active window.
    window.activate();
    let id = shapes::node(0)?;
    let props = if date {
        date_stepper(NOV_15)
    } else {
        StepperProps {
            max: 1_000_000.0,
            value_change: true,
            ..StepperProps::default()
        }
    };
    window.handle().submit(Batch {
        version: PROTOCOL_VERSION,
        ops: vec![
            Op::Create {
                id,
                kind: Kind::Stepper(Box::new(props)),
            },
            Op::Append {
                parent: window.root(),
                child: id,
            },
        ],
    })?;
    window.apply_next()?;
    window.key("tab", Modifiers::default(), true, false);
    if !window
        .take_events()
        .iter()
        .any(|event| event.node == id && event.kind == EventKind::Focus)
    {
        return Err("Tab did not focus the Stepper".into());
    }
    Ok((window, id))
}

fn stepper_value(window: &mut Headless, id: tansy_core::NodeId) -> Option<f64> {
    window.inspect(|tree| tree.stepper_state(id).map(tansy_core::StepperState::value))
}

/// 5 s of executor clock with no input must draw no frame and run no queued callback.
fn gate_idle(window: &mut Headless, shape: &str) -> Result<()> {
    let frames = window.frames();
    window.advance_clock(5000);
    let queued = window.next_frame();
    if window.frames() != frames || queued != 0 {
        return Err(format!("{shape}: idle clock drew or queued a frame").into());
    }
    Ok(())
}

/// See the module documentation for `--date-keys-only`.
fn report_date_keys() -> Result<()> {
    println!("date,shape,metric,median_ms,p95_ms,p99_ms,samples");
    let stepper = report_up_key("steppers_up", false)?;
    let date = report_up_key("date_up", true)?;
    for (metric, date, stepper) in [
        (
            "key_frame_median_ratio",
            date.key_frame_median,
            stepper.key_frame_median,
        ),
        (
            "key_frame_p99_ratio",
            date.key_frame_p99,
            stepper.key_frame_p99,
        ),
        (
            "dispatch_median_ratio",
            date.dispatch_median,
            stepper.dispatch_median,
        ),
        (
            "dispatch_p99_ratio",
            date.dispatch_p99,
            stepper.dispatch_p99,
        ),
    ] {
        println!(
            "date,date_up_over_steppers_up,{metric},{:.3},1.2,1.2,{KEY_SAMPLES}",
            date / stepper
        );
    }
    report_date_digits()?;
    report_quiet_dates()
}

/// Up on a focused Stepper, numeric or date (its month segment); returns its tails.
fn report_up_key(shape: &str, date: bool) -> Result<KeyTails> {
    let (mut window, id) = focused_stepper(date)?;
    let mut timings = KeyShape::default();
    for sample in 0..KEY_WARMUP + KEY_SAMPLES {
        let before = stepper_value(&mut window, id);
        let key = key_frame(&mut window, "up");
        if stepper_value(&mut window, id) == before {
            return Err(format!("{shape} key {sample} left the value unchanged").into());
        }
        gate_key(&format!("{shape} key {sample}"), &key, date)?;
        timings.record(sample, &key);
    }
    let tail = timings.print("date", shape)?;
    let shapes = timings.shapes;
    println!("date,{shape},max_shapes_per_key,{shapes},{shapes},{shapes},{KEY_SAMPLES}");
    Ok(tail)
}

/// Day-segment typing: a first digit buffers, and a second commits day 12 or 13 in turn.
fn report_date_digits() -> Result<()> {
    let (mut window, id) = focused_stepper(true)?;
    // Month -> day.
    window.key("right", tansy_core::Modifiers::default(), true, false);
    window.take_events();
    let mut pending = KeyShape::default();
    let mut commit = KeyShape::default();
    for sample in 0..KEY_WARMUP + KEY_SAMPLES {
        let before = stepper_value(&mut window, id);
        let first = key_frame(&mut window, "1");
        if stepper_value(&mut window, id) != before {
            return Err(format!("date_digit key {sample} stored a value").into());
        }
        gate_key(&format!("date_digit key {sample}"), &first, true)?;
        pending.record(sample, &first);
        let second = key_frame(&mut window, if sample % 2 == 0 { "2" } else { "3" });
        if stepper_value(&mut window, id) == before {
            return Err(format!("date_digit_commit key {sample} left the value unchanged").into());
        }
        gate_key(&format!("date_digit_commit key {sample}"), &second, true)?;
        commit.record(sample, &second);
    }
    for (shape, timings) in [
        ("date_digit", &mut pending),
        ("date_digit_commit", &mut commit),
    ] {
        timings.print("date", shape)?;
        let shapes = timings.shapes;
        println!("date,{shape},max_shapes_per_key,{shapes},{shapes},{shapes},{KEY_SAMPLES}");
    }
    // A focused field with a cursor and no buffer is idle: no timer, no frame (A1).
    gate_idle(&mut window, "focused date field")?;
    println!("date,focused_date,idle_timer_frames,0,0,0,1");
    Ok(())
}

/// Leaves of `stepper_grid` whose laid-out box meets a `width` x 480 window.
fn visible_leaves(native: &mut Headless, width: f32) -> Result<usize> {
    let mut visible = 0;
    for row in 0..40 {
        for column in 1..=25 {
            let bounds = native
                .painted_bounds(shapes::node(row * 26 + column)?)
                .ok_or("a grid leaf has no laid-out box")?;
            if bounds.x < width && bounds.y < 480.0 {
                visible += 1;
            }
        }
    }
    Ok(visible)
}

/// Quiet frames over the `--stepper-only` grid of numeric and date Steppers.
fn report_quiet_dates() -> Result<()> {
    // `wide` fits all 25 date leaves of a row (about 99 points each), so as many date
    // leaves paint as numeric ones do in the default 640 x 480 window.
    for (shape, leaf, wide) in [
        ("steppers_1000", GridLeaf::Stepper, false),
        ("date_quiet_1000", GridLeaf::Date, false),
        ("date_quiet_1000_wide", GridLeaf::Date, true),
    ] {
        let mut native = Headless::new()?;
        if wide {
            native.resize(2500.0, 480.0);
        }
        native.handle().submit(stepper_grid(native.root(), leaf)?)?;
        native.apply_next()?;
        for _ in 0..KEY_WARMUP {
            native.render_pass();
        }
        let before = native.render_work();
        let mut samples: Vec<_> = (0..KEY_SAMPLES).map(|_| native.render_pass()).collect();
        let work = work_since(native.render_work(), before);
        if work.shapes != 0 || work.layout_writes != 0 {
            return Err(format!(
                "{shape}: quiet frames shaped {} lines and wrote {} layouts",
                work.shapes, work.layout_writes
            )
            .into());
        }
        let (median, p95, p99) = percentiles(&mut samples)?;
        println!(
            "date,{shape},quiet,{median:.6},{p95:.6},{p99:.6},{}",
            samples.len()
        );
        let visible = visible_leaves(&mut native, if wide { 2500.0 } else { 640.0 })?;
        println!("date,{shape},visible_leaves,{visible},{visible},{visible},1");
        gate_idle(&mut native, shape)?;
        println!("date,{shape},idle_timer_frames,0,0,0,1");
    }
    Ok(())
}

/// A `columns`-wide grid focus group of `cells` focusable, pressable cells on an 18-point
/// pitch, each placed absolutely and ringed through a 1-point `focus_style` border (as
/// DP-8's calendar cells are). Returns the window and the cell ids in order.
fn grid_window(cells: u16, columns: u16) -> Result<(Headless, Vec<tansy_core::NodeId>)> {
    use tansy_core::{
        Batch, Color, Edges, Finite, FocusGroup, FocusGroupActivation, FocusGroupOrientation, Kind,
        Length, NodeId, NonNegative, Op, Overlay, PROTOCOL_VERSION, Position, Props, SignedLength,
        Style,
    };
    const PITCH: f64 = 18.0;
    let points = |value: f64| -> Result<Option<Length>> {
        Ok(Some(Length::Points(NonNegative::new(value)?)))
    };
    let mut window = Headless::new()?;
    window.activate();
    let group = NodeId::new(65_536)?;
    let rows = cells.div_ceil(columns);
    let mut ops = vec![
        Op::Create {
            id: group,
            kind: Kind::View(Props {
                focus_group: Some(
                    FocusGroup::new(
                        FocusGroupOrientation::Both,
                        false,
                        FocusGroupActivation::Automatic,
                    )
                    .with_columns(columns)?,
                ),
                style: Style {
                    width: points(f64::from(columns) * PITCH)?,
                    height: points(f64::from(rows) * PITCH)?,
                    ..Style::default()
                }
                .into(),
                ..Props::default()
            }),
        },
        Op::Append {
            parent: window.root(),
            child: group,
        },
    ];
    let ring = Color {
        r: 0x99,
        g: 0xca,
        b: 0xff,
        a: 255,
    };
    let mut ids = Vec::with_capacity(usize::from(cells));
    for index in 0..cells {
        let id = NodeId::new(65_537 + u64::from(index))?;
        let at = |cell: u16| -> Result<SignedLength> {
            Ok(SignedLength::Points(Finite::new(f64::from(cell) * PITCH)?))
        };
        ops.extend([
            Op::Create {
                id,
                kind: Kind::View(Props {
                    focusable: true,
                    press: true,
                    style: Style {
                        position: Some(Position::Absolute),
                        inset: Some(Edges {
                            top: at(index / columns)?,
                            right: SignedLength::Auto,
                            bottom: SignedLength::Auto,
                            left: at(index % columns)?,
                        }),
                        width: points(PITCH)?,
                        height: points(PITCH)?,
                        border_width: Some(NonNegative::new(1.0)?),
                        border_color: Some(Color { a: 0, ..ring }),
                        ..Style::default()
                    }
                    .into(),
                    focus_style: Overlay::new(Style {
                        border_color: Some(ring),
                        ..Style::default()
                    }),
                    ..Props::default()
                }),
            },
            Op::Append {
                parent: group,
                child: id,
            },
        ]);
        ids.push(id);
    }
    window.handle().submit(Batch {
        version: PROTOCOL_VERSION,
        ops,
    })?;
    window.apply_next()?;
    Ok((window, ids))
}

/// The cell `offset` cells from `index`, which the key sequences keep inside the grid.
fn moved(index: usize, offset: isize) -> Result<usize> {
    index
        .checked_add_signed(offset)
        .ok_or_else(|| "a grid key left the grid".into())
}

/// Fails unless `key` drew one frame, moved focus to `ids[cell]` and stayed within
/// `bound` focus visits.
fn gate_grid_key(
    shape: &str,
    key: &KeyFrame,
    ids: &[tansy_core::NodeId],
    cell: usize,
    bound: u64,
) -> Result<()> {
    gate_key(&format!("{shape} key to cell {cell}"), key, false)?;
    let id = *ids.get(cell).ok_or("a grid key left the grid")?;
    if !key.focused(id) {
        return Err(format!("{shape}: a grid key did not focus cell {cell}").into());
    }
    if key.visits > bound {
        return Err(format!("{shape}: a grid key cost {} visits", key.visits).into());
    }
    Ok(())
}

/// Ancestor walk of a grid key: the cell, the group and the root (DP-7's visit test).
const GRID_DEPTH: u64 = 3;

/// See the module documentation for `--calendar-keys-only`.
fn report_calendar_keys() -> Result<()> {
    println!("calendar,shape,metric,median_ms,p95_ms,p99_ms,samples");
    // A month page: Tab enters cell 0; Down, Right, Up and Left walk a 2 x 2 square.
    let (mut window, ids) = grid_window(42, 7)?;
    window.key("tab", tansy_core::Modifiers::default(), true, false);
    if !window
        .take_events()
        .iter()
        .any(|event| Some(&event.node) == ids.first() && event.kind == tansy_core::EventKind::Focus)
    {
        return Err("Tab did not focus the first grid cell".into());
    }
    let mut keys: [(&str, isize, KeyShape); 4] = [
        ("down", 7, KeyShape::default()),
        ("right", 1, KeyShape::default()),
        ("up", -7, KeyShape::default()),
        ("left", -1, KeyShape::default()),
    ];
    let bound = 4 * (7 + GRID_DEPTH);
    let mut cell = 0;
    for sample in 0..KEY_WARMUP + KEY_SAMPLES {
        for (name, offset, timings) in &mut keys {
            let key = key_frame(&mut window, name);
            cell = moved(cell, *offset)?;
            gate_grid_key("grid_42", &key, &ids, cell, bound)?;
            timings.record(sample, &key);
        }
    }
    for (name, _, timings) in &mut keys {
        timings.print("calendar", &format!("grid_42_{name}"))?;
    }
    let mut visits = Vec::new();
    for columns in [7_u16, 100] {
        visits.push(report_grid_visits(columns)?);
    }
    println!("visits,shape,columns,keys,max_per_key,bound_per_key,total");
    for row in visits {
        println!("{row}");
    }
    Ok(())
}

/// 100 keys over a 1,000-cell grid `columns` wide: Down, Right, Down, Left, Up, Left,
/// Up, Right repeated, a net-zero walk from row 2, column 1. Prints the key timings
/// and returns the visit row; fails when one key exceeds 4 x (`columns` + depth) visits.
fn report_grid_visits(columns: u16) -> Result<String> {
    const CELLS: u16 = 1000;
    const KEYS: usize = 100;
    let (mut window, ids) = grid_window(CELLS, columns)?;
    let shape = format!("grid_1000_c{columns}");
    for name in ["tab", "down", "down", "right"] {
        window.key(name, tansy_core::Modifiers::default(), true, false);
    }
    let mut cell = 2 * usize::from(columns) + 1;
    if !window.take_events().iter().any(|event| {
        Some(&event.node) == ids.get(cell) && event.kind == tansy_core::EventKind::Focus
    }) {
        return Err(format!("{shape}: entry keys did not reach row 2, column 1").into());
    }
    let width = isize::try_from(columns)?;
    let cycle = [
        ("down", width),
        ("right", 1),
        ("down", width),
        ("left", -1),
        ("up", -width),
        ("left", -1),
        ("up", -width),
        ("right", 1),
    ];
    let bound = 4 * (u64::from(columns) + GRID_DEPTH);
    let (mut most, mut total) = (0, 0);
    let mut samples = Vec::with_capacity(KEYS);
    for (name, offset) in cycle.iter().cycle().take(KEYS) {
        let key = key_frame(&mut window, name);
        cell = moved(cell, *offset)?;
        gate_grid_key(&shape, &key, &ids, cell, bound)?;
        most = most.max(key.visits);
        total += key.visits;
        samples.push(key.total);
    }
    let (median, p95, p99) = percentiles(&mut samples)?;
    println!(
        "calendar,{shape},key_frame,{median:.6},{p95:.6},{p99:.6},{}",
        samples.len()
    );
    Ok(format!(
        "visits,{shape},{columns},{KEYS},{most},{bound},{total}"
    ))
}

/// The `--outline-only` fixture: a 400-point windowed outline `list` under `root` with
/// `count` rows, the first `mounted` declared at levels 1 to 4, every third expandable.
fn outline_ops(
    root: tansy_core::NodeId,
    list: tansy_core::NodeId,
    count: u32,
    mounted: u32,
) -> Result<Vec<tansy_core::Op>> {
    use tansy_core::{
        ItemExtent, Kind, Length, ListAxis, ListConfig, ListExtent, ListMetadata, ListRowsRequest,
        ListRun, ListSplice, NonNegative, Op, OutlineRow, Props, SelectionConfig,
        SelectionHighlight, SelectionMode, Style, ViewDeclarations,
    };
    let points = |value: f64| -> Result<Option<Length>> {
        Ok(Some(Length::Points(NonNegative::new(value)?)))
    };
    let mut ops = vec![
        Op::Create {
            id: list,
            kind: Kind::View(Props {
                focusable: true,
                list: Some(Box::new(ListConfig {
                    outline: true,
                    axis: ListAxis::Vertical,
                    extent: ListExtent::Fixed(ItemExtent::new(20.0)?),
                    windowed: true,
                    reorder: false,
                    overscan: None,
                    row_metadata: ListMetadata::default(),
                    selection: Some(SelectionConfig {
                        mode: SelectionMode::Single,
                        allow_empty: true,
                        highlight: SelectionHighlight::Native,
                    }),
                })),
                style: Style {
                    width: points(400.0)?,
                    height: points(400.0)?,
                    ..Style::default()
                }
                .into(),
                ..Props::default()
            }),
        },
        Op::Append {
            parent: root,
            child: list,
        },
    ];
    for index in 0..mounted {
        let row = shapes::node(1 + 2 * usize::try_from(index)?)?;
        let label = shapes::node(2 + 2 * usize::try_from(index)?)?;
        let expandable = index % 3 == 0;
        let declaration = OutlineRow::new(index % 4 + 1, expandable, expandable && index % 2 == 0)?;
        ops.extend([
            Op::Create {
                id: row,
                kind: Kind::View(Props {
                    view: ViewDeclarations {
                        outline_row: Some(declaration),
                        ..ViewDeclarations::default()
                    }
                    .into(),
                    ..Props::default()
                }),
            },
            Op::Append {
                parent: list,
                child: row,
            },
            Op::Create {
                id: label,
                kind: Kind::View(Props {
                    style: Style {
                        width: points(120.0)?,
                        height: points(12.0)?,
                        ..Style::default()
                    }
                    .into(),
                    ..Props::default()
                }),
            },
            Op::Append {
                parent: row,
                child: label,
            },
        ]);
    }
    ops.push(Op::ListRows(Box::new(ListRowsRequest::new(
        list,
        1,
        count,
        vec![ListRun {
            start: 0,
            count: mounted,
        }]
        .into(),
        vec![ListSplice {
            at: 0,
            remove: 0,
            insert: count,
        }]
        .into(),
    )?)));
    Ok(ops)
}

/// See the module documentation for `--outline-only`.
fn report_outlines() -> Result<()> {
    use tansy_core::{Batch, PROTOCOL_VERSION};
    println!("outline,shape,metric,median_ms,p95_ms,samples");
    let mut native = Headless::new()?;
    let list = shapes::node(0)?;
    native.handle().submit(Batch {
        version: PROTOCOL_VERSION,
        ops: outline_ops(native.root(), list, 10_000, 256)?,
    })?;
    native.apply_next()?;
    native.render_pass();
    // Row 1 is level 2: its label starts after one indent and the marker column.
    let label = native
        .painted_bounds(shapes::node(4)?)
        .ok_or("the level-2 label was not painted")?;
    if (label.x - 36.0).abs() > 1e-3 {
        return Err(format!("level-2 label starts at {}, not after the gutter", label.x).into());
    }
    let mut samples: Vec<_> = (0..120).map(|_| native.render_pass()).skip(20).collect();
    let (median, p95) = quantiles(&mut samples)?;
    println!(
        "outline,windowed_10000,quiet,{median:.6},{p95:.6},{}",
        samples.len()
    );
    let mut samples = Vec::new();
    for step in 0..120 {
        // Down then up, staying inside the mounted rows.
        let delta = if step % 2 == 0 { -40.0 } else { 40.0 };
        let start = Instant::now();
        if !native.scroll_node(list, 0.0, delta) {
            return Err("the outline did not scroll".into());
        }
        native.render_pass();
        if step >= 20 {
            samples.push(start.elapsed());
        }
    }
    let (median, p95) = quantiles(&mut samples)?;
    println!(
        "outline,windowed_10000,scroll,{median:.6},{p95:.6},{}",
        samples.len()
    );
    Ok(())
}

fn report_placement_benchmarks() -> Result<()> {
    if std::env::args().any(|argument| argument == "--popover-only") {
        report_popovers()
    } else if std::env::args().any(|argument| argument == "--outline-only") {
        report_outlines()
    } else if std::env::args().any(|argument| argument == "--sheet-only") {
        report_sheets()
    } else if std::env::args().any(|argument| argument == "--menu-keys-only") {
        report_menu_keys(false, false)
    } else if std::env::args().any(|argument| argument == "--menu-typeahead-only") {
        report_menu_keys(true, false)
    } else if std::env::args().any(|argument| argument == "--menu-typeahead-text-only") {
        report_menu_keys(true, true)
    } else if std::env::args().any(|argument| argument == "--picker-only") {
        report_pickers()
    } else if std::env::args().any(|argument| argument == "--menu-mount-only") {
        report_menu_mount()
    } else if std::env::args().any(|argument| argument == "--menu-open-only") {
        report_menu_open()
    } else {
        report_position()
    }
}

/// Isolates native dispatch from the reveal/layout/paint frame it requests.
fn menu_key_window(text_children: bool) -> Result<Headless> {
    use tansy_core::{
        Batch, Finite, Kind, Layer, Length, NonNegative, Op, PROTOCOL_VERSION, PopoverAlign,
        PopoverAnchor, PopoverInitialFocus, PopoverLayer, PopoverNavigation, PopoverSide, Props,
        Scroll, Style,
    };
    let mut native = Headless::new()?;
    let menu = shapes::node(1_000_000)?;
    let viewport = shapes::node(1_000_001)?;
    let sized = |height| -> Result<Style> {
        Ok(Style {
            width: Some(Length::Points(NonNegative::new(150.0)?)),
            height: Some(Length::Points(NonNegative::new(height)?)),
            shrink: Some(NonNegative::ZERO),
            ..Style::default()
        })
    };
    let mut ops = vec![
        Op::Create {
            id: menu,
            kind: Kind::View(Props {
                focusable: true,
                style: sized(200.0)?.into(),
                view: Layer::Popover(PopoverLayer {
                    anchor: PopoverAnchor::Point([Finite::new(20.0)?; 2]),
                    side: PopoverSide::Bottom,
                    align: PopoverAlign::Start,
                    offset: NonNegative::ZERO,
                    match_width: false,
                    navigation: PopoverNavigation::Menu,
                    initial_focus: PopoverInitialFocus::First,
                })
                .into(),
                ..Props::default()
            }),
        },
        Op::Append {
            parent: native.root(),
            child: menu,
        },
        Op::Create {
            id: viewport,
            kind: Kind::View(Props {
                scroll: Scroll::Vertical,
                style: sized(200.0)?.into(),
                ..Props::default()
            }),
        },
        Op::Append {
            parent: menu,
            child: viewport,
        },
    ];
    for index in 0..1000 {
        let item = shapes::node(1_000_002 + index * 3)?;
        let label = tansy_core::AccessibilityText::new(format!("Item {index}"))?;
        ops.extend([
            Op::Create {
                id: item,
                kind: Kind::View(Props {
                    focusable: true,
                    press: true,
                    accessibility: (!text_children).then(|| {
                        Box::new(tansy_core::Accessibility {
                            label: label.clone(),
                            ..tansy_core::Accessibility::default()
                        })
                    }),
                    style: sized(20.0)?.into(),
                    ..Props::default()
                }),
            },
            Op::Append {
                parent: viewport,
                child: item,
            },
        ]);
        if text_children {
            append_menu_text(&mut ops, item, index)?;
        }
    }
    native.handle().submit(Batch {
        version: PROTOCOL_VERSION,
        ops,
    })?;
    native.apply_next()?;
    Ok(native)
}

/// Mirrors Menu.Item's Text child without a declared accessibility label.
fn append_menu_text(
    ops: &mut Vec<tansy_core::Op>,
    item: tansy_core::NodeId,
    index: usize,
) -> Result<()> {
    use tansy_core::{Kind, Op, Props};
    let text = shapes::node(1_000_003 + index * 3)?;
    let raw = shapes::node(1_000_004 + index * 3)?;
    ops.extend([
        Op::Create {
            id: text,
            kind: Kind::Text(Props::default()),
        },
        Op::Append {
            parent: item,
            child: text,
        },
        Op::Create {
            id: raw,
            kind: Kind::Raw(format!("Item {index}")),
        },
        Op::Append {
            parent: text,
            child: raw,
        },
    ]);
    Ok(())
}

/// Measures one production key dispatch, excluding the subsequent reveal frame.
fn report_menu_keys(type_ahead: bool, text_children: bool) -> Result<()> {
    let mut native = menu_key_window(text_children)?;
    let mut samples = Vec::new();
    for index in 0..1200 {
        let name = if type_ahead {
            "z"
        } else if index % 200 < 100 {
            "down"
        } else {
            "up"
        };
        let elapsed = native.timed_key_down(name, tansy_core::Modifiers::default());
        native.take_events();
        if index >= 200 {
            samples.push(elapsed);
        }
    }
    let (median, p95) = quantiles(&mut samples)?;
    let shape = if text_children {
        "menu_typeahead_text"
    } else if type_ahead {
        "menu_typeahead"
    } else {
        "menu_keys"
    };
    println!("shape,items,metric,median_ms,p95_ms,samples");
    println!(
        "{shape},1000,native_dispatch,{median:.6},{p95:.6},{}",
        samples.len()
    );
    Ok(())
}

/// A hidden 1,000-item menu-navigation popover over a `ScrollView`, last item checked.
fn menu_open_ops(
    root: tansy_core::NodeId,
    initial_focus: tansy_core::PopoverInitialFocus,
    items: usize,
) -> Result<Vec<tansy_core::Op>> {
    use tansy_core::{
        Accessibility, AccessibilityRole, AccessibilityState, Checked, Finite, Kind, Layer, Length,
        NonNegative, Op, PopoverAlign, PopoverAnchor, PopoverLayer, PopoverNavigation, PopoverSide,
        Props, Scroll, Style,
    };
    let sized = |height| -> Result<Style> {
        Ok(Style {
            width: Some(Length::Points(NonNegative::new(150.0)?)),
            height: Some(Length::Points(NonNegative::new(height)?)),
            shrink: Some(NonNegative::ZERO),
            ..Style::default()
        })
    };
    let menu = shapes::node(1_000_000)?;
    let viewport = shapes::node(1_000_001)?;
    let mut ops = vec![
        Op::Create {
            id: menu,
            kind: Kind::View(Props {
                focusable: true,
                hidden: true,
                style: sized(200.0)?.into(),
                view: Layer::Popover(PopoverLayer {
                    anchor: PopoverAnchor::Point([Finite::new(20.0)?; 2]),
                    side: PopoverSide::Bottom,
                    align: PopoverAlign::Start,
                    offset: NonNegative::ZERO,
                    match_width: false,
                    navigation: PopoverNavigation::Menu,
                    initial_focus,
                })
                .into(),
                ..Props::default()
            }),
        },
        Op::Append {
            parent: root,
            child: menu,
        },
        Op::Create {
            id: viewport,
            kind: Kind::View(Props {
                scroll: Scroll::Vertical,
                style: sized(200.0)?.into(),
                ..Props::default()
            }),
        },
        Op::Append {
            parent: menu,
            child: viewport,
        },
    ];
    for index in 0..items {
        let item = shapes::node(1_000_002 + index)?;
        let declared = Accessibility {
            role: Some(AccessibilityRole::MenuItemRadio),
            state: AccessibilityState {
                checked: Some(if index + 1 == items {
                    Checked::True
                } else {
                    Checked::False
                }),
                ..AccessibilityState::default()
            },
            ..Accessibility::default()
        };
        ops.extend([
            Op::Create {
                id: item,
                kind: Kind::View(Props {
                    focusable: true,
                    press: true,
                    accessibility: Some(Box::new(declared)),
                    style: sized(20.0)?.into(),
                    ..Props::default()
                }),
            },
            Op::Append {
                parent: viewport,
                child: item,
            },
        ]);
    }
    Ok(ops)
}

/// Keyboard opens of a 1,000-item menu in a `ScrollView` whose last item is checked.
/// `open` times the commit that unhides the menu, which runs the initial-focus step,
/// and the one frame Headless draws for it, which reveals the target. The `first` rows
/// open the same menu with the default initial focus, so the difference between the
/// two `open` rows bounds the cost of the checked scan.
fn report_menu_open() -> Result<()> {
    use tansy_core::{
        Batch, Modifiers, Op, PROTOCOL_VERSION, Patch, PopoverInitialFocus, PropsPatch,
    };
    const ITEMS: usize = 1000;
    let hide = |node, hidden| Batch {
        version: PROTOCOL_VERSION,
        ops: vec![Op::Patch {
            id: node,
            props: PropsPatch {
                hidden: Patch::Set(hidden),
                ..PropsPatch::default()
            },
        }],
    };
    let menu = shapes::node(1_000_000)?;
    let first_item = shapes::node(1_000_002)?.get();
    println!("menu_open,items,initial_focus,metric,median_ms,p95_ms,samples");
    for (initial_focus, name) in [
        (PopoverInitialFocus::Checked, "checked_last"),
        (PopoverInitialFocus::First, "first"),
    ] {
        let mut native = Headless::new()?;
        let ops = menu_open_ops(native.root(), initial_focus, ITEMS)?;
        native.handle().submit(Batch {
            version: PROTOCOL_VERSION,
            ops,
        })?;
        native.apply_next()?;
        // Any key-down records keyboard modality; nothing presses the pointer later.
        native.key("shift", Modifiers::default(), true, false);
        native.key("shift", Modifiers::default(), false, false);
        let mut samples = Vec::new();
        let mut focused = None;
        for index in 0..220 {
            native.handle().submit(hide(menu, false))?;
            let start = Instant::now();
            native.apply_next()?;
            let opened = start.elapsed();
            if index == 0 {
                focused = native.take_events().iter().find_map(|event| {
                    (event.kind == tansy_core::EventKind::Focus)
                        .then(|| event.node.get() - first_item)
                });
            }
            native.take_events();
            native.handle().submit(hide(menu, true))?;
            native.apply_next()?;
            native.take_events();
            if index >= 20 {
                samples.push(opened);
            }
        }
        let (median, p95) = quantiles(&mut samples)?;
        println!(
            "menu_open,{ITEMS},{name},open,{median:.6},{p95:.6},{}",
            samples.len()
        );
        // The open's focus target, as an item index, so a run shows which rule applied.
        let focused = focused.ok_or("the open focused nothing")?;
        println!("menu_open,{ITEMS},{name},focused_item,{focused},{focused},1");
    }
    Ok(())
}

fn placement_benchmark_requested() -> bool {
    std::env::args().any(|argument| {
        matches!(
            argument.as_str(),
            "--position-only"
                | "--popover-only"
                | "--outline-only"
                | "--sheet-only"
                | "--menu-keys-only"
                | "--menu-typeahead-only"
                | "--menu-typeahead-text-only"
                | "--menu-open-only"
                | "--menu-mount-only"
                | "--picker-only"
        )
    })
}

/// Fresh creates, one atomic batch and exactly one first frame, rather than an unhide.
fn report_menu_mount() -> Result<()> {
    use tansy_core::{Batch, Kind, Op, PROTOCOL_VERSION, PopoverInitialFocus, Props};
    const ITEMS: usize = 20;
    let menu = shapes::node(1_000_000)?;
    let mut samples = Vec::new();
    for sample in 0..220 {
        let mut native = Headless::new()?;
        let mut ops = menu_open_ops(native.root(), PopoverInitialFocus::First, ITEMS)?;
        for operation in &mut ops {
            if let Op::Create {
                id,
                kind: Kind::View(props),
            } = operation
                && *id == menu
            {
                props.hidden = false;
            }
        }
        // Disjoint IDs from the shared row builder; text shaping is part of mount.
        for index in 0..ITEMS {
            let item = shapes::node(1_000_002 + index)?;
            let text = shapes::node(2_000_000 + index * 2)?;
            let raw = shapes::node(2_000_001 + index * 2)?;
            ops.extend([
                Op::Create {
                    id: text,
                    kind: Kind::Text(Props::default()),
                },
                Op::Append {
                    parent: item,
                    child: text,
                },
                Op::Create {
                    id: raw,
                    kind: Kind::Raw(format!("Command {index:02}")),
                },
                Op::Append {
                    parent: text,
                    child: raw,
                },
            ]);
        }
        native.handle().submit(Batch {
            version: PROTOCOL_VERSION,
            ops,
        })?;
        let before = native.frames();
        let start = Instant::now();
        native.apply_next()?;
        let elapsed = start.elapsed();
        if native.frames() != before + 1 || native.painted_bounds(menu).is_none() {
            return Err("menu mount must paint exactly one frame with a placed menu".into());
        }
        if sample >= 20 {
            samples.push(elapsed);
        }
    }
    let (median, p95) = quantiles(&mut samples)?;
    println!("menu_mount,items,metric,median_ms,p95_ms,samples");
    println!(
        "menu_mount,{ITEMS},apply_first_frame,{median:.6},{p95:.6},{}",
        samples.len()
    );
    Ok(())
}

/// Native costs of Picker-shaped controls, alternating paired controls in one binary.
fn report_pickers() -> Result<()> {
    use tansy_core::{Batch, PROTOCOL_VERSION};
    println!("picker,round,shape,metric,median_ms,p95_ms,samples");
    for round in 0..5 {
        let mut order = [
            PickerShape::Buttons,
            PickerShape::SameContent,
            PickerShape::Closed,
        ];
        // Each round starts with a different shape, so no shape always runs first.
        order.rotate_left(round % 3);
        for shape in order {
            let mut native = Headless::new()?;
            native.handle().submit(picker_form(native.root(), shape)?)?;
            native.apply_next()?;
            let mut frames = Vec::new();
            let mut snapshots = Vec::new();
            let mut harness = shapes::AccessibilityHarness::new()?;
            harness.apply(picker_form(tansy_core::NodeId::new(0)?, shape)?)?;
            for sample in 0..220 {
                let frame = native.render_pass();
                harness.apply(shapes::relabel(
                    shapes::node(103)?,
                    if sample % 2 == 0 { "Medium" } else { "Medium " },
                ))?;
                let snapshot = harness.publish(true);
                if snapshot.builds != 1 {
                    return Err("Picker snapshot sample must rebuild".into());
                }
                if sample >= 20 {
                    frames.push(frame);
                    snapshots.push(snapshot.build + snapshot.emit);
                }
            }
            let name = match shape {
                PickerShape::Buttons => "buttons50",
                PickerShape::SameContent => "buttons50_same_content",
                PickerShape::Closed => "closed50",
            };
            for (metric, samples) in [("quiet", &mut frames), ("snapshot", &mut snapshots)] {
                let (median, p95) = quantiles(samples)?;
                println!(
                    "picker,{round},{name},{metric},{median:.6},{p95:.6},{}",
                    samples.len()
                );
            }
        }
        for items in [20, 250, 1_000] {
            let mut samples = Vec::new();
            for sample in 0..40 {
                let mut native = Headless::new()?;
                let ops = picker_mount_ops(native.root(), items)?;
                native.handle().submit(Batch {
                    version: PROTOCOL_VERSION,
                    ops,
                })?;
                let before = native.frames();
                let start = Instant::now();
                native.apply_next()?;
                let elapsed = start.elapsed();
                if native.frames() != before + 1
                    || native.painted_bounds(shapes::node(1_000_000)?).is_none()
                {
                    return Err("Picker mount must draw exactly one placed frame".into());
                }
                if sample >= 8 {
                    samples.push(elapsed);
                }
            }
            let (median, p95) = quantiles(&mut samples)?;
            println!(
                "picker,{round},open{items},apply_first_frame,{median:.6},{p95:.6},{}",
                samples.len()
            );
        }
    }
    Ok(())
}

/// The controls `report_pickers` compares, fifty at a time.
#[derive(Clone, Copy)]
enum PickerShape {
    /// A button whose only content is its label Text.
    Buttons,
    /// A button with exactly the closed Picker's nodes: the hidden content View, the
    /// label Text and the chevron Text. Only the role and the value differ.
    SameContent,
    /// A closed Picker: a combobox with a value over the same hidden content.
    Closed,
}

/// Fifty visible controls: Picker hides value/chevron content from accessibility.
// Keep the paired controls in one linear op script so their topology is reviewable.
#[allow(clippy::too_many_lines)]
fn picker_form(root: tansy_core::NodeId, shape: PickerShape) -> Result<tansy_core::Batch> {
    use tansy_core::{
        Accessibility, AccessibilityRole, AccessibilityValue, Batch, Kind, Length, NonNegative, Op,
        PROTOCOL_VERSION, Props, Style,
    };
    let picker = matches!(shape, PickerShape::Closed);
    let content_nodes = !matches!(shape, PickerShape::Buttons);
    let mut ops = Vec::new();
    for index in 0..50 {
        let trigger = shapes::node(100 + index * 10)?;
        let content = shapes::node(101 + index * 10)?;
        let label = shapes::node(102 + index * 10)?;
        let raw = shapes::node(103 + index * 10)?;
        let declared = Accessibility {
            role: Some(if picker {
                AccessibilityRole::ComboBox
            } else {
                AccessibilityRole::Button
            }),
            label: tansy_core::AccessibilityText::new(format!("Control {index}"))?,
            value: if picker {
                Some(AccessibilityValue::text(
                    tansy_core::AccessibilityText::new("Medium".into())?
                        .ok_or("nonempty value must be retained")?,
                ))
            } else {
                None
            },
            ..Accessibility::default()
        };
        ops.extend([
            Op::Create {
                id: trigger,
                kind: Kind::View(Props {
                    focusable: true,
                    press: true,
                    style: Style {
                        height: Some(Length::Points(NonNegative::new(24.0)?)),
                        width: Some(Length::Points(NonNegative::new(120.0)?)),
                        position: Some(tansy_core::Position::Absolute),
                        inset: Some(
                            [
                                tansy_core::SignedLength::Points(tansy_core::Finite::new(
                                    f64::from(u32::try_from(index / 5)?) * 32.0,
                                )?),
                                tansy_core::SignedLength::Auto,
                                tansy_core::SignedLength::Auto,
                                tansy_core::SignedLength::Points(tansy_core::Finite::new(
                                    f64::from(u32::try_from(index % 5)?) * 125.0,
                                )?),
                            ]
                            .into(),
                        ),
                        shrink: Some(NonNegative::ZERO),
                        ..Style::default()
                    }
                    .into(),
                    accessibility: Some(Box::new(declared)),
                    ..Props::default()
                }),
            },
            Op::Append {
                parent: root,
                child: trigger,
            },
        ]);
        let parent = if content_nodes {
            ops.extend([
                Op::Create {
                    id: content,
                    kind: Kind::View(Props {
                        accessibility: Some(Box::new(Accessibility {
                            hidden: true,
                            ..Accessibility::default()
                        })),
                        ..Props::default()
                    }),
                },
                Op::Append {
                    parent: trigger,
                    child: content,
                },
            ]);
            content
        } else {
            trigger
        };
        ops.extend([
            Op::Create {
                id: label,
                kind: Kind::Text(Props::default()),
            },
            Op::Append {
                parent,
                child: label,
            },
            Op::Create {
                id: raw,
                kind: Kind::Raw("Medium".into()),
            },
            Op::Append {
                parent: label,
                child: raw,
            },
        ]);
        if content_nodes {
            let chevron = shapes::node(104 + index * 10)?;
            let glyph = shapes::node(105 + index * 10)?;
            ops.extend([
                Op::Create {
                    id: chevron,
                    kind: Kind::Text(Props::default()),
                },
                Op::Append {
                    parent,
                    child: chevron,
                },
                Op::Create {
                    id: glyph,
                    kind: Kind::Raw("⌄".into()),
                },
                Op::Append {
                    parent: chevron,
                    child: glyph,
                },
            ]);
        }
    }
    Ok(Batch {
        version: PROTOCOL_VERSION,
        ops,
    })
}

/// Uses a disjoint ID range from the contiguous rows in `menu_open_ops`.
fn append_picker_text(
    ops: &mut Vec<tansy_core::Op>,
    item: tansy_core::NodeId,
    index: usize,
) -> Result<()> {
    use tansy_core::{Kind, Op, Props};
    let text = shapes::node(2_000_000 + index * 2)?;
    let raw = shapes::node(2_000_001 + index * 2)?;
    ops.extend([
        Op::Create {
            id: text,
            kind: Kind::Text(Props::default()),
        },
        Op::Append {
            parent: item,
            child: text,
        },
        Op::Create {
            id: raw,
            kind: Kind::Raw(format!("Choice {index}")),
        },
        Op::Append {
            parent: text,
            child: raw,
        },
    ]);
    Ok(())
}

/// Adds the `ScrollView` content wrapper, mark column and title nodes of Picker items.
fn picker_mount_ops(root: tansy_core::NodeId, items: usize) -> Result<Vec<tansy_core::Op>> {
    use tansy_core::{
        Accessibility, Direction, Kind, Length, NonNegative, Op, PopoverInitialFocus, Props, Style,
    };
    let viewport = shapes::node(1_000_001)?;
    let content = shapes::node(4_000_000)?;
    let mut ops = vec![Op::Create {
        id: content,
        kind: Kind::View(Props {
            style: Style {
                shrink: Some(NonNegative::ZERO),
                ..Style::default()
            }
            .into(),
            ..Props::default()
        }),
    }];
    for mut operation in menu_open_ops(root, PopoverInitialFocus::Checked, items)? {
        match &mut operation {
            Op::Create {
                id,
                kind: Kind::View(props),
            } => {
                props.hidden = false;
                if *id != viewport && props.layer.is_none() {
                    props.style = Style {
                        direction: Some(Direction::Row),
                        width: Some(Length::Points(NonNegative::new(150.0)?)),
                        height: Some(Length::Points(NonNegative::new(20.0)?)),
                        shrink: Some(NonNegative::ZERO),
                        ..Style::default()
                    }
                    .into();
                }
            }
            Op::Append { parent, .. } if *parent == viewport => *parent = content,
            _ => {}
        }
        ops.push(operation);
    }
    ops.push(Op::Append {
        parent: viewport,
        child: content,
    });
    for index in 0..items {
        let item = shapes::node(1_000_002 + index)?;
        let mark = shapes::node(3_000_000 + index * 3)?;
        ops.extend([
            Op::Create {
                id: mark,
                kind: Kind::View(Props {
                    accessibility: Some(Box::new(Accessibility {
                        hidden: true,
                        ..Accessibility::default()
                    })),
                    style: Style {
                        width: Some(Length::Points(NonNegative::new(20.0)?)),
                        ..Style::default()
                    }
                    .into(),
                    ..Props::default()
                }),
            },
            Op::Append {
                parent: item,
                child: mark,
            },
        ]);
        if index + 1 == items {
            let text = shapes::node(3_000_001 + index * 3)?;
            let raw = shapes::node(3_000_002 + index * 3)?;
            ops.extend([
                Op::Create {
                    id: text,
                    kind: Kind::Text(Props::default()),
                },
                Op::Append {
                    parent: mark,
                    child: text,
                },
                Op::Create {
                    id: raw,
                    kind: Kind::Raw("✓".into()),
                },
                Op::Append {
                    parent: text,
                    child: raw,
                },
            ]);
        }
        append_picker_text(&mut ops, item, index)?;
    }
    // Create IDs must increase across the batch; appends keep their sibling order.
    ops.sort_by_key(|operation| match operation {
        Op::Create { id, .. } => (0, id.get()),
        _ => (1, 0),
    });
    Ok(ops)
}

/// `scroll_list` jumps per window of each `--list-scroll-only` index shape.
const SCROLL_JUMPS: usize = 48;

/// Commits of `list_scroll_end_append`, each one appended row plus `end`.
const END_APPENDS: usize = 1_000;

/// Commits of `list_scroll_end_append` discarded as warm-up.
const END_WARMUP: usize = 20;

/// Rows of `list_scroll_end_append`'s mounted measured list before the appends.
const END_ROWS: usize = 5_000;

/// Rows of `list_scroll_mounted`'s mounted fixed list.
const MOUNTED_SCROLL_ROWS: usize = 20_000;

/// Section markers of `list_scroll_index_sticky`, spread evenly over the rows.
const SCROLL_HEADERS: u32 = 10_000;

/// Continuation frames a measured hold may draw after its target mounts: 512
/// admissions at 32 measurements per frame, each row measured once (SCROLL-DESIGN §4.5).
const HOLD_SETTLE_FRAMES: usize = 16;

/// Intrinsic row computations one surface frame may make.
const FRAME_MEASUREMENTS: u64 = 32;

/// Placement evaluations one sticky alignment may make (SCROLL-DESIGN §4.4).
const STICKY_PLACEMENTS: usize = 3;

/// Alignments the index shapes cycle through.
const SCROLL_POSITIONS: [f64; 3] = [0.0, 0.5, 1.0];

/// The two alignments of `list_scroll_index_sticky`.
const STICKY_POSITIONS: [f64; 2] = [0.0, 0.5];

/// Logical row of index jump `jump` over `rows` rows: golden-ratio steps, as in
/// `windowed_jump`, kept 1% from both ends so no alignment clamps.
fn jump_row(rows: u32, jump: usize) -> Result<u32> {
    let margin = rows / 100;
    let span = f64::from(rows - 2 * margin - 1);
    let fraction = (f64::from(u32::try_from(jump)?) * 0.618_033_988_75).fract();
    // The product is in [0, span) with span below 2^24, so it fits u32 exactly.
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a non-negative value below 2^24"
    )]
    Ok(margin + (fraction * span) as u32)
}

/// Alignment of jump `jump`, cycling through `positions`.
fn jump_position(positions: &[f64], jump: usize) -> Result<f64> {
    Ok(*positions
        .get(jump % positions.len())
        .ok_or("no alignment")?)
}

/// One commit: `ops`, then one `scroll_list` request for `list`.
fn scroll_batch(
    list: tansy_core::NodeId,
    target: tansy_core::ScrollTarget,
    mut ops: Vec<tansy_core::Op>,
) -> tansy_core::Batch {
    ops.push(tansy_core::Op::ScrollList(tansy_core::ListScroll {
        id: list,
        target,
    }));
    tansy_core::Batch {
        version: tansy_core::PROTOCOL_VERSION,
        ops,
    }
}

fn index_target(row: u32, position: f64) -> Result<tansy_core::ScrollTarget> {
    Ok(tansy_core::ScrollTarget::Index(
        tansy_core::IndexTarget::new(row, position, 0.0)?,
    ))
}

/// Counters of one `--list-scroll-only` shape: per-solve and per-intent maxima, each
/// checked against its bound as it is recorded.
#[derive(Default)]
struct ScrollCounters {
    intents: usize,
    /// Destinations solved for one intent: its placement plus hold re-solves.
    max_solves: usize,
    max_tree_visits: usize,
    /// The largest tree-visit bound any intent was checked against.
    tree_bound: usize,
    max_prefix_walks: usize,
    max_placements: usize,
    /// Intrinsic row computations from an intent's frame until it settled.
    max_measured: u64,
    /// Continuation frames from an intent's frame until nothing was requested.
    max_settle_frames: usize,
    /// `list_range` posts in an intent's own frame.
    max_scroll_posts: usize,
    /// `list_range` posts from an intent's frame until it settled.
    max_intent_posts: usize,
    chunks: usize,
    capacity: usize,
}

/// One intent's work, observed from its frame until it settled.
struct IntentWork {
    work: tansy_gpui::headless::ScrollWork,
    measured: u64,
    settle_frames: usize,
    scroll_posts: usize,
    intent_posts: usize,
    frames: usize,
}

#[derive(Clone, Copy)]
struct ScrollBounds {
    tree_visits: usize,
    prefix_walks: usize,
    solves: usize,
}

impl ScrollCounters {
    /// Records one intent and fails if any counter exceeds its bound: `tree_bound`
    /// tree visits and `prefix_bound` prefix walks per solve, `solve_bound` solves,
    /// `STICKY_PLACEMENTS` placements per solve, `FRAME_MEASUREMENTS` computations per
    /// drawn frame, `HOLD_SETTLE_FRAMES` continuation frames, one `list_range` post in
    /// the intent's frame (`scroll_posts`, zero for a mounted list) and at most one
    /// per drawn frame afterwards.
    fn record(
        &mut self,
        shape: &str,
        intent: &IntentWork,
        bounds: ScrollBounds,
        scroll_posts: usize,
    ) -> Result<()> {
        let ScrollBounds {
            tree_visits: tree_bound,
            prefix_walks: prefix_bound,
            solves: solve_bound,
        } = bounds;
        let work = intent.work;
        let exceeded = [
            (work.solves == 0 || work.solves > solve_bound, "solves"),
            (work.tree_visits > tree_bound, "tree visits"),
            (work.prefix_walks > prefix_bound, "prefix walks"),
            (work.placements > STICKY_PLACEMENTS, "placement evaluations"),
            (
                intent.measured > FRAME_MEASUREMENTS * u64::try_from(intent.frames)?,
                "rows measured",
            ),
            (
                intent.settle_frames > HOLD_SETTLE_FRAMES,
                "continuation frames",
            ),
            (intent.scroll_posts != scroll_posts, "posts in the frame"),
            (intent.intent_posts > intent.frames, "list_range posts"),
        ];
        if let Some((_, counter)) = exceeded.iter().find(|(failed, _)| *failed) {
            return Err(format!(
                "{shape}: {counter} exceed the bound: {work:?}, measured {}, {} continuation frames, {} posts in the frame, {} posts over {} frames, tree bound {tree_bound}",
                intent.measured,
                intent.settle_frames,
                intent.scroll_posts,
                intent.intent_posts,
                intent.frames
            )
            .into());
        }
        self.intents += 1;
        self.max_solves = self.max_solves.max(work.solves);
        self.max_tree_visits = self.max_tree_visits.max(work.tree_visits);
        self.tree_bound = self.tree_bound.max(tree_bound);
        self.max_prefix_walks = self.max_prefix_walks.max(work.prefix_walks);
        self.max_placements = self.max_placements.max(work.placements);
        self.max_measured = self.max_measured.max(intent.measured);
        self.max_settle_frames = self.max_settle_frames.max(intent.settle_frames);
        self.max_scroll_posts = self.max_scroll_posts.max(intent.scroll_posts);
        self.max_intent_posts = self.max_intent_posts.max(intent.intent_posts);
        Ok(())
    }

    fn print(&self, rows: usize, shape: &str) {
        println!(
            "scounters,{rows},{shape},{},{},{},{},{},{},{},{},{},{},{},{}",
            self.intents,
            self.max_solves,
            self.max_tree_visits,
            self.tree_bound,
            self.max_prefix_walks,
            self.max_placements,
            self.max_measured,
            self.max_settle_frames,
            self.max_scroll_posts,
            self.max_intent_posts,
            self.chunks,
            self.capacity
        );
    }
}

/// `ceil(log2 value)`, zero for zero and one.
fn ceil_log2(value: usize) -> usize {
    value.next_power_of_two().trailing_zeros() as usize
}

/// How a windowed `scroll_list` shape builds its list and aligns its targets.
#[derive(Clone, Copy)]
struct ScrollShape {
    measured: bool,
    sticky: bool,
    positions: &'static [f64],
}

/// One settled window holding one windowed list of `rows` rows, with `SCROLL_HEADERS`
/// section headers declared when the shape is sticky.
fn scroll_bench(rows: u32, shape: ScrollShape) -> Result<WindowedBench> {
    let mut window = Headless::new()?;
    let mut lists =
        shapes::windowed_lists(rows, 1, window.root(), 0, windowed_extent(shape.measured))?;
    if shape.sticky {
        let step = usize::try_from((rows / SCROLL_HEADERS).max(1))?;
        let headers: Vec<u32> = (0..rows).step_by(step).collect();
        let config = StickyShape {
            rows,
            measured: shape.measured,
            horizontal: false,
            variant: "scroll",
            scale: 1,
        }
        .config(true, &headers)?;
        let list = lists.first_mut().ok_or("missing scripted list")?;
        for op in &mut list.batch.ops {
            if let tansy_core::Op::Create {
                kind: tansy_core::Kind::View(props),
                ..
            } = op
            {
                props.list = Some(Box::new(config.clone()));
            }
        }
    }
    for list in &lists {
        window.handle().submit(list.batch.clone())?;
        scroll_frame(&mut window)?;
    }
    let mut bench = WindowedBench {
        window,
        lists,
        keep: false,
    };
    scroll_settle(&mut bench, &mut WindowedMetrics::default())?;
    Ok(bench)
}

/// `list_range` events for `list` among `events`.
fn range_posts(events: &[tansy_core::Event], list: tansy_core::NodeId) -> usize {
    events
        .iter()
        .filter(|event| {
            event.node == list && matches!(event.kind, tansy_core::EventKind::ListRange(_))
        })
        .count()
}

/// The painted bounds of logical `row`, which the responder must have mounted.
fn mounted_row_bounds(
    bench: &mut WindowedBench,
    row: u32,
) -> Result<tansy_gpui::headless::PaintedBounds> {
    let responder = &bench.list(0)?.responder;
    let first = responder.first_mounted().ok_or("nothing mounted")?;
    let id = responder
        .mounted()
        .nth(usize::try_from(
            row.checked_sub(first).ok_or("target row is not mounted")?,
        )?)
        .ok_or("target row is not mounted")?;
    Ok(bench
        .window
        .painted_bounds(id)
        .ok_or("target row is not painted")?)
}

/// Checks that logical `row` landed where `position` aligns it: exactly by offset in a
/// fixed list, by its painted top in a measured one (within half a pixel (paint snaps to the scale-1 grid)), and
/// inside the viewport in a sticky one, whose headers move the alignment.
fn check_landing(
    bench: &mut WindowedBench,
    shape: ScrollShape,
    row: u32,
    position: f64,
    viewport: f64,
) -> Result<()> {
    let list = bench.list(0)?.list;
    let top = f64::from(
        bench
            .window
            .painted_bounds(list)
            .ok_or("list not painted")?
            .y,
    );
    let bounds = mounted_row_bounds(bench, row)?;
    let extent = if shape.measured {
        shapes::varied_extent(usize::try_from(row)?)
    } else {
        WINDOWED_EXTENT
    };
    let painted = f64::from(bounds.y) - top;
    if shape.sticky {
        if painted < -0.01 || painted + extent > viewport + 0.01 {
            return Err(format!("sticky row {row} at {painted} is outside the viewport").into());
        }
        return Ok(());
    }
    let expected = position * (viewport - extent);
    if !shape.measured {
        let offset = bench.offset(0)?;
        let exact = f64::from(row) * WINDOWED_EXTENT - expected;
        // Fixed-list arithmetic promises exact logical offsets.
        #[allow(clippy::float_cmp)]
        if offset != exact {
            return Err(format!("row {row} at {position}: offset {offset}, not {exact}").into());
        }
    }
    // Painted coordinates snap to physical pixels; logical fixed offsets above
    // remain exact even when the expected centred coordinate is fractional.
    if (painted - expected).abs() > 0.51 {
        return Err(format!("row {row} at {position} painted at {painted}, not {expected}").into());
    }
    Ok(())
}

/// `list_scroll_index_fixed`, `list_scroll_index` and `list_scroll_index_sticky`:
/// golden-ratio `scroll_list` index jumps, each its own commit. `scroll_frame` is the
/// commit's frame; its one `list_range` is answered as JS would, and the answer's
/// `mount_frame` and the continuation frames until nothing is requested are the
/// settle (`settle_frames` counts the latter).
fn scroll_index(rows: u32, shape: ScrollShape) -> Result<(WindowedMetrics, ScrollCounters)> {
    let name = if shape.sticky {
        "list_scroll_index_sticky"
    } else if shape.measured {
        "list_scroll_index"
    } else {
        "list_scroll_index_fixed"
    };
    let mut metrics = WindowedMetrics::default();
    let mut counters = ScrollCounters::default();
    for sample in 0..WINDOWED_WINDOWS {
        let mut bench = scroll_bench(rows, shape)?;
        bench.keep = sample > 0;
        let list = bench.list(0)?.list;
        let viewport = f64::from(
            bench
                .window
                .painted_bounds(list)
                .ok_or("list not painted")?
                .height,
        );
        for jump in 1..=SCROLL_JUMPS {
            let row = jump_row(rows, jump)?;
            let position = jump_position(shape.positions, jump)?;
            bench.window.handle().submit(scroll_batch(
                list,
                index_target(row, position)?,
                Vec::new(),
            ))?;
            let _ = bench.window.take_scroll_work();
            let computed = bench
                .window
                .list_window(list)
                .ok_or("no list window")?
                .computations;
            let scroll = scroll_frame(&mut bench.window)?;
            bench.record(&mut metrics, "scroll_frame", scroll);
            let scroll_state = bench.window.list_scroll_state(list);
            if scroll_state.waiting || scroll_state.holding != shape.measured {
                return Err(format!("{name}: after the request's frame {scroll_state:?}").into());
            }
            let events = bench.window.take_events();
            let scroll_posts = range_posts(&events, list);
            let posts_before = bench.list(0)?.responder.stats().posts;
            bench
                .lists
                .first_mut()
                .ok_or("missing scripted list")?
                .responder
                .observe(&events);
            let answers_before = bench.list(0)?.responder.stats().answers;
            let settle_frames = scroll_settle(&mut bench, &mut metrics)?;
            let stats = bench.list(0)?.responder.stats();
            let work = bench.window.take_scroll_work();
            if bench.window.list_scroll_state(list).holding {
                return Err(format!("{name}: the hold outlived the settle").into());
            }
            check_landing(&mut bench, shape, row, position, viewport)?;
            let window = bench.window.list_window(list).ok_or("no list window")?;
            let chunks = bench
                .window
                .logical_chunks(list)
                .ok_or("not a windowed list")?;
            {
                // A fixed list without hidden rows is one Uniform chunk, so two
                // descents (rank, row info) plus slack: 2 * ceil(log2 C) + 4. A
                // measured list adds the extent query's descent: each of three
                // descents visits one node per level of the capacity-leaf tree.
                // Include count/root reads: the one-chunk fixed solve reads five
                // nodes, exceeding §6.2's estimated four by one. Use allocated
                // capacity because the summary tree reserves empty leaves.
                let tree_bound = if shape.sticky {
                    // One marker extent query plus up to three placements, each
                    // with at most six logical queries (leading/header/successor).
                    2 * ceil_log2(chunks.capacity)
                        + 5
                        + (1 + STICKY_PLACEMENTS * 6) * (ceil_log2(chunks.capacity) + 2)
                } else if shape.measured {
                    3 * ceil_log2(chunks.capacity) + 5
                } else {
                    2 * ceil_log2(chunks.capacity) + 5
                };
                let intent = IntentWork {
                    work,
                    measured: window.computations - computed,
                    settle_frames,
                    scroll_posts,
                    intent_posts: stats.posts - posts_before,
                    frames: 1 + settle_frames + (stats.answers - answers_before),
                };
                // A fixed list solves once; a measured hold re-solves after each
                // measurement pass, at most once per phase of a drawn frame.
                let solve_bound = if shape.measured { 8 * intent.frames } else { 1 };
                // Sticky placements walk no mounted index: windowed lists query
                // logical rows only.
                counters.record(
                    name,
                    &intent,
                    ScrollBounds {
                        tree_visits: tree_bound,
                        prefix_walks: 0,
                        solves: solve_bound,
                    },
                    1,
                )?;
                if !shape.sticky {
                    counters.chunks = counters.chunks.max(chunks.chunks);
                    counters.capacity = counters.capacity.max(chunks.capacity);
                }
            }
        }
        bench.finish(&mut metrics);
    }
    Ok((metrics, counters))
}

/// A lean mounted list's commits, its extent switched to `extent` in the creating op.
fn mounted_scroll_list(
    rows: usize,
    root: tansy_core::NodeId,
    extent: shapes::RowExtent,
    list_extent: tansy_core::ListExtent,
) -> Result<shapes::ScrollList> {
    let mut built = shapes::lean_list(rows, root, 0, &shapes::LeanRows::new(extent))?;
    let viewport = built.viewport;
    for batch in &mut built.batches {
        for op in &mut batch.ops {
            if let tansy_core::Op::Create {
                id,
                kind: tansy_core::Kind::View(props),
            } = op
                && *id == viewport
                && let Some(config) = props.list.as_mut()
            {
                config.extent = list_extent;
            }
        }
    }
    Ok(built)
}

/// Draws requested frames until none is requested; returns how many it drew.
fn drain_scroll_frames(window: &mut Headless) -> Result<usize> {
    let mut frames = 0;
    while window.next_frame() > 0 {
        scroll_frame_gate(window)?;
        frames += 1;
        if frames > HOLD_SETTLE_FRAMES {
            return Err("the list kept requesting frames (livelock)".into());
        }
    }
    Ok(frames)
}

fn mount_scroll_list(window: &mut Headless, built: &shapes::ScrollList) -> Result<f64> {
    for batch in &built.batches {
        window.handle().submit(batch.clone())?;
        window.apply_next()?;
    }
    drain_scroll_frames(window)?;
    let _ = window.take_events();
    Ok(f64::from(
        window
            .painted_bounds(built.viewport)
            .ok_or("list not painted")?
            .height,
    ))
}

/// `list_scroll_end_append`: a mounted measured list of 5,000 rows gets 1,000
/// commits, each one appended row plus `end`. `commit_frame` is the commit's frame;
/// `commit_total` adds its measurement continuation frames.
fn scroll_end_append() -> Result<(WindowedMetrics, ScrollCounters)> {
    let mut metrics = WindowedMetrics::default();
    let mut counters = ScrollCounters::default();
    let mut window = Headless::new()?;
    let built = mounted_scroll_list(
        END_ROWS,
        window.root(),
        shapes::varied_extent,
        tansy_core::ListExtent::Estimated(tansy_core::EstimatedItemExtent::new(WINDOWED_EXTENT)?),
    )?;
    let list = built.viewport;
    mount_scroll_list(&mut window, &built)?;
    let bottom = {
        let bounds = window.painted_bounds(list).ok_or("list not painted")?;
        bounds.y + bounds.height
    };
    for commit in 0..END_APPENDS {
        let index = END_ROWS + commit;
        let id = shapes::node(1 + index)?;
        let row = tansy_core::Op::Create {
            id,
            kind: tansy_core::Kind::View(tansy_core::Props {
                style: tansy_core::Style {
                    height: Some(tansy_core::Length::Points(tansy_core::NonNegative::new(
                        shapes::varied_extent(index),
                    )?)),
                    background: Some(tansy_core::Color::from([240, 242, 246, 255])),
                    ..tansy_core::Style::default()
                }
                .into(),
                ..tansy_core::Props::default()
            }),
        };
        let append = tansy_core::Op::Append {
            parent: list,
            child: id,
        };
        window.handle().submit(scroll_batch(
            list,
            tansy_core::ScrollTarget::End,
            vec![row, append],
        ))?;
        let _ = window.take_scroll_work();
        let computed = window
            .list_window(list)
            .ok_or("no list window")?
            .computations;
        let start = Instant::now();
        let first = scroll_frame(&mut window)?;
        let settle_frames = drain_scroll_frames(&mut window)?;
        let total = start.elapsed();
        let work = window.take_scroll_work();
        if window.list_scroll_state(list).holding {
            return Err("list_scroll_end_append: the hold outlived the settle".into());
        }
        let appended = window
            .painted_bounds(id)
            .ok_or("appended row not painted")?;
        if (appended.y + appended.height - bottom).abs() > 0.01 {
            return Err(format!(
                "commit {commit}: appended row ends at {}, list at {bottom}",
                appended.y + appended.height
            )
            .into());
        }
        let events = window.take_events();
        let computations = window
            .list_window(list)
            .ok_or("no list window")?
            .computations;
        {
            if commit >= END_WARMUP {
                metrics.push("commit_frame", first);
                metrics.push("commit_total", total);
            }
            let intent = IntentWork {
                work,
                measured: computations - computed,
                settle_frames,
                scroll_posts: range_posts(&events, list),
                intent_posts: range_posts(&events, list),
                frames: 1 + settle_frames,
            };
            // `end` reads only the content length: no descent and no prefix walk.
            counters.record(
                "list_scroll_end_append",
                &intent,
                ScrollBounds {
                    tree_visits: 0,
                    prefix_walks: 0,
                    solves: 8 * intent.frames,
                },
                0,
            )?;
        }
    }
    Ok((metrics, counters))
}

/// `list_scroll_mounted`: golden-ratio index jumps over a 20,000-row mounted fixed
/// list. Each solve is one `logical_node` lookup plus one prefix walk, whatever the
/// sibling count, and the offset is exact.
fn scroll_mounted() -> Result<(WindowedMetrics, ScrollCounters)> {
    let mut metrics = WindowedMetrics::default();
    let mut counters = ScrollCounters::default();
    let rows = u32::try_from(MOUNTED_SCROLL_ROWS)?;
    for sample in 0..WINDOWED_WINDOWS {
        let mut window = Headless::new()?;
        let built = mounted_scroll_list(
            MOUNTED_SCROLL_ROWS,
            window.root(),
            shapes::uniform_extent,
            tansy_core::ListExtent::Fixed(tansy_core::ItemExtent::new(WINDOWED_EXTENT)?),
        )?;
        let list = built.viewport;
        let viewport = mount_scroll_list(&mut window, &built)?;
        for jump in 1..=SCROLL_JUMPS {
            let row = jump_row(rows, jump)?;
            let position = jump_position(&SCROLL_POSITIONS, jump)?;
            window
                .handle()
                .submit(scroll_batch(list, index_target(row, position)?, Vec::new()))?;
            let _ = window.take_scroll_work();
            let scroll = scroll_frame(&mut window)?;
            let settle_frames = drain_scroll_frames(&mut window)?;
            let work = window.take_scroll_work();
            let offset = window
                .precise_scroll_offset(list)
                .ok_or("list does not scroll")?
                .y;
            let exact = f64::from(row) * WINDOWED_EXTENT - position * (viewport - WINDOWED_EXTENT);
            // Fixed-list arithmetic promises exact logical offsets.
            #[allow(clippy::float_cmp)]
            if offset != exact {
                return Err(
                    format!("row {row} at {position}: offset {offset}, not {exact}").into(),
                );
            }
            let events = window.take_events();
            {
                if sample > 0 {
                    metrics.push("scroll_frame", scroll);
                }
                let intent = IntentWork {
                    work,
                    measured: 0,
                    settle_frames,
                    scroll_posts: range_posts(&events, list),
                    intent_posts: range_posts(&events, list),
                    frames: 1 + settle_frames,
                };
                // No logical rows: no descent. One prefix walk ranks the target.
                counters.record(
                    "list_scroll_mounted",
                    &intent,
                    ScrollBounds {
                        tree_visits: 0,
                        prefix_walks: 1,
                        solves: 1,
                    },
                    0,
                )?;
            }
        }
    }
    Ok((metrics, counters))
}

/// `--list-scroll-only`: the SCROLL-DESIGN §6.3 shapes, beside the
/// `list_windowed_jump_fixed` wheel jumps they are compared with. Fails when any
/// counter exceeds its bound; timing is never asserted.
fn report_list_scroll() -> Result<()> {
    println!("text,nodes,shape,labels,metric,median_ms,p95_ms,samples");
    println!(
        "wcounters,rows,shape,posts,deliveries,answers,wheel_frames,placeholder_wheel_frames,placeholder_after_answer,continuation_frames,max_settle_frames,max_nodes,rows_created,evidence"
    );
    println!(
        "scounters,rows,shape,intents,max_solves,max_tree_visits,tree_visit_bound,max_prefix_walks,max_placements,max_rows_measured,max_settle_frames,max_scroll_frame_posts,max_intent_posts,chunks,capacity"
    );
    let only = std::env::var("TANSY_SCROLL_SHAPE").ok();
    let wanted = |shape: &str| only.as_deref().is_none_or(|only| only == shape);
    let print = |rows: usize, shape: &str, metrics: &mut WindowedMetrics| -> Result<()> {
        for (metric, samples) in &mut metrics.times {
            let (median, p95) = quantiles(samples)?;
            println!(
                "test,{rows},{shape},scroll,{metric},{median:.3},{p95:.3},{}",
                samples.len()
            );
        }
        Ok(())
    };
    let mut p95s = Vec::new();
    for rows in WINDOWED_ROWS {
        if wanted("list_windowed_jump_fixed") {
            print_windowed(
                rows,
                "list_windowed_jump_fixed",
                &mut windowed_jump(rows, false)?,
                &mut p95s,
            )?;
        }
        let shapes = [
            (
                "list_scroll_index_fixed",
                ScrollShape {
                    measured: false,
                    sticky: false,
                    positions: &SCROLL_POSITIONS,
                },
            ),
            (
                "list_scroll_index",
                ScrollShape {
                    measured: true,
                    sticky: false,
                    positions: &SCROLL_POSITIONS,
                },
            ),
            (
                "list_scroll_index_sticky",
                ScrollShape {
                    measured: false,
                    sticky: true,
                    positions: &STICKY_POSITIONS,
                },
            ),
        ];
        for (name, shape) in shapes {
            if wanted(name) {
                let (mut metrics, counters) = scroll_index(rows, shape)?;
                let rows = usize::try_from(rows)?;
                print(rows, name, &mut metrics)?;
                counters.print(rows, name);
            }
        }
    }
    if wanted("list_scroll_end_append") {
        let (mut metrics, counters) = scroll_end_append()?;
        print(END_ROWS, "list_scroll_end_append", &mut metrics)?;
        counters.print(END_ROWS, "list_scroll_end_append");
    }
    if wanted("list_scroll_mounted") {
        let (mut metrics, counters) = scroll_mounted()?;
        print(MOUNTED_SCROLL_ROWS, "list_scroll_mounted", &mut metrics)?;
        counters.print(MOUNTED_SCROLL_ROWS, "list_scroll_mounted");
    }
    Ok(())
}

/// Check actual per-frame budgets, including mounting and every continuation.
fn scroll_frame_gate(window: &mut Headless) -> Result<()> {
    let work = window.sticky_work();
    if work.computations > 32 || work.admitted > 512 {
        return Err(format!("scroll frame exceeds measurement/admission budget: {work:?}").into());
    }
    Ok(())
}

fn scroll_frame(window: &mut Headless) -> Result<Duration> {
    let elapsed = frame(window)?;
    scroll_frame_gate(window)?;
    Ok(elapsed)
}

/// SC5's responder checks each drawn frame rather than only cumulative work.
fn scroll_settle(bench: &mut WindowedBench, metrics: &mut WindowedMetrics) -> Result<usize> {
    let mut continuations = 0;
    let mut answers = 0;
    loop {
        let events = bench.window.take_events();
        let mut batches = Vec::new();
        for list in &mut bench.lists {
            if range_posts(&events, list.list) > 1 {
                return Err("more than one list_range per frame".into());
            }
            list.responder.observe(&events);
            if let Some(batch) = list.responder.answer()? {
                batches.push(batch);
            }
        }
        if !batches.is_empty() {
            for batch in batches {
                bench.window.handle().submit(batch)?;
                let elapsed = scroll_frame(&mut bench.window)?;
                bench.record(metrics, "mount_frame", elapsed);
                answers += 1;
                if answers > MAX_SETTLE_FRAMES {
                    return Err("responder did not settle".into());
                }
            }
            bench.count_nodes(metrics)?;
            continue;
        }
        let before = bench.window.frames();
        let start = Instant::now();
        if bench.window.next_frame() == 0 {
            return Ok(continuations);
        }
        let elapsed = start.elapsed();
        if bench.window.frames() != before + 1 {
            return Err("continuation must draw one frame".into());
        }
        scroll_frame_gate(&mut bench.window)?;
        continuations += 1;
        if continuations > HOLD_SETTLE_FRAMES {
            return Err("hold exceeded 16 continuation frames".into());
        }
        bench.record(metrics, "continuation_frame", elapsed);
    }
}

/// Isolated native focus-group dispatch with no JS responder; existing shapes stay unchanged.
fn report_group_navigation(tab: bool) -> Result<()> {
    use tansy_core::{Batch, FocusGroup, Kind, Modifiers, NodeId, Op, Props};
    println!("shape,members,metric,median_ms,p95_ms,samples");
    for members in [10_u64, 100, 1_000] {
        let mut window = Headless::new()?;
        let group = NodeId::new(65536)?;
        let mut ops = vec![
            Op::Create {
                id: group,
                kind: Kind::View(Props {
                    focus_group: Some(FocusGroup::default()),
                    ..Props::default()
                }),
            },
            Op::Append {
                parent: window.root(),
                child: group,
            },
        ];
        for offset in 1..=members + 1 {
            let id = NodeId::new(65536 + offset)?;
            ops.extend([
                Op::Create {
                    id,
                    kind: Kind::View(Props {
                        focusable: true,
                        press: true,
                        ..Props::default()
                    }),
                },
                Op::Append {
                    parent: if offset <= members {
                        group
                    } else {
                        window.root()
                    },
                    child: id,
                },
            ]);
        }
        window.handle().submit(Batch {
            version: tansy_core::PROTOCOL_VERSION,
            ops,
        })?;
        window.apply_next()?;
        window.key("tab", Modifiers::default(), true, false);
        window.take_events();
        let mut samples = Vec::new();
        for sample in 0..120 {
            let elapsed = window.timed_key_down(
                if tab {
                    "tab"
                } else if sample % 2 == 0 {
                    "end"
                } else {
                    "home"
                },
                Modifiers::default(),
            );
            let events = window.take_events();
            let destination = if sample % 2 == 0 {
                65536 + members + u64::from(tab)
            } else {
                65537
            };
            let destination = NodeId::new(destination)?;
            if !events.iter().any(|event| {
                event.node == destination && event.kind == tansy_core::EventKind::Focus
            }) {
                return Err("focus group benchmark failed to move focus".into());
            }
            if sample >= 20 {
                samples.push(elapsed);
            }
        }
        let (median, p95) = quantiles(&mut samples)?;
        let shape = if tab { "group_tab" } else { "group_keys" };
        println!(
            "{shape},{members},dispatch,{median:.6},{p95:.6},{}",
            samples.len()
        );
    }
    Ok(())
}

/// A depth-64 chain under a `window_drag` View (or a plain View for the control row)
/// beside one selectable paragraph, which tells a claim from an ordinary press.
fn window_drag_page(window: &mut Headless, region: bool) -> Result<()> {
    use tansy_core::{Batch, Kind, NodeId, Op, Overlay, Props, ViewDeclarations};
    let mut ops = Vec::new();
    let mut parent = window.root();
    for depth in 0..64_u64 {
        let id = NodeId::new(65_536 + depth)?;
        let props = match depth {
            0 => Props {
                view: ViewDeclarations {
                    window_drag: region,
                    ..ViewDeclarations::default()
                }
                .into(),
                ..Props::default()
            },
            // A hover tint gives the innermost node a region, so the walk starts there.
            63 => Props {
                hover_style: Overlay::new(tansy_core::Style {
                    opacity: Some(tansy_core::Opacity::new(0.5)?),
                    ..tansy_core::Style::default()
                }),
                style: tansy_core::Style {
                    width: Some(tansy_core::Length::Points(tansy_core::NonNegative::new(
                        20.0,
                    )?)),
                    height: Some(tansy_core::Length::Points(tansy_core::NonNegative::new(
                        20.0,
                    )?)),
                    ..tansy_core::Style::default()
                }
                .into(),
                ..Props::default()
            },
            _ => Props::default(),
        };
        ops.push(Op::Create {
            id,
            kind: Kind::View(props),
        });
        ops.push(Op::Append { parent, child: id });
        parent = id;
    }
    let paragraph = NodeId::new(70_000)?;
    let content = NodeId::new(70_001)?;
    ops.extend([
        Op::Create {
            id: paragraph,
            kind: Kind::Text(Props {
                selectable: true,
                ..Props::default()
            }),
        },
        Op::Create {
            id: content,
            kind: Kind::Raw("Selected words stay selected".into()),
        },
        Op::Append {
            parent: paragraph,
            child: content,
        },
        Op::Append {
            parent: window.root(),
            child: paragraph,
        },
    ]);
    window.handle().submit(Batch {
        version: tansy_core::PROTOCOL_VERSION,
        ops,
    })?;
    window.apply_next()?;
    Ok(())
}

/// See the module documentation for `--window-drag-only`.
fn report_window_drag() -> Result<()> {
    const SAMPLES: usize = 100;
    const WARMUP: usize = 20;
    println!("shape,depth,metric,median_ms,p95_ms,samples");
    for (shape, region) in [("window_drag_claim", true), ("plain_press", false)] {
        let mut window = Headless::new()?;
        window_drag_page(&mut window, region)?;
        let word = (4.0, 30.0);
        window.press_down_with(word, 2, false);
        window.release(word);
        if window.text_selection().is_none() {
            return Err("window drag benchmark failed to select its paragraph".into());
        }
        let mut samples = Vec::new();
        for sample in 0..SAMPLES + WARMUP {
            let start = Instant::now();
            window.press_down((10.0, 10.0));
            window.release((10.0, 10.0));
            let elapsed = start.elapsed();
            // A claim leaves the selection alone; an ordinary press clears it.
            if window.text_selection().is_some() != region {
                return Err("window drag benchmark press resolved the wrong way".into());
            }
            if !region {
                window.press_down_with(word, 2, false);
                window.release(word);
            }
            if sample >= WARMUP {
                samples.push(elapsed);
            }
        }
        if !window.take_events().is_empty() {
            return Err("window drag benchmark posted events".into());
        }
        let (median, p95) = quantiles(&mut samples)?;
        println!(
            "{shape},64,press_release,{median:.6},{p95:.6},{}",
            samples.len()
        );
    }
    Ok(())
}

/// Samples per selection metric after `SELECTION_WARMUP` discarded ones.
const SELECTION_SAMPLES: usize = 24;
const SELECTION_WARMUP: usize = 4;

/// A Text with one raw child; `selectable` or `hover` (an opacity overlay) on demand.
fn selection_text(
    ops: &mut Vec<tansy_core::Op>,
    next: &mut usize,
    parent: tansy_core::NodeId,
    content: String,
    selectable: bool,
    hover: bool,
) -> Result<tansy_core::NodeId> {
    let text = shapes::node(*next)?;
    let raw = shapes::node(*next + 1)?;
    *next += 2;
    let hover_style = if hover {
        tansy_core::Overlay::new(tansy_core::Style {
            opacity: Some(tansy_core::Opacity::new(0.5)?),
            ..tansy_core::Style::default()
        })
    } else {
        tansy_core::Overlay::default()
    };
    ops.extend([
        tansy_core::Op::Create {
            id: text,
            kind: tansy_core::Kind::Text(tansy_core::Props {
                selectable,
                hover_style,
                ..tansy_core::Props::default()
            }),
        },
        tansy_core::Op::Create {
            id: raw,
            kind: tansy_core::Kind::Raw(content),
        },
        tansy_core::Op::Append {
            parent: text,
            child: raw,
        },
        tansy_core::Op::Append {
            parent,
            child: text,
        },
    ]);
    Ok(text)
}

fn selection_commit(window: &mut Headless, ops: Vec<tansy_core::Op>) -> Result<()> {
    window.handle().submit(tansy_core::Batch {
        version: tansy_core::PROTOCOL_VERSION,
        ops,
    })?;
    window.apply_next()?;
    Ok(())
}

/// One paragraph in a window-filling vertical `ScrollView`.
fn selection_paragraph(window: &mut Headless, content: String) -> Result<tansy_core::NodeId> {
    let viewport = shapes::node(0)?;
    let mut ops = vec![
        tansy_core::Op::Create {
            id: viewport,
            kind: tansy_core::Kind::View(tansy_core::Props {
                scroll: tansy_core::Scroll::Vertical,
                style: tansy_core::Style {
                    grow: Some(tansy_core::NonNegative::new(1.0)?),
                    ..tansy_core::Style::default()
                }
                .into(),
                ..tansy_core::Props::default()
            }),
        },
        tansy_core::Op::Append {
            parent: window.root(),
            child: viewport,
        },
    ];
    let mut next = 1;
    let owner = selection_text(&mut ops, &mut next, viewport, content, true, false)?;
    selection_commit(window, ops)?;
    Ok(owner)
}

fn print_selection(shape: &str, metric: &str, samples: &mut Vec<Duration>) -> Result<()> {
    samples.drain(..SELECTION_WARMUP.min(samples.len()));
    let (median, p95) = quantiles(samples)?;
    println!(
        "selection,{shape},{metric},{median:.4},{p95:.4},{}",
        samples.len()
    );
    samples.clear();
    Ok(())
}

fn quiet_frames(window: &mut Headless) -> Vec<Duration> {
    (0..SELECTION_WARMUP + SELECTION_SAMPLES)
        .map(|_| window.render_pass())
        .collect()
}

/// The SEL-S6 shapes of the selectable Text design's cost table.
fn report_selection() -> Result<()> {
    println!("bench,shape,metric,median_ms,p95_ms,samples");
    report_list_selection()?;
    for count in [5_000, 20_000] {
        for (variant, selectable, hover) in [
            ("plain", false, false),
            ("selectable", true, false),
            ("hover_style", false, true),
        ] {
            let mut window = Headless::new()?;
            let root = window.root();
            let mut ops = Vec::with_capacity(4 * count);
            let mut next = 0;
            for row in 0..count {
                selection_text(
                    &mut ops,
                    &mut next,
                    root,
                    format!("row {row}"),
                    selectable,
                    hover,
                )?;
            }
            selection_commit(&mut window, ops)?;
            let mut samples = quiet_frames(&mut window);
            print_selection(
                &format!("siblings_{count}_{variant}"),
                "quiet_frame",
                &mut samples,
            )?;
        }
    }

    // A 1 MiB paragraph of 20,000 hard lines.
    let line = "x".repeat(51);
    let content = (0..20_000)
        .map(|_| line.as_str())
        .collect::<Vec<_>>()
        .join("\n");
    let mut window = Headless::new()?;
    let owner = selection_paragraph(&mut window, content.clone())?;
    window.render_pass();
    let mut samples = quiet_frames(&mut window);
    print_selection("paragraph_1mib", "quiet_frame_no_selection", &mut samples)?;
    let leaf = window
        .painted_bounds(owner)
        .ok_or("paragraph was not painted")?;
    window.press_down_with((leaf.x + 1.0, leaf.y + 2.0), 1, false);
    window.key("a", COMMAND, true, false);
    window.key("a", COMMAND, false, false);
    window.release((leaf.x + 1.0, leaf.y + 2.0));
    let selected = window.text_selection().ok_or("no selection")?.1;
    if selected != (0..content.len()) {
        return Err(format!("select-all selected {selected:?}").into());
    }
    let mut samples = quiet_frames(&mut window);
    print_selection("paragraph_1mib", "quiet_frame_select_all", &mut samples)?;
    for _ in 0..SELECTION_WARMUP + SELECTION_SAMPLES {
        samples.push(window.timed_key_down("c", COMMAND));
        window.key("c", COMMAND, false, false);
    }
    print_selection("paragraph_1mib", "copy_dispatch", &mut samples)?;

    // Drag steps over a 100,000-line paragraph, alternating between two rows.
    let content = (0..100_000)
        .map(|line| line.to_string())
        .collect::<Vec<_>>()
        .join("\n");
    let mut window = Headless::new()?;
    let owner = selection_paragraph(&mut window, content)?;
    window.render_pass();
    let leaf = window
        .painted_bounds(owner)
        .ok_or("paragraph was not painted")?;
    window.press_down_with((leaf.x + 1.0, leaf.y + 2.0), 1, false);
    for step in 0..SELECTION_WARMUP + SELECTION_SAMPLES {
        let y = if step % 2 == 0 { 120.0 } else { 240.0 };
        samples.push(window.timed_drag((leaf.x + 30.0, y)));
    }
    print_selection("lines_100000", "drag_dispatch", &mut samples)?;
    window.release((leaf.x + 30.0, 240.0));

    // Double clicks in a 1 MiB line with no spaces (the 4 KiB word window).
    let mut window = Headless::new()?;
    let owner = selection_paragraph(&mut window, "y".repeat(1 << 20))?;
    window.render_pass();
    let leaf = window
        .painted_bounds(owner)
        .ok_or("paragraph was not painted")?;
    for click in 0..SELECTION_WARMUP + SELECTION_SAMPLES {
        let x = if click % 2 == 0 { 40.0 } else { 120.0 };
        let start = Instant::now();
        window.press_down_with((leaf.x + x, leaf.y + 2.0), 2, false);
        samples.push(start.elapsed());
        window.release((leaf.x + x, leaf.y + 2.0));
    }
    let word = window.text_selection().ok_or("no selection")?.1;
    if word.len() > 8 * 1024 {
        return Err(format!("double click selected {} bytes", word.len()).into());
    }
    print_selection(
        "line_1mib_no_spaces",
        "double_click_with_frame",
        &mut samples,
    )
}

/// A 400 × 400 reorderable list of 20-point rows: `count` mounted pressable rows, or
/// a windowed list of `count` logical rows with the first 64 mounted. With `rich`, row
/// 1 holds 49 filled 2-point boxes, a 50-node subtree for the preview to paint.
fn drag_list(
    window: &mut Headless,
    count: u32,
    windowed: bool,
    rich: bool,
) -> Result<tansy_core::NodeId> {
    native_selection_list(window, count, windowed, rich, false)
}

fn native_selection_list(
    window: &mut Headless,
    count: u32,
    windowed: bool,
    rich: bool,
    selectable: bool,
) -> Result<tansy_core::NodeId> {
    let list = shapes::node(0)?;
    let mounted = if windowed { 64 } else { count };
    let mut ops = vec![
        tansy_core::Op::Create {
            id: list,
            kind: tansy_core::Kind::View(tansy_core::Props {
                focusable: selectable,
                list: Some(Box::new(tansy_core::ListConfig {
                    outline: false,
                    reorder: !selectable,
                    selection: selectable.then_some(tansy_core::SelectionConfig {
                        mode: tansy_core::SelectionMode::Multiple,
                        allow_empty: true,
                        highlight: tansy_core::SelectionHighlight::Native,
                    }),
                    row_metadata: tansy_core::ListMetadata::default(),
                    windowed,
                    axis: tansy_core::ListAxis::Vertical,
                    extent: tansy_core::ListExtent::Fixed(tansy_core::ItemExtent::new(20.0)?),
                    overscan: None,
                })),
                style: tansy_core::Style {
                    width: Some(tansy_core::Length::Points(tansy_core::NonNegative::new(
                        400.0,
                    )?)),
                    height: Some(tansy_core::Length::Points(tansy_core::NonNegative::new(
                        400.0,
                    )?)),
                    ..tansy_core::Style::default()
                }
                .into(),
                ..tansy_core::Props::default()
            }),
        },
        tansy_core::Op::Append {
            parent: window.root(),
            child: list,
        },
    ];
    for row in 0..mounted {
        let node = shapes::node(usize::try_from(row)? + 1)?;
        ops.push(tansy_core::Op::Create {
            id: node,
            kind: tansy_core::Kind::View(tansy_core::Props {
                press: true,
                ..tansy_core::Props::default()
            }),
        });
        ops.push(tansy_core::Op::Append {
            parent: list,
            child: node,
        });
    }
    if rich {
        rich_row(&mut ops, shapes::node(2)?, usize::try_from(mounted)? + 1)?;
    }
    if windowed || selectable {
        ops.push(tansy_core::Op::ListRows(Box::new(
            tansy_core::ListRowsRequest::new(
                list,
                1,
                count,
                vec![tansy_core::ListRun {
                    start: 0,
                    count: mounted,
                }]
                .into(),
                vec![tansy_core::ListSplice {
                    at: 0,
                    remove: 0,
                    insert: count,
                }]
                .into(),
            )?,
        )));
    }
    selection_commit(window, ops)?;
    Ok(list)
}

/// Fills `source` with 49 filled 2-point boxes in a row, nodes `first` onwards, so
/// it is a 50-node subtree.
fn rich_row(ops: &mut Vec<tansy_core::Op>, source: tansy_core::NodeId, first: usize) -> Result<()> {
    let points = |value: f64| -> Result<tansy_core::Length> {
        Ok(tansy_core::Length::Points(tansy_core::NonNegative::new(
            value,
        )?))
    };
    for child in 0..49 {
        let node = shapes::node(first + child)?;
        ops.push(tansy_core::Op::Create {
            id: node,
            kind: tansy_core::Kind::View(tansy_core::Props {
                style: tansy_core::Style {
                    width: Some(points(2.0)?),
                    height: Some(points(2.0)?),
                    background: Some(tansy_core::Color {
                        r: 52,
                        g: 120,
                        b: 246,
                        a: 255,
                    }),
                    ..tansy_core::Style::default()
                }
                .into(),
                ..tansy_core::Props::default()
            }),
        });
        ops.push(tansy_core::Op::Append {
            parent: source,
            child: node,
        });
    }
    ops.push(tansy_core::Op::Patch {
        id: source,
        props: tansy_core::PropsPatch {
            style: tansy_core::Patch::Set(
                tansy_core::Style {
                    direction: Some(tansy_core::Direction::Row),
                    gap: Some(tansy_core::NonNegative::new(1.0)?),
                    ..tansy_core::Style::default()
                }
                .into(),
            ),
            ..tansy_core::PropsPatch::default()
        },
    });
    Ok(())
}

/// The DND-R4 reorder move dispatch shapes; see the module documentation.
fn report_drag() -> Result<()> {
    println!("bench,shape,metric,median_ms,p95_ms,samples");
    for (shape, count, windowed) in [
        ("fixed_20000", 20_000, false),
        ("windowed_100000", 100_000, true),
    ] {
        let mut window = Headless::new()?;
        let list = drag_list(&mut window, count, windowed, false)?;
        window.render_pass();
        let bounds = window.painted_bounds(list).ok_or("list was not painted")?;
        let (x, y) = (bounds.x + 20.0, bounds.y + 30.0);
        window.press_down((x, y));
        if window.pressed().is_empty() {
            return Err(format!("{shape}: the row press did not land").into());
        }
        window.timed_drag((x, y + 6.0));
        if !window.pressed().is_empty() {
            return Err(format!("{shape}: the press did not become a drag").into());
        }
        let mut samples = Vec::with_capacity(SELECTION_WARMUP + SELECTION_SAMPLES);
        for step in 0..SELECTION_WARMUP + SELECTION_SAMPLES {
            let gap = if step % 2 == 0 { 101.0 } else { 251.0 };
            samples.push(window.timed_drag((x, bounds.y + gap)));
        }
        samples.drain(..SELECTION_WARMUP);
        let (median, p95) = quantiles(&mut samples)?;
        println!(
            "drag,{shape},reorder_move_dispatch,{median:.4},{p95:.4},{}",
            samples.len()
        );
        // The same drag's frame with the pointer still mid-list, then 31 points into
        // the bottom auto-scroll band (310 points a second).
        for (metric, at) in [("drag_frame", 200.0), ("autoscroll_frame", 399.0)] {
            window.timed_drag((x, bounds.y + at));
            let before = window
                .precise_scroll_offset(list)
                .ok_or("the list does not scroll")?;
            let mut samples = Vec::with_capacity(SELECTION_WARMUP + SELECTION_SAMPLES);
            for _ in 0..SELECTION_WARMUP + SELECTION_SAMPLES {
                // A display link's interval of executor time, then one drawn frame.
                window.advance_clock(16);
                samples.push(window.render_pass());
            }
            let after = window
                .precise_scroll_offset(list)
                .ok_or("the list does not scroll")?;
            #[allow(clippy::float_cmp)] // A still list keeps its exact offset.
            let scrolled = after.y != before.y;
            if scrolled != (metric == "autoscroll_frame") {
                return Err(format!("{shape}: {metric} scrolled {scrolled}").into());
            }
            samples.drain(..SELECTION_WARMUP);
            let (median, p95) = quantiles(&mut samples)?;
            println!(
                "drag,{shape},{metric},{median:.4},{p95:.4},{}",
                samples.len()
            );
        }
        window.release((x, bounds.y + 251.0));
    }
    report_preview_frame()
}

/// DND-R5: quiet frames of a fixed 20,000-row list whose row 1 is a 50-node subtree,
/// without a session and then while that row is dragged with the pointer still, which
/// adds the gap's line, the source's dim and the preview of its subtree.
fn report_preview_frame() -> Result<()> {
    let mut window = Headless::new()?;
    let list = drag_list(&mut window, 20_000, false, true)?;
    window.render_pass();
    let bounds = window.painted_bounds(list).ok_or("list was not painted")?;
    let (x, y) = (bounds.x + 200.0, bounds.y + 30.0);
    let mut samples = quiet_frames(&mut window);
    samples.drain(..SELECTION_WARMUP);
    let (median, p95) = quantiles(&mut samples)?;
    println!(
        "drag,fixed_20000_row_50,quiet_frame,{median:.4},{p95:.4},{}",
        samples.len()
    );
    window.press_down((x, y));
    if window.pressed().is_empty() {
        return Err("preview: the row press did not land".into());
    }
    window.timed_drag((x, y + 6.0));
    if !window.pressed().is_empty() {
        return Err("preview: the press did not become a drag".into());
    }
    window.timed_drag((x, bounds.y + 101.0));
    let mut samples = quiet_frames(&mut window);
    samples.drain(..SELECTION_WARMUP);
    let (median, p95) = quantiles(&mut samples)?;
    println!(
        "drag,fixed_20000_row_50,frame_with_preview,{median:.4},{p95:.4},{}",
        samples.len()
    );
    window.release((x, bounds.y + 101.0));
    report_file_drag()
}

/// Columns and rows of the file-drag grid: 5,000 sibling drop targets.
const FILE_TARGET_COLUMNS: u16 = 100;
const FILE_TARGET_ROWS: u16 = 50;

/// Pitch and side of one drop target of the file-drag grid, in logical points.
const FILE_TARGET_PITCH: f32 = 6.0;
const FILE_TARGET_SIDE: f64 = 5.0;

/// A 600 × 300 View holding 5,000 absolutely placed 5 × 5 siblings in a 100 × 50
/// grid, each declaring `drop: {files: true}` with a `drop_style` fill, so every
/// target is painted and takes a hit region. Returns the container.
fn file_drop_grid(window: &mut Headless) -> Result<tansy_core::NodeId> {
    let points = |value: f64| -> Result<tansy_core::Length> {
        Ok(tansy_core::Length::Points(tansy_core::NonNegative::new(
            value,
        )?))
    };
    let inset = |value: f32| -> Result<tansy_core::SignedLength> {
        Ok(tansy_core::SignedLength::Points(tansy_core::Finite::new(
            f64::from(value),
        )?))
    };
    let grid = shapes::node(0)?;
    let mut ops = vec![
        tansy_core::Op::Create {
            id: grid,
            kind: tansy_core::Kind::View(tansy_core::Props {
                style: tansy_core::Style {
                    width: Some(points(600.0)?),
                    height: Some(points(300.0)?),
                    shrink: Some(tansy_core::NonNegative::new(0.0)?),
                    ..tansy_core::Style::default()
                }
                .into(),
                ..tansy_core::Props::default()
            }),
        },
        tansy_core::Op::Append {
            parent: window.root(),
            child: grid,
        },
    ];
    for row in 0..FILE_TARGET_ROWS {
        for column in 0..FILE_TARGET_COLUMNS {
            let index = usize::from(row) * usize::from(FILE_TARGET_COLUMNS) + usize::from(column);
            let node = shapes::node(index + 1)?;
            ops.push(tansy_core::Op::Create {
                id: node,
                kind: tansy_core::Kind::View(tansy_core::Props {
                    style: tansy_core::Style {
                        position: Some(tansy_core::Position::Absolute),
                        inset: Some(tansy_core::Edges {
                            top: inset(f32::from(row) * FILE_TARGET_PITCH)?,
                            right: tansy_core::SignedLength::Auto,
                            bottom: tansy_core::SignedLength::Auto,
                            left: inset(f32::from(column) * FILE_TARGET_PITCH)?,
                        }),
                        width: Some(points(FILE_TARGET_SIDE)?),
                        height: Some(points(FILE_TARGET_SIDE)?),
                        background: Some(tansy_core::Color {
                            r: 240,
                            g: 240,
                            b: 240,
                            a: 255,
                        }),
                        ..tansy_core::Style::default()
                    }
                    .into(),
                    view: tansy_core::ViewDeclarations {
                        drop: Some(tansy_core::Drop { files: true }),
                        drop_style: tansy_core::Overlay::new(tansy_core::Style {
                            background: Some(tansy_core::Color {
                                r: 10,
                                g: 132,
                                b: 255,
                                a: 255,
                            }),
                            ..tansy_core::Style::default()
                        }),
                        ..tansy_core::ViewDeclarations::default()
                    }
                    .into(),
                    ..tansy_core::Props::default()
                }),
            });
            ops.push(tansy_core::Op::Append {
                parent: grid,
                child: node,
            });
        }
    }
    selection_commit(window, ops)?;
    Ok(grid)
}

/// One timed file-drag move: `Window::dispatch_event` alone, and the one frame the
/// move draws (the whole step minus the dispatch).
struct FileMove {
    dispatch: Duration,
    frame: Duration,
}

/// Moves the file drag to `at`, failing unless the move draws exactly one frame,
/// resolves `expected` and restyles exactly `expected_restyles` nodes.
fn file_move(
    window: &mut Headless,
    at: (f32, f32),
    expected: tansy_core::NodeId,
    expected_restyles: usize,
) -> Result<FileMove> {
    let frames = window.frames();
    let _ = window.take_restyles();
    let start = Instant::now();
    let dispatch = window.timed_file_drag(at);
    let elapsed = start.elapsed();
    let restyled_nodes = window.take_restyles();
    if window.frames() != frames + 1 {
        return Err("a file-drag move must draw exactly one frame".into());
    }
    if window.drop_target() != Some(expected) {
        return Err(format!("the file drag did not resolve {expected:?}").into());
    }
    // A move restyles at most the target it left and the one it entered.
    if restyled_nodes != expected_restyles {
        return Err(format!(
            "a file-drag move restyled {restyled_nodes} nodes, not {expected_restyles}"
        )
        .into());
    }
    Ok(FileMove {
        dispatch,
        frame: elapsed.saturating_sub(dispatch),
    })
}

/// The DESIGN §7 file-drag shape: a file drag from another app over 5,000 sibling
/// drop targets. A quiet frame without a session, then moves that alternate between
/// two targets (each restyles the one left and the one entered) and moves that stay
/// in one target (restyle nothing), each as its dispatch and its frame, then a quiet
/// frame while the session runs with the pointer still.
fn report_file_drag() -> Result<()> {
    let shape = "file_5000_siblings";
    let mut window = Headless::new()?;
    let grid = file_drop_grid(&mut window)?;
    window.render_pass();
    let bounds = window.painted_bounds(grid).ok_or("grid was not painted")?;
    let centre = |column: u16, row: u16| {
        (
            bounds.x + f32::from(column) * FILE_TARGET_PITCH + 2.5,
            bounds.y + f32::from(row) * FILE_TARGET_PITCH + 2.5,
        )
    };
    let target = |column: u16, row: u16| -> Result<tansy_core::NodeId> {
        Ok(shapes::node(
            usize::from(row) * usize::from(FILE_TARGET_COLUMNS) + usize::from(column) + 1,
        )?)
    };
    let (first, second) = ((10, 10), (60, 30));
    let first_at = centre(first.0, first.1);
    let second_at = centre(second.0, second.1);
    let first_target = target(first.0, first.1)?;
    let second_target = target(second.0, second.1)?;

    let mut samples = quiet_frames(&mut window);
    samples.drain(..SELECTION_WARMUP);
    let (median, p95) = quantiles(&mut samples)?;
    println!(
        "drag,{shape},quiet_frame,{median:.4},{p95:.4},{}",
        samples.len()
    );

    window.file_drag_enter(first_at);
    if window.drop_target() != Some(first_target) {
        return Err(format!("{shape}: entering resolved no target").into());
    }
    let mut dispatches = Vec::with_capacity(SELECTION_WARMUP + SELECTION_SAMPLES);
    let mut frames = Vec::with_capacity(SELECTION_WARMUP + SELECTION_SAMPLES);
    for step in 0..SELECTION_WARMUP + SELECTION_SAMPLES {
        let (at, expected) = if step % 2 == 0 {
            (second_at, second_target)
        } else {
            (first_at, first_target)
        };
        let moved = file_move(&mut window, at, expected, 2)?;
        dispatches.push(moved.dispatch);
        frames.push(moved.frame);
    }
    for (metric, samples) in [
        ("file_move_dispatch", &mut dispatches),
        ("file_move_frame", &mut frames),
    ] {
        samples.drain(..SELECTION_WARMUP);
        let (median, p95) = quantiles(samples)?;
        println!(
            "drag,{shape},{metric},{median:.4},{p95:.4},{}",
            samples.len()
        );
    }

    // The loop ended over the first target; one-point steps inside it keep it.
    let mut dispatches = Vec::with_capacity(SELECTION_WARMUP + SELECTION_SAMPLES);
    let mut frames = Vec::with_capacity(SELECTION_WARMUP + SELECTION_SAMPLES);
    for step in 0..SELECTION_WARMUP + SELECTION_SAMPLES {
        let offset = if step % 2 == 0 { 1.0 } else { -1.0 };
        let moved = file_move(
            &mut window,
            (first_at.0 + offset, first_at.1),
            first_target,
            0,
        )?;
        dispatches.push(moved.dispatch);
        frames.push(moved.frame);
    }
    for (metric, samples) in [
        ("file_move_same_target_dispatch", &mut dispatches),
        ("file_move_same_target_frame", &mut frames),
    ] {
        samples.drain(..SELECTION_WARMUP);
        let (median, p95) = quantiles(samples)?;
        println!(
            "drag,{shape},{metric},{median:.4},{p95:.4},{}",
            samples.len()
        );
    }

    let mut samples = quiet_frames(&mut window);
    if window.drop_target() != Some(first_target) {
        return Err(format!("{shape}: a still frame lost the target").into());
    }
    samples.drain(..SELECTION_WARMUP);
    let (median, p95) = quantiles(&mut samples)?;
    println!(
        "drag,{shape},file_drag_frame,{median:.4},{p95:.4},{}",
        samples.len()
    );
    window.file_drag_exit();
    if window.drop_target().is_some() {
        return Err(format!("{shape}: the drag did not end on exit").into());
    }
    Ok(())
}

/// Native list selection dispatch and full frames, with no JavaScript row updates.
struct SelectionFixture {
    count: u32,
    windowed: bool,
    realistic: bool,
}

fn report_list_selection() -> Result<()> {
    for SelectionFixture {
        count,
        windowed,
        realistic,
    } in [
        SelectionFixture {
            count: 100_000,
            windowed: true,
            realistic: false,
        },
        SelectionFixture {
            count: 5_000,
            windowed: false,
            realistic: false,
        },
        SelectionFixture {
            count: 100_000,
            windowed: true,
            realistic: true,
        },
        SelectionFixture {
            count: 5_000,
            windowed: false,
            realistic: true,
        },
    ] {
        let mut window = Headless::new()?;
        let list = native_selection_list(&mut window, count, windowed, false, true)?;
        if realistic {
            realistic_selection_rows(&mut window, count, windowed)?;
        }
        window.render_pass();
        let bounds = window.painted_bounds(list).ok_or("list not painted")?;
        window.press_down((bounds.x + 50.0, bounds.y + 10.0));
        window.release((bounds.x + 50.0, bounds.y + 10.0));
        let revision = window
            .take_events()
            .into_iter()
            .filter_map(|event| match event.kind {
                tansy_core::EventKind::SelectionChange(change) if event.node == list => {
                    Some(change.revision)
                }
                _ => None,
            })
            .next_back()
            .ok_or("initial row selection was not delivered")?;
        selection_commit(
            &mut window,
            vec![tansy_core::Op::SetListSelection(Box::new(
                tansy_core::ListSelectionRequest::new(list, revision, vec![].into(), None, None)?,
            ))],
        )?;
        let shape = format!(
            "list_{count}_{}{}",
            if windowed { "windowed" } else { "fixed" },
            if realistic { "_realistic" } else { "" }
        );
        let mut samples = quiet_frames(&mut window);
        print_selection(&shape, "quiet_frame_before_select_all", &mut samples)?;
        for _ in 0..SELECTION_WARMUP + SELECTION_SAMPLES {
            // Collapse without moving the viewport, keeping before/after frames comparable.
            window.press_down((bounds.x + 50.0, bounds.y + 10.0));
            window.release((bounds.x + 50.0, bounds.y + 10.0));
            samples.push(window.timed_key_down("a", COMMAND));
            window.key("a", COMMAND, false, false);
            if !window.take_events().iter().any(|event| matches!(&event.kind,
                tansy_core::EventKind::SelectionChange(change) if event.node == list
                    && change.ranges.as_ref() == [tansy_core::SelectionRange { start: 0, count }]
            )) {
                return Err("Cmd+A did not deliver a covering selection".into());
            }
        }
        print_selection(&shape, "cmd_a_dispatch", &mut samples)?;
        let mut samples = quiet_frames(&mut window);
        print_selection(&shape, "quiet_frame_select_all", &mut samples)?;
    }
    Ok(())
}

/// Two text columns and a small icon give selection fills a representative frame cost.
fn realistic_selection_rows(window: &mut Headless, count: u32, windowed: bool) -> Result<()> {
    let mounted = if windowed { 64 } else { count };
    let mut ops = Vec::new();
    for row in 0..mounted {
        let parent = shapes::node(usize::try_from(row)? + 1)?;
        ops.push(tansy_core::Op::Patch {
            id: parent,
            props: tansy_core::PropsPatch {
                style: tansy_core::Patch::Set(
                    tansy_core::Style {
                        direction: Some(tansy_core::Direction::Row),
                        ..tansy_core::Style::default()
                    }
                    .into(),
                ),
                ..tansy_core::PropsPatch::default()
            },
        });
        let first = usize::try_from(mounted + row * 5)? + 1;
        for (offset, content) in [
            (0, format!("Document {row:05}")),
            (2, "Updated yesterday".into()),
        ] {
            let text = shapes::node(first + offset)?;
            let raw = shapes::node(first + offset + 1)?;
            ops.extend([
                tansy_core::Op::Create {
                    id: text,
                    kind: tansy_core::Kind::Text(tansy_core::Props::default()),
                },
                tansy_core::Op::Create {
                    id: raw,
                    kind: tansy_core::Kind::Raw(content),
                },
                tansy_core::Op::Append {
                    parent: text,
                    child: raw,
                },
                tansy_core::Op::Append {
                    parent,
                    child: text,
                },
            ]);
        }
        let icon = shapes::node(first + 4)?;
        ops.extend([
            tansy_core::Op::Create {
                id: icon,
                kind: tansy_core::Kind::View(tansy_core::Props {
                    style: tansy_core::Style {
                        width: Some(tansy_core::Length::Points(tansy_core::NonNegative::new(
                            12.0,
                        )?)),
                        height: Some(tansy_core::Length::Points(tansy_core::NonNegative::new(
                            12.0,
                        )?)),
                        background: Some(tansy_core::Color {
                            r: 52,
                            g: 120,
                            b: 246,
                            a: 255,
                        }),
                        ..tansy_core::Style::default()
                    }
                    .into(),
                    ..tansy_core::Props::default()
                }),
            },
            tansy_core::Op::Append {
                parent,
                child: icon,
            },
        ]);
    }
    selection_commit(window, ops)
}

/// JS Table's composition, with a bounded mounted reservoir and no JS responder.
// Keeping the declarative fixture together makes the table/control differences auditable.
#[allow(clippy::too_many_lines)]
fn table_batch(
    root: tansy_core::NodeId,
    table: bool,
    uniform: bool,
    drag: tansy_core::DividerDrag,
) -> Result<tansy_core::Batch> {
    use tansy_core::{
        Batch, Direction, ItemExtent, Kind, Length, ListAxis, ListConfig, ListExtent, ListMetadata,
        ListRowsRequest, ListRun, ListSplice, NodeId, NonNegative, Op, Overflow, Overscan,
        PROTOCOL_VERSION, Props, Split, SplitPane, SplitPriority, Style, Table, TableCell,
        ViewDeclarations,
    };
    let number = NonNegative::new;
    let points = |value| -> Result<Option<Length>> { Ok(Some(Length::Points(number(value)?))) };
    let mut ops = Vec::new();
    let mut view = |id, parent, props| -> Result<()> {
        let id = NodeId::new(id)?;
        ops.extend([
            Op::Create {
                id,
                kind: Kind::View(props),
            },
            Op::Append {
                parent: NodeId::new(parent)?,
                child: id,
            },
        ]);
        Ok(())
    };
    view(
        65536,
        root.get(),
        Props {
            style: Style {
                grow: Some(number(1.0)?),
                direction: Some(Direction::Column),
                overflow: Some(Overflow::Hidden),
                ..Style::default()
            }
            .into(),
            view: ViewDeclarations {
                table: table.then(Table::default),
                ..ViewDeclarations::default()
            }
            .into(),
            ..Props::default()
        },
    )?;
    view(
        65537,
        65536,
        Props {
            style: Style {
                height: points(28.0)?,
                shrink: Some(number(0.0)?),
                direction: Some(Direction::Row),
                gap: Some(number(if table { 0.0 } else { 1.0 })?),
                overflow: Some(Overflow::Hidden),
                ..Style::default()
            }
            .into(),
            view: ViewDeclarations {
                split: table.then(|| Split {
                    drag,
                    ..Split::default()
                }),
                ..ViewDeclarations::default()
            }
            .into(),
            ..Props::default()
        },
    )?;
    for column in 0..8 {
        view(
            65540 + column,
            65537,
            Props {
                style: Style {
                    width: points(100.0)?,
                    shrink: Some(number(0.0)?),
                    overflow: Some(Overflow::Hidden),
                    ..Style::default()
                }
                .into(),
                view: ViewDeclarations {
                    split_pane: if table {
                        Some(SplitPane {
                            min: number(20.0)?,
                            default_size: Some(number(100.0)?),
                            priority: SplitPriority::new(if column == 7 && !uniform {
                                249
                            } else {
                                250
                            })?,
                            ..SplitPane::default()
                        })
                    } else {
                        None
                    },
                    ..ViewDeclarations::default()
                }
                .into(),
                ..Props::default()
            },
        )?;
    }
    view(
        65550,
        65536,
        Props {
            style: Style {
                height: points(1.0)?,
                shrink: Some(number(0.0)?),
                background: Some([0, 0, 0, 25].into()),
                ..Style::default()
            }
            .into(),
            ..Props::default()
        },
    )?;
    view(
        65551,
        65536,
        Props {
            style: Style {
                grow: Some(number(1.0)?),
                shrink: Some(number(1.0)?),
                basis: points(0.0)?,
                min_height: points(0.0)?,
                ..Style::default()
            }
            .into(),
            list: Some(Box::new(ListConfig {
                axis: ListAxis::Vertical,
                extent: ListExtent::Fixed(ItemExtent::new(24.0)?),
                windowed: true,
                overscan: Some(Overscan::new(0.0)?),
                outline: false,
                reorder: false,
                row_metadata: ListMetadata::default(),
                selection: None,
            })),
            ..Props::default()
        },
    )?;
    for index in 0..256 {
        view(
            100_000 + index * 32,
            65551,
            Props {
                style: Style {
                    direction: Some(Direction::Row),
                    gap: Some(number(1.0)?),
                    ..Style::default()
                }
                .into(),
                ..Props::default()
            },
        )?;
        for column in 0..8 {
            view(
                100_001 + index * 32 + column * 3,
                100_000 + index * 32,
                Props {
                    style: Style {
                        width: points(100.0)?,
                        shrink: Some(number(0.0)?),
                        overflow: Some(Overflow::Hidden),
                        ..Style::default()
                    }
                    .into(),
                    view: ViewDeclarations {
                        table_cell: if table {
                            Some(TableCell::new(u32::try_from(column)?)?)
                        } else {
                            None
                        },
                        ..ViewDeclarations::default()
                    }
                    .into(),
                    ..Props::default()
                },
            )?;
        }
    }
    for (column, title) in [
        "Name", "Size", "Kind", "Modified", "Owner", "Status", "Location", "Version",
    ]
    .into_iter()
    .enumerate()
    {
        let text = NodeId::new(65560 + u64::try_from(column)? * 2)?;
        let raw = NodeId::new(text.get() + 1)?;
        ops.extend([
            Op::Create {
                id: text,
                kind: Kind::Text(Props::default()),
            },
            Op::Create {
                id: raw,
                kind: Kind::Raw(title.into()),
            },
            Op::Append {
                parent: text,
                child: raw,
            },
            Op::Append {
                parent: NodeId::new(65540 + u64::try_from(column)?)?,
                child: text,
            },
        ]);
    }
    // Text and raw nodes match the reconciler golden, with the same work in control.
    for index in 0..256 {
        for (column, value) in [
            "report.pdf",
            "3 KB",
            "PDF document",
            "Today",
            "Alex",
            "Ready",
            "Local",
            "v12",
        ]
        .into_iter()
        .enumerate()
        {
            let cell = 100_001 + index * 32 + u64::try_from(column)? * 3;
            ops.extend([
                Op::Create {
                    id: NodeId::new(cell + 1)?,
                    kind: Kind::Text(Props {
                        style: Style {
                            font_size: Some(number(13.0)?),
                            ..Style::default()
                        }
                        .into(),
                        ..Props::default()
                    }),
                },
                Op::Create {
                    id: NodeId::new(cell + 2)?,
                    kind: Kind::Raw(format!("{value} {index}")),
                },
                Op::Append {
                    parent: NodeId::new(cell + 1)?,
                    child: NodeId::new(cell + 2)?,
                },
                Op::Append {
                    parent: NodeId::new(cell)?,
                    child: NodeId::new(cell + 1)?,
                },
            ]);
        }
    }
    ops.push(Op::ListRows(Box::new(ListRowsRequest::new(
        NodeId::new(65551)?,
        1,
        100_000,
        vec![ListRun {
            start: 0,
            count: 256,
        }]
        .into(),
        vec![ListSplice {
            at: 0,
            remove: 0,
            insert: 100_000,
        }]
        .into(),
    )?)));
    // Core requires monotonically increasing creates; stable sorting preserves
    // every append's sibling order and leaves list_rows after all attachments.
    ops.sort_by_key(|op| match op {
        Op::Create { id, .. } => id.get(),
        _ => u64::MAX,
    });
    Ok(Batch {
        version: PROTOCOL_VERSION,
        ops,
    })
}

/// See the module documentation for `--table-only`.
fn report_tables() -> Result<()> {
    println!("table,shape,metric,median_ms,p95_ms,samples");
    for height in [600.0, 1829.0] {
        for (name, table, uniform, drag) in [
            ("control", false, false, tansy_core::DividerDrag::Adjacent),
            ("lastColumn", true, false, tansy_core::DividerDrag::Adjacent),
            ("uniform", true, true, tansy_core::DividerDrag::Adjacent),
            ("lastDrag", true, false, tansy_core::DividerDrag::Last),
        ] {
            let mut native = Headless::new()?;
            native.resize(807.0, height);
            native
                .handle()
                .submit(table_batch(native.root(), table, uniform, drag)?)?;
            native.apply_next()?;
            let body = tansy_core::NodeId::new(65551)?;
            native.scroll_node(body, 0.0, -1536.0);
            native.render_pass();
            let rows = native
                .list_window(body)
                .ok_or("missing table window")?
                .realized;
            println!("table,{name}_{height},realized_rows,{rows},{rows},1");
            let mut quiet = Vec::new();
            let mut scroll = Vec::new();
            let mut resize = Vec::new();
            for step in 0..120 {
                let work = native.table_work();
                let elapsed = native.render_pass();
                if native.table_work().cell_restyles != work.cell_restyles {
                    return Err("quiet table restyled cells".into());
                }
                if step >= 20 {
                    quiet.push(elapsed);
                }
                let before = native.frames();
                let start = Instant::now();
                if !native.scroll_node(body, 0.0, if step % 2 == 0 { -24.0 } else { 24.0 }) {
                    return Err("table body was not painted".into());
                }
                let elapsed = start.elapsed();
                if native.frames() != before + 1 {
                    return Err("scroll must draw exactly one frame".into());
                }
                if step >= 20 {
                    scroll.push(elapsed);
                }
            }
            if table {
                table_drags(&mut native, name, height, rows, drag)?;
            }
            // Resize in its own steady sequence so scroll/quiet see the same geometry.
            for step in 0..120 {
                let before = native.frames();
                let work = native.table_work();
                let start = Instant::now();
                native.resize(if step % 2 == 0 { 817.0 } else { 807.0 }, height);
                let elapsed = start.elapsed();
                if native.frames() != before + 1 {
                    return Err("resize must draw exactly one frame".into());
                }
                let expected = if !table {
                    0
                } else if uniform {
                    8 * rows
                } else {
                    rows
                };
                if native.table_work().cell_restyles - work.cell_restyles
                    != u64::try_from(expected)?
                {
                    return Err(format!("{name}: resize did not restyle {expected} cells").into());
                }
                if step >= 20 {
                    resize.push(elapsed);
                }
            }
            for (metric, samples) in [
                ("quiet", &mut quiet),
                ("scroll_step", &mut scroll),
                ("window_resize", &mut resize),
            ] {
                let (median, p95) = quantiles(samples)?;
                println!(
                    "table,{name}_{height},{metric},{median:.6},{p95:.6},{}",
                    samples.len()
                );
            }
            if !table && native.table_work() != tansy_gpui::headless::TableWork::default() {
                return Err("plain control did table work".into());
            }
        }
    }
    Ok(())
}

/// Assert bounded mirror work outside the timed region for both divider positions.
fn table_drags(
    native: &mut Headless,
    name: &str,
    height: f32,
    rows: usize,
    drag: tansy_core::DividerDrag,
) -> Result<()> {
    for divider in [0_u64, 6] {
        // Under "last" divider k trades with column 7, so columns k..=7 restyle (TB-9).
        let partner = match drag {
            tansy_core::DividerDrag::Adjacent => divider + 1,
            tansy_core::DividerDrag::Last => 7,
        };
        let expected = u64::try_from(rows)? * (partner - divider + 1);
        let pane = tansy_core::NodeId::new(65540 + divider)?;
        let bounds = native
            .painted_bounds(pane)
            .ok_or("header pane not painted")?;
        let origin = bounds.x + bounds.width;
        native.press_down((origin, 14.0));
        let mut samples = Vec::new();
        for step in 0..120 {
            let before = native.frames();
            let work = native.table_work();
            let panes: Vec<_> = (0..8)
                .map(|column| {
                    native
                        .painted_bounds(tansy_core::NodeId::new(65540 + column)?)
                        .ok_or_else(|| "missing header pane".into())
                })
                .collect::<Result<_>>()?;
            let start = Instant::now();
            native.timed_drag((origin + if step % 2 == 0 { 1.0 } else { 0.0 }, 14.0));
            let elapsed = start.elapsed();
            let restyles = native.table_work().cell_restyles - work.cell_restyles;
            if native.frames() != before + 1 || restyles != expected {
                return Err(format!(
                    "divider {divider}: expected one frame and {expected} restyles, got {} frames and {restyles}",
                    native.frames() - before
                )
                .into());
            }
            for (column, old) in panes.iter().enumerate() {
                let column = u64::try_from(column)?;
                if column == divider || column == partner {
                    continue;
                }
                let now = native
                    .painted_bounds(tansy_core::NodeId::new(65540 + column)?)
                    .ok_or("missing header pane")?;
                // Columns between a "last" pair shift in x but keep their width.
                let kept = if column > divider && column < partner {
                    (now.width - old.width).abs() < 1e-3
                } else {
                    now == *old
                };
                if !kept {
                    return Err(format!("untouched column {column} changed").into());
                }
            }
            if step >= 20 {
                samples.push(elapsed);
            }
        }
        native.release((origin, 14.0));
        let (median, p95) = quantiles(&mut samples)?;
        println!(
            "table,{name}_{height},drag_tick_{divider},{median:.6},{p95:.6},{}",
            samples.len()
        );
        println!("table,{name}_{height},drag_restyles_{divider},{expected},{expected},1");
    }
    Ok(())
}
