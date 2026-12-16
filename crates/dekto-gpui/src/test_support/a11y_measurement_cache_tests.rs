use super::*;
use crate::retained::a11y::{
    Snapshot,
    tests::{create, id},
};
use crate::tests::batch;
use dekto_core::{
    Accessibility, AccessibilityLive, Batch, Kind, Length, NonNegative, Op, Overflow, Props, Style,
};

type TestResult = Result<(), Box<dyn std::error::Error>>;

fn check(harness: &mut Harness, builds: usize) {
    assert_eq!(harness.publish(true).builds, builds);
    let fresh = harness.context.read(|cx| {
        let surface = harness.view.read(cx);
        let key = surface
            .renderer
            .a11y_cache
            .key
            .expect("published cache key");
        Snapshot::build(
            surface.tree(cx),
            &surface.renderer,
            key.bounds,
            f32::from_bits(key.scale),
        )
    });
    let fresh = fresh.publish(platform_id);
    let actual = harness.publication.as_ref().expect("published frame");
    assert_eq!(actual.nodes, fresh.nodes);
    assert_eq!(actual.roots, fresh.roots);
    assert_eq!(actual.focus, fresh.focus);
    let mut root = Node::new(Role::Window);
    actual.attach(&mut root, &[]);
    let mut nodes = actual.nodes.clone();
    nodes.push((accesskit::NodeId(0), root));
    let _consumer = accesskit_consumer::Tree::new(
        accesskit::TreeUpdate {
            nodes,
            tree: Some(accesskit::Tree::new(accesskit::NodeId(0))),
            tree_id: accesskit::TreeId::ROOT,
            focus: actual.focus.unwrap_or(accesskit::NodeId(0)),
        },
        true,
    );
}

fn platform_id(id: impl Into<actions::ActionTarget>) -> accesskit::NodeId {
    let mut hasher = std::hash::DefaultHasher::default();
    1_u64.hash(&mut hasher);
    id.into().hash(&mut hasher);
    accesskit::NodeId(hasher.finish())
}

fn native_fixture() -> Result<Batch, Box<dyn std::error::Error>> {
    let input = id(65_537);
    let overlay = id(65_536);
    let image = id(65_538);
    let mut ops = create(
        overlay.get(),
        Kind::View(Props {
            press: true,
            focusable: true.into(),
            pressed_style: Style {
                width: Some(Length::Points(NonNegative::new(120.0)?)),
                ..Style::default()
            }
            .into(),
            focus_style: Style {
                height: Some(Length::Points(NonNegative::new(120.0)?)),
                ..Style::default()
            }
            .into(),
            style: Style {
                width: Some(Length::Points(NonNegative::new(100.0)?)),
                height: Some(Length::Points(NonNegative::new(100.0)?)),
                ..Style::default()
            }
            .into(),
            hover_style: Style {
                overflow: Some(Overflow::Hidden),
                ..Style::default()
            }
            .into(),
            ..Props::default()
        }),
        0,
    );
    ops.extend(create(input.get(), Kind::TextInput(Box::default()), 0));
    ops.extend(create(
        image.get(),
        Kind::Image(Box::new(dekto_core::ImageProps {
            props: Props {
                accessibility: Some(Box::new(dekto_core::Accessibility {
                    label: dekto_core::AccessibilityText::new("picture".into())?,
                    ..Default::default()
                })),
                ..Props::default()
            },
            source: dekto_core::ImageRequest {
                request: dekto_core::ImageRequestId::new(1)?,
                value: dekto_core::ImageSource::Bundle("a.png".into()),
            }
            .into(),
            resize_mode: dekto_core::ResizeMode::Contain,
            load_start: false,
            load: false,
            error: false,
        })),
        0,
    ));
    Ok(batch(ops))
}

fn label_patch(value: &str) -> Result<Batch, Box<dyn std::error::Error>> {
    Ok(batch(vec![Op::Patch {
        id: id(65_537),
        props: dekto_core::PropsPatch {
            accessibility: Some(Box::new(dekto_core::Patch::Set(
                dekto_core::Accessibility {
                    label: dekto_core::AccessibilityText::new(value.into())?,
                    ..Default::default()
                },
            ))),
            ..Default::default()
        },
    }]))
}

#[test]
fn changed_frames_move_nodes_and_only_quiet_frames_create_the_cache() -> TestResult {
    let mut harness = Harness::new()?;
    harness.apply(native_fixture()?)?;
    for value in ["first", "second", "third"] {
        harness.apply(label_patch(value)?)?;
        let sample = harness.publish(true);
        assert_eq!(sample.builds, 1);
        assert_eq!(sample.node_clones, 0);
        assert!(sample.nodes > 0);
        assert!(
            harness
                .context
                .read(|cx| harness.view.read(cx).renderer.a11y_cache.snapshot.is_none())
        );
    }
    let quiet = harness.publish(true);
    assert_eq!(quiet.builds, 1);
    assert_eq!(quiet.node_clones, quiet.nodes);
    assert!(
        harness
            .context
            .read(|cx| harness.view.read(cx).renderer.a11y_cache.snapshot.is_some())
    );
    // Recreating the frame handoff must preserve renderer-owned reuse.
    harness.shared = SharedSnapshot::default();
    let cached = harness.publish(true);
    assert_eq!(cached.builds, 0);
    assert_eq!(cached.node_clones, cached.nodes);
    check(&mut harness, 0);
    // A dirty frame must also discard a previously populated cache.
    harness.apply(label_patch("changed")?)?;
    let changed = harness.publish(true);
    assert_eq!(changed.builds, 1);
    assert_eq!(changed.node_clones, 0);
    assert!(
        harness
            .context
            .read(|cx| harness.view.read(cx).renderer.a11y_cache.snapshot.is_none())
    );
    check(&mut harness, 1);
    check(&mut harness, 0);
    Ok(())
}

