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

use crate::bench::{Result, print_row};
use crate::selection::{SELECTION_SAMPLES, SELECTION_WARMUP, quiet_frames, selection_commit};
use dekto_gpui::{headless::Headless, shapes};
use std::time::{Duration, Instant};

/// A 400 × 400 reorderable list of 20-point rows: `count` mounted pressable rows, or
/// a windowed list of `count` logical rows with the first 64 mounted. With `rich`, row
/// 1 holds 49 filled 2-point boxes, a 50-node subtree for the preview to paint.
fn drag_list(
    window: &mut Headless,
    count: u32,
    windowed: bool,
    rich: bool,
) -> Result<dekto_core::NodeId> {
    native_selection_list(window, count, windowed, rich, false)
}

pub(crate) fn native_selection_list(
    window: &mut Headless,
    count: u32,
    windowed: bool,
    rich: bool,
    selectable: bool,
) -> Result<dekto_core::NodeId> {
    let list = shapes::node(0)?;
    let mounted = if windowed { 64 } else { count };
    let mut ops = vec![
        dekto_core::Op::Create {
            id: list,
            kind: dekto_core::Kind::View(dekto_core::Props {
                focusable: selectable.into(),
                list: Some(Box::new(dekto_core::ListConfig {
                    outline: false,
                    reorder: !selectable,
                    selection: selectable.then_some(dekto_core::SelectionConfig {
                        mode: dekto_core::SelectionMode::Multiple,
                        allow_empty: true,
                        highlight: dekto_core::SelectionHighlight::Native,
                    }),
                    row_metadata: dekto_core::ListMetadata::default(),
                    windowed,
                    axis: dekto_core::ListAxis::Vertical,
                    extent: dekto_core::ListExtent::Fixed(dekto_core::ItemExtent::new(20.0)?),
                    overscan: None,
                    stick_to_end: false,
                })),
                style: dekto_core::Style {
                    width: Some(dekto_core::Length::Points(dekto_core::NonNegative::new(
                        400.0,
                    )?)),
                    height: Some(dekto_core::Length::Points(dekto_core::NonNegative::new(
                        400.0,
                    )?)),
                    ..dekto_core::Style::default()
                }
                .into(),
                ..dekto_core::Props::default()
            }),
        },
        dekto_core::Op::Append {
            parent: window.root(),
            child: list,
        },
    ];
    for row in 0..mounted {
        let node = shapes::node(usize::try_from(row)? + 1)?;
        ops.push(dekto_core::Op::Create {
            id: node,
            kind: dekto_core::Kind::View(dekto_core::Props {
                press: true,
                ..dekto_core::Props::default()
            }),
        });
        ops.push(dekto_core::Op::Append {
            parent: list,
            child: node,
        });
    }
    if rich {
        rich_row(&mut ops, shapes::node(2)?, usize::try_from(mounted)? + 1)?;
    }
    if windowed || selectable {
        ops.push(dekto_core::Op::ListRows(Box::new(
            dekto_core::ListRowsRequest::new(
                list,
                1,
                count,
                vec![dekto_core::ListRun {
                    start: 0,
                    count: mounted,
                }]
                .into(),
                vec![dekto_core::ListSplice {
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
fn rich_row(ops: &mut Vec<dekto_core::Op>, source: dekto_core::NodeId, first: usize) -> Result<()> {
    let points = |value: f64| -> Result<dekto_core::Length> {
        Ok(dekto_core::Length::Points(dekto_core::NonNegative::new(
            value,
        )?))
    };
    for child in 0..49 {
        let node = shapes::node(first + child)?;
        ops.push(dekto_core::Op::Create {
            id: node,
            kind: dekto_core::Kind::View(dekto_core::Props {
                style: dekto_core::Style {
                    width: Some(points(2.0)?),
                    height: Some(points(2.0)?),
                    background: Some(
                        dekto_core::Color {
                            r: 52,
                            g: 120,
                            b: 246,
                            a: 255,
                        }
                        .into(),
                    ),
                    ..dekto_core::Style::default()
                }
                .into(),
                ..dekto_core::Props::default()
            }),
        });
        ops.push(dekto_core::Op::Append {
            parent: source,
            child: node,
        });
    }
    ops.push(dekto_core::Op::Patch {
        id: source,
        props: dekto_core::PropsPatch {
            style: dekto_core::Patch::Set(
                dekto_core::Style {
                    direction: Some(dekto_core::Direction::Row),
                    gap: Some(dekto_core::NonNegative::new(1.0)?),
                    ..dekto_core::Style::default()
                }
                .into(),
            ),
            ..dekto_core::PropsPatch::default()
        },
    });
    Ok(())
}

/// The DND-R4 reorder move dispatch shapes; see the module documentation.
pub(crate) fn report_drag() -> Result<()> {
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
        print_row(
            format_args!("drag,{shape},reorder_move_dispatch"),
            4,
            &mut samples,
        )?;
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
            #[expect(clippy::float_cmp, reason = "a still list keeps its exact offset")]
            let scrolled = after.y != before.y;
            if scrolled != (metric == "autoscroll_frame") {
                return Err(format!("{shape}: {metric} scrolled {scrolled}").into());
            }
            samples.drain(..SELECTION_WARMUP);
            print_row(format_args!("drag,{shape},{metric}"), 4, &mut samples)?;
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
    print_row(
        format_args!("drag,fixed_20000_row_50,quiet_frame"),
        4,
        &mut samples,
    )?;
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
    print_row(
        format_args!("drag,fixed_20000_row_50,frame_with_preview"),
        4,
        &mut samples,
    )?;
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
fn file_drop_grid(window: &mut Headless) -> Result<dekto_core::NodeId> {
    let points = |value: f64| -> Result<dekto_core::Length> {
        Ok(dekto_core::Length::Points(dekto_core::NonNegative::new(
            value,
        )?))
    };
    let inset = |value: f32| -> Result<dekto_core::SignedLength> {
        Ok(dekto_core::SignedLength::Points(dekto_core::Finite::new(
            f64::from(value),
        )?))
    };
    let grid = shapes::node(0)?;
    let mut ops = vec![
        dekto_core::Op::Create {
            id: grid,
            kind: dekto_core::Kind::View(dekto_core::Props {
                style: dekto_core::Style {
                    width: Some(points(600.0)?),
                    height: Some(points(300.0)?),
                    shrink: Some(dekto_core::NonNegative::new(0.0)?),
                    ..dekto_core::Style::default()
                }
                .into(),
                ..dekto_core::Props::default()
            }),
        },
        dekto_core::Op::Append {
            parent: window.root(),
            child: grid,
        },
    ];
    for row in 0..FILE_TARGET_ROWS {
        for column in 0..FILE_TARGET_COLUMNS {
            let index = usize::from(row) * usize::from(FILE_TARGET_COLUMNS) + usize::from(column);
            let node = shapes::node(index + 1)?;
            ops.push(dekto_core::Op::Create {
                id: node,
                kind: dekto_core::Kind::View(dekto_core::Props {
                    style: dekto_core::Style {
                        position: Some(dekto_core::Position::Absolute),
                        inset: Some(dekto_core::Edges {
                            top: inset(f32::from(row) * FILE_TARGET_PITCH)?,
                            right: dekto_core::SignedLength::Auto,
                            bottom: dekto_core::SignedLength::Auto,
                            left: inset(f32::from(column) * FILE_TARGET_PITCH)?,
                        }),
                        width: Some(points(FILE_TARGET_SIDE)?),
                        height: Some(points(FILE_TARGET_SIDE)?),
                        background: Some(
                            dekto_core::Color {
                                r: 240,
                                g: 240,
                                b: 240,
                                a: 255,
                            }
                            .into(),
                        ),
                        ..dekto_core::Style::default()
                    }
                    .into(),
                    view: dekto_core::ViewDeclarations {
                        drop: Some(dekto_core::Drop { files: true }),
                        drop_style: dekto_core::Overlay::new(dekto_core::Style {
                            background: Some(
                                dekto_core::Color {
                                    r: 10,
                                    g: 132,
                                    b: 255,
                                    a: 255,
                                }
                                .into(),
                            ),
                            ..dekto_core::Style::default()
                        }),
                        ..dekto_core::ViewDeclarations::default()
                    }
                    .into(),
                    ..dekto_core::Props::default()
                }),
            });
            ops.push(dekto_core::Op::Append {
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
    expected: dekto_core::NodeId,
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
    let target = |column: u16, row: u16| -> Result<dekto_core::NodeId> {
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
    print_row(format_args!("drag,{shape},quiet_frame"), 4, &mut samples)?;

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
        print_row(format_args!("drag,{shape},{metric}"), 4, samples)?;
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
        print_row(format_args!("drag,{shape},{metric}"), 4, samples)?;
    }

    let mut samples = quiet_frames(&mut window);
    if window.drop_target() != Some(first_target) {
        return Err(format!("{shape}: a still frame lost the target").into());
    }
    samples.drain(..SELECTION_WARMUP);
    print_row(
        format_args!("drag,{shape},file_drag_frame"),
        4,
        &mut samples,
    )?;
    window.file_drag_exit();
    if window.drop_target().is_some() {
        return Err(format!("{shape}: the drag did not end on exit").into());
    }
    Ok(())
}
