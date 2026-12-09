use super::*;
use dekto_core::{ColorScheme, EnvironmentError, EnvironmentSnapshot, EventKind, NodeId, Reason};

fn snapshot(revision: u64) -> EnvironmentSnapshot {
    let mut snapshot = sample_environment();
    snapshot.revision = revision;
    snapshot.color_scheme = Some(ColorScheme::Dark);
    snapshot.window.width = 800.0;
    snapshot
}

#[test]
fn slot_is_bounded_validated_monotonic_and_cleared() -> TestResult {
    let inbox = transport::Inbox::new(1024);
    inbox.environment.initialize(&sample_environment())?;
    let (sender, receiver) = mpsc::sync_channel(4);
    for revision in 1..=1000 {
        assert!(inbox.environment.post(snapshot(revision))?);
        inbox.post(
            Event {
                node: NodeId::new(revision)?,
                kind: EventKind::Press,
            },
            &sender,
        )?;
    }
    assert!(!inbox.park()?);
    assert_eq!(inbox.environment.take()?, Some(snapshot(1000)));
    assert!(inbox.environment.take()?.is_none());
    for revision in [0, 999, 1000] {
        assert!(!inbox.environment.post(snapshot(revision))?);
    }
    let mut invalid = snapshot(1001);
    invalid.root = NodeId::new(dekto_core::FIRST_NODE_ID)?;
    assert!(matches!(
        inbox.environment.post(invalid),
        Err(Error::Environment(EnvironmentError::Root))
    ));
    let mut invalid = snapshot(1001);
    invalid.window.width = f64::NAN;
    assert!(matches!(
        inbox.environment.post(invalid),
        Err(Error::Environment(EnvironmentError::Window))
    ));
    let mut invalid = snapshot(1001);
    invalid.revision = dekto_core::MAX_ID + 1;
    assert!(matches!(
        inbox.environment.post(invalid),
        Err(Error::Environment(EnvironmentError::Revision))
    ));
    for revision in 1..=1000 {
        assert_eq!(inbox.pop()?.map(|event| event.node.get()), Some(revision));
    }
    assert!(inbox.pop()?.is_none());
    assert!(receiver.try_recv().is_err());
    inbox.environment.post(snapshot(1001))?;
    inbox.environment.close();
    assert!(inbox.environment.take()?.is_none());
    assert!(matches!(
        inbox.environment.post(snapshot(1002)),
        Err(Error::Stopped)
    ));
    Ok(())
}

#[test]
fn blocked_js_coalesces_samples_and_preserves_ordered_events() -> TestResult {
    let (sender, receiver) = mpsc::channel();
    let (resume, blocked) = mpsc::channel();
    let blocked = Mutex::new(blocked);
    let handle = spawn(
        options(
            r"
        __dekto.listenEnvironment(sample => console.log('environment', sample.revision));
        __dekto.listen({ event(event) { console.log('event', event.node); }, fatal() {} });
        console.log('blocked');
    ",
        ),
        move |output| {
            let pause = matches!(&output, Output::Console {text,..} if text == "blocked");
            let _ = sender.send(output);
            if pause {
                let _ = blocked.lock().map(|receiver| receiver.recv());
            }
        },
    )?;
    let first = receiver.recv()?;
    for revision in 1..=1000 {
        handle.environment(snapshot(revision))?;
        handle.event(Event {
            node: NodeId::new(revision)?,
            kind: EventKind::Press,
        })?;
    }
    handle.environment(snapshot(1))?;
    resume.send(())?;
    let mut outputs = vec![first];
    loop {
        let output = receiver.recv()?;
        let last = matches!(&output, Output::Console {text,..} if text == "event 1000");
        outputs.push(output);
        if last {
            break;
        }
    }
    handle.shutdown();
    handle.join()?;
    outputs.extend(receiver.try_iter());
    assert_eq!(
        console_text(&outputs)
            .iter()
            .filter(|text| text.starts_with("environment"))
            .copied()
            .collect::<Vec<_>>(),
        ["environment 1000"]
    );
    let expected: Vec<_> = (1..=1000)
        .map(|identity| format!("event {identity}"))
        .collect();
    assert_eq!(
        console_text(&outputs)
            .into_iter()
            .filter(|text| text.starts_with("event"))
            .collect::<Vec<_>>(),
        expected
    );
    Ok(())
}

