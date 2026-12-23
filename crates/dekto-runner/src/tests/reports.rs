//! What a process that runs one bundle prints, and the order a session's reports keep.
use super::{
    Printed, TestResult,
    stage::{HELLO, Single, WATCHDOG},
};
use crate::{
    Bundle, Observation, Observer, Outcome, Report, SessionNumber, Wiring,
    observer::Line,
    session::{Reporter, Scope, Settings, Spawn},
    timings::Timings,
};
use dekto_js::{ConsoleLevel, Output};
use std::{
    rc::Rc,
    sync::{Arc, Mutex, mpsc},
    time::Instant,
};

/// A process that runs one bundle, what it prints, and a signal for each output of its
/// engine that `signals` picks, sent once the output has been handled.
pub(super) struct Watched {
    pub(super) printed: Arc<Printed>,
    pub(super) settings: Settings,
    pub(super) signals: mpsc::Receiver<()>,
}

pub(super) fn watched(signals: fn(&Output) -> bool) -> Watched {
    let printed = Arc::new(Printed::default());
    let mut settings = Settings::of(printed.clone(), false, Scope::Single);
    let (spawn, received) = signalling(signals);
    settings.spawn = spawn;
    Watched {
        printed,
        settings,
        signals: received,
    }
}

/// Starts real engines whose JS threads signal each output `signals` picks once its
/// session has handled it.
pub(super) fn signalling(signals: fn(&Output) -> bool) -> (Rc<Spawn>, mpsc::Receiver<()>) {
    let (signal, received) = mpsc::channel();
    let spawn = Rc::new(move |options, sink: Box<dyn Fn(Output) + Send>| {
        let signal = signal.clone();
        dekto_js::spawn(options, move |output| {
            let picked = signals(&output);
            sink(output);
            if picked {
                let _ = signal.send(());
            }
        })
    });
    (spawn, received)
}

/// `source` after [`HELLO`], on its first line.
pub(super) fn bundle(source: &str) -> Bundle {
    Bundle::of(&format!("{HELLO}{source}"))
}

/// Runs `source` alone until its engine's first picked output and the main thread have
/// settled, then closes the window.
fn printed(
    source: &str,
    limits: &dekto_js::Limits,
    until: fn(&Output) -> bool,
) -> Result<(Vec<Line>, Outcome), Box<dyn std::error::Error>> {
    let mut process = watched(until);
    process.settings.limits = limits.clone();
    let mut single = Single::open(process.settings, bundle(source), None)?;
    process.signals.recv_timeout(WATCHDOG)?;
    single.native.settle();
    let outcome = single.close();
    let lines = std::mem::take(&mut *process.printed.0.lock().unwrap());
    Ok((lines, outcome))
}

fn output(text: &str) -> Line {
    Line::Output(text.into())
}

fn error(text: &str) -> Line {
    Line::Error(text.into())
}

fn ready(output: &Output) -> bool {
    matches!(output, Output::Ready)
}

pub(super) fn stopped(output: &Output) -> bool {
    matches!(output, Output::Stopped(_))
}

#[test]
fn a_successful_bundle_prints_only_its_console_lines() -> TestResult {
    let (lines, outcome) = printed(
        "console.log('a');console.info('b');console.warn('c');console.error('d');console.debug('e');",
        &dekto_js::Limits::default(),
        ready,
    )?;
    assert_eq!(
        lines,
        [
            output("[log] a"),
            output("[info] b"),
            error("[warn] c"),
            error("[error] d"),
            output("[debug] e"),
        ]
    );
    assert_eq!(outcome, Outcome::Success);
    Ok(())
}

#[test]
fn an_exception_prints_its_stack_and_fails_the_process() -> TestResult {
    let (lines, outcome) = printed(
        "\nthrow Error('boom');",
        &dekto_js::Limits::default(),
        ready,
    )?;
    let [Line::Error(text)] = lines.as_slice() else {
        panic!("one line: {lines:?}")
    };
    let stack = text
        .strip_prefix("[exception] Error: boom\n")
        .or_else(|| text.strip_prefix("[exception] boom\n"))
        .unwrap_or_else(|| panic!("{text:?}"));
    assert!(stack.contains("app.js:2"), "{stack:?}");
    assert_eq!(outcome, Outcome::Failed);
    Ok(())
}

#[test]
fn an_unhandled_rejection_prints_its_stack_and_does_not_fail_the_process() -> TestResult {
    let (lines, outcome) = printed(
        "\nPromise.reject(Error('nobody'));",
        &dekto_js::Limits::default(),
        ready,
    )?;
    let [Line::Error(text)] = lines.as_slice() else {
        panic!("one line: {lines:?}")
    };
    let stack = text
        .strip_prefix("[exception] nobody\n")
        .unwrap_or_else(|| panic!("{text:?}"));
    assert!(stack.contains("app.js:2"), "{stack:?}");
    assert_eq!(outcome, Outcome::Success);
    Ok(())
}

