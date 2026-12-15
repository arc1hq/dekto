//! The frame a replaced session drew last stays on screen until the next session is shown:
//! what shows it, what stays inert until then, and what is freed afterwards.
use super::{
    fixtures::*,
    session_states::{PNG, alert, clipboard, image, link},
    session_support::{BLOCK, LAUNCH_TITLE, Stage, TIME_ZONE, first_batch, first_tree},
    *,
};
use dekto_core::{
    Accessibility, AccessibilityText, HostApiError, ImageSource, ItemExtent, ListAxis, ListConfig,
    ListExtent,
};
use gpui::{FileDropEvent, InputEvent, MouseDownEvent};
use std::sync::Arc;

const NODE: u64 = 70_000;

const OTHER: u64 = 70_001;

/// A stage whose first session has mounted its first batch.
fn mounted() -> Result<Stage, Box<dyn Error>> {
    let mut stage = Stage::open()?;
    stage.handle().submit(first_batch())?;
    stage.park();
    Ok(stage)
}

/// The running session is shown with no commit, and nothing of the frame before is left.
fn assert_shown_empty(stage: &mut Stage, frame: &gpui::WeakEntity<Surface>) {
    assert!(stage.held().is_none());
    assert!(frame.upgrade().is_none());
    assert!(stage.read_with(|surface, cx| *surface.tree(cx) == rooted_tree()));
}

#[test]
fn the_first_commit_replaces_the_held_frame_in_one_update() -> TestResult {
    let mut stage = mounted()?;
    let frame = stage.weak();
    let picture = stage.picture();
    let number = stage.replace_now()?;
    // Ready already, so its engine starts while the frame is held.
    assert_eq!(stage.running(), number);
    assert_eq!(
        stage.held().map(|held| held.downgrade()),
        Some(frame.clone())
    );
    assert_eq!(stage.picture(), picture);
    stage.advance(700);
    assert_eq!(stage.picture(), picture);
    let events = stage.shared.close_button_at_event.borrow().len();
    let applied = stage.shared.close_button.borrow().len();
    let mut ops = image(NODE, ImageSource::Data("data:,".into()));
    ops.extend([
        view(BLOCK, pressable(sized(100.0, 100.0))),
        append(0, BLOCK),
    ]);
    ops.rotate_right(2);
    stage.handle().submit(batch(ops))?;
    stage.park();
    assert!(stage.held().is_none());
    assert!(frame.upgrade().is_none());
    assert!(stage.read_with(|surface, cx| surface.tree(cx).get(id(BLOCK)).is_some()));
    // Its first frame applied the close button before anything the commit deferred ran, so
    // no frame and no effect came between the swap, the commit and that frame.
    let at_first_event = stage.shared.close_button_at_event.borrow()[events];
    assert_eq!(at_first_event, applied + 1);
    Ok(())
}

#[test]
fn every_frame_of_a_session_shown_by_its_commit_draws_the_commit() -> TestResult {
    let mut stage = mounted()?;
    for _ in 0..5 {
        stage.replace();
        stage.advance(300);
        stage.handle().submit(first_batch())?;
        stage.park();
        assert!(stage.read(|surface| surface.renderer.frames()) > 0);
        assert_eq!(stage.empty_frames(), 0);
        stage.redraw();
        assert_eq!(stage.empty_frames(), 0);
    }
    // The count tells: a session shown without a commit draws frames without the node.
    stage.replace();
    stage.show();
    assert!(stage.empty_frames() > 0);
    Ok(())
}

#[test]
fn the_bound_shows_a_session_that_commits_nothing() -> TestResult {
    let mut stage = mounted()?;
    let frame = stage.weak();
    stage.replace();
    stage.advance(1_999);
    assert!(stage.held().is_some());
    stage.advance(1);
    assert_shown_empty(&mut stage, &frame);
    // A commit after that is an ordinary one.
    stage.handle().submit(first_batch())?;
    stage.park();
    assert!(stage.read_with(|surface, cx| *surface.tree(cx) == first_tree()));
    Ok(())
}

