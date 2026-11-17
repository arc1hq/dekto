//! Numeric Stepper semantics and delayed AT actions through the production Surface.
use super::{fixtures::*, *};
use crate::retained::a11y::{AccessibilityAction, ActionTarget, SharedSnapshot};
use gpui::accesskit::{Action, Node, Role};
use tansy_core::{
    Accessibility, AccessibilityText, AccessibilityValue, Patch, PropsPatch, StepperProps,
};

const STEPPER: u64 = 70_000;

struct Harness {
    view: gpui::Entity<Surface>,
    cx: gpui::VisualTestContext,
    events: Rc<RefCell<Vec<Event>>>,
}

impl Harness {
    fn new(app: &mut TestAppContext, ops: Vec<Op>) -> Result<Self, Box<dyn Error>> {
        let events = Rc::new(RefCell::new(Vec::new()));
        let emitted = events.clone();
        let (view, cx) = app.add_active_window_view(move |window, cx| {
            surface(
                Rc::new(move |event| emitted.borrow_mut().push(event)),
                window,
                cx,
            )
        });
        let mut cx = cx.clone();
        commit(&mut cx, &view, ops)?;
        events.borrow_mut().clear();
        Ok(Self { view, cx, events })
    }

    fn node(&mut self, target: u64) -> Option<Node> {
        self.cx.update(|window, cx| {
            let surface = self.view.read(cx);
            surface.renderer.accessibility_node(
                &surface.tree,
                id(target),
                Bounds::new(point(px(0.0), px(0.0)), window.viewport_size()),
                window.scale_factor(),
            )
        })
    }

    fn act(&mut self, target: u64, action: AccessibilityAction) {
        let weak = self.view.downgrade();
        self.cx.update(|window, cx| {
            crate::application::accessibility_action(&weak, id(target), action, window, cx);
        });
    }

    fn value(&mut self) -> Option<f64> {
        self.cx.update(|_, cx| {
            self.view
                .read(cx)
                .tree
                .stepper_state(id(STEPPER))
                .map(tansy_core::StepperState::value)
        })
    }

    fn changes(&mut self) -> Vec<(f64, u64, bool)> {
        self.events
            .borrow_mut()
            .drain(..)
            .map(|event| {
                assert_eq!(event.node, id(STEPPER));
                let EventKind::ValueChange(change) = event.kind else {
                    unreachable!("only value_change")
                };
                (change.value(), change.revision(), change.sync())
            })
            .collect()
    }

    fn cache(&mut self, target: u64) -> (Node, u64) {
        self.cx.update(|window, cx| {
            self.view.update(cx, |surface, _| {
                let shared = SharedSnapshot::default();
                let viewport = Bounds::new(point(px(0.0), px(0.0)), window.viewport_size());
                shared.build(
                    &surface.tree,
                    &mut surface.renderer,
                    viewport,
                    window.scale_factor(),
                );
                shared.build(
                    &surface.tree,
                    &mut surface.renderer,
                    viewport,
                    window.scale_factor(),
                );
                (
                    surface
                        .renderer
                        .cached_accessibility_node(ActionTarget::Node(id(target)))
                        .unwrap_or_else(|| unreachable!("cached node")),
                    surface.renderer.counters().a11y_builds,
                )
            })
        })
    }
}

fn stepper(props: StepperProps, parent: u64) -> Vec<Op> {
    let mut props = props;
    *props.props.style = sized(20.0, 26.0);
    vec![
        Op::Create {
            id: id(STEPPER),
            kind: Kind::Stepper(Box::new(props)),
        },
        append(parent, STEPPER),
    ]
}