#[test]
fn cache_reuses_across_frame_handoffs_and_invalidates_all_native_inputs() -> TestResult {
    let mut harness = Harness::new()?;
    let input = id(65_537);
    let overlay = id(65_536);
    let image = id(65_538);
    harness.apply(native_fixture()?)?;
    check(&mut harness, 1);
    harness.apply(batch(vec![Op::Patch {
        id: input,
        props: dekto_core::PropsPatch {
            accessibility: Some(Box::new(dekto_core::Patch::Set(
                dekto_core::Accessibility {
                    label: dekto_core::AccessibilityText::new("editor".into())?,
                    ..Default::default()
                },
            ))),
            ..Default::default()
        },
    }]))?;
    check(&mut harness, 1);
    harness.apply(batch(Vec::new()))?;
    check(&mut harness, 1);
    harness.shared = SharedSnapshot::default();
    harness.redraw();
    check(&mut harness, 0);
    harness.context.update(|_, cx| {
        harness.view.update(cx, |surface, cx| {
            assert!(surface.renderer.pointer_moved(
                surface.tree(cx),
                gpui::point(gpui::px(10.0), gpui::px(10.0))
            ));
        });
    });
    harness.redraw();
    check(&mut harness, 1);
    harness.context.update(|_, cx| {
        harness.view.update(cx, |surface, cx| {
            assert!(surface.renderer.press(
                surface.tree(cx),
                gpui::point(gpui::px(10.0), gpui::px(10.0))
            ));
        });
    });
    harness.redraw();
    check(&mut harness, 1);
    harness.context.update(|_, cx| {
        harness.view.update(cx, |surface, cx| {
            surface.renderer.release(
                surface.tree(cx),
                gpui::point(gpui::px(10.0), gpui::px(10.0)),
                true,
            );
            surface
                .renderer
                .change_focus(surface.tree(cx), Some(overlay), true);
        });
    });
    harness.redraw();
    check(&mut harness, 1);
    harness.context.update(|_, cx| {
        harness.view.update(cx, |surface, cx| {
            surface
                .renderer
                .change_focus(surface.tree(cx), Some(input), true);
        });
    });
    harness.redraw();
    check(&mut harness, 1);
    // Native edits do not advance the committed tree revision or require a
    // subscriber. The focused edit revision must invalidate independently.
    harness.context.update(|_, cx| {
        harness.view.update(cx, |surface, cx| {
            surface.core.update(cx, |core, _| {
                core.tree.edit_input(
                    input,
                    dekto_core::editing::EditCommand::Replace {
                        range: None,
                        text: "new value",
                    },
                )
            })
        })
    })?;
    harness.redraw();
    check(&mut harness, 1);
    check_geometry_inputs(&mut harness, image)
}

fn check_geometry_inputs(harness: &mut Harness, image: NodeId) -> TestResult {
    harness
        .context
        .simulate_resize(gpui::size(gpui::px(700.0), gpui::px(500.0)));
    harness.redraw();
    check(harness, 1);
    harness.context.simulate_scale_factor_change(3.0);
    harness.redraw();
    check(harness, 1);
    let ready = crate::retained::image::ReadyImage::from_bgra(2, 2, vec![255; 16])?;
    harness.context.update(|_, cx| {
        harness.view.update(cx, |surface, _| {
            assert!(surface.renderer.set_ready_image(image, ready));
        });
    });
    harness.redraw();
    check(harness, 1);
    harness.redraw();
    check(harness, 1);
    check(harness, 0);
    Ok(())
}

#[test]
fn editable_patches_rebuild_cached_input_semantics() -> TestResult {
    for multiline in [false, true] {
        let input = id(65_536);
        let mut harness = Harness::new()?;
        let props = dekto_core::TextInputProps {
            multiline: multiline
                .then(|| dekto_core::Multiline::new(dekto_core::InputEnter::Newline, 1, None))
                .transpose()?,
            ..dekto_core::TextInputProps::default()
        };
        harness.apply(batch(create(
            input.get(),
            Kind::TextInput(Box::new(props)),
            0,
        )))?;
        harness.redraw();
        check(&mut harness, 1);
        check(&mut harness, 1);
        check(&mut harness, 0);
        for editable in [false, true] {
            harness.apply(batch(vec![Op::Patch {
                id: input,
                props: dekto_core::PropsPatch {
                    input: Some(Box::new(dekto_core::TextInputPatch {
                        editable: dekto_core::Patch::Set(editable),
                        ..dekto_core::TextInputPatch::default()
                    })),
                    ..dekto_core::PropsPatch::default()
                },
            }]))?;
            harness.redraw();
            check(&mut harness, 1);
            check(&mut harness, 1);
            check(&mut harness, 0);
            let node = harness
                .publication
                .as_ref()
                .ok_or("publication")?
                .nodes
                .iter()
                .find(|(node, _)| *node == platform_id(input))
                .ok_or("published input")?;
            assert_eq!(node.1.is_read_only(), !editable);
        }
    }
    Ok(())
}

