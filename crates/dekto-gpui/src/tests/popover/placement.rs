//! Placement: flips, snaps, alignment, match width, anchors that move or become
//! invalid, and the walks that validate them.
use super::*;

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
            crate::retained::popover::placed(config, target, extent, window),
            expected
        );
    }
}

#[test]
#[expect(clippy::float_cmp, reason = "integer points are exact after snapping")]
fn follows_anchor_and_translates_item_hits() -> TestResult {
    let mut native = Headless::new()?;
    let mut item = Props {
        press: true,
        style: sized(40.0, 30.0).into(),
        ..Props::default()
    };
    item.hover_style = Style {
        background: Some(dekto_core::Color::from([255, 0, 0, 255]).into()),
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
        margin: Some(crate::tests::support::margins([Finite::new(1000.0)?; 4])),
        ..sized(100.0, 20.0)
    }
    .into();
    let clip = Props {
        style: Style {
            overflow: Some(dekto_core::Overflow::Hidden),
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
        vec![dekto_core::Event {
            node: id(65538),
            kind: EventKind::RequestClose
        }]
    );
    Ok(())
}

#[test]
#[expect(clippy::float_cmp, reason = "integer points are exact after snapping")]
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
    crate::retained::popover::VALIDATION_STEPS.with(|steps| steps.set(0));
    apply(&mut native, ops)?;
    crate::retained::popover::VALIDATION_STEPS.with(|steps| assert_eq!(steps.get(), 1000));
    crate::retained::popover::VALIDATION_STEPS.with(|steps| steps.set(0));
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
    crate::retained::popover::VALIDATION_STEPS.with(|steps| assert_eq!(steps.get(), 1000));
    Ok(())
}

#[test]
fn foreign_root_and_hidden_ancestor_fail_validation() -> TestResult {
    let mut tree = dekto_core::Tree::default();
    tree.add_root(id(0))?;
    tree.add_root(id(1))?;
    tree.apply(Batch {
        version: dekto_core::PROTOCOL_VERSION,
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
    assert!(!crate::retained::popover::valid_anchor(
        &tree,
        id(0),
        id(65538),
        PopoverAnchor::Node(id(65537)),
        |_| true,
    ));
    assert!(!crate::retained::popover::valid_anchor(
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
        let mut tree = dekto_core::Tree::default();
        tree.add_root(id(0))?;
        tree.add_root(id(1))?;
        let mut renderer = crate::retained::Renderer::new(&tree, id(0));
        let initial = Batch {
            version: dekto_core::PROTOCOL_VERSION,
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
            version: dekto_core::PROTOCOL_VERSION,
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
                .popover_state(id(65538))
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
            version: dekto_core::PROTOCOL_VERSION,
            ops: vec![view(65539, Props::default()), append(0, 65539)],
        })?;
        renderer.apply(&tree, &changes);
        assert!(renderer.focus_events().is_empty(), "{cause}");
    }
    Ok(())
}

#[test]
#[expect(clippy::float_cmp, reason = "integer points are exact after snapping")]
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
            margin: Some(crate::tests::support::margins([Finite::new(20.0)?; 4])),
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
    let modal = Layer::Modal(dekto_core::ModalLayer::default());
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
