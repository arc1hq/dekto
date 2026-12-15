//! Native sheet focus uses the production surface and event ordering.
use crate::headless::Headless;
use crate::tests::{fixtures::*, *};
use dekto_core::{Focusable, Layer, Patch, PropsPatch, SheetLayer, TextInputProps};

const PAGE: u64 = 65_536;
const MODAL: u64 = 65_537;
const FIRST: u64 = 65_538;
const LAST: u64 = 65_539;
const UPPER: u64 = 65_540;
const UPPER_CHILD: u64 = 65_541;

fn apply(native: &mut Headless, ops: Vec<Op>) -> TestResult {
    native.handle().submit(Batch {
        version: dekto_core::PROTOCOL_VERSION,
        ops,
    })?;
    native.apply_next()?;
    native.render_pass();
    Ok(())
}

fn key(native: &mut Headless, name: &str, shift: bool) {
    let modifiers = dekto_core::Modifiers {
        shift,
        ..dekto_core::Modifiers::default()
    };
    native.key(name, modifiers, true, false);
    native.key(name, modifiers, false, false);
}

fn close(node: u64) -> Op {
    patch(
        node,
        PropsPatch {
            view: Patch::Set(Layer::Sheet(SheetLayer { open: false })).into(),
            ..PropsPatch::default()
        },
    )
}

fn focused(native: &mut Headless) -> Vec<NodeId> {
    native
        .take_events()
        .into_iter()
        .filter(|event| event.kind == EventKind::Focus)
        .map(|event| event.node)
        .collect()
}

fn page() -> Result<Headless, Box<dyn Error>> {
    let mut native = Headless::new()?;
    apply(&mut native, vec![view(PAGE, control()), append(0, PAGE)])?;
    key(&mut native, "tab", false);
    native.take_events();
    Ok(native)
}

fn open(native: &mut Headless) -> TestResult {
    apply(
        native,
        vec![
            view(MODAL, sheet(true)),
            append(0, MODAL),
            view(FIRST, control()),
            append(MODAL, FIRST),
            view(LAST, control()),
            append(MODAL, LAST),
        ],
    )
}