/// The numeric value the latest publication carries for `node`.
fn published_value(harness: &Harness, node: NodeId) -> Option<f64> {
    harness
        .publication
        .as_ref()
        .and_then(|publication| {
            publication
                .nodes
                .iter()
                .find(|(platform, _)| *platform == platform_id(node))
        })
        .and_then(|(_, published)| published.numeric_value())
}

/// Draws a frame after a native slider change and checks that the cached
/// publication carries `value` without a rebuild.
fn check_value(harness: &mut Harness, slider: NodeId, value: f64) {
    harness.redraw();
    check(harness, 0);
    assert_eq!(published_value(harness, slider), Some(value));
}

#[test]
fn cached_snapshots_carry_the_value_after_a_drag_a_key_and_an_action() -> TestResult {
    let slider = id(65_536);
    let mut harness = Harness::new()?;
    let mut props = dekto_core::SliderProps {
        max: 100.0,
        step: 10.0,
        ..dekto_core::SliderProps::default()
    };
    *props.props.style = Style {
        width: Some(Length::Points(NonNegative::new(200.0)?)),
        height: Some(Length::Points(NonNegative::new(20.0)?)),
        ..Style::default()
    };
    harness.apply(batch(create(
        slider.get(),
        Kind::Slider(Box::new(props)),
        0,
    )))?;
    check(&mut harness, 1);
    harness.redraw();
    check(&mut harness, 1);
    check(&mut harness, 0);
    assert_eq!(published_value(&harness, slider), Some(0.0));
    // The thumb centre travels from x 12 to x 188: x 100 is 50, x 150 snaps to 80.
    harness.context.update(|_, cx| {
        harness.view.update(cx, |surface, cx| {
            surface.lease(cx, |renderer, core, _| {
                let tree = &mut core.tree;
                assert!(renderer.press_slider(tree, gpui::point(gpui::px(100.0), gpui::px(10.0))));
            });
        });
    });
    check_value(&mut harness, slider, 50.0);
    harness.context.update(|_, cx| {
        harness.view.update(cx, |surface, cx| {
            surface.lease(cx, |renderer, core, _| {
                let tree = &mut core.tree;
                assert!(renderer.drag_slider(tree, gpui::point(gpui::px(150.0), gpui::px(10.0))));
                renderer.end_slider_drag(tree);
            });
        });
    });
    check_value(&mut harness, slider, 80.0);
    // Focus is in the cache key, so moving it rebuilds once; the key then only
    // refreshes the value.
    harness.context.update(|_, cx| {
        harness.view.update(cx, |surface, cx| {
            surface.lease(cx, |renderer, core, _| {
                let tree = &mut core.tree;
                renderer.change_focus(tree, Some(slider), true);
            });
        });
    });
    harness.redraw();
    check(&mut harness, 1);
    check(&mut harness, 1);
    harness.context.update(|_, cx| {
        harness.view.update(cx, |surface, cx| {
            surface.lease(cx, |renderer, core, _| {
                let tree = &mut core.tree;
                assert!(renderer.slider_key(tree, "right", dekto_core::Modifiers::default()));
            });
        });
    });
    check_value(&mut harness, slider, 90.0);
    harness.context.update(|_, cx| {
        harness.view.update(cx, |surface, cx| {
            surface.lease(cx, |renderer, core, _| {
                let tree = &mut core.tree;
                assert!(renderer.accessibility_action(
                    tree,
                    slider,
                    actions::AccessibilityAction::SetValue(21.0),
                ));
            });
        });
    });
    check_value(&mut harness, slider, 20.0);
    // A frame with no change reuses the refreshed cache as it is.
    check(&mut harness, 0);
    assert_eq!(published_value(&harness, slider), Some(20.0));
    Ok(())
}

const SLIDER_LIST: u64 = 65_536;
const SLIDER_ROW: u64 = 70_000;
const FAR_SLIDER: u64 = 80_000;

fn estimated_slider_fixture(nested: bool, disabled: bool) -> TestResultBatch {
    let mut ops = create(
        SLIDER_LIST,
        Kind::View(Props {
            list: Some(Box::new(dekto_core::ListConfig {
                outline: false,
                row_metadata: dekto_core::ListMetadata::default(),
                axis: dekto_core::ListAxis::Vertical,
                extent: dekto_core::ListExtent::Fixed(dekto_core::ItemExtent::new(20.0)?),
                overscan: Some(dekto_core::Overscan::new(0.0)?),
                reorder: false,
                selection: None,
                windowed: false,
                stick_to_end: false,
            })),
            style: Style {
                width: Some(Length::Points(NonNegative::new(200.0)?)),
                height: Some(Length::Points(NonNegative::new(100.0)?)),
                ..Style::default()
            }
            .into(),
            ..Props::default()
        }),
        0,
    );
    for row in 0..1_000 {
        let kind = if nested {
            Kind::View(Props::default())
        } else {
            estimated_slider_kind(disabled)
        };
        ops.extend(create(SLIDER_ROW + row, kind, SLIDER_LIST));
    }
    if nested {
        ops.extend(create(
            FAR_SLIDER,
            estimated_slider_kind(disabled),
            SLIDER_ROW + 900,
        ));
    }
    Ok(batch(ops))
}

