//! Native modal focus uses the production surface and event ordering.
use super::{fixtures::*, *};
use crate::headless::Headless;
use tansy_core::{Layer, ModalLayer, Overlay, Patch, PropsPatch};

const PAGE: u64 = 65_536;
const MODAL: u64 = 65_537;
const FIRST: u64 = 65_538;
const LAST: u64 = 65_539;
const UPPER: u64 = 65_540;
const UPPER_CHILD: u64 = 65_541;

fn control() -> Props {
    Props {
        focusable: true,
        press: true,
        style: sized(80.0, 30.0).into(),
        ..Props::default()
    }
}

fn modal(open: bool) -> Props {
    Props {
        view: Layer::Modal(ModalLayer {
            open,
            ..ModalLayer::default()
        })
        .into(),
        ..Props::default()
    }
}

fn apply(native: &mut Headless, ops: Vec<Op>) -> TestResult {
    native.handle().submit(Batch {
        version: tansy_core::PROTOCOL_VERSION,
        ops,
    })?;
    native.apply_next()?;
    native.render_pass();
    Ok(())
}

fn key(native: &mut Headless, name: &str, shift: bool) {
    let modifiers = tansy_core::Modifiers {
        shift,
        ..tansy_core::Modifiers::default()
    };
    native.key(name, modifiers, true, false);
    native.key(name, modifiers, false, false);
}

fn patch(node: u64, props: PropsPatch) -> Op {
    Op::Patch {
        id: id(node),
        props,
    }
}