#[test]
fn a_rejected_first_commit_shows_the_failed_session() -> TestResult {
    let mut stage = mounted()?;
    let frame = stage.weak();
    let number = stage.replace();
    stage
        .handle()
        .submit(batch(vec![Op::Destroy { id: id(99_999) }]))?;
    stage.park();
    assert_shown_empty(&mut stage, &frame);
    assert!(stage.read_with(|surface, cx| surface.core.read(cx).failed));
    let calls = stage.calls_of(number);
    assert!(matches!(&*calls, [call] if call.starts_with("error")));
    // Its failed frame is the next one held.
    let picture = stage.picture();
    stage.replace();
    assert!(stage.held().is_some());
    assert_eq!(stage.picture(), picture);
    Ok(())
}

#[test]
fn a_session_that_stops_before_its_first_commit_is_shown_at_once() -> TestResult {
    type Stop = fn(&mut Stage);
    let stops: [Stop; 2] = [
        |stage| stage.handle().close_submissions(),
        // Its engine's thread ended, and every handle with it.
        |stage| drop(stage.shared.started.borrow_mut().pop()),
    ];
    for stop in stops {
        let mut stage = mounted()?;
        let frame = stage.weak();
        stage.replace();
        assert!(stage.held().is_some());
        stop(&mut stage);
        stage.park();
        assert_shown_empty(&mut stage, &frame);
        assert!(stage.read(|surface| surface.environment.is_none()));
        assert!(!stage.process.submissions.gone());
        assert_eq!(stage.replace(), 3);
        assert_eq!(stage.running(), 3);
    }
    Ok(())
}

#[test]
fn an_alert_before_the_first_commit_shows_its_session_first() -> TestResult {
    let mut stage = mounted()?;
    let frame = stage.weak();
    let number = stage.replace();
    stage.handle().alert_blocking(alert())?;
    stage.handle().submit(first_batch())?;
    stage.park();
    assert!(frame.upgrade().is_none());
    assert!(stage.read_with(|surface, cx| surface.core.read(cx).sheet_open.get()));
    assert!(stage.read_with(|surface, cx| *surface.tree(cx) == first_tree()));
    let answer = stage.shared.answers.borrow().last().cloned();
    answer.expect("the alert was presented").try_send(0)?;
    stage.park();
    assert!(!stage.read_with(|surface, cx| surface.core.read(cx).sheet_open.get()));
    assert_eq!(stage.calls_of(number).len(), 2, "applied and answered");
    Ok(())
}

#[test]
fn a_stop_notice_before_the_first_commit_shows_its_session_with_the_notice() -> TestResult {
    let mut stage = mounted()?;
    let frame = stage.weak();
    stage.replace();
    stage.handle().show_stopped()?;
    stage.park();
    assert_shown_empty(&mut stage, &frame);
    stage.redraw();
    stage.park();
    assert!(stage.cx.debug_bounds(crate::stopped::NOTICE).is_some());
    Ok(())
}

#[test]
fn a_quit_shows_the_held_session_and_quits_once() -> TestResult {
    type Quit = fn(&mut Stage);
    let quits: [Quit; 2] = [|stage| stage.handle().quit(), |stage| stage.replacer.quit()];
    for quit in quits {
        let mut stage = mounted()?;
        let frame = stage.weak();
        stage.replace();
        quit(&mut stage);
        stage.park();
        assert_shown_empty(&mut stage, &frame);
        assert_eq!(*stage.shared.log.borrow(), ["quit"]);
        assert!(stage.process.submissions.gone());
        assert!(stage.replacer.request(9).is_err());
    }
    Ok(())
}