type TestResultBatch = Result<Batch, Box<dyn std::error::Error>>;

fn estimated_slider_kind(disabled: bool) -> Kind {
    Kind::Slider(Box::new(dekto_core::SliderProps {
        props: Props {
            press: true,
            focusable: true.into(),
            ..Props::default()
        },
        max: 100.0,
        step: 10.0,
        default_value: Some(30.0),
        value_change: true,
        slide: true,
        disabled,
        ..dekto_core::SliderProps::default()
    }))
}

fn estimated_action(harness: &mut Harness, target: u64, action: actions::AccessibilityAction) {
    let surface = harness.view.downgrade();
    harness.context.update(|window, cx| {
        crate::application::accessibility_action(&surface, id(target), action, window, cx);
    });
    harness.redraw();
}

fn published_node(harness: &Harness, target: u64) -> &Node {
    &harness
        .publication
        .as_ref()
        .expect("published frame")
        .nodes
        .iter()
        .find(|(platform, _)| *platform == platform_id(id(target)))
        .unwrap_or_else(|| unreachable!("published target {target}"))
        .1
}

fn assert_row_is_estimated(harness: &Harness, row: u64) {
    harness.context.read(|cx| {
        let surface = harness.view.read(cx);
        let slot = surface
            .renderer
            .nodes
            .slot(id(SLIDER_LIST))
            .expect("list has derived state");
        let rows =
            surface
                .renderer
                .accessible_rows(surface.tree(cx), slot, Some(id(SLIDER_ROW + 900)));
        let published = rows
            .rows
            .iter()
            .find(|entry| entry.id == id(row))
            .expect("published row");
        assert!(matches!(
            published.layout,
            crate::retained::list::RowGeometry::Estimated(_)
        ));
    });
}

fn check_estimated_semantics(published: &Node, role: Role, disabled: bool) {
    assert_eq!(published.role(), role);
    assert_eq!(published.numeric_value(), Some(30.0));
    assert_eq!(published.min_numeric_value(), Some(0.0));
    assert_eq!(published.max_numeric_value(), Some(100.0));
    assert_eq!(published.numeric_value_step(), Some(10.0));
    assert_eq!(published.numeric_value_jump(), Some(10.0));
    assert_eq!(
        published.orientation(),
        Some(accesskit::Orientation::Horizontal)
    );
    assert_eq!(published.is_disabled(), disabled);
    assert!(!published.supports_action(accesskit::Action::Click));
    for action in [
        accesskit::Action::Increment,
        accesskit::Action::Decrement,
        accesskit::Action::SetValue,
    ] {
        assert_eq!(published.supports_action(action), !disabled);
    }
}

fn check_estimated_slider(nested: bool, disabled: bool) -> TestResult {
    let mut harness = Harness::new()?;
    let events = Rc::new(std::cell::RefCell::new(Vec::new()));
    let recorded = Rc::clone(&events);
    harness.context.update(|_, cx| {
        harness.view.update(cx, |surface, cx| {
            surface.core.update(cx, |core, _| {
                core.event = Rc::new(move |event| recorded.borrow_mut().push(event));
            });
        });
    });
    harness.apply(estimated_slider_fixture(nested, disabled)?)?;
    let target = if nested { FAR_SLIDER } else { SLIDER_ROW + 900 };
    estimated_action(&mut harness, target, actions::AccessibilityAction::Focus);
    estimated_action(
        &mut harness,
        SLIDER_ROW,
        actions::AccessibilityAction::ScrollIntoView,
    );
    check(&mut harness, 1);
    check(&mut harness, 1);
    check(&mut harness, 0);
    harness.context.read(|cx| {
        let surface = harness.view.read(cx);
        assert_eq!(surface.renderer.focus.target, Some(id(target)));
        assert_eq!(
            surface
                .renderer
                .logical_scroll_offset(id(SLIDER_LIST))
                .map(|offset| offset.y),
            Some(0.0)
        );
        let snapshot = surface
            .renderer
            .a11y_cache
            .snapshot
            .as_ref()
            .expect("quiet cache");
        assert!(snapshot.entries.iter().any(|entry| entry.id == id(target)));
    });
    assert_row_is_estimated(&harness, SLIDER_ROW + 900);
    check_estimated_semantics(
        published_node(&harness, target),
        if nested { Role::Slider } else { Role::ListItem },
        disabled,
    );
    events.borrow_mut().clear();
    estimated_action(
        &mut harness,
        target,
        actions::AccessibilityAction::Increment,
    );
    check_value(&mut harness, id(target), if disabled { 30.0 } else { 40.0 });
    if disabled {
        assert!(events.borrow().is_empty());
    } else {
        let events = events.borrow();
        assert_eq!(events.len(), 1);
        let event = events.first().expect("one value change");
        assert_eq!(event.node, id(target));
        let dekto_core::EventKind::ValueChange(change) = &event.kind else {
            unreachable!("only value_change is posted");
        };
        assert!((change.value() - 40.0).abs() < f64::EPSILON);
        assert!(!change.sync());
    }
    if !nested {
        check_estimated_neighbours(&mut harness, disabled);
    }
    Ok(())
}

