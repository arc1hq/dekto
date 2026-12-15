//! Pointer and key dismissal, and what an open popover blocks underneath it.
use super::*;

#[test]
fn pointer_dismissal_consumes_all_buttons_before_focus_and_press() -> TestResult {
    use gpui::{MouseButton, TestAppContext};
    use std::{cell::RefCell, rc::Rc};
    for button in [MouseButton::Left, MouseButton::Right, MouseButton::Middle] {
        let events = Rc::new(RefCell::new(Vec::new()));
        let emitted = events.clone();
        let mut app = TestAppContext::single();
        let (entity, cx) = app.add_active_window_view(move |window, cx| {
            let mut tree = dekto_core::Tree::default();
            tree.add_root(id(0))
                .unwrap_or_else(|error| unreachable!("fixture root: {error}"));
            crate::application::Surface::new(
                tree,
                id(0),
                crate::Options::default().background,
                Rc::new(move |event| emitted.borrow_mut().push(event)),
                window,
                cx,
            )
        });
        let mut commit = |ops| {
            cx.update(|_, cx| {
                entity.update(cx, |surface, cx| {
                    surface.apply(
                        Batch {
                            version: dekto_core::PROTOCOL_VERSION,
                            ops,
                        },
                        cx,
                    )
                })
            })
        };
        commit(vec![view(65536, pointer_background()), append(0, 65536)])?;
        let outside = point(px(500.0), px(400.0));
        // With no popover, non-left input remains ignored by the production listener.
        if button != MouseButton::Left {
            cx.simulate_mouse_down(outside, button, gpui::Modifiers::default());
            cx.simulate_mouse_up(outside, button, gpui::Modifiers::default());
            assert!(events.borrow().is_empty());
            cx.update(|_, cx| {
                let renderer = &entity.read(cx).renderer;
                assert!(renderer.pressed().is_empty());
                assert_eq!(renderer.focus.target, None);
            });
        }
        cx.simulate_mouse_move(outside, None, gpui::Modifiers::default());
        let mut menu_props = menu(declaration(PopoverAnchor::Node(id(65536))));
        menu_props.focusable = true.into();
        cx.update(|_, cx| {
            entity.update(cx, |surface, cx| {
                surface.apply(
                    Batch {
                        version: dekto_core::PROTOCOL_VERSION,
                        ops: vec![view(65537, menu_props), append(0, 65537)],
                    },
                    cx,
                )
            })
        })?;
        events.borrow_mut().clear();
        let before_focus = cx.update(|_, cx| entity.read(cx).renderer.focus.target);
        assert_eq!(before_focus, Some(id(65537)));
        cx.simulate_mouse_move(outside, None, gpui::Modifiers::default());
        cx.update(|_, cx| {
            let renderer = &entity.read(cx).renderer;
            assert!(!renderer.hovered().contains(&id(65536)));
            assert_eq!(renderer.cursor(), dekto_core::Cursor::Default);
        });
        let padding = cx
            .update(|_, cx| entity.read(cx).renderer.painted_bounds(id(65537)))
            .ok_or("menu absent")?
            .origin
            + point(px(10.0), px(10.0));
        // Menu padding consumes the press without a close or focus change.
        cx.simulate_mouse_down(padding, button, gpui::Modifiers::default());
        cx.simulate_mouse_up(padding, button, gpui::Modifiers::default());
        assert!(events.borrow().is_empty());
        cx.update(|_, cx| {
            entity.update(cx, |surface, _| {
                surface.renderer.focus.last_input = crate::retained::focus::LastInput::Keyboard;
            });
        });
        cx.simulate_mouse_down(outside, button, gpui::Modifiers::default());
        cx.update(|_, cx| {
            let renderer = &entity.read(cx).renderer;
            assert_eq!(
                renderer.focus.last_input == crate::retained::focus::LastInput::Pointer,
                matches!(button, MouseButton::Left | MouseButton::Right)
            );
            assert!(renderer.pressed().is_empty());
            assert_eq!(renderer.focus.target, before_focus);
        });
        cx.simulate_mouse_up(outside, button, gpui::Modifiers::default());
        assert_eq!(
            *events.borrow(),
            vec![dekto_core::Event {
                node: id(65537),
                kind: EventKind::RequestClose
            }]
        );
    }
    Ok(())
}

