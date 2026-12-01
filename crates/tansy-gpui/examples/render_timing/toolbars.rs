//! `-- --toolbar-only` times toolbar overflow's native pass (tb-2) on the gallery's real
//! toolbar: the ops `toolbar.ts` emits for `examples/gallery/src/gallery-toolbar.tsx`
//! (captured from a realm with a transparent 52-point titlebar and 78 points of leading
//! inset), five more items of `ToolbarItem`'s shape, and the v58 declarations tb-4 will
//! add (`toolbar` roles with Pin high and Share low, `minWidth: 0` on the bar,
//! `flexShrink: 0` on every item and the button, an 8-point minimum on the flexible
//! space, and the button as the last child: an icon-only item drawing the
//! `double_right` chevron).
//!
//! Each window mounts at 1,000 points, then resizes in 4-point steps down to 200 and
//! back, and commits the counter text eight times at 400 points (items hidden) and at
//! 1,000 (none hidden). CSV is `toolbar,metric,median_ms,p95_ms,samples`:
//! `resize_change` (a step that hides or shows members), `resize_same` (one that
//! changes nothing), `commit_crowded` and `commit_fits`. Every sample is one drawn
//! frame. Gates: each step draws exactly one frame; a resize step spends one extra
//! compute when it changes the hidden set and none otherwise; a commit spends two (a
//! probe and the final state) while items are hidden and none while every item fits,
//! and changes nothing hidden; every window hides the same members at each width, some
//! at 400 points and none at 1,000.

use crate::bench::{Result, print_row};
use crate::frames::{MOUNT_WARMUP, UPDATE_WARMUP, WINDOWS, frame, input_frame};
use std::time::Duration;
use tansy_core::NodeId;
use tansy_gpui::headless::Headless;

const BAR: u64 = 65_536;

const COUNTER_TEXT: u64 = 65_540;

/// The flexible space, a member.
const SPACE: u64 = 65_541;

/// The first item; item `index` is `FIRST_ITEM + 3 * index`, its label one and two
/// after it.
const FIRST_ITEM: u64 = 65_542;

/// Item labels, accessible names, and whether each is the toggle (Pin) or disabled
/// (Share), in child order.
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

const HEIGHT: f32 = 600.0;

/// Commits per window at each width; the first `UPDATE_WARMUP` are not recorded.
const COMMITS: usize = 8;

