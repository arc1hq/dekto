//! Production input and repeat wakes driven by GPUI's deterministic executor clock.
use super::{
    fixtures::*,
    support::{TestWindow, test_window_harness},
    *,
};
use dekto_core::{Patch, PropsPatch, SliderPatch, StepperPatch, StepperProps};
use std::time::Duration;

const STEPPER: u64 = 65_536;

struct Harness {
    base: TestWindow,
}

test_window_harness!(Harness);

impl Harness {
    fn new(app: &mut TestAppContext, mut props: StepperProps) -> Result<Self, Box<dyn Error>> {
        *props.props.style = sized(20.0, 26.0);
        let base = TestWindow::new(
            app,
            vec![
                Op::Create {
                    id: id(STEPPER),
                    kind: Kind::Stepper(Box::new(props)),
                },
                append(0, STEPPER),
            ],
        )?;
        Ok(Self { base })
    }

    fn down(&mut self, y: f32) {
        self.press((10.0, y));
    }

    fn moved(&mut self, y: f32) {
        self.drag((10.0, y));
    }

    fn value(&mut self) -> Option<f64> {
        self.stepper_value(STEPPER)
    }

    fn armed(&mut self) -> bool {
        self.read(|surface| surface.renderer.stepper_deadline().is_some())
    }

    /// Unlike [`TestWindow::release`], releases the secondary button, at a fixed point.
    fn release(&mut self) {
        self.release_with((10.0, 5.0), MouseButton::Right, Modifiers::default());
    }

    fn patch(&mut self, props: PropsPatch) -> Result<(), dekto_core::ApplyError> {
        self.commit(vec![Op::Patch {
            id: id(STEPPER),
            props,
        }])
    }
}

#[test]
fn immediate_delay_cadence_late_wake_and_release() -> TestResult {
    let mut app = TestAppContext::single();
    let mut harness = Harness::new(
        &mut app,
        StepperProps {
            value_change: true,
            ..Default::default()
        },
    )?;
    harness.down(5.0);
    assert_eq!(harness.value(), Some(1.0));
    harness.wake(499);
    assert_eq!(harness.value(), Some(1.0));
    harness.wake(1);
    assert_eq!(harness.value(), Some(2.0));
    harness.wake(100);
    assert_eq!(harness.value(), Some(3.0));
    harness.base.cx.update(|_, cx| {
        harness.base.entity.update(cx, |surface, cx| {
            let now = cx.background_executor().now() + Duration::from_millis(900);
            assert!(surface.lease(cx, |renderer, core, _| {
                renderer.expire_stepper(now, &mut core.tree)
            }));
            let (_, deadline) = surface
                .renderer
                .stepper_deadline()
                .expect("late wake remains armed");
            assert_eq!(deadline, now + Duration::from_millis(100));
        });
    });
    assert_eq!(harness.value(), Some(4.0));
    harness.base.cx.update(|_, cx| {
        harness.base.entity.update(cx, |surface, cx| {
            let now = cx.background_executor().now() + Duration::from_millis(999);
            assert!(!surface.lease(cx, |renderer, core, _| {
                renderer.expire_stepper(now, &mut core.tree)
            }));
            assert!(surface.lease(cx, |renderer, core, _| {
                renderer.expire_stepper(now + Duration::from_millis(1), &mut core.tree)
            }));
        });
    });
    assert!(
        harness
            .events
            .borrow()
            .iter()
            .any(|event| matches!(event.kind, EventKind::ValueChange(_)))
    );
    harness.release();
    assert!(!harness.armed());
    harness.wake(500);
    assert_eq!(harness.value(), Some(5.0));
    Ok(())
}

#[test]
fn exit_pauses_other_half_does_not_reverse_and_reentry_resumes() -> TestResult {
    let mut app = TestAppContext::single();
    let mut harness = Harness::new(&mut app, StepperProps::default())?;
    harness.down(5.0);
    harness.moved(40.0);
    harness.wake(500);
    assert_eq!(harness.value(), Some(1.0));
    assert!(harness.armed());
    harness.moved(20.0);
    harness.wake(100);
    assert_eq!(harness.value(), Some(1.0));
    harness.moved(5.0);
    harness.wake(100);
    assert_eq!(harness.value(), Some(2.0));
    Ok(())
}

