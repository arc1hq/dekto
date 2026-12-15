//! Keyboard input exercises the production element through GPUI's test platform.
use super::{fixtures::*, *};
use crate::headless::Headless;
use dekto_core::{Color, Modifiers, Overlay, Patch, PropsPatch};

fn focusable() -> Props {
    Props {
        focusable: true.into(),
        press: true,
        style: (sized(100.0, 40.0)).into(),
        ..Props::default()
    }
}

fn mounted(events: Rc<RefCell<Vec<Event>>>, ops: Vec<Op>) -> Result<Headless, Box<dyn Error>> {
    let mut native = Headless::with_events(move |event| events.borrow_mut().push(event))?;
    native.handle().submit(batch(ops))?;
    native.apply_next()?;
    native.render_pass();
    Ok(native)
}

fn key(native: &mut Headless, name: &str, shift: bool) {
    let modifiers = Modifiers {
        shift,
        ..Modifiers::default()
    };
    native.key(name, modifiers, true, false);
    native.key(name, modifiers, false, false);
}

#[test]
fn tab_wraps_skips_hidden_inline_and_false_and_routes_release_to_old_target() -> TestResult {
    let events = Rc::new(RefCell::new(Vec::new()));
    let mut hidden = focusable();
    hidden.hidden = true;
    let mut native = mounted(
        events.clone(),
        vec![
            view(65536, focusable()),
            append(0, 65536),
            view(65537, Props::default()),
            append(0, 65537),
            view(65538, hidden),
            append(0, 65538),
            view(65539, focusable()),
            append(65538, 65539),
            text(65540, focusable()),
            append(0, 65540),
            text(65541, focusable()),
            append(65540, 65541),
        ],
    )?;
    key(&mut native, "tab", false);
    key(&mut native, "tab", false);
    key(&mut native, "tab", false);
    key(&mut native, "tab", true);
    let recorded = events.borrow();
    let focused: Vec<_> = recorded
        .iter()
        .filter(|event| event.kind == EventKind::Focus)
        .map(|event| event.node)
        .collect();
    assert_eq!(focused, vec![id(65536), id(65540), id(65536), id(65540)]);
    let releases: Vec<_> = recorded
        .iter()
        .filter(|event| matches!(event.kind, EventKind::KeyUp { .. }))
        .map(|event| event.node)
        .collect();
    assert_eq!(releases, vec![id(65536), id(65540), id(65536)]);
    Ok(())
}

#[test]
fn pointer_keyboard_visibility_activation_and_focus_loss() -> TestResult {
    let events = Rc::new(RefCell::new(Vec::new()));
    let red = Color::from([255, 0, 0, 255]);
    let blue = Color::from([0, 0, 255, 255]);
    let mut props = focusable();
    props.focus_style = Overlay::new(Style {
        background: Some(red.into()),
        ..Style::default()
    });
    props.pressed_style = Overlay::new(Style {
        background: Some(blue.into()),
        ..Style::default()
    });
    let mut native = mounted(events.clone(), vec![view(65536, props), append(0, 65536)])?;
    native.press_down((10.0, 10.0));
    native.release((200.0, 200.0));
    assert_eq!(native.painted_background(id(65536)), None);
    let writes = native.layout_writes();
    key(&mut native, "a", false);
    assert_eq!(native.layout_writes(), writes);
    assert_eq!(native.painted_background(id(65536)), Some(red));
    key(&mut native, "enter", false);
    native.key("space", Modifiers::default(), true, false);
    assert_eq!(native.painted_background(id(65536)), Some(blue));
    native.press_down((10.0, 10.0));
    native.release((200.0, 200.0));
    assert_eq!(native.painted_background(id(65536)), Some(blue));
    native.key("space", Modifiers::default(), false, false);
    assert_eq!(
        events
            .borrow()
            .iter()
            .filter(|event| event.kind == EventKind::Press)
            .count(),
        2
    );
    native.handle().submit(batch(vec![Op::Patch {
        id: id(65536),
        props: PropsPatch {
            focusable: Patch::Reset,
            ..PropsPatch::default()
        },
    }]))?;
    native.apply_next()?;
    assert_eq!(
        events.borrow().last().map(|event| &event.kind),
        Some(&EventKind::Blur)
    );
    let count = events.borrow().len();
    key(&mut native, "a", false);
    assert_eq!(events.borrow().len(), count);
    Ok(())
}