/// Posts precisely in the empty-to-wait interval, without wall-clock synchronization.
struct EnvironmentClock {
    inbox: Arc<transport::Inbox>,
    sender: SyncSender<Message>,
    shutdown: Arc<AtomicBool>,
    posted: Cell<bool>,
}

impl Clock for EnvironmentClock {
    fn now(&self) -> f64 {
        0.0
    }

    fn wait(&self, receiver: &Receiver<Message>, _: Option<Duration>) -> Option<Message> {
        if !self.posted.replace(true) {
            assert!(self.inbox.environment.post(snapshot(2)).is_ok());
            assert!(self.sender.try_send(Message::Wake).is_ok());
            return receiver.try_recv().ok();
        }
        self.shutdown.store(true, Ordering::Release);
        None
    }
}

#[test]
fn idle_delivery_updates_cache_without_listener_and_replacement_is_single() -> TestResult {
    let options = options(
        r"
        const initial = __dekto.getEnvironment();
        console.log('initial', initial === __dekto.startup.environment, Object.isFrozen(initial), Object.isFrozen(initial.window));
        for (const listener of [null, {}, 1]) {
            try { __dekto.listenEnvironment(listener); } catch (error) { console.log(error instanceof TypeError); }
        }
        __dekto.listen({event() {
            const current = __dekto.getEnvironment();
            console.log('cache', current.revision, current.color_scheme, Object.isFrozen(current));
            __dekto.listenEnvironment(() => console.log('obsolete'));
            __dekto.listenEnvironment(sample => console.log('replacement', sample.revision));
        }, fatal() {}});
    ",
    );
    let (sender, receiver) = mpsc::sync_channel(4);
    let inbox = Arc::new(transport::Inbox::new(4));
    inbox.environment.initialize(&options.startup.environment)?;
    // The first environment turn has no listener; its following event reads the cache.
    inbox.environment.post(snapshot(1))?;
    inbox.post(
        Event {
            node: NodeId::new(1)?,
            kind: EventKind::Press,
        },
        &sender,
    )?;
    let shutdown = Arc::new(AtomicBool::new(false));
    let clock: Rc<dyn Clock> = Rc::new(EnvironmentClock {
        inbox: inbox.clone(),
        sender,
        shutdown: shutdown.clone(),
        posted: Cell::new(false),
    });
    let outputs = Rc::new(RefCell::new(Vec::new()));
    let collected = outputs.clone();
    let sink: Rc<dyn Fn(Output)> = Rc::new(move |output| collected.borrow_mut().push(output));
    run(
        options,
        &receiver,
        &shutdown,
        &sink,
        &clock,
        &mpsc::sync_channel(1).1,
        &inbox,
    )?;
    assert_eq!(
        console_text(&outputs.borrow()),
        [
            "initial true true true",
            "true",
            "true",
            "true",
            "cache 1 dark true",
            "replacement 2"
        ]
    );
    Ok(())
}

#[test]
fn environment_wakes_parked_runtime() -> TestResult {
    let (sender, receiver) = mpsc::channel();
    let handle = spawn(
        options("__dekto.listenEnvironment(sample => console.log(sample.revision));"),
        move |output| {
            let _ = sender.send(output);
        },
    )?;
    while !matches!(receiver.recv()?, Output::Ready) {}
    // A heap answer is emitted only after the runtime has armed its idle wait.
    handle.collected_heap()?.recv()?;
    handle.environment(snapshot(1))?;
    let delivered = receiver.recv()?;
    handle.shutdown();
    handle.join()?;
    assert!(matches!(delivered, Output::Console {text,..} if text == "1"));
    Ok(())
}

