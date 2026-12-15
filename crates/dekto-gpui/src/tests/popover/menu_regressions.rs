//! Regression tests for menu popovers: anchors, sheets, scroll and pointer edge cases.
use super::*;
use crate::tests::batch;

fn point_anchor() -> PopoverAnchor {
    PopoverAnchor::Point(
        [Finite::new(200.0).unwrap_or_else(|error| unreachable!("fixture coordinate: {error}")); 2],
    )
}

fn menu_props(anchor: PopoverAnchor) -> Props {
    let mut props = menu(PopoverLayer {
        navigation: PopoverNavigation::Menu,
        ..declaration(anchor)
    });
    props.focusable = true.into();
    props
}

fn item(width: f64) -> Props {
    Props {
        focusable: true.into(),
        press: true,
        style: sized(width, 30.0).into(),
        ..Props::default()
    }
}

fn patch_layer(node: u64, layer: Layer) -> Op {
    Op::Patch {
        id: id(node),
        props: PropsPatch {
            view: Patch::Set(layer).into(),
            ..PropsPatch::default()
        },
    }
}

fn dialog(open: bool) -> Layer {
    Layer::Modal(dekto_core::ModalLayer {
        open,
        animation: dekto_core::LayerAnimation::Fade,
    })
}

#[test]
fn first_frame_pointer_and_keys() -> TestResult {
    for (key, release_before_paint) in [
        (None, true),
        (None, false),
        (Some("down"), false),
        (Some("escape"), false),
    ] {
        let mut native = Headless::new()?;
        apply(
            &mut native,
            vec![view(65536, pointer_background()), append(0, 65536)],
        )?;
        native.take_events();
        native.blocking_test_before_paint(
            batch(vec![
                view(65537, menu_props(point_anchor())),
                append(0, 65537),
                view(65538, item(80.0)),
                append(65537, 65538),
            ]),
            key,
            release_before_paint,
            false,
        )?;
        if key.is_none() && !release_before_paint {
            native.release((10.0, 10.0));
        }
        let events = native.take_events();
        if key == Some("down") {
            assert_eq!(native.blocking_test_focus(), Some(id(65538)));
        }
        if key == Some("escape") {
            assert!(
                events
                    .iter()
                    .any(|event| event.node == id(65537) && event.kind == EventKind::RequestClose)
            );
        }
        if key.is_none() {
            assert!(
                !events
                    .iter()
                    .any(|event| event.kind == EventKind::RequestClose),
                "observed no light dismissal before first paint"
            );
            assert!(
                !events
                    .iter()
                    .any(|event| matches!(event.kind, EventKind::Press | EventKind::Blur))
            );
            assert_eq!(native.blocking_test_focus(), Some(id(65537)));
        }
    }
    Ok(())
}

#[test]
fn modal_and_existing_presses_before_first_frame() -> TestResult {
    for modal in [false, true] {
        for press_before_commit in [false, true] {
            for release_before_paint in [false, true] {
                let mut native = Headless::new()?;
                apply(
                    &mut native,
                    vec![view(65536, pointer_background()), append(0, 65536)],
                )?;
                native.take_events();
                let mut layer = menu_props(point_anchor());
                if modal {
                    layer.layer = Some(Box::new(dialog(true)));
                }
                native.blocking_test_before_paint(
                    batch(vec![view(65537, layer), append(0, 65537)]),
                    None,
                    release_before_paint,
                    press_before_commit,
                )?;
                if !release_before_paint {
                    native.release((10.0, 10.0));
                }
                assert!(!native.take_events().iter().any(|event| {
                    matches!(event.kind, EventKind::Press | EventKind::RequestClose)
                        || (event.node == id(65537) && event.kind == EventKind::Blur)
                }));
                assert_eq!(native.blocking_test_focus(), Some(id(65537)));
            }
        }
    }
    Ok(())
}

#[test]
fn later_popover_matches_earlier_anchor_and_quiet_frames_settle() -> TestResult {
    let mut native = Headless::new()?;
    apply(
        &mut native,
        vec![
            view(65536, menu_props(point_anchor())),
            append(0, 65536),
            view(65537, item(80.0)),
            append(65536, 65537),
        ],
    )?;
    let mut submenu = menu_props(PopoverAnchor::Node(id(65537)));
    submenu.layer = Some(Box::new(Layer::Popover(PopoverLayer {
        match_width: true,
        ..declaration(PopoverAnchor::Node(id(65537)))
    })));
    submenu.style = Style {
        height: Some(points(60.0)),
        ..Style::default()
    }
    .into();
    apply(&mut native, vec![view(65538, submenu), append(0, 65538)])?;
    native.next_frame();
    assert_eq!(
        native
            .painted_bounds(id(65538))
            .ok_or("submenu absent")?
            .width
            .to_bits(),
        80.0_f32.to_bits()
    );
    assert!(
        !native
            .take_events()
            .iter()
            .any(|event| event.kind == EventKind::RequestClose)
    );
    for _ in 0..12 {
        assert_eq!(native.next_frame(), 0);
    }
    Ok(())
}