#[test]
fn nonrepeat_and_endpoint_keep_pressed_feedback_without_timer() -> TestResult {
    let mut app = TestAppContext::single();
    let mut harness = Harness::new(
        &mut app,
        StepperProps {
            autorepeat: false,
            ..Default::default()
        },
    )?;
    harness.down(5.0);
    assert_eq!(harness.value(), Some(1.0));
    assert!(!harness.armed());
    assert_eq!(
        harness.base.cx.update(|_, cx| harness
            .base
            .entity
            .read(cx)
            .renderer
            .stepper_pressed_half(id(STEPPER))),
        Some(dekto_core::StepperDirection::Increment)
    );
    harness.wake(1000);
    assert_eq!(harness.value(), Some(1.0));
    harness.release();
    harness.patch(PropsPatch {
        slider: Some(Box::new(SliderPatch {
            max: Patch::Set(2.0),
            stepper: Some(Box::new(StepperPatch {
                date: Patch::Keep,
                autorepeat: Patch::Set(true),
                wraps: Patch::Set(false),
            })),
            ..Default::default()
        })),
        ..Default::default()
    })?;
    harness.down(5.0);
    assert_eq!(harness.value(), Some(2.0));
    assert!(!harness.armed());
    Ok(())
}

#[test]
fn wraps_and_controlled_requests_preserve_cadence() -> TestResult {
    let mut app = TestAppContext::single();
    let mut harness = Harness::new(
        &mut app,
        StepperProps {
            value: Some(58.0),
            ..Default::default()
        },
    )?;
    harness.down(5.0);
    harness.wake(500);
    assert_eq!(harness.value(), Some(0.0));
    harness.commit(vec![Op::SetStepperValue(Box::new(
        dekto_core::StepperValueRequest::new(id(STEPPER), 2, 20.0)?,
    ))])?;
    harness.wake(100);
    assert_eq!(harness.value(), Some(21.0));
    harness.commit(vec![Op::SetStepperValue(Box::new(
        dekto_core::StepperValueRequest::new(id(STEPPER), 0, 40.0)?,
    ))])?;
    harness.wake(100);
    assert_eq!(harness.value(), Some(22.0));
    Ok(())
}

#[test]
fn equal_configuration_patch_cancels_but_subscription_patch_does_not() -> TestResult {
    let mut app = TestAppContext::single();
    let mut harness = Harness::new(&mut app, StepperProps::default())?;
    harness.down(5.0);
    harness.patch(PropsPatch {
        slider: Some(Box::new(SliderPatch {
            value_change: Patch::Set(true),
            ..Default::default()
        })),
        ..Default::default()
    })?;
    assert!(harness.armed());
    harness.patch(PropsPatch {
        slider: Some(Box::new(SliderPatch {
            step: Patch::Set(1.0),
            ..Default::default()
        })),
        ..Default::default()
    })?;
    assert!(!harness.armed());
    harness.wake(1000);
    assert_eq!(harness.value(), Some(1.0));
    Ok(())
}

#[test]
fn disable_hide_detach_and_destroy_cancel() -> TestResult {
    for operation in [
        Op::Patch {
            id: id(STEPPER),
            props: PropsPatch {
                slider: Some(Box::new(SliderPatch {
                    disabled: Patch::Set(true),
                    ..Default::default()
                })),
                ..Default::default()
            },
        },
        Op::Patch {
            id: id(STEPPER),
            props: PropsPatch {
                hidden: Patch::Set(true),
                ..Default::default()
            },
        },
        Op::Remove {
            parent: id(0),
            child: id(STEPPER),
        },
        Op::Destroy { id: id(STEPPER) },
    ] {
        let mut app = TestAppContext::single();
        let mut harness = Harness::new(&mut app, StepperProps::default())?;
        harness.down(5.0);
        harness.commit(if matches!(operation, Op::Destroy { .. }) {
            vec![
                Op::Remove {
                    parent: id(0),
                    child: id(STEPPER),
                },
                operation,
            ]
        } else {
            vec![operation]
        })?;
        assert!(!harness.armed());
    }
    Ok(())
}