#[test]
fn a_stop_prints_its_reason_and_fails_the_process() -> TestResult {
    let small = dekto_js::Limits {
        memory_bytes: 8 * 1024 * 1024,
        ..dekto_js::Limits::default()
    };
    let (lines, outcome) = printed(
        "try{__dekto.commit({bad:true})}catch{}",
        &dekto_js::Limits::default(),
        stopped,
    )?;
    assert_eq!(
        lines,
        [error(
            "[fatal] JS stopped: invalid batch: bad: unknown field"
        )]
    );
    assert_eq!(outcome, Outcome::Failed);
    let (lines, outcome) = printed(
        &format!(
            "try{{__dekto.commit({{version:__dekto.startup.version,ops:new Array({})}})}}catch{{}}",
            dekto_core::MAX_OPS + 1
        ),
        &dekto_js::Limits::default(),
        stopped,
    )?;
    assert_eq!(
        lines,
        [error(
            "[fatal] JS stopped: invalid batch: one commit needs 100001 native operations; native takes 100000. Use a windowed List"
        )]
    );
    assert_eq!(outcome, Outcome::Failed);
    let (lines, outcome) = printed(
        "setTimeout(()=>{const hog=[];for(;;)hog.push({});});",
        &small,
        stopped,
    )?;
    assert_eq!(
        lines,
        [error(
            "[fatal] JS stopped: JS heap exhausted (out of memory); for development bundles, retry with --development (256 MiB heap)"
        )]
    );
    assert_eq!(outcome, Outcome::Failed);
    Ok(())
}

/// Refuses every engine.
pub(super) fn no_engine() -> Rc<Spawn> {
    Rc::new(|_, _| Err(dekto_js::Error::Limits))
}

#[test]
fn an_engine_that_cannot_start_prints_why_and_fails_the_process() -> TestResult {
    let printed = Arc::new(Printed::default());
    let mut settings = Settings::of(printed.clone(), false, Scope::Single);
    settings.spawn = no_engine();
    let mut single = Single::open(settings, Bundle::of(""), None)?;
    assert_eq!(single.close(), Outcome::Failed);
    assert_eq!(
        *printed.0.lock().unwrap(),
        [error(
            "[fatal] resource limits must be positive and stack must not exceed 1 MiB"
        )]
    );
    Ok(())
}

#[test]
fn a_rejected_batch_prints_at_once_at_the_stop_and_at_the_end() -> TestResult {
    let process = watched(|output| matches!(output, Output::Batch(_) | Output::Stopped(_)));
    let source = "__dekto.commit({version:__dekto.startup.version,ops:[{op:'append',parent:0,child:65536}]});";
    let mut single = Single::open(process.settings, bundle(source), None)?;
    process.signals.recv_timeout(WATCHDOG)?;
    single.native.settle();
    process.signals.recv_timeout(WATCHDOG)?;
    let outcome = single.close();
    let lines = process.printed.0.lock().unwrap();
    let [Line::Error(first), second, Line::Error(last)] = lines.as_slice() else {
        panic!("three lines: {lines:?}")
    };
    assert!(first.starts_with("[fatal] "), "{first}");
    assert_eq!(first, last);
    assert_eq!(*second, error("[fatal] JS stopped: batch rejected"));
    assert_eq!(outcome, Outcome::Failed);
    Ok(())
}

#[test]
fn a_batch_the_closing_window_refused_is_printed() -> TestResult {
    let process =
        watched(|output| matches!(output, Output::Console { text, .. } if text == "full"));
    let source = "const commit=()=>__dekto.commit({version:__dekto.startup.version,ops:[]});
         for(let n=0;n<64;n++)commit();console.log('full');commit();";
    let mut single = Single::open(process.settings, bundle(source), None)?;
    process.signals.recv_timeout(WATCHDOG)?;
    // The queue is full and the main thread has taken no turn since.
    assert_eq!(single.close(), Outcome::Success);
    assert_eq!(
        *process.printed.0.lock().unwrap(),
        [
            output("[log] full"),
            error("[warn] commit discarded: renderer is closed"),
        ]
    );
    Ok(())
}

