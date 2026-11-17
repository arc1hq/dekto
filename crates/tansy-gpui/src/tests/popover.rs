//! Popover placement and invalidation through the production surface.
use crate::headless::Headless;
use crate::tests::OpenActive;
use gpui::{Bounds, point, px, size};
use tansy_core::{
    Batch, EventKind, Finite, Kind, Layer, Length, NodeId, NonNegative, Op, Patch, PopoverAlign,
    PopoverAnchor, PopoverInitialFocus, PopoverLayer, PopoverNavigation, PopoverSide, Props,
    PropsPatch, Style,
};

type TestResult = Result<(), Box<dyn std::error::Error>>;

fn id(value: u64) -> NodeId {
    NodeId::new(value).unwrap_or_else(|error| unreachable!("fixture ID: {error}"))
}
fn points(value: f64) -> Length {
    Length::Points(
        NonNegative::new(value).unwrap_or_else(|error| unreachable!("fixture length: {error}")),
    )
}
fn sized(width: f64, height: f64) -> Style {
    Style {
        width: Some(points(width)),
        height: Some(points(height)),
        ..Style::default()
    }
}
fn declaration(anchor: PopoverAnchor) -> PopoverLayer {
    PopoverLayer {
        anchor,
        side: PopoverSide::Bottom,
        align: PopoverAlign::Start,
        offset: NonNegative::ZERO,
        match_width: false,
        navigation: PopoverNavigation::Tab,
        initial_focus: PopoverInitialFocus::First,
    }
}
fn view(value: u64, props: Props) -> Op {
    Op::Create {
        id: id(value),
        kind: Kind::View(props),
    }
}
fn append(parent: u64, child: u64) -> Op {
    Op::Append {
        parent: id(parent),
        child: id(child),
    }
}
fn apply(native: &mut Headless, ops: Vec<Op>) -> TestResult {
    native.handle().submit(Batch {
        version: tansy_core::PROTOCOL_VERSION,
        ops,
    })?;
    native.apply_next()?;
    Ok(())
}
fn menu(declaration: PopoverLayer) -> Props {
    Props {
        view: Layer::Popover(declaration).into(),
        style: sized(100.0, 80.0).into(),
        ..Props::default()
    }
}
fn rect(x: f32, y: f32, width: f32, height: f32) -> Bounds<gpui::Pixels> {
    Bounds {
        origin: point(px(x), px(y)),
        size: size(px(width), px(height)),
    }
}

#[test]
fn flip_snap_align_and_oversize_arithmetic() {
    let anchor = PopoverAnchor::Point(
        [Finite::new(0.0).unwrap_or_else(|error| unreachable!("fixture coordinate: {error}")); 2],
    );
    let window = rect(0.0, 0.0, 640.0, 480.0);
    for (side, align, target, extent, expected) in [
        (
            PopoverSide::Bottom,
            PopoverAlign::Start,
            rect(20.0, 30.0, 50.0, 20.0),
            size(px(100.0), px(80.0)),
            rect(20.0, 50.0, 100.0, 80.0),
        ),
        (
            PopoverSide::Bottom,
            PopoverAlign::Start,
            rect(20.0, 450.0, 50.0, 20.0),
            size(px(100.0), px(80.0)),
            rect(20.0, 370.0, 100.0, 80.0),
        ),
        (
            PopoverSide::Bottom,
            PopoverAlign::Start,
            rect(20.0, 20.0, 50.0, 20.0),
            size(px(100.0), px(470.0)),
            rect(20.0, 10.0, 100.0, 470.0),
        ),
        (
            PopoverSide::Bottom,
            PopoverAlign::Start,
            rect(620.0, 20.0, 0.0, 0.0),
            size(px(100.0), px(80.0)),
            rect(540.0, 20.0, 100.0, 80.0),
        ),
        (
            PopoverSide::Bottom,
            PopoverAlign::Start,
            rect(620.0, 470.0, 0.0, 0.0),
            size(px(100.0), px(80.0)),
            rect(540.0, 390.0, 100.0, 80.0),
        ),
        (
            PopoverSide::Right,
            PopoverAlign::End,
            rect(620.0, 470.0, 0.0, 0.0),
            size(px(100.0), px(80.0)),
            rect(520.0, 390.0, 100.0, 80.0),
        ),
        (
            PopoverSide::Bottom,
            PopoverAlign::Center,
            rect(300.0, 220.0, 20.0, 20.0),
            size(px(800.0), px(600.0)),
            rect(0.0, 0.0, 800.0, 600.0),
        ),
    ] {
        let config = PopoverLayer {
            side,
            align,
            ..declaration(anchor)
        };
        assert_eq!(
            super::super::popover::placed(config, target, extent, window),
            expected
        );
    }
}