#[test]
fn keys_repeat_without_timer_and_disabled_refuses_pointer() -> TestResult {
    let mut app = TestAppContext::single();
    let mut harness = Harness::new(&mut app, StepperProps::default())?;
    harness.down(5.0);
    harness.release();
    for (key, held) in [("up", false), ("up", true), ("down", true)] {
        harness.cx.simulate_event(gpui::KeyDownEvent {
            keystroke: gpui::Keystroke {
                key: key.into(),
                ..Default::default()
            },
            is_held: held,
            prefer_character_input: false,
        });
    }
    assert_eq!(harness.value(), Some(2.0));
    assert!(!harness.armed());
    harness.patch(PropsPatch {
        slider: Some(Box::new(SliderPatch {
            disabled: Patch::Set(true),
            ..Default::default()
        })),
        ..Default::default()
    })?;
    harness.down(5.0);
    assert_eq!(harness.value(), Some(2.0));
    assert!(!harness.armed());
    Ok(())
}

#[test]
fn timer_requests_frame_with_no_other_input_and_owns_one_wake() -> TestResult {
    let mut app = TestAppContext::single();
    let mut harness = Harness::new(&mut app, StepperProps::default())?;
    harness.down(5.0);
    assert_eq!(
        harness
            .base
            .cx
            .update(|_, cx| harness.base.entity.read(cx).stepper_timer.starts),
        1
    );
    let frames = harness
        .base
        .cx
        .update(|_, cx| harness.base.entity.read(cx).renderer.frames());
    harness.wake(500);
    assert_eq!(harness.value(), Some(2.0));
    assert!(
        harness
            .base
            .cx
            .update(|_, cx| harness.base.entity.read(cx).renderer.frames())
            > frames
    );
    assert_eq!(
        harness
            .base
            .cx
            .update(|_, cx| harness.base.entity.read(cx).stepper_timer.starts),
        2
    );
    harness.moved(6.0);
    assert_eq!(
        harness
            .base
            .cx
            .update(|_, cx| harness.base.entity.read(cx).stepper_timer.starts),
        2
    );
    Ok(())
}

#[test]
fn focus_deactivation_alert_and_fatal_stop_owned_session() -> TestResult {
    for stop in 0..4 {
        let mut app = TestAppContext::single();
        let mut harness = Harness::new(&mut app, StepperProps::default())?;
        harness.down(5.0);
        harness.base.cx.update(|_, cx| {
            harness.base.entity.update(cx, |surface, cx| {
                match stop {
                    0 => {
                        surface.lease(cx, |renderer, core, _| {
                            renderer.key(
                                &mut core.tree,
                                "tab",
                                dekto_core::Modifiers::default(),
                                true,
                                false,
                            )
                        });
                    }
                    1 => surface.renderer.window_active(surface.tree(cx), false),
                    2 => {
                        surface.core.read(cx).sheet_open.set(true);
                        surface.cancel_press(cx);
                    }
                    _ => {
                        surface.core.update(cx, |core, _| core.failed = true);
                    }
                }
                surface.arm_stepper_timer(cx);
            });
        });
        // With only one focus target Tab wraps to it; explicitly remove eligibility.
        if stop == 0 {
            harness.patch(PropsPatch {
                focusable: Patch::Set(false.into()),
                ..Default::default()
            })?;
        }
        assert!(!harness.armed());
        harness.wake(1000);
        assert_eq!(harness.value(), Some(1.0));
    }
    Ok(())
}

#[test]
fn new_blocking_layer_cancels_before_its_first_paint() -> TestResult {
    let mut app = TestAppContext::single();
    let mut harness = Harness::new(&mut app, StepperProps::default())?;
    harness.down(5.0);
    harness.commit(vec![
        view(
            65_537,
            Props {
                view: dekto_core::Layer::Modal(dekto_core::ModalLayer::default()).into(),
                ..Default::default()
            },
        ),
        append(0, 65_537),
    ])?;
    assert!(!harness.armed());
    harness.wake(500);
    assert_eq!(harness.value(), Some(1.0));
    Ok(())
}

