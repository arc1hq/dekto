//! Slider semantics and the adjust actions: `Increment`, `Decrement` and `SetValue`.
use super::*;

// Slider semantics and the adjust actions: Increment, Decrement and SetValue.

const STEPPED: u64 = 500_000;

const CONTINUOUS: u64 = 500_001;

const DISABLED: u64 = 500_002;

/// A 200 × 20 slider over `min..=max` in steps of `step` at `value`, subscribed to
/// value changes and slides.
fn slider(node: u64, min: f64, max: f64, step: f64, value: f64) -> Op {
    let mut props = dekto_core::SliderProps {
        min,
        max,
        step,
        default_value: Some(value),
        value_change: true,
        slide: true,
        ..dekto_core::SliderProps::default()
    };
    *props.props.style = sized(200.0, 20.0);
    // Space and Enter never press a slider, so neither does Click.
    props.props.press = true;
    Op::Create {
        id: id(node),
        kind: Kind::Slider(Box::new(props)),
    }
}

fn sliders() -> Vec<Op> {
    let mut disabled = slider(DISABLED, 0.0, 10.0, 1.0, 4.0);
    if let Op::Create {
        kind: Kind::Slider(props),
        ..
    } = &mut disabled
    {
        props.disabled = true;
    }
    vec![
        slider(STEPPED, 0.0, 100.0, 10.0, 30.0),
        append(0, STEPPED),
        slider(CONTINUOUS, -50.0, 50.0, 0.0, 0.0),
        append(0, CONTINUOUS),
        disabled,
        append(0, DISABLED),
    ]
}

fn slider_value(
    cx: &mut gpui::VisualTestContext,
    entity: &gpui::Entity<Surface>,
    node: u64,
) -> f64 {
    cx.update(|_, cx| {
        entity
            .read(cx)
            .tree(cx)
            .slider_state(id(node))
            .map_or(f64::NAN, dekto_core::SliderState::value)
    })
}

/// The value changes posted since the last call as (node, value, revision), failing on
/// any other event or a `sync` one.
fn value_changes(events: &Events) -> Vec<(u64, f64, u64)> {
    taken(events)
        .into_iter()
        .map(|(node, kind)| match kind {
            EventKind::ValueChange(change) if !change.sync() => {
                (node.get(), change.value(), change.revision())
            }
            other => unreachable!("only native value changes are posted, got {other:?}"),
        })
        .collect()
}

#[test]
fn sliders_publish_their_role_range_step_jump_orientation_and_live_value() -> TestResult {
    let mut app = TestAppContext::single();
    let (entity, cx, _) = mounted(&mut app, sliders())?;
    let published = |cx: &mut gpui::VisualTestContext, node: u64| {
        cx.update(|_, cx| {
            let surface = entity.read(cx);
            surface
                .renderer
                .accessibility_node(surface.tree(cx), id(node), Bounds::default(), 1.0)
                .unwrap_or_else(|| unreachable!("slider {node} is published"))
        })
    };
    let adjusts = |node: &gpui::accesskit::Node| {
        [Action::Increment, Action::Decrement, Action::SetValue]
            .map(|action| node.supports_action(action))
    };
    let stepped = published(cx, STEPPED);
    assert_eq!(stepped.role(), Role::Slider);
    assert_eq!(stepped.numeric_value(), Some(30.0));
    assert_eq!(stepped.min_numeric_value(), Some(0.0));
    assert_eq!(stepped.max_numeric_value(), Some(100.0));
    assert_eq!(stepped.numeric_value_step(), Some(10.0));
    assert_eq!(stepped.numeric_value_jump(), Some(10.0));
    assert_eq!(
        stepped.orientation(),
        Some(gpui::accesskit::Orientation::Horizontal)
    );
    assert!(!stepped.is_disabled());
    assert_eq!(adjusts(&stepped), [true; 3]);
    assert!(stepped.supports_action(Action::Focus));
    assert!(
        !stepped.supports_action(Action::Click),
        "a slider is not pressed"
    );
    // Continuous: no step grid; the jump is a tenth of the range.
    let continuous = published(cx, CONTINUOUS);
    assert_eq!(continuous.role(), Role::Slider);
    assert_eq!(continuous.numeric_value(), Some(0.0));
    assert_eq!(continuous.min_numeric_value(), Some(-50.0));
    assert_eq!(continuous.numeric_value_step(), None);
    assert_eq!(continuous.numeric_value_jump(), Some(10.0));
    // Disabled from the native prop: still focusable here, but not adjustable.
    let disabled = published(cx, DISABLED);
    assert!(disabled.is_disabled());
    assert_eq!(adjusts(&disabled), [false; 3]);
    assert!(disabled.supports_action(Action::Focus));
    // The value the consumer reads is the live value.
    let consumer = consumer(cx, &entity);
    assert_eq!(ak(&consumer, STEPPED).numeric_value(), Some(30.0));
    assert_eq!(ak(&consumer, STEPPED).role(), Role::Slider);
    Ok(())
}