#[test]
// Integer point geometry must be exact after snapping.
#[allow(clippy::float_cmp)]
fn follows_anchor_and_translates_item_hits() -> TestResult {
    let mut native = Headless::new()?;
    let mut item = Props {
        press: true,
        style: sized(40.0, 30.0).into(),
        ..Props::default()
    };
    item.hover_style = Style {
        background: Some(tansy_core::Color::from([255, 0, 0, 255])),
        ..Style::default()
    }
    .into();
    apply(
        &mut native,
        vec![
            view(
                65536,
                Props {
                    style: sized(80.0, 40.0).into(),
                    ..Props::default()
                },
            ),
            append(0, 65536),
            view(65537, menu(declaration(PopoverAnchor::Node(id(65536))))),
            append(0, 65537),
            view(65538, item),
            append(65537, 65538),
        ],
    )?;
    let bounds = native.painted_bounds(id(65537)).ok_or("menu absent")?;
    assert_eq!(
        (bounds.x, bounds.y, bounds.width, bounds.height),
        (0.0, 40.0, 100.0, 80.0)
    );
    native.move_pointer((10.0, 50.0));
    assert!(native.hovered().contains(&id(65538)));
    native.press_down((10.0, 50.0));
    native.release((10.0, 50.0));
    assert!(
        native
            .take_events()
            .iter()
            .any(|event| event.node == id(65538) && event.kind == EventKind::Press)
    );
    apply(
        &mut native,
        vec![Op::Patch {
            id: id(65536),
            props: PropsPatch {
                style: Patch::Set(sized(80.0, 90.0).into()),
                ..PropsPatch::default()
            },
        }],
    )?;
    assert_eq!(
        native
            .painted_bounds(id(65537))
            .ok_or("moved menu absent")?
            .y,
        90.0
    );
    Ok(())
}

#[test]
fn invalid_anchor_closes_once_and_validity_rearms() -> TestResult {
    let mut native = Headless::new()?;
    apply(
        &mut native,
        vec![
            view(
                65536,
                Props {
                    style: sized(80.0, 40.0).into(),
                    ..Props::default()
                },
            ),
            append(0, 65536),
            view(65537, menu(declaration(PopoverAnchor::Node(id(65536))))),
            append(0, 65537),
        ],
    )?;
    for (hidden, expected) in [(true, 1), (true, 0), (false, 0), (true, 1)] {
        apply(
            &mut native,
            vec![Op::Patch {
                id: id(65536),
                props: PropsPatch {
                    hidden: Patch::Set(hidden),
                    ..PropsPatch::default()
                },
            }],
        )?;
        let count = native
            .take_events()
            .iter()
            .filter(|event| event.kind == EventKind::RequestClose)
            .count();
        if hidden {
            assert!(native.painted_bounds(id(65537)).is_none());
        }
        assert_eq!(count, expected);
        // An equal patch has no live changes and must not post again.
        if !hidden {
            assert_eq!(count, 0);
        }
    }
    apply(
        &mut native,
        vec![
            Op::Remove {
                parent: id(0),
                child: id(65536),
            },
            Op::Destroy { id: id(65536) },
        ],
    )?;
    assert!(native.painted_bounds(id(65537)).is_none());
    assert!(
        native
            .take_events()
            .iter()
            .all(|event| event.kind != EventKind::RequestClose)
    );
    Ok(())
}

#[test]
fn dangling_detached_hidden_self_and_foreign_anchors_are_invalid() -> TestResult {
    for anchor in [65536, 65537, 65538, 0, 99999] {
        let mut native = Headless::new()?;
        apply(
            &mut native,
            vec![
                view(65536, Props::default()),
                view(65537, menu(declaration(PopoverAnchor::Node(id(anchor))))),
                append(0, 65537),
                view(65538, Props::default()),
                append(65537, 65538),
            ],
        )?;
        assert!(native.painted_bounds(id(65537)).is_none());
        assert_eq!(
            native
                .take_events()
                .iter()
                .filter(|event| event.kind == EventKind::RequestClose)
                .count(),
            1
        );
        apply(&mut native, vec![view(65539, Props::default())])?;
        assert!(native.take_events().is_empty());
    }
    Ok(())
}

#[test]
fn never_painted_anchor_does_not_draw() -> TestResult {
    let mut native = Headless::new()?;
    let mut hidden = Props {
        style: sized(100.0, 20.0).into(),
        ..Props::default()
    };
    hidden.style = Style {
        margin: Some(tansy_core::Edges::from([Finite::new(1000.0)?; 4])),
        ..sized(100.0, 20.0)
    }
    .into();
    let clip = Props {
        style: Style {
            overflow: Some(tansy_core::Overflow::Hidden),
            ..sized(100.0, 100.0)
        }
        .into(),
        ..Props::default()
    };
    apply(
        &mut native,
        vec![
            view(65536, clip),
            append(0, 65536),
            view(65537, hidden),
            append(65536, 65537),
            view(65538, menu(declaration(PopoverAnchor::Node(id(65537))))),
            append(0, 65538),
        ],
    )?;
    assert!(native.painted_bounds(id(65538)).is_none());
    assert!(native.take_events().is_empty());
    native.press_down((500.0, 400.0));
    native.release((500.0, 400.0));
    assert_eq!(
        native.take_events(),
        vec![tansy_core::Event {
            node: id(65538),
            kind: EventKind::RequestClose
        }]
    );
    Ok(())
}