#[test]
fn native_sources_rotate_with_timers_and_microtask_drains() -> TestResult {
    let options = options(
        r"
        __dekto.acknowledge({version:__dekto.startup.version});
        let alerts = 0, events = 0;
        function alert() {
            __dekto.alert({root:0,title:'a',buttons:[{text:'OK'}],level:'info'}).then(() => {
                console.log('alert');
                if (++alerts < 8) alert();
            });
        }
        alert();
        __dekto.listenEnvironment(sample => {
            console.log('environment', sample.revision);
            queueMicrotask(() => console.log('micro', __dekto.getEnvironment().revision));
        });
        __dekto.listen({event() { console.log('event', ++events); }, fatal() {}});
        let timers=0, immediates=0;
        function timer() { console.log('timer'); if (++timers < 20) setTimeout(timer,0); }
        function immediate() { console.log('immediate'); if (++immediates < 20) setImmediate(immediate); }
        setTimeout(timer,0); setImmediate(immediate);
    ",
    );
    let (sender, receiver) = mpsc::sync_channel(4);
    let inbox = Arc::new(transport::Inbox::new(20));
    inbox.environment.initialize(&options.startup.environment)?;
    inbox.environment.post(snapshot(1))?;
    for identity in 0..8 {
        inbox.post(
            Event {
                node: NodeId::new(identity)?,
                kind: EventKind::Press,
            },
            &sender,
        )?;
    }
    let shutdown = Arc::new(AtomicBool::new(false));
    let clock: Rc<dyn Clock> = Rc::new(ManualClock {
        inbox: inbox.clone(),
        sender,
        steps: RefCell::default(),
        wakes: Cell::new(0),
        milliseconds: Cell::new(0.0),
        shutdown: shutdown.clone(),
    });
    let outputs = Rc::new(RefCell::new(Vec::new()));
    let collected = outputs.clone();
    let producer = inbox.clone();
    let revision = Cell::new(1);
    let sink: Rc<dyn Fn(Output)> = Rc::new(move |output| {
        if let Output::AlertRequest(request) = &output {
            assert!(
                producer
                    .alerts
                    .complete(request.id, Ok(dekto_core::AlertResult::Button { index: 0 }))
                    .is_ok()
            );
        }
        if matches!(&output, Output::Console {text,..} if text.starts_with("environment "))
            && revision.get() < 8
        {
            revision.set(revision.get() + 1);
            assert!(producer.environment.post(snapshot(revision.get())).is_ok());
        }
        collected.borrow_mut().push(output);
    });
    run(
        options,
        &receiver,
        &shutdown,
        &sink,
        &clock,
        &mpsc::sync_channel(1).1,
        &inbox,
    )?;
    assert_fair_outputs(&outputs.borrow());
    Ok(())
}

fn assert_fair_outputs(outputs: &[Output]) {
    let logs = console_text(outputs);
    let native: Vec<_> = logs
        .iter()
        .copied()
        .filter(|text| {
            text.starts_with("alert")
                || text.starts_with("environment")
                || text.starts_with("event")
        })
        .collect();
    let expected: Vec<_> = (1..=8)
        .flat_map(|number| {
            [
                "alert".to_owned(),
                format!("environment {number}"),
                format!("event {number}"),
            ]
        })
        .collect();
    assert_eq!(native, expected);
    for (index, text) in logs.iter().enumerate() {
        if let Some(revision) = text.strip_prefix("environment ") {
            assert_eq!(
                logs.get(index + 1).copied(),
                Some(format!("micro {revision}").as_str())
            );
        }
    }
    assert_eq!(logs.iter().filter(|text| **text == "timer").count(), 20);
    assert_eq!(logs.iter().filter(|text| **text == "immediate").count(), 20);
    assert!(
        logs.iter().position(|text| *text == "timer")
            < logs.iter().position(|text| *text == "event 1")
    );
}

#[test]
fn native_environment_is_own_frozen_data_despite_prototype_poisoning() -> TestResult {
    for throws in [false, true] {
        let source = format!(
            r"
            const own = Object.getOwnPropertyDescriptor, frozen = Object.isFrozen;
            let setterCalls = 0;
            for (const key of ['root','revision','color_scheme','window','width','height','scale','font_scale']) {{
                Object.defineProperty(Object.prototype, key, {{configurable:true, set() {{setterCalls++; {} }} }});
            }}
            Object.freeze = () => {{throw Error('replaced freeze')}};
            Object.defineProperty = () => {{throw Error('replaced define')}};
            __dekto.listenEnvironment(sample => {{
                const descriptor = own(sample, 'revision');
                console.log('sample', sample.root, sample.revision, sample.color_scheme, sample.window.width,
                    frozen(sample), frozen(sample.window), descriptor.enumerable, descriptor.writable, setterCalls);
            }});
        ",
            if throws { "throw Error('setter')" } else { "" }
        );
        let options = options(&source);
        let inbox = Arc::new(transport::Inbox::new(4));
        inbox.environment.initialize(&options.startup.environment)?;
        inbox.environment.post(snapshot(1))?;
        let (sender, receiver) = mpsc::sync_channel(4);
        let shutdown = Arc::new(AtomicBool::new(false));
        let clock: Rc<dyn Clock> = Rc::new(ManualClock {
            inbox: inbox.clone(),
            sender,
            steps: RefCell::default(),
            wakes: Cell::new(0),
            milliseconds: Cell::new(0.0),
            shutdown: shutdown.clone(),
        });
        let outputs = Rc::new(RefCell::new(Vec::new()));
        let collected = outputs.clone();
        let sink: Rc<dyn Fn(Output)> = Rc::new(move |output| collected.borrow_mut().push(output));
        run(
            options,
            &receiver,
            &shutdown,
            &sink,
            &clock,
            &mpsc::sync_channel(1).1,
            &inbox,
        )?;
        assert_eq!(
            console_text(&outputs.borrow()),
            ["sample 0 1 dark 800 true true true false 0"]
        );
    }
    Ok(())
}

