use super::*;

fn event() -> Result<Event, dekto_core::ValueError> {
    Ok(Event {
        node: dekto_core::NodeId::new(0)?,
        kind: dekto_core::EventKind::Press,
    })
}

#[test]
fn post_before_park_prevents_wait_and_only_idle_posts_wake()
-> Result<(), Box<dyn std::error::Error>> {
    let inbox = Inbox::new(3);
    let (sender, receiver) = mpsc::sync_channel(WAKE_CAPACITY);
    assert!(inbox.pop()?.is_none());
    inbox.post(event()?, &sender)?;
    assert!(!inbox.park()?);
    assert!(receiver.try_recv().is_err());
    assert!(inbox.pop()?.is_some());
    assert!(inbox.park()?);
    inbox.post(event()?, &sender)?;
    inbox.post(event()?, &sender)?;
    assert!(matches!(receiver.try_recv()?, Message::Wake));
    assert!(receiver.try_recv().is_err());
    Ok(())
}

fn text(node: u64, revision: u64) -> Result<Event, Box<dyn std::error::Error>> {
    let caret = dekto_core::TextSelection {
        anchor: dekto_core::editing::Utf16Offset(0),
        head: dekto_core::editing::Utf16Offset(0),
    };
    Ok(Event {
        node: dekto_core::NodeId::new(node)?,
        kind: dekto_core::EventKind::ChangeText(dekto_core::TextChange::new(
            format!("rev {revision}"),
            revision,
            caret,
            None,
        )?),
    })
}

#[test]
fn latest_posts_wake_an_idle_thread_like_ordered_posts() -> Result<(), Box<dyn std::error::Error>> {
    let inbox = Inbox::new(3);
    let (sender, receiver) = mpsc::sync_channel(WAKE_CAPACITY);
    // A pending latest value keeps JS from parking.
    inbox.post(text(1, 1)?, &sender)?;
    assert!(!inbox.park()?);
    assert!(receiver.try_recv().is_err());
    assert!(inbox.pop()?.is_some());
    // Parked: the first latest post wakes, and a replacement in place does not
    // send a second wake for the same idle period.
    assert!(inbox.park()?);
    inbox.post(text(1, 2)?, &sender)?;
    inbox.post(text(1, 3)?, &sender)?;
    assert!(matches!(receiver.try_recv()?, Message::Wake));
    assert!(receiver.try_recv().is_err());
    assert_eq!(inbox.pop()?, Some(text(1, 3)?));
    assert!(inbox.pop()?.is_none());
    Ok(())
}

#[test]
fn retire_neither_wakes_nor_leaves_values() -> Result<(), Box<dyn std::error::Error>> {
    let inbox = Inbox::new(3);
    let (sender, receiver) = mpsc::sync_channel(WAKE_CAPACITY);
    inbox.post(text(1, 1)?, &sender)?;
    inbox.retire(&[dekto_core::NodeId::new(1)?])?;
    assert!(receiver.try_recv().is_err());
    assert!(inbox.pop()?.is_none());
    assert!(inbox.park()?);
    Ok(())
}

#[test]
fn a_refused_post_leaves_the_wake_for_the_next_admitted_one()
-> Result<(), Box<dyn std::error::Error>> {
    // Capacity 0 refuses every ordered post even while the log is empty; latest
    // posts are not counted against it.
    let inbox = Inbox::new(0);
    let (sender, receiver) = mpsc::sync_channel(WAKE_CAPACITY);
    assert!(inbox.park()?);
    assert!(matches!(
        inbox.post(event()?, &sender),
        Err(Error::QueueFull { .. })
    ));
    assert!(receiver.try_recv().is_err());
    inbox.post(text(1, 1)?, &sender)?;
    assert!(matches!(receiver.try_recv()?, Message::Wake));
    Ok(())
}

#[test]
fn a_waiting_quit_question_keeps_js_from_parking_until_deliveries_close()
-> Result<(), Box<dyn std::error::Error>> {
    let first = dekto_core::QuitRequestId::FIRST;
    let inbox = Inbox::new(3);
    let requests = crate::QuitRequests(inbox.quits.clone());
    assert!(inbox.park()?);
    requests.ask(first);
    assert!(!inbox.park()?);
    assert!(inbox.quits.take(first));
    assert!(inbox.park()?);
    inbox.close_deliveries();
    requests.ask(first);
    // A question nobody will take leaves JS free to park, and counts as taken back.
    assert!(inbox.park()?);
    assert!(requests.withdraw(first));
    Ok(())
}