#[test]
fn increment_decrement_and_set_value_adjust_and_post_only_value_changes() -> TestResult {
    let mut app = TestAppContext::single();
    let (entity, cx, events) = mounted(&mut app, sliders())?;
    act(cx, &entity, STEPPED, AccessibilityAction::Increment);
    act(cx, &entity, STEPPED, AccessibilityAction::Decrement);
    act(cx, &entity, STEPPED, AccessibilityAction::Decrement);
    // Snapped to the step grid, then clamped into the range.
    act(cx, &entity, STEPPED, AccessibilityAction::SetValue(47.0));
    act(cx, &entity, STEPPED, AccessibilityAction::SetValue(1e300));
    act(cx, &entity, STEPPED, AccessibilityAction::SetValue(-1e300));
    assert_eq!(
        value_changes(&events),
        [
            (STEPPED, 40.0, 1),
            (STEPPED, 30.0, 2),
            (STEPPED, 20.0, 3),
            (STEPPED, 50.0, 4),
            (STEPPED, 100.0, 5),
            (STEPPED, 0.0, 6)
        ]
    );
    // At a bound, an unchanged value, or a number that is not finite: nothing.
    for action in [
        AccessibilityAction::Decrement,
        AccessibilityAction::SetValue(0.0),
        AccessibilityAction::SetValue(4.0),
        AccessibilityAction::SetValue(f64::NAN),
        AccessibilityAction::SetValue(f64::INFINITY),
    ] {
        let acted = cx.update(|_, cx| {
            entity.update(cx, |surface, cx| {
                surface.lease(cx, |renderer, core, _| {
                    let tree = &mut core.tree;
                    renderer.accessibility_action(tree, id(STEPPED), action)
                })
            })
        });
        assert!(!acted, "{action:?}");
    }
    assert!(taken(&events).is_empty());
    assert!(slider_value(cx, &entity, STEPPED).abs() < f64::EPSILON);
    // A continuous slider steps by a hundredth of its range.
    act(cx, &entity, CONTINUOUS, AccessibilityAction::Increment);
    act(
        cx,
        &entity,
        CONTINUOUS,
        AccessibilityAction::SetValue(-12.25),
    );
    assert_eq!(
        value_changes(&events),
        [(CONTINUOUS, 1.0, 1), (CONTINUOUS, -12.25, 2)]
    );
    // Adjusting does not move Dekto focus.
    assert_eq!(focus_target(cx, &entity), None);
    Ok(())
}

#[test]
fn adjust_actions_are_inert_on_disabled_stale_hidden_and_other_targets() -> TestResult {
    let mut app = TestAppContext::single();
    let mut ops = sliders();
    let hidden_from_assistive = Accessibility {
        hidden: true,
        ..Accessibility::default()
    };
    ops.extend([
        view(600_000, focusable_pressable()),
        append(0, 600_000),
        slider(600_001, 0.0, 10.0, 1.0, 5.0),
        append(0, 600_001),
        slider(600_002, 0.0, 10.0, 1.0, 5.0),
        append(0, 600_002),
        slider(600_003, 0.0, 10.0, 1.0, 5.0),
        append(0, 600_003),
        view(600_004, declaring(hidden_from_assistive)),
        append(0, 600_004),
        slider(600_005, 0.0, 10.0, 1.0, 5.0),
        append(600_004, 600_005),
    ]);
    let (entity, cx, events) = mounted(&mut app, ops)?;
    // Destroyed, display-hidden, detached; 600_005 is under an accessibility-hidden view.
    commit(
        cx,
        &entity,
        vec![
            Op::Remove {
                parent: id(0),
                child: id(600_001),
            },
            Op::Destroy { id: id(600_001) },
            patch(
                600_002,
                PropsPatch {
                    hidden: Patch::Set(true),
                    ..PropsPatch::default()
                },
            ),
            Op::Remove {
                parent: id(0),
                child: id(600_003),
            },
        ],
    )?;
    for node in [DISABLED, 600_000, 600_001, 600_002, 600_003, 600_005] {
        for action in [
            AccessibilityAction::Increment,
            AccessibilityAction::Decrement,
            AccessibilityAction::SetValue(7.0),
        ] {
            let acted = cx.update(|_, cx| {
                entity.update(cx, |surface, cx| {
                    surface.lease(cx, |renderer, core, _| {
                        let tree = &mut core.tree;
                        renderer.accessibility_action(tree, id(node), action)
                    })
                })
            });
            assert!(!acted, "{node}: {action:?} acted");
            act(cx, &entity, node, action);
            assert!(taken(&events).is_empty(), "{node}: {action:?} posted");
        }
    }
    assert!((slider_value(cx, &entity, DISABLED) - 4.0).abs() < f64::EPSILON);
    for node in [600_002, 600_003, 600_005] {
        assert!(
            (slider_value(cx, &entity, node) - 5.0).abs() < f64::EPSILON,
            "{node}"
        );
    }
    Ok(())
}
