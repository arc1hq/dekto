//! Release CPU benchmark of the native tooltip (`docs/gpui/components/tooltip.md`):
//! `cargo run --release -p tansy-gpui --features test-support --example tooltip_timing`.
//!
//! A binary of its own so that `render_timing` stays the same code as without these
//! shapes: compiled into that binary they made unrelated rows (5k `app`
//! `text_width_update`) bimodal from build to build, which a bench must not do to the
//! rows it is compared on.
//!
//! Rows: a quiet frame over a 10k windowed List with the pointer resting on an owner
//! versus its tooltip shown; the cold show (500 ms timer, shaping, drawn frame) of a
//! 40-byte, a 4,096-byte and a 4,000-newline tooltip; and raw `shape_text` cost of the
//! newline string with only `line_clamp` versus truncated, with the test shaper and with
//! platform text. `--cost-only` reports 20k resting siblings and 1k real owner moves;
//! add `--hover-style` for the equal-region control. Timings exclude GPU presentation
//! and are never asserted.
use std::time::{Duration, Instant};
use tansy_gpui::{headless::Headless, shapes};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

/// The median and 95th percentile of `samples`, in milliseconds.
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

/// Creates a 200 x 40 tooltip owner as the root's first child, before `before` if any.
fn tooltip_owner(
    native: &Headless,
    owner: tansy_core::NodeId,
    text: &str,
    before: Option<tansy_core::NodeId>,
) -> Result<tansy_core::Batch> {
    use tansy_core::{
        Accessibility, AccessibilityText, Kind, Length, NonNegative, Op, PROTOCOL_VERSION, Props,
        Style,
    };
    let props = Props {
        style: Style {
            width: Some(Length::Points(NonNegative::new(200.0)?)),
            height: Some(Length::Points(NonNegative::new(40.0)?)),
            ..Style::default()
        }
        .into(),
        accessibility: Some(Box::new(Accessibility {
            tooltip: AccessibilityText::new(text.to_owned())?,
            ..Accessibility::default()
        })),
        ..Props::default()
    };
    let attach = match before {
        Some(before) => Op::Insert {
            parent: native.root(),
            child: owner,
            before,
        },
        None => Op::Append {
            parent: native.root(),
            child: owner,
        },
    };
    Ok(tansy_core::Batch {
        version: PROTOCOL_VERSION,
        ops: vec![
            Op::Create {
                id: owner,
                kind: Kind::View(props),
            },
            attach,
        ],
    })
}

/// The time from the pointer resting 500 ms on an owner to the frame that shows its
/// tooltip: the timer task, shaping and the drawn frame. Each sample starts cold.
fn tooltip_show_samples(native: &mut Headless, rounds: usize) -> Result<Vec<Duration>> {
    let mut samples = Vec::with_capacity(rounds);
    for round in 0..rounds + 10 {
        native.exit_pointer();
        native.advance_clock(600);
        // Alternate points so every show is a real pointer move.
        native.move_pointer((20.0 + f32::from(u8::try_from(round % 2)?), 20.0));
        native.advance_clock(499);
        let start = Instant::now();
        native.advance_clock(1);
        let elapsed = start.elapsed();
        if native.tooltip().is_none() {
            return Err("the tooltip did not show".into());
        }
        if round >= 10 {
            samples.push(elapsed);
        }
    }
    Ok(samples)
}

/// Section 6 tooltip rows: a quiet frame with a shown tooltip over a 10k windowed
/// List, the cold show of a 40-byte tooltip, the hostile 4,096-byte and 4,000-newline
/// shows, and whether GPUI's `line_clamp` alone bounds hard lines.
// One sequential benchmark script keeps setup outside the timed samples.
#[allow(clippy::too_many_lines)]
fn report_tooltips() -> Result<()> {
    println!("tooltip,text,shape,metric,median_ms,p95_ms,samples");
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
    native.handle().submit(tooltip_owner(
        &native,
        shapes::node(2_000_000)?,
        "Bold (⌘B): makes the selection bold",
        Some(list.list),
    )?)?;
    native.apply_next()?;
    for (metric, show) in [("quiet_resting", false), ("quiet_shown", true)] {
        native.exit_pointer();
        native.advance_clock(600);
        native.move_pointer((20.0, 20.0));
        if show {
            native.advance_clock(500);
            if native.tooltip().is_none() {
                return Err("the tooltip did not show".into());
            }
        }
        let mut samples: Vec<_> = (0..120).map(|_| native.render_pass()).skip(20).collect();
        let (median, p95) = quantiles(&mut samples)?;
        println!(
            "tooltip,test,windowed_10000,{metric},{median:.6},{p95:.6},{}",
            samples.len()
        );
    }
    let forty = "Bold (⌘B): makes the selection bold!!!";
    let hostile_bytes = "ab ".repeat(tansy_core::MAX_ACCESSIBILITY_TEXT_BYTES / 3);
    let hostile_lines = format!("a{}", "\n".repeat(4_000));
    for platform in [false, true] {
        for (shape, text) in [
            ("show_40b", forty),
            ("show_4096b", hostile_bytes.as_str()),
            ("show_4000_newlines", hostile_lines.as_str()),
        ] {
            let mut native = if platform {
                Headless::with_platform_text()?
            } else {
                Headless::new()?
            };
            native
                .handle()
                .submit(tooltip_owner(&native, shapes::node(1)?, text, None)?)?;
            native.apply_next()?;
            let mut samples = tooltip_show_samples(&mut native, 40)?;
            let (median, p95) = quantiles(&mut samples)?;
            let label = if platform { "platform" } else { "test" };
            println!(
                "tooltip,{label},{shape},timer_shape_draw,{median:.6},{p95:.6},{}",
                samples.len()
            );
        }
        let mut native = if platform {
            Headless::with_platform_text()?
        } else {
            Headless::new()?
        };
        let truncated = hostile_lines
            .match_indices('\n')
            .nth(19)
            .map_or(hostile_lines.as_str(), |(end, _)| {
                hostile_lines.get(..end).unwrap_or_default()
            });
        for (shape, text) in [
            ("clamp_only_4000_newlines", hostile_lines.as_str()),
            ("truncated_4000_newlines", truncated),
        ] {
            let mut samples = Vec::new();
            let mut lines = 0;
            for round in 0..30 {
                // A distinct font size per sample defeats GPUI's line layout cache.
                let size = 12.0 + f32::from(u16::try_from(round)?) / 64.0;
                let (elapsed, count) = native.read_window(|window| {
                    let runs = [gpui::TextRun {
                        len: text.len(),
                        ..gpui::TextRun::default()
                    }];
                    let start = Instant::now();
                    let count = window
                        .text_system()
                        .shape_text(
                            text.to_owned().into(),
                            gpui::px(size),
                            &runs,
                            Some(gpui::px(300.0)),
                            Some(20),
                        )
                        .map_or(0, |lines| lines.len());
                    (start.elapsed(), count)
                });
                lines = count;
                if round >= 5 {
                    samples.push(elapsed);
                }
            }
            let (median, p95) = quantiles(&mut samples)?;
            let label = if platform { "platform" } else { "test" };
            println!(
                "tooltip,{label},{shape},shape_text_lines_{lines},{median:.6},{p95:.6},{}",
                samples.len()
            );
        }
    }
    Ok(())
}

