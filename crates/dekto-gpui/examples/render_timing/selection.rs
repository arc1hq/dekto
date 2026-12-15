//! `-- --selection-only` runs the selectable Text cost shapes (SEL-S6): quiet frames
//! over 5,000 and 20,000 Text siblings that are plain, selectable or carry a
//! `hover_style` instead; a quiet frame with a select-all of a 1 MiB, 20,000-row
//! paragraph in a `ScrollView` beside the same frame with no selection; one drag step
//! over a 100,000-line paragraph; a double click in a 1 MiB line with no spaces; and
//! Cmd+C of a 1 MiB selection. Rows are `selection,<shape>,<metric>,<median ms>,<p95
//! ms>,<samples>`; each sample includes the one frame it draws. Timing is never asserted.

use crate::bench::{Result, print_row};
use crate::drag::native_selection_list;
use crate::frames::scaled;
use crate::text_input::COMMAND;
use dekto_gpui::{headless::Headless, shapes};
use std::time::{Duration, Instant};

/// Samples per selection metric after `SELECTION_WARMUP` discarded ones.
pub(crate) const SELECTION_SAMPLES: usize = scaled(24, 3);
pub(crate) const SELECTION_WARMUP: usize = scaled(4, 1);

/// Text siblings of the quiet sibling shapes.
const SIBLINGS: [usize; 2] = scaled([5_000, 20_000], [500, 2_000]);

/// Hard lines of the select-all paragraph and of the drag paragraph; both stay taller
/// than the viewport the drag alternates within.
const SELECT_ALL_LINES: usize = scaled(20_000, 2_000);

const DRAG_LINES: usize = scaled(100_000, 5_000);

/// Bytes of the line with no spaces; the test size stays far above the 8 KiB a double
/// click may select, so the word-window gate still bounds a long word.
const UNSPACED_BYTES: usize = scaled(1 << 20, 1 << 16);

/// Logical rows of the windowed selection lists and mounted rows of the fixed ones.
const WINDOWED_SELECTION_ROWS: u32 = scaled(100_000, 10_000);

const FIXED_SELECTION_ROWS: u32 = scaled(5_000, 500);

/// A Text with one raw child; `selectable` or `hover` (an opacity overlay) on demand.
fn selection_text(
    ops: &mut Vec<dekto_core::Op>,
    next: &mut usize,
    parent: dekto_core::NodeId,
    content: String,
    selectable: bool,
    hover: bool,
) -> Result<dekto_core::NodeId> {
    let text = shapes::node(*next)?;
    let raw = shapes::node(*next + 1)?;
    *next += 2;
    let hover_style = if hover {
        dekto_core::Overlay::new(dekto_core::Style {
            opacity: Some(dekto_core::Opacity::new(0.5)?),
            ..dekto_core::Style::default()
        })
    } else {
        dekto_core::Overlay::default()
    };
    ops.extend([
        dekto_core::Op::Create {
            id: text,
            kind: dekto_core::Kind::Text(dekto_core::Props {
                selectable,
                hover_style,
                ..dekto_core::Props::default()
            }),
        },
        dekto_core::Op::Create {
            id: raw,
            kind: dekto_core::Kind::Raw(content),
        },
        dekto_core::Op::Append {
            parent: text,
            child: raw,
        },
        dekto_core::Op::Append {
            parent,
            child: text,
        },
    ]);
    Ok(text)
}

pub(crate) fn selection_commit(window: &mut Headless, ops: Vec<dekto_core::Op>) -> Result<()> {
    window.handle().submit(dekto_core::Batch {
        version: dekto_core::PROTOCOL_VERSION,
        ops,
    })?;
    window.apply_next()?;
    Ok(())
}

/// One paragraph in a window-filling vertical `ScrollView`.
fn selection_paragraph(window: &mut Headless, content: String) -> Result<dekto_core::NodeId> {
    let viewport = shapes::node(0)?;
    let mut ops = vec![
        dekto_core::Op::Create {
            id: viewport,
            kind: dekto_core::Kind::View(dekto_core::Props {
                scroll: dekto_core::Scroll::Vertical,
                style: dekto_core::Style {
                    grow: Some(dekto_core::NonNegative::new(1.0)?),
                    ..dekto_core::Style::default()
                }
                .into(),
                ..dekto_core::Props::default()
            }),
        },
        dekto_core::Op::Append {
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
    print_row(format_args!("selection,{shape},{metric}"), 4, samples)?;
    samples.clear();
    Ok(())
}

pub(crate) fn quiet_frames(window: &mut Headless) -> Vec<Duration> {
    (0..SELECTION_WARMUP + SELECTION_SAMPLES)
        .map(|_| window.render_pass())
        .collect()
}

/// The SEL-S6 shapes of the selectable Text design's cost table.
pub(crate) fn report_selection() -> Result<()> {
    println!("bench,shape,metric,median_ms,p95_ms,samples");
    report_list_selection()?;
    for count in SIBLINGS {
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
    let content = (0..SELECT_ALL_LINES)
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
    let content = (0..DRAG_LINES)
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
    let owner = selection_paragraph(&mut window, "y".repeat(UNSPACED_BYTES))?;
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
            count: WINDOWED_SELECTION_ROWS,
            windowed: true,
            realistic: false,
        },
        SelectionFixture {
            count: FIXED_SELECTION_ROWS,
            windowed: false,
            realistic: false,
        },
        SelectionFixture {
            count: WINDOWED_SELECTION_ROWS,
            windowed: true,
            realistic: true,
        },
        SelectionFixture {
            count: FIXED_SELECTION_ROWS,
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
                dekto_core::EventKind::SelectionChange(change) if event.node == list => {
                    Some(change.revision)
                }
                _ => None,
            })
            .next_back()
            .ok_or("initial row selection was not delivered")?;
        selection_commit(
            &mut window,
            vec![dekto_core::Op::SetListSelection(Box::new(
                dekto_core::ListSelectionRequest::new(list, revision, vec![].into(), None, None)?,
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
                dekto_core::EventKind::SelectionChange(change) if event.node == list
                    && change.ranges.as_ref() == [dekto_core::SelectionRange { start: 0, count }]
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
        ops.push(dekto_core::Op::Patch {
            id: parent,
            props: dekto_core::PropsPatch {
                style: dekto_core::Patch::Set(
                    dekto_core::Style {
                        direction: Some(dekto_core::Direction::Row),
                        ..dekto_core::Style::default()
                    }
                    .into(),
                ),
                ..dekto_core::PropsPatch::default()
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
                dekto_core::Op::Create {
                    id: text,
                    kind: dekto_core::Kind::Text(dekto_core::Props::default()),
                },
                dekto_core::Op::Create {
                    id: raw,
                    kind: dekto_core::Kind::Raw(content),
                },
                dekto_core::Op::Append {
                    parent: text,
                    child: raw,
                },
                dekto_core::Op::Append {
                    parent,
                    child: text,
                },
            ]);
        }
        let icon = shapes::node(first + 4)?;
        ops.extend([
            dekto_core::Op::Create {
                id: icon,
                kind: dekto_core::Kind::View(dekto_core::Props {
                    style: dekto_core::Style {
                        width: Some(dekto_core::Length::Points(dekto_core::NonNegative::new(
                            12.0,
                        )?)),
                        height: Some(dekto_core::Length::Points(dekto_core::NonNegative::new(
                            12.0,
                        )?)),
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
            },
            dekto_core::Op::Append {
                parent,
                child: icon,
            },
        ]);
    }
    selection_commit(window, ops)
}