fn check_estimated_neighbours(harness: &mut Harness, disabled: bool) {
    // Row 5 is the trailing neighbour, outside the layout window.
    let neighbour = SLIDER_ROW + 5;
    assert_row_is_estimated(harness, neighbour);
    assert_eq!(published_node(harness, neighbour).role(), Role::ListItem);
    estimated_action(harness, neighbour, actions::AccessibilityAction::Increment);
    check_value(harness, id(neighbour), if disabled { 30.0 } else { 40.0 });
    // Scroll so row 19 becomes the leading neighbour.
    estimated_action(
        harness,
        SLIDER_ROW + 24,
        actions::AccessibilityAction::ScrollIntoView,
    );
    check(harness, 1);
    check(harness, 1);
    let leading = SLIDER_ROW + 19;
    assert_row_is_estimated(harness, leading);
    assert_eq!(published_node(harness, leading).role(), Role::ListItem);
    estimated_action(harness, leading, actions::AccessibilityAction::Increment);
    check_value(harness, id(leading), if disabled { 30.0 } else { 40.0 });
}

#[test]
fn far_focused_slider_child_publishes_semantics_and_refreshes_without_rebuilding() -> TestResult {
    check_estimated_slider(true, false)
}

#[test]
fn disabled_far_focused_slider_child_never_advertises_or_serves_adjustment() -> TestResult {
    check_estimated_slider(true, true)
}

#[test]
fn slider_rows_include_far_focus_and_both_estimated_neighbours_in_value_refresh() -> TestResult {
    check_estimated_slider(false, false)
}

/// The `max_numeric_value` the latest publication carries for `node`.
fn published_max(harness: &Harness, node: NodeId) -> Option<f64> {
    harness
        .publication
        .as_ref()
        .and_then(|publication| {
            publication
                .nodes
                .iter()
                .find(|(platform, _)| *platform == platform_id(node))
        })
        .and_then(|(_, published)| published.max_numeric_value())
}

#[test]
fn commits_that_change_a_slider_rebuild_its_published_semantics() -> TestResult {
    let slider = id(65_536);
    let mut harness = Harness::new()?;
    let props = dekto_core::SliderProps {
        max: 100.0,
        step: 10.0,
        value: Some(80.0),
        ..dekto_core::SliderProps::default()
    };
    harness.apply(batch(create(
        slider.get(),
        Kind::Slider(Box::new(props)),
        0,
    )))?;
    check(&mut harness, 1);
    harness.redraw();
    check(&mut harness, 1);
    check(&mut harness, 0);
    assert_eq!(published_value(&harness, slider), Some(80.0));
    // A range patch re-snaps the live value; only the slider flag reports it.
    harness.apply(batch(vec![Op::Patch {
        id: slider,
        props: dekto_core::PropsPatch {
            slider: Some(Box::new(dekto_core::SliderPatch {
                max: dekto_core::Patch::Set(50.0),
                ..dekto_core::SliderPatch::default()
            })),
            ..dekto_core::PropsPatch::default()
        },
    }]))?;
    check(&mut harness, 1);
    assert_eq!(published_max(&harness, slider), Some(50.0));
    assert_eq!(published_value(&harness, slider), Some(50.0));
    // An acknowledged controlled request changes only the live value.
    harness.apply(batch(vec![Op::SetSliderValue(Box::new(
        dekto_core::SliderValueRequest::new(slider, 1, 20.0)?,
    ))]))?;
    check(&mut harness, 1);
    assert_eq!(published_value(&harness, slider), Some(20.0));
    Ok(())
}

#[test]
fn a_cached_snapshot_whose_slider_is_gone_is_not_refreshed_in_place() -> TestResult {
    let slider = id(65_536);
    let mut harness = Harness::new()?;
    harness.apply(batch(create(slider.get(), Kind::Slider(Box::default()), 0)))?;
    check(&mut harness, 1);
    harness.redraw();
    check(&mut harness, 1);
    check(&mut harness, 0);
    harness.context.update(|_, cx| -> TestResult {
        harness.view.update(cx, |surface, cx| -> TestResult {
            surface.lease(cx, |renderer, core, _| {
                let tree = &mut core.tree;
                let Some(snapshot) = renderer.a11y_cache.snapshot.as_ref() else {
                    unreachable!("published snapshot is cached");
                };
                assert!(snapshot.native_values_live(tree));
                // Straight to core, bypassing the renderer: the guard must not rely
                // on a commit having invalidated the cache key.
                tree.apply(batch(vec![
                    Op::Remove {
                        parent: id(0),
                        child: slider,
                    },
                    Op::Destroy { id: slider },
                ]))?;
                assert!(!snapshot.native_values_live(tree));
                Ok(())
            })
        })
    })?;
    Ok(())
}

#[test]
fn cache_invalidates_commits_scroll_and_native_list_windows() -> TestResult {
    for name in ["scroll", "list"] {
        let mut harness = Harness::new()?;
        let shape = crate::shapes::accessibility_shape(name)?;
        for batch in shape.batches {
            harness.apply(batch)?;
        }
        check(&mut harness, 1);
        harness.redraw();
        check(&mut harness, 1);
        check(&mut harness, 0);
        assert!(harness.scroll(-400.0));
        check(&mut harness, 1);
        harness.apply(crate::shapes::relabel(shape.label, "updated"))?;
        check(&mut harness, 1);
        harness.redraw();
        check(&mut harness, 1);
        check(&mut harness, 0);
    }
    Ok(())
}