#[test]
fn closing_the_window_ends_the_held_session_and_frees_the_frame() -> TestResult {
    let mut stage = mounted()?;
    let frame = stage.weak();
    let number = stage.replace();
    let results = clipboard(&stage.handle(), "late");
    stage.handle().alert_blocking(alert())?;
    stage.close_window();
    assert!(frame.upgrade().is_none());
    assert_eq!(*stage.shared.log.borrow(), ["quit"]);
    assert_eq!(results.try_recv(), Ok(Err(HostApiError::WindowClosed)));
    // The alert is owed its one completion.
    assert_eq!(
        stage
            .calls_of(number)
            .iter()
            .filter(|call| call.contains("WindowClosed"))
            .count(),
        1
    );
    assert!(matches!(
        stage.handle().submit(first_batch()),
        Err(SubmitError::Closed(_))
    ));
    stage.advance(10_000);
    assert_eq!(stage.calls_of(number).len(), 1);
    Ok(())
}

#[test]
fn a_replacement_while_held_keeps_the_frame_and_drops_the_held_session() -> TestResult {
    let mut stage = mounted()?;
    let frame = stage.weak();
    let picture = stage.picture();
    let mut superseded = Vec::new();
    for _ in 0..3 {
        let number = stage.replace();
        stage.advance(1_500);
        superseded.push((
            number,
            stage.handle(),
            stage
                .shared
                .started
                .borrow()
                .last()
                .map(|started| started.callbacks.clone())
                .expect("started"),
        ));
        // Held 1.5 s each: the bound is each session's own.
        assert_eq!(
            stage.held().map(|held| held.downgrade()),
            Some(frame.clone())
        );
        assert_eq!(stage.picture(), picture);
    }
    let last = stage.replace();
    for (number, handle, callbacks) in &superseded {
        assert!(matches!(
            handle.submit(first_batch()),
            Err(SubmitError::Closed(_))
        ));
        assert_eq!(
            clipboard(handle, "late").try_recv(),
            Ok(Err(HostApiError::Stopped))
        );
        handle.quit();
        assert_eq!(handle.commands.receiver_count(), 0);
        assert!(callbacks.upgrade().is_none());
        assert_eq!(stage.calls_of(*number), Vec::<String>::new());
    }
    stage.park();
    assert!(stage.shared.log.borrow().is_empty());
    assert_eq!(
        stage.held().map(|held| held.downgrade()),
        Some(frame.clone())
    );
    assert_eq!(stage.picture(), picture);
    stage.handle().submit(first_batch())?;
    stage.park();
    assert!(frame.upgrade().is_none());
    assert_eq!(stage.empty_frames(), 0);
    assert_eq!(stage.calls_of(last), ["applied 2"]);
    stage.advance(10_000);
    assert!(stage.read_with(|surface, cx| *surface.tree(cx) == first_tree()));
    Ok(())
}

#[test]
fn a_held_session_s_queued_work_settles_when_it_is_superseded() -> TestResult {
    let mut stage = mounted()?;
    let number = stage.replace_now()?;
    let handle = stage.handle();
    let copied = clipboard(&handle, "stale");
    handle.alert_blocking(alert())?;
    handle.submit(first_batch())?;
    stage.replace_now()?;
    stage.park();
    assert_eq!(copied.try_recv(), Ok(Err(HostApiError::Stopped)));
    assert!(copied.try_recv().is_err());
    assert!(stage.shared.answers.borrow().is_empty());
    assert_eq!(stage.calls_of(number), Vec::<String>::new());
    assert!(stage.held().is_some());
    Ok(())
}

#[test]
fn a_refused_replacement_leaves_the_held_session_waiting() -> TestResult {
    let mut stage = mounted()?;
    let frame = stage.weak();
    let number = stage.replace();
    stage.shared.refuse.borrow_mut().push(3);
    stage.replace();
    stage.cx.update(|window, _| window.set_scale_factor(0.0));
    stage.replace();
    assert_eq!(stage.shared.refused.borrow().len(), 1);
    stage.cx.update(|window, _| window.set_scale_factor(2.0));
    assert_eq!(stage.running(), number);
    assert_eq!(stage.held().map(|held| held.downgrade()), Some(frame));
    stage.handle().submit(first_batch())?;
    stage.park();
    assert_eq!(stage.calls_of(number), ["applied 2"]);
    assert_eq!(stage.empty_frames(), 0);
    Ok(())
}