#[test]
fn closing_dialog_above_menu() -> TestResult {
    let mut native = Headless::new()?;
    apply(
        &mut native,
        vec![view(65536, pointer_background()), append(0, 65536)],
    )?;
    native.press_down((10.0, 10.0));
    native.release((10.0, 10.0));
    apply(
        &mut native,
        vec![
            view(65537, menu_props(point_anchor())),
            append(0, 65537),
            view(65538, item(80.0)),
            append(65537, 65538),
        ],
    )?;
    native.key("down", dekto_core::Modifiers::default(), true, false);
    assert_eq!(native.blocking_test_focus(), Some(id(65538)));
    apply(
        &mut native,
        vec![
            view(
                65539,
                Props {
                    view: dialog(true).into(),
                    focusable: true.into(),
                    ..Props::default()
                },
            ),
            append(0, 65539),
        ],
    )?;
    native.advance_clock(201);
    native.next_frame();
    apply(&mut native, vec![patch_layer(65539, dialog(false))])?;
    assert_eq!(native.blocking_test_focus(), Some(id(65538)));
    native.take_events();
    native.key("down", dekto_core::Modifiers::default(), true, false);
    assert_eq!(native.blocking_test_focus(), Some(id(65538)));
    native.take_events();
    native.move_pointer((210.0, 210.0));
    let events = native.take_events();
    assert!(
        !events
            .iter()
            .any(|event| matches!(event.kind, EventKind::Blur | EventKind::Focus))
    );
    assert_eq!(
        native.blocking_test_focus(),
        Some(id(65538)),
        "occluded menu preserves its restored item"
    );
    native.press_down((10.0, 10.0));
    native.release((10.0, 10.0));
    assert!(
        !native
            .take_events()
            .iter()
            .any(|event| event.kind == EventKind::RequestClose)
    );
    native.advance_clock(201);
    native.next_frame();
    native.take_events();
    native.press_down((10.0, 10.0));
    native.release((10.0, 10.0));
    let events = native.take_events();
    assert!(
        events
            .iter()
            .any(|event| event.node == id(65537) && event.kind == EventKind::RequestClose)
    );
    native.move_pointer((290.0, 270.0));
    assert_eq!(native.blocking_test_focus(), Some(id(65537)));
    native.move_pointer((210.0, 210.0));
    assert_eq!(native.blocking_test_focus(), Some(id(65538)));
    native.take_events();
    native.press_down((210.0, 210.0));
    native.release((210.0, 210.0));
    assert!(
        native
            .take_events()
            .iter()
            .any(|event| event.node == id(65538) && event.kind == EventKind::Press)
    );
    assert!(native.take_render_diagnostics().is_empty());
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
    assert_eq!(native.blocking_test_focus(), Some(id(65536)));
    Ok(())
}

#[test]
fn mutual_match_width_and_self_anchor() -> TestResult {
    let mut native = Headless::new()?;
    let mut first = menu_props(point_anchor());
    first.style = sized(100.0, 60.0).into();
    let mut second = menu_props(point_anchor());
    second.style = sized(200.0, 60.0).into();
    let stretch = Props {
        style: Style {
            width: Some(Length::Percent(NonNegative::new(100.0)?)),
            height: Some(points(20.0)),
            ..Style::default()
        }
        .into(),
        ..Props::default()
    };
    apply(
        &mut native,
        vec![
            view(65536, first),
            append(0, 65536),
            view(65537, stretch.clone()),
            append(65536, 65537),
            view(65538, second),
            append(0, 65538),
            view(65539, stretch),
            append(65538, 65539),
        ],
    )?;
    let configs = [(65536, 65539), (65538, 65537)];
    let mut ops = Vec::new();
    for (node, anchor) in configs {
        ops.push(Op::Patch {
            id: id(node),
            props: PropsPatch {
                view: Patch::Set(Layer::Popover(PopoverLayer {
                    match_width: true,
                    navigation: PopoverNavigation::Menu,
                    ..declaration(PopoverAnchor::Node(id(anchor)))
                }))
                .into(),
                style: Patch::Set(
                    Style {
                        height: Some(points(60.0)),
                        ..Style::default()
                    }
                    .into(),
                ),
                ..PropsPatch::default()
            },
        });
    }
    apply(&mut native, ops)?;
    native.take_render_diagnostics();
    let events = native.take_events();
    for node in [65536, 65538] {
        assert_eq!(
            events
                .iter()
                .filter(|event| event.node == id(node) && event.kind == EventKind::RequestClose)
                .count(),
            1
        );
        assert!(native.painted_bounds(id(node)).is_none());
    }
    native.next_frame();
    for _ in 0..12 {
        assert_eq!(native.next_frame(), 0, "invalid anchors must settle");
    }
    assert!(
        !native
            .take_events()
            .iter()
            .any(|event| event.kind == EventKind::RequestClose)
    );
    assert!(native.take_render_diagnostics().is_empty());
    Ok(())
}

#[test]
fn self_and_subtree_anchors_remain_invalid() -> TestResult {
    let mut native = Headless::new()?;
    apply(
        &mut native,
        vec![
            view(65536, menu_props(point_anchor())),
            append(0, 65536),
            view(65537, item(80.0)),
            append(65536, 65537),
        ],
    )?;
    for anchor in [65537, 65536] {
        apply(
            &mut native,
            vec![patch_layer(
                65536,
                Layer::Popover(declaration(point_anchor())),
            )],
        )?;
        native.take_events();
        apply(
            &mut native,
            vec![patch_layer(
                65536,
                Layer::Popover(PopoverLayer {
                    match_width: true,
                    ..declaration(PopoverAnchor::Node(id(anchor)))
                }),
            )],
        )?;
        assert_eq!(
            native
                .take_events()
                .iter()
                .filter(|event| event.node == id(65536) && event.kind == EventKind::RequestClose)
                .count(),
            1
        );
        assert!(native.painted_bounds(id(65536)).is_none());
    }
    Ok(())
}
