use super::*;
use tansy_core::{EventKind, Kind, NodeId, Op};

/// Small heaps keep exhaustion fast; React and the renderer need a few MiB.
const SMALL_HEAP: usize = 16 * 1024 * 1024;

/// Bounds every wait: a regression must fail the test, never hang it.
const DEADLINE: Duration = Duration::from_secs(60);

fn limited(source: &str, memory_bytes: usize) -> Options {
    let mut config = options(source);
    config.limits.memory_bytes = memory_bytes;
    config
}

/// Collects outputs until the runtime reports that it stopped.
fn until_stopped(receiver: &Receiver<Output>) -> Result<Vec<Output>, Box<dyn StdError>> {
    let mut outputs = Vec::new();
    loop {
        let output = receiver.recv_timeout(DEADLINE)?;
        let stopped = matches!(output, Output::Stopped(_));
        outputs.push(output);
        if stopped {
            return Ok(outputs);
        }
    }
}

fn stop_reason(outputs: &[Output]) -> Option<&StopReason> {
    outputs.iter().find_map(|output| match output {
        Output::Stopped(reason) => Some(reason),
        _ => None,
    })
}

/// A running React app: its first commit has arrived and its button is known.
struct App {
    handle: Handle,
    receiver: Receiver<Output>,
    button: NodeId,
}

impl App {
    fn start(prelude: &str, memory_bytes: usize) -> Result<Self, Box<dyn StdError>> {
        let bundle = bundle_app(include_bytes!("memory-render.js"))?;
        let mut config = limited(&format!("{prelude};{bundle}"), memory_bytes);
        config.startup.roots = vec![NodeId::new(0)?];
        let (sender, receiver) = mpsc::channel();
        let handle = spawn(config, move |output| {
            let _ = sender.send(output);
        })?;
        let button = loop {
            match receiver.recv_timeout(DEADLINE)? {
                Output::Batch(batch) => {
                    break batch
                        .ops
                        .iter()
                        .find_map(|op| match op {
                            Op::Create {
                                id,
                                kind: Kind::View(props),
                            } if props.press => Some(*id),
                            _ => None,
                        })
                        .ok_or("missing button")?;
                }
                Output::Acknowledged(_) | Output::Ready => {}
                other => return Err(format!("unexpected output before commit: {other:?}").into()),
            }
        };
        Ok(Self {
            handle,
            receiver,
            button,
        })
    }

    fn press(&self) -> Result<(), Error> {
        self.handle.event(Event {
            node: self.button,
            kind: EventKind::Press,
        })
    }
}

#[test]
fn heap_exhaustion_during_a_react_render_stops_the_session() -> TestResult {
    for prelude in [
        "globalThis.shape='elements'",
        "globalThis.shape='fibers';globalThis.rowCount=60000",
    ] {
        let app = App::start(prelude, SMALL_HEAP)?;
        app.press()?;
        // Without detection React swallows the failure and the deadline expires.
        let outputs = until_stopped(&app.receiver)?;
        assert_eq!(
            stop_reason(&outputs),
            Some(&StopReason::OutOfMemory {
                limit_bytes: SMALL_HEAP
            }),
            "{prelude}: {outputs:?}"
        );
        // The failure is not repeated as an ordinary exception.
        assert!(
            !outputs
                .iter()
                .any(|output| matches!(output, Output::Exception { .. })),
            "{prelude}: {outputs:?}"
        );
        assert!(matches!(app.press(), Err(Error::Stopped)));
        app.handle.join()?;
    }
    Ok(())
}

#[test]
fn an_ordinary_render_error_keeps_its_behaviour() -> TestResult {
    let app = App::start("globalThis.shape='throw'", SMALL_HEAP)?;
    app.press()?;
    // React unmounts the root in one commit, then logs the uncaught error.
    let mut outputs = Vec::new();
    loop {
        let output = app.receiver.recv_timeout(DEADLINE)?;
        let logged = matches!(&output, Output::Console { .. } | Output::Stopped(_));
        outputs.push(output);
        if logged {
            break;
        }
    }
    assert!(
        matches!(
            outputs.as_slice(),
            [Output::Batch(batch), Output::Console { level: ConsoleLevel::Error, text }]
                if matches!(batch.ops.as_slice(), [Op::Remove { .. }, Op::Destroy { .. }])
                    && text.starts_with("Tansy React error Error: ordinary render failure")
        ),
        "{outputs:?}"
    );
    // The session keeps running: events are accepted and nothing stops it.
    app.press()?;
    app.handle.shutdown();
    let outputs = until_stopped(&app.receiver)?;
    assert_eq!(stop_reason(&outputs), Some(&StopReason::Shutdown));
    app.handle.join()?;
    Ok(())
}