#[test]
fn host_requests_before_the_first_commit_are_answered_while_the_frame_is_held() -> TestResult {
    let mut stage = mounted()?;
    stage.replace();
    let copied = clipboard(&stage.handle(), "held");
    let opened = link(&stage.handle());
    stage.park();
    assert!(stage.held().is_some());
    assert!(copied.try_recv()?.is_ok());
    assert_eq!(
        stage
            .cx
            .read_from_clipboard()
            .and_then(|item| item.text())
            .as_deref(),
        Some("held")
    );
    // Tests reach no platform link handler; only a request that ran finds that out.
    assert_eq!(opened.try_recv(), Ok(Err(HostApiError::Unavailable)));
    // They do not extend the bound.
    for _ in 0..4 {
        stage.advance(500);
        let answered = clipboard(&stage.handle(), "again");
        stage.park();
        assert!(answered.try_recv().is_ok());
    }
    assert!(stage.held().is_none());
    Ok(())
}

#[test]
fn host_requests_keep_one_budget_across_the_showing() -> TestResult {
    let mut stage = mounted()?;
    let spend = |stage: &mut Stage| {
        let mut accepted = 0;
        for _ in 0..40 {
            let result = clipboard(&stage.handle(), "x");
            stage.park();
            if result.try_recv() == Ok(Err(HostApiError::RateLimited)) {
                break;
            }
            accepted += 1;
        }
        accepted
    };
    stage.handle().submit(batch(vec![]))?;
    let whole = spend(&mut stage);
    assert!((1..40).contains(&whole));
    stage.replace();
    let held = spend(&mut stage);
    assert!(stage.held().is_some());
    assert_eq!(held, whole);
    stage.handle().submit(first_batch())?;
    assert!(spend(&mut stage) < whole);
    assert!(stage.held().is_none());
    Ok(())
}

#[test]
fn a_held_session_starts_with_the_environment_its_surface_goes_on_from() -> TestResult {
    let mut stage = mounted()?;
    let number = stage.replace();
    stage.handle().submit(first_batch())?;
    stage.park();
    let started = stage.shared.started.borrow()[1].environment.clone();
    let published = |stage: &mut Stage| {
        stage.read(|surface| {
            let controller = surface.environment.as_ref().expect("installed");
            controller.state.published.clone()
        })
    };
    assert_eq!(published(&mut stage), started);
    stage.advance(1_000);
    assert_eq!(stage.calls_of(number), ["applied 2"], "no duplicate");
    stage.cx.simulate_resize(size(px(700.0), px(500.0)));
    stage.advance(1_000);
    assert_eq!(stage.calls_of(number), ["applied 2", "environment 700"]);
    assert_eq!(published(&mut stage).revision, started.revision + 1);
    Ok(())
}

#[test]
fn an_environment_change_while_held_is_delivered_once_when_shown() -> TestResult {
    let mut stage = mounted()?;
    let number = stage.replace();
    stage.advance(150);
    stage.cx.simulate_resize(size(px(700.0), px(500.0)));
    stage.cx.simulate_resize(size(px(800.0), px(600.0)));
    stage.park();
    assert_eq!(stage.calls_of(number), Vec::<String>::new());
    stage.handle().submit(first_batch())?;
    stage.park();
    assert_eq!(stage.calls_of(number), ["environment 800", "applied 2"]);
    stage.advance(1_000);
    assert_eq!(stage.calls_of(number).len(), 2);
    let revision = stage.read(|surface| {
        let controller = surface.environment.as_ref().expect("installed");
        controller.state.published.revision
    });
    assert_eq!(revision, 1);
    Ok(())
}