#[test]
fn initial_focus_and_both_tab_directions_wrap_inside_scope() -> TestResult {
    let mut native = page()?;
    open(&mut native)?;
    assert_eq!(focused(&mut native), [id(FIRST)]);
    for (reverse, expected) in [(true, LAST), (false, FIRST), (false, LAST), (false, FIRST)] {
        key(&mut native, "tab", reverse);
        assert_eq!(focused(&mut native), [id(expected)]);
    }
    Ok(())
}
#[test]
fn focusable_layer_precedes_its_content() -> TestResult {
    let mut native = page()?;
    let mut props = sheet(true);
    props.focusable = true.into();
    apply(
        &mut native,
        vec![
            view(MODAL, props),
            append(0, MODAL),
            view(FIRST, control()),
            append(MODAL, FIRST),
        ],
    )?;
    assert_eq!(focused(&mut native), [id(MODAL)]);
    key(&mut native, "tab", false);
    assert_eq!(focused(&mut native), [id(FIRST)]);
    key(&mut native, "tab", false);
    assert_eq!(focused(&mut native), [id(MODAL)]);
    Ok(())
}
#[test]
fn empty_sheet_blurs_and_blocks_background_activation() -> TestResult {
    let mut native = page()?;
    apply(
        &mut native,
        vec![view(MODAL, sheet(true)), append(0, MODAL)],
    )?;
    assert!(native.take_events().contains(&Event {
        node: id(PAGE),
        kind: EventKind::Blur
    }));
    for name in ["enter", "space", "tab"] {
        key(&mut native, name, false);
    }
    assert!(native.take_events().is_empty());
    Ok(())
}
#[test]
fn closing_by_remove_destroy_hide_and_open_false_restores_page() -> TestResult {
    for mode in 0..4 {
        let mut native = page()?;
        open(&mut native)?;
        native.take_events();
        let ops = match mode {
            0 => vec![Op::Remove {
                parent: id(0),
                child: id(MODAL),
            }],
            1 => vec![
                Op::Remove {
                    parent: id(0),
                    child: id(MODAL),
                },
                Op::Destroy { id: id(MODAL) },
            ],
            2 => vec![patch(
                MODAL,
                PropsPatch {
                    hidden: Patch::Set(true),
                    ..PropsPatch::default()
                },
            )],
            _ => vec![close(MODAL)],
        };
        apply(&mut native, ops)?;
        assert_eq!(focused(&mut native), [id(PAGE)], "close mode {mode}");
    }
    Ok(())
}
#[test]
fn stacked_close_restores_next_scope_and_out_of_order_close_splices_return() -> TestResult {
    for lower_first in [false, true] {
        let mut native = page()?;
        open(&mut native)?;
        apply(
            &mut native,
            vec![
                view(UPPER, sheet(true)),
                append(0, UPPER),
                view(UPPER_CHILD, control()),
                append(UPPER, UPPER_CHILD),
            ],
        )?;
        assert_eq!(focused(&mut native), [id(FIRST), id(UPPER_CHILD)]);
        if lower_first {
            apply(&mut native, vec![close(MODAL)])?;
            assert!(focused(&mut native).is_empty());
        }
        apply(&mut native, vec![close(UPPER)])?;
        assert_eq!(
            focused(&mut native),
            [id(if lower_first { PAGE } else { FIRST })]
        );
        if !lower_first {
            apply(&mut native, vec![close(MODAL)])?;
            assert_eq!(focused(&mut native), [id(PAGE)]);
        }
    }
    Ok(())
}
#[test]
fn escape_requests_topmost_close_after_key_down_and_never_on_repeat_or_key_up() -> TestResult {
    let mut native = page()?;
    open(&mut native)?;
    apply(
        &mut native,
        vec![
            view(UPPER, sheet(true)),
            append(0, UPPER),
            view(UPPER_CHILD, control()),
            append(UPPER, UPPER_CHILD),
        ],
    )?;
    native.take_events();
    let modifiers = dekto_core::Modifiers::default();
    native.key("escape", modifiers, true, false);
    native.key("escape", modifiers, true, true);
    native.key("escape", modifiers, false, false);
    let events = native.take_events();
    assert!(
        matches!(events.as_slice(), [Event { node: first, kind: EventKind::KeyDown { repeat: false, .. } }, Event { node: modal, kind: EventKind::RequestClose }, Event { node: repeated, kind: EventKind::KeyDown { repeat: true, .. } }, Event { node: released, kind: EventKind::KeyUp { .. } }] if *first == id(UPPER_CHILD) && *modal == id(UPPER) && *repeated == id(UPPER_CHILD) && *released == id(UPPER_CHILD))
    );
    Ok(())
}
#[test]
fn escape_modifier_and_focus_matrix() -> TestResult {
    for has_focus in [false, true] {
        let mut native = page()?;
        if has_focus {
            open(&mut native)?;
        } else {
            apply(
                &mut native,
                vec![view(MODAL, sheet(true)), append(0, MODAL)],
            )?;
        }
        native.take_events();
        for modifier in 0..6 {
            let modifiers = dekto_core::Modifiers {
                control: modifier == 0,
                alt: modifier == 1,
                platform: modifier == 2,
                function: modifier == 3,
                shift: modifier == 4,
            };
            native.key("escape", modifiers, true, false);
            native.key("escape", modifiers, true, true);
            native.key("escape", modifiers, false, false);
            let closes: Vec<_> = native
                .take_events()
                .into_iter()
                .filter(|event| event.kind == EventKind::RequestClose)
                .collect();
            assert_eq!(
                closes,
                if modifier >= 4 {
                    vec![Event {
                        node: id(MODAL),
                        kind: EventKind::RequestClose,
                    }]
                } else {
                    vec![]
                },
                "focus={has_focus}, modifier={modifier}"
            );
        }
    }
    let mut native = page()?;
    key(&mut native, "escape", false);
    assert!(
        !native
            .take_events()
            .iter()
            .any(|event| event.kind == EventKind::RequestClose)
    );
    Ok(())
}
/// HUE-1: a click on a keyboard-only button keeps the field's focus, so the sheet that
/// the press opens returns the focus to the field when it closes.
#[test]
fn a_sheet_opened_by_a_click_on_a_keyboard_only_button_returns_focus_to_the_field() -> TestResult {
    const FIELD: u64 = 65_536;
    const BUTTON: u64 = 65_537;
    const SHEET: u64 = 65_538;
    const INSIDE: u64 = 65_539;
    let mut input = TextInputProps::default();
    *input.props.style = sized(80.0, 30.0);
    let mut native = Headless::new()?;
    apply(
        &mut native,
        vec![
            Op::Create {
                id: id(FIELD),
                kind: Kind::TextInput(Box::new(input)),
            },
            append(0, FIELD),
            view(
                BUTTON,
                Props {
                    focusable: Focusable::Keyboard,
                    ..control()
                },
            ),
            append(0, BUTTON),
        ],
    )?;
    key(&mut native, "tab", false);
    native.take_events();
    let button = native
        .painted_bounds(id(BUTTON))
        .ok_or("button not painted")?
        .center();
    native.press_down(button);
    native.release(button);
    assert_eq!(
        native.take_events(),
        [Event {
            node: id(BUTTON),
            kind: EventKind::Press
        }]
    );
    apply(
        &mut native,
        vec![
            view(SHEET, sheet(true)),
            append(0, SHEET),
            view(INSIDE, control()),
            append(SHEET, INSIDE),
        ],
    )?;
    assert_eq!(focused(&mut native), [id(INSIDE)]);
    apply(&mut native, vec![close(SHEET)])?;
    assert_eq!(focused(&mut native), [id(FIELD)]);
    Ok(())
}
#[test]
fn nonfocusable_press_inside_sheet_keeps_focus_until_target_is_hidden() -> TestResult {
    let mut native = page()?;
    open(&mut native)?;
    apply(
        &mut native,
        vec![
            view(UPPER, pressable(sized(80.0, 30.0))),
            append(MODAL, UPPER),
        ],
    )?;
    native.take_events();
    let bounds = native
        .painted_bounds(id(UPPER))
        .ok_or("modal press target not painted")?;
    native.press_down(bounds.center());
    native.release(bounds.center());
    assert_eq!(
        native.take_events(),
        vec![Event {
            node: id(UPPER),
            kind: EventKind::Press
        }]
    );
    apply(
        &mut native,
        vec![patch(
            FIRST,
            PropsPatch {
                hidden: Patch::Set(true),
                ..PropsPatch::default()
            },
        )],
    )?;
    assert!(
        native
            .take_events()
            .iter()
            .any(|event| event.node == id(FIRST) && event.kind == EventKind::Blur)
    );
    Ok(())
}
#[test]
fn command_period_cancel_matrix_covers_every_blocking_layer() -> TestResult {
    use dekto_core::{Modifiers, PopoverAnchor, PopoverLayer};
    for layer in [
        Layer::Sheet(SheetLayer::default()),
        Layer::Modal(dekto_core::ModalLayer::default()),
        Layer::Popover(PopoverLayer {
            anchor: PopoverAnchor::Point([dekto_core::Finite::new(10.0)?; 2]),
            side: dekto_core::PopoverSide::Bottom,
            align: dekto_core::PopoverAlign::Start,
            offset: dekto_core::NonNegative::ZERO,
            match_width: false,
            navigation: dekto_core::PopoverNavigation::Tab,
            initial_focus: dekto_core::PopoverInitialFocus::First,
        }),
    ] {
        for has_focus in [false, true] {
            let mut native = page()?;
            let mut declaration = sheet(true);
            declaration.layer = Some(Box::new(layer));
            apply(
                &mut native,
                vec![view(MODAL, declaration), append(0, MODAL)],
            )?;
            if has_focus {
                apply(
                    &mut native,
                    vec![view(FIRST, control()), append(MODAL, FIRST)],
                )?;
                key(&mut native, "tab", false);
            }
            native.take_events();
            for modifier in 0..6 {
                let modifiers = Modifiers {
                    platform: modifier != 4,
                    control: modifier == 0,
                    alt: modifier == 1,
                    function: modifier == 2,
                    shift: modifier == 3,
                };
                native.key(".", modifiers, true, false);
                native.key(".", modifiers, true, true);
                native.key(".", modifiers, false, false);
                let events = native.take_events();
                let expected = usize::from(modifier == 3 || modifier == 5);
                assert_eq!(
                    events
                        .iter()
                        .filter(|event| event.kind == EventKind::RequestClose)
                        .count(),
                    expected
                );
                if has_focus && expected == 1 {
                    assert!(matches!(
                        events.first().map(|event| &event.kind),
                        Some(EventKind::KeyDown { repeat: false, .. })
                    ));
                    assert_eq!(events.get(1).map(|event| event.node), Some(id(MODAL)));
                }
            }
        }
    }
    Ok(())
}
#[test]
fn deactivation_keeps_sheet_and_closed_sheet_skips_tab_descendants() -> TestResult {
    let mut native = page()?;
    open(&mut native)?;
    native.take_events();
    native.deactivate();
    assert!(
        !native
            .take_events()
            .iter()
            .any(|event| event.kind == EventKind::RequestClose)
    );
    apply(&mut native, vec![close(MODAL)])?;
    native.take_events();
    for reverse in [false, true] {
        key(&mut native, "tab", reverse);
        assert!(
            !focused(&mut native)
                .iter()
                .any(|node| *node == id(FIRST) || *node == id(LAST))
        );
    }
    Ok(())
}

