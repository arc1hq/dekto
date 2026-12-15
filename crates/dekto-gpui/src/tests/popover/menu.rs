//! Menu popovers: initial focus, arrow navigation, activation and type-ahead, all native.
use super::*;

#[test]
fn menu_initial_modality_navigation_and_activation_need_no_js() -> TestResult {
    use crate::retained::{Renderer, focus::LastInput};
    use dekto_core::{Modifiers, Tree};
    for keyboard in [false, true] {
        let mut tree = Tree::default();
        tree.add_root(id(0))?;
        let mut renderer = Renderer::new(&tree, id(0));
        if keyboard {
            renderer.key(&mut tree, "enter", Modifiers::default(), true, false);
        }
        let changes = tree.apply(Batch {
            version: dekto_core::PROTOCOL_VERSION,
            ops: navigation_ops(PopoverNavigation::Menu),
        })?;
        renderer.apply(&tree, &changes);
        assert_eq!(
            renderer.focus.target,
            Some(id(if keyboard { 70001 } else { 70000 }))
        );
        assert_eq!(renderer.focus.visible, keyboard);
        assert_eq!(renderer.focus.last_input == LastInput::Keyboard, keyboard);
        for (name, expected) in [
            ("home", 70001),
            ("up", 70004),
            ("down", 70001),
            ("down", 70004),
            ("end", 70004),
            ("home", 70001),
        ] {
            renderer.key(&mut tree, name, Modifiers::default(), true, true);
            assert_eq!(renderer.focus.target, Some(id(expected)), "{name}");
            assert!(renderer.focus.visible);
            assert_eq!(renderer.focus.reveal, Some(id(expected)));
        }
        renderer.focus_events();
        for shift in [false, true] {
            renderer.key(
                &mut tree,
                "tab",
                Modifiers {
                    shift,
                    ..Modifiers::default()
                },
                true,
                false,
            );
            assert_eq!(renderer.focus.target, Some(id(70001)));
        }
        let events = renderer.focus_events();
        assert_eq!(
            events
                .iter()
                .filter(|event| event.node == id(70001)
                    && matches!(event.kind, EventKind::KeyDown { .. }))
                .count(),
            2
        );
        assert!(
            !events
                .iter()
                .any(|event| matches!(event.kind, EventKind::Focus | EventKind::Blur))
        );
        for name in ["left", "right"] {
            renderer.key(&mut tree, name, Modifiers::default(), true, false);
            assert_eq!(renderer.focus.target, Some(id(70001)));
        }
        renderer.focus_events();
        renderer.key(&mut tree, "enter", Modifiers::default(), true, false);
        renderer.key(&mut tree, "enter", Modifiers::default(), true, true);
        renderer.key(&mut tree, "space", Modifiers::default(), true, false);
        renderer.key(&mut tree, "space", Modifiers::default(), false, false);
        assert_eq!(
            renderer
                .focus_events()
                .iter()
                .filter(|event| event.kind == EventKind::Press)
                .count(),
            2
        );
    }
    Ok(())
}

#[test]
fn menu_layer_arrows_and_empty_menu() -> TestResult {
    use crate::retained::Renderer;
    use dekto_core::{Modifiers, Tree};
    for name in ["up", "down"] {
        let mut tree = Tree::default();
        tree.add_root(id(0))?;
        let mut renderer = Renderer::new(&tree, id(0));
        let changes = tree.apply(Batch {
            version: dekto_core::PROTOCOL_VERSION,
            ops: navigation_ops(PopoverNavigation::Menu),
        })?;
        renderer.apply(&tree, &changes);
        renderer.key(&mut tree, name, Modifiers::default(), true, false);
        assert_eq!(
            renderer.focus.target,
            Some(id(if name == "up" { 70004 } else { 70001 }))
        );
    }
    let mut tree = dekto_core::Tree::default();
    tree.add_root(id(0))?;
    let mut renderer = Renderer::new(&tree, id(0));
    let mut ops = navigation_ops(PopoverNavigation::Menu);
    for value in [70000, 70001, 70004] {
        ops.push(Op::Patch {
            id: id(value),
            props: PropsPatch {
                focusable: Patch::Set(false.into()),
                ..PropsPatch::default()
            },
        });
    }
    let changes = tree.apply(Batch {
        version: dekto_core::PROTOCOL_VERSION,
        ops,
    })?;
    renderer.apply(&tree, &changes);
    assert_eq!(renderer.focus.target, None);
    renderer.key(&mut tree, "up", Modifiers::default(), true, false);
    assert_eq!(renderer.focus.target, None);
    Ok(())
}

