//! `-- --toolbar-only` times toolbar overflow's native pass (tb-2) on the batch tb-4's
//! `toolbar.ts` emits for the gallery's toolbar (`examples/gallery/src/gallery-toolbar.tsx`)
//! with five more items of the same shape and two priorities (Pin high, Share low):
//! captured from a realm with a transparent 52-point titlebar and 78 points of leading
//! inset and transcribed op by op, in React's order (each node created before its
//! children, appended to its parent after them, the bar to the root last). It carries
//! the overflow declarations, `minWidth: 0` on the bar, `flexShrink: 0` on the items,
//! the flexible space's 8-point minimum, and the round 38-point » button with the
//! `double_right` chevron and tb-7's auto left margin as the bar's last child.
//!
//! Each window mounts at 1,000 points, then resizes in 4-point steps down to 200 and
//! back, and commits the counter text eight times at 400 points (items hidden) and at
//! 1,000 (none hidden). Two more windows put the bar beside other content, at 400
//! points where it hides items, because every commit while a bar hides something costs
//! it a probe and a final compute, wherever the commit lands:
//! - a gallery-sized tree (`shapes::Shape::App`, about 5,000 nodes) below the bar, with
//!   the same counter commits at 400 and 1,000 points;
//! - a windowed native list below the bar, scrolled one 1,200-point wheel step (two
//!   viewports) at a time, each step's coalesced range requests answered by the scripted
//!   responder with the row-mount commits JS would send.
//!
//! CSV is `toolbar,metric,median_ms,p95_ms,samples`: `resize_change` (a step that hides
//! or shows members), `resize_same` (one that changes nothing), `commit_crowded`,
//! `commit_fits`, `commit_crowded_tree`, `commit_fits_tree`, `list_wheel` (a wheel
//! frame) and `list_mount_crowded` (a row-mount commit). Every sample is one drawn
//! frame. Gates: each step draws exactly one frame; a resize step spends one extra
//! compute when it changes the hidden set and none otherwise; a commit, a row mount
//! included, spends two (a probe and the final state) while items are hidden and none
//! while every item fits, and changes nothing hidden; a wheel frame and a list
//! continuation frame spend none; every wheel step is answered with at least one row
//! mount; every window hides the same members at each width, some at 400 points and
//! none at 1,000.

use crate::bench::{Result, print_row};
use crate::frames::{MOUNT_WARMUP, UPDATE_WARMUP, WINDOWS, frame, input_frame, scaled};
use crate::list_windowed::{MAX_SETTLE_FRAMES, WINDOWED_EXTENT};
use dekto_core::NodeId;
use dekto_gpui::{headless::Headless, shapes};
use std::time::Duration;

const BAR: u64 = 65_536;

const COUNTER_TEXT: u64 = 65_540;

/// The flexible space, a member.
const SPACE: u64 = 65_541;

/// The first item; item `index` is `FIRST_ITEM + 3 * index`, its label one and two
/// after it.
const FIRST_ITEM: u64 = 65_542;

/// Item labels and accessible names, in child order.
const ITEMS: [(&str, &str); 8] = [
    ("Count", "Count a toolbar press"),
    ("Pin", "Pin the gallery toolbar"),
    ("Share", "Share gallery"),
    ("Bold", "Bold"),
    ("Italic", "Italic"),
    ("Underline", "Underline"),
    ("Align", "Align"),
    ("Comment", "Comment"),
];

const BUTTON: u64 = FIRST_ITEM + 3 * 8;

/// The first identity offset (`shapes::node`) after the toolbar's, for the content
/// beside it.
const CONTENT_BASE: usize = 64;

/// Nodes of the gallery-sized tree: the gallery mounts about 5,000.
const TREE_NODES: usize = scaled(5_000, 400);

/// Logical rows of the windowed list, and its wheel steps per window: two viewports
/// each, past the mounted window and its overscan, so every step mounts rows.
const LIST_ROWS: u32 = scaled(10_000, 600);
const LIST_STEPS: usize = scaled(40, 4);
const LIST_STEP: f32 = 1_200.0;