#[test]
fn held_enter_presses_once_and_preserves_repeat_key_events() -> TestResult {
    let events = Rc::new(RefCell::new(Vec::new()));
    let mut native = mounted(
        events.clone(),
        vec![view(65536, focusable()), append(0, 65536)],
    )?;
    key(&mut native, "tab", false);
    events.borrow_mut().clear();
    let modifiers = Modifiers::default();
    let enter = dekto_core::Key::new("enter".into())?;
    native.key("enter", modifiers, true, false);
    for _ in 0..3 {
        native.key("enter", modifiers, true, true);
    }
    assert_eq!(
        *events.borrow(),
        vec![
            Event {
                node: id(65536),
                kind: EventKind::KeyDown {
                    key: enter.clone(),
                    modifiers,
                    repeat: false,
                },
            },
            Event {
                node: id(65536),
                kind: EventKind::Press,
            },
        ]
        .into_iter()
        .chain((0..3).map(|_| Event {
            node: id(65536),
            kind: EventKind::KeyDown {
                key: enter.clone(),
                modifiers,
                repeat: true,
            },
        }))
        .collect::<Vec<_>>()
    );
    native.key("enter", modifiers, false, false);
    key(&mut native, "enter", false);
    assert_eq!(
        events
            .borrow()
            .iter()
            .filter(|event| event.kind == EventKind::Press)
            .count(),
        2
    );
    Ok(())
}

#[test]
fn held_enter_on_text_input_keeps_existing_repeat_submit_behavior() -> TestResult {
    let events = Rc::new(RefCell::new(Vec::new()));
    let mut native = mounted(
        events.clone(),
        vec![
            Op::Create {
                id: id(65536),
                kind: Kind::TextInput(Box::new(dekto_core::TextInputProps {
                    submit: true,
                    props: focusable(),
                    ..dekto_core::TextInputProps::default()
                })),
            },
            append(0, 65536),
        ],
    )?;
    key(&mut native, "tab", false);
    events.borrow_mut().clear();
    for repeat in [false, true, true, true] {
        native.key("enter", Modifiers::default(), true, repeat);
    }
    let recorded = events.borrow();
    assert_eq!(
        recorded
            .iter()
            .filter(|event| event.kind == EventKind::Submit)
            .count(),
        4
    );
    assert!(!recorded.iter().any(|event| event.kind == EventKind::Press));
    Ok(())
}

#[test]
fn focus_loss_self_ancestor_detach_destroy_and_space_cancellation() -> TestResult {
    for loss in 0..4 {
        let events = Rc::new(RefCell::new(Vec::new()));
        let mut native = mounted(
            events.clone(),
            vec![
                view(65536, Props::default()),
                append(0, 65536),
                view(65537, focusable()),
                append(65536, 65537),
            ],
        )?;
        key(&mut native, "tab", false);
        native.key("space", Modifiers::default(), true, false);
        events.borrow_mut().clear();
        let operations = match loss {
            0 | 1 => vec![Op::Patch {
                id: id(if loss == 0 { 65537 } else { 65536 }),
                props: PropsPatch {
                    hidden: Patch::Set(true),
                    ..PropsPatch::default()
                },
            }],
            2 => vec![Op::Remove {
                parent: id(65536),
                child: id(65537),
            }],
            _ => vec![
                Op::Remove {
                    parent: id(65536),
                    child: id(65537),
                },
                Op::Destroy { id: id(65537) },
            ],
        };
        native.handle().submit(batch(operations))?;
        native.apply_next()?;
        native.key("space", Modifiers::default(), false, false);
        assert!(native.pressed().is_empty());
        assert_eq!(
            events
                .borrow()
                .iter()
                .map(|event| &event.kind)
                .collect::<Vec<_>>(),
            if loss == 3 {
                vec![]
            } else {
                vec![&EventKind::Blur]
            }
        );
    }
    Ok(())
}