#[test]
fn one_named_numeric_leaf_has_only_step_actions_and_disabled_focus_policy() -> TestResult {
    for disabled in [false, true] {
        let mut app = TestAppContext::single();
        let mut harness = Harness::new(
            &mut app,
            stepper(
                StepperProps {
                    min: -2.0,
                    max: 10.0,
                    step: 0.5,
                    default_value: Some(3.0),
                    disabled,
                    props: Props {
                        focusable: true,
                        accessibility: Some(Box::new(Accessibility {
                            label: AccessibilityText::new("Copies".into())?,
                            value: AccessibilityText::new("Ignored".into())?
                                .map(AccessibilityValue::text),
                            ..Default::default()
                        })),
                        ..Props::default()
                    },
                    ..Default::default()
                },
                0,
            ),
        )?;
        let node = harness.node(STEPPER).ok_or("stepper node")?;
        assert_eq!(node.role(), Role::SpinButton);
        assert_eq!(node.label(), Some("Copies"));
        assert_eq!(node.value(), None);
        assert_eq!(node.numeric_value(), Some(3.0));
        assert_eq!(node.min_numeric_value(), Some(-2.0));
        assert_eq!(node.max_numeric_value(), Some(10.0));
        assert_eq!(node.numeric_value_step(), Some(0.5));
        assert_eq!(node.numeric_value_jump(), None);
        assert!(node.children().is_empty());
        assert_eq!(node.is_disabled(), disabled);
        for action in [Action::Increment, Action::Decrement, Action::Focus] {
            assert_eq!(node.supports_action(action), !disabled);
        }
        for action in [Action::Click, Action::SetValue] {
            assert!(!node.supports_action(action));
        }
        harness.act(STEPPER, AccessibilityAction::SetValue(9.0));
        harness.act(STEPPER, AccessibilityAction::Click);
        assert_eq!(harness.value(), Some(3.0));
        assert!(harness.changes().is_empty());
        if disabled {
            harness.act(STEPPER, AccessibilityAction::Increment);
            harness.act(STEPPER, AccessibilityAction::Focus);
            assert_eq!(harness.value(), Some(3.0));
            assert!(harness.changes().is_empty());
        }
    }
    Ok(())
}

#[test]
fn at_steps_once_wraps_or_clamps_and_never_starts_a_hold_or_moves_focus() -> TestResult {
    for wraps in [false, true] {
        for controlled in [false, true] {
            let mut app = TestAppContext::single();
            let mut harness = Harness::new(
                &mut app,
                stepper(
                    StepperProps {
                        max: 10.0,
                        step: 3.0,
                        wraps,
                        value: controlled.then_some(9.0),
                        default_value: (!controlled).then_some(9.0),
                        value_change: !controlled,
                        ..Default::default()
                    },
                    0,
                ),
            )?;
            let painted_before = harness
                .cx
                .update(|_, cx| harness.view.read(cx).renderer.counters().painted);
            harness.act(STEPPER, AccessibilityAction::Increment);
            assert!(
                harness
                    .cx
                    .update(|_, cx| harness.view.read(cx).renderer.counters().painted)
                    > painted_before,
                "AT adjustment must notify the Surface and paint without another input"
            );
            assert_eq!(harness.value(), Some(if wraps { 0.0 } else { 10.0 }));
            assert_eq!(
                harness.changes(),
                vec![(if wraps { 0.0 } else { 10.0 }, 1, false)]
            );
            if !wraps {
                harness.act(STEPPER, AccessibilityAction::Increment);
                assert_eq!(harness.value(), Some(10.0));
                assert!(harness.changes().is_empty());
            }
            harness.act(STEPPER, AccessibilityAction::Decrement);
            assert_eq!(harness.value(), Some(if wraps { 10.0 } else { 7.0 }));
            assert_eq!(
                harness.changes(),
                vec![(if wraps { 10.0 } else { 7.0 }, 2, false)]
            );
            harness.cx.update(|_, cx| {
                let surface = harness.view.read(cx);
                assert!(surface.renderer.stepper_deadline().is_none());
                assert_eq!(surface.renderer.focus_target(), None);
            });
        }
    }
    Ok(())
}

