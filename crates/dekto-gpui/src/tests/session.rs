//! Requests for another session, their refusals, and what a replacement means for the
//! window's end, the exit status and the alerts.
use super::{
    fixtures::*,
    session_states::{alert, clipboard},
    session_support::{Stage, first_batch, first_tree},
    *,
};
use crate::session::replacements;
use std::sync::Arc;

/// A 200 × 30 text input, node 70,000.
fn focusable_input() -> Vec<Op> {
    let mut props = dekto_core::TextInputProps::default();
    *props.props.style = sized(200.0, 30.0);
    props.change_text = true;
    vec![
        Op::Create {
            id: id(70_000),
            kind: Kind::TextInput(Box::new(props)),
        },
        append(0, 70_000),
    ]
}

#[test]
fn a_replacement_starts_a_fresh_session_in_the_same_window() -> TestResult {
    let mut stage = Stage::open()?;
    stage.handle().submit(first_batch())?;
    stage.park();
    let window = stage.process.window.window_id();
    let first = stage.handle();
    assert_eq!(stage.replace(), 2);
    assert_eq!(stage.running(), 2);
    assert_eq!(
        stage
            .cx
            .update(|native, _| native.window_handle().window_id()),
        window
    );
    assert!(matches!(
        first.submit(batch(vec![])),
        Err(SubmitError::Closed(_))
    ));
    stage.handle().submit(first_batch())?;
    stage.park();
    assert!(stage.read_with(|surface, cx| *surface.tree(cx) == first_tree()));
    Ok(())
}

#[test]
fn each_session_uses_the_file_table_it_brought_until_another_replaces_it() -> TestResult {
    let mut stage = Stage::open()?;
    stage.handle().submit(first_batch())?;
    stage.park();
    let brought = |stage: &Stage, number: u32| stage.shared.files.borrow()[&number].clone();
    let used = |stage: &mut Stage| {
        stage.read_with(|surface, cx| surface.core.read(cx).dropped_files.clone())
    };
    let first = brought(&stage, stage.running());
    assert!(Arc::ptr_eq(&used(&mut stage), &first));
    let photo = std::path::PathBuf::from("/private/photo.png");
    let admitted = first
        .write()
        .unwrap()
        .admit_drop(std::slice::from_ref(&photo), false)
        .expect("an empty table admits a drop");
    let handle = admitted[0].handle;
    assert!(used(&mut stage).read().unwrap().contains(handle));
    let next = stage.replace();
    stage.show();
    let second = brought(&stage, next);
    assert!(Arc::ptr_eq(&used(&mut stage), &second));
    assert!(!Arc::ptr_eq(&first, &second));
    // The ended session's table resolves nothing for a clone its maker kept.
    assert!(first.read().unwrap().is_empty());
    assert!(second.read().unwrap().is_empty());
    Ok(())
}

#[test]
fn the_newest_request_wins_and_returns_the_superseded_payload() -> TestResult {
    let mut stage = Stage::open()?;
    assert_eq!(stage.replacer.request(7)?, None);
    assert_eq!(stage.replacer.request(8)?, Some(7));
    assert_eq!(stage.replacer.request(9)?, Some(8));
    stage.park();
    assert_eq!(stage.running(), 9);
    assert_eq!(stage.shared.started.borrow().len(), 2);
    // A served request leaves the slot empty for the next.
    assert_eq!(stage.replacer.request(10)?, None);
    stage.park();
    assert_eq!(stage.running(), 10);
    Ok(())
}

#[test]
fn a_request_from_a_worker_thread_never_waits_for_the_main_thread() -> TestResult {
    let mut stage = Stage::open()?;
    let replacer = stage.replacer.clone();
    // The main thread is in `join` while the worker requests.
    let superseded = std::thread::spawn(move || {
        (0..100_u32)
            .filter(|number| {
                replacer
                    .request(100 + number)
                    .is_ok_and(|superseded| superseded.is_some())
            })
            .count()
    })
    .join()
    .expect("the worker does not panic");
    assert_eq!(superseded, 99);
    stage.park();
    assert_eq!(stage.running(), 199);
    assert_eq!(stage.shared.started.borrow().len(), 2);
    Ok(())
}

#[test]
fn a_request_next_refuses_leaves_the_running_session_untouched() -> TestResult {
    let mut stage = Stage::open()?;
    stage.handle().submit(first_batch())?;
    stage.park();
    stage.shared.refuse.borrow_mut().push(2);
    let surface = stage.weak();
    stage.replace();
    assert_eq!(stage.running(), 1);
    assert_eq!(stage.weak(), surface);
    stage.handle().submit(batch(vec![]))?;
    stage.park();
    assert_eq!(stage.calls_of(1), ["applied 2", "applied 3"]);
    assert_eq!(stage.replace(), 3);
    assert_eq!(stage.running(), 3);
    Ok(())
}