#[test]
fn nested_scroll_reveals_minimally_in_both_directions() -> TestResult {
    let events = Rc::new(RefCell::new(Vec::new()));
    let mut outer = styled(sized(200.0, 100.0));
    outer.scroll = dekto_core::Scroll::Vertical;
    let mut inner = styled(sized(150.0, 80.0));
    inner.scroll = dekto_core::Scroll::Vertical;
    inner.style.shrink = Some(NonNegative::new(0.0)?);
    let mut row = focusable();
    row.style.height = Some(points(200.0));
    row.style.shrink = Some(NonNegative::new(0.0)?);
    let mut spacer = styled(sized(100.0, 150.0));
    spacer.style.shrink = Some(NonNegative::new(0.0)?);
    let mut native = mounted(
        events,
        vec![
            view(65536, outer),
            append(0, 65536),
            view(65537, spacer),
            append(65536, 65537),
            view(65538, inner),
            append(65536, 65538),
            view(65539, row.clone()),
            append(65538, 65539),
            view(65540, row),
            append(65538, 65540),
        ],
    )?;
    key(&mut native, "tab", false);
    assert_eq!(
        native.scroll_offset(id(65538)).map(|offset| offset.y),
        Some(0.0)
    );
    assert_eq!(
        native.scroll_offset(id(65536)).map(|offset| offset.y),
        Some(130.0)
    );
    key(&mut native, "tab", false);
    assert_eq!(
        native.scroll_offset(id(65538)).map(|offset| offset.y),
        Some(200.0)
    );
    key(&mut native, "tab", true);
    assert_eq!(
        native.scroll_offset(id(65538)).map(|offset| offset.y),
        Some(0.0)
    );
    Ok(())
}

#[test]
fn twenty_thousand_siblings_use_linear_visits() -> TestResult {
    let events = Rc::new(RefCell::new(Vec::new()));
    let mut operations = Vec::new();
    for index in 0..20_000 {
        operations.push(view(65536 + index, focusable()));
        operations.push(append(0, 65536 + index));
    }
    let mut native = mounted(events, operations)?;
    native.focus_steps(20_000, false);
    assert_eq!(native.focus_visits(), 20_000);
    native.focus_steps(20_000, true);
    assert_eq!(native.focus_visits(), 40_001);
    Ok(())
}

#[test]
fn key_payload_preserves_modifiers_and_repeat_and_empty_pointer_keeps_focus() -> TestResult {
    let events = Rc::new(RefCell::new(Vec::new()));
    let mut native = mounted(
        events.clone(),
        vec![
            view(65536, focusable()),
            append(0, 65536),
            view(65537, styled(sized(10.0, 10.0))),
            append(65536, 65537),
        ],
    )?;
    native.press_down((5.0, 5.0));
    assert_eq!(
        events.borrow().last().map(|event| event.node),
        Some(id(65536))
    );
    let modifiers = Modifiers {
        control: true,
        alt: true,
        shift: true,
        platform: true,
        function: true,
    };
    native.key("left", modifiers, true, false);
    native.key("left", modifiers, true, true);
    native.key("left", modifiers, false, false);
    let expected = dekto_core::Modifiers {
        control: true,
        alt: true,
        shift: true,
        platform: true,
        function: true,
    };
    assert_eq!(
        events.borrow().last().map(|event| &event.kind),
        Some(&EventKind::KeyUp {
            key: dekto_core::Key::new("left".into())?,
            modifiers: expected
        })
    );
    assert!(events.borrow().iter().any(|event| matches!(&event.kind, EventKind::KeyDown { modifiers, repeat: true, .. } if *modifiers == expected)));
    let before = events.borrow().len();
    native.press_down((500.0, 400.0));
    assert_eq!(events.borrow().len(), before);
    key(&mut native, "a", false);
    assert_eq!(
        events.borrow().last().map(|event| event.node),
        Some(id(65536))
    );
    Ok(())
}