#[test]
fn real_pointer_motion_moves_highlight_but_layout_rehover_does_not() -> TestResult {
    let mut native = Headless::new()?;
    apply(&mut native, navigation_ops(PopoverNavigation::Menu))?;
    native.take_events();
    native.move_pointer((10.0, 10.0));
    let events = native.take_events();
    assert_eq!(
        events
            .iter()
            .filter(|event| event.kind == EventKind::Focus)
            .map(|event| event.node)
            .collect::<Vec<_>>(),
        vec![id(70001)]
    );
    assert_eq!(
        native.painted_background(id(70001)),
        Some(dekto_core::Color::from([0, 180, 0, 255]))
    );
    native.move_pointer((11.0, 10.0));
    assert!(native.take_events().is_empty());
    native.key("down", dekto_core::Modifiers::default(), true, false);
    assert!(
        native
            .take_events()
            .iter()
            .any(|event| event.node == id(70004) && event.kind == EventKind::Focus)
    );
    native.render_pass();
    assert!(native.take_events().is_empty());
    native.move_pointer((12.0, 10.0));
    let events = native.take_events();
    assert_eq!(
        events
            .iter()
            .filter(|event| matches!(event.kind, EventKind::Focus | EventKind::Blur))
            .count(),
        2
    );
    native.move_pointer((10.0, 70.0));
    assert!(
        native
            .take_events()
            .iter()
            .any(|event| event.node == id(70000) && event.kind == EventKind::Focus)
    );
    native.move_pointer((500.0, 400.0));
    assert!(native.take_events().is_empty());
    Ok(())
}

#[test]
fn menu_close_restores_trigger_and_dialog_scope_and_tab_popover_wraps() -> TestResult {
    for dialog in [false, true] {
        let mut native = Headless::new()?;
        let mut ops = vec![];
        if dialog {
            ops.extend([
                view(
                    65536,
                    Props {
                        view: Layer::Modal(dekto_core::ModalLayer::default()).into(),
                        ..Props::default()
                    },
                ),
                append(0, 65536),
            ]);
        }
        ops.extend([
            view(
                65537,
                Props {
                    focusable: true.into(),
                    style: sized(80.0, 20.0).into(),
                    ..Props::default()
                },
            ),
            append(if dialog { 65536 } else { 0 }, 65537),
        ]);
        apply(&mut native, ops)?;
        native.key("tab", dekto_core::Modifiers::default(), true, false);
        native.take_events();
        apply(&mut native, navigation_ops(PopoverNavigation::Menu))?;
        native.take_events();
        apply(
            &mut native,
            vec![
                Op::Remove {
                    parent: id(0),
                    child: id(70000),
                },
                Op::Destroy { id: id(70000) },
            ],
        )?;
        assert!(
            native
                .take_events()
                .iter()
                .any(|event| event.node == id(65537) && event.kind == EventKind::Focus)
        );
        native.key("tab", dekto_core::Modifiers::default(), true, false);
        assert!(
            !native
                .take_events()
                .iter()
                .any(|event| event.kind == EventKind::Focus)
        );
    }
    for navigation in [PopoverNavigation::Tab] {
        let mut native = Headless::new()?;
        apply(&mut native, navigation_ops(navigation))?;
        native.take_events();
        for expected in [70001, 70004, 70000, 70001] {
            native.key("tab", dekto_core::Modifiers::default(), true, false);
            assert!(
                native
                    .take_events()
                    .iter()
                    .any(|event| event.node == id(expected) && event.kind == EventKind::Focus)
            );
        }
    }
    Ok(())
}