fn close(node: u64) -> Op {
    patch(
        node,
        PropsPatch {
            view: Patch::Set(Layer::Modal(ModalLayer {
                open: false,
                ..ModalLayer::default()
            }))
            .into(),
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
            view(MODAL, modal(true)),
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
    let mut props = modal(true);
    props.focusable = true;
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
fn empty_modal_blurs_and_blocks_background_activation() -> TestResult {
    let mut native = page()?;
    apply(
        &mut native,
        vec![view(MODAL, modal(true)), append(0, MODAL)],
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
                view(UPPER, modal(true)),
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
fn invalid_return_target_falls_back_to_modal_then_none_on_page() -> TestResult {
    for destroy in [false, true] {
        let mut native = page()?;
        open(&mut native)?;
        apply(
            &mut native,
            vec![
                view(UPPER, modal(true)),
                append(0, UPPER),
                view(UPPER_CHILD, control()),
                append(UPPER, UPPER_CHILD),
            ],
        )?;
        let ops = if destroy {
            vec![
                Op::Remove {
                    parent: id(MODAL),
                    child: id(FIRST),
                },
                Op::Destroy { id: id(FIRST) },
            ]
        } else {
            vec![patch(
                FIRST,
                PropsPatch {
                    focusable: Patch::Set(false),
                    ..PropsPatch::default()
                },
            )]
        };
        apply(&mut native, ops)?;
        native.take_events();
        apply(&mut native, vec![close(UPPER)])?;
        assert_eq!(focused(&mut native), [id(LAST)]);
        apply(
            &mut native,
            vec![
                patch(
                    PAGE,
                    PropsPatch {
                        focusable: Patch::Set(false),
                        ..PropsPatch::default()
                    },
                ),
                close(MODAL),
            ],
        )?;
        assert!(focused(&mut native).is_empty());
        key(&mut native, "enter", false);
        assert!(native.take_events().is_empty());
    }
    Ok(())
}

#[test]
fn initial_focus_inherits_keyboard_or_pointer_visibility() -> TestResult {
    for keyboard in [false, true] {
        let mut native = page()?;
        if !keyboard {
            native.press_down((10.0, 10.0));
            native.release((10.0, 10.0));
        }
        let color = tansy_core::Color::from([15, 30, 45, 255]);
        let mut first = control();
        first.focus_style = Overlay::new(Style {
            background: Some(color),
            ..Style::default()
        });
        apply(
            &mut native,
            vec![
                view(MODAL, modal(true)),
                append(0, MODAL),
                view(FIRST, first),
                append(MODAL, FIRST),
            ],
        )?;
        assert_eq!(
            native.painted_background(id(FIRST)),
            keyboard.then_some(color)
        );
    }
    Ok(())
}

#[test]
fn opening_modal_commits_marked_input_and_gates_late_callbacks() -> TestResult {
    use gpui::EntityInputHandler;
    let mut app = TestAppContext::single();
    let (entity, cx) =
        app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    commit(
        cx,
        &entity,
        vec![
            Op::Create {
                id: id(PAGE),
                kind: Kind::TextInput(Box::default()),
            },
            append(0, PAGE),
        ],
    )?;
    cx.simulate_keystrokes("tab");
    cx.update(|window, cx| {
        entity.update(cx, |surface, cx| {
            surface.replace_and_mark_text_in_range(None, "marked", Some(6..6), window, cx);
            assert!(
                surface
                    .tree
                    .edit_state(id(PAGE))
                    .is_some_and(|edit| edit.marked_range().is_some())
            );
        });
    });
    commit(
        cx,
        &entity,
        vec![
            view(MODAL, modal(true)),
            append(0, MODAL),
            view(FIRST, control()),
            append(MODAL, FIRST),
        ],
    )?;
    cx.update(|window, cx| {
        entity.update(cx, |surface, cx| {
            let edit = surface
                .tree
                .edit_state(id(PAGE))
                .unwrap_or_else(|| unreachable!("mounted input remains live"));
            assert_eq!(edit.text(), "marked");
            assert!(edit.marked_range().is_none());
            assert_eq!(surface.renderer.focus_state().0, Some(id(FIRST)));
            assert!(surface.session.resetting());
            surface.replace_text_in_range(None, "late", window, cx);
            assert_eq!(
                surface
                    .tree
                    .edit_state(id(PAGE))
                    .unwrap_or_else(|| unreachable!("mounted input remains live"))
                    .text(),
                "marked"
            );
        });
    });
    Ok(())
}

#[test]
fn modal_open_cancels_background_windowed_list_tab() -> TestResult {
    use tansy_core::{
        ItemExtent, ListAxis, ListConfig, ListExtent, ListRowsRequest, ListRun, ListSplice,
    };
    let mut native = Headless::new()?;
    let declaration = |mounted, initial| -> Result<Op, Box<dyn Error>> {
        Ok(Op::ListRows(Box::new(ListRowsRequest::new(
            id(PAGE),
            1,
            100,
            vec![ListRun {
                start: 0,
                count: mounted,
            }]
            .into(),
            if initial {
                vec![ListSplice {
                    at: 0,
                    remove: 0,
                    insert: 100,
                }]
                .into()
            } else {
                Box::default()
            },
        )?)))
    };
    apply(
        &mut native,
        vec![
            view(
                PAGE,
                Props {
                    list: Some(Box::new(ListConfig {
                        outline: false,
                        row_metadata: tansy_core::ListMetadata::default(),
                        reorder: false,
                        selection: None,
                        windowed: true,
                        axis: ListAxis::Vertical,
                        extent: ListExtent::Fixed(ItemExtent::new(20.0)?),
                        overscan: None,
                    })),
                    style: sized(200.0, 100.0).into(),
                    ..Props::default()
                },
            ),
            append(0, PAGE),
            view(MODAL, control()),
            append(PAGE, MODAL),
            declaration(1, true)?,
        ],
    )?;
    key(&mut native, "tab", false);
    assert_eq!(focused(&mut native), [id(MODAL)]);
    key(&mut native, "tab", false);
    assert!(focused(&mut native).is_empty());
    apply(
        &mut native,
        vec![
            view(FIRST, modal(true)),
            append(0, FIRST),
            view(LAST, control()),
            append(FIRST, LAST),
        ],
    )?;
    assert_eq!(focused(&mut native), [id(LAST)]);
    apply(
        &mut native,
        vec![
            view(UPPER, control()),
            append(PAGE, UPPER),
            declaration(2, false)?,
        ],
    )?;
    assert!(focused(&mut native).is_empty());
    key(&mut native, "tab", false);
    assert!(focused(&mut native).is_empty());
    Ok(())
}

#[test]
fn modals_mounted_together_keep_page_return_when_lower_is_first_exposed() -> TestResult {
    let mut native = page()?;
    apply(
        &mut native,
        vec![
            view(MODAL, modal(true)),
            append(0, MODAL),
            view(FIRST, control()),
            append(MODAL, FIRST),
            view(UPPER, modal(true)),
            append(0, UPPER),
            view(UPPER_CHILD, control()),
            append(UPPER, UPPER_CHILD),
        ],
    )?;
    assert_eq!(focused(&mut native), [id(UPPER_CHILD)]);
    apply(&mut native, vec![close(UPPER)])?;
    assert_eq!(focused(&mut native), [id(FIRST)]);
    apply(&mut native, vec![close(MODAL)])?;
    assert_eq!(focused(&mut native), [id(PAGE)]);
    Ok(())
}

#[test]
fn initial_focus_reveals_inside_modal_scroll_container() -> TestResult {
    let mut native = page()?;
    let mut scroll = Props {
        scroll: tansy_core::Scroll::Vertical,
        style: sized(100.0, 60.0).into(),
        ..Props::default()
    };
    scroll.style.shrink = Some(NonNegative::new(0.0)?);
    let mut spacer = Props {
        style: sized(80.0, 200.0).into(),
        ..Props::default()
    };
    spacer.style.shrink = Some(NonNegative::new(0.0)?);
    let mut target = control();
    target.style.shrink = Some(NonNegative::new(0.0)?);
    apply(
        &mut native,
        vec![
            view(MODAL, modal(true)),
            append(0, MODAL),
            view(FIRST, scroll),
            append(MODAL, FIRST),
            view(LAST, spacer),
            append(FIRST, LAST),
            view(UPPER, target),
            append(FIRST, UPPER),
        ],
    )?;
    assert_eq!(focused(&mut native), [id(UPPER)]);
    assert_eq!(
        native.scroll_offset(id(FIRST)).map(|offset| offset.y),
        Some(170.0)
    );
    Ok(())
}

#[test]
fn closing_many_stacked_scopes_in_one_batch_resolves_the_page_return() -> TestResult {
    let mut native = page()?;
    let mut closes = Vec::new();
    for index in 0..32 {
        let layer = MODAL + index * 2;
        let child = layer + 1;
        apply(
            &mut native,
            vec![
                view(layer, modal(true)),
                append(0, layer),
                view(child, control()),
                append(layer, child),
            ],
        )?;
        native.take_events();
        closes.push(close(layer));
    }
    apply(&mut native, closes)?;
    assert_eq!(focused(&mut native), [id(PAGE)]);
    Ok(())
}

#[test]
fn escape_requests_topmost_close_after_key_down_and_never_on_repeat_or_key_up() -> TestResult {
    let mut native = page()?;
    open(&mut native)?;
    apply(
        &mut native,
        vec![
            view(UPPER, modal(true)),
            append(0, UPPER),
            view(UPPER_CHILD, control()),
            append(UPPER, UPPER_CHILD),
        ],
    )?;
    native.take_events();
    let modifiers = tansy_core::Modifiers::default();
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
                vec![view(MODAL, modal(true)), append(0, MODAL)],
            )?;
        }
        native.take_events();
        for modifier in 0..6 {
            let modifiers = tansy_core::Modifiers {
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

#[test]
fn nonfocusable_press_inside_modal_keeps_focus_until_target_is_hidden() -> TestResult {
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

#[path = "sheet_focus.rs"]
mod sheet_focus;