#[test]
fn overlay_order_is_base_focus_hover_pressed_and_focus_change_cancels_space() -> TestResult {
    let events = Rc::new(RefCell::new(Vec::new()));
    let colors = [
        Color::from([1, 0, 0, 255]),
        Color::from([2, 0, 0, 255]),
        Color::from([3, 0, 0, 255]),
        Color::from([4, 0, 0, 255]),
    ];
    let mut props = focusable();
    props.style.background = Some((*colors.first().ok_or("missing base color")?).into());
    props.focus_style = Overlay::new(Style {
        background: Some((*colors.get(1).ok_or("missing focus color")?).into()),
        ..Style::default()
    });
    props.hover_style = Overlay::new(Style {
        background: Some((*colors.get(2).ok_or("missing hover color")?).into()),
        ..Style::default()
    });
    props.pressed_style = Overlay::new(Style {
        background: Some((*colors.get(3).ok_or("missing pressed color")?).into()),
        ..Style::default()
    });
    let mut native = mounted(
        events.clone(),
        vec![
            view(65536, props),
            append(0, 65536),
            view(65537, focusable()),
            append(0, 65537),
        ],
    )?;
    assert_eq!(
        native.painted_background(id(65536)),
        Some(*colors.first().ok_or("missing base color")?)
    );
    key(&mut native, "tab", false);
    assert_eq!(
        native.painted_background(id(65536)),
        Some(*colors.get(1).ok_or("missing focus color")?)
    );
    native.move_pointer((10.0, 10.0));
    assert_eq!(
        native.painted_background(id(65536)),
        Some(*colors.get(2).ok_or("missing hover color")?)
    );
    native.key("space", Modifiers::default(), true, false);
    assert_eq!(
        native.painted_background(id(65536)),
        Some(*colors.get(3).ok_or("missing pressed color")?)
    );
    key(&mut native, "tab", false);
    native.key("space", Modifiers::default(), false, false);
    assert_eq!(
        native.painted_background(id(65536)),
        Some(*colors.get(2).ok_or("missing hover color")?)
    );
    assert!(
        !events
            .borrow()
            .iter()
            .any(|event| event.kind == EventKind::Press)
    );
    Ok(())
}

#[test]
fn deactivation_hides_focus_visible_without_events() -> TestResult {
    let events = Rc::new(RefCell::new(Vec::new()));
    let color = Color::from([10, 20, 30, 255]);
    let mut props = focusable();
    props.focus_style = Overlay::new(Style {
        background: Some(color.into()),
        ..Style::default()
    });
    let mut native = mounted(events.clone(), vec![view(65536, props), append(0, 65536)])?;
    key(&mut native, "tab", false);
    native.activate();
    events.borrow_mut().clear();
    native.deactivate();
    native.render_pass();
    assert!(events.borrow().is_empty());
    assert_eq!(native.painted_background(id(65536)), None);
    native.activate();
    native.render_pass();
    assert_eq!(native.painted_background(id(65536)), Some(color));
    assert!(events.borrow().is_empty());
    Ok(())
}

#[test]
fn normal_size_targets_use_minimum_scroll_offset() -> TestResult {
    let mut container = styled(sized(100.0, 80.0));
    container.scroll = dekto_core::Scroll::Vertical;
    let mut row = focusable();
    row.style.shrink = Some(NonNegative::new(0.0)?);
    let mut native = mounted(
        Rc::new(RefCell::new(Vec::new())),
        vec![
            view(65536, container),
            append(0, 65536),
            view(65537, row.clone()),
            append(65536, 65537),
            view(65538, row.clone()),
            append(65536, 65538),
            view(65539, row),
            append(65536, 65539),
        ],
    )?;
    key(&mut native, "tab", false);
    key(&mut native, "tab", false);
    assert_eq!(
        native.scroll_offset(id(65536)).map(|offset| offset.y),
        Some(0.0)
    );
    key(&mut native, "tab", false);
    assert_eq!(
        native.scroll_offset(id(65536)).map(|offset| offset.y),
        Some(40.0)
    );
    key(&mut native, "tab", true);
    assert_eq!(
        native.scroll_offset(id(65536)).map(|offset| offset.y),
        Some(40.0)
    );
    key(&mut native, "tab", true);
    assert_eq!(
        native.scroll_offset(id(65536)).map(|offset| offset.y),
        Some(0.0)
    );
    Ok(())
}

#[test]
fn traversal_reveals_geometry_after_focus_overlay_layout() -> TestResult {
    let mut container = styled(sized(100.0, 80.0));
    container.scroll = dekto_core::Scroll::Vertical;
    let mut row = focusable();
    row.style.shrink = Some(NonNegative::new(0.0)?);
    let mut growing = row.clone();
    growing.focus_style = Overlay::new(Style {
        height: Some(points(80.0)),
        ..Style::default()
    });
    let mut native = mounted(
        Rc::new(RefCell::new(Vec::new())),
        vec![
            view(65536, container),
            append(0, 65536),
            view(65537, row),
            append(65536, 65537),
            view(65538, growing),
            append(65536, 65538),
        ],
    )?;
    key(&mut native, "tab", false);
    key(&mut native, "tab", false);
    assert_eq!(
        native.scroll_offset(id(65536)).map(|offset| offset.y),
        Some(40.0)
    );
    Ok(())
}