/// The gallery toolbar's batch with tb-4's overflow declarations.
#[expect(
    clippy::too_many_lines,
    reason = "one declarative transcription keeps the captured batch auditable"
)]
fn toolbar_batch(root: NodeId) -> Result<tansy_core::Batch> {
    use tansy_core::{
        Accessibility, AccessibilityRole, AccessibilityState, AccessibilityText, Align, Checked,
        Chevron, ChevronDirection, Color, Direction, FocusGroup, FocusGroupActivation,
        FocusGroupOrientation, FontWeight, Justify, Kind, Length, NonNegative, Op, Opacity,
        PROTOCOL_VERSION, Props, Style, TextAlign, Toolbar, ToolbarPriority, ViewDeclarations,
    };
    let number = NonNegative::new;
    let points = |value| -> Result<Option<Length>> { Ok(Some(Length::Points(number(value)?))) };
    let edges = |horizontal: f64, left: f64| -> Result<tansy_core::Edges<NonNegative>> {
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
    // Creates `id` under `parent`; IDs are created in ascending order, as React does.
    let create = |id: u64, parent: u64, kind: Kind| -> Result<[Op; 2]> {
        Ok([
            Op::Create {
                id: NodeId::new(id)?,
                kind,
            },
            Op::Append {
                parent: NodeId::new(parent)?,
                child: NodeId::new(id)?,
            },
        ])
    };
    let declared = |toolbar| {
        ViewDeclarations {
            toolbar: Some(toolbar),
            ..ViewDeclarations::default()
        }
        .into()
    };
    // `ToolbarItem`'s unified style, and its look while enabled.
    let item_style = |disabled: bool| -> Result<Style> {
        Ok(Style {
            direction: Some(Direction::Row),
            align: Some(Align::Center),
            justify: Some(Justify::Center),
            gap: Some(number(8.0)?),
            min_width: points(36.0)?,
            height: points(36.0)?,
            border_radius: Some(number(6.0)?),
            border_width: Some(number(2.0)?),
            border_color: Some(color(0, 0, 0, 0)),
            background: Some(color(0, 0, 0, 0)),
            opacity: Some(Opacity::new(if disabled { 0.2917 } else { 1.0 })?),
            padding: Some(edges(0.0, 0.0)?),
            shrink: Some(number(0.0)?),
            ..Style::default()
        })
    };
    let enabled = |props: Props| -> Props {
        Props {
            hover_style: Style {
                background: Some(color(229, 229, 234, 255)),
                ..Style::default()
            }
            .into(),
            focus_style: Style {
                border_color: Some(color(153, 202, 255, 255)),
                ..Style::default()
            }
            .into(),
            pressed_style: Style {
                background: Some(color(198, 198, 200, 255)),
                ..Style::default()
            }
            .into(),
            focusable: true,
            press: true,
            ..props
        }
    };
    let inactive = |r, g, b| -> tansy_core::Overlay {
        Style {
            color: Some(color(r, g, b, 255)),
            ..Style::default()
        }
        .into()
    };
    let text = |style: Style, inactive_style: tansy_core::Overlay, lines: bool| Props {
        style: style.into(),
        view: ViewDeclarations {
            inactive_style,
            number_of_lines: lines.then_some(std::num::NonZeroU16::MIN),
            ..ViewDeclarations::default()
        }
        .into(),
        ..Props::default()
    };
    let margin = |horizontal: f64| -> Result<tansy_core::Edges> {
        let finite = tansy_core::Finite::new;
        Ok([
            finite(0.0)?,
            finite(horizontal)?,
            finite(0.0)?,
            finite(horizontal)?,
        ]
        .into())
    };
    let mut ops = Vec::new();
    ops.extend(create(
        BAR,
        root.get(),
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
                background: Some(color(235, 230, 218, 255)),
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
    )?);
    ops.extend(create(
        65_537,
        BAR,
        Kind::Text(text(
            Style {
                font_size: Some(number(15.0)?),
                font_weight: Some(FontWeight::Bold),
                color: Some(color(29, 27, 22, 255)),
                ..Style::default()
            },
            inactive(183, 183, 183),
            false,
        )),
    )?);
    ops.extend(create(65_538, 65_537, Kind::Raw("Gallery".into()))?);
    ops.extend(create(
        COUNTER_TEXT - 1,
        BAR,
        Kind::Text(text(
            Style {
                font_size: Some(number(12.0)?),
                color: Some(color(107, 101, 86, 255)),
                ..Style::default()
            },
            inactive(183, 183, 183),
            false,
        )),
    )?);
    ops.extend(create(
        COUNTER_TEXT,
        COUNTER_TEXT - 1,
        Kind::Raw("Toolbar presses: 0".into()),
    )?);
    ops.extend(create(
        SPACE,
        BAR,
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
    )?);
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
        ops.extend(create(
            item,
            BAR,
            Kind::View(if disabled { props } else { enabled(props) }),
        )?);
        let mut label_props = text(
            Style {
                font_size: Some(number(13.0)?),
                color: Some(color(29, 29, 31, 255)),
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
        ops.extend(create(item + 1, item, Kind::Text(label_props))?);
        ops.extend(create(item + 2, item + 1, Kind::Raw(label.into()))?);
    }
    ops.extend(create(
        BUTTON,
        BAR,
        Kind::View(enabled(Props {
            style: item_style(false)?.into(),
            accessibility: accessibility(
                AccessibilityRole::Button,
                "More toolbar items",
                AccessibilityState {
                    expanded: Some(false),
                    ..AccessibilityState::default()
                },
            )?,
            view: ViewDeclarations {
                toolbar: Some(Toolbar::Overflow),
                chevron: Some(Chevron {
                    direction: ChevronDirection::DoubleRight,
                    color: color(60, 60, 67, 255),
                }),
                ..ViewDeclarations::default()
            }
            .into(),
            ..Props::default()
        })),
    )?);
    Ok(tansy_core::Batch {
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
    sweep: Vec<(u16, Vec<u64>)>,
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
        window.handle().submit(tansy_core::Batch {
            version: tansy_core::PROTOCOL_VERSION,
            ops: vec![tansy_core::Op::Text {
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

fn measure() -> Result<Samples> {
    let mut samples = Samples::default();
    let widths: Vec<u16> = (50..=250)
        .rev()
        .chain(50..=250)
        .map(|step| step * 4)
        .collect();
    for window_index in 0..WINDOWS {
        let record = window_index >= MOUNT_WARMUP;
        let mut window = Headless::new()?;
        window.resize(1_000.0, HEIGHT);
        window.handle().submit(toolbar_batch(window.root())?)?;
        frame(&mut window)?;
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
        commits(&mut window, 400, 2, record, &mut samples.commit_crowded)?;
        commits(&mut window, 1_000, 0, record, &mut samples.commit_fits)?;
    }
    let crowded = samples
        .sweep
        .iter()
        .find(|(width, _)| *width == 400)
        .is_some_and(|(_, hidden)| !hidden.contains(&BUTTON) && !hidden.is_empty());
    if !crowded {
        return Err("400 points must hide some items".into());
    }
    Ok(samples)
}

/// See the module documentation for `--toolbar-only`.
pub(crate) fn report_toolbars() -> Result<()> {
    let mut samples = measure()?;
    println!("toolbar,metric,median_ms,p95_ms,samples");
    for (metric, frames) in [
        ("resize_change", &mut samples.resize_change),
        ("resize_same", &mut samples.resize_same),
        ("commit_crowded", &mut samples.commit_crowded),
        ("commit_fits", &mut samples.commit_fits),
    ] {
        print_row(format_args!("toolbar,{metric}"), 3, frames)?;
    }
    Ok(())
}