#[test]
fn closed_focusable_sheet_group_and_its_children_are_not_tab_stops() -> TestResult {
    let mut native = page()?;
    let mut closed = sheet(false);
    closed.focusable = true.into();
    closed.focus_group = Some(dekto_core::FocusGroup::default());
    apply(
        &mut native,
        vec![
            view(MODAL, closed),
            append(0, MODAL),
            view(FIRST, control()),
            append(MODAL, FIRST),
        ],
    )?;
    native.take_events();
    for reverse in [false, true] {
        key(&mut native, "tab", reverse);
        assert!(
            !focused(&mut native)
                .iter()
                .any(|node| *node == id(MODAL) || *node == id(FIRST))
        );
    }
    Ok(())
}

#[test]
fn command_period_is_consumed_only_while_a_blocking_layer_exists() -> TestResult {
    let mut tree = rooted_tree();
    let mut renderer = crate::retained::Renderer::new(&tree, id(0));
    let modifiers = dekto_core::Modifiers {
        platform: true,
        ..dekto_core::Modifiers::default()
    };
    assert!(!renderer.key(&mut tree, ".", modifiers, true, false));
    let changes = tree.apply(batch(vec![view(MODAL, sheet(true)), append(0, MODAL)]))?;
    renderer.apply(&tree, &changes);
    assert!(renderer.key(&mut tree, ".", modifiers, true, false));
    assert_eq!(
        renderer.focus_events(),
        vec![Event {
            node: id(MODAL),
            kind: EventKind::RequestClose
        }]
    );
    Ok(())
}