#[test]
fn pointer_focus_does_not_scroll_a_partially_visible_target() -> TestResult {
    let events = Rc::new(RefCell::new(Vec::new()));
    let mut container = styled(sized(100.0, 80.0));
    container.scroll = dekto_core::Scroll::Vertical;
    let mut row = focusable();
    row.style.height = Some(points(60.0));
    row.style.shrink = Some(NonNegative::new(0.0)?);
    let mut native = mounted(
        events.clone(),
        vec![
            view(65536, container),
            append(0, 65536),
            view(65537, row.clone()),
            append(65536, 65537),
            view(65538, row),
            append(65536, 65538),
        ],
    )?;
    native.press_down((20.0, 70.0));
    assert_eq!(
        events.borrow().last(),
        Some(&Event {
            node: id(65538),
            kind: EventKind::Focus
        })
    );
    assert_eq!(
        native.scroll_offset(id(65536)).map(|offset| offset.y),
        Some(0.0)
    );
    Ok(())
}

#[test]
fn oversized_key_keeps_native_focus_visible_and_subsequent_navigation() -> TestResult {
    let events = Rc::new(RefCell::new(Vec::new()));
    let color = Color::from([10, 20, 30, 255]);
    let mut props = focusable();
    props.focus_style = Overlay::new(Style {
        background: Some(color.into()),
        ..Style::default()
    });
    let mut native = mounted(
        events.clone(),
        vec![
            view(65536, props.clone()),
            append(0, 65536),
            view(65537, props),
            append(0, 65537),
        ],
    )?;
    native.press_down((10.0, 10.0));
    native.release((200.0, 200.0));
    events.borrow_mut().clear();
    let oversized = "x".repeat(dekto_core::MAX_KEY_BYTES + 1);
    key(&mut native, &oversized, false);
    assert!(events.borrow().is_empty());
    assert_eq!(native.painted_background(id(65536)), Some(color));
    key(&mut native, "tab", false);
    key(&mut native, "enter", false);
    assert!(events.borrow().contains(&Event {
        node: id(65537),
        kind: EventKind::Focus
    }));
    assert!(events.borrow().contains(&Event {
        node: id(65537),
        kind: EventKind::Press
    }));
    Ok(())
}

#[test]
fn focus_host_routes_keys_without_gpui_tab_stops_or_extra_frames() -> TestResult {
    let events = Rc::new(RefCell::new(Vec::new()));
    let emitted = events.clone();
    let mut app = TestAppContext::single();
    let (entity, cx) = app.add_active_window_view(move |window, cx| {
        surface(
            Rc::new(move |event| emitted.borrow_mut().push(event)),
            window,
            cx,
        )
    });
    commit(
        cx,
        &entity,
        vec![
            view(65536, focusable()),
            append(0, 65536),
            view(65537, focusable()),
            append(0, 65537),
        ],
    )?;
    cx.update(|window, cx| {
        let handle = entity.read(cx).focus_handle.clone();
        assert!(handle.is_focused(window));
        assert!(!handle.tab_stop);
        window.blur(cx);
        window.focus_next(cx);
        assert!(window.focused(cx).is_none());
        window.focus_prev(cx);
        assert!(window.focused(cx).is_none());
        window.focus(&handle, cx);
    });
    // Settle GPUI's initial mouse-to-keyboard modality refresh before counting frames.
    cx.simulate_keystrokes("left");
    cx.update(|_, _| {});
    // Each transition crosses the host's dispatch node and changes focus exactly once.
    for (shift, target) in [
        (false, 65536),
        (false, 65537),
        (false, 65536),
        (true, 65537),
    ] {
        let before = cx.update(|_, cx| entity.read(cx).renderer.frames());
        cx.simulate_event(gpui::KeyDownEvent {
            keystroke: gpui::Keystroke {
                key: "tab".into(),
                modifiers: gpui::Modifiers {
                    shift,
                    ..gpui::Modifiers::default()
                },
                ..Default::default()
            },
            is_held: false,
            prefer_character_input: false,
        });
        cx.update(|window, cx| {
            let surface = entity.read(cx);
            assert!(surface.focus_handle.is_focused(window));
            assert_eq!(surface.renderer.frames(), before + 1);
        });
        assert_eq!(
            events.borrow().last(),
            Some(&Event {
                node: id(target),
                kind: EventKind::Focus,
            })
        );
    }
    events.borrow_mut().clear();
    let keystroke = gpui::Keystroke {
        key: "a".into(),
        ..Default::default()
    };
    cx.simulate_event(gpui::KeyDownEvent {
        keystroke: keystroke.clone(),
        is_held: false,
        prefer_character_input: false,
    });
    cx.simulate_event(gpui::KeyUpEvent { keystroke });
    assert_eq!(
        events.borrow().as_slice(),
        [
            Event {
                node: id(65537),
                kind: EventKind::KeyDown {
                    key: dekto_core::Key::new("a".into())?,
                    modifiers: Modifiers::default(),
                    repeat: false,
                },
            },
            Event {
                node: id(65537),
                kind: EventKind::KeyUp {
                    key: dekto_core::Key::new("a".into())?,
                    modifiers: Modifiers::default(),
                },
            },
        ]
    );
    Ok(())
}