#[test]
fn menu_end_reveals_last_item_in_scroll_ancestors() -> TestResult {
    let mut native = Headless::new()?;
    let mut config = declaration(PopoverAnchor::Point([Finite::new(20.0)?; 2]));
    config.navigation = PopoverNavigation::Menu;
    let mut layer = menu(config);
    layer.focusable = true.into();
    let mut ops = vec![
        view(70000, layer),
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
    ];
    for index in 0..100 {
        ops.extend([
            view(
                70002 + index,
                Props {
                    focusable: true.into(),
                    style: Style {
                        shrink: Some(NonNegative::ZERO),
                        ..sized(100.0, 20.0)
                    }
                    .into(),
                    ..Props::default()
                },
            ),
            append(70001, 70002 + index),
        ]);
    }
    apply(&mut native, ops)?;
    native.take_events();
    native.key("end", dekto_core::Modifiers::default(), true, false);
    assert!(
        native
            .take_events()
            .iter()
            .any(|event| event.node == id(70101) && event.kind == EventKind::Focus)
    );
    let last = native
        .painted_bounds(id(70101))
        .ok_or("last item not revealed")?;
    let viewport = native
        .painted_bounds(id(70001))
        .ok_or("viewport not painted")?;
    assert!(last.y >= viewport.y && last.y + last.height <= viewport.y + viewport.height);
    native.key("down", dekto_core::Modifiers::default(), true, true);
    assert!(
        native
            .take_events()
            .iter()
            .any(|event| event.node == id(70002) && event.kind == EventKind::Focus)
    );
    let first = native
        .painted_bounds(id(70002))
        .ok_or("first item not revealed")?;
    assert!(first.y >= viewport.y && first.y + first.height <= viewport.y + viewport.height);
    Ok(())
}

#[test]
fn menu_type_ahead_uses_fake_clock_wrap_and_native_focus_without_js() -> TestResult {
    use dekto_core::Modifiers;
    use std::time::Duration;
    let (mut tree, mut renderer, app) = type_ahead_fixture(PopoverNavigation::Menu)?;
    let plain = Modifiers::default();
    renderer.key(&mut tree, "s", plain, true, false);
    assert_eq!(renderer.focus.target, Some(id(70001)));
    app.background_executor
        .advance_clock(Duration::from_secs(1));
    renderer.key(&mut tree, "a", plain, true, false);
    assert_eq!(
        renderer.focus.target,
        Some(id(70001)),
        "exactly one second extends"
    );
    assert_eq!(renderer.focus.reveal, Some(id(70001)));
    assert!(renderer.focus.visible);
    app.background_executor
        .advance_clock(Duration::from_millis(1001));
    renderer.key(&mut tree, "S", plain, true, true);
    assert_eq!(
        renderer.focus.target,
        Some(id(70004)),
        "expiry restarts and wraps case-insensitively"
    );
    renderer.key(&mut tree, "z", plain, true, false);
    assert_eq!(
        renderer.focus.target,
        Some(id(70004)),
        "no match preserves focus"
    );
    app.background_executor
        .advance_clock(Duration::from_millis(1001));
    renderer.key(&mut tree, "s", plain, true, false);
    assert_eq!(
        renderer.focus.target,
        Some(id(70001)),
        "search starts after current item"
    );
    renderer.key(&mut tree, "e", plain, true, false);
    assert_eq!(
        renderer.focus.target,
        Some(id(70001)),
        "hidden and unfocusable names are skipped"
    );
    Ok(())
}