#[test]
fn escape_and_deactivation_target_only_topmost_popover() -> TestResult {
    let mut native = Headless::new()?;
    native.activate();
    apply(
        &mut native,
        vec![
            view(
                65536,
                Props {
                    view: Layer::Modal(dekto_core::ModalLayer::default()).into(),
                    ..Props::default()
                },
            ),
            append(0, 65536),
            view(
                65537,
                menu(declaration(PopoverAnchor::Point([Finite::new(20.0)?; 2]))),
            ),
            append(0, 65537),
        ],
    )?;
    native.take_events();
    native.key("escape", dekto_core::Modifiers::default(), true, false);
    assert_eq!(
        native.take_events(),
        vec![dekto_core::Event {
            node: id(65537),
            kind: EventKind::RequestClose
        }]
    );
    native.deactivate();
    assert_eq!(
        native.take_events(),
        vec![dekto_core::Event {
            node: id(65537),
            kind: EventKind::RequestClose
        }]
    );
    native.deactivate();
    assert!(native.take_events().is_empty());
    apply(
        &mut native,
        vec![
            Op::Remove {
                parent: id(0),
                child: id(65537),
            },
            Op::Destroy { id: id(65537) },
        ],
    )?;
    native.activate();
    native.deactivate();
    assert!(native.take_events().is_empty());
    Ok(())
}

#[test]
fn invalid_popover_does_not_block_background() -> TestResult {
    let mut native = Headless::new()?;
    apply(
        &mut native,
        vec![
            view(
                65536,
                Props {
                    press: true,
                    style: sized(640.0, 480.0).into(),
                    ..Props::default()
                },
            ),
            append(0, 65536),
            view(65537, menu(declaration(PopoverAnchor::Node(id(99999))))),
            append(0, 65537),
        ],
    )?;
    native.take_events();
    native.press_down((500.0, 400.0));
    native.release((500.0, 400.0));
    assert!(
        native
            .take_events()
            .iter()
            .any(|event| event.node == id(65536) && event.kind == EventKind::Press)
    );
    Ok(())
}

#[test]
fn popover_blocks_scrollview_and_list_wheel_but_allows_its_own_scroll() -> TestResult {
    for list in [false, true] {
        let mut native = Headless::new()?;
        let shape = if list {
            crate::shapes::list(100, native.root(), 0)?
        } else {
            crate::shapes::scroll_list(100, native.root(), 0)?
        };
        for batch in shape.batches {
            native.handle().submit(batch)?;
            native.apply_next()?;
        }
        let before = native.scroll_offset(shape.viewport);
        apply(
            &mut native,
            vec![
                view(
                    70000,
                    menu(declaration(PopoverAnchor::Point([Finite::new(200.0)?; 2]))),
                ),
                append(0, 70000),
                view(
                    70001,
                    Props {
                        scroll: dekto_core::Scroll::Vertical,
                        style: sized(100.0, 60.0).into(),
                        ..Props::default()
                    },
                ),
                append(70000, 70001),
                view(
                    70002,
                    Props {
                        style: Style {
                            shrink: Some(NonNegative::ZERO),
                            ..sized(100.0, 1000.0)
                        }
                        .into(),
                        ..Props::default()
                    },
                ),
                append(70001, 70002),
            ],
        )?;
        native.scroll_at((10.0, 10.0), 0.0, -40.0);
        assert_eq!(native.scroll_offset(shape.viewport), before);
        native.scroll_at((210.0, 210.0), 0.0, -40.0);
        assert!(
            native
                .scroll_offset(id(70001))
                .is_some_and(|offset| offset.y != 0.0)
        );
        assert_eq!(native.scroll_offset(shape.viewport), before);
    }
    Ok(())
}

#[test]
fn lower_popovers_record_no_occluders_and_hidden_topmost_is_skipped() -> TestResult {
    let mut native = Headless::new()?;
    let point = PopoverAnchor::Point([Finite::new(20.0)?; 2]);
    apply(
        &mut native,
        vec![
            view(65536, menu(declaration(point))),
            append(0, 65536),
            view(65537, menu(declaration(point))),
            append(0, 65537),
        ],
    )?;
    native.take_events();
    native.press_down((500.0, 400.0));
    assert_eq!(
        native.take_events(),
        vec![dekto_core::Event {
            node: id(65537),
            kind: EventKind::RequestClose
        }]
    );
    apply(
        &mut native,
        vec![Op::Patch {
            id: id(65537),
            props: PropsPatch {
                hidden: Patch::Set(true),
                ..PropsPatch::default()
            },
        }],
    )?;
    native.take_events();
    native.press_down((500.0, 400.0));
    assert_eq!(
        native.take_events(),
        vec![dekto_core::Event {
            node: id(65536),
            kind: EventKind::RequestClose
        }]
    );
    Ok(())
}