fn tooltip_patch(tooltip: Option<&str>) -> Result<Batch, Box<dyn std::error::Error>> {
    let accessibility = match tooltip {
        Some(tooltip) => dekto_core::Patch::Set(dekto_core::Accessibility {
            tooltip: dekto_core::AccessibilityText::new(tooltip.into())?,
            ..Default::default()
        }),
        None => dekto_core::Patch::Reset,
    };
    Ok(batch(vec![Op::Patch {
        id: id(65_536),
        props: dekto_core::PropsPatch {
            accessibility: Some(Box::new(accessibility)),
            ..Default::default()
        },
    }]))
}

/// A tooltip-only change still takes the renderer's accessibility-only fast
/// path; the commit must invalidate the snapshot anyway, and the quiet frames
/// after it must reuse a cache that carries the new name.
#[test]
fn a_tooltip_only_patch_rebuilds_the_cached_snapshot() -> TestResult {
    let mut harness = Harness::new()?;
    harness.apply(native_fixture()?)?;
    check(&mut harness, 1);
    check(&mut harness, 1);
    check(&mut harness, 0);
    // The pressable overlay has no content, so its tooltip is its name.
    for tooltip in [Some("Bold"), Some("Italic"), None] {
        harness.apply(tooltip_patch(tooltip)?)?;
        check(&mut harness, 1);
        assert_eq!(published_node(&harness, 65_536).label(), tooltip);
        check(&mut harness, 1);
        check(&mut harness, 0);
        assert_eq!(published_node(&harness, 65_536).label(), tooltip);
    }
    Ok(())
}

#[test]
fn live_only_patches_rebuild_the_cached_snapshot() -> TestResult {
    let mut harness = Harness::new()?;
    harness.apply(native_fixture()?)?;
    check(&mut harness, 1);
    check(&mut harness, 1);
    check(&mut harness, 0);
    for (live, expected) in [
        (Some(AccessibilityLive::Polite), accesskit::Live::Polite),
        (
            Some(AccessibilityLive::Assertive),
            accesskit::Live::Assertive,
        ),
        (None, accesskit::Live::Off),
    ] {
        harness.context.update(|_, cx| -> TestResult {
            harness.view.update(cx, |surface, cx| -> TestResult {
                let before = surface.renderer.counters();
                let generation = surface.renderer.layout.generation();
                surface.apply(
                    batch(vec![Op::Patch {
                        id: id(65_536),
                        props: dekto_core::PropsPatch {
                            accessibility: Some(Box::new(dekto_core::Patch::Set(Accessibility {
                                live,
                                ..Default::default()
                            }))),
                            ..Default::default()
                        },
                    }]),
                    cx,
                )?;
                assert!(surface.renderer.a11y_dirty);
                assert!(!surface.renderer.layout_dirty());
                assert_eq!(surface.renderer.layout.generation(), generation);
                assert_eq!(
                    surface.renderer.counters() - before,
                    super::super::super::Counters::default()
                );
                Ok(())
            })
        })?;
        check(&mut harness, 1);
        assert_eq!(published_node(&harness, 65_536).live(), Some(expected));
        check(&mut harness, 1);
        check(&mut harness, 0);
        assert_eq!(published_node(&harness, 65_536).live(), Some(expected));
    }
    Ok(())
}

#[test]
fn focus_group_only_patches_rebuild_only_the_cached_snapshot() -> TestResult {
    use dekto_core::{FocusGroup, FocusGroupActivation, FocusGroupOrientation, Patch};

    let mut harness = Harness::new()?;
    harness.apply(native_fixture()?)?;
    check(&mut harness, 1);
    check(&mut harness, 1);
    check(&mut harness, 0);
    for (orientation, expected) in [
        (
            Some(FocusGroupOrientation::Horizontal),
            Some(accesskit::Orientation::Horizontal),
        ),
        (
            Some(FocusGroupOrientation::Vertical),
            Some(accesskit::Orientation::Vertical),
        ),
        (Some(FocusGroupOrientation::Both), None),
        (
            Some(FocusGroupOrientation::Horizontal),
            Some(accesskit::Orientation::Horizontal),
        ),
        (None, None),
    ] {
        let patch = batch(vec![Op::Patch {
            id: id(65_536),
            props: dekto_core::PropsPatch {
                view: dekto_core::ViewPatch {
                    focus_group: orientation.map_or(Patch::Reset, |orientation| {
                        Patch::Set(FocusGroup::new(
                            orientation,
                            true,
                            FocusGroupActivation::Manual,
                        ))
                    }),
                    ..dekto_core::ViewPatch::default()
                }
                .into(),
                ..Default::default()
            },
        }]);
        harness.context.update(|_, cx| -> TestResult {
            harness.view.update(cx, |surface, cx| -> TestResult {
                let before = surface.renderer.counters();
                let generation = surface.renderer.layout.generation();
                assert!(!surface.renderer.layout_dirty());
                surface.apply(patch, cx)?;
                assert!(surface.renderer.a11y_dirty);
                assert!(!surface.renderer.layout_dirty());
                assert_eq!(surface.renderer.layout.generation(), generation);
                assert_eq!(
                    surface.renderer.counters() - before,
                    super::super::super::Counters::default()
                );
                Ok(())
            })
        })?;
        check(&mut harness, 1);
        assert_eq!(published_node(&harness, 65_536).orientation(), expected);
        check(&mut harness, 1);
        check(&mut harness, 0);
        assert_eq!(published_node(&harness, 65_536).orientation(), expected);
    }
    Ok(())
}

