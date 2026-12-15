//! Passive popovers: focus and modal scope stay put, and outside presses dismiss first.
use super::*;

fn passive_fixture(modal: bool) -> Result<Headless, Box<dyn std::error::Error>> {
    let mut native = Headless::new()?;
    let mut ops = Vec::new();
    if modal {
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
    for node in [65537, 65538] {
        ops.extend([
            view(
                node,
                Props {
                    focusable: true.into(),
                    press: true,
                    style: sized(100.0, 25.0).into(),
                    ..Props::default()
                },
            ),
            append(if modal { 65536 } else { 0 }, node),
        ]);
    }
    ops.extend([
        view(
            65539,
            Props {
                press: true,
                style: sized(20.0, 20.0).into(),
                ..Props::default()
            },
        ),
        append(65537, 65539),
    ]);
    apply(&mut native, ops)?;
    if !modal {
        native.key("tab", dekto_core::Modifiers::default(), true, false);
    }
    native.take_events();
    let mut config = declaration(PopoverAnchor::Node(id(65537)));
    config.navigation = PopoverNavigation::None;
    config.offset = NonNegative::new(100.0)?;
    let mut layer = menu(config);
    layer.focus_group = Some(dekto_core::FocusGroup::default());
    layer.focusable = true.into();
    apply(
        &mut native,
        vec![
            view(70000, layer),
            append(0, 70000),
            view(
                70001,
                Props {
                    focusable: true.into(),
                    press: true,
                    style: sized(100.0, 30.0).into(),
                    ..Props::default()
                },
            ),
            append(70000, 70001),
        ],
    )?;
    Ok(native)
}

#[test]
fn passive_preserves_focus_and_modal_scope_and_skips_tab() -> TestResult {
    for modal in [false, true] {
        let mut native = passive_fixture(modal)?;
        assert_eq!(native.blocking_test_focus(), Some(id(65537)));
        assert!(
            !native
                .take_events()
                .iter()
                .any(|event| matches!(event.kind, EventKind::Focus | EventKind::Blur))
        );
        let inside = native
            .painted_bounds(id(70001))
            .ok_or("passive item")?
            .center();
        native.press_down(inside);
        assert_eq!(native.blocking_test_focus(), Some(id(65537)));
        native.release(inside);
        assert!(
            native
                .take_events()
                .iter()
                .any(|event| event.node == id(70001) && event.kind == EventKind::Press)
        );
        native.key("down", dekto_core::Modifiers::default(), true, false);
        assert_eq!(native.blocking_test_focus(), Some(id(65537)));
        for expected in [65538, 65537, 65538] {
            native.key("tab", dekto_core::Modifiers::default(), true, false);
            assert_eq!(native.blocking_test_focus(), Some(id(expected)));
        }
        for expected in [65537, 65538] {
            native.key(
                "tab",
                dekto_core::Modifiers {
                    shift: true,
                    ..Default::default()
                },
                true,
                false,
            );
            assert_eq!(native.blocking_test_focus(), Some(id(expected)));
        }
        if modal {
            // A descendant change takes validate_popovers rather than refresh_layers.
            apply(
                &mut native,
                vec![Op::Patch {
                    id: id(65539),
                    props: PropsPatch {
                        hidden: Patch::Set(true),
                        ..PropsPatch::default()
                    },
                }],
            )?;
            assert_eq!(native.blocking_test_focus(), Some(id(65538)));
        }
        native.take_events();
        native.key("escape", dekto_core::Modifiers::default(), true, false);
        let events = native.take_events();
        assert_eq!(
            events
                .iter()
                .filter(|event| event.kind == EventKind::RequestClose)
                .map(|event| event.node)
                .collect::<Vec<_>>(),
            if modal { vec![id(65536)] } else { vec![] }
        );
    }
    Ok(())
}

#[test]
fn passive_anchor_press_is_exempt_and_outside_press_dismisses_before_focus_and_press() -> TestResult
{
    let mut native = passive_fixture(false)?;
    native.take_events();
    let anchor = native
        .painted_bounds(id(65539))
        .ok_or("anchor child")?
        .center();
    native.press_down(anchor);
    native.release(anchor);
    assert!(
        !native
            .take_events()
            .iter()
            .any(|event| event.kind == EventKind::RequestClose)
    );
    let outside = native.painted_bounds(id(65538)).ok_or("outside")?.center();
    native.press_down(outside);
    native.release(outside);
    assert_eq!(
        native
            .take_events()
            .into_iter()
            .filter(|event| matches!(
                event.kind,
                EventKind::RequestClose | EventKind::Blur | EventKind::Focus | EventKind::Press
            ))
            .map(|event| (event.node, event.kind))
            .collect::<Vec<_>>(),
        vec![
            (id(70000), EventKind::RequestClose),
            (id(65537), EventKind::Blur),
            (id(65538), EventKind::Focus),
            (id(65538), EventKind::Press),
        ]
    );
    assert!(native.painted_bounds(id(70000)).is_none());
    assert!(native.painted_bounds(id(70001)).is_none());
    let mut changed = declaration(PopoverAnchor::Node(id(65537)));
    changed.navigation = PopoverNavigation::None;
    changed.offset = NonNegative::new(101.0)?;
    apply(
        &mut native,
        vec![Op::Patch {
            id: id(70000),
            props: PropsPatch {
                view: Patch::Set(Layer::Popover(changed)).into(),
                ..PropsPatch::default()
            },
        }],
    )?;
    assert!(native.painted_bounds(id(70000)).is_none());
    native.press_down(outside);
    native.release(outside);
    assert!(
        !native
            .take_events()
            .iter()
            .any(|event| event.kind == EventKind::RequestClose)
    );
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
    let mut config = declaration(PopoverAnchor::Node(id(65537)));
    config.navigation = PopoverNavigation::None;
    apply(
        &mut native,
        vec![view(71000, menu(config)), append(0, 71000)],
    )?;
    assert!(native.painted_bounds(id(71000)).is_some());
    Ok(())
}

#[test]
fn passive_deactivation_dismisses_once_and_pointer_resolution_keeps_visible_focus() -> TestResult {
    let (mut tree, mut renderer, _app) = type_ahead_fixture(PopoverNavigation::None)?;
    // A native focus target outside the layer is kept even when the hit itself is focusable.
    let changes = tree.apply(Batch {
        version: dekto_core::PROTOCOL_VERSION,
        ops: vec![
            view(
                71000,
                Props {
                    focusable: true.into(),
                    ..Props::default()
                },
            ),
            append(0, 71000),
        ],
    })?;
    renderer.apply(&tree, &changes);
    renderer.change_focus(&tree, Some(id(71000)), true);
    renderer.focus_events();
    renderer.pointer_focus(&tree, Some(id(70001)));
    assert_eq!(renderer.focus.target, Some(id(71000)));
    assert!(renderer.focus.visible);
    assert!(renderer.focus_events().is_empty());
    renderer.window_active(&tree, false);
    assert!(
        renderer
            .popover_state(id(70000))
            .ok_or("popover")?
            .dismissed
    );
    assert_eq!(
        renderer
            .focus_events()
            .iter()
            .filter(|event| event.kind == EventKind::RequestClose)
            .count(),
        1
    );
    renderer.window_active(&tree, false);
    assert!(renderer.focus_events().is_empty());
    Ok(())
}

#[test]
fn passive_deactivation_skips_a_hidden_layer() -> TestResult {
    let (mut tree, mut renderer, _app) = type_ahead_fixture(PopoverNavigation::None)?;
    let changes = tree.apply(Batch {
        version: dekto_core::PROTOCOL_VERSION,
        ops: vec![Op::Patch {
            id: id(70000),
            props: PropsPatch {
                hidden: Patch::Set(true),
                ..PropsPatch::default()
            },
        }],
    })?;
    renderer.apply(&tree, &changes);
    renderer.focus_events();
    renderer.window_active(&tree, false);
    assert!(
        !renderer
            .popover_state(id(70000))
            .ok_or("popover")?
            .dismissed
    );
    assert!(renderer.focus_events().is_empty());
    Ok(())
}

#[test]
fn passive_does_not_raise_the_background_wheel_floor() -> TestResult {
    let mut native = Headless::new()?;
    let mut declaration = declaration(PopoverAnchor::Point([
        Finite::new(250.0)?,
        Finite::new(200.0)?,
    ]));
    declaration.navigation = PopoverNavigation::None;
    apply(
        &mut native,
        vec![
            view(
                65536,
                Props {
                    scroll: dekto_core::Scroll::Vertical,
                    style: sized(200.0, 100.0).into(),
                    ..Props::default()
                },
            ),
            append(0, 65536),
            view(
                65537,
                Props {
                    style: Style {
                        shrink: Some(NonNegative::ZERO),
                        ..sized(200.0, 1000.0)
                    }
                    .into(),
                    ..Props::default()
                },
            ),
            append(65536, 65537),
            view(70000, menu(declaration)),
            append(0, 70000),
        ],
    )?;
    native.scroll_at((50.0, 50.0), 0.0, -40.0);
    assert!(native.scroll_offset(id(65536)).ok_or("scroll")?.y > 0.0);
    assert!(native.painted_bounds(id(70000)).is_some());
    assert!(
        !native
            .take_events()
            .iter()
            .any(|event| event.kind == EventKind::RequestClose)
    );
    Ok(())
}

#[test]
fn passive_release_is_rejected_when_a_new_blocking_layer_opens_above_it() -> TestResult {
    let (mut tree, mut renderer, _app) = type_ahead_fixture(PopoverNavigation::None)?;
    assert!(renderer.in_pointer_scope(&tree, id(70001)));
    let changes = tree.apply(Batch {
        version: dekto_core::PROTOCOL_VERSION,
        ops: vec![
            view(
                71000,
                Props {
                    view: Layer::Modal(dekto_core::ModalLayer::default()).into(),
                    ..Props::default()
                },
            ),
            append(0, 71000),
        ],
    })?;
    renderer.apply(&tree, &changes);
    assert!(!renderer.in_pointer_scope(&tree, id(70001)));
    Ok(())
}

#[test]
fn passive_box_below_a_new_modal_does_not_suppress_pointer_focus() -> TestResult {
    let mut native = passive_fixture(false)?;
    let passive = native.painted_bounds(id(70000)).ok_or("passive box")?;
    apply(
        &mut native,
        vec![
            view(
                71000,
                Props {
                    view: Layer::Modal(dekto_core::ModalLayer::default()).into(),
                    ..Props::default()
                },
            ),
            append(0, 71000),
            view(
                71001,
                Props {
                    focusable: true.into(),
                    style: sized(100.0, 140.0).into(),
                    ..Props::default()
                },
            ),
            append(71000, 71001),
            view(
                71002,
                Props {
                    focusable: true.into(),
                    press: true,
                    style: sized(100.0, 30.0).into(),
                    ..Props::default()
                },
            ),
            append(71000, 71002),
        ],
    )?;
    assert_eq!(native.blocking_test_focus(), Some(id(71001)));
    let position = native
        .painted_bounds(id(71002))
        .ok_or("modal item")?
        .center();
    assert!(
        rect(passive.x, passive.y, passive.width, passive.height)
            .contains(&point(px(position.0), px(position.1)))
    );
    native.press_down(position);
    assert_eq!(native.blocking_test_focus(), Some(id(71002)));
    native.release(position);
    Ok(())
}