#[test]
fn an_invalid_environment_refuses_before_the_running_session_stops() -> TestResult {
    let mut stage = Stage::open()?;
    stage.handle().submit(first_batch())?;
    stage.park();
    let surface = stage.weak();
    stage.cx.update(|window, _| window.set_scale_factor(0.0));
    stage.replace();
    assert_eq!(stage.running(), 1);
    assert_eq!(stage.weak(), surface);
    assert_eq!(stage.shared.refused.borrow().len(), 1);
    stage.cx.update(|window, _| window.set_scale_factor(2.0));
    let handle = stage.handle();
    handle.submit(batch(vec![]))?;
    stage.park();
    assert!(stage.calls_of(1).contains(&"applied 3".to_owned()));
    assert_eq!(stage.replace(), 3);
    assert_eq!(stage.running(), 3);
    Ok(())
}

#[test]
fn closing_the_window_drops_a_pending_request_and_refuses_later_ones() -> TestResult {
    let mut stage = Stage::open()?;
    stage.request();
    stage.close_window();
    assert_eq!(stage.running(), 1);
    assert_eq!(stage.shared.started.borrow().len(), 1);
    assert_eq!(*stage.shared.log.borrow(), ["quit"]);
    assert!(matches!(
        stage.replacer.request(9),
        Err(crate::ReplaceClosed(9))
    ));
    assert!(matches!(
        stage.handle().submit(batch(vec![])),
        Err(SubmitError::Closed(_))
    ));
    // The window's own closing is what refuses, not a session's replacement.
    let results = clipboard(&stage.handle(), "x");
    assert_eq!(
        results.try_recv(),
        Ok(Err(dekto_core::HostApiError::WindowClosed))
    );
    Ok(())
}

#[test]
fn closing_the_window_after_a_replacement_ends_the_running_session() -> TestResult {
    let mut stage = Stage::open()?;
    stage.replace();
    stage.handle().alert_blocking(alert())?;
    stage.park();
    stage.close_window();
    assert_eq!(*stage.shared.log.borrow(), ["end sheet", "quit"]);
    assert_eq!(
        stage
            .calls_of(2)
            .iter()
            .filter(|call| call.starts_with("alert"))
            .count(),
        1
    );
    assert_eq!(stage.calls_of(1), Vec::<String>::new());
    Ok(())
}

#[test]
fn a_quit_while_a_request_is_pending_wins() -> TestResult {
    let mut stage = Stage::open()?;
    stage.request();
    stage.replacer.quit();
    // Refused at once, before the main thread has served the quit.
    assert!(stage.replacer.request(8).is_err());
    stage.park();
    assert_eq!(stage.shared.started.borrow().len(), 1);
    assert_eq!(*stage.shared.log.borrow(), ["quit"]);
    assert!(stage.process.submissions.gone());
    assert!(stage.replacer.request(9).is_err());
    Ok(())
}

#[test]
fn a_quit_after_the_window_closed_wakes_nothing() -> TestResult {
    let mut stage = Stage::open()?;
    stage.close_window();
    assert_eq!(*stage.shared.log.borrow(), ["quit"]);
    // The runner's stream threads still quit when their streams end, which can be during
    // the shutdown's timed wait. A wake from another thread then can deadlock GPUI's test
    // scheduler, whose wait takes its two locks in the other order.
    stage.replacer.quit();
    assert!(!stage.cx.executor().tick(), "a task was woken");
    assert!(stage.replacer.request(9).is_err());
    assert!(!stage.cx.executor().tick(), "a task was woken");
    assert_eq!(*stage.shared.log.borrow(), ["quit"]);
    Ok(())
}

#[test]
fn the_running_session_s_handle_quits_and_a_replaced_one_s_does_not() -> TestResult {
    let mut stage = Stage::open()?;
    let first = stage.handle();
    stage.replace();
    first.quit();
    stage.park();
    assert!(stage.shared.log.borrow().is_empty());
    assert!(!stage.process.submissions.gone());
    stage.handle().quit();
    stage.park();
    assert_eq!(*stage.shared.log.borrow(), ["quit"]);
    assert!(stage.replacer.request(9).is_err());
    Ok(())
}