#[test]
// Integer point geometry must be exact after snapping.
#[allow(clippy::float_cmp)]
fn match_width_and_window_caps() -> TestResult {
    let mut native = Headless::new()?;
    let config = PopoverLayer {
        match_width: true,
        ..declaration(PopoverAnchor::Node(id(65536)))
    };
    apply(
        &mut native,
        vec![
            view(
                65536,
                Props {
                    style: sized(200.0, 40.0).into(),
                    ..Props::default()
                },
            ),
            append(0, 65536),
            view(65537, menu(config)),
            append(0, 65537),
        ],
    )?;
    native.next_frame();
    assert_eq!(
        native
            .painted_bounds(id(65537))
            .ok_or("matched menu absent")?
            .width,
        200.0
    );
    let huge = Props {
        style: sized(1000.0, 1000.0).into(),
        ..menu(declaration(PopoverAnchor::Point([
            Finite::new(630.0)?,
            Finite::new(470.0)?,
        ])))
    };
    apply(&mut native, vec![view(65538, huge), append(0, 65538)])?;
    let bounds = native
        .painted_bounds(id(65538))
        .ok_or("capped menu absent")?;
    assert_eq!(
        (bounds.x, bounds.y, bounds.width, bounds.height),
        (0.0, 0.0, 640.0, 480.0)
    );
    Ok(())
}

#[test]
fn thousand_popovers_validate_with_one_bounded_walk_each() -> TestResult {
    let mut native = Headless::new()?;
    let mut ops = vec![
        view(
            65536,
            Props {
                style: sized(20.0, 20.0).into(),
                ..Props::default()
            },
        ),
        append(0, 65536),
    ];
    for index in 0..1000 {
        ops.extend([
            view(
                65537 + index,
                menu(declaration(PopoverAnchor::Node(id(65536)))),
            ),
            append(0, 65537 + index),
        ]);
    }
    super::super::popover::VALIDATION_STEPS.with(|steps| steps.set(0));
    apply(&mut native, ops)?;
    super::super::popover::VALIDATION_STEPS.with(|steps| assert_eq!(steps.get(), 1000));
    super::super::popover::VALIDATION_STEPS.with(|steps| steps.set(0));
    apply(
        &mut native,
        vec![
            Op::Remove {
                parent: id(0),
                child: id(65536),
            },
            append(0, 65536),
        ],
    )?;
    super::super::popover::VALIDATION_STEPS.with(|steps| assert_eq!(steps.get(), 1000));
    Ok(())
}

#[test]
fn foreign_root_and_hidden_ancestor_fail_validation() -> TestResult {
    let mut tree = tansy_core::Tree::default();
    tree.add_root(id(0))?;
    tree.add_root(id(1))?;
    tree.apply(Batch {
        version: tansy_core::PROTOCOL_VERSION,
        ops: vec![
            view(
                65536,
                Props {
                    hidden: true,
                    ..Props::default()
                },
            ),
            append(1, 65536),
            view(65537, Props::default()),
            append(65536, 65537),
        ],
    })?;
    assert!(!super::super::popover::valid_anchor(
        &tree,
        id(0),
        id(65538),
        PopoverAnchor::Node(id(65537)),
        |_| true,
    ));
    assert!(!super::super::popover::valid_anchor(
        &tree,
        id(1),
        id(65538),
        PopoverAnchor::Node(id(65537)),
        |_| true,
    ));
    Ok(())
}

#[test]
fn anchor_loss_transitions_post_once_for_each_structural_cause() -> TestResult {
    for cause in [
        "destroy",
        "detach",
        "foreign",
        "descendant",
        "hidden_ancestor",
    ] {
        let mut tree = tansy_core::Tree::default();
        tree.add_root(id(0))?;
        tree.add_root(id(1))?;
        let mut renderer = super::super::Renderer::new(&tree, id(0));
        let initial = Batch {
            version: tansy_core::PROTOCOL_VERSION,
            ops: vec![
                view(65536, Props::default()),
                append(0, 65536),
                view(65537, Props::default()),
                append(65536, 65537),
                view(65538, menu(declaration(PopoverAnchor::Node(id(65537))))),
                append(0, 65538),
            ],
        };
        let changes = tree.apply(initial)?;
        renderer.apply(&tree, &changes);
        assert!(renderer.focus_events().is_empty());
        let mut ops = vec![Op::Remove {
            parent: id(65536),
            child: id(65537),
        }];
        match cause {
            "destroy" => ops.push(Op::Destroy { id: id(65537) }),
            "foreign" => ops.push(append(1, 65537)),
            "descendant" => ops.push(append(65538, 65537)),
            "hidden_ancestor" => {
                ops.clear();
                ops.push(Op::Patch {
                    id: id(65536),
                    props: PropsPatch {
                        hidden: Patch::Set(true),
                        ..PropsPatch::default()
                    },
                });
            }
            _ => {}
        }
        let changes = tree.apply(Batch {
            version: tansy_core::PROTOCOL_VERSION,
            ops,
        })?;
        if cause == "foreign" {
            // A surface derives one native root; exercise cross-root validation directly.
            renderer.validate_popovers(&tree);
        } else {
            renderer.apply(&tree, &changes);
        }
        assert!(
            !renderer
                .popovers
                .get(&id(65538))
                .ok_or("popover absent")?
                .valid,
            "{cause}"
        );
        assert_eq!(
            renderer
                .focus_events()
                .iter()
                .filter(|event| event.kind == EventKind::RequestClose)
                .count(),
            1,
            "{cause}"
        );
        let changes = tree.apply(Batch {
            version: tansy_core::PROTOCOL_VERSION,
            ops: vec![view(65539, Props::default()), append(0, 65539)],
        })?;
        renderer.apply(&tree, &changes);
        assert!(renderer.focus_events().is_empty(), "{cause}");
    }
    Ok(())
}