#[test]
fn menu_type_ahead_space_extends_or_activates_and_modifiers_do_not_extend() -> TestResult {
    use dekto_core::Modifiers;
    let plain = Modifiers::default();
    let (mut tree, mut renderer, _app) = type_ahead_fixture(PopoverNavigation::Menu)?;
    renderer.key(&mut tree, "home", plain, true, false);
    renderer.focus_events();
    renderer.key(&mut tree, "space", plain, true, false);
    renderer.key(&mut tree, "space", plain, false, false);
    assert_eq!(
        renderer
            .focus_events()
            .iter()
            .filter(|event| event.kind == EventKind::Press)
            .count(),
        1
    );
    renderer.key(&mut tree, "s", plain, true, false);
    for name in ["a", "v", "e", "space"] {
        renderer.key(&mut tree, name, plain, true, false);
    }
    renderer.key(&mut tree, "space", plain, false, false);
    assert_eq!(renderer.focus.target, Some(id(70004)));
    assert!(renderer.focus.space.is_none());
    assert!(
        !renderer
            .focus_events()
            .iter()
            .any(|event| event.kind == EventKind::Press)
    );
    for modifiers in [
        Modifiers {
            control: true,
            ..plain
        },
        Modifiers { alt: true, ..plain },
        Modifiers {
            platform: true,
            ..plain
        },
        Modifiers {
            function: true,
            ..plain
        },
    ] {
        let (mut tree, mut renderer, _app) = type_ahead_fixture(PopoverNavigation::Menu)?;
        renderer.key(&mut tree, "s", modifiers, true, false);
        assert_eq!(renderer.focus.target, Some(id(70000)));
        renderer.key(&mut tree, "s", plain, true, false);
        renderer.key(&mut tree, "z", modifiers, true, false);
        renderer.key(&mut tree, "a", plain, true, false);
        assert_eq!(renderer.focus.target, Some(id(70001)));
    }
    let (mut tree, mut renderer, _app) = type_ahead_fixture(PopoverNavigation::Tab)?;
    renderer.key(&mut tree, "s", plain, true, false);
    assert_eq!(
        renderer.focus.target,
        Some(id(70000)),
        "tab popovers keep existing behavior"
    );
    Ok(())
}

#[test]
fn menu_type_ahead_space_activates_after_expiry_but_extends_at_boundary() -> TestResult {
    use dekto_core::Modifiers;
    use std::time::Duration;
    for (elapsed, activates, expected_prefix) in [(1001, true, ""), (1000, false, "s ")] {
        let (mut tree, mut renderer, app) = type_ahead_fixture(PopoverNavigation::Menu)?;
        let plain = Modifiers::default();
        renderer.key(&mut tree, "s", plain, true, false);
        let focused = renderer.focus.target;
        renderer.focus_events();
        app.background_executor
            .advance_clock(Duration::from_millis(elapsed));
        renderer.key(&mut tree, "space", plain, true, false);
        renderer.key(&mut tree, "space", plain, false, false);
        assert_eq!(renderer.focus.target, focused);
        assert_eq!(
            renderer
                .popover_state(id(70000))
                .map(|state| state.type_ahead.prefix.as_str()),
            Some(expected_prefix)
        );
        let presses = renderer
            .focus_events()
            .into_iter()
            .filter(|event| event.kind == EventKind::Press)
            .collect::<Vec<_>>();
        assert_eq!(
            presses.len(),
            usize::from(activates),
            "elapsed {elapsed} ms"
        );
        if activates {
            assert_eq!(presses.first().map(|event| event.node), focused);
        }
    }
    Ok(())
}

#[test]
fn menu_type_ahead_uses_declared_label_before_bounded_subtree_text() -> TestResult {
    use dekto_core::Modifiers;
    let (mut tree, mut renderer, app) = type_ahead_fixture(PopoverNavigation::Menu)?;
    let changes = tree.apply(Batch {
        version: dekto_core::PROTOCOL_VERSION,
        ops: vec![
            Op::Patch {
                id: id(70004),
                props: PropsPatch {
                    accessibility: Some(Box::new(Patch::Reset)),
                    ..PropsPatch::default()
                },
            },
            Op::Create {
                id: id(71000),
                kind: Kind::Text(Props::default()),
            },
            Op::Create {
                id: id(71001),
                kind: Kind::Raw("Über save".to_owned()),
            },
            append(70004, 71000),
            append(71000, 71001),
            Op::Create {
                id: id(71002),
                kind: Kind::Text(Props::default()),
            },
            Op::Create {
                id: id(71003),
                kind: Kind::Raw("Wrong".to_owned()),
            },
            append(70001, 71002),
            append(71002, 71003),
        ],
    })?;
    renderer.apply(&tree, &changes);
    renderer.key(&mut tree, "Ü", Modifiers::default(), true, false);
    assert_eq!(renderer.focus.target, Some(id(70004)));
    app.background_executor
        .advance_clock(std::time::Duration::from_millis(1001));
    renderer.key(&mut tree, "w", Modifiers::default(), true, false);
    assert_eq!(
        renderer.focus.target,
        Some(id(70004)),
        "declared Save replaces Wrong content"
    );
    Ok(())
}