/// A width where the bar hides items, and one where every item fits.
const CROWDED: u16 = 400;
const ROOMY: u16 = 1_000;

const HEIGHT: f32 = 600.0;

/// Commits per window at each width; the first `UPDATE_WARMUP` are not recorded.
const COMMITS: usize = 8;

/// The gallery toolbar's batch as tb-4's `toolbar.ts` emits it.
#[expect(
    clippy::too_many_lines,
    reason = "one declarative transcription keeps the captured batch auditable"
)]
fn toolbar_batch(root: NodeId) -> Result<dekto_core::Batch> {
    use dekto_core::{
        Accessibility, AccessibilityRole, AccessibilityState, AccessibilityText, Align, Checked,
        Chevron, ChevronDirection, Color, Direction, FocusGroup, FocusGroupActivation,
        FocusGroupOrientation, FontWeight, Justify, Kind, Length, NonNegative, Op, Opacity,
        PROTOCOL_VERSION, Props, Style, TextAlign, Toolbar, ToolbarPriority, ViewDeclarations,
    };
    let number = NonNegative::new;
    let points = |value| -> Result<Option<Length>> { Ok(Some(Length::Points(number(value)?))) };
    let edges = |horizontal: f64, left: f64| -> Result<dekto_core::Edges<NonNegative>> {
        Ok([
            number(0.0)?,
            number(horizontal)?,
            number(0.0)?,
            number(left)?,
        ]
        .into())
    };
    let color = |r, g, b, a| Color { r, g, b, a };
    let accessibility = |role, label: &str, state| -> Result<Option<Box<Accessibility>>> {
        Ok(Some(Box::new(Accessibility {
            role: Some(role),
            label: AccessibilityText::new(label.into())?,
            state,
            ..Accessibility::default()
        })))
    };
    let id = NodeId::new;
    let create = |node: u64, kind: Kind| -> Result<Op> {
        Ok(Op::Create {
            id: id(node)?,
            kind,
        })
    };
    let append = |parent: u64, child: u64| -> Result<Op> {
        Ok(Op::Append {
            parent: id(parent)?,
            child: id(child)?,
        })
    };
    let declared = |toolbar| {
        ViewDeclarations {
            toolbar: Some(toolbar),
            ..ViewDeclarations::default()
        }
        .into()
    };
    // The hover, focus and pressed looks `toolbar.ts` gives an enabled item and the ».
    let interactive = |props: Props| -> Props {
        Props {
            hover_style: Style {
                background: Some(color(229, 229, 234, 255).into()),
                ..Style::default()
            }
            .into(),
            focus_style: Style {
                border_color: Some(color(153, 202, 255, 255).into()),
                ..Style::default()
            }
            .into(),
            pressed_style: Style {
                background: Some(color(198, 198, 200, 255).into()),
                ..Style::default()
            }
            .into(),
            focusable: true.into(),
            press: true,
            ..props
        }
    };
    // `ToolbarItem`'s unified style in an overflowing bar.
    let item_style = |disabled: bool| -> Result<Style> {
        Ok(Style {
            direction: Some(Direction::Row),
            align: Some(Align::Center),
            justify: Some(Justify::Center),
            gap: Some(number(8.0)?),
            min_width: points(36.0)?,
            height: points(36.0)?,
            border_radius: Some(dekto_core::Corners::all(number(6.0)?)),
            border_width: Some(dekto_core::Edges::all(number(2.0)?)),
            border_color: Some(color(0, 0, 0, 0).into()),
            background: Some(color(0, 0, 0, 0).into()),
            opacity: Some(Opacity::new(if disabled { 0.2917 } else { 1.0 })?),
            padding: Some(edges(0.0, 0.0)?),
            shrink: Some(number(0.0)?),
            ..Style::default()
        })
    };
    let inactive = |r, g, b| -> dekto_core::Overlay {
        Style {
            color: Some(color(r, g, b, 255).into()),
            ..Style::default()
        }
        .into()
    };
    let text = |style: Style, inactive_style: dekto_core::Overlay, lines: bool| Props {
        style: style.into(),
        view: ViewDeclarations {
            inactive_style,
            number_of_lines: lines.then_some(std::num::NonZeroU16::MIN),
            ..ViewDeclarations::default()
        }
        .into(),
        ..Props::default()
    };
    let margin = |horizontal: f64| -> Result<dekto_core::Edges<dekto_core::MarginEdge>> {
        let points = |value| dekto_core::Finite::new(value).map(dekto_core::MarginEdge::from);
        Ok([
            points(0.0)?,
            points(horizontal)?,
            points(0.0)?,
            points(horizontal)?,
        ]
        .into())
    };
    // The » takes the slack before it while it shows (tb-7).
    let auto_left: dekto_core::Edges<dekto_core::MarginEdge> = {
        let zero = dekto_core::MarginEdge::from(dekto_core::Finite::new(0.0)?);
        [zero, zero, zero, dekto_core::MarginEdge::Auto].into()
    };
    let mut ops = vec![create(
        BAR,
        Kind::View(Props {
            focus_group: Some(FocusGroup::new(
                FocusGroupOrientation::Horizontal,
                false,
                FocusGroupActivation::Manual,
            )),
            style: Style {
                direction: Some(Direction::Row),
                align: Some(Align::Center),
                gap: Some(number(8.0)?),
                min_height: points(52.0)?,
                min_width: points(0.0)?,
                background: Some(color(235, 230, 218, 255).into()),
                padding: Some(edges(8.0, 78.0)?),
                ..Style::default()
            }
            .into(),
            accessibility: accessibility(
                AccessibilityRole::Toolbar,
                "Gallery toolbar",
                AccessibilityState::default(),
            )?,
            view: ViewDeclarations {
                window_drag: true,
                toolbar: Some(Toolbar::Bar),
                ..ViewDeclarations::default()
            }
            .into(),
            ..Props::default()
        }),
    )?];
    for (node, size, weight, ink, raw) in [
        (
            65_537,
            15.0,
            Some(FontWeight::Bold),
            (29, 27, 22),
            "Gallery",
        ),
        (65_539, 12.0, None, (107, 101, 86), "Toolbar presses: 0"),
    ] {
        ops.extend([
            create(
                node,
                Kind::Text(text(
                    Style {
                        font_size: Some(number(size)?),
                        font_weight: weight,
                        color: Some(color(ink.0, ink.1, ink.2, 255).into()),
                        ..Style::default()
                    },
                    inactive(183, 183, 183),
                    false,
                )),
            )?,
            create(node + 1, Kind::Raw(raw.into()))?,
            append(node, node + 1)?,
            append(BAR, node)?,
        ]);
    }
    ops.extend([
        create(
            SPACE,
            Kind::View(Props {
                style: Style {
                    grow: Some(number(1.0)?),
                    min_width: points(8.0)?,
                    ..Style::default()
                }
                .into(),
                view: declared(Toolbar::Space),
                ..Props::default()
            }),
        )?,
        append(BAR, SPACE)?,
    ]);
    for (index, (label, name)) in (0_u64..).zip(ITEMS) {
        let item = FIRST_ITEM + 3 * index;
        let disabled = index == 2;
        let priority = match index {
            1 => ToolbarPriority::High,
            2 => ToolbarPriority::Low,
            _ => ToolbarPriority::Standard,
        };
        let state = AccessibilityState {
            disabled,
            checked: (index == 1).then_some(Checked::False),
            ..AccessibilityState::default()
        };
        let props = Props {
            style: item_style(disabled)?.into(),
            accessibility: accessibility(AccessibilityRole::Button, name, state)?,
            view: declared(Toolbar::Item { priority }),
            ..Props::default()
        };
        let mut label_props = text(
            Style {
                font_size: Some(number(13.0)?),
                color: Some(color(29, 29, 31, 255).into()),
                max_width: Some(Length::Percent(number(100.0)?)),
                text_align: Some(TextAlign::Center),
                margin: Some(margin(8.0)?),
                ..Style::default()
            },
            inactive(178, 178, 178),
            true,
        );
        label_props.accessibility = Some(Box::new(Accessibility {
            hidden: true,
            ..Accessibility::default()
        }));
        ops.extend([
            create(
                item,
                Kind::View(if disabled { props } else { interactive(props) }),
            )?,
            create(item + 1, Kind::Text(label_props))?,
            create(item + 2, Kind::Raw(label.into()))?,
            append(item + 1, item + 2)?,
            append(item, item + 1)?,
            append(BAR, item)?,
        ]);
    }
    ops.extend([
        create(
            BUTTON,
            Kind::View(interactive(Props {
                style: Style {
                    width: points(38.0)?,
                    height: points(38.0)?,
                    border_radius: Some(dekto_core::Corners::all(number(19.0)?)),
                    border_width: Some(dekto_core::Edges::all(number(2.0)?)),
                    border_color: Some(color(0, 0, 0, 0).into()),
                    background: Some(color(0, 0, 0, 0).into()),
                    shrink: Some(number(0.0)?),
                    margin: Some(auto_left),
                    ..Style::default()
                }
                .into(),
                accessibility: accessibility(
                    AccessibilityRole::Button,
                    "more toolbar items",
                    AccessibilityState {
                        expanded: Some(false),
                        ..AccessibilityState::default()
                    },
                )?,
                view: ViewDeclarations {
                    toolbar: Some(Toolbar::Overflow),
                    chevron: Some(Chevron {
                        direction: ChevronDirection::DoubleRight,
                        color: color(111, 111, 111, 255).into(),
                        inactive_color: Some(color(181, 181, 181, 255).into()),
                    }),
                    ..ViewDeclarations::default()
                }
                .into(),
                ..Props::default()
            })),
        )?,
        append(BAR, BUTTON)?,
        append(root.get(), BAR)?,
    ]);
    Ok(dekto_core::Batch {
        version: PROTOCOL_VERSION,
        ops,
    })
}