/// A value-only commit uses the production surface's accessibility fast path.
#[test]
fn a_value_only_patch_rebuilds_only_the_cached_snapshot() -> TestResult {
    let mut harness = Harness::new()?;
    harness.apply(native_fixture()?)?;
    check(&mut harness, 1);
    check(&mut harness, 1);
    check(&mut harness, 0);
    for value in [Some("Medium"), Some("Large"), None] {
        let declaration = dekto_core::Accessibility {
            role: Some(dekto_core::AccessibilityRole::ComboBox),
            label: dekto_core::AccessibilityText::new("Size".into())?,
            value: value
                .map(|value| dekto_core::AccessibilityText::new(value.into()))
                .transpose()?
                .flatten()
                .map(dekto_core::AccessibilityValue::text),
            ..Default::default()
        };
        let patch = batch(vec![Op::Patch {
            id: id(65_536),
            props: dekto_core::PropsPatch {
                accessibility: Some(Box::new(dekto_core::Patch::Set(declaration))),
                ..Default::default()
            },
        }]);
        harness.context.update(|_, cx| -> TestResult {
            harness.view.update(cx, |surface, cx| -> TestResult {
                let before = surface.renderer.counters();
                let generation = surface.renderer.layout.generation();
                assert!(!surface.renderer.layout_dirty());
                surface.apply(patch, cx)?;
                assert!(surface.renderer.a11y_dirty);
                assert!(!surface.renderer.layout_dirty());
                assert_eq!(surface.renderer.layout.generation(), generation);
                // No style conversion, paint, layout writes or text work.
                assert_eq!(
                    surface.renderer.counters() - before,
                    super::super::super::Counters::default()
                );
                Ok(())
            })
        })?;
        check(&mut harness, 1);
        assert_eq!(published_node(&harness, 65_536).value(), value);
        check(&mut harness, 1);
        check(&mut harness, 0);
        assert_eq!(published_node(&harness, 65_536).value(), value);
    }
    Ok(())
}

/// A value-only commit uses the production surface's accessibility fast path.
#[test]
fn a_numeric_only_patch_rebuilds_only_the_cached_snapshot() -> TestResult {
    let mut harness = Harness::new()?;
    harness.apply(native_fixture()?)?;
    check(&mut harness, 1);
    check(&mut harness, 1);
    check(&mut harness, 0);
    for value in [Some(0.0), Some(0.4), Some(1.0), None] {
        let declaration = dekto_core::Accessibility {
            role: Some(dekto_core::AccessibilityRole::ProgressBar),
            label: dekto_core::AccessibilityText::new("Size".into())?,
            value: match value {
                Some(now) => {
                    dekto_core::AccessibilityValue::new(None, Some(now), Some(0.0), Some(1.0))?
                }
                None => None,
            },
            ..Default::default()
        };
        let patch = batch(vec![Op::Patch {
            id: id(65_536),
            props: dekto_core::PropsPatch {
                accessibility: Some(Box::new(dekto_core::Patch::Set(declaration))),
                ..Default::default()
            },
        }]);
        harness.context.update(|_, cx| -> TestResult {
            harness.view.update(cx, |surface, cx| -> TestResult {
                let before = surface.renderer.counters();
                let generation = surface.renderer.layout.generation();
                assert!(!surface.renderer.layout_dirty());
                surface.apply(patch, cx)?;
                assert!(surface.renderer.a11y_dirty);
                assert!(!surface.renderer.layout_dirty());
                assert_eq!(surface.renderer.layout.generation(), generation);
                // No style conversion, paint, layout writes or text work.
                assert_eq!(
                    surface.renderer.counters() - before,
                    super::super::super::Counters::default()
                );
                Ok(())
            })
        })?;
        check(&mut harness, 1);
        assert_eq!(published_node(&harness, 65_536).numeric_value(), value);
        check(&mut harness, 1);
        check(&mut harness, 0);
        assert_eq!(published_node(&harness, 65_536).numeric_value(), value);
    }
    Ok(())
}

#[test]
fn combobox_rows_without_layout_publish_declared_values() -> TestResult {
    let mut harness = Harness::new()?;
    let mut fixture = estimated_slider_fixture(false, false)?;
    fixture.ops.truncate(2);
    for row in 0..1_000 {
        fixture.ops.extend(create(
            SLIDER_ROW + row,
            Kind::View(Props {
                press: true,
                focusable: true.into(),
                accessibility: Some(Box::new(dekto_core::Accessibility {
                    role: Some(dekto_core::AccessibilityRole::ComboBox),
                    label: dekto_core::AccessibilityText::new("Size".into())?,
                    value: dekto_core::AccessibilityText::new("Medium".into())?
                        .map(dekto_core::AccessibilityValue::text),
                    ..Default::default()
                })),
                ..Props::default()
            }),
            SLIDER_LIST,
        ));
    }
    harness.apply(fixture)?;
    estimated_action(
        &mut harness,
        SLIDER_ROW + 900,
        actions::AccessibilityAction::Focus,
    );
    estimated_action(
        &mut harness,
        SLIDER_ROW,
        actions::AccessibilityAction::ScrollIntoView,
    );
    check(&mut harness, 1);
    check(&mut harness, 1);
    check(&mut harness, 0);
    for row in [0, 5, 900] {
        if row != 0 {
            assert_row_is_estimated(&harness, SLIDER_ROW + row);
        }
        let published = published_node(&harness, SLIDER_ROW + row);
        assert_eq!(published.role(), Role::ComboBox);
        assert_eq!(published.label(), Some("Size"));
        assert_eq!(published.value(), Some("Medium"));
        assert!(published.supports_action(accesskit::Action::Click));
        assert!(published.children().is_empty());
    }
    Ok(())
}