#[test]
fn a_waiting_refresh_keeps_js_from_parking() -> Result<(), Box<dyn std::error::Error>> {
    let inbox = Inbox::new(3);
    let (sender, _receiver) = mpsc::sync_channel(WAKE_CAPACITY);
    inbox.refreshes.open(&sender);
    assert!(inbox.park()?);
    crate::Refreshes(inbox.refreshes.clone()).post(crate::Refresh {
        number: 1,
        name: "refresh.js".into(),
        source: String::new(),
    })?;
    assert!(!inbox.park()?);
    assert!(inbox.refreshes.take().is_some());
    assert!(inbox.park()?);
    Ok(())
}

#[test]
#[cfg(debug_assertions)]
#[should_panic(expected = "latest-value backstop reached")]
fn reaching_a_tail_backstop_asserts_in_debug_builds() {
    let inbox = Inbox::with_budgets(
        3,
        crate::log::Budgets {
            sealed_bytes: 1024,
            tail_keys: 1,
            tail_bytes: 1024,
        },
    );
    let (sender, _receiver) = mpsc::sync_channel(WAKE_CAPACITY);
    let posted = text(1, 1)
        .and_then(|first| Ok(inbox.post(first, &sender)?))
        .and_then(|()| text(2, 1))
        .map(|second| inbox.post(second, &sender));
    // Reached only if the assertion did not fire.
    assert!(posted.is_err(), "{posted:?}");
}

#[test]
fn every_post_and_retire_is_stopped_after_a_latch() -> Result<(), Box<dyn std::error::Error>> {
    let (sender, receiver) = mpsc::channel();
    let (resume, blocked) = mpsc::channel::<()>();
    let blocked = Mutex::new(blocked);
    let options = Options {
        source: "console.log('blocked')".into(),
        name: "stopped.js".into(),
        startup: dekto_core::Startup {
            version: dekto_core::PROTOCOL_VERSION,
            roots: vec![dekto_core::NodeId::new(0)?],
            environment: dekto_core::EnvironmentSnapshot {
                root: dekto_core::NodeId::new(0)?,
                revision: 0,
                color_scheme: None,
                titlebar: dekto_core::Titlebar::default(),
                locale: std::sync::Arc::new(dekto_core::Locale::en_us()),
                window: dekto_core::WindowDimensions {
                    width: 640.0,
                    height: 480.0,
                    scale: 1.0,
                    font_scale: 1.0,
                },
            },
            fonts: dekto_core::FontFamilies::default(),
        },
        limits: crate::Limits::default(),
        updates: crate::UpdateFeed::default(),
        modules: crate::NativeModules::default(),
        http: crate::NativeHttp::default(),
        sockets: crate::NativeSockets::default(),
        files: crate::NativeFiles::default(),
        storage: crate::Options::memory_storage(),
        refresh: false,
        random: crate::web::random::system,
    };
    let handle = spawn(options, move |output| {
        let pause = matches!(&output, Output::Console { text, .. } if text == "blocked");
        let _ = sender.send(output);
        if pause {
            let _ = blocked.lock().map(|receiver| receiver.recv());
        }
    })?;
    // The JS thread is now held inside the sink, so nothing pops behind our back.
    assert!(matches!(receiver.recv()?, Output::Console { .. }));
    handle.event(text(1, 1)?)?;
    handle.apply_error(ApplyError::Batch {
        reason: dekto_core::Reason::Revision,
    })?;
    assert!(matches!(handle.event(text(1, 2)?), Err(Error::Stopped)));
    assert!(matches!(handle.event(text(2, 1)?), Err(Error::Stopped)));
    assert!(matches!(handle.event(event()?), Err(Error::Stopped)));
    assert!(matches!(
        handle.retire(&[dekto_core::NodeId::new(1)?]),
        Err(Error::Stopped)
    ));
    handle.shutdown();
    assert!(matches!(handle.event(text(3, 1)?), Err(Error::Stopped)));
    assert!(matches!(handle.retire(&[]), Err(Error::Stopped)));
    // Only the value posted before both latches was inserted.
    assert_eq!(handle.shared.inbox.pop()?, Some(text(1, 1)?));
    assert!(handle.shared.inbox.pop()?.is_none());
    resume.send(())?;
    handle.join()?;
    Ok(())
}