#[test]
fn focus_host_preserves_window_filling_geometry_without_key_layout() -> TestResult {
    let mut app = TestAppContext::single();
    let (entity, cx) =
        app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    commit(
        cx,
        &entity,
        vec![
            view(
                65536,
                Props {
                    focusable: true.into(),
                    style: Style {
                        width: Some(Length::Percent(NonNegative::new(100.0)?)),
                        height: Some(Length::Percent(NonNegative::new(100.0)?)),
                        ..Style::default()
                    }
                    .into(),
                    ..Props::default()
                },
            ),
            append(0, 65536),
        ],
    )?;
    let expected = cx.update(|window, _| Bounds {
        origin: point(px(0.0), px(0.0)),
        size: window.viewport_size(),
    });
    assert_eq!(painted(cx, &entity, id(65536)), Some(expected));
    let writes = cx.update(|_, cx| entity.read(cx).renderer.counters().layout_writes);
    cx.simulate_keystrokes("tab a");
    cx.update(|_, cx| {
        assert_eq!(entity.read(cx).renderer.counters().layout_writes, writes);
    });
    assert_eq!(painted(cx, &entity, id(65536)), Some(expected));
    Ok(())
}

#[test]
fn focus_host_has_stable_accessibility_identity_and_group_role() {
    use gpui::{Element, IntoElement, Render};

    let mut app = TestAppContext::single();
    let (entity, cx) =
        app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    cx.update(|window, cx| {
        entity.update(cx, |surface, cx| {
            let host = surface.render(window, cx).into_element();
            assert_eq!(host.id(), Some("dekto-surface".into()));
            assert_eq!(host.a11y_role(), Some(gpui::Role::Group));
        });
    });
}

#[test]
fn focus_host_refocuses_on_click_and_keeps_focus_across_activation() -> TestResult {
    let events = Rc::new(RefCell::new(Vec::new()));
    let emitted = events.clone();
    let mut app = TestAppContext::single();
    let (entity, cx) = app.add_active_window_view(move |window, cx| {
        surface(
            Rc::new(move |event| emitted.borrow_mut().push(event)),
            window,
            cx,
        )
    });
    commit(
        cx,
        &entity,
        vec![view(65536, focusable()), append(0, 65536)],
    )?;
    cx.update(|window, cx| {
        window.activate_window();
        window.blur(cx);
    });
    cx.run_until_parked();
    cx.simulate_click(point(px(10.0), px(10.0)), gpui::Modifiers::default());
    cx.update(|window, cx| {
        assert!(entity.read(cx).focus_handle.is_focused(window));
    });
    events.borrow_mut().clear();
    cx.simulate_keystrokes("a");
    assert!(events.borrow().iter().any(|event| {
        event.node == id(65536) && matches!(event.kind, EventKind::KeyDown { .. })
    }));
    events.borrow_mut().clear();
    cx.deactivate_window();
    cx.update(|window, cx| {
        assert!(entity.read(cx).focus_handle.is_focused(window));
        window.activate_window();
    });
    cx.run_until_parked();
    assert!(events.borrow().is_empty());
    Ok(())
}