#[test]
fn a_change_undone_while_held_is_not_delivered_and_a_recent_one_waits_its_interval() -> TestResult {
    let mut stage = mounted()?;
    let number = stage.replace();
    stage.cx.simulate_resize(size(px(700.0), px(500.0)));
    stage.cx.simulate_resize(size(px(640.0), px(480.0)));
    stage.advance(150);
    stage.handle().submit(first_batch())?;
    stage.park();
    stage.advance(1_000);
    assert_eq!(stage.calls_of(number), ["applied 2"]);

    let number = stage.replace();
    stage.cx.simulate_resize(size(px(700.0), px(500.0)));
    stage.handle().submit(first_batch())?;
    stage.park();
    assert_eq!(stage.calls_of(number), ["applied 2"]);
    stage.advance(100);
    assert_eq!(stage.calls_of(number), ["applied 2", "environment 700"]);
    Ok(())
}

#[test]
fn a_locale_change_while_held_is_delivered_once_when_shown() -> TestResult {
    let mut stage = mounted()?;
    let number = stage.replace();
    // An activation that reads it again finds no surface to.
    TIME_ZONE.set("Europe/Warsaw".to_owned());
    crate::headless::activate(&mut stage.cx);
    stage.handle().submit(first_batch())?;
    stage.park();
    assert_eq!(stage.calls_of(number), ["environment 640", "applied 2"]);
    stage.advance(1_000);
    assert_eq!(stage.calls_of(number).len(), 2);
    Ok(())
}

#[test]
fn a_window_deactivated_while_held_is_inactive_when_shown() -> TestResult {
    let mut stage = mounted()?;
    stage.replace();
    let picture = stage.picture();
    stage.cx.deactivate_window();
    stage.park();
    assert_eq!(stage.picture(), picture);
    stage.handle().submit(first_batch())?;
    stage.park();
    assert!(!stage.read(|surface| surface.renderer.shows_window_active()));
    Ok(())
}

#[test]
fn a_resize_draws_the_held_frame_where_it_was_over_the_fill() -> TestResult {
    let mut stage = mounted()?;
    let quads = |stage: &mut Stage| stage.cx.update(|window, _| window.painted_quads());
    let drawn = quads(&mut stage);
    stage.replace();
    stage.cx.simulate_resize(size(px(800.0), px(600.0)));
    let grown = quads(&mut stage);
    assert_eq!(grown.len(), drawn.len() + 2);
    let (strips, rest) = grown.split_at(2);
    for (before, after) in drawn.iter().zip(rest) {
        assert_eq!(
            (before.bounds, before.background),
            (after.bounds, after.background)
        );
    }
    let covered: Vec<_> = strips.iter().map(|quad| quad.bounds).collect();
    let scaled = |x: f32, y: f32, width: f32, height: f32| {
        gpui::Bounds::new(point(px(x), px(y)), size(px(width), px(height))).scale(2.0)
    };
    assert_eq!(
        covered,
        [
            scaled(640.0, 0.0, 160.0, 600.0),
            scaled(0.0, 480.0, 640.0, 120.0),
        ]
    );
    assert!(
        strips
            .iter()
            .all(|strip| strip.background == drawn[0].background)
    );
    stage.cx.simulate_resize(size(px(300.0), px(200.0)));
    assert_eq!(quads(&mut stage).len(), drawn.len());
    assert!(stage.held().is_some());
    stage.handle().submit(first_batch())?;
    stage.park();
    assert!(stage.held().is_none());
    Ok(())
}

/// Text, a selection of it and a translucent span, with a tooltip shown over them.
fn tooltip_over_selected_text(stage: &mut Stage) -> TestResult {
    let accessibility = Accessibility {
        tooltip: AccessibilityText::new("Shown".to_owned())?,
        ..Accessibility::default()
    };
    stage.mount(vec![
        view(
            NODE,
            Props {
                style: Style {
                    opacity: Some(dekto_core::Opacity::new(0.5)?),
                    ..sized(300.0, 100.0)
                }
                .into(),
                accessibility: Some(Box::new(accessibility)),
                ..Props::default()
            },
        ),
        text(
            OTHER,
            Props {
                selectable: true,
                ..Props::default()
            },
        ),
        raw(OTHER + 1, "selected text"),
        append(OTHER, OTHER + 1),
        append(NODE, OTHER),
        append(0, NODE),
    ]);
    stage.down((2.0, 8.0));
    stage.cx.simulate_mouse_move(
        point(px(60.0), px(8.0)),
        MouseButton::Left,
        Modifiers::default(),
    );
    stage.up((60.0, 8.0));
    // A press hides the tooltip until the pointer comes back.
    for at in [point(px(400.0), px(300.0)), point(px(50.0), px(60.0))] {
        stage.cx.simulate_mouse_move(at, None, Modifiers::default());
    }
    stage.advance(1_000);
    stage.read(|surface| {
        assert!(surface.renderer.shown_tooltip().is_some());
        assert!(surface.renderer.text_to_copy().is_some());
    });
    Ok(())
}