#[test]
fn fatal_discards_environment_before_user_code() -> TestResult {
    let (sender, receiver) = mpsc::channel();
    let (resume, blocked) = mpsc::channel();
    let blocked = Mutex::new(blocked);
    let handle = spawn(
        options(
            r"
        __dekto.listenEnvironment(() => console.log('BAD environment'));
        __dekto.listen({event() {}, fatal() { console.log('fatal', __dekto.getEnvironment().revision); }});
        console.log('blocked');
    ",
        ),
        move |output| {
            let pause = matches!(&output, Output::Console {text,..} if text == "blocked");
            let _ = sender.send(output);
            if pause {
                let _ = blocked.lock().map(|receiver| receiver.recv());
            }
        },
    )?;
    receiver.recv()?;
    handle.environment(snapshot(1))?;
    handle.apply_error(ApplyError::Batch {
        reason: Reason::Revision,
    })?;
    let rejected = handle.environment(snapshot(2));
    resume.send(())?;
    handle.join()?;
    let outputs: Vec<_> = receiver.try_iter().collect();
    assert!(matches!(rejected, Err(Error::Stopped)));
    assert_eq!(console_text(&outputs), ["fatal 0"]);
    Ok(())
}

#[test]
fn facades_and_window_hook_work_in_the_real_engine() -> TestResult {
    let source = bundle_app(
        br"
        import React from 'react';
        import {Appearance, Dimensions, useWindowDimensions, Text, render} from './src/index';
        console.log('startup', Appearance.getColorScheme(), Dimensions.get('window').width);
        function App() {
            const size = useWindowDimensions();
            console.log('render', size.width, size.scale);
            return React.createElement(Text, null, String(size.width));
        }
        render(React.createElement(App));
    ",
    )?;
    let mut options = options(&source);
    options.startup.environment.color_scheme = Some(ColorScheme::Dark);
    let (sender, receiver) = mpsc::channel();
    let handle = spawn(options, move |output| {
        let _ = sender.send(output);
    })?;
    handle.collected_heap()?.recv()?;
    handle.environment(snapshot(1))?;
    handle.collected_heap()?.recv()?;
    handle.shutdown();
    handle.join()?;
    let outputs: Vec<_> = receiver.try_iter().collect();
    let logs = console_text(&outputs);
    assert!(logs.contains(&"startup dark 640"), "{outputs:?}");
    assert!(logs.contains(&"render 640 1"), "{outputs:?}");
    assert!(logs.contains(&"render 800 1"), "{outputs:?}");
    assert!(
        !outputs
            .iter()
            .any(|output| matches!(output, Output::Exception { .. })),
        "{outputs:?}"
    );
    Ok(())
}

