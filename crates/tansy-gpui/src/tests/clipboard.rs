use super::*;
use crate::session::Submissions;
use std::sync::{
    Arc,
    atomic::{AtomicBool, AtomicU64, Ordering},
    mpsc,
};
use tansy_core::{
    ClipboardCommand, ClipboardOperation, ClipboardRequest, ClipboardRequestId, ClipboardResult,
    HostApiError,
};

fn command() -> ClipboardCommand {
    ClipboardCommand {
        id: ClipboardRequestId::FIRST,
        request: ClipboardRequest {
            root: id(0),
            operation: ClipboardOperation::SetString {
                text: "explicit\0😀".into(),
            },
        },
    }
}

#[gpui::test]
fn fifo_write_with_sheet_emits_no_revision_or_event(cx: &mut TestAppContext) {
    let events = Rc::new(RefCell::new(Vec::new()));
    let captured = events.clone();
    let window = cx.add_active_window(move |window, cx| {
        surface(
            Rc::new(move |event| captured.borrow_mut().push(event)),
            window,
            cx,
        )
    });
    let view = window.root(cx).unwrap();
    let (commands, receiver) = async_channel::bounded(4);
    let (quit, _) = async_channel::bounded(1);
    let handle = Handle::new(
        commands,
        quit,
        std::sync::Arc::new(std::sync::Mutex::new(crate::linking::Admission::new(
            id(0),
            tansy_core::HostApiPolicy::default(),
        ))),
    );
    let revisions = Rc::new(RefCell::new(Vec::new()));
    let observed = revisions.clone();
    let last_applied = Arc::new(AtomicU64::new(0));
    let applied_revision = last_applied.clone();
    cx.update(|cx| {
        let alerts = crate::prompt::Controller::install(
            cx,
            window,
            id(0),
            Rc::new(|_, _, _| crate::prompt::Presented {
                answer: Box::pin(std::future::pending()),
                end_sheet: None,
            }),
            Rc::new(|_, _| unreachable!("sheet remains open")),
        );
        crate::application::receive_commands_observed(
            cx,
            window,
            Submissions::of(receiver),
            alerts,
            Box::new(|error| unreachable!("valid commit: {error}")),
            Some(Box::new(move |revision| {
                observed.borrow_mut().push(revision);
                applied_revision.store(revision, Ordering::Release);
            })),
        )
        .detach();
    });
    handle
        .submit(batch(vec![Op::Create {
            id: id(65536),
            kind: Kind::Raw("first".into()),
        }]))
        .unwrap();
    handle
        .alert_blocking(tansy_core::AlertRequest {
            id: tansy_core::AlertRequestId::FIRST,
            root: id(0),
            title: "sheet".into(),
            message: None,
            buttons: vec![tansy_core::AlertButton {
                text: "OK".into(),
                style: tansy_core::AlertButtonStyle::Default,
            }],
            level: tansy_core::AlertLevel::Info,
        })
        .unwrap();
    let (send, results) = mpsc::channel();
    handle.clipboard(command(), Arc::default(), move |result| {
        send.send((result, last_applied.load(Ordering::Acquire)))
            .unwrap();
    });
    cx.run_until_parked();
    assert_eq!(results.try_recv(), Ok((Ok(ClipboardResult::Written), 2)));
    cx.read(|cx| {
        let surface = view.read(cx);
        assert!(surface.alert_open.get());
        assert_eq!(surface.tree.revision(), 2);
        assert_eq!(cx.read_from_clipboard().unwrap().entries().len(), 1);
        assert_eq!(
            cx.read_from_clipboard().unwrap().text(),
            Some("explicit\0😀".into())
        );
    });
    assert_eq!(*revisions.borrow(), [2]);
    assert!(events.borrow().is_empty());
}

#[gpui::test]
fn queued_write_after_close_or_fatal_never_calls_platform(cx: &mut TestAppContext) {
    for close_window in [true, false] {
        let window = cx.add_active_window(|window, cx| surface(Rc::new(|_| {}), window, cx));
        let (commands, receiver) = async_channel::bounded(2);
        let (quit, _) = async_channel::bounded(1);
        let handle = Handle::new(
            commands,
            quit,
            std::sync::Arc::new(std::sync::Mutex::new(crate::linking::Admission::new(
                id(0),
                tansy_core::HostApiPolicy::default(),
            ))),
        );
        let stopped = Arc::new(AtomicBool::new(false));
        cx.update(|cx| {
            cx.write_to_clipboard(gpui::ClipboardItem::new_string("before".into()));
            let alerts = crate::prompt::Controller::install(
                cx,
                window,
                id(0),
                crate::prompt::native(),
                Rc::new(|_, _| unreachable!("no alert")),
            );
            crate::application::receive_commands_observed(
                cx,
                window,
                Submissions::of(receiver),
                alerts,
                Box::new(|_| unreachable!("no commit")),
                None,
            )
            .detach();
        });
        let (send, results) = mpsc::channel();
        handle.clipboard(command(), stopped.clone(), move |result| {
            send.send(result).unwrap();
        });
        if close_window {
            window
                .update(cx, |_, window, _| window.remove_window())
                .unwrap();
        } else {
            stopped.store(true, Ordering::Release);
        }
        cx.run_until_parked();
        assert_eq!(
            results.try_recv(),
            Ok(Err(if close_window {
                HostApiError::WindowClosed
            } else {
                HostApiError::Stopped
            }))
        );
        cx.read(|cx| {
            assert_eq!(
                cx.read_from_clipboard().unwrap().text(),
                Some("before".into())
            );
        });
    }
}

#[::core::prelude::v1::test]
fn full_queue_completes_without_blocking_and_closed_queue_rejects() {
    let (commands, receiver) = async_channel::bounded(1);
    let (quit, _) = async_channel::bounded(1);
    let handle = Handle::new(
        commands,
        quit,
        std::sync::Arc::new(std::sync::Mutex::new(crate::linking::Admission::new(
            id(0),
            tansy_core::HostApiPolicy::default(),
        ))),
    );
    handle.submit(batch(vec![])).unwrap();
    for closed in [false, true] {
        if closed {
            handle.window_gone.store(true, Ordering::Release);
            receiver.close();
        }
        let (send, results) = mpsc::channel();
        handle.clipboard(command(), Arc::default(), move |result| {
            send.send(result).unwrap();
        });
        assert_eq!(
            results.try_recv(),
            Ok(Err(if closed {
                HostApiError::WindowClosed
            } else {
                HostApiError::Submission
            }))
        );
    }
}