#[test]
fn the_window_s_callbacks_reach_the_session_and_its_reports() -> TestResult {
    let native = dekto_gpui::headless::Headless::new()?;
    let printed = Arc::new(Printed::default());
    let (logged, logs) = mpsc::channel();
    let (release, released) = mpsc::channel();
    let released = Mutex::new(Some(released));
    let mut settings = Settings::of(printed.clone(), false, Scope::Single);
    settings.spawn = Rc::new(move |options, _| {
        let logged = logged.clone();
        let released: Option<mpsc::Receiver<()>> = released.lock().unwrap().take();
        dekto_js::spawn(options, move |output| {
            if let Output::Console { text, .. } = output {
                let _ = logged.send(text);
                if let Some(released) = &released {
                    let _ = released.recv();
                }
            }
        })
    });
    let Wiring {
        first, sessions, ..
    } = Wiring::single(
        settings,
        dekto_gpui::Options::default(),
        bundle("__dekto.listen({event(e){console.log(e.kind);},fatal(){}});console.log('held');"),
        None,
        Box::new(|_| {}),
        None,
    );
    (first.ready)(
        native.root(),
        native.handle(),
        crate::initial_environment(native.root(), 640.0, 480.0),
    );
    assert_eq!(logs.recv_timeout(WATCHDOG)?, "held");
    // A pending value of a destroyed node is dropped; the press after it arrives.
    let destroyed = dekto_core::NodeId::new(65_536)?;
    (first.callbacks.event)(super::text_event(destroyed, 1, "gone".into())?);
    (first.callbacks.retired)(&[destroyed]);
    (first.callbacks.event)(dekto_core::Event {
        node: native.root(),
        kind: dekto_core::EventKind::Press,
    });
    drop(release);
    assert_eq!(logs.recv_timeout(WATCHDOG)?, "press");
    let environment_error = first.environment_error.expect("reported");
    environment_error(dekto_core::EnvironmentError::Window);
    assert_eq!(
        *printed.0.lock().unwrap(),
        [error(&format!(
            "[warn] environment: {}",
            dekto_core::EnvironmentError::Window
        ))]
    );
    assert_eq!(sessions.borrow_mut().finish(Ok(())), Outcome::Success);
    Ok(())
}

#[test]
fn a_measured_process_reports_its_milestones_in_order() -> TestResult {
    let timings = Timings::new(Instant::now());
    let process = watched(ready);
    let source = "for(let n=0;n<3;n++)__dekto.commit({version:__dekto.startup.version,ops:[]});";
    let mut single = Single::open(process.settings, bundle(source), Some(timings.clone()))?;
    process.signals.recv_timeout(WATCHDOG)?;
    single.native.settle();
    assert_eq!(single.close(), Outcome::Success);
    let lines = timings.lines();
    let names: Vec<_> = lines
        .iter()
        .map(|line| {
            let line = line
                .strip_prefix("[timings] ")
                .expect("every line's prefix");
            line.split_once(": ").expect("a name and a value").0
        })
        .collect();
    // The session's fonts are registered before it is ready, even when it has none.
    assert_eq!(names[..2], ["fonts registered", "window ready"]);
    assert_eq!(
        names[names.len() - 3..],
        ["shutdown requested", "JS joined", "later commits"]
    );
    let mut middle = names[2..names.len() - 3].to_vec();
    middle.sort_unstable();
    assert_eq!(
        middle,
        [
            "bundle evaluated",
            "first batch applied",
            "first batch decoded",
            "foreground task entered",
        ]
    );
    assert!(lines[0].ends_with(" ms"));
    assert!(lines[lines.len() - 1].starts_with("[timings] later commits: count=2 median="));
    Ok(())
}

/// Keeps the reports' names; one named `wait` first does what the test wants.
struct Order {
    seen: Mutex<Vec<String>>,
    on_wait: Box<dyn Fn() + Send + Sync>,
}

impl Order {
    fn push(&self, what: &str) {
        self.seen.lock().unwrap().push(what.to_owned());
    }
}

impl Observer for Order {
    fn observe(&self, observation: Observation) {
        let Observation::Session { report, .. } = observation else {
            return;
        };
        match report {
            Report::Started => self.push("started"),
            Report::Console { text, .. } => {
                if text == "wait" {
                    (self.on_wait)();
                }
                self.push(&text);
            }
            _ => self.push("other"),
        }
    }
}

fn console(text: &str) -> Report {
    Report::Console {
        level: ConsoleLevel::Log,
        text: text.into(),
    }
}

/// Lets other threads run; the assertions hold whatever they do.
fn yield_often() {
    for _ in 0..500 {
        std::thread::yield_now();
    }
}

#[test]
fn a_report_in_progress_is_complete_before_its_session_is_silenced() -> TestResult {
    let (entered, entry) = mpsc::channel();
    let order = Arc::new(Order {
        seen: Mutex::default(),
        on_wait: Box::new(move || {
            let _ = entered.send(());
            yield_often();
        }),
    });
    let reporter = Arc::new(Reporter::new(SessionNumber::FIRST, order.clone()));
    let reporting = reporter.clone();
    let thread = std::thread::spawn(move || reporting.report(console("wait")));
    entry.recv_timeout(WATCHDOG)?;
    reporter.silence();
    order.push("silenced");
    thread.join().expect("the reporter does not panic");
    reporter.report(console("later"));
    let seen = order.seen.lock().unwrap().clone();
    assert_eq!(seen, ["wait", "silenced"]);
    Ok(())
}