#[test]
fn ready_reply_survives_environment_turn_after_its_wake_was_consumed() -> TestResult {
    let options = options(
        r"
        __dekto.acknowledge({version:__dekto.startup.version});
        let count=0;
        function alert() {
            __dekto.alert({root:0,title:'a',buttons:[{text:'OK'}],level:'info'}).then(() => {
                console.log('alert', ++count);
                if (count < 2) alert();
            });
        }
        alert();
        __dekto.listenEnvironment(sample => console.log('environment', sample.revision));
    ",
    );
    let (sender, receiver) = mpsc::sync_channel(4);
    let inbox = Arc::new(transport::Inbox::new(4));
    inbox.environment.initialize(&options.startup.environment)?;
    inbox.environment.post(snapshot(1))?;
    let shutdown = Arc::new(AtomicBool::new(false));
    let clock: Rc<dyn Clock> = Rc::new(ManualClock {
        inbox: inbox.clone(),
        sender: sender.clone(),
        steps: RefCell::default(),
        wakes: Cell::new(0),
        milliseconds: Cell::new(0.0),
        shutdown: shutdown.clone(),
    });
    let outputs = Rc::new(RefCell::new(Vec::new()));
    let collected = outputs.clone();
    let producer = inbox.clone();
    let sink: Rc<dyn Fn(Output)> = Rc::new(move |output| {
        if let Output::AlertRequest(request) = &output {
            assert!(
                producer
                    .alerts
                    .complete(request.id, Ok(dekto_core::AlertResult::Button { index: 0 }))
                    .is_ok()
            );
            let _ = sender.try_send(Message::Wake);
        }
        collected.borrow_mut().push(output);
    });
    run(
        options,
        &receiver,
        &shutdown,
        &sink,
        &clock,
        &mpsc::sync_channel(1).1,
        &inbox,
    )?;
    assert_eq!(
        console_text(&outputs.borrow()),
        ["alert 1", "environment 1", "alert 2"]
    );
    Ok(())
}

#[test]
fn native_titlebar_encodes_standard_metrics_in_startup_and_cache() -> TestResult {
    let outputs = evaluate(
        "__dekto.acknowledge({version:__dekto.startup.version}); console.log(JSON.stringify(__dekto.startup.environment.titlebar)); console.log(JSON.stringify(__dekto.getEnvironment().titlebar));",
    )?;
    assert_eq!(
        console_text(&outputs),
        [
            "{\"style\":\"standard\",\"height\":0,\"leading\":0}",
            "{\"style\":\"standard\",\"height\":0,\"leading\":0}",
        ]
    );
    Ok(())
}

#[test]
fn locale_encodes_in_wire_order_and_live_deliveries_arrive_frozen() -> TestResult {
    use dekto_core::{Locale, LocaleError};
    use std::sync::Arc;
    let outputs = evaluate(
        "__dekto.acknowledge({version:__dekto.startup.version}); console.log(JSON.stringify(__dekto.startup.environment.locale)); console.log(JSON.stringify(__dekto.getEnvironment().locale));",
    )?;
    let expected = serde_json::to_string(&Locale::en_us())?;
    assert_eq!(
        console_text(&outputs),
        [expected.as_str(), expected.as_str()]
    );

    let inbox = transport::Inbox::new(1024);
    inbox.environment.initialize(&sample_environment())?;
    let mut invalid = snapshot(1);
    invalid.locale = Arc::new(Locale {
        first_weekday: 9,
        ..Locale::en_us()
    });
    assert!(matches!(
        inbox.environment.post(invalid),
        Err(Error::Environment(EnvironmentError::Locale(
            LocaleError::FirstWeekday
        )))
    ));

    let (sender, receiver) = mpsc::channel();
    let handle = spawn(
        options(
            r"
        __dekto.listenEnvironment(sample => {
          const locale = sample.locale;
          console.log(sample.revision, Object.isFrozen(locale), Object.isFrozen(locale.months), Object.isFrozen(locale.weekdays_very_short), locale.months[0], locale.first_weekday, locale.digits[9]);
        });
        console.log('ready');
    ",
        ),
        move |output| {
            let _ = sender.send(output);
        },
    )?;
    let mut german = snapshot(1);
    let mut months = Locale::en_us().months;
    months[0] = "Januar".into();
    german.locale = Arc::new(Locale {
        tag: "de-DE".into(),
        first_weekday: 2,
        months,
        digits: ["٠", "١", "٢", "٣", "٤", "٥", "٦", "٧", "٨", "٩"].map(Box::from),
        ..Locale::en_us()
    });
    handle.environment(german)?;
    let mut outputs = Vec::new();
    loop {
        let output = receiver.recv()?;
        let delivered = matches!(&output, Output::Console {text,..} if text.starts_with("1 "));
        outputs.push(output);
        if delivered {
            break;
        }
    }
    handle.shutdown();
    handle.join()?;
    assert_eq!(
        console_text(&outputs).last().copied(),
        Some("1 true true true Januar 2 ٩")
    );
    Ok(())
}