#[test]
fn secondary_and_control_click_do_not_step_and_primary_does_not_activate_ancestor() -> TestResult {
    let mut app = TestAppContext::single();
    let mut harness = Harness::new(&mut app, StepperProps::default())?;
    harness.commit(vec![
        view(
            65_537,
            Props {
                press: true,
                context_menu: true,
                ..styled(sized(100.0, 100.0))
            },
        ),
        Op::Remove {
            parent: id(0),
            child: id(STEPPER),
        },
        append(65_537, STEPPER),
        append(0, 65_537),
    ])?;
    for (button, modifiers) in [
        (MouseButton::Right, Modifiers::default()),
        (
            MouseButton::Left,
            Modifiers {
                control: true,
                ..Default::default()
            },
        ),
    ] {
        harness
            .cx
            .simulate_mouse_down(point(px(10.0), px(5.0)), button, modifiers);
        harness
            .cx
            .simulate_mouse_up(point(px(10.0), px(5.0)), button, modifiers);
    }
    assert_eq!(harness.value(), Some(0.0));
    assert!(!harness.armed());
    assert!(
        harness
            .events
            .borrow()
            .iter()
            .any(|event| matches!(event.kind, EventKind::ContextMenu { .. }))
    );
    harness.down(5.0);
    harness.cx.simulate_mouse_up(
        point(px(10.0), px(5.0)),
        MouseButton::Left,
        Modifiers::default(),
    );
    assert_eq!(harness.value(), Some(1.0));
    assert!(
        !harness
            .events
            .borrow()
            .iter()
            .any(|event| matches!(event.kind, EventKind::Press))
    );
    Ok(())
}

#[test]
fn thousand_idle_steppers_create_no_timer() -> TestResult {
    let mut app = TestAppContext::single();
    let mut harness = Harness::new(&mut app, StepperProps::default())?;
    let mut ops = Vec::new();
    for node in 65_537..66_536 {
        let mut props = StepperProps::default();
        *props.props.style = sized(20.0, 26.0);
        ops.push(Op::Create {
            id: id(node),
            kind: Kind::Stepper(Box::new(props)),
        });
        ops.push(append(0, node));
    }
    harness.commit(ops)?;
    harness.wake(1000);
    assert!(!harness.armed());
    assert_eq!(
        harness
            .base
            .cx
            .update(|_, cx| harness.base.entity.read(cx).stepper_timer.starts),
        0
    );
    Ok(())
}

#[test]
fn undrained_latest_sink_keeps_only_newest_snapshot_while_native_hold_runs() -> TestResult {
    let mut app = TestAppContext::single();
    let mut harness = Harness::new(
        &mut app,
        StepperProps {
            value_change: true,
            ..Default::default()
        },
    )?;
    let latest = Rc::new(RefCell::new(None::<dekto_core::ValueChange>));
    let posted = latest.clone();
    harness.base.cx.update(|_, cx| {
        harness.base.entity.update(cx, |surface, cx| {
            surface.core.update(cx, |core, _| {
                core.event = Rc::new(move |event| {
                    if let EventKind::ValueChange(change) = event.kind {
                        let previous = posted.take();
                        posted.replace(Some(previous.map_or(change, |old| old.coalesce(change))));
                    }
                });
            });
        });
    });
    harness.down(5.0);
    harness.wake(500);
    for _ in 0..20 {
        harness.wake(100);
    }
    assert_eq!(harness.value(), Some(22.0));
    let snapshot = latest.borrow();
    assert_eq!(
        snapshot.map(|change| (change.value(), change.revision(), change.sync())),
        Some((22.0, 22, false))
    );
    Ok(())
}

#[test]
fn nonprogress_and_divider_down_have_no_extra_release_edit() -> TestResult {
    let mut app = TestAppContext::single();
    let mut harness = Harness::new(
        &mut app,
        StepperProps {
            default_value: Some(10.0),
            max: 10.0,
            step: f64::from_bits(1),
            ..Default::default()
        },
    )?;
    harness.down(5.0);
    assert_eq!(harness.value(), Some(10.0));
    assert!(!harness.armed());
    harness.release();
    let mut other_app = TestAppContext::single();
    let mut other = Harness::new(
        &mut other_app,
        StepperProps {
            default_value: Some(5.0),
            autorepeat: false,
            ..Default::default()
        },
    )?;
    other.down(13.0);
    assert_eq!(other.value(), Some(4.0));
    other.release();
    assert_eq!(other.value(), Some(4.0));
    Ok(())
}

