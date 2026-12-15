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
//! observational and never asserted.

use crate::bench::{Result, print_row};
use crate::frames::scaled;
use dekto_gpui::headless::Headless;
use std::time::Instant;

/// Quiet, scroll, drag and resize steps per sequence, and the first `STEP_WARMUP` of
/// them, which are not recorded. Every step runs its gate, warm-up or not.
const STEPS: usize = scaled(120, 8);

const STEP_WARMUP: usize = scaled(20, 2);

/// JS Table's composition, with a bounded mounted reservoir and no JS responder.
#[expect(
    clippy::too_many_lines,
    reason = "one declarative fixture keeps the table and control differences auditable"
)]
fn table_batch(
    root: dekto_core::NodeId,
    table: bool,
    uniform: bool,
    drag: dekto_core::DividerDrag,
) -> Result<dekto_core::Batch> {
    use dekto_core::{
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
                stick_to_end: false,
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
pub(crate) fn report_tables() -> Result<()> {
    println!("table,shape,metric,median_ms,p95_ms,samples");
    for height in [600.0, 1829.0] {
        for (name, table, uniform, drag) in [
            ("control", false, false, dekto_core::DividerDrag::Adjacent),
            ("lastColumn", true, false, dekto_core::DividerDrag::Adjacent),
            ("uniform", true, true, dekto_core::DividerDrag::Adjacent),
            ("lastDrag", true, false, dekto_core::DividerDrag::Last),
        ] {
            let mut native = Headless::new()?;
            native.resize(807.0, height);
            native
                .handle()
                .submit(table_batch(native.root(), table, uniform, drag)?)?;
            native.apply_next()?;
            let body = dekto_core::NodeId::new(65551)?;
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
            for step in 0..STEPS {
                let work = native.table_work();
                let elapsed = native.render_pass();
                if native.table_work().cell_restyles != work.cell_restyles {
                    return Err("quiet table restyled cells".into());
                }
                if step >= STEP_WARMUP {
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
                if step >= STEP_WARMUP {
                    scroll.push(elapsed);
                }
            }
            if table {
                table_drags(&mut native, name, height, rows, drag)?;
            }
            // Resize in its own steady sequence so scroll/quiet see the same geometry.
            for step in 0..STEPS {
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
                if step >= STEP_WARMUP {
                    resize.push(elapsed);
                }
            }
            for (metric, samples) in [
                ("quiet", &mut quiet),
                ("scroll_step", &mut scroll),
                ("window_resize", &mut resize),
            ] {
                print_row(format_args!("table,{name}_{height},{metric}"), 6, samples)?;
            }
            if !table && native.table_work() != dekto_gpui::headless::TableWork::default() {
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
    drag: dekto_core::DividerDrag,
) -> Result<()> {
    for divider in [0_u64, 6] {
        // Under "last" divider k trades with column 7, so columns k..=7 restyle (TB-9).
        let partner = match drag {
            dekto_core::DividerDrag::Adjacent => divider + 1,
            dekto_core::DividerDrag::Last => 7,
        };
        let expected = u64::try_from(rows)? * (partner - divider + 1);
        let pane = dekto_core::NodeId::new(65540 + divider)?;
        let bounds = native
            .painted_bounds(pane)
            .ok_or("header pane not painted")?;
        let origin = bounds.x + bounds.width;
        native.press_down((origin, 14.0));
        let mut samples = Vec::new();
        for step in 0..STEPS {
            let before = native.frames();
            let work = native.table_work();
            let panes: Vec<_> = (0..8)
                .map(|column| {
                    native
                        .painted_bounds(dekto_core::NodeId::new(65540 + column)?)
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
                    .painted_bounds(dekto_core::NodeId::new(65540 + column)?)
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
            if step >= STEP_WARMUP {
                samples.push(elapsed);
            }
        }
        native.release((origin, 14.0));
        print_row(
            format_args!("table,{name}_{height},drag_tick_{divider}"),
            6,
            &mut samples,
        )?;
        println!("table,{name}_{height},drag_restyles_{divider},{expected},{expected},1");
    }
    Ok(())
}