#[test]
fn a_surface_held_past_its_session_has_no_wake_subscription_or_callback() -> TestResult {
    let mut stage = Stage::open()?;
    let mut stepper = dekto_core::StepperProps {
        value_change: true,
        ..dekto_core::StepperProps::default()
    };
    *stepper.props.style = sized(20.0, 26.0);
    let bar = |label: &str| Op::MenuBar {
        root: id(0),
        menu: Some(Box::new(dekto_core::MenuBar {
            app_items: vec![],
            menus: vec![dekto_core::Menu::Custom {
                label: label.into(),
                items: vec![],
            }],
        })),
    };
    stage.advance(250);
    stage.commit(vec![
        Op::Create {
            id: id(70_000),
            kind: Kind::Stepper(Box::new(stepper)),
        },
        append(0, 70_000),
        bar("File"),
    ]);
    stage.commit(vec![bar("Later")]);
    stage.down((10.0, 5.0));
    stage.cx.simulate_resize(size(px(700.0), px(500.0)));
    let held = stage.surface();
    stage.cx.update(|_, cx| {
        let surface = held.read(cx);
        assert!(surface.stepper_timer.key.is_some());
        assert!(surface.core.read(cx).menu_timer.is_some());
        assert!(surface.environment.is_some());
    });
    let callbacks = stage.shared.started.borrow()[0].callbacks.clone();
    stage.replace();
    stage.show();
    let calls = stage.calls_of(1);
    assert!(callbacks.upgrade().is_none());
    stage.cx.update(|_, cx| {
        let surface = held.read(cx);
        assert!(surface.core.read(cx).failed);
        assert!(surface.stepper_timer.key.is_none());
        assert!(surface.date_timer.key.is_none());
        assert!(surface.modal_timer.key.is_none());
        assert!(surface.tooltip_timer.key.is_none());
        assert!(surface.indicator_timer.key.is_none());
        assert!(surface.caret_timer.key.is_none());
        assert!(surface.core.read(cx).menu_timer.is_none());
        assert!(surface.environment.is_none());
        assert!(surface.selection_colors.is_none());
        assert!(surface.core.read(cx).alerts.borrow().is_none());
    });
    // Its activation subscription would mark the old renderer inactive.
    stage.cx.deactivate_window();
    stage.park();
    stage.cx.update(|_, cx| {
        assert!(held.read(cx).renderer.shows_window_active());
    });
    stage.advance(10_000);
    assert_eq!(stage.calls_of(1), calls);
    assert_eq!(stage.menus(), ["Notes", "Edit", "Window"]);
    Ok(())
}

#[test]
fn a_closed_channel_alone_refuses_queued_host_requests_as_stopped() -> TestResult {
    let mut stage = Stage::open()?;
    let handle = stage.handle();
    let results = clipboard(&handle, "x");
    handle.close_submissions();
    stage.park();
    assert_eq!(
        results.try_recv(),
        Ok(Err(dekto_core::HostApiError::Stopped))
    );
    assert_eq!(
        clipboard(&handle, "y").try_recv(),
        Ok(Err(dekto_core::HostApiError::Stopped)),
        "a request refused at submission gets the same answer as a queued one"
    );
    assert!(!stage.process.submissions.gone());
    // The window is still there for another session.
    stage.replace();
    stage.handle().submit(first_batch())?;
    stage.park();
    assert!(stage.read_with(|surface, cx| *surface.tree(cx) == first_tree()));
    Ok(())
}

#[test]
fn the_exit_ends_the_running_session_after_a_quit_request() -> TestResult {
    let mut stage = Stage::open()?;
    stage.replace();
    let handle = stage.handle();
    stage.replacer.quit();
    stage.replacer.quit();
    stage.park();
    assert_eq!(*stage.shared.log.borrow(), ["quit"]);
    assert!(matches!(
        handle.submit(batch(vec![])),
        Err(SubmitError::Closed(_))
    ));
    assert!(matches!(
        stage.replacer.request(9),
        Err(crate::ReplaceClosed(9))
    ));
    assert!(matches!(stage.replace_now(), Err(RunError::WindowClosed)));
    Ok(())
}

#[test]
fn an_apply_error_is_the_run_result_until_the_session_is_replaced() -> TestResult {
    let mut stage = Stage::open()?;
    let reject = |stage: &mut Stage| stage.commit(vec![Op::Destroy { id: id(99_999) }]);
    let errors = |stage: &Stage, session| {
        stage
            .calls_of(session)
            .iter()
            .filter(|call| call.starts_with("error"))
            .count()
    };
    reject(&mut stage);
    assert_eq!(errors(&stage, 1), 1);
    assert!(matches!(&*stage.result.borrow(), Err(RunError::Apply(_))));
    stage.replace();
    assert!(stage.result.borrow().is_ok());
    reject(&mut stage);
    assert_eq!((errors(&stage, 1), errors(&stage, 2)), (1, 1));
    assert!(stage.result.borrow().is_ok());
    stage.replace();
    stage.handle().submit(first_batch())?;
    stage.park();
    assert!(stage.read_with(|surface, cx| *surface.tree(cx) == first_tree()));
    Ok(())
}