fn main() -> Result<()> {
    let arguments: Vec<_> = std::env::args().collect();
    if arguments.iter().any(|argument| argument == "--cost-only") {
        report_owner_costs(arguments.iter().any(|argument| argument == "--hover-style"))
    } else {
        report_tooltips()
    }
}

/// Equal region populations: tooltip ownership versus an inert paint hover overlay.
fn owner_cost_tree(native: &mut Headless, count: usize, hover: bool, grid: bool) -> Result<()> {
    use tansy_core::{
        Accessibility, AccessibilityText, Color, Edges, Finite, Kind, Length, NonNegative, Op,
        Overlay, Position, Props, SignedLength, Style,
    };
    let mut ops = Vec::with_capacity(count * 2);
    for index in 0..count {
        let node = shapes::node(index)?;
        let coordinate = |value: usize| -> Result<SignedLength> {
            Ok(SignedLength::Points(Finite::new(f64::from(
                u32::try_from(value)?,
            ))?))
        };
        let style = Style {
            position: Some(Position::Absolute),
            inset: Some(Edges {
                top: coordinate(if grid { index / 50 * 20 } else { 0 })?,
                left: coordinate(if grid { index % 50 * 12 } else { 0 })?,
                right: SignedLength::Auto,
                bottom: SignedLength::Auto,
            }),
            width: Some(Length::Points(NonNegative::new(10.0)?)),
            height: Some(Length::Points(NonNegative::new(18.0)?)),
            ..Style::default()
        };
        let mut props = Props {
            style: style.into(),
            ..Props::default()
        };
        if hover {
            props.hover_style = Overlay::new(Style {
                background: Some(Color::from([0, 0, 0, 255])),
                ..Style::default()
            });
        } else {
            props.accessibility = Some(Box::new(Accessibility {
                tooltip: AccessibilityText::new("12345678901234567890".to_owned())?,
                ..Accessibility::default()
            }));
        }
        ops.extend([
            Op::Create {
                id: node,
                kind: Kind::View(props),
            },
            Op::Append {
                parent: native.root(),
                child: node,
            },
        ]);
    }
    native.handle().submit(tansy_core::Batch {
        version: tansy_core::PROTOCOL_VERSION,
        ops,
    })?;
    native.apply_next()?;
    Ok(())
}

fn report_owner_costs(hover: bool) -> Result<()> {
    println!("tooltip,text,shape,metric,median_ms,p95_ms,samples");
    let label = if hover { "hover_style" } else { "tooltip" };
    let mut native = Headless::new()?;
    owner_cost_tree(&mut native, 20_000, hover, false)?;
    // Rest inside the topmost owner, without advancing the fake clock to show it.
    native.move_pointer((5.0, 5.0));
    let mut samples: Vec<_> = (0..220).map(|_| native.render_pass()).skip(20).collect();
    let (median, p95) = quantiles(&mut samples)?;
    println!(
        "tooltip,test,siblings_20000_{label},quiet_resting,{median:.6},{p95:.6},{}",
        samples.len()
    );
    drop(native);
    let mut native = Headless::new()?;
    owner_cost_tree(&mut native, 1_000, hover, true)?;
    let mut samples = Vec::with_capacity(1_000);
    for index in 0..1_020 {
        let row = index % 1_000;
        let x = f32::from(u16::try_from(row % 50 * 12 + 5)?);
        let y = f32::from(u16::try_from(row / 50 * 20 + 5)?);
        let elapsed = native.timed_move_pointer((x, y));
        if native.hovered().last().copied() != Some(shapes::node(row)?) {
            return Err("move did not change to the expected sibling".into());
        }
        if index >= 20 {
            samples.push(elapsed);
        }
    }
    let (median, p95) = quantiles(&mut samples)?;
    println!(
        "tooltip,test,siblings_1000_{label},move_dispatch,{median:.6},{p95:.6},{}",
        samples.len()
    );
    Ok(())
}