#[test]
fn nested_list_press_is_consumed_and_lost_realization_stops_repeat() -> TestResult {
    let mut app = TestAppContext::single();
    let mut harness = Harness::new(&mut app, StepperProps::default())?;
    let config = dekto_core::ListConfig {
        outline: false,
        reorder: true,
        selection: Some(dekto_core::SelectionConfig {
            mode: dekto_core::SelectionMode::Multiple,
            allow_empty: true,
            highlight: dekto_core::SelectionHighlight::None,
        }),
        row_metadata: dekto_core::ListMetadata::default(),
        windowed: false,
        axis: dekto_core::ListAxis::Vertical,
        extent: dekto_core::ListExtent::Fixed(dekto_core::ItemExtent::new(30.0)?),
        overscan: None,
        stick_to_end: false,
    };
    let mut ops = vec![
        view(
            65_537,
            Props {
                list: Some(Box::new(config)),
                ..styled(sized(100.0, 60.0))
            },
        ),
        append(0, 65_537),
    ];
    for row in 65_538..65_548 {
        ops.push(view(
            row,
            Props {
                press: true,
                ..Default::default()
            },
        ));
        ops.push(append(65_537, row));
    }
    ops.push(Op::ListRows(Box::new(dekto_core::ListRowsRequest::new(
        id(65_537),
        1,
        10,
        vec![dekto_core::ListRun {
            start: 0,
            count: 10,
        }]
        .into(),
        vec![dekto_core::ListSplice {
            at: 0,
            remove: 0,
            insert: 10,
        }]
        .into(),
    )?)));
    ops.extend([
        Op::Remove {
            parent: id(0),
            child: id(STEPPER),
        },
        append(65_538, STEPPER),
    ]);
    harness.commit(ops)?;
    harness.events.take();
    harness.down(5.0);
    harness.moved(20.0);
    harness.cx.simulate_mouse_up(
        point(px(10.0), px(5.0)),
        MouseButton::Left,
        Modifiers::default(),
    );
    assert_eq!(harness.value(), Some(1.0));
    assert!(!harness.events.borrow().iter().any(|event| matches!(
        event.kind,
        EventKind::Press
            | EventKind::RowAction(_)
            | EventKind::Reorder(_)
            | EventKind::SelectionChange(_)
    )));
    harness.down(5.0);
    harness.base.cx.update(|_, cx| {
        harness.base.entity.update(cx, |surface, cx| {
            assert!(
                surface
                    .renderer
                    .scroll(point(px(10.0), px(5.0)), point(px(0.0), px(-250.0)))
            );
            cx.notify();
        });
    });
    harness.wake(500);
    assert!(!harness.armed());
    assert_eq!(harness.value(), Some(2.0));
    Ok(())
}

#[test]
fn successful_each_configuration_field_cancels() -> TestResult {
    let patches = vec![
        PropsPatch {
            slider: Some(Box::new(SliderPatch {
                min: Patch::Set(0.0),
                ..Default::default()
            })),
            ..Default::default()
        },
        PropsPatch {
            slider: Some(Box::new(SliderPatch {
                max: Patch::Set(59.0),
                ..Default::default()
            })),
            ..Default::default()
        },
        PropsPatch {
            slider: Some(Box::new(SliderPatch {
                step: Patch::Set(1.0),
                ..Default::default()
            })),
            ..Default::default()
        },
        PropsPatch {
            slider: Some(Box::new(SliderPatch {
                stepper: Some(Box::new(StepperPatch {
                    wraps: Patch::Set(true),
                    ..Default::default()
                })),
                ..Default::default()
            })),
            ..Default::default()
        },
        PropsPatch {
            slider: Some(Box::new(SliderPatch {
                stepper: Some(Box::new(StepperPatch {
                    autorepeat: Patch::Set(true),
                    ..Default::default()
                })),
                ..Default::default()
            })),
            ..Default::default()
        },
    ];
    for patch in patches {
        let mut app = TestAppContext::single();
        let mut harness = Harness::new(&mut app, StepperProps::default())?;
        harness.down(5.0);
        harness.patch(patch)?;
        assert!(!harness.armed());
        harness.wake(1000);
        assert_eq!(harness.value(), Some(1.0));
    }
    Ok(())
}