/// The members and the button the latest frame did not paint.
fn hidden(window: &mut Headless) -> Result<Vec<u64>> {
    let mut hidden = Vec::new();
    let members = (0..8).map(|index| FIRST_ITEM + 3 * index);
    for node in [SPACE].into_iter().chain(members).chain([BUTTON]) {
        if window.painted_bounds(NodeId::new(node)?).is_none() {
            hidden.push(node);
        }
    }
    Ok(hidden)
}

/// The extra computes toolbar decisions spent since the window opened.
fn computes(window: &mut Headless) -> u64 {
    window.render_work().toolbar_computes
}

/// Frames of each metric, and the hidden set at each swept width.
#[derive(Default)]
struct Samples {
    resize_change: Vec<Duration>,
    resize_same: Vec<Duration>,
    commit_crowded: Vec<Duration>,
    commit_fits: Vec<Duration>,
    commit_crowded_tree: Vec<Duration>,
    commit_fits_tree: Vec<Duration>,
    list_wheel: Vec<Duration>,
    list_mount_crowded: Vec<Duration>,
    sweep: Vec<(u16, Vec<u64>)>,
}

/// A window `width` points wide showing the toolbar.
fn toolbar_window(width: u16) -> Result<Headless> {
    let mut window = Headless::new()?;
    window.resize(f32::from(width), HEIGHT);
    window.handle().submit(toolbar_batch(window.root())?)?;
    frame(&mut window)?;
    Ok(window)
}

