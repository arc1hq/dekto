use super::*;

#[test]
fn session_and_attributes() -> TestResult {
    let outputs = evaluate(
        r"
        const descriptor = Object.getOwnPropertyDescriptor(globalThis, '__dekto');
        console.log(descriptor.writable, descriptor.configurable, Object.isFrozen(__dekto.startup), Object.isFrozen(__dekto.startup.roots));
        for (const key of Object.keys(__dekto)) if (Object.getOwnPropertyDescriptor(__dekto,key).writable) throw Error(key);
        try { __dekto.commit({version:__dekto.startup.version,ops:[]}); } catch(e) { console.log(e instanceof Error); }
        __dekto.acknowledge({version:__dekto.startup.version});
        try { __dekto.acknowledge({version:__dekto.startup.version}); } catch(e) { console.log('twice'); }
        __dekto.commit({version:__dekto.startup.version,ops:[]});
    ",
    )?;
    assert!(outputs.iter().any(
        |output| matches!(output, Output::Console {text,..} if text == "false false true true")
    ));
    assert_eq!(
        outputs
            .iter()
            .filter(|output| matches!(output, Output::Acknowledged(_)))
            .count(),
        1
    );
    assert_eq!(
        outputs
            .iter()
            .filter(|output| matches!(output, Output::Batch(_)))
            .count(),
        1
    );
    Ok(())
}