#[test]
fn menu_type_ahead_prefix_is_bounded_and_recovers_after_expiry() {
    let app = gpui::TestAppContext::single();
    let mut state = crate::retained::popover::TypeAhead::default();
    for _ in 0..20_000 {
        state.append('İ', app.background_executor.now());
    }
    assert!(state.overflow);
    assert!(state.prefix.len() <= 3 * dekto_core::MAX_ACCESSIBILITY_TEXT_BYTES);
    app.background_executor
        .advance_clock(std::time::Duration::from_millis(1001));
    state.append('S', app.background_executor.now());
    assert!(!state.overflow);
    assert_eq!(state.prefix, "s");
}

#[test]
fn menu_type_ahead_buffer_survives_commit_but_not_popover_removal() -> TestResult {
    let (mut tree, mut renderer, _app) = type_ahead_fixture(PopoverNavigation::Menu)?;
    let plain = dekto_core::Modifiers::default();
    renderer.key(&mut tree, "s", plain, true, false);
    let changes = tree.apply(Batch {
        version: dekto_core::PROTOCOL_VERSION,
        ops: vec![Op::Patch {
            id: id(70000),
            props: PropsPatch {
                view: Patch::Set(Layer::Popover({
                    let mut config = declaration(PopoverAnchor::Point([Finite::new(0.0)?; 2]));
                    config.navigation = PopoverNavigation::Menu;
                    config.offset = NonNegative::new(2.0)?;
                    config
                }))
                .into(),
                ..PropsPatch::default()
            },
        }],
    })?;
    renderer.apply(&tree, &changes);
    renderer.key(&mut tree, "a", plain, true, false);
    assert_eq!(renderer.focus.target, Some(id(70001)));
    let changes = tree.apply(Batch {
        version: dekto_core::PROTOCOL_VERSION,
        ops: vec![Op::Remove {
            parent: id(0),
            child: id(70000),
        }],
    })?;
    renderer.apply(&tree, &changes);
    let changes = tree.apply(Batch {
        version: dekto_core::PROTOCOL_VERSION,
        ops: vec![append(0, 70000)],
    })?;
    renderer.apply(&tree, &changes);
    renderer.key(&mut tree, "s", plain, true, false);
    assert_eq!(
        renderer.focus.target,
        Some(id(70004)),
        "new popover starts a new prefix after its initially focused Save"
    );
    Ok(())
}

/// Navigation without an eligible item preserves the layer as the key recipient.
#[test]
fn menu_navigation_without_items_preserves_layer_focus() -> TestResult {
    use dekto_core::Modifiers;
    for name in ["down", "up", "home", "end"] {
        let mut tree = dekto_core::Tree::default();
        tree.add_root(id(0))?;
        let mut renderer = crate::retained::Renderer::new(&tree, id(0));
        let mut config = declaration(PopoverAnchor::Point(
            [Finite::new(0.0).unwrap_or_else(|error| unreachable!("fixture point: {error}")); 2],
        ));
        config.navigation = PopoverNavigation::Menu;
        let mut layer = menu(config);
        layer.focusable = true.into();
        // One separator: not focusable.
        let ops = vec![
            view(70000, layer),
            append(0, 70000),
            view(70001, Props::default()),
            append(70000, 70001),
        ];
        let changes = tree.apply(Batch {
            version: dekto_core::PROTOCOL_VERSION,
            ops,
        })?;
        renderer.apply(&tree, &changes);
        assert_eq!(
            renderer.focus.target,
            Some(id(70000)),
            "pointer open focuses the layer"
        );
        renderer.focus_events();
        renderer.key(&mut tree, name, Modifiers::default(), true, false);
        let events = renderer.focus_events();
        assert_eq!(
            renderer.focus.target,
            Some(id(70000)),
            "{name}: focus left the menu layer; events {events:?}"
        );
    }
    Ok(())
}