/// Commits the counter text `COMMITS` times at `width` and checks each costs `cost`
/// extra computes and hides nothing new.
fn commits(
    window: &mut Headless,
    width: u16,
    cost: u64,
    record: bool,
    samples: &mut Vec<Duration>,
) -> Result<()> {
    window.resize(f32::from(width), HEIGHT);
    let before = hidden(window)?;
    for commit in 0..COMMITS {
        window.handle().submit(dekto_core::Batch {
            version: dekto_core::PROTOCOL_VERSION,
            ops: vec![dekto_core::Op::Text {
                id: NodeId::new(COUNTER_TEXT)?,
                text: format!("Toolbar presses: {}", 1 + commit % 2),
            }],
        })?;
        let spent = computes(window);
        let elapsed = frame(window)?;
        if computes(window) - spent != cost || hidden(window)? != before {
            return Err(format!("a commit at {width} points must cost {cost} computes").into());
        }
        if record && commit >= UPDATE_WARMUP {
            samples.push(elapsed);
        }
    }
    Ok(())
}

/// Whether `hidden` conceals some items but not the button, as a crowded bar does.
fn crowded(hidden: &[u64]) -> bool {
    !hidden.contains(&BUTTON) && !hidden.is_empty()
}

fn measure(samples: &mut Samples) -> Result<()> {
    let widths: Vec<u16> = (50..=250)
        .rev()
        .chain(50..=250)
        .map(|step| step * 4)
        .collect();
    for window_index in 0..WINDOWS {
        let record = window_index >= MOUNT_WARMUP;
        let mut window = toolbar_window(ROOMY)?;
        let mut previous = hidden(&mut window)?;
        if previous != [BUTTON] {
            return Err("every item fits 1,000 points".into());
        }
        let mut sweep = Vec::new();
        for &width in &widths {
            let spent = computes(&mut window);
            let elapsed = input_frame(&mut window, |window| {
                window.resize(f32::from(width), HEIGHT);
            })?;
            let now = hidden(&mut window)?;
            let changed = now != previous;
            if computes(&mut window) - spent != u64::from(changed) {
                return Err(format!("a resize to {width} points spent the wrong computes").into());
            }
            if record {
                if changed {
                    samples.resize_change.push(elapsed);
                } else {
                    samples.resize_same.push(elapsed);
                }
            }
            sweep.push((width, now.clone()));
            previous = now;
        }
        if samples.sweep.is_empty() {
            samples.sweep = sweep;
        } else if samples.sweep != sweep {
            return Err("windows hid different members at the same width".into());
        }
        commits(&mut window, CROWDED, 2, record, &mut samples.commit_crowded)?;
        commits(&mut window, ROOMY, 0, record, &mut samples.commit_fits)?;
    }
    let at_crowded = samples
        .sweep
        .iter()
        .find(|(width, _)| *width == CROWDED)
        .is_some_and(|(_, hidden)| crowded(hidden));
    if !at_crowded {
        return Err("400 points must hide some items".into());
    }
    Ok(())
}