#[test]
fn the_bundle_reads_the_declared_fonts_in_order_frozen() -> TestResult {
    let mut config = options(
        "const fonts = __dekto.startup.fonts;
        console.log(JSON.stringify(fonts), Object.isFrozen(fonts));
        try { fonts.push('Mono'); } catch (error) { console.log(error instanceof TypeError); }",
    );
    config.startup.fonts = declared_fonts(&["Inter", "Lora", "lora"])?;
    let outputs = evaluate_options(config)?;
    assert_eq!(
        console_text(&outputs),
        [r#"["Inter","Lora","lora"] true"#, "true"]
    );
    let outputs = evaluate("console.log(JSON.stringify(__dekto.startup.fonts))")?;
    assert_eq!(console_text(&outputs), ["[]"]);
    Ok(())
}

#[test]
fn shutdown_interrupts_running_script_and_last_drop_joins() -> TestResult {
    let (sender, receiver) = mpsc::channel();
    let handle = spawn(
        options("console.log('entered'); while(true) {}"),
        move |output| {
            let _ = sender.send(output);
        },
    )?;
    assert!(matches!(receiver.recv()?, Output::Console { .. }));
    handle.shutdown();
    handle.join()?;
    assert!(
        receiver
            .try_iter()
            .any(|output| matches!(output, Output::Stopped(StopReason::Shutdown)))
    );
    let (sender, receiver) = mpsc::channel();
    let handle = spawn(options(""), move |output| {
        let _ = sender.send(output);
    })?;
    assert!(matches!(receiver.recv()?, Output::Ready));
    drop(handle);
    assert!(
        receiver
            .try_iter()
            .any(|output| matches!(output, Output::Stopped(StopReason::Shutdown)))
    );
    Ok(())
}

#[test]
fn fatal_shapes_and_throwing_handler() -> TestResult {
    for (script, reason, shape) in [
        (
            "__dekto.acknowledge({version:2})",
            StopReason::Version {
                expected: dekto_core::PROTOCOL_VERSION,
                actual: 2,
            },
            "version",
        ),
        (
            "__dekto.acknowledge({version:__dekto.startup.version});__dekto.commit(null)",
            StopReason::Decode {
                message: "expected object".into(),
            },
            "decode",
        ),
    ] {
        let (sender, receiver) = mpsc::channel();
        let source = format!(
            "__dekto.listen({{event(){{}},fatal(e){{console.log(e.kind);try{{__dekto.commit({{version:__dekto.startup.version,ops:[]}})}}catch(e){{console.log('stopped')}}throw Error('fatal-handler')}}}});{script}"
        );
        let handle = spawn(options(&source), move |output| {
            let _ = sender.send(output);
        })?;
        handle.join()?;
        let outputs: Vec<_> = receiver.try_iter().collect();
        assert!(
            outputs
                .iter()
                .any(|output| matches!(output, Output::Console {text,..} if text == shape)),
            "{outputs:?}"
        );
        assert!(
            outputs
                .iter()
                .any(|output| matches!(output, Output::Stopped(actual) if *actual == reason))
        );
    }
    Ok(())
}

#[test]
fn a_decode_stop_says_where_the_batch_is_wrong() -> TestResult {
    let (outputs, reason) = manual_options(
        options(
            "__dekto.acknowledge({version:__dekto.startup.version});try{__dekto.commit({version:__dekto.startup.version,ops:[{op:'append',parent:0,child:'x'}]})}catch{}",
        ),
        vec![],
    )?;
    let StopReason::Decode { message } = reason else {
        return Err(format!("{reason:?} after {outputs:?}").into());
    };
    assert_eq!(message, "ops[0].child: expected number");
    Ok(())
}

#[test]
fn a_batch_without_a_version_stops_as_a_decode_error_that_names_it() -> TestResult {
    let (outputs, reason) = manual_options(
        options(
            "__dekto.acknowledge({version:__dekto.startup.version});try{__dekto.commit({ops:[]})}catch(error){console.log(error instanceof TypeError,error.message)}",
        ),
        vec![],
    )?;
    let message = "version: missing required field";
    assert_eq!(console_text(&outputs), [format!("true {message}")]);
    assert!(
        !outputs
            .iter()
            .any(|output| matches!(output, Output::Batch(_)))
    );
    let StopReason::Decode { message: actual } = reason else {
        return Err(format!("{reason:?} after {outputs:?}").into());
    };
    assert_eq!(actual, message);
    Ok(())
}

#[test]
fn a_batch_over_the_operation_limit_stops_with_how_many_it_needs() -> TestResult {
    // The bundle swallows the refusal, as a hostile one would: it still gets native's own
    // error, byte for byte, and the session still stops. Only the stop says the count.
    let (outputs, reason) = manual_options(
        options(&format!(
            "__dekto.acknowledge({{version:__dekto.startup.version}});try{{__dekto.commit({{version:__dekto.startup.version,ops:new Array({})}})}}catch(error){{console.log(error instanceof TypeError,error.message)}}",
            dekto_core::MAX_OPS + 2
        )),
        vec![],
    )?;
    assert_eq!(
        console_text(&outputs),
        ["true ops: array entries budget exceeded"]
    );
    assert_eq!(
        reason,
        StopReason::Decode {
            message: format!(
                "one commit needs {} native operations; native takes {}. Use a windowed List",
                dekto_core::MAX_OPS + 2,
                dekto_core::MAX_OPS
            ),
        }
    );
    Ok(())
}

#[test]
fn an_engine_that_cannot_be_installed_says_why_it_stopped() -> TestResult {
    let mut starved = options("");
    starved.limits.memory_bytes = 1024;
    let (sender, receiver) = mpsc::channel();
    spawn(starved, move |output| {
        let _ = sender.send(output);
    })?
    .join()?;
    let outputs: Vec<_> = receiver.try_iter().collect();
    let [
        Output::Exception { name, message, .. },
        Output::Stopped(StopReason::Engine { message: reason }),
    ] = outputs.as_slice()
    else {
        return Err(format!("{outputs:?}").into());
    };
    assert_eq!(*name, None);
    assert!(!reason.is_empty());
    assert_eq!(reason, message);
    Ok(())
}

#[test]
fn the_documented_host_interface_is_the_one_the_engine_names() -> TestResult {
    let contract = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/host.md");
    let text = std::fs::read_to_string(contract)?;
    assert_eq!(
        text.lines().next(),
        Some(format!("# Dekto host interface version {HOST_INTERFACE_VERSION}").as_str())
    );
    Ok(())
}

#[test]
fn apply_fatal_is_delivered_once_and_stops_events() -> TestResult {
    let outputs = manual(
        "__dekto.acknowledge({version:__dekto.startup.version});__dekto.listen({event(){console.log('event')},fatal(e){console.log(e.kind,e.error.level,e.error.reason.code)}})",
        vec![
            Step::Apply(ApplyError::Batch {
                reason: dekto_core::Reason::Revision,
            }),
            Step::Apply(ApplyError::Batch {
                reason: dekto_core::Reason::Revision,
            }),
            Step::Post(Event {
                node: dekto_core::NodeId::new(0)?,
                kind: dekto_core::EventKind::Press,
            }),
        ],
    )?;
    assert_eq!(console_text(&outputs), ["apply batch revision"]);
    Ok(())
}

#[test]
fn memory_and_stack_failures_are_reported() -> TestResult {
    let limit = 8 * 1024 * 1024;
    for (source, exhausts) in [
        ("function recurse(){return recurse()+1}recurse()", false),
        (
            "let values=[];for(;;) values.push(new Array(10000).fill('memory'))",
            true,
        ),
    ] {
        let mut config = options(source);
        config.limits.memory_bytes = limit;
        let outputs = evaluate_options(config)?;
        // Stack overflow stays an ordinary exception; heap exhaustion stops the session.
        let reported = outputs
            .iter()
            .any(|output| matches!(output, Output::Exception { .. }));
        let stopped = outputs.iter().any(|output| {
            matches!(
                output,
                Output::Stopped(StopReason::OutOfMemory { limit_bytes }) if *limit_bytes == limit
            )
        });
        assert_eq!((reported, stopped), (!exhausts, exhausts), "{outputs:?}");
    }
    Ok(())
}

#[test]
fn maximum_stack_budget_reports_overflow_and_can_continue() -> TestResult {
    let mut config = options(
        r"
        try {
            function recurse() { return recurse() + 1; }
            recurse();
        } catch (error) {
            console.log(error.name, error.message);
        }
        setTimeout(() => console.log('after overflow'), 0);
        ",
    );
    // Exercise the largest accepted budget, including error construction and a
    // subsequent native turn, on the real dedicated thread rather than a test thread.
    config.limits.stack_bytes = 1024 * 1024;
    let (sender, receiver) = mpsc::channel();
    let handle = spawn(config, move |output| {
        let _ = sender.send(output);
    })?;
    let result = (|| -> TestResult {
        let mut messages = Vec::new();
        loop {
            match receiver.recv_timeout(Duration::from_secs(5))? {
                Output::Console {
                    level: ConsoleLevel::Log,
                    text,
                } => {
                    let finished = text == "after overflow";
                    messages.push(text);
                    if finished {
                        break;
                    }
                }
                Output::Ready => {}
                unexpected => return Err(format!("unexpected output: {unexpected:?}").into()),
            }
        }
        assert_eq!(
            messages,
            [
                "RangeError Maximum call stack size exceeded",
                "after overflow"
            ]
        );
        Ok(())
    })();
    handle.shutdown();
    handle.join()?;
    result
}

#[test]
fn console_inspects_value_classes_without_throwing() -> TestResult {
    let outputs = evaluate(
        r"
        const cycle={};cycle.self=cycle;
        for(const level of ['log','info','warn','error','debug']) console[level]('plain',undefined,null,true,12,12n,Symbol('symbol'),[1,'two'],{value:3},cycle);
        console.log(Error('inspected'));
        console.log({get value(){throw Error('inspector')}});
        console.log(()=>1);
        console.log(typeof window,typeof document,typeof process,typeof require,typeof module,typeof navigator,typeof Intl);
    ",
    )?;
    for level in [
        ConsoleLevel::Log,
        ConsoleLevel::Info,
        ConsoleLevel::Warn,
        ConsoleLevel::Error,
        ConsoleLevel::Debug,
    ] {
        assert!(outputs.iter().any(|output| matches!(output,Output::Console {level:actual,text} if *actual == level && text == "plain undefined null true 12 12 Symbol(symbol) [1, two] {value: 3} {self: [Circular]}")),"{outputs:?}");
    }
    assert!(outputs.iter().any(
        |output| matches!(output,Output::Console {text,..} if text.contains("test-bundle.js"))
    ));
    assert!(
        outputs
            .iter()
            .any(|output| matches!(output,Output::Console {text,..} if text == "[Uninspectable]"))
    );
    assert!(outputs.iter().any(|output| matches!(output,Output::Console {text,..} if text == "undefined undefined undefined undefined undefined undefined undefined")));
    Ok(())
}

#[test]
fn listener_replacement_missing_listener_and_global_mutation() -> TestResult {
    let outputs = manual(
        r"
        __dekto.acknowledge({version:__dekto.startup.version});
        __dekto.listen({event(){throw Error('replaced')},fatal(){}});
        __dekto.listen({event(e){console.log(e.node)},fatal(){}});
        console = null; setTimeout = null; queueMicrotask = null; performance = null;
    ",
        vec![Step::Post(Event {
            node: dekto_core::NodeId::new(0)?,
            kind: dekto_core::EventKind::Press,
        })],
    )?;
    assert!(
        outputs
            .iter()
            .any(|output| matches!(output,Output::Exception {message,..} if message != "replaced"))
    );
    let outputs = manual(
        "__dekto.acknowledge({version:__dekto.startup.version})",
        vec![Step::Post(Event {
            node: dekto_core::NodeId::new(0)?,
            kind: dekto_core::EventKind::Press,
        })],
    )?;
    assert!(
        !outputs
            .iter()
            .any(|output| matches!(output, Output::Exception { .. }))
    );
    Ok(())
}

#[test]
fn fatal_receiver_is_checked_before_the_log_is_popped() -> TestResult {
    let (sender, receiver) = mpsc::sync_channel(4);
    let inbox = Arc::new(transport::Inbox::new(1));
    let event = Event {
        node: dekto_core::NodeId::new(0)?,
        kind: dekto_core::EventKind::Press,
    };
    inbox.post(event.clone(), &sender)?;
    let (fatal_sender, fatal_receiver) = mpsc::sync_channel(1);
    fatal_sender.send(ApplyError::Batch {
        reason: dekto_core::Reason::Revision,
    })?;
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
    let reason = run(
        options("__dekto.listen({event(){console.log('event')},fatal(e){console.log(e.kind)}})"),
        &receiver,
        &shutdown,
        &sink,
        &clock,
        &fatal_receiver,
        &inbox,
    )?;
    assert_eq!(reason, StopReason::Apply);
    assert_eq!(console_text(&outputs.borrow()), ["apply"]);
    assert_eq!(inbox.pop()?, Some(event));
    Ok(())
}

#[test]
fn events_after_runtime_exit_are_stopped() -> TestResult {
    let handle = spawn(options("__dekto.acknowledge({version:2})"), |_| {})?;
    handle.join()?;
    assert!(matches!(
        handle.event(Event {
            node: dekto_core::NodeId::new(0)?,
            kind: dekto_core::EventKind::Press,
        }),
        Err(Error::Stopped)
    ));
    Ok(())
}

#[test]
fn console_preserves_error_details_when_javascript_inspection_fails() -> TestResult {
    let outputs = evaluate(
        r"
        const failure = Error('row render failed');
        Object.defineProperty(Array, Symbol.species, {get(){throw Error('poisoned inspector')}});
        console.error('Dekto React error', failure, {});
        console.error(failure);
        const brokenStack = Error('message survives');
        Object.defineProperty(brokenStack, 'stack', {get(){throw Error('bad stack')}});
        console.error(brokenStack);
        ",
    )?;
    let text = console_text(&outputs);
    let [reported, single, broken] = text.as_slice() else {
        return Err("missing console output".into());
    };
    assert!(reported.starts_with("Dekto React error Error: row render failed\n"));
    assert!(reported.contains("test-bundle.js"));
    assert!(single.starts_with("Error: row render failed\n"));
    assert_eq!(*broken, "Error: message survives");
    assert!(
        !outputs
            .iter()
            .any(|output| matches!(output, Output::Exception { .. }))
    );
    Ok(())
}

#[test]
fn console_reports_heap_exhaustion_as_an_error() -> TestResult {
    // The engine throws `null` instead of its out-of-memory error when even that error
    // cannot be allocated, which depends on how much slack the final failed allocation
    // left. One over-limit request leaves ample slack, so its error always exists; the
    // heap is then filled before the report, so formatting it has only the 4 KiB spare.
    // Without that, the report fails or not by where exactly the heap filled.
    let mut config = options(
        r"
        let exhausted, spare = new Uint8Array(4096);
        try { 'x'.repeat(16 * 1024 * 1024); } catch (error) { exhausted = error; }
        const retained = [];
        try { for (;;) retained.push(new Array(1000).fill('retained')); } catch {}
        spare = undefined;
        console.error('Dekto React error', exhausted);
        ",
    );
    config.limits.memory_bytes = 8 * 1024 * 1024;
    let outputs = evaluate_options(config)?;
    assert!(
        console_text(&outputs)
            .iter()
            .any(|text| text.contains("out of memory")),
        "{outputs:?}"
    );
    Ok(())
}

#[test]
fn console_error_replaces_lone_surrogates() -> TestResult {
    let outputs = evaluate(r"console.error(Error('broken\ud800text'))")?;
    assert!(
        console_text(&outputs)
            .iter()
            .any(|text| text.starts_with("Error: broken�text\n")),
        "{outputs:?}"
    );
    Ok(())
}

#[test]
fn startup_environment_is_exact_and_deeply_frozen() -> TestResult {
    let outputs = evaluate(
        r"
      const environment = __dekto.startup.environment;
      console.log(Object.keys(environment).sort().join(','));
      console.log(environment.root, environment.revision, environment.color_scheme);
      console.log(Object.isFrozen(environment), Object.isFrozen(environment.window));
      console.log(Object.keys(environment.window).sort().join(','));
      const locale = environment.locale;
      console.log(Object.keys(locale).join(','));
      console.log(Object.isFrozen(locale), ['digits', 'months', 'months_standalone', 'months_standalone_abbreviated', 'weekdays', 'weekdays_very_short', 'weekdays_standalone_short'].every((key) => Array.isArray(locale[key]) && Object.isFrozen(locale[key])));
      console.log(locale.months.length, locale.months_standalone.length, locale.months_standalone_abbreviated.length, locale.weekdays.length, locale.weekdays_very_short.length, locale.weekdays_standalone_short.length, locale.digits.join(''));
      console.log(locale.months_standalone_abbreviated[10], locale.weekdays_standalone_short.join(' '));
    ",
    )?;
    assert_eq!(
        console_text(&outputs),
        [
            "color_scheme,locale,revision,root,titlebar,window",
            "0 0 null",
            "true true",
            "font_scale,height,scale,width",
            "tag,date_pattern,long_date_pattern,first_weekday,digits,months,months_standalone,months_standalone_abbreviated,weekdays,weekdays_very_short,weekdays_standalone_short",
            "true true",
            "12 12 12 7 7 7 0123456789",
            "Nov Su Mo Tu We Th Fr Sa",
        ]
    );
    let mut config = options("");
    config.startup.version = 30;
    assert!(matches!(
        spawn(config, |_| {}),
        Err(Error::StartupVersion(30))
    ));
    let mut config = options("");
    config.startup.environment.window.scale = f64::NAN;
    assert!(matches!(
        spawn(config, |_| {}),
        Err(Error::StartupEnvironment(
            dekto_core::EnvironmentError::Window
        ))
    ));
    Ok(())
}
