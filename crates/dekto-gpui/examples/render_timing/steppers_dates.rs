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

use crate::bench::{Result, print_row, quantiles};
use crate::frames::scaled;
use dekto_gpui::{
    headless::Headless,
    shapes::{self, Labels, Shape},
};
use std::time::{Duration, Instant};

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
fn date_stepper(value: i32) -> dekto_core::StepperProps {
    dekto_core::StepperProps {
        date: Some(Box::new(dekto_core::DateMode { arrows: true })),
        min: f64::from(dekto_core::MIN_DAY),
        max: f64::from(dekto_core::MAX_DAY),
        default_value: Some(f64::from(value)),
        value_change: true,
        ..dekto_core::StepperProps::default()
    }
}

/// 40 rows of 25 `leaf`s under `root`, none shrinking. With 20-point leaves about 450
/// show in the 640 x 480 window and none overlap.
fn stepper_grid(root: dekto_core::NodeId, leaf: GridLeaf) -> Result<dekto_core::Batch> {
    use dekto_core::{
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
                        background: Some(
                            Color {
                                r: 236,
                                g: 236,
                                b: 236,
                                a: 255,
                            }
                            .into(),
                        ),
                        border_radius: Some(dekto_core::Corners::all(NonNegative::new(5.0)?)),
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
pub(crate) fn report_steppers() -> Result<()> {
    println!("stepper,shape,metric,median_ms,p95_ms,samples");
    for (shape, leaf) in [
        ("views_1000", GridLeaf::Plain),
        ("steppers_1000", GridLeaf::Stepper),
    ] {
        let mut native = Headless::new()?;
        native.handle().submit(stepper_grid(native.root(), leaf)?)?;
        native.apply_next()?;
        let mut samples: Vec<_> = (0..120).map(|_| native.render_pass()).skip(20).collect();
        print_row(format_args!("stepper,{shape},quiet"), 6, &mut samples)?;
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
    use dekto_core::{Batch, Kind, Op, PROTOCOL_VERSION, StepperProps};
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
                .map(dekto_core::StepperState::value)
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
        print_row(
            format_args!("stepper,held_over_siblings_5000,{metric}"),
            6,
            samples,
        )?;
    }
    Ok(())
}

/// Timed samples per key or quiet shape in `--date-keys-only` and `--calendar-keys-only`.
const KEY_SAMPLES: usize = scaled(100, 4);

/// Discarded samples before `KEY_SAMPLES`.
const KEY_WARMUP: usize = scaled(20, 2);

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
    later: dekto_gpui::headless::RenderWork,
    earlier: dekto_gpui::headless::RenderWork,
) -> dekto_gpui::headless::RenderWork {
    dekto_gpui::headless::RenderWork {
        styled: later.styled - earlier.styled,
        layout_writes: later.layout_writes - earlier.layout_writes,
        measures: later.measures - earlier.measures,
        shapes: later.shapes - earlier.shapes,
        painted: later.painted - earlier.painted,
        extent_reads: later.extent_reads - earlier.extent_reads,
        toolbar_computes: later.toolbar_computes - earlier.toolbar_computes,
    }
}

/// One key of a keyboard benchmark: dispatch plus its drawn frame, dispatch alone, and
/// the renderer work and focus visits it cost.
struct KeyFrame {
    total: Duration,
    dispatch: Duration,
    frames: u64,
    work: dekto_gpui::headless::RenderWork,
    visits: u64,
    events: Vec<dekto_core::Event>,
}

impl KeyFrame {
    /// Whether the key moved Dekto focus to `id`.
    fn focused(&self, id: dekto_core::NodeId) -> bool {
        self.events
            .iter()
            .any(|event| event.node == id && event.kind == dekto_core::EventKind::Focus)
    }
}

/// Presses `key` through GPUI dispatch and runs until parked, which draws the frame
/// the key notified. Counter reads and event draining stay outside the timing.
fn key_frame(window: &mut Headless, key: &str) -> KeyFrame {
    let (frames, work, visits) = (window.frames(), window.render_work(), window.focus_visits());
    let start = Instant::now();
    let dispatch = window.timed_key_down(key, dekto_core::Modifiers::default());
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
fn focused_stepper(date: bool) -> Result<(Headless, dekto_core::NodeId)> {
    use dekto_core::{Batch, EventKind, Kind, Modifiers, Op, PROTOCOL_VERSION, StepperProps};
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

fn stepper_value(window: &mut Headless, id: dekto_core::NodeId) -> Option<f64> {
    window.inspect(|tree| tree.stepper_state(id).map(dekto_core::StepperState::value))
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
pub(crate) fn report_date_keys() -> Result<()> {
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
    window.key("right", dekto_core::Modifiers::default(), true, false);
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
fn grid_window(cells: u16, columns: u16) -> Result<(Headless, Vec<dekto_core::NodeId>)> {
    use dekto_core::{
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
                    focusable: true.into(),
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
                        border_width: Some(dekto_core::Edges::all(NonNegative::new(1.0)?)),
                        border_color: Some(Color { a: 0, ..ring }.into()),
                        ..Style::default()
                    }
                    .into(),
                    focus_style: Overlay::new(Style {
                        border_color: Some(ring.into()),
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
    ids: &[dekto_core::NodeId],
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
pub(crate) fn report_calendar_keys() -> Result<()> {
    println!("calendar,shape,metric,median_ms,p95_ms,p99_ms,samples");
    // A month page: Tab enters cell 0; Down, Right, Up and Left walk a 2 x 2 square.
    let (mut window, ids) = grid_window(42, 7)?;
    window.key("tab", dekto_core::Modifiers::default(), true, false);
    if !window
        .take_events()
        .iter()
        .any(|event| Some(&event.node) == ids.first() && event.kind == dekto_core::EventKind::Focus)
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
        window.key(name, dekto_core::Modifiers::default(), true, false);
    }
    let mut cell = 2 * usize::from(columns) + 1;
    if !window.take_events().iter().any(|event| {
        Some(&event.node) == ids.get(cell) && event.kind == dekto_core::EventKind::Focus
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