fn run_to_stop(source: &str, memory_bytes: usize) -> Result<Vec<Output>, Box<dyn StdError>> {
    let (sender, receiver) = mpsc::channel();
    let handle = spawn(limited(source, memory_bytes), move |output| {
        let _ = sender.send(output);
    })?;
    let outputs = until_stopped(&receiver)?;
    handle.join()?;
    Ok(outputs)
}

#[test]
fn heap_exhaustion_outside_react_stops_the_session() -> TestResult {
    let heap = 8 * 1024 * 1024;
    for source in [
        // An uncaught failure in a timer.
        "setTimeout(() => { const hog = []; for (;;) hog.push({ index: hog.length }); })",
        // Strings and arrays grow by reallocation rather than by small objects.
        "setTimeout(() => { let text = 'x'; const parts = []; for (;;) { text += text.slice(0, 64); parts.push(text); } })",
        // A rejected promise job.
        "Promise.resolve().then(() => { const hog = []; for (;;) hog.push([hog.length]); })",
        // The initial script itself.
        "globalThis.hog = []; for (;;) globalThis.hog.push({});",
    ] {
        let outputs = run_to_stop(source, heap)?;
        assert_eq!(
            stop_reason(&outputs),
            Some(&StopReason::OutOfMemory { limit_bytes: heap }),
            "{source}: {outputs:?}"
        );
        assert!(
            !outputs
                .iter()
                .any(|output| matches!(output, Output::Exception { .. })),
            "{source}: {outputs:?}"
        );
    }
    Ok(())
}

#[test]
fn heap_exhaustion_in_an_event_handler_stops_the_session() -> TestResult {
    let heap = 8 * 1024 * 1024;
    let (sender, receiver) = mpsc::channel();
    let source = format!(
        "__tansy.acknowledge({{version:{}}});\
         __tansy.listen({{event(){{const hog=[];for(;;)hog.push({{}});}},fatal(){{}}}})",
        tansy_core::PROTOCOL_VERSION
    );
    let handle = spawn(limited(&source, heap), move |output| {
        let _ = sender.send(output);
    })?;
    while !matches!(receiver.recv_timeout(DEADLINE)?, Output::Ready) {}
    handle.event(Event {
        node: NodeId::new(1)?,
        kind: EventKind::Press,
    })?;
    let outputs = until_stopped(&receiver)?;
    assert_eq!(
        stop_reason(&outputs),
        Some(&StopReason::OutOfMemory { limit_bytes: heap }),
        "{outputs:?}"
    );
    handle.join()?;
    Ok(())
}

#[test]
fn a_swallowed_failure_reported_through_caught_stops_and_interrupts() -> TestResult {
    let heap = 8 * 1024 * 1024;
    // Ordinary values, including look-alikes, are ignored; the engine's null stops the
    // session and the interrupt ends the loop that follows it.
    let outputs = run_to_stop(
        "for (const value of [undefined, 0, 'out of memory', new Error('out of memory'),\
           new RangeError('out of memory'), {name:'InternalError',message:'out of memory'}])\
           __tansy.caught(value);\
         console.log('alive');\
         __tansy.caught(null);\
         for (;;) {}",
        heap,
    )?;
    assert_eq!(console_text(&outputs), ["alive"]);
    assert_eq!(
        stop_reason(&outputs),
        Some(&StopReason::OutOfMemory { limit_bytes: heap })
    );
    Ok(())
}

#[test]
fn an_allocation_spike_under_the_limit_is_not_fatal() -> TestResult {
    let heap = 16 * 1024 * 1024;
    let (sender, receiver) = mpsc::channel();
    // About 6 MiB of short-lived objects, twice, in two tasks.
    let handle = spawn(
        limited(
            "const spike = () => { const hog = []; for (let i = 0; i < 60000; i++) hog.push({ i, text: 'row ' + i }); return hog.length; };\
             setTimeout(() => { spike(); setTimeout(() => console.log('survived', spike())); });",
            heap,
        ),
        move |output| {
            let _ = sender.send(output);
        },
    )?;
    let mut outputs = Vec::new();
    loop {
        let output = receiver.recv_timeout(DEADLINE)?;
        let done = matches!(&output, Output::Console { text, .. } if text.starts_with("survived"))
            || matches!(output, Output::Stopped(_));
        outputs.push(output);
        if done {
            break;
        }
    }
    assert_eq!(console_text(&outputs), ["survived 60000"], "{outputs:?}");
    handle.shutdown();
    outputs.extend(until_stopped(&receiver)?);
    assert_eq!(stop_reason(&outputs), Some(&StopReason::Shutdown));
    handle.join()?;
    Ok(())
}