#[test]
fn initial_sheet_text_field_draws_focus_style_without_keyboard_input() -> TestResult {
    let mut native = Headless::new()?;
    let mut input = dekto_core::TextInputProps::default();
    input.props.style = Style {
        border_width: Some(dekto_core::Edges::all(NonNegative::new(2.0)?)),
        border_color: Some(dekto_core::Color::from([0, 0, 0, 255]).into()),
        ..sized(100.0, 30.0)
    }
    .into();
    input.props.focus_style = dekto_core::Overlay::new(Style {
        border_color: Some(dekto_core::Color::from([0, 0, 255, 255]).into()),
        ..Style::default()
    });
    apply(
        &mut native,
        vec![
            view(MODAL, sheet(true)),
            append(0, MODAL),
            Op::Create {
                id: id(FIRST),
                kind: Kind::TextInput(Box::new(input)),
            },
            append(MODAL, FIRST),
        ],
    )?;
    native.advance_clock(250);
    native.render_pass();
    assert_eq!(focused(&mut native), [id(FIRST)]);
    let blue = gpui::Hsla::from(gpui::rgb(0x0000_00ff));
    assert!(native.read_window(|window| {
        window
            .painted_quads()
            .iter()
            .any(|quad| quad.border_color == blue)
    }));
    Ok(())
}
