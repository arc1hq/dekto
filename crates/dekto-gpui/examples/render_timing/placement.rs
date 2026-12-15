//! Placement modes: positioned rows, popovers, sheets and outlines.
//!
//! `-- --position-only` mounts 10,000 rows in a scroll list, all in flow, one placed
//! absolutely, or every row absolute, and times the first mount, an unchanged frame and
//! a 37pt wheel step. Fails unless every wheel step draws exactly one frame.
//! `-- --popover-only` times quiet frames of an open popover over 5,000 and 20,000
//! siblings and over a 10,000-row windowed List with a 20-item menu, then whole frames
//! of a structural edit beside 1,000 anchored popovers. `DEKTO_POPOVER_CONTROL` set
//! skips the popover layers, for a control run.
//! `-- --sheet-only` measures frames of an open sheet over 5,000 siblings, mid-entry
//! (`fade`, the clock held 100 ms in) and after it (`quiet`).
//! `-- --outline-only` measures a 10,000-row windowed outline (levels 1 to 4, every
//! third row expandable) with its first 256 rows mounted: a `quiet` frame and a
//! `scroll` frame (a 40-point wheel step inside the mounted rows plus its frame). It
//! fails unless the native gutter placed row content.

use crate::bench::{Result, print_row};
use crate::frames::{MOUNT_WARMUP, UPDATE_WARMUP, UPDATES, WINDOWS, scaled};
use dekto_gpui::{
    headless::Headless,
    shapes::{self, Labels, Shape},
};
use std::time::{Duration, Instant};

/// Ten thousand children make accidental linear culling visible. The test count still
/// scrolls from the middle in both directions.
const POSITION_ROWS: usize = scaled(10_000, 1_000);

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
pub(crate) fn report_position() -> Result<()> {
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
            print_row(format_args!("{POSITION_ROWS},{shape},{metric}"), 3, values)?;
        }
    }
    Ok(())
}

/// Quiet popover frames and a conservative whole structural-frame validation probe.
#[expect(
    clippy::too_many_lines,
    reason = "one sequential benchmark script keeps setup outside the timed samples"
)]
pub(crate) fn report_popovers() -> Result<()> {
    use dekto_core::{
        Batch, Finite, Kind, Layer, Length, NonNegative, Op, PROTOCOL_VERSION, PopoverAlign,
        PopoverAnchor, PopoverInitialFocus, PopoverLayer, PopoverNavigation, PopoverSide, Props,
        Style,
    };
    let control = std::env::var_os("DEKTO_POPOVER_CONTROL").is_some();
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
        print_row(
            format_args!("popover,siblings_{count},quiet"),
            6,
            &mut samples,
        )?;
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
    print_row(
        format_args!("popover,windowed_10000_menu20,quiet"),
        6,
        &mut samples,
    )?;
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
    print_row(
        format_args!("popover,anchors_1000,structural_whole_frame"),
        6,
        &mut samples,
    )?;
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
pub(crate) fn report_sheets() -> Result<()> {
    use dekto_core::{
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
    print_row(format_args!("sheet,siblings_5000,fade"), 6, &mut samples)?;
    native.advance_clock(200);
    let mut samples: Vec<_> = (0..120).map(|_| native.render_pass()).skip(20).collect();
    let alpha = sheet_backdrop_alpha(&mut native).ok_or("quiet frame drew no backdrop")?;
    if (alpha - 0.6).abs() > 1e-6 {
        return Err(format!("quiet frame backdrop alpha {alpha} is not the full wash").into());
    }
    print_row(format_args!("sheet,siblings_5000,quiet"), 6, &mut samples)?;
    Ok(())
}

/// The `--outline-only` fixture: a 400-point windowed outline `list` under `root` with
/// `count` rows, the first `mounted` declared at levels 1 to 4, every third expandable.
fn outline_ops(
    root: dekto_core::NodeId,
    list: dekto_core::NodeId,
    count: u32,
    mounted: u32,
) -> Result<Vec<dekto_core::Op>> {
    use dekto_core::{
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
                focusable: true.into(),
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
                    stick_to_end: false,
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
pub(crate) fn report_outlines() -> Result<()> {
    use dekto_core::{Batch, PROTOCOL_VERSION};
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
    print_row(
        format_args!("outline,windowed_10000,quiet"),
        6,
        &mut samples,
    )?;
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
    print_row(
        format_args!("outline,windowed_10000,scroll"),
        6,
        &mut samples,
    )?;
    Ok(())
}