/// A row dragged out of its place, with its preview under the pointer.
fn reorder_drag(stage: &mut Stage) -> TestResult {
    let mut ops = vec![view(
        NODE,
        Props {
            list: Some(Box::new(ListConfig {
                outline: false,
                selection: None,
                reorder: true,
                row_metadata: dekto_core::ListMetadata::default(),
                windowed: false,
                axis: ListAxis::Vertical,
                extent: ListExtent::Fixed(ItemExtent::new(20.0)?),
                overscan: None,
                stick_to_end: false,
            })),
            style: sized(200.0, 100.0).into(),
            ..Props::default()
        },
    )];
    for row in 1..=3 {
        ops.push(view(
            NODE + row,
            styled(Style {
                background: Some(dekto_core::Color::from([255, 0, 0, 255]).into()),
                ..sized(50.0, 20.0)
            }),
        ));
        ops.push(append(NODE, NODE + row));
    }
    ops.push(append(0, NODE));
    stage.mount(ops);
    stage.down((20.0, 10.0));
    for y in [14.0, 33.0] {
        stage.cx.simulate_mouse_move(
            point(px(20.0), px(y)),
            MouseButton::Left,
            Modifiers::default(),
        );
    }
    assert!(matches!(
        stage.read(|surface| surface.renderer.reorder_probe()),
        Some(crate::retained::ReorderProbe {
            dragging: true,
            gap: Some(_)
        })
    ));
    Ok(())
}

#[test]
fn the_held_frame_has_everything_the_last_frame_drew() -> TestResult {
    type Draw = fn(&mut Stage) -> TestResult;
    let frames: [Draw; 2] = [tooltip_over_selected_text, reorder_drag];
    for draw in frames {
        let mut stage = mounted()?;
        let plain = stage.picture();
        draw(&mut stage)?;
        let picture = stage.picture();
        assert_ne!(picture, plain);
        stage.replace();
        assert_eq!(stage.picture(), picture);
        stage.advance(1_000);
        stage
            .cx
            .simulate_mouse_move(point(px(400.0), px(300.0)), None, Modifiers::default());
        stage.redraw();
        assert_eq!(stage.picture(), picture);
        stage.handle().submit(first_batch())?;
        stage.park();
        assert_eq!(stage.picture(), plain);
    }
    Ok(())
}

#[test]
fn a_caret_stays_as_the_last_frame_drew_it() -> TestResult {
    // 725 ms after the caret appeared it is hidden, for 350 ms.
    for (after, shown) in [(100, true), (800, false)] {
        let mut stage = mounted()?;
        let mut props = dekto_core::TextInputProps::default();
        *props.props.style = sized(200.0, 30.0);
        stage.mount(vec![
            Op::Create {
                id: id(NODE),
                kind: Kind::TextInput(Box::new(props)),
            },
            append(0, NODE),
        ]);
        stage.cx.simulate_keystrokes("tab");
        stage.advance(after);
        let picture = stage.picture();
        stage.replace();
        for _ in 0..4 {
            stage.advance(400);
            stage.redraw();
            assert_eq!(stage.picture(), picture, "caret shown: {shown}");
        }
        assert!(stage.held().is_some());
    }
    Ok(())
}