#[test]
fn native_pointer_key_and_at_refresh_cached_values_without_tree_revision_or_rebuild() -> TestResult
{
    let mut app = TestAppContext::single();
    let mut harness = Harness::new(&mut app, stepper(StepperProps::default(), 0))?;
    harness.act(STEPPER, AccessibilityAction::Focus);
    let (_, builds) = harness.cache(STEPPER);
    let revision = harness
        .cx
        .update(|_, cx| harness.view.read(cx).tree.revision());
    harness.cx.simulate_mouse_down(
        point(px(10.0), px(5.0)),
        MouseButton::Left,
        Modifiers::default(),
    );
    let deadline = harness
        .cx
        .update(|_, cx| harness.view.read(cx).renderer.stepper_deadline());
    harness.act(STEPPER, AccessibilityAction::Increment);
    assert_eq!(
        harness
            .cx
            .update(|_, cx| harness.view.read(cx).renderer.stepper_deadline()),
        deadline
    );
    assert_eq!(harness.cache(STEPPER).0.numeric_value(), Some(2.0));
    harness.cx.simulate_mouse_up(
        point(px(10.0), px(5.0)),
        MouseButton::Left,
        Modifiers::default(),
    );
    harness.cx.simulate_keystrokes("up");
    let (node, after) = harness.cache(STEPPER);
    assert_eq!(node.numeric_value(), Some(3.0));
    assert_eq!(after, builds);
    assert_eq!(
        harness
            .cx
            .update(|_, cx| harness.view.read(cx).tree.revision()),
        revision
    );
    Ok(())
}

#[test]
fn delayed_actions_reject_hidden_detached_removed_and_modal_blocked_targets() -> TestResult {
    for gate in 0..5 {
        let mut app = TestAppContext::single();
        let mut harness = Harness::new(
            &mut app,
            stepper(
                StepperProps {
                    value_change: true,
                    ..Default::default()
                },
                0,
            ),
        )?;
        let ops = match gate {
            0 => vec![Op::Patch {
                id: id(STEPPER),
                props: PropsPatch {
                    hidden: Patch::Set(true),
                    ..Default::default()
                },
            }],
            1 => vec![Op::Patch {
                id: id(STEPPER),
                props: PropsPatch {
                    accessibility: Some(Box::new(Patch::Set(Accessibility {
                        hidden: true,
                        ..Default::default()
                    }))),
                    ..Default::default()
                },
            }],
            2 => vec![Op::Remove {
                parent: id(0),
                child: id(STEPPER),
            }],
            3 => vec![
                Op::Remove {
                    parent: id(0),
                    child: id(STEPPER),
                },
                Op::Destroy { id: id(STEPPER) },
            ],
            _ => vec![
                view(
                    STEPPER + 1,
                    Props {
                        view: tansy_core::Layer::Modal(tansy_core::ModalLayer::default()).into(),
                        ..Default::default()
                    },
                ),
                append(0, STEPPER + 1),
            ],
        };
        commit(&mut harness.cx, &harness.view, ops)?;
        harness.events.borrow_mut().clear();
        for action in [
            AccessibilityAction::Increment,
            AccessibilityAction::Decrement,
            AccessibilityAction::SetValue(8.0),
        ] {
            harness.act(STEPPER, action);
            harness.act(STEPPER + 2, action);
        }
        assert!(harness.changes().is_empty());
        if gate != 3 {
            assert_eq!(harness.value(), Some(0.0));
        }
    }
    Ok(())
}

