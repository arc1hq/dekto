//! Menu and Picker modes; rows are `shape,items,metric,median_ms,p95_ms,samples` (and
//! `menu_open`, `menu_mount` and `picker` tables of the same form).
//!
//! `-- --menu-keys-only` times one production Down or Up key dispatch in a 1,000-item
//! menu popover, excluding the reveal frame it requests; `--menu-typeahead-only` types ahead
//! instead, and `--menu-typeahead-text-only` does so over items whose label is a Text
//! child rather than a declared accessibility label. `-- --menu-open-only` times the
//! commit that unhides a 1,000-item menu with its last item checked, and the one frame
//! that reveals it, beside the same menu with the default initial focus (`first`).
//! `-- --menu-mount-only` times one atomic batch that creates the menu and its first
//! frame, and fails unless that draws exactly one frame with the menu placed.
//! `-- --picker-only` alternates three Picker-shaped forms of fifty controls over five
//! rounds: quiet frames, accessibility snapshots (which must rebuild) and the first
//! frame of an opened menu, which must draw exactly one placed frame.
use crate::bench::{Result, print_row};
use crate::frames::scaled;
use dekto_gpui::{headless::Headless, shapes};
use std::time::Instant;

/// Isolates native dispatch from the reveal/layout/paint frame it requests.
fn menu_key_window(text_children: bool) -> Result<Headless> {
    use dekto_core::{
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
                focusable: true.into(),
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
        let label = dekto_core::AccessibilityText::new(format!("Item {index}"))?;
        ops.extend([
            Op::Create {
                id: item,
                kind: Kind::View(Props {
                    focusable: true.into(),
                    press: true,
                    accessibility: (!text_children).then(|| {
                        Box::new(dekto_core::Accessibility {
                            label: label.clone(),
                            ..dekto_core::Accessibility::default()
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
    ops: &mut Vec<dekto_core::Op>,
    item: dekto_core::NodeId,
    index: usize,
) -> Result<()> {
    use dekto_core::{Kind, Op, Props};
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
pub(crate) fn report_menu_keys(type_ahead: bool, text_children: bool) -> Result<()> {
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
        let elapsed = native.timed_key_down(name, dekto_core::Modifiers::default());
        native.take_events();
        if index >= 200 {
            samples.push(elapsed);
        }
    }
    let shape = if text_children {
        "menu_typeahead_text"
    } else if type_ahead {
        "menu_typeahead"
    } else {
        "menu_keys"
    };
    println!("shape,items,metric,median_ms,p95_ms,samples");
    print_row(
        format_args!("{shape},1000,native_dispatch"),
        6,
        &mut samples,
    )?;
    Ok(())
}

/// A hidden 1,000-item menu-navigation popover over a `ScrollView`, last item checked.
fn menu_open_ops(
    root: dekto_core::NodeId,
    initial_focus: dekto_core::PopoverInitialFocus,
    items: usize,
) -> Result<Vec<dekto_core::Op>> {
    use dekto_core::{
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
                focusable: true.into(),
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
                    focusable: true.into(),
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
pub(crate) fn report_menu_open() -> Result<()> {
    use dekto_core::{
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
                    (event.kind == dekto_core::EventKind::Focus)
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
        print_row(
            format_args!("menu_open,{ITEMS},{name},open"),
            6,
            &mut samples,
        )?;
        // The open's focus target, as an item index, so a run shows which rule applied.
        let focused = focused.ok_or("the open focused nothing")?;
        println!("menu_open,{ITEMS},{name},focused_item,{focused},{focused},1");
    }
    Ok(())
}

/// Fresh creates, one atomic batch and exactly one first frame, rather than an unhide.
pub(crate) fn report_menu_mount() -> Result<()> {
    use dekto_core::{Batch, Kind, Op, PROTOCOL_VERSION, PopoverInitialFocus, Props};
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
    println!("menu_mount,items,metric,median_ms,p95_ms,samples");
    print_row(
        format_args!("menu_mount,{ITEMS},apply_first_frame"),
        6,
        &mut samples,
    )?;
    Ok(())
}

/// Native costs of Picker-shaped controls, alternating paired controls in one binary.
/// Rounds of `--picker-only`; each starts with a different shape of three, so the test
/// count still starts once with each.
const PICKER_ROUNDS: usize = scaled(5, 3);

/// Quiet frames and snapshots per Picker form, and the first `PICKER_WARMUP` of them,
/// which are not recorded. Every sample runs the rebuild gate.
const PICKER_SAMPLES: usize = scaled(220, 6);

const PICKER_WARMUP: usize = scaled(20, 2);

/// Fresh windows per open Picker size, and the first `OPEN_WARMUP` of them, which are
/// not recorded. Every window runs the placed-frame gate.
const OPEN_SAMPLES: usize = scaled(40, 3);

const OPEN_WARMUP: usize = scaled(8, 1);

pub(crate) fn report_pickers() -> Result<()> {
    use dekto_core::{Batch, PROTOCOL_VERSION};
    println!("picker,round,shape,metric,median_ms,p95_ms,samples");
    for round in 0..PICKER_ROUNDS {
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
            harness.apply(picker_form(dekto_core::NodeId::new(0)?, shape)?)?;
            for sample in 0..PICKER_SAMPLES {
                let frame = native.render_pass();
                harness.apply(shapes::relabel(
                    shapes::node(103)?,
                    if sample % 2 == 0 { "Medium" } else { "Medium " },
                ))?;
                let snapshot = harness.publish(true);
                if snapshot.builds != 1 {
                    return Err("Picker snapshot sample must rebuild".into());
                }
                if sample >= PICKER_WARMUP {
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
                print_row(format_args!("picker,{round},{name},{metric}"), 6, samples)?;
            }
        }
        for items in [20, 250, 1_000] {
            let mut samples = Vec::new();
            for sample in 0..OPEN_SAMPLES {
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
                if sample >= OPEN_WARMUP {
                    samples.push(elapsed);
                }
            }
            print_row(
                format_args!("picker,{round},open{items},apply_first_frame"),
                6,
                &mut samples,
            )?;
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
#[expect(
    clippy::too_many_lines,
    reason = "the paired controls stay one linear op script so their topology is reviewable"
)]
fn picker_form(root: dekto_core::NodeId, shape: PickerShape) -> Result<dekto_core::Batch> {
    use dekto_core::{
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
            label: dekto_core::AccessibilityText::new(format!("Control {index}"))?,
            value: if picker {
                Some(AccessibilityValue::text(
                    dekto_core::AccessibilityText::new("Medium".into())?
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
                    focusable: true.into(),
                    press: true,
                    style: Style {
                        height: Some(Length::Points(NonNegative::new(24.0)?)),
                        width: Some(Length::Points(NonNegative::new(120.0)?)),
                        position: Some(dekto_core::Position::Absolute),
                        inset: Some(
                            [
                                dekto_core::SignedLength::Points(dekto_core::Finite::new(
                                    f64::from(u32::try_from(index / 5)?) * 32.0,
                                )?),
                                dekto_core::SignedLength::Auto,
                                dekto_core::SignedLength::Auto,
                                dekto_core::SignedLength::Points(dekto_core::Finite::new(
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
    ops: &mut Vec<dekto_core::Op>,
    item: dekto_core::NodeId,
    index: usize,
) -> Result<()> {
    use dekto_core::{Kind, Op, Props};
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
fn picker_mount_ops(root: dekto_core::NodeId, items: usize) -> Result<Vec<dekto_core::Op>> {
    use dekto_core::{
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
