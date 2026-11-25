use super::*;

#[test]
fn deterministic_tasks_microtasks_intervals_and_clearing() -> TestResult {
    let outputs = manual(
        r"
        console.log(performance.now());
        setTimeout(() => console.log('later', performance.now()), 20);
        setTimeout(() => { console.log('first'); queueMicrotask(() => console.log('micro')); }, 10);
        setTimeout(() => console.log('second'), 10);
        const timeout = setTimeout(() => console.log('cleared'), 1); clearInterval(timeout);
        const immediate = setImmediate(() => console.log('cleared')); clearImmediate(immediate);
        let count = 0;
        const interval = setInterval(() => {console.log('interval'); if (++count === 2) clearTimeout(interval)}, 5);
        setImmediate(() => { console.log('immediate'); queueMicrotask(() => console.log('immediate-micro')); });
        setImmediate(() => console.log('immediate2'));
        for (const schedule of [setTimeout,setInterval,setImmediate,queueMicrotask]) { try {schedule('invalid')} catch(e) {if (!(e instanceof TypeError)) throw e;} }
    ",
        vec![],
    )?;
    assert_eq!(
        console_text(&outputs),
        [
            "0",
            "immediate",
            "immediate-micro",
            "immediate2",
            "interval",
            "first",
            "micro",
            "second",
            "interval",
            "later 20"
        ]
    );
    Ok(())
}

#[test]
fn native_fifo_and_bidirectional_fairness() -> TestResult {
    let mut messages = Vec::new();
    for identity in 0..20 {
        messages.push(Step::Post(Event {
            node: tansy_core::NodeId::new(identity)?,
            kind: tansy_core::EventKind::Press,
        }));
    }
    let outputs = manual(
        r"
        __tansy.acknowledge({version:__tansy.startup.version});
        __tansy.listen({event(e){console.log('event',e.node,e.kind,e.priority); __tansy.commit({version:__tansy.startup.version,ops:[]})},fatal(){}});
        let count=0;
        function immediate(){ console.log('immediate',++count); if(count<20)setImmediate(immediate); }
        setImmediate(immediate);
        setTimeout(()=>console.log('timer'),0);
    ",
        messages,
    )?;
    let text = console_text(&outputs);
    assert_eq!(text.first(), Some(&"event 0 press discrete"));
    assert_eq!(text.get(1), Some(&"immediate 1"));
    assert_eq!(text.get(2), Some(&"timer"));
    let events: Vec<_> = text
        .iter()
        .filter(|text| text.starts_with("event"))
        .collect();
    assert_eq!(events.len(), 20);
    assert_eq!(events.last(), Some(&&"event 19 press discrete"));
    assert_eq!(
        outputs
            .iter()
            .filter(|output| matches!(output, Output::Batch(_)))
            .count(),
        20
    );
    Ok(())
}

#[test]
fn errors_and_rejections_continue_the_loop() -> TestResult {
    let outputs = manual(
        r"
        Promise.reject(Error('handled')).catch(()=>{});
        Promise.reject(Error('unhandled'));
        queueMicrotask(()=>{throw Error('microtask')});
        setImmediate(()=>{throw Error('task')});
        setImmediate(()=>console.log('continued'));
        throw Error('initial');
    ",
        vec![],
    )?;
    for expected in ["unhandled", "microtask", "task", "initial"] {
        assert!(outputs.iter().any(|output| matches!(output, Output::Exception {message,stack,..} if message == expected && stack.contains("test-bundle.js"))), "{expected}: {outputs:?}");
    }
    assert!(
        !outputs
            .iter()
            .any(|output| matches!(output, Output::Exception {message,..} if message == "handled"))
    );
    assert_eq!(console_text(&outputs), ["continued"]);
    Ok(())
}