#[test]
fn poisoned_log_returns_typed_errors() -> Result<(), Box<dyn std::error::Error>> {
    let inbox = Inbox::new(1);
    let poisoned = std::panic::catch_unwind(|| -> Result<(), Error> {
        let _guard = inbox.log.lock().map_err(|_| Error::Thread)?;
        // Deliberately unwind while locked to test the poison error path.
        panic!("test poison");
    });
    assert!(poisoned.is_err());
    let (sender, _) = mpsc::sync_channel(4);
    assert!(matches!(inbox.post(event()?, &sender), Err(Error::Thread)));
    assert!(matches!(inbox.pop(), Err(Error::Thread)));
    assert!(matches!(inbox.park(), Err(Error::Thread)));
    assert!(matches!(inbox.retire(&[]), Err(Error::Thread)));
    assert!(matches!(
        inbox.post(text(1, 1)?, &sender),
        Err(Error::Thread)
    ));
    Ok(())
}

#[test]
fn a_poisoned_reply_slot_fails_each_operation_on_that_lock_with_thread_but_clear() {
    let slot = ClipboardSlot::default();
    let id = dekto_core::ClipboardRequestId::FIRST;
    slot.reserve(id, false).unwrap();
    let poisoned = std::panic::catch_unwind(|| {
        let _guard = slot.pending.lock();
        // Deliberately unwind while locked to test the poison error path.
        panic!("test poison");
    });
    assert!(poisoned.is_err());
    let written = Ok(dekto_core::ClipboardResult::Written);
    assert!(matches!(slot.complete(id, written), Err(Error::Thread)));
    assert!(matches!(slot.ready(), Err(Error::Thread)));
    assert!(matches!(slot.take(), Err(Error::Thread)));
    assert!(matches!(slot.reserve(id, false), Err(Error::Thread)));
    // Closing skips the poisoned slot instead of failing.
    slot.clear();
}

#[test]
fn a_file_completion_keeps_js_awake_until_deliveries_close()
-> Result<(), Box<dyn std::error::Error>> {
    use crate::files::{CallId, FileReply};
    use dekto_core::files::{FileOperation, FileResult};

    let inbox = Inbox::new(1);
    let reply = |id| FileReply::new(inbox.files.clone(), id, &FileOperation::ReadText);
    reply(CallId::FIRST).complete(Ok(FileResult::Text("a".into())))?;
    // A completion waiting for JS keeps it from parking.
    assert!(!inbox.park()?);
    assert!(inbox.files.take().is_some());
    inbox.close_deliveries();
    let later = CallId::FIRST.next().ok_or("no second call")?;
    reply(later).complete(Ok(FileResult::Text("b".into())))?;
    // Once deliveries close, a completion is dropped and leaves JS free to park.
    assert!(inbox.files.take().is_none());
    assert!(inbox.park()?);
    Ok(())
}

#[test]
fn a_socket_event_keeps_js_awake_until_deliveries_close() -> Result<(), Box<dyn std::error::Error>>
{
    use crate::socket::{SocketEvents, SocketToken};

    let inbox = Inbox::new(1);
    let socket = |token| {
        inbox.sockets.admit(token);
        SocketEvents::new(inbox.sockets.clone(), token)
    };
    let mut first = socket(SocketToken::FIRST);
    first.open(None);
    // An event waiting for JS keeps it from parking.
    assert!(!inbox.park()?);
    assert!(inbox.sockets.take().is_some());
    first.disarm();
    inbox.close_deliveries();
    let second = SocketToken::FIRST.next().ok_or("no second socket")?;
    // Dropped, it would say that it crashed.
    drop(socket(second));
    // Once deliveries close, an event is dropped and leaves JS free to park.
    assert!(inbox.sockets.take().is_none());
    assert!(inbox.park()?);
    Ok(())
}
