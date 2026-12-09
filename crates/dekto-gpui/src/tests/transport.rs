use super::*;
use crate::session::Submissions;

#[::core::prelude::v1::test]
fn bounded_transport_preserves_cross_thread_order() -> TestResult {
    let (sender, receiver) = async_channel::bounded(64);
    let (quit, _) = async_channel::bounded(1);
    let handle = Handle::new(
        sender,
        quit,
        std::sync::Arc::new(std::sync::Mutex::new(crate::linking::Admission::new(
            id(0),
            dekto_core::HostApiPolicy::default(),
        ))),
    );
    let worker = std::thread::spawn(move || -> Result<(), SubmitError> {
        for version in 0..64 {
            handle.submit(Batch {
                version,
                ops: vec![],
            })?;
        }
        assert!(matches!(
            handle.submit(batch(vec![])),
            Err(SubmitError::Full(_))
        ));
        Ok(())
    });
    worker.join().map_err(|_| "worker panicked")??;
    for version in 0..64 {
        assert!(
            matches!(receiver.try_recv()?, crate::Command::Commit(batch) if batch.version == version)
        );
    }
    Ok(())
}

#[::core::prelude::v1::test]
fn a_stop_notice_from_the_main_thread_never_waits_for_queue_space() -> TestResult {
    let (sender, receiver) = async_channel::bounded(1);
    let (quit, _) = async_channel::bounded(1);
    let handle = Handle::new(
        sender,
        quit,
        std::sync::Arc::new(std::sync::Mutex::new(crate::linking::Admission::new(
            id(0),
            dekto_core::HostApiPolicy::default(),
        ))),
    );
    handle.try_show_stopped()?;
    assert!(matches!(
        handle.try_show_stopped(),
        Err(NoticeRefused::Full)
    ));
    assert!(matches!(receiver.try_recv()?, crate::Command::Stopped));
    assert!(
        receiver.try_recv().is_err(),
        "the refused notice was not queued"
    );
    handle.close_submissions();
    assert!(matches!(
        handle.try_show_stopped(),
        Err(NoticeRefused::Closed)
    ));
    Ok(())
}

#[gpui::test]
fn foreground_order_and_error_callback(cx: &mut TestAppContext) {
    let window = cx.add_active_window(|window, cx| surface(Rc::new(|_| {}), window, cx));
    let view = window.root(cx).expect("test window");
    let (sender, receiver) = async_channel::bounded(64);
    let (quit, _) = async_channel::bounded(1);
    let handle = Handle::new(
        sender,
        quit,
        std::sync::Arc::new(std::sync::Mutex::new(crate::linking::Admission::new(
            id(0),
            dekto_core::HostApiPolicy::default(),
        ))),
    );
    let failures = Rc::new(RefCell::new(Vec::new()));
    let reported = failures.clone();
    let revisions = Rc::new(RefCell::new(Vec::new()));
    let observed = revisions.clone();
    let reentrant = view.clone();
    let callback_context = cx.clone();
    cx.update(|cx| {
        let alerts = crate::prompt::Controller::install(
            cx,
            window,
            id(0),
            crate::prompt::native(),
            Rc::new(|_, _| unreachable!("no alert is submitted")),
        );
        support::receive_commands(
            cx,
            window,
            Submissions::of(receiver),
            alerts,
            Box::new(move |error| {
                // This read would panic if the receiver called back with an entity lease held.
                callback_context.read(|cx| assert!(reentrant.read(cx).core.read(cx).failed));
                reported.borrow_mut().push(error);
            }),
            Some(Box::new(move |revision| {
                observed.borrow_mut().push(revision);
            })),
        )
        .detach();
    });
    let mut visual = gpui::VisualTestContext::from_window(window.into(), cx);
    let frames = visual.update(|_, cx| view.read(cx).renderer.frames());
    let worker = std::thread::spawn(move || {
        let batches = [
            batch(vec![Op::Create {
                id: id(65536),
                kind: Kind::Raw("first".into()),
            }]),
            batch(vec![Op::Text {
                id: id(65536),
                text: "second".into(),
            }]),
            batch(vec![Op::Text {
                id: id(65536),
                text: "third".into(),
            }]),
            batch(vec![Op::Destroy { id: id(99999) }]),
            batch(vec![Op::Text {
                id: id(65536),
                text: "must not apply".into(),
            }]),
        ];
        for batch in batches {
            assert!(handle.submit(batch).is_ok());
        }
    });
    assert!(worker.join().is_ok());
    cx.run_until_parked();
    cx.read(|cx| {
        let surface = view.read(cx);
        assert_eq!(surface.tree(cx).revision(), 4);
        assert!(matches!(surface.tree(cx).get(id(65536)).map(NodeRef::kind), Some(NodeKind::Element(Kind::Raw(content))) if content == "third"));
    });
    assert_eq!(failures.borrow().len(), 1);
    assert_eq!(*revisions.borrow(), [2, 3, 4]);
    assert!(visual.update(|_, cx| view.read(cx).renderer.frames()) > frames);
}