#[test]
// Integer point geometry must be exact after snapping.
#[allow(clippy::float_cmp)]
fn match_width_follows_resize_and_ignores_horizontal_sides() -> TestResult {
    for side in [
        PopoverSide::Top,
        PopoverSide::Bottom,
        PopoverSide::Left,
        PopoverSide::Right,
    ] {
        let mut native = Headless::new()?;
        native.set_scale_factor(2.0)?;
        let config = PopoverLayer {
            match_width: true,
            side,
            ..declaration(PopoverAnchor::Node(id(65536)))
        };
        apply(
            &mut native,
            vec![
                view(
                    65536,
                    Props {
                        style: sized(200.0, 40.0).into(),
                        ..Props::default()
                    },
                ),
                append(0, 65536),
                view(65537, menu(config)),
                append(0, 65537),
            ],
        )?;
        native.next_frame();
        apply(
            &mut native,
            vec![Op::Patch {
                id: id(65536),
                props: PropsPatch {
                    style: Patch::Set(sized(240.0, 40.0).into()),
                    ..PropsPatch::default()
                },
            }],
        )?;
        native.next_frame();
        let width = native
            .painted_bounds(id(65537))
            .ok_or("resized menu absent")?
            .width;
        assert_eq!(
            width,
            if matches!(side, PopoverSide::Top | PopoverSide::Bottom) {
                240.0
            } else {
                100.0
            }
        );
        assert_eq!(native.next_frame(), 0);
    }
    Ok(())
}

#[test]
fn content_size_own_constraints_and_device_pixel_translation() -> TestResult {
    let mut native = Headless::new()?;
    native.set_scale_factor(2.0)?;
    let declaration = declaration(PopoverAnchor::Point([
        Finite::new(10.25)?,
        Finite::new(20.25)?,
    ]));
    let props = Props {
        style: Style {
            min_width: Some(points(60.0)),
            max_width: Some(points(80.0)),
            margin: Some(tansy_core::Edges::from([Finite::new(20.0)?; 4])),
            ..Style::default()
        }
        .into(),
        ..menu(declaration)
    };
    apply(
        &mut native,
        vec![
            view(65536, props),
            append(0, 65536),
            view(
                65537,
                Props {
                    style: sized(50.0, 30.0).into(),
                    ..Props::default()
                },
            ),
            append(65536, 65537),
        ],
    )?;
    let bounds = native
        .painted_bounds(id(65536))
        .ok_or("content-sized menu absent")?;
    assert_eq!(
        (bounds.x, bounds.y, bounds.width, bounds.height),
        (10.5, 20.5, 60.0, 30.0)
    );
    Ok(())
}

#[test]
fn switching_layer_variants_keeps_blocking_and_rearms_show() -> TestResult {
    let mut native = Headless::new()?;
    let modal = Layer::Modal(tansy_core::ModalLayer::default());
    let layer = Props {
        view: modal.into(),
        style: sized(100.0, 80.0).into(),
        ..Props::default()
    };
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
            view(65537, layer),
            append(0, 65537),
        ],
    )?;
    native.take_events();
    let popover = Layer::Popover(declaration(PopoverAnchor::Point([Finite::new(10.0)?; 2])));
    apply(
        &mut native,
        vec![Op::Patch {
            id: id(65537),
            props: PropsPatch {
                view: Patch::Set(popover).into(),
                ..PropsPatch::default()
            },
        }],
    )?;
    assert!(native.take_events().is_empty());
    native.press_down((500.0, 400.0));
    native.release((500.0, 400.0));
    assert!(
        native
            .take_events()
            .iter()
            .any(|event| event.node == id(65537) && event.kind == EventKind::RequestClose)
    );
    apply(
        &mut native,
        vec![Op::Patch {
            id: id(65537),
            props: PropsPatch {
                view: Patch::Set(modal).into(),
                ..PropsPatch::default()
            },
        }],
    )?;
    assert_eq!(
        native
            .take_events()
            .iter()
            .filter(|event| event.node == id(65537) && event.kind == EventKind::Show)
            .count(),
        1
    );
    Ok(())
}

fn pointer_background() -> Props {
    Props {
        press: true,
        focusable: true,
        style: sized(640.0, 480.0).into(),
        hover_style: Style {
            cursor: Some(tansy_core::Cursor::Pointer),
            ..Style::default()
        }
        .into(),
        pressed_style: Style {
            background: Some(tansy_core::Color::from([255, 0, 0, 255])),
            ..Style::default()
        }
        .into(),
        ..Props::default()
    }
}