#[test]
fn estimated_list_mounted_stepper_keeps_numeric_semantics_and_refreshes() -> TestResult {
    let mut app = TestAppContext::single();
    let list = 65_536;
    let row = 66_000;
    let mut ops = vec![
        view(
            list,
            Props {
                list: Some(Box::new(tansy_core::ListConfig {
                    axis: tansy_core::ListAxis::Vertical,
                    extent: tansy_core::ListExtent::Fixed(tansy_core::ItemExtent::new(30.0)?),
                    overscan: Some(tansy_core::Overscan::new(0.0)?),
                    row_metadata: tansy_core::ListMetadata::default(),
                    windowed: false,
                    outline: false,
                    reorder: false,
                    selection: None,
                })),
                style: sized(200.0, 100.0).into(),
                ..Props::default()
            },
        ),
        append(0, list),
    ];
    for index in 0..100 {
        ops.extend([
            view(row + index, Props::default()),
            append(list, row + index),
        ]);
    }
    ops.extend(stepper(
        StepperProps {
            props: Props {
                focusable: true,
                accessibility: Some(Box::new(Accessibility {
                    label: AccessibilityText::new("Copies".into())?,
                    ..Default::default()
                })),
                ..Props::default()
            },
            ..Default::default()
        },
        row + 90,
    ));
    let mut harness = Harness::new(&mut app, ops)?;
    harness.act(STEPPER, AccessibilityAction::Focus);
    harness.act(row, AccessibilityAction::ScrollIntoView);
    assert!(painted(&mut harness.cx, &harness.view, id(STEPPER)).is_none());
    let node = harness.node(STEPPER).ok_or("estimated focused stepper")?;
    assert_eq!(node.role(), Role::SpinButton);
    assert_eq!(node.numeric_value(), Some(0.0));
    assert_eq!(node.numeric_value_step(), Some(1.0));
    assert!(node.supports_action(Action::Increment));
    assert!(!node.supports_action(Action::SetValue));
    assert_eq!(
        harness.node(row + 90).ok_or("estimated row")?.label(),
        None,
        "row summary must not absorb the nested Stepper label"
    );
    let (_, builds) = harness.cache(STEPPER);
    harness.act(STEPPER, AccessibilityAction::Increment);
    let (node, after) = harness.cache(STEPPER);
    assert_eq!(node.numeric_value(), Some(1.0));
    assert_eq!(after, builds);
    Ok(())
}

#[test]
fn presented_bounds_match_clipped_arrow_geometry_in_scroll_and_sheet() -> TestResult {
    for sheet in [false, true] {
        let mut app = TestAppContext::single();
        let parent = 65_536;
        let mut properties = Props {
            style: sized(100.0, 15.0).into(),
            ..Props::default()
        };
        if sheet {
            properties.view =
                tansy_core::Layer::Sheet(tansy_core::SheetLayer { open: true }).into();
        } else {
            properties.scroll = tansy_core::Scroll::Vertical;
        }
        let mut ops = vec![view(parent, properties), append(0, parent)];
        ops.extend(stepper(StepperProps::default(), parent));
        let mut harness = Harness::new(&mut app, ops)?;
        let expected = harness.cx.update(|window, cx| {
            let surface = harness.view.read(cx);
            surface
                .renderer
                .stepper_geometry(&surface.tree, id(STEPPER))
                .map(|(bounds, _)| {
                    let scale = f64::from(window.scale_factor());
                    let x = f64::from(f32::from(bounds.origin.x)) * scale;
                    let y = f64::from(f32::from(bounds.origin.y)) * scale;
                    gpui::accesskit::Rect::new(
                        x,
                        y,
                        x + f64::from(f32::from(bounds.size.width)) * scale,
                        y + f64::from(f32::from(bounds.size.height)) * scale,
                    )
                })
        });
        assert!(expected.is_some());
        assert_eq!(
            harness.node(STEPPER).and_then(|node| node.bounds()),
            expected
        );
        let (_, builds) = harness.cache(STEPPER);
        harness.act(STEPPER, AccessibilityAction::Increment);
        let (node, after) = harness.cache(STEPPER);
        assert_eq!(node.numeric_value(), Some(1.0));
        assert_eq!(node.bounds(), expected);
        assert_eq!(after, builds);
    }
    Ok(())
}