#[test]
fn a_commit_no_frame_has_drawn_is_in_the_held_frame() -> TestResult {
    let mut stage = mounted()?;
    stage.commit(vec![
        text(NODE, Props::default()),
        raw(OTHER, "gone"),
        append(NODE, OTHER),
        append(0, NODE),
    ]);
    let window = stage.process.window;
    // The last frame's recording names nodes the commit destroys.
    stage.replace_between(
        |cx| {
            let ops = vec![
                Op::Remove {
                    parent: id(0),
                    child: id(NODE),
                },
                Op::Destroy { id: id(NODE) },
                Op::Remove {
                    parent: id(0),
                    child: id(BLOCK),
                },
                Op::Destroy { id: id(BLOCK) },
                view(
                    NODE + 10,
                    styled(Style {
                        background: Some(dekto_core::Color::from([0, 0, 255, 255]).into()),
                        ..sized(30.0, 30.0)
                    }),
                ),
                append(0, NODE + 10),
            ];
            window
                .update(cx, |surface, _, cx| surface.apply(batch(ops), cx))
                .expect("the window is open")
                .expect("valid batch");
        },
        |_| {},
    )?;
    stage.redraw();
    let quads = stage.cx.update(|window, _| window.painted_quads());
    let blue = gpui::Bounds::new(point(px(0.0), px(0.0)), size(px(30.0), px(30.0))).scale(2.0);
    assert!(quads.iter().any(|quad| quad.bounds == blue));
    assert!(stage.held().is_some());
    Ok(())
}

#[test]
fn the_held_frame_has_no_listener_even_before_gpui_draws_again() -> TestResult {
    let mut stage = mounted()?;
    let frame = stage.weak();
    let window = stage.process.window;
    stage.replace_between(
        |_| {},
        |cx| {
            let pressed = gpui::AnyWindowHandle::from(window).update(cx, |_, window, cx| {
                let press = MouseDownEvent {
                    position: point(px(10.0), px(10.0)),
                    button: MouseButton::Left,
                    click_count: 1,
                    ..MouseDownEvent::default()
                };
                window.dispatch_event(press.to_platform_input(), cx);
                window.dispatch_keystroke(gpui::Keystroke::parse("tab").expect("a key"), cx);
                let held = frame.upgrade().expect("held");
                held.read(cx).renderer.pressed().len()
            });
            assert_eq!(pressed.expect("the window is open"), 0);
        },
    )?;
    Ok(())
}

#[test]
fn images_live_as_long_as_the_held_frame_and_no_load_starts() -> TestResult {
    let mut stage = mounted()?;
    stage.mount(image(NODE, ImageSource::Data(PNG.into())));
    stage.update(|surface, _, cx| {
        surface
            .core
            .update(cx, |core, _| core.controlled_images = Some(Vec::new()));
    });
    let mut waiting = image(OTHER, ImageSource::Bundle("a.png".into()));
    waiting.extend(image(OTHER + 1, ImageSource::Bundle("b.png".into())));
    waiting.extend(image(OTHER + 2, ImageSource::Bundle("c.png".into())));
    stage.commit(waiting);
    let surface = stage.surface();
    let bitmap = stage
        .cx
        .update(|_, cx| surface.read(cx).renderer.ready_images_for_test(id(NODE)));
    let jobs = stage.update(|surface, _, cx| {
        let jobs = surface
            .core
            .update(cx, |core, _| core.controlled_images.replace(Vec::new()));
        jobs.expect("controlled loader")
    });
    assert_eq!(jobs.len(), 2);
    let picture = stage.picture();
    stage.replace();
    let in_atlas = |stage: &mut Stage| {
        stage
            .cx
            .update(|window, _| window.has_image_atlas_entry(&bitmap))
    };
    for job in &jobs {
        stage.cx.update(|_, cx| {
            surface.update(cx, |surface, cx| {
                let decoded = dekto_assets::DecodedImage {
                    width: 1,
                    height: 1,
                    bgra: vec![0, 0, 255, 255],
                };
                surface.finish_image(job, Ok(decoded), cx);
                assert_eq!(
                    surface
                        .core
                        .read(cx)
                        .controlled_images
                        .as_ref()
                        .map(Vec::len),
                    Some(0)
                );
            });
        });
    }
    drop(surface);
    stage.redraw();
    assert_eq!(stage.picture(), picture);
    assert!(in_atlas(&mut stage));
    stage.handle().submit(first_batch())?;
    stage.park();
    assert!(!in_atlas(&mut stage));
    assert_eq!(Arc::strong_count(&bitmap), 1);
    Ok(())
}