#[test]
fn a_quit_before_the_old_sheet_ended_ends_it_first() -> TestResult {
    let mut stage = Stage::open()?;
    stage.handle().alert_blocking(alert())?;
    stage.park();
    stage.replace_now()?;
    assert!(stage.shared.log.borrow().is_empty());
    // Before the task that ends the sheet has run.
    let exit = stage.process.exit.clone();
    stage.cx.cx.update(|cx| exit.quit(cx));
    stage.park();
    assert_eq!(*stage.shared.log.borrow(), ["end sheet", "quit"]);
    assert_eq!(stage.calls_of(1), Vec::<String>::new());
    Ok(())
}

#[test]
fn a_sheet_passes_through_a_second_replacement_and_ends_once() -> TestResult {
    let mut stage = Stage::open()?;
    stage.handle().alert_blocking(alert())?;
    stage.park();
    stage.replace_now()?;
    stage.replace_now()?;
    stage.park();
    assert_eq!(*stage.shared.log.borrow(), ["end sheet"]);
    assert_eq!(stage.running(), 3);
    Ok(())
}

#[test]
fn the_new_session_presents_its_own_alert_after_the_old_one() -> TestResult {
    let mut stage = Stage::open()?;
    stage.handle().alert_blocking(alert())?;
    stage.park();
    stage.replace();
    stage.handle().alert_blocking(alert())?;
    stage.park();
    let answers = stage.shared.answers.borrow().clone();
    assert_eq!(answers.len(), 2);
    assert!(answers[0].try_send(0).is_err());
    answers[1].try_send(0)?;
    stage.park();
    assert_eq!(stage.calls_of(1), Vec::<String>::new());
    assert_eq!(
        stage
            .calls_of(2)
            .iter()
            .filter(|call| call.starts_with("alert"))
            .count(),
        1
    );
    Ok(())
}

#[test]
fn a_composition_is_discarded_before_the_next_session_is_shown() -> TestResult {
    use gpui::EntityInputHandler;
    let mut stage = Stage::open()?;
    let input = focusable_input();
    stage.commit(input.clone());
    stage.cx.simulate_keystrokes("tab");
    stage.update(|surface, window, cx| {
        surface.replace_and_mark_text_in_range(None, "compose", Some(7..7), window, cx);
    });
    // The first commit is queued before any task of the replacement runs.
    stage.shared.on_ready.replace(Some(Box::new(move |handle| {
        assert!(handle.submit(batch(input)).is_ok());
    })));
    stage.replace_now()?;
    assert_eq!(stage.shared.discarded.get(), 0);
    assert!(stage.held().is_some());
    stage.park();
    assert_eq!(stage.shared.discarded.get(), 1);
    assert!(!stage.read(|surface| surface.session.composing()));
    stage.cx.simulate_keystrokes("tab");
    stage.update(|surface, window, cx| surface.replace_text_in_range(None, "new", window, cx));
    assert_eq!(
        stage.read_with(|surface, cx| surface
            .tree(cx)
            .edit_state(id(70_000))
            .map(|edit| edit.text().to_owned())),
        Some("new".to_owned())
    );
    Ok(())
}

#[test]
fn the_menu_budget_is_the_process_s_and_the_reset_is_charged_once() -> TestResult {
    use crate::app_menu::RebuildBudget;
    let defaults = crate::app_menu::action_count(&crate::app_menu::menus(""));
    let mut stage = Stage::open()?;
    let rebuilt = |stage: &mut Stage| {
        stage.read_with(|surface, cx| surface.core.read(cx).menu_budget.rebuilt)
    };
    let start = rebuilt(&mut stage);
    stage.replace();
    stage.show();
    assert_eq!(rebuilt(&mut stage), start, "no declared bar to reset");
    let bar = Op::MenuBar {
        root: id(0),
        menu: Some(Box::new(dekto_core::MenuBar {
            app_items: vec![],
            menus: vec![dekto_core::Menu::Custom {
                label: "File".into(),
                items: vec![],
            }],
        })),
    };
    stage.advance(250);
    stage.commit(vec![bar.clone()]);
    let declared = rebuilt(&mut stage);
    assert!(declared > start);
    stage.replace();
    stage.show();
    assert_eq!(rebuilt(&mut stage), declared + defaults);
    stage.update(|surface, _, cx| {
        surface.core.update(cx, |core, _| {
            core.menu_budget.rebuilt = RebuildBudget::CAP + 1;
        });
    });
    stage.replace();
    stage.show();
    stage.advance(250);
    stage.commit(vec![bar]);
    assert_eq!(stage.menus(), ["Notes", "Edit", "Window"]);
    assert_eq!(rebuilt(&mut stage), RebuildBudget::CAP + 1);
    assert_eq!(
        stage
            .calls_of(stage.running())
            .iter()
            .filter(|call| call.starts_with("diagnostic"))
            .count(),
        1
    );
    Ok(())
}