#[test]
fn duplicate_down_keeps_one_session_and_nonfocusable_pointer_still_adjusts() -> TestResult {
    let mut app = TestAppContext::single();
    let mut props = StepperProps::default();
    props.props.focusable = false.into();
    let mut harness = Harness::new(&mut app, props)?;
    harness.down(5.0);
    harness.down(5.0);
    assert_eq!(harness.value(), Some(1.0));
    assert_eq!(
        harness
            .base
            .cx
            .update(|_, cx| harness.base.entity.read(cx).stepper_timer.starts),
        1
    );
    harness.wake(500);
    assert_eq!(harness.value(), Some(2.0));
    Ok(())
}

#[test]
fn replaced_session_cancels_old_wake_and_preserves_new_initial_delay() -> TestResult {
    let mut app = TestAppContext::single();
    let mut harness = Harness::new(&mut app, StepperProps::default())?;
    harness.down(5.0);
    harness.wake(100);
    harness.release();
    harness.down(5.0);
    assert_eq!(harness.value(), Some(2.0));
    harness.wake(400);
    assert_eq!(harness.value(), Some(2.0));
    harness.wake(100);
    assert_eq!(harness.value(), Some(3.0));
    Ok(())
}

#[test]
fn controlled_endpoint_stops_even_while_paused_and_later_request_does_not_restart() -> TestResult {
    let mut app = TestAppContext::single();
    let mut harness = Harness::new(
        &mut app,
        StepperProps {
            value: Some(0.0),
            wraps: false,
            ..Default::default()
        },
    )?;
    harness.down(5.0);
    harness.moved(40.0);
    harness.commit(vec![Op::SetStepperValue(Box::new(
        dekto_core::StepperValueRequest::new(id(STEPPER), 1, 59.0)?,
    ))])?;
    assert!(!harness.armed());
    harness.commit(vec![Op::SetStepperValue(Box::new(
        dekto_core::StepperValueRequest::new(id(STEPPER), 2, 10.0)?,
    ))])?;
    harness.moved(5.0);
    harness.wake(1000);
    assert_eq!(harness.value(), Some(10.0));
    assert!(!harness.armed());
    Ok(())
}

#[test]
fn window_close_cancels_timer_even_when_test_retains_surface_entity() -> TestResult {
    let mut app = TestAppContext::single();
    let mut harness = Harness::new(&mut app, StepperProps::default())?;
    harness.down(5.0);
    harness.cx.update(|window, _| window.remove_window());
    app.update(|cx| {
        assert!(
            harness
                .entity
                .read(cx)
                .renderer
                .stepper_deadline()
                .is_none()
        );
    });
    app.update(|cx| {
        assert_eq!(
            harness
                .entity
                .read(cx)
                .tree(cx)
                .stepper_state(id(STEPPER))
                .map(dekto_core::StepperState::value),
            Some(1.0)
        );
    });
    Ok(())
}

#[test]
fn shift_is_one_step_chords_pass_through_and_disabled_keys_do_nothing() -> TestResult {
    let mut app = TestAppContext::single();
    let mut harness = Harness::new(&mut app, StepperProps::default())?;
    harness.down(5.0);
    harness.release();
    for (modifiers, expected) in [
        (
            Modifiers {
                shift: true,
                ..Default::default()
            },
            2.0,
        ),
        (
            Modifiers {
                control: true,
                ..Default::default()
            },
            2.0,
        ),
        (
            Modifiers {
                alt: true,
                ..Default::default()
            },
            2.0,
        ),
        (
            Modifiers {
                platform: true,
                ..Default::default()
            },
            2.0,
        ),
        (
            Modifiers {
                function: true,
                ..Default::default()
            },
            2.0,
        ),
    ] {
        harness.cx.simulate_event(gpui::KeyDownEvent {
            keystroke: gpui::Keystroke {
                key: "up".into(),
                modifiers,
                ..Default::default()
            },
            is_held: false,
            prefer_character_input: false,
        });
        assert_eq!(harness.value(), Some(expected));
        assert!(!harness.armed());
    }
    harness.patch(PropsPatch {
        slider: Some(Box::new(SliderPatch {
            disabled: Patch::Set(true),
            ..Default::default()
        })),
        ..Default::default()
    })?;
    harness.cx.simulate_event(gpui::KeyDownEvent {
        keystroke: gpui::Keystroke {
            key: "up".into(),
            ..Default::default()
        },
        is_held: true,
        prefer_character_input: false,
    });
    assert_eq!(harness.value(), Some(2.0));
    assert!(!harness.armed());
    Ok(())
}