#[test]
fn text_input_is_a_styled_leaf_and_takes_tab_focus() -> TestResult {
    let events = Rc::new(RefCell::new(Vec::new()));
    let mut input = dekto_core::TextInputProps::default();
    *input.props.style = sized(180.0, 32.0);
    input.default_value = "not painted yet".into();
    let mut native = mounted(
        events.clone(),
        vec![
            Op::Create {
                id: id(65536),
                kind: Kind::TextInput(Box::new(input)),
            },
            append(0, 65536),
        ],
    )?;
    let bounds = native
        .painted_bounds(id(65536))
        .ok_or("input bounds missing")?;
    assert!((bounds.width - 180.0).abs() < f32::EPSILON);
    assert!((bounds.height - 32.0).abs() < f32::EPSILON);
    key(&mut native, "tab", false);
    assert!(
        events
            .borrow()
            .iter()
            .any(|event| event.node == id(65536) && event.kind == EventKind::Focus)
    );
    Ok(())
}

#[test]
fn image_lays_out_and_paints_its_styled_box() -> TestResult {
    let mut style = sized(180.0, 32.0);
    let background = dekto_core::Color::from([30, 80, 120, 255]);
    style.background = Some(background.into());
    style.border_width = Some(dekto_core::Edges::all(dekto_core::NonNegative::new(2.0)?));
    style.border_radius = Some(dekto_core::Corners::all(dekto_core::NonNegative::new(6.0)?));
    let image = dekto_core::ImageProps {
        props: Props {
            style: style.into(),
            ..Props::default()
        },
        source: dekto_core::ImageRequest {
            request: dekto_core::ImageRequestId::new(1)?,
            value: dekto_core::ImageSource::Bundle("never-read.png".into()),
        }
        .into(),
        resize_mode: dekto_core::ResizeMode::Contain,
        load_start: false,
        load: false,
        error: false,
    };
    let mut native = mounted(
        Rc::new(RefCell::new(Vec::new())),
        vec![
            Op::Create {
                id: id(65536),
                kind: Kind::Image(Box::new(image)),
            },
            append(0, 65536),
        ],
    )?;
    let bounds = native
        .painted_bounds(id(65536))
        .ok_or("image bounds missing")?;
    assert!((bounds.width - 180.0).abs() < f32::EPSILON);
    assert!((bounds.height - 32.0).abs() < f32::EPSILON);
    assert_eq!(native.painted_background(id(65536)), Some(background));
    Ok(())
}

#[test]
fn no_destination_press_preserves_keyboard_ring_but_eligible_ancestor_wins() -> TestResult {
    let events = Rc::new(RefCell::new(Vec::new()));
    let ring = Color::from([255, 0, 0, 255]);
    let mut focused = focusable();
    focused.focus_style = Overlay::new(Style {
        background: Some(ring.into()),
        ..Style::default()
    });
    let mut native = mounted(
        events.clone(),
        vec![
            view(65536, focused),
            append(0, 65536),
            view(
                65537,
                Props {
                    hover_style: Overlay::new(Style {
                        background: Some(ring.into()),
                        ..Style::default()
                    }),
                    ..styled(sized(100.0, 40.0))
                },
            ),
            append(0, 65537),
            view(65538, focusable()),
            append(0, 65538),
            view(65539, pressable(sized(100.0, 40.0))),
            append(65538, 65539),
        ],
    )?;
    key(&mut native, "tab", false);
    for position in [(500.0, 400.0), (10.0, 50.0)] {
        events.borrow_mut().clear();
        native.press_down(position);
        native.release(position);
        assert!(events.borrow().is_empty());
        assert_eq!(native.painted_background(id(65536)), Some(ring));
    }
    native.press_down((10.0, 90.0));
    native.release((10.0, 90.0));
    let recorded = events.borrow();
    assert!(
        recorded
            .iter()
            .any(|event| event.node == id(65538) && event.kind == EventKind::Focus)
    );
    assert!(
        recorded
            .iter()
            .any(|event| event.node == id(65539) && event.kind == EventKind::Press)
    );
    Ok(())
}