#[test]
fn commits_made_inside_ready_reach_the_new_session() -> TestResult {
    let mut stage = Stage::open()?;
    stage.shared.on_ready.replace(Some(Box::new(|handle| {
        assert!(handle.submit(first_batch()).is_ok());
    })));
    stage.replace();
    assert_eq!(stage.calls_of(2), ["applied 2"]);
    assert!(stage.read_with(|surface, cx| *surface.tree(cx) == first_tree()));
    Ok(())
}

#[test]
fn dropping_the_request_end_refuses_and_returns_payloads() {
    let (replacer, requests) = replacements();
    assert!(matches!(replacer.request("first"), Ok(None)));
    drop(requests);
    assert!(matches!(
        replacer.request("second"),
        Err(crate::ReplaceClosed("second"))
    ));
}

/// GPUI runs ready main-thread tasks in the order they became ready.
#[test]
fn a_replacement_racing_queued_work_settles_each_request_once_in_either_order() -> TestResult {
    for request_first in [false, true] {
        let mut stage = Stage::open()?;
        let old = stage.handle();
        if request_first {
            stage.request();
        }
        old.submit(first_batch())?;
        let copied = clipboard(&old, "raced");
        old.alert_blocking(alert())?;
        if !request_first {
            stage.request();
        }
        stage.park();
        assert_eq!(stage.running(), 2);
        stage.show();
        assert!(stage.read_with(|surface, cx| *surface.tree(cx) == rooted_tree()));
        assert_eq!(copied.try_recv()?.is_ok(), !request_first);
        assert!(copied.try_recv().is_err(), "one reply");
        let presented = usize::from(!request_first);
        assert_eq!(stage.shared.answers.borrow().len(), presented);
        assert_eq!(stage.shared.log.borrow().len(), presented);
        assert_eq!(stage.calls_of(1).len(), presented, "one applied revision");
    }
    Ok(())
}

#[test]
fn a_session_quit_racing_a_request_quits_unless_the_session_was_replaced_first() -> TestResult {
    for request_first in [false, true] {
        let mut stage = Stage::open()?;
        let old = stage.handle();
        if request_first {
            stage.request();
            old.quit();
        } else {
            old.quit();
            stage.request();
        }
        stage.park();
        assert_eq!(stage.shared.log.borrow().contains(&"quit"), !request_first);
        assert_eq!(stage.running(), if request_first { 2 } else { 1 });
        assert_eq!(stage.replacer.request(9).is_err(), !request_first);
    }
    Ok(())
}

#[test]
fn invalid_geometry_refuses_before_startup_and_closes_the_request_end() {
    let (replacer, requests) = replacements::<u32>();
    let session = Session {
        callbacks: Callbacks {
            event: Box::new(|_| unreachable!("startup must not run")),
            retired: Box::new(|_| unreachable!("startup must not run")),
            error: Box::new(|_| unreachable!("startup must not run")),
            diagnostic: Box::new(|_| unreachable!("startup must not run")),
            alert: Box::new(|_, _| unreachable!("startup must not run")),
            quit: crate::QuitQuestions::unheard(),
        },
        image_roots: None,
        files: dekto_core::files::SharedGrants::default(),
        fonts: crate::Fonts::default(),
        environment: None,
        environment_error: None,
        applied: None,
        ready: Box::new(|_, _, _| unreachable!("startup must not run")),
    };
    let result = run_sessions(
        Options {
            width: 0.0,
            ..Options::default()
        },
        session,
        ProcessHooks::default(),
        SessionSource {
            requests,
            next: Box::new(|_| unreachable!("startup must not run")),
            refused: Box::new(|_| unreachable!("startup must not run")),
        },
    );
    assert!(matches!(result, Err(RunError::Size)));
    assert!(matches!(replacer.request(1), Err(crate::ReplaceClosed(1))));
}