#[test]
fn pointer_dismissal_consumes_all_buttons_before_focus_and_press() -> TestResult {
    use gpui::{MouseButton, TestAppContext};
    use std::{cell::RefCell, rc::Rc};
    for button in [MouseButton::Left, MouseButton::Right, MouseButton::Middle] {
        let events = Rc::new(RefCell::new(Vec::new()));
        let emitted = events.clone();
        let mut app = TestAppContext::single();
        let (entity, cx) = app.add_active_window_view(move |window, cx| {
            let mut tree = tansy_core::Tree::default();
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
                            version: tansy_core::PROTOCOL_VERSION,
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
        menu_props.focusable = true;
        cx.update(|_, cx| {
            entity.update(cx, |surface, cx| {
                surface.apply(
                    Batch {
                        version: tansy_core::PROTOCOL_VERSION,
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
            assert_eq!(renderer.cursor(), tansy_core::Cursor::Default);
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
                surface.renderer.focus.last_input = super::super::focus::LastInput::Keyboard;
            });
        });
        cx.simulate_mouse_down(outside, button, gpui::Modifiers::default());
        cx.update(|_, cx| {
            let renderer = &entity.read(cx).renderer;
            assert_eq!(
                renderer.focus.last_input == super::super::focus::LastInput::Pointer,
                matches!(button, MouseButton::Left | MouseButton::Right)
            );
            assert!(renderer.pressed().is_empty());
            assert_eq!(renderer.focus.target, before_focus);
        });
        cx.simulate_mouse_up(outside, button, gpui::Modifiers::default());
        assert_eq!(
            *events.borrow(),
            vec![tansy_core::Event {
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
                    view: Layer::Modal(tansy_core::ModalLayer::default()).into(),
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
    native.key("escape", tansy_core::Modifiers::default(), true, false);
    assert_eq!(
        native.take_events(),
        vec![tansy_core::Event {
            node: id(65537),
            kind: EventKind::RequestClose
        }]
    );
    native.deactivate();
    assert_eq!(
        native.take_events(),
        vec![tansy_core::Event {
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
                        scroll: tansy_core::Scroll::Vertical,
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
        vec![tansy_core::Event {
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
        vec![tansy_core::Event {
            node: id(65536),
            kind: EventKind::RequestClose
        }]
    );
    Ok(())
}

fn navigation_ops(navigation: PopoverNavigation) -> Vec<Op> {
    let mut config = declaration(PopoverAnchor::Point(
        [Finite::new(0.0).unwrap_or_else(|error| unreachable!("fixture point: {error}")); 2],
    ));
    config.navigation = navigation;
    if navigation == PopoverNavigation::None {
        config.initial_focus = tansy_core::PopoverInitialFocus::Checked;
    }
    let mut layer = menu(config);
    layer.focusable = true;
    let mut ops = vec![view(70000, layer), append(0, 70000)];
    for index in 1..=4 {
        ops.extend([
            view(
                70000 + index,
                Props {
                    focusable: index != 2,
                    hidden: index == 3,
                    press: true,
                    focus_style: Style {
                        background: Some(tansy_core::Color::from([0, 180, 0, 255])),
                        ..Style::default()
                    }
                    .into(),
                    style: sized(100.0, 20.0).into(),
                    ..Props::default()
                },
            ),
            append(70000, 70000 + index),
        ]);
    }
    ops.extend([
        view(
            70005,
            Props {
                focusable: true,
                ..Props::default()
            },
        ),
        append(70003, 70005),
    ]);
    ops
}

#[test]
fn menu_initial_modality_navigation_and_activation_need_no_js() -> TestResult {
    use super::super::{Renderer, focus::LastInput};
    use tansy_core::{Modifiers, Tree};
    for keyboard in [false, true] {
        let mut tree = Tree::default();
        tree.add_root(id(0))?;
        let mut renderer = Renderer::new(&tree, id(0));
        if keyboard {
            renderer.key(&mut tree, "enter", Modifiers::default(), true, false);
        }
        let changes = tree.apply(Batch {
            version: tansy_core::PROTOCOL_VERSION,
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
    use super::super::Renderer;
    use tansy_core::{Modifiers, Tree};
    for name in ["up", "down"] {
        let mut tree = Tree::default();
        tree.add_root(id(0))?;
        let mut renderer = Renderer::new(&tree, id(0));
        let changes = tree.apply(Batch {
            version: tansy_core::PROTOCOL_VERSION,
            ops: navigation_ops(PopoverNavigation::Menu),
        })?;
        renderer.apply(&tree, &changes);
        renderer.key(&mut tree, name, Modifiers::default(), true, false);
        assert_eq!(
            renderer.focus.target,
            Some(id(if name == "up" { 70004 } else { 70001 }))
        );
    }
    let mut tree = tansy_core::Tree::default();
    tree.add_root(id(0))?;
    let mut renderer = Renderer::new(&tree, id(0));
    let mut ops = navigation_ops(PopoverNavigation::Menu);
    for value in [70000, 70001, 70004] {
        ops.push(Op::Patch {
            id: id(value),
            props: PropsPatch {
                focusable: Patch::Set(false),
                ..PropsPatch::default()
            },
        });
    }
    let changes = tree.apply(Batch {
        version: tansy_core::PROTOCOL_VERSION,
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
        Some(tansy_core::Color::from([0, 180, 0, 255]))
    );
    native.move_pointer((11.0, 10.0));
    assert!(native.take_events().is_empty());
    native.key("down", tansy_core::Modifiers::default(), true, false);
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
                        view: Layer::Modal(tansy_core::ModalLayer::default()).into(),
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
                    focusable: true,
                    style: sized(80.0, 20.0).into(),
                    ..Props::default()
                },
            ),
            append(if dialog { 65536 } else { 0 }, 65537),
        ]);
        apply(&mut native, ops)?;
        native.key("tab", tansy_core::Modifiers::default(), true, false);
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
        native.key("tab", tansy_core::Modifiers::default(), true, false);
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
            native.key("tab", tansy_core::Modifiers::default(), true, false);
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
    layer.focusable = true;
    let mut ops = vec![
        view(70000, layer),
        append(0, 70000),
        view(
            70001,
            Props {
                scroll: tansy_core::Scroll::Vertical,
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
                    focusable: true,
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
    native.key("end", tansy_core::Modifiers::default(), true, false);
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
    native.key("down", tansy_core::Modifiers::default(), true, true);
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

fn type_ahead_fixture(
    navigation: PopoverNavigation,
) -> Result<
    (
        tansy_core::Tree,
        super::super::Renderer,
        gpui::TestAppContext,
    ),
    Box<dyn std::error::Error>,
> {
    let mut tree = tansy_core::Tree::default();
    tree.add_root(id(0))?;
    let mut renderer = super::super::Renderer::new(&tree, id(0));
    let app = gpui::TestAppContext::single();
    app.update(|cx| renderer.prepare_modal_commit(cx));
    let mut ops = navigation_ops(navigation);
    for (node, label) in [
        (70001, "Save"),
        (70002, "Secret"),
        (70003, "Sales"),
        (70004, "Save as"),
    ] {
        ops.push(Op::Patch {
            id: id(node),
            props: PropsPatch {
                accessibility: Some(Box::new(Patch::Set(tansy_core::Accessibility {
                    label: tansy_core::AccessibilityText::new(label.to_owned())?,
                    ..tansy_core::Accessibility::default()
                }))),
                ..PropsPatch::default()
            },
        });
    }
    let changes = tree.apply(Batch {
        version: tansy_core::PROTOCOL_VERSION,
        ops,
    })?;
    renderer.apply(&tree, &changes);
    Ok((tree, renderer, app))
}

#[test]
fn menu_type_ahead_uses_fake_clock_wrap_and_native_focus_without_js() -> TestResult {
    use std::time::Duration;
    use tansy_core::Modifiers;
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
    use tansy_core::Modifiers;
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
    use std::time::Duration;
    use tansy_core::Modifiers;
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
                .popovers
                .get(&id(70000))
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
    use tansy_core::Modifiers;
    let (mut tree, mut renderer, app) = type_ahead_fixture(PopoverNavigation::Menu)?;
    let changes = tree.apply(Batch {
        version: tansy_core::PROTOCOL_VERSION,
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
    let mut state = super::super::popover::TypeAhead::default();
    for _ in 0..20_000 {
        state.append('İ', app.background_executor.now());
    }
    assert!(state.overflow);
    assert!(state.prefix.len() <= 3 * tansy_core::MAX_ACCESSIBILITY_TEXT_BYTES);
    app.background_executor
        .advance_clock(std::time::Duration::from_millis(1001));
    state.append('S', app.background_executor.now());
    assert!(!state.overflow);
    assert_eq!(state.prefix, "s");
}

#[test]
fn menu_type_ahead_buffer_survives_commit_but_not_popover_removal() -> TestResult {
    let (mut tree, mut renderer, _app) = type_ahead_fixture(PopoverNavigation::Menu)?;
    let plain = tansy_core::Modifiers::default();
    renderer.key(&mut tree, "s", plain, true, false);
    let changes = tree.apply(Batch {
        version: tansy_core::PROTOCOL_VERSION,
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
        version: tansy_core::PROTOCOL_VERSION,
        ops: vec![Op::Remove {
            parent: id(0),
            child: id(70000),
        }],
    })?;
    renderer.apply(&tree, &changes);
    let changes = tree.apply(Batch {
        version: tansy_core::PROTOCOL_VERSION,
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
    use tansy_core::Modifiers;
    for name in ["down", "up", "home", "end"] {
        let mut tree = tansy_core::Tree::default();
        tree.add_root(id(0))?;
        let mut renderer = super::super::Renderer::new(&tree, id(0));
        let mut config = declaration(PopoverAnchor::Point(
            [Finite::new(0.0).unwrap_or_else(|error| unreachable!("fixture point: {error}")); 2],
        ));
        config.navigation = PopoverNavigation::Menu;
        let mut layer = menu(config);
        layer.focusable = true;
        // One separator: not focusable.
        let ops = vec![
            view(70000, layer),
            append(0, 70000),
            view(70001, Props::default()),
            append(70000, 70001),
        ];
        let changes = tree.apply(Batch {
            version: tansy_core::PROTOCOL_VERSION,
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
    native.key("down", tansy_core::Modifiers::default(), true, false);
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
    use tansy_core::Modifiers;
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

/// An anchor inside a closed modal cannot keep a popover blocking the window.
#[test]
fn menu_anchor_inside_closed_modal_is_invalid() -> TestResult {
    let mut tree = tansy_core::Tree::default();
    tree.add_root(id(0))?;
    let mut renderer = super::super::Renderer::new(&tree, id(0));
    let mut config = declaration(PopoverAnchor::Node(id(65537)));
    config.navigation = PopoverNavigation::Menu;
    let ops = vec![
        view(
            65536,
            Props {
                view: Layer::Modal(tansy_core::ModalLayer {
                    open: false,
                    ..tansy_core::ModalLayer::default()
                })
                .into(),
                ..Props::default()
            },
        ),
        append(0, 65536),
        view(65537, Props::default()),
        append(65536, 65537),
        view(70000, menu(config)),
        append(0, 70000),
    ];
    let changes = tree.apply(Batch {
        version: tansy_core::PROTOCOL_VERSION,
        ops,
    })?;
    renderer.apply(&tree, &changes);
    assert!(!renderer.shown(&tree, id(65537)), "anchor is not shown");
    assert_eq!(
        renderer.topmost_blocking, None,
        "a popover anchored inside a closed modal still blocks"
    );
    assert_eq!(
        renderer
            .focus_events()
            .iter()
            .filter(|event| event.node == id(70000) && event.kind == EventKind::RequestClose)
            .count(),
        1
    );
    assert!(
        !renderer
            .popovers
            .get(&id(70000))
            .ok_or("missing popover")?
            .valid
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
            tansy_core::Modifiers::default(),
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
        let mut tree = tansy_core::Tree::default();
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
                accessibility: Some(Box::new(Patch::Set(tansy_core::Accessibility {
                    label: tansy_core::AccessibilityText::new(label.to_owned())?,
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
                    version: tansy_core::PROTOCOL_VERSION,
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

#[test]
fn closing_anchor_modal_hides_popover_and_requests_close_once_per_loss() -> TestResult {
    let mut native = Headless::new()?;
    apply(
        &mut native,
        vec![
            view(
                65536,
                Props {
                    view: Layer::Modal(tansy_core::ModalLayer::default()).into(),
                    ..Default::default()
                },
            ),
            append(0, 65536),
            view(
                65537,
                Props {
                    style: sized(40.0, 20.0).into(),
                    ..Default::default()
                },
            ),
            append(65536, 65537),
            view(70000, menu(declaration(PopoverAnchor::Node(id(65537))))),
            append(0, 70000),
        ],
    )?;
    assert!(native.painted_bounds(id(70000)).is_some());
    native.take_events();
    for (open, expected) in [(false, 1), (false, 0), (true, 0), (false, 1)] {
        apply(
            &mut native,
            vec![Op::Patch {
                id: id(65536),
                props: PropsPatch {
                    view: Patch::Set(Layer::Modal(tansy_core::ModalLayer {
                        open,
                        ..Default::default()
                    }))
                    .into(),
                    ..Default::default()
                },
            }],
        )?;
        assert_eq!(native.painted_bounds(id(70000)).is_some(), open);
        assert_eq!(
            native
                .take_events()
                .iter()
                .filter(|event| event.node == id(70000) && event.kind == EventKind::RequestClose)
                .count(),
            expected
        );
    }
    Ok(())
}

#[cfg(test)]
mod menufix2 {
    use super::*;

    fn batch(ops: Vec<Op>) -> Batch {
        Batch {
            version: tansy_core::PROTOCOL_VERSION,
            ops,
        }
    }

    fn point_anchor() -> PopoverAnchor {
        PopoverAnchor::Point(
            [Finite::new(200.0).unwrap_or_else(|error| unreachable!("fixture coordinate: {error}"));
                2],
        )
    }

    fn menu_props(anchor: PopoverAnchor) -> Props {
        let mut props = menu(PopoverLayer {
            navigation: PopoverNavigation::Menu,
            ..declaration(anchor)
        });
        props.focusable = true;
        props
    }

    fn item(width: f64) -> Props {
        Props {
            focusable: true,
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
        Layer::Modal(tansy_core::ModalLayer {
            open,
            animation: tansy_core::LayerAnimation::Fade,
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
                        .any(|event| event.node == id(65537)
                            && event.kind == EventKind::RequestClose)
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
        native.key("down", tansy_core::Modifiers::default(), true, false);
        assert_eq!(native.blocking_test_focus(), Some(id(65538)));
        apply(
            &mut native,
            vec![
                view(
                    65539,
                    Props {
                        view: dialog(true).into(),
                        focusable: true,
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
        native.key("down", tansy_core::Modifiers::default(), true, false);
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
            assert_eq!(native.take_events().iter().filter(|event| event.node == id(65536) && event.kind == EventKind::RequestClose).count(), 1);
            assert!(native.painted_bounds(id(65536)).is_none());
        }
        Ok(())
    }
}

#[test]
fn menu_anchor_inside_closed_sheet_is_invalid() -> TestResult {
    let mut tree = tansy_core::Tree::default();
    tree.add_root(id(0))?;
    let mut renderer = super::super::Renderer::new(&tree, id(0));
    let mut config = declaration(PopoverAnchor::Node(id(65537)));
    config.navigation = PopoverNavigation::Menu;
    let ops = vec![
        view(
            65536,
            Props {
                view: Layer::Sheet(tansy_core::SheetLayer { open: false }).into(),
                ..Props::default()
            },
        ),
        append(0, 65536),
        view(65537, Props::default()),
        append(65536, 65537),
        view(70000, menu(config)),
        append(0, 70000),
    ];
    let changes = tree.apply(Batch {
        version: tansy_core::PROTOCOL_VERSION,
        ops,
    })?;
    renderer.apply(&tree, &changes);
    assert!(!renderer.shown(&tree, id(65537)), "anchor is not shown");
    assert_eq!(
        renderer.topmost_blocking, None,
        "a popover anchored inside a closed sheet still blocks"
    );
    assert_eq!(
        renderer
            .focus_events()
            .iter()
            .filter(|event| event.node == id(70000) && event.kind == EventKind::RequestClose)
            .count(),
        1
    );
    assert!(
        !renderer
            .popovers
            .get(&id(70000))
            .ok_or("missing popover")?
            .valid
    );
    Ok(())
}

#[test]
fn closing_anchor_sheet_hides_popover_and_requests_close_once_per_loss() -> TestResult {
    let mut native = Headless::new()?;
    apply(
        &mut native,
        vec![
            view(
                65536,
                Props {
                    view: Layer::Sheet(tansy_core::SheetLayer::default()).into(),
                    ..Default::default()
                },
            ),
            append(0, 65536),
            view(
                65537,
                Props {
                    style: sized(40.0, 20.0).into(),
                    ..Default::default()
                },
            ),
            append(65536, 65537),
            view(70000, menu(declaration(PopoverAnchor::Node(id(65537))))),
            append(0, 70000),
        ],
    )?;
    assert!(native.painted_bounds(id(70000)).is_some());
    native.take_events();
    for (open, expected) in [(false, 1), (false, 0), (true, 0), (false, 1)] {
        apply(
            &mut native,
            vec![Op::Patch {
                id: id(65536),
                props: PropsPatch {
                    view: Patch::Set(Layer::Sheet(tansy_core::SheetLayer { open })).into(),
                    ..Default::default()
                },
            }],
        )?;
        assert_eq!(native.painted_bounds(id(70000)).is_some(), open);
        assert_eq!(
            native
                .take_events()
                .iter()
                .filter(|event| event.node == id(70000) && event.kind == EventKind::RequestClose)
                .count(),
            expected
        );
    }
    Ok(())
}

#[test]
fn revalidating_a_lower_popover_preserves_the_topmost_open_sheet() -> TestResult {
    let mut native = Headless::new()?;
    apply(
        &mut native,
        vec![
            view(
                65536,
                Props {
                    style: sized(20.0, 20.0).into(),
                    ..Props::default()
                },
            ),
            append(0, 65536),
            view(65537, menu(declaration(PopoverAnchor::Node(id(65536))))),
            append(0, 65537),
            view(
                65538,
                Props {
                    view: Layer::Sheet(tansy_core::SheetLayer::default()).into(),
                    ..Props::default()
                },
            ),
            append(0, 65538),
        ],
    )?;
    apply(
        &mut native,
        vec![Op::Patch {
            id: id(65536),
            props: PropsPatch {
                hidden: Patch::Set(true),
                ..PropsPatch::default()
            },
        }],
    )?;
    native.take_events();
    native.key("escape", tansy_core::Modifiers::default(), true, false);
    assert_eq!(
        native
            .take_events()
            .iter()
            .filter(|event| event.kind == EventKind::RequestClose)
            .map(|event| event.node)
            .collect::<Vec<_>>(),
        vec![id(65538)]
    );
    Ok(())
}

fn passive_fixture(modal: bool) -> Result<Headless, Box<dyn std::error::Error>> {
    let mut native = Headless::new()?;
    let mut ops = Vec::new();
    if modal {
        ops.extend([
            view(
                65536,
                Props {
                    view: Layer::Modal(tansy_core::ModalLayer::default()).into(),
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
                    focusable: true,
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
        native.key("tab", tansy_core::Modifiers::default(), true, false);
    }
    native.take_events();
    let mut config = declaration(PopoverAnchor::Node(id(65537)));
    config.navigation = PopoverNavigation::None;
    config.offset = NonNegative::new(100.0)?;
    let mut layer = menu(config);
    layer.focus_group = Some(tansy_core::FocusGroup::default());
    layer.focusable = true;
    apply(
        &mut native,
        vec![
            view(70000, layer),
            append(0, 70000),
            view(
                70001,
                Props {
                    focusable: true,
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
        native.key("down", tansy_core::Modifiers::default(), true, false);
        assert_eq!(native.blocking_test_focus(), Some(id(65537)));
        for expected in [65538, 65537, 65538] {
            native.key("tab", tansy_core::Modifiers::default(), true, false);
            assert_eq!(native.blocking_test_focus(), Some(id(expected)));
        }
        for expected in [65537, 65538] {
            native.key(
                "tab",
                tansy_core::Modifiers {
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
        native.key("escape", tansy_core::Modifiers::default(), true, false);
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
        version: tansy_core::PROTOCOL_VERSION,
        ops: vec![
            view(
                71000,
                Props {
                    focusable: true,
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
            .popovers
            .get(&id(70000))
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
        version: tansy_core::PROTOCOL_VERSION,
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
            .popovers
            .get(&id(70000))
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
                    scroll: tansy_core::Scroll::Vertical,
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
        version: tansy_core::PROTOCOL_VERSION,
        ops: vec![
            view(
                71000,
                Props {
                    view: Layer::Modal(tansy_core::ModalLayer::default()).into(),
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
                    view: Layer::Modal(tansy_core::ModalLayer::default()).into(),
                    ..Props::default()
                },
            ),
            append(0, 71000),
            view(
                71001,
                Props {
                    focusable: true,
                    style: sized(100.0, 140.0).into(),
                    ..Props::default()
                },
            ),
            append(71000, 71001),
            view(
                71002,
                Props {
                    focusable: true,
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