#[gpui::test]
fn a_flood_of_commits_leaves_other_main_thread_work_its_turns(cx: &mut TestAppContext) {
    // Without a turn in between, the other work would run only after the whole flood.
    let flood = 64 * crate::session::QUEUED_COMMANDS as u64;
    let window = cx.add_active_window(|window, cx| surface(Rc::new(|_| {}), window, cx));
    let (sender, receiver) = async_channel::bounded(crate::session::QUEUED_COMMANDS);
    let (wake, woken) = async_channel::bounded::<()>(1);
    let commits = Rc::new(std::cell::Cell::new(0_u64));
    let counted = commits.clone();
    let refill = sender.clone();
    let ran_after = Rc::new(std::cell::Cell::new(None));
    let ran = ran_after.clone();
    let seen = commits.clone();
    cx.update(|cx| {
        let alerts = crate::prompt::Controller::install(
            cx,
            window,
            id(0),
            crate::prompt::native(),
            Rc::new(|_, _| unreachable!("no alert is submitted")),
        );
        cx.spawn(async move |_| {
            woken.recv().await.unwrap();
            ran.set(Some(seen.get()));
        })
        .detach();
        support::receive_commands(
            cx,
            window,
            Submissions::of(receiver),
            alerts,
            Box::new(|error| panic!("{error}")),
            Some(Box::new(move |_| {
                counted.set(counted.get() + 1);
                if counted.get() == 1 {
                    wake.try_send(()).unwrap();
                }
                // As JS in an endless commit loop does: the queue is never empty.
                if counted.get() < flood {
                    refill
                        .try_send(crate::Command::Commit(batch(vec![])))
                        .unwrap();
                }
            })),
        )
        .detach();
    });
    sender
        .try_send(crate::Command::Commit(batch(vec![])))
        .unwrap();
    cx.run_until_parked();
    assert_eq!(commits.get(), flood);
    let ran_after = ran_after.get().expect("the other work ran");
    assert!(
        ran_after < flood,
        "ran after {ran_after} of {flood} commits"
    );
}

#[::core::prelude::v1::test]
fn blocking_submission_wakes_on_space_and_close() -> TestResult {
    for close in [false, true] {
        let (sender, receiver) = async_channel::bounded(1);
        let (quit, _) = async_channel::bounded(1);
        let handle = Handle::new(
            sender,
            quit,
            std::sync::Arc::new(std::sync::Mutex::new(crate::linking::Admission::new(
                id(0),
                dekto_core::HostApiPolicy::default(),
            ))),
        );
        handle.submit(batch(vec![]))?;
        let (entered, waiting) = std::sync::mpsc::channel();
        let worker = std::thread::spawn(move || {
            assert!(entered.send(()).is_ok());
            handle.submit_blocking(batch(vec![]))
        });
        waiting.recv()?;
        if close {
            receiver.close();
        } else {
            receiver.recv_blocking()?;
        }
        let result = worker.join().map_err(|_| "sender panicked")?;
        assert_eq!(matches!(result, Err(SubmitError::Closed(_))), close);
        if !close {
            receiver.recv_blocking()?;
        }
    }
    Ok(())
}

#[::core::prelude::v1::test]
fn quit_before_receiver_starts_and_closed_submission() {
    let (sender, receiver) = async_channel::bounded(1);
    let (quit, quit_receiver) = async_channel::bounded(1);
    let handle = Handle::new(
        sender,
        quit,
        std::sync::Arc::new(std::sync::Mutex::new(crate::linking::Admission::new(
            id(0),
            dekto_core::HostApiPolicy::default(),
        ))),
    );
    handle.quit();
    handle.quit();
    assert_eq!(quit_receiver.try_recv(), Ok(()));
    assert!(quit_receiver.try_recv().is_err());
    receiver.close();
    assert!(matches!(
        handle.submit(batch(vec![])),
        Err(SubmitError::Closed(_))
    ));
    assert!(matches!(
        handle.submit_blocking(batch(vec![])),
        Err(SubmitError::Closed(_))
    ));
}

#[gpui::test]
fn window_close_releases_blocked_sender(cx: &mut TestAppContext) {
    let window = cx.add_active_window(|window, cx| surface(Rc::new(|_| {}), window, cx));
    let (sender, receiver) = async_channel::bounded(1);
    let (quit, _) = async_channel::bounded(1);
    let handle = Handle::new(
        sender,
        quit,
        std::sync::Arc::new(std::sync::Mutex::new(crate::linking::Admission::new(
            id(0),
            dekto_core::HostApiPolicy::default(),
        ))),
    );
    assert!(handle.submit(batch(vec![])).is_ok());
    cx.update(|cx| {
        crate::application::close_on_window_exit(
            cx,
            window.window_id(),
            Submissions::of(receiver),
            quits().0,
        );
    });
    let (entered, waiting) = std::sync::mpsc::channel();
    let worker = std::thread::spawn(move || {
        assert!(entered.send(()).is_ok());
        handle.submit_blocking(batch(vec![]))
    });
    assert!(waiting.recv().is_ok());
    assert!(
        window
            .update(cx, |_, window, _| window.remove_window())
            .is_ok()
    );
    cx.run_until_parked();
    assert!(matches!(worker.join(), Ok(Err(SubmitError::Closed(_)))));
}

#[gpui::test]
fn queued_quit_closes_transport_when_receiver_starts(cx: &mut TestAppContext) {
    let (sender, batches) = async_channel::bounded(64);
    let (quit, receiver) = async_channel::bounded(1);
    let handle = Handle::new(
        sender,
        quit,
        std::sync::Arc::new(std::sync::Mutex::new(crate::linking::Admission::new(
            id(0),
            dekto_core::HostApiPolicy::default(),
        ))),
    );
    handle.quit();
    cx.update(|cx| {
        crate::application::receive_quit(cx, receiver, Submissions::of(batches), quits().0)
            .detach();
    });
    cx.run_until_parked();
    assert!(matches!(
        handle.submit(batch(vec![])),
        Err(SubmitError::Closed(_))
    ));
}