#[test]
fn progress_rows_without_layout_publish_numeric_values() -> TestResult {
    let mut harness = Harness::new()?;
    let mut fixture = estimated_slider_fixture(false, false)?;
    fixture.ops.truncate(2);
    for row in 0..1_000 {
        fixture.ops.extend(create(
            SLIDER_ROW + row,
            Kind::View(Props {
                press: true,
                focusable: true.into(),
                accessibility: Some(Box::new(dekto_core::Accessibility {
                    role: Some(dekto_core::AccessibilityRole::ProgressBar),
                    label: dekto_core::AccessibilityText::new("Size".into())?,
                    value: dekto_core::AccessibilityValue::new(
                        dekto_core::AccessibilityText::new("Ignored".into())?,
                        Some(0.4),
                        Some(0.0),
                        Some(1.0),
                    )?,
                    ..Default::default()
                })),
                ..Props::default()
            }),
            SLIDER_LIST,
        ));
    }
    harness.apply(fixture)?;
    estimated_action(
        &mut harness,
        SLIDER_ROW + 900,
        actions::AccessibilityAction::Focus,
    );
    estimated_action(
        &mut harness,
        SLIDER_ROW,
        actions::AccessibilityAction::ScrollIntoView,
    );
    check(&mut harness, 1);
    check(&mut harness, 1);
    check(&mut harness, 0);
    for row in [0, 5, 900] {
        if row != 0 {
            assert_row_is_estimated(&harness, SLIDER_ROW + row);
        }
        let published = published_node(&harness, SLIDER_ROW + row);
        assert_eq!(published.role(), Role::ProgressIndicator);
        assert_eq!(published.label(), Some("Size"));
        assert_eq!(published.value(), None);
        assert_eq!(published.numeric_value(), Some(0.4));
        assert_eq!(published.min_numeric_value(), Some(0.0));
        assert_eq!(published.max_numeric_value(), Some(1.0));
        assert!(published.supports_action(accesskit::Action::Click));
        assert!(published.children().is_empty());
    }
    Ok(())
}

fn tooltip_row(tooltip: &str, focusable: bool) -> Result<Kind, Box<dyn std::error::Error>> {
    Ok(Kind::View(Props {
        focusable: focusable.into(),
        accessibility: Some(Box::new(dekto_core::Accessibility {
            tooltip: dekto_core::AccessibilityText::new(tooltip.into())?,
            ..Default::default()
        })),
        ..Props::default()
    }))
}

/// Rows without layout follow the same rule from core state: a row with no
/// text is named by its tooltip, and one with text is named by its summary
/// and described by its tooltip, as its realized form is described.
#[test]
fn list_rows_without_layout_publish_their_tooltips() -> TestResult {
    let mut harness = Harness::new()?;
    let mut fixture = estimated_slider_fixture(false, false)?;
    // Keep only the list itself (its create and append) from the slider fixture.
    fixture.ops.truncate(2);
    for row in 0..1_000 {
        let kind = match row {
            0 => tooltip_row("Zero tip", false)?,
            5 => tooltip_row("Icon row", false)?,
            900 => tooltip_row("Far tip", true)?,
            _ => Kind::View(Props::default()),
        };
        fixture
            .ops
            .extend(create(SLIDER_ROW + row, kind, SLIDER_LIST));
    }
    for (row, content) in [(0, "Zero"), (900, "Far")] {
        let paragraph = 90_000 + 2 * row;
        fixture.ops.extend(create(
            paragraph,
            Kind::Text(Props::default()),
            SLIDER_ROW + row,
        ));
        fixture
            .ops
            .extend(create(paragraph + 1, Kind::Raw(content.into()), paragraph));
    }
    harness.apply(fixture)?;
    estimated_action(
        &mut harness,
        SLIDER_ROW + 900,
        actions::AccessibilityAction::Focus,
    );
    estimated_action(
        &mut harness,
        SLIDER_ROW,
        actions::AccessibilityAction::ScrollIntoView,
    );
    check(&mut harness, 1);
    check(&mut harness, 1);
    check(&mut harness, 0);
    for row in [5, 900] {
        assert_row_is_estimated(&harness, SLIDER_ROW + row);
    }
    let read = |row: u64| {
        let published = published_node(&harness, SLIDER_ROW + row);
        assert_eq!(published.role(), Role::ListItem, "{row}");
        (published.label(), published.description())
    };
    assert_eq!(read(5), (Some("Icon row"), None));
    assert_eq!(read(900), (Some("Far"), Some("Far tip")));
    // The realized row publishes its text as a child, which carries the name.
    assert_eq!(read(0), (None, Some("Zero tip")));
    Ok(())
}