#[test]
fn an_exception_carries_the_name_of_the_error_and_of_nothing_else() -> TestResult {
    let outputs = manual(
        r"
        const named=(name)=>Object.defineProperty(Error('named'),'name',{value:name});
        const throwing=Object.defineProperty(Error('throwing'),'name',{get(){throw Error('getter')}});
        for (const thrown of [
            Error('plain'), new TypeError('row 2'), new (class extends RangeError {})('derived'),
            named('Custom'), named(''), named(7), throwing,
            'text', {name:'Fake',message:'object'}, 7,
        ]) setImmediate(()=>{throw thrown});
        setImmediate(()=>console.log('continued'));
        Promise.reject(new SyntaxError('later'));
    ",
        vec![],
    )?;
    let exceptions: Vec<_> = outputs
        .iter()
        .filter_map(|output| match output {
            Output::Exception { name, message, .. } => Some((name.as_deref(), message.as_str())),
            _ => None,
        })
        .collect();
    assert_eq!(
        exceptions,
        [
            (Some("SyntaxError"), "later"),
            (Some("Error"), "plain"),
            (Some("TypeError"), "row 2"),
            (Some("RangeError"), "derived"),
            (Some("Custom"), "named"),
            (Some(""), "named"),
            (None, "named"),
            (None, "throwing"),
            (None, "text"),
            (None, "object"),
            (None, "Int(7)"),
        ]
    );
    // The getter's own exception is neither reported nor left for the next task.
    assert_eq!(console_text(&outputs), ["continued"]);
    Ok(())
}

#[test]
fn endlessly_requeued_tasks_do_not_starve_native_delivery() -> TestResult {
    for schedule in ["setImmediate", "setTimeout"] {
        let (sender, receiver) = mpsc::sync_channel(4);
        let inbox = Arc::new(transport::Inbox::new(2));
        for identity in 0..2 {
            inbox.post(
                Event {
                    node: tansy_core::NodeId::new(identity)?,
                    kind: tansy_core::EventKind::Press,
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
        let stop = shutdown.clone();
        let sink: Rc<dyn Fn(Output)> = Rc::new(move |output| {
            if matches!(&output,Output::Console {text,..} if text == "event 1") {
                stop.store(true, Ordering::Release);
            }
            collected.borrow_mut().push(output);
        });
        run(
            options(&format!(
                "__tansy.listen({{event(e){{console.log('event',e.node)}},fatal(){{}}}});function again(){{console.log('task');{schedule}(again)}}{schedule}(again)"
            )),
            &receiver,
            &shutdown,
            &sink,
            &clock,
            &mpsc::sync_channel(1).1,
            &inbox,
        )?;
        assert_eq!(
            console_text(&outputs.borrow()),
            ["event 0", "task", "event 1"]
        );
    }
    Ok(())
}

#[test]
fn post_between_park_and_wait_delivers_without_more_input() -> TestResult {
    let (sender, receiver) = mpsc::sync_channel(4);
    let inbox = Arc::new(transport::Inbox::new(1));
    let shutdown = Arc::new(AtomicBool::new(false));
    let clock = Rc::new(ManualClock {
        inbox: inbox.clone(),
        sender,
        // Also exercise a spurious wake before the raced post.
        steps: RefCell::new(std::collections::VecDeque::from([
            Step::Wake,
            Step::Post(Event {
                node: tansy_core::NodeId::new(42)?,
                kind: tansy_core::EventKind::Press,
            }),
        ])),
        wakes: Cell::new(0),
        milliseconds: Cell::new(0.0),
        shutdown: shutdown.clone(),
    });
    let outputs = Rc::new(RefCell::new(Vec::new()));
    let collected = outputs.clone();
    let sink: Rc<dyn Fn(Output)> = Rc::new(move |output| collected.borrow_mut().push(output));
    let runtime_clock: Rc<dyn Clock> = clock.clone();
    run(
        options("__tansy.listen({event(e){console.log(e.node)},fatal(){}})"),
        &receiver,
        &shutdown,
        &sink,
        &runtime_clock,
        &mpsc::sync_channel(1).1,
        &inbox,
    )?;
    assert_eq!(console_text(&outputs.borrow()), ["42"]);
    // One explicit spurious wake, then one generated by the post after idle was armed.
    assert_eq!(clock.wakes.get(), 2);
    assert!(clock.steps.borrow().is_empty());
    assert!(inbox.pop()?.is_none());
    Ok(())
}