/// The counter commits again, with a gallery-sized tree below the bar: the probe and
/// the final compute are root computes, which Taffy serves from the tree's caches.
fn measure_tree(samples: &mut Samples) -> Result<()> {
    for window_index in 0..WINDOWS {
        let record = window_index >= MOUNT_WARMUP;
        let mut window = toolbar_window(ROOMY)?;
        let tree = shapes::mount_from(
            shapes::Shape::App,
            TREE_NODES,
            window.root(),
            shapes::Labels::Repeated,
            CONTENT_BASE,
        )?;
        window.handle().submit(tree.batch)?;
        frame(&mut window)?;
        commits(
            &mut window,
            CROWDED,
            2,
            record,
            &mut samples.commit_crowded_tree,
        )?;
        if !crowded(&hidden(&mut window)?) {
            return Err("the bar beside the tree must hide some items at 400 points".into());
        }
        commits(&mut window, ROOMY, 0, record, &mut samples.commit_fits_tree)?;
    }
    Ok(())
}

/// Answers the list's posted range requests and runs the frames it asks for until
/// neither is left. Each answer is one row-mount commit that must cost the crowded bar
/// a probe and a final compute and hide nothing new; a continuation frame must cost it
/// nothing. Returns the commits applied.
fn settle_list(
    window: &mut Headless,
    responder: &mut shapes::WindowedResponder,
    record: bool,
    samples: &mut Samples,
) -> Result<usize> {
    let before = hidden(window)?;
    let mut answered = 0;
    for _ in 0..MAX_SETTLE_FRAMES {
        responder.observe(&window.take_events());
        if let Some(batch) = responder.answer()? {
            window.handle().submit(batch)?;
            let spent = computes(window);
            let elapsed = frame(window)?;
            if computes(window) - spent != 2 || hidden(window)? != before {
                return Err(
                    "a row mount under a crowded bar must cost exactly two computes".into(),
                );
            }
            if record {
                samples.list_mount_crowded.push(elapsed);
            }
            answered += 1;
            continue;
        }
        let spent = computes(window);
        if window.next_frame() == 0 && !responder.pending() {
            let events = window.take_events();
            if events.is_empty() {
                return Ok(answered);
            }
            responder.observe(&events);
        }
        if computes(window) != spent {
            return Err("a list frame without a commit must not decide the bar".into());
        }
    }
    Err(format!("the list did not settle within {MAX_SETTLE_FRAMES} frames").into())
}