#[test]
// The pinned header uses exact whole-point fixture geometry.
#[allow(clippy::float_cmp)]
fn sticky_header_stepper_refreshes_in_its_presented_box() -> TestResult {
    let mut app = TestAppContext::single();
    let list = 65_536;
    let first = 66_000;
    let config = tansy_core::ListConfig {
        axis: tansy_core::ListAxis::Vertical,
        extent: tansy_core::ListExtent::Fixed(tansy_core::ItemExtent::new(30.0)?),
        overscan: Some(tansy_core::Overscan::new(0.0)?),
        row_metadata: tansy_core::ListMetadata::new(&[tansy_core::ListRowMetadata::new(
            0,
            tansy_core::ListRowKind::Header,
            true,
        )?])?,
        windowed: false,
        outline: false,
        reorder: false,
        selection: None,
    };
    let mut ops = vec![
        view(
            list,
            Props {
                list: Some(Box::new(config)),
                style: sized(200.0, 100.0).into(),
                ..Props::default()
            },
        ),
        append(0, list),
    ];
    for index in 0..100 {
        ops.extend([
            view(first + index, Props::default()),
            append(list, first + index),
        ]);
    }
    ops.extend(stepper(StepperProps::default(), first));
    let mut harness = Harness::new(&mut app, ops)?;
    harness.act(first + 90, AccessibilityAction::ScrollIntoView);
    let bounds = harness
        .node(STEPPER)
        .ok_or("sticky stepper")?
        .bounds()
        .ok_or("sticky bounds")?;
    assert_eq!(bounds.y0, 0.0);
    let (_, builds) = harness.cache(STEPPER);
    harness.act(STEPPER, AccessibilityAction::Increment);
    let (node, after) = harness.cache(STEPPER);
    assert_eq!(node.numeric_value(), Some(1.0));
    assert_eq!(node.bounds(), Some(bounds));
    assert_eq!(after, builds);
    Ok(())
}

#[test]
fn explicit_role_overrides_preserve_native_numeric_precedence_and_none_is_transparent() -> TestResult
{
    for role in [
        tansy_core::AccessibilityRole::ComboBox,
        tansy_core::AccessibilityRole::Text,
        tansy_core::AccessibilityRole::None,
    ] {
        let mut app = TestAppContext::single();
        let mut props = StepperProps::default();
        props.props.accessibility = Some(Box::new(Accessibility {
            role: Some(role),
            label: AccessibilityText::new("Copies".into())?,
            value: AccessibilityValue::new(
                AccessibilityText::new("Ignored".into())?,
                Some(8.0),
                Some(0.0),
                Some(10.0),
            )?,
            ..Default::default()
        }));
        let mut harness = Harness::new(&mut app, stepper(props, 0))?;
        let node = harness.node(STEPPER);
        if role == tansy_core::AccessibilityRole::None {
            assert!(node.is_none());
        } else {
            let node = node.ok_or("role override")?;
            assert_eq!(
                node.role(),
                if role == tansy_core::AccessibilityRole::Text {
                    Role::Label
                } else {
                    Role::ComboBox
                }
            );
            assert_eq!(node.value(), None);
            assert_eq!(node.label(), Some("Copies"));
            assert_eq!(node.numeric_value(), Some(0.0));
            assert_eq!(node.max_numeric_value(), Some(59.0));
        }
    }
    Ok(())
}

#[test]
fn prepaint_snapshot_uses_current_layout_after_a_size_patch() -> TestResult {
    let mut app = TestAppContext::single();
    let mut harness = Harness::new(&mut app, stepper(StepperProps::default(), 0))?;
    let published = harness.cx.update(|window, cx| {
        harness
            .view
            .update(cx, |surface, cx| -> Result<Node, Box<dyn Error>> {
                surface.apply(
                    batch(vec![Op::Patch {
                        id: id(STEPPER),
                        props: PropsPatch {
                            style: Patch::Set(sized(40.0, 26.0).into()),
                            ..Default::default()
                        },
                    }]),
                    cx,
                )?;
                let viewport = Bounds::new(point(px(0.0), px(0.0)), window.viewport_size());
                surface.renderer.layout(&mut surface.tree, viewport, window);
                // The host builds in prepaint, before this frame replaces painted boxes.
                surface
                    .renderer
                    .accessibility_node(&surface.tree, id(STEPPER), viewport, window.scale_factor())
                    .ok_or_else(|| "prepaint stepper".into())
            })
    })?;
    let scale = harness
        .cx
        .update(|window, _| f64::from(window.scale_factor()));
    assert_eq!(
        published.bounds().map(|bounds| bounds.width()),
        Some(40.0 * scale)
    );
    Ok(())
}