/// GPUI replays held-button `MouseMove` events; these must preserve keyboard focus.
#[test]
fn menu_same_position_pointer_move_preserves_keyboard_focus() -> TestResult {
    let mut native = Headless::new()?;
    apply(&mut native, navigation_ops(PopoverNavigation::Menu))?;
    native.move_pointer((10.0, 10.0));
    native.key("down", dekto_core::Modifiers::default(), true, false);
    native.render_pass();
    native.take_events();
    // Same position: no motion happened.
    native.move_pointer((10.0, 10.0));
    let focus: Vec<_> = native
        .take_events()
        .iter()
        .filter(|event| event.kind == EventKind::Focus)
        .map(|event| event.node)
        .collect();
    assert!(
        focus.is_empty(),
        "a same-position move re-selected {focus:?}"
    );
    native.move_pointer((11.0, 10.0));
    assert!(
        native
            .take_events()
            .iter()
            .any(|event| event.node == id(70001) && event.kind == EventKind::Focus)
    );
    Ok(())
}

/// Extending a matching prefix must not alternate between Save and Save as.
#[test]
fn menu_longer_type_ahead_prefix_preserves_matching_focus() -> TestResult {
    use dekto_core::Modifiers;
    let (mut tree, mut renderer, _app) = type_ahead_fixture(PopoverNavigation::Menu)?;
    let plain = Modifiers::default();
    let mut seen = Vec::new();
    for key in ["s", "a", "v", "e"] {
        renderer.key(&mut tree, key, plain, true, false);
        seen.push(renderer.focus.target);
    }
    // Extending a matching prefix keeps Save selected.
    assert_eq!(
        seen,
        vec![Some(id(70001)); 4],
        "focus per keystroke of \"save\""
    );
    Ok(())
}

#[test]
fn menu_repeated_single_character_cycles_matching_items() -> TestResult {
    let (mut tree, mut renderer, _app) = type_ahead_fixture(PopoverNavigation::Menu)?;
    for expected in [70001, 70004, 70001] {
        renderer.key(
            &mut tree,
            "s",
            dekto_core::Modifiers::default(),
            true,
            false,
        );
        assert_eq!(renderer.focus.target, Some(id(expected)));
    }
    Ok(())
}

#[test]
fn menu_type_ahead_uses_typed_character_and_preserves_js_key_names() -> TestResult {
    use std::{cell::RefCell, rc::Rc};
    let events = Rc::new(RefCell::new(Vec::new()));
    let emitted = events.clone();
    let mut app = gpui::TestAppContext::single();
    let executor = app.background_executor.clone();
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
    let mut ops = navigation_ops(PopoverNavigation::Menu);
    for (node, label) in [(70001, "!Alert"), (70004, "ๆThai")] {
        ops.push(Op::Patch {
            id: id(node),
            props: PropsPatch {
                accessibility: Some(Box::new(Patch::Set(dekto_core::Accessibility {
                    label: dekto_core::AccessibilityText::new(label.to_owned())?,
                    ..Default::default()
                }))),
                ..Default::default()
            },
        });
    }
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
    })?;
    for (name, character, shift, expected) in [
        ("1", Some("!"), true, 70001),
        ("q", Some("ๆ"), false, 70004),
        ("!", None, false, 70001),
    ] {
        executor.advance_clock(std::time::Duration::from_millis(1001));
        events.borrow_mut().clear();
        let keystroke = gpui::Keystroke {
            key: name.to_owned(),
            key_char: character.map(str::to_owned),
            modifiers: gpui::Modifiers {
                shift,
                ..Default::default()
            },
        };
        cx.simulate_event(gpui::KeyDownEvent {
            keystroke: keystroke.clone(),
            is_held: false,
            prefer_character_input: false,
        });
        cx.simulate_event(gpui::KeyUpEvent { keystroke });
        assert!(
            events
                .borrow()
                .iter()
                .any(|event| event.node == id(expected) && event.kind == EventKind::Focus)
        );
        for down in [true, false] {
            assert!(events.borrow().iter().any(|event| match &event.kind {
                EventKind::KeyDown { key, .. } if down => key.as_str() == name,
                EventKind::KeyUp { key, .. } if !down => key.as_str() == name,
                _ => false,
            }));
        }
    }
    Ok(())
}