/// A windowed list below the crowded bar, scrolled a step at a time; every coalesced
/// row-mount commit makes the bar stale (commit staleness is coarse, DESIGN §3.1).
fn measure_list(samples: &mut Samples) -> Result<()> {
    for window_index in 0..WINDOWS {
        let record = window_index >= MOUNT_WARMUP;
        let mut window = toolbar_window(CROWDED)?;
        if !crowded(&hidden(&mut window)?) {
            return Err("the bar above the list must hide some items at 400 points".into());
        }
        let [mut list]: [shapes::WindowedList; 1] = shapes::windowed_lists(
            LIST_ROWS,
            1,
            window.root(),
            CONTENT_BASE,
            shapes::WindowedExtent::Fixed(WINDOWED_EXTENT),
        )?
        .try_into()
        .map_err(|_| "one windowed list")?;
        window.handle().submit(list.batch.clone())?;
        frame(&mut window)?;
        if settle_list(&mut window, &mut list.responder, false, samples)? == 0 {
            return Err("the list's first window must be mounted".into());
        }
        for _ in 0..LIST_STEPS {
            let spent = computes(&mut window);
            let elapsed = input_frame(&mut window, |window| {
                window.scroll_node(list.list, 0.0, -LIST_STEP);
            })?;
            if computes(&mut window) != spent {
                return Err("a wheel frame must not decide the bar".into());
            }
            if record {
                samples.list_wheel.push(elapsed);
            }
            if settle_list(&mut window, &mut list.responder, record, samples)? == 0 {
                return Err("every wheel step must mount rows".into());
            }
        }
    }
    Ok(())
}

/// See the module documentation for `--toolbar-only`.
pub(crate) fn report_toolbars() -> Result<()> {
    let mut samples = Samples::default();
    measure(&mut samples)?;
    measure_tree(&mut samples)?;
    measure_list(&mut samples)?;
    println!("toolbar,metric,median_ms,p95_ms,samples");
    for (metric, frames) in [
        ("resize_change", &mut samples.resize_change),
        ("resize_same", &mut samples.resize_same),
        ("commit_crowded", &mut samples.commit_crowded),
        ("commit_fits", &mut samples.commit_fits),
        ("commit_crowded_tree", &mut samples.commit_crowded_tree),
        ("commit_fits_tree", &mut samples.commit_fits_tree),
        ("list_wheel", &mut samples.list_wheel),
        ("list_mount_crowded", &mut samples.list_mount_crowded),
    ] {
        print_row(format_args!("toolbar,{metric}"), 3, frames)?;
    }
    Ok(())
}