#[test]
fn a_paused_session_s_reports_wait_until_it_is_resumed_or_silenced() -> TestResult {
    for resumed in [true, false] {
        let order = Arc::new(Order {
            seen: Mutex::default(),
            on_wait: Box::new(|| {}),
        });
        let reporter = Arc::new(Reporter::new(SessionNumber::FIRST, order.clone()));
        reporter.report(console("before"));
        reporter.pause();
        let (running, runs) = mpsc::channel();
        let reporting = reporter.clone();
        let thread = std::thread::spawn(move || {
            let _ = running.send(());
            reporting.report(console("after"));
            let _ = running.send(());
        });
        runs.recv_timeout(WATCHDOG)?;
        yield_often();
        order.push("decided");
        if resumed {
            reporter.resume();
        } else {
            reporter.silence();
        }
        // Fails, instead of hanging in the join, when the report never returns.
        runs.recv_timeout(WATCHDOG)?;
        thread.join().expect("the reporter does not panic");
        let expected: &[&str] = if resumed {
            &["before", "decided", "after"]
        } else {
            &["before", "decided"]
        };
        assert_eq!(*order.seen.lock().unwrap(), expected);
    }
    Ok(())
}

#[test]
fn a_paused_session_still_ends() -> TestResult {
    let native = dekto_gpui::headless::Headless::new()?;
    let (logged, logs) = mpsc::channel();
    let mut session = super::observed_session(Arc::new(Order {
        seen: Mutex::default(),
        on_wait: Box::new(move || {
            let _ = logged.send(());
        }),
    }));
    session.start(
        super::options("for(;;)console.log('wait');"),
        native.handle(),
    );
    logs.recv_timeout(WATCHDOG)?;
    session.pause();
    // The engine is in an endless loop: let its next report come to wait.
    yield_often();
    // Lets the engine go if `finish` does not, so the test fails instead of hanging.
    let reporter = session.outputs.reporter.clone();
    let (done, finished) = mpsc::channel();
    let guard = std::thread::spawn(move || {
        let hung = finished.recv_timeout(WATCHDOG).is_err();
        if hung {
            reporter.resume();
        }
        hung
    });
    let outcome = session.finish(Ok(()));
    // Fails when the guard has given up; its answer says so.
    let _ = done.send(());
    assert!(
        !guard.join().expect("the guard does not panic"),
        "finish hung"
    );
    assert_eq!(outcome, Outcome::Success);
    Ok(())
}

#[test]
fn nothing_is_reported_before_the_session_started() -> TestResult {
    let order = Arc::new(Order {
        seen: Mutex::default(),
        on_wait: Box::new(|| {}),
    });
    let reporter = Arc::new(Reporter::new(SessionNumber::FIRST, order.clone()));
    let reporting = reporter.clone();
    let thread = reporter.started(move || {
        let (running, runs) = mpsc::channel();
        let thread = std::thread::spawn(move || {
            let _ = running.send(());
            reporting.report(console("first"));
        });
        runs.recv_timeout(WATCHDOG)?;
        yield_often();
        Ok::<_, mpsc::RecvTimeoutError>(thread)
    })?;
    thread.join().expect("the reporter does not panic");
    assert_eq!(*order.seen.lock().unwrap(), ["started", "first"]);
    let refused: Result<(), _> = reporter.started(|| Err("no thread"));
    assert_eq!(refused, Err("no thread"));
    assert_eq!(order.seen.lock().unwrap().len(), 2);
    Ok(())
}

#[test]
fn a_sample_taken_before_the_engine_starts_reaches_it_once() -> TestResult {
    let native = dekto_gpui::headless::Headless::new()?;
    let (sender, outputs) = mpsc::channel();
    let mut session = super::single_session();
    for (revision, width) in [(1, 700.0), (2, 800.0)] {
        session.environment(dekto_core::EnvironmentSnapshot {
            revision,
            ..crate::initial_environment(native.root(), width, 480.0)
        });
    }
    session.start_with_output(
        super::options(
            "__dekto.acknowledge({version:__dekto.startup.version});
             __dekto.listenEnvironment((now)=>console.log(String(now.window.width)));",
        ),
        native.handle(),
        move |output| {
            if let Output::Console { text, .. } = output {
                let _ = sender.send(text);
            }
        },
    );
    assert_eq!(outputs.recv_timeout(WATCHDOG)?, "800");
    assert_eq!(session.finish(Ok(())), Outcome::Success);
    assert!(outputs.recv().is_err(), "one change, and the thread ended");
    Ok(())
}