#[test]
fn declared_chrome_stays_until_the_session_is_shown_and_its_items_are_inert() -> TestResult {
    let token = dekto_core::MenuItemToken::new(1)?;
    let mut stage = mounted()?;
    stage.advance(250);
    stage.commit(vec![
        Op::MenuBar {
            root: id(0),
            menu: Some(Box::new(dekto_core::MenuBar {
                app_items: vec![],
                menus: vec![dekto_core::Menu::Custom {
                    label: "File".into(),
                    items: vec![],
                }],
            })),
        },
        Op::Window {
            root: id(0),
            title: Some("Declared".into()),
            edited: true,
        },
    ]);
    let item = stage
        .cx
        .cx
        .update(|cx| crate::app_menu::MenuUnboundCommand {
            item: token,
            session: cx
                .try_global::<crate::app_menu::CommandTarget>()
                .map(|target| target.session),
        });
    let declared = stage.menu.window_declarations.borrow().len();
    let number = stage.replace();
    let calls = stage.calls_of(1);
    assert_eq!(stage.menus(), ["Notes", "Edit", "File", "Window"]);
    assert_eq!(stage.menu.window_declarations.borrow().len(), declared);
    stage.cx.dispatch_action(item);
    stage.park();
    assert_eq!(stage.calls_of(1), calls);
    assert_eq!(stage.calls_of(number), Vec::<String>::new());
    stage.handle().submit(batch(vec![Op::Window {
        root: id(0),
        title: Some("Declared again".into()),
        edited: false,
    }]))?;
    stage.park();
    assert_eq!(stage.menus(), ["Notes", "Edit", "Window"]);
    let declarations = stage.menu.window_declarations.borrow();
    let titles: Vec<_> = declarations
        .split_at(declared)
        .1
        .iter()
        .map(|declaration| declaration.title.as_str())
        .collect();
    assert_eq!(titles, [LAUNCH_TITLE, "Declared again"]);
    Ok(())
}

#[test]
fn files_dropped_on_the_held_frame_reach_no_session() -> TestResult {
    let mut stage = mounted()?;
    let at = point(px(50.0), px(50.0));
    let number = stage.replace();
    let calls = stage.calls_of(1);
    stage.cx.simulate_event(FileDropEvent::Entered {
        position: at,
        paths: gpui::ExternalPaths(vec![std::path::PathBuf::from("/private/photo.png")].into()),
    });
    stage
        .cx
        .simulate_event(FileDropEvent::Submit { position: at });
    stage.park();
    assert!(stage.held().is_some());
    assert_eq!(stage.calls_of(1), calls);
    assert_eq!(stage.calls_of(number), Vec::<String>::new());
    Ok(())
}

#[test]
fn the_old_sheet_has_ended_when_a_commit_made_inside_ready_is_shown() -> TestResult {
    let mut stage = mounted()?;
    stage.handle().alert_blocking(alert())?;
    stage.park();
    stage.shared.on_ready.replace(Some(Box::new(|handle| {
        assert!(handle.submit(first_batch()).is_ok());
    })));
    stage.replace_now()?;
    assert!(stage.held().is_some());
    assert!(stage.shared.log.borrow().is_empty());
    // Task by task: the surface whose first frame applies the close button comes after.
    while stage.held().is_some() {
        assert!(
            stage.cx.executor().tick(),
            "the commit is still to be shown"
        );
    }
    assert_eq!(*stage.shared.log.borrow(), ["end sheet"]);
    assert_eq!(stage.shared.close_button.borrow().last(), Some(&true));
    Ok(())
}
