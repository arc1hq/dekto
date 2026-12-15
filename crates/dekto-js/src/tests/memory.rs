use super::*;
use crate::watchdog::{self, STARVED_CALLS_LIMIT, STARVED_ENTRIES_LIMIT};
use dekto_core::{EventKind, HostApiError, Kind, NodeId, Op};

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

/// The React app whose button renders the shape named by `globalThis.shape`.
fn memory_render() -> Result<String, Box<dyn StdError>> {
    bundle_app(include_bytes!("memory-render.js"))
}

/// A running React app: its first commit has arrived and its button is known.
struct App {
    handle: Handle,
    receiver: Receiver<Output>,
    button: NodeId,
}

impl App {
    fn start(prelude: &str, memory_bytes: usize) -> Result<Self, Box<dyn StdError>> {
        Self::start_bundle(&memory_render()?, prelude, memory_bytes)
    }

    /// Starts `bundle`, built once by a test that starts it many times, after `prelude`.
    fn start_bundle(
        bundle: &str,
        prelude: &str,
        memory_bytes: usize,
    ) -> Result<Self, Box<dyn StdError>> {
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
                    && text.starts_with("Dekto React error Error: ordinary render failure")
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

#[test]
fn a_null_reported_by_react_names_heap_exhaustion() -> TestResult {
    let app = App::start("globalThis.shape='null'", SMALL_HEAP)?;
    app.press()?;
    let outputs = until_stopped(&app.receiver)?;
    assert_eq!(
        stop_reason(&outputs),
        Some(&StopReason::OutOfMemory {
            limit_bytes: SMALL_HEAP
        }),
        "{outputs:?}"
    );
    assert_eq!(
        console_text(&outputs),
        ["Dekto React error: out of memory (JS heap exhausted; engine threw null)"]
    );
    app.handle.join()?;
    Ok(())
}

/// The line native logs when React reports the engine's `null`.
const NULL_REPORTED: &str =
    "Dekto React error: out of memory (JS heap exhausted; engine threw null)";

/// Starts the memory app after `prelude`, presses its button and returns the outputs
/// up to the stop, which must be heap exhaustion reported without an exception.
fn press_to_exhaustion(bundle: &str, prelude: &str) -> Result<Vec<Output>, Box<dyn StdError>> {
    let app = App::start_bundle(bundle, prelude, SMALL_HEAP)?;
    app.press()?;
    let outputs = until_stopped(&app.receiver)?;
    app.handle.join()?;
    assert_eq!(
        stop_reason(&outputs),
        Some(&StopReason::OutOfMemory {
            limit_bytes: SMALL_HEAP
        }),
        "{prelude}: {outputs:?}"
    );
    assert!(
        !outputs
            .iter()
            .any(|output| matches!(output, Output::Exception { .. })),
        "{prelude}: {outputs:?}"
    );
    Ok(outputs)
}

#[test]
fn heap_exhaustion_reported_by_react_is_logged_once_whatever_js_runs_after_it() -> TestResult {
    let bundle = memory_render()?;
    // `caught` raises the interrupt and QuickJS polls for it once every 10,000 checks;
    // a loop iteration is one check. A `console.error` that spins before it reaches
    // native therefore meets a poll after the stop once the spin is longer than the
    // checks left in the current period, and a spin past a whole period meets one at
    // every phase. The line must not depend on JS that runs after the stop.
    for spin in [0, 1, 10, 100, 1_000, 5_000, 10_000, 20_000] {
        for (shape, heading) in [
            ("null", NULL_REPORTED),
            // A JS-built look-alike of the engine's error has the same contract.
            (
                "internal",
                "Dekto React error InternalError: out of memory\n",
            ),
        ] {
            let prelude = format!(
                "globalThis.shape='{shape}';const log=console.error;\
                 console.error=(...parts)=>{{for(let spin=0;spin<{spin};spin++);log(...parts)}}"
            );
            let outputs = press_to_exhaustion(&bundle, &prelude)?;
            assert!(
                matches!(console_text(&outputs).as_slice(), [line] if line.starts_with(heading)),
                "{prelude}: {outputs:?}"
            );
        }
    }
    Ok(())
}

#[test]
fn a_null_reported_by_react_is_logged_at_every_sampled_interrupt_phase() -> TestResult {
    let bundle = memory_render()?;
    // An inert loop before the bundle moves every later interrupt poll by its iteration
    // count. The line once came and went with a shift of a few checks, so the sample
    // covers every small shift and then a whole poll period in coarse steps.
    for shift in (0..=16).chain((0..10_000).step_by(625)) {
        let prelude = format!("globalThis.shape='null';for(let shift=0;shift<{shift};shift++);");
        let outputs = press_to_exhaustion(&bundle, &prelude)?;
        assert_eq!(
            console_text(&outputs),
            [NULL_REPORTED],
            "{prelude}: {outputs:?}"
        );
    }
    Ok(())
}

#[test]
fn caught_logs_heap_exhaustion_once_and_drops_console_output_after_the_stop() -> TestResult {
    let heap = 8 * 1024 * 1024;
    // The renderer logs after `caught`; a second report of the same failure and any
    // line written after the stop are dropped, whatever the interrupt's phase.
    let outputs = run_to_stop(
        "console.log('running');\
         __dekto.caught(null);\
         __dekto.caught(null);\
         __dekto.caught(new InternalError('out of memory'));\
         console.error('after the stop');\
         for (;;) {}",
        heap,
    )?;
    assert_eq!(console_text(&outputs), ["running", NULL_REPORTED]);
    assert_eq!(
        stop_reason(&outputs),
        Some(&StopReason::OutOfMemory { limit_bytes: heap })
    );
    Ok(())
}

#[test]
fn caught_after_another_stop_logs_nothing_and_keeps_that_stop() -> TestResult {
    // The fatal handler runs after an apply failure stopped the session. Heap
    // exhaustion reported then neither replaces the stop nor is logged, and the
    // console keeps working.
    let (outputs, reason) = manual_options(
        options(
            "__dekto.acknowledge({version:__dekto.startup.version});\
             __dekto.listen({event(){},fatal(error){__dekto.caught(null);console.log('fatal',error.kind)}})",
        ),
        vec![Step::Apply(ApplyError::Batch {
            reason: dekto_core::Reason::Revision,
        })],
    )?;
    assert_eq!(reason, StopReason::Apply);
    assert_eq!(console_text(&outputs), ["fatal apply"]);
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
        "__dekto.acknowledge({{version:{}}});\
         __dekto.listen({{event(){{const hog=[];for(;;)hog.push({{}});}},fatal(){{}}}})",
        dekto_core::PROTOCOL_VERSION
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
           __dekto.caught(value);\
         console.log('alive');\
         __dekto.caught(null);\
         for (;;) {}",
        heap,
    )?;
    assert_eq!(console_text(&outputs), ["alive", NULL_REPORTED]);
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

/// Stops the runtime from another thread and waits for its final output. A runtime
/// that never stops fails the test instead of hanging it: the thread that dropped the
/// last handle stays blocked in its join, and the test returns the deadline error.
fn drop_within_deadline(
    handle: Handle,
    receiver: &Receiver<Output>,
) -> Result<Vec<Output>, Box<dyn StdError>> {
    let dropper = thread::spawn(move || drop(handle));
    let outputs = until_stopped(receiver)?;
    dropper.join().map_err(|_| "dropping the handle panicked")?;
    Ok(outputs)
}

/// Waits for the empty commit a bundle sends once its heap is full, skipping startup.
fn until_full(receiver: &Receiver<Output>) -> TestResult {
    loop {
        match receiver.recv_timeout(DEADLINE)? {
            Output::Batch(batch) if batch.ops.is_empty() => return Ok(()),
            Output::Acknowledged(_) | Output::Ready => {}
            other => {
                return Err(format!("unexpected output before the heap filled: {other:?}").into());
            }
        }
    }
}

#[test]
fn mounting_rows_that_fill_the_heap_stops_the_session() -> TestResult {
    // The original incident: the first render mounts 8000 rows under a 16 MiB heap.
    // Before the reserve this spun forever with no output. Where the failures land
    // depends on the exact heap layout: at this size React now reports the failure to
    // `caught` and the session stops by itself, while at some nearby sizes it keeps
    // swallowing them until native stops it (the next test covers that mechanism).
    let bundle = bundle_app(include_bytes!("memory-mount.js"))?;
    let mut config = limited(&format!("globalThis.rowCount=8000;{bundle}"), SMALL_HEAP);
    config.startup.roots = vec![NodeId::new(0)?];
    let (sender, receiver) = mpsc::channel();
    let handle = spawn(config, move |output| {
        let _ = sender.send(output);
    })?;
    let outputs = match until_stopped(&receiver) {
        Ok(outputs) => outputs,
        Err(error) => {
            // Dropping a handle whose thread still runs JS would join it and hang.
            std::mem::forget(handle);
            return Err(error);
        }
    };
    assert_eq!(
        stop_reason(&outputs),
        Some(&StopReason::OutOfMemory {
            limit_bytes: SMALL_HEAP
        }),
        "{outputs:?}"
    );
    handle.join()?;
    Ok(())
}

#[test]
fn stopping_a_bundle_that_swallows_exhaustion_on_a_full_heap_returns() -> TestResult {
    // The heap is retained to its last object; the loop then retries an allocation and
    // swallows every failure. The first failure frees a 64 KiB spare so the commit that
    // tells the test the heap filled always has room, whatever the prelude left in the
    // heap's layout; the loop then fills that space too. Without headroom the engine's
    // interrupt is a catchable `null`. QuickJS checks for interrupts on calls and
    // backward jumps, once every 10,000 checks: here the inner back edge sits inside the
    // outer `try`, and after any interrupt the count lands on the `grow()` call, inside
    // the inner `try`, so no interrupt escapes and the drop below never returns. The
    // watchdog may stop the loop before the drop does; either stop needs the reserve.
    let source = format!(
        "__dekto.acknowledge({{version:{version}}});\
         const full={{version:{version},ops:[]}};\
         let head=null,told=false,spare=new ArrayBuffer(65536);\
         const grow=()=>{{head={{next:head}}}};\
         for(;;){{try{{for(;;){{try{{grow()}}catch(_){{\
           if(!told){{told=true;spare=null;__dekto.commit(full)}}}}}}}}catch(_){{}}}}",
        version = dekto_core::PROTOCOL_VERSION
    );
    let (sender, receiver) = mpsc::channel();
    let handle = spawn(limited(&source, SMALL_HEAP), move |output| {
        let _ = sender.send(output);
    })?;
    until_full(&receiver)?;
    let outputs = drop_within_deadline(handle, &receiver)?;
    // The bundle never let a failure escape; the stop found the heap with no headroom.
    assert_eq!(
        stop_reason(&outputs),
        Some(&StopReason::OutOfMemory {
            limit_bytes: SMALL_HEAP
        }),
        "{outputs:?}"
    );
    assert!(
        !outputs
            .iter()
            .any(|output| matches!(output, Output::Exception { .. })),
        "{outputs:?}"
    );
    Ok(())
}

#[test]
fn stopping_ordinary_running_js_with_headroom_is_a_shutdown() -> TestResult {
    // Releasing the reserve leaves a heap with room to spare, so the probe does not
    // mistake an ordinary stop for exhaustion.
    let (sender, receiver) = mpsc::channel();
    let handle = spawn(
        limited(
            "globalThis.kept=[];for(let i=0;i<20000;i++)kept.push({i});console.log('looping');for(;;){}",
            SMALL_HEAP,
        ),
        move |output| {
            let _ = sender.send(output);
        },
    )?;
    assert!(matches!(
        receiver.recv_timeout(DEADLINE)?,
        Output::Console { .. }
    ));
    let outputs = drop_within_deadline(handle, &receiver)?;
    assert_eq!(
        stop_reason(&outputs),
        Some(&StopReason::Shutdown),
        "{outputs:?}"
    );
    Ok(())
}

#[test]
fn an_interrupt_inside_a_commit_getter_keeps_unwinding() -> TestResult {
    // Stopping JS while `commit` decodes must not turn the engine's interrupt into a
    // catchable decode error that the bundle could swallow and that would misreport
    // the stop as a bad batch.
    let source = format!(
        "__dekto.acknowledge({{version:{}}});\
         const batch={{get version(){{console.log('decoding');for(;;){{}}}},ops:[]}};\
         for(;;){{try{{__dekto.commit(batch)}}catch(_){{console.log('swallowed')}}}}",
        dekto_core::PROTOCOL_VERSION
    );
    let (sender, receiver) = mpsc::channel();
    let handle = spawn(limited(&source, SMALL_HEAP), move |output| {
        let _ = sender.send(output);
    })?;
    while !matches!(receiver.recv_timeout(DEADLINE)?, Output::Console { .. }) {}
    let outputs = drop_within_deadline(handle, &receiver)?;
    assert_eq!(console_text(&outputs), Vec::<&str>::new(), "{outputs:?}");
    assert_eq!(
        stop_reason(&outputs),
        Some(&StopReason::Shutdown),
        "{outputs:?}"
    );
    Ok(())
}

/// Defines `grow`, which adds one retained object to a list, and `fill`, which grows
/// the list until the heap refuses and swallows that failure, leaving the heap full.
const FILL: &str = "let head=null;const grow=()=>{head={next:head}};\
     const fill=()=>{try{for(;;)grow()}catch(_){}};";

/// Waits for a runtime that native never stops to stop by itself.
fn stops_by_itself(source: &str, memory_bytes: usize) -> Result<Vec<Output>, Box<dyn StdError>> {
    let (sender, receiver) = mpsc::channel();
    let handle = spawn(limited(source, memory_bytes), move |output| {
        let _ = sender.send(output);
    })?;
    match until_stopped(&receiver) {
        Ok(outputs) => {
            handle.join()?;
            Ok(outputs)
        }
        Err(error) => {
            // Stop the spinning runtime without blocking the failure on its join.
            thread::spawn(move || drop(handle));
            Err(error)
        }
    }
}

#[test]
fn a_bundle_that_swallows_every_failure_on_a_full_heap_stops_by_itself() -> TestResult {
    let heap = 8 * 1024 * 1024;
    for source in [
        // The incident's shape: React's renderRootSync retries its work loop after
        // handleThrow records the failure, and keeps the work-in-progress tree.
        "let wip=null,failure=null;\
         const workLoop=()=>{for(;;)wip={child:wip,props:{}}};\
         const handleThrow=(thrown)=>{try{failure={thrown}}catch(_){}};\
         setTimeout(()=>{do{try{workLoop();break}catch(thrown){handleThrow(thrown)}}while(true)})"
            .to_owned(),
        // A plain retry loop in the initial script.
        format!("{FILL}fill();for(;;){{try{{grow()}}catch(_){{}}}}"),
        // The same loop in a microtask, which runs in a drain rather than a task.
        format!("{FILL}queueMicrotask(()=>{{fill();for(;;){{try{{grow()}}catch(_){{}}}}}})"),
        // A timer that retries, then re-arms itself, swallowing that failure too.
        format!(
            "{FILL}const tick=()=>{{fill();for(let i=0;i<1000000;i++){{try{{grow()}}catch(_){{}}}}\
             try{{setTimeout(tick)}}catch(_){{}}}};setTimeout(tick)"
        ),
    ] {
        // Without the watchdog nothing reaches native and the deadline expires.
        let outputs = stops_by_itself(&source, heap)?;
        assert_eq!(
            stop_reason(&outputs),
            Some(&StopReason::OutOfMemory { limit_bytes: heap }),
            "{source}: {outputs:?}"
        );
        assert!(
            outputs
                .iter()
                .all(|output| matches!(output, Output::Ready | Output::Stopped(_))),
            "{source}: {outputs:?}"
        );
    }
    Ok(())
}

/// Runs `source` on the test thread until it idles, with the given heap, and returns
/// its outputs, why it stopped and the watchdog checks it made.
fn checked_run(
    source: &str,
    memory_bytes: usize,
) -> Result<(Vec<Output>, StopReason, watchdog::tally::Totals), Box<dyn StdError>> {
    watchdog::tally::take();
    let (outputs, reason) = manual_options(limited(source, memory_bytes), Vec::new())?;
    Ok((outputs, reason, watchdog::tally::take()))
}

#[test]
fn a_long_busy_loop_with_headroom_is_never_stopped() -> TestResult {
    let (outputs, reason, totals) = checked_run(
        "let i=0;for(;i<2000000;i++){}console.log('done '+i)",
        SMALL_HEAP,
    )?;
    assert_eq!(
        console_text(&outputs),
        ["done 2000000"],
        "{outputs:?} {reason:?} {totals:?}"
    );
    assert_eq!(reason, StopReason::Shutdown);
    // Each iteration makes two interrupt checks: the loop spans about 400 handler calls.
    assert!(
        totals.calls >= 10 * u64::from(STARVED_CALLS_LIMIT),
        "{totals:?}"
    );
    assert_eq!(totals.starved, 0, "{totals:?}");
    Ok(())
}

#[test]
fn touching_the_limit_then_freeing_lets_the_turn_finish() -> TestResult {
    let heap = 8 * 1024 * 1024;
    let (outputs, reason, totals) = checked_run(
        &format!(
            "{FILL}setTimeout(()=>{{fill();let i=0;for(;i<50000;i++){{}}\
             head=null;for(i=0;i<1000000;i++){{}}console.log('recovered')}})"
        ),
        heap,
    )?;
    assert_eq!(
        console_text(&outputs),
        ["recovered"],
        "{outputs:?} {reason:?} {totals:?}"
    );
    assert_eq!(reason, StopReason::Shutdown);
    // The turn really ran out of headroom, and kept running well past the limit's
    // worth of handler calls after it recovered.
    assert!(
        (1..u64::from(STARVED_CALLS_LIMIT)).contains(&totals.starved),
        "{totals:?}"
    );
    assert!(
        totals.calls > totals.starved + 4 * u64::from(STARVED_CALLS_LIMIT),
        "{totals:?}"
    );
    Ok(())
}

#[test]
fn the_refusal_count_starts_again_each_turn() -> TestResult {
    let heap = 8 * 1024 * 1024;
    // Each timer turn spends about ten handler calls on a full heap, then frees it.
    let (outputs, reason, totals) = checked_run(
        &format!(
            "{FILL}const turn=()=>{{fill();let i=0;for(;i<50000;i++){{}}head=null;console.log('turn')}};\
             setTimeout(turn);setTimeout(turn);setTimeout(turn)"
        ),
        heap,
    )?;
    assert_eq!(
        console_text(&outputs),
        ["turn", "turn", "turn"],
        "{outputs:?} {reason:?} {totals:?}"
    );
    assert_eq!(reason, StopReason::Shutdown);
    // Counted over the whole session the refusals would have stopped it.
    assert!(
        totals.starved >= u64::from(STARVED_CALLS_LIMIT),
        "{totals:?}"
    );
    Ok(())
}

#[test]
fn a_microtask_drain_starts_its_own_refusal_count() -> TestResult {
    let heap = 8 * 1024 * 1024;
    // The task leaves the heap full after about ten handler calls; its microtask
    // spends about ten more there, then frees it.
    let (outputs, reason, totals) = checked_run(
        &format!(
            "{FILL}setTimeout(()=>{{\
               queueMicrotask(()=>{{let i=0;for(;i<50000;i++){{}}head=null;console.log('drained')}});\
               fill();let i=0;for(;i<50000;i++){{}}}})"
        ),
        heap,
    )?;
    assert_eq!(
        console_text(&outputs),
        ["drained"],
        "{outputs:?} {reason:?} {totals:?}"
    );
    assert_eq!(reason, StopReason::Shutdown);
    assert!(
        totals.starved >= u64::from(STARVED_CALLS_LIMIT),
        "{totals:?}"
    );
    Ok(())
}

/// With [`FILL`], defines `starve`, which fills the heap and then spends a few handler
/// calls retrying on it, fewer than [`STARVED_CALLS_LIMIT`], and `trim`, which frees a
/// few objects, far less than a reserve, so the bundle can schedule its next entry.
const STARVE: &str = "const starve=()=>{fill();for(let i=0;i<20000;i++){try{grow()}catch(_){}}};\
     const trim=()=>{for(let i=0;i<64&&head;i++)head=head.next};";

/// Turns a bundle gets before it gives up by itself: far more than the run length, so
/// a watchdog that misses the run lets it finish instead of hanging the test.
const PATIENCE: u32 = 4 * STARVED_ENTRIES_LIMIT;

/// Asserts that a bundle that retried on a full heap over many short entries was
/// stopped by the run rule: no entry reached the per-entry limit, and the run did.
fn assert_stopped_by_the_run(
    outputs: &[Output],
    reason: &StopReason,
    totals: watchdog::tally::Totals,
    heap: usize,
) {
    assert_eq!(
        *reason,
        StopReason::OutOfMemory { limit_bytes: heap },
        "{outputs:?} {totals:?}"
    );
    assert!(console_text(outputs).is_empty(), "{outputs:?} {totals:?}");
    assert_eq!(
        totals.starved_entries,
        u64::from(STARVED_ENTRIES_LIMIT),
        "{totals:?}"
    );
    assert!(
        (1..STARVED_CALLS_LIMIT).contains(&totals.most_starved_in_an_entry),
        "{totals:?}"
    );
}

#[test]
fn retries_spread_over_many_short_turns_stop_the_session() -> TestResult {
    let heap = 4 * 1024 * 1024;
    let (outputs, reason, totals) = checked_run(
        &format!(
            "{FILL}{STARVE}let turns=0;\
             const retry=()=>{{turns++;starve();trim();\
               if(turns<{PATIENCE}){{try{{setTimeout(retry)}}catch(_){{}}}}\
               else{{head=null;console.log('gave up')}}}};\
             setTimeout(retry)"
        ),
        heap,
    )?;
    assert_stopped_by_the_run(&outputs, &reason, totals, heap);
    Ok(())
}

#[test]
fn retries_spread_over_many_short_drains_stop_the_session() -> TestResult {
    let heap = 4 * 1024 * 1024;
    // Each timer turn only queues the retry, so the starved entries are the drains.
    let (outputs, reason, totals) = checked_run(
        &format!(
            "{FILL}{STARVE}let turns=0;\
             const retry=()=>{{turns++;starve();trim();\
               if(turns<{PATIENCE}){{try{{setTimeout(()=>{{try{{queueMicrotask(retry)}}catch(_){{}}}})}}catch(_){{}}}}\
               else{{head=null;console.log('gave up')}}}};\
             queueMicrotask(retry)"
        ),
        heap,
    )?;
    assert_stopped_by_the_run(&outputs, &reason, totals, heap);
    Ok(())
}

#[test]
fn touching_the_limit_and_freeing_in_every_turn_is_never_stopped() -> TestResult {
    let heap = 4 * 1024 * 1024;
    let (outputs, reason, totals) = checked_run(
        &format!(
            "{FILL}{STARVE}let turns=0;\
             const work=()=>{{turns++;starve();head=null;\
               if(turns<{PATIENCE})setTimeout(work);else console.log('worked '+turns)}};\
             setTimeout(work)"
        ),
        heap,
    )?;
    let expected = format!("worked {PATIENCE}");
    assert_eq!(
        console_text(&outputs),
        [expected.as_str()],
        "{outputs:?} {reason:?} {totals:?}"
    );
    assert_eq!(reason, StopReason::Shutdown);
    // Every turn was refused, and every turn ended with headroom.
    assert!(totals.starved >= u64::from(PATIENCE), "{totals:?}");
    assert_eq!(totals.starved_entries, 0, "{totals:?}");
    Ok(())
}

#[test]
fn a_full_turn_that_a_later_entry_frees_is_never_stopped() -> TestResult {
    let heap = 4 * 1024 * 1024;
    // Each turn ends starved; the microtask after it frees the heap.
    let (outputs, reason, totals) = checked_run(
        &format!(
            "{FILL}{STARVE}let turns=0;\
             const work=()=>{{turns++;starve();trim();queueMicrotask(()=>{{head=null;\
               if(turns<{PATIENCE})setTimeout(work);else console.log('worked '+turns)}})}};\
             setTimeout(work)"
        ),
        heap,
    )?;
    let expected = format!("worked {PATIENCE}");
    assert_eq!(
        console_text(&outputs),
        [expected.as_str()],
        "{outputs:?} {reason:?} {totals:?}"
    );
    assert_eq!(reason, StopReason::Shutdown);
    // Counted without the drains that freed the heap, the turns would have stopped it.
    assert_eq!(totals.starved_entries, u64::from(PATIENCE), "{totals:?}");
    Ok(())
}

#[test]
fn starved_runs_shorter_than_the_limit_are_never_stopped() -> TestResult {
    let heap = 4 * 1024 * 1024;
    // Runs of exactly one turn fewer than the limit, each closed by a turn that frees.
    let (outputs, reason, totals) = checked_run(
        &format!(
            "{FILL}{STARVE}let turns=0;\
             const work=()=>{{turns++;starve();\
               if(turns%{STARVED_ENTRIES_LIMIT}===0)head=null;else trim();\
               if(turns<{PATIENCE})setTimeout(work);else{{head=null;console.log('worked '+turns)}}}};\
             setTimeout(work)"
        ),
        heap,
    )?;
    let expected = format!("worked {PATIENCE}");
    assert_eq!(
        console_text(&outputs),
        [expected.as_str()],
        "{outputs:?} {reason:?} {totals:?}"
    );
    assert_eq!(reason, StopReason::Shutdown);
    let runs = PATIENCE / STARVED_ENTRIES_LIMIT;
    assert_eq!(
        totals.starved_entries,
        u64::from(runs * (STARVED_ENTRIES_LIMIT - 1)),
        "{totals:?}"
    );
    Ok(())
}

#[test]
fn development_gallery_handles_repeated_presses() -> TestResult {
    gallery_presses("gallery.development.js", Limits::development(), None)
}

#[test]
fn production_gallery_retained_heap_stays_below_21_mib() -> TestResult {
    // The gate reads the engine's own count of the bytes it uses, which did not differ
    // between macOS and Linux when both were last read. The peak sample, with card 19's
    // 250-country menu open, is 20,196,464 bytes; 21 MiB leaves 1,823,632 (8.3%) of
    // headroom. The allocator bytes of that sample do depend on the platform: 23,725,912
    // on macOS, and glibc hands out larger blocks for the same allocations.
    // History, in allocator bytes on macOS: 25,962,520 (SEC-14a) grew to 32,850,200 with
    // cards 18-23 under a 32 MiB gate; GALLERY-HEAP cut it to 18,576,688 (card 9 at 1,000
    // eager rows with shared styles, one shared 100,000-row source, hoisted static rows);
    // it was 19,375,432 with cards 24-28, 22,453,224 once card 42's calendar mounted
    // (PL-1), and 24,551,624, 2.4% under the old 24 MiB allocator-byte gate, when this
    // one replaced it. In engine bytes: 21,702,865 with card 49, and heap-1 cut that to
    // today's peak (absent overlays take no field, menu items, buttons and segments
    // render host elements directly, list rows and calendar days share their styles).
    gallery_presses("gallery.js", Limits::default(), Some(21 * 1024 * 1024))
}

fn gallery_next_batch(receiver: &Receiver<Output>) -> Result<Batch, Box<dyn StdError>> {
    loop {
        match receiver.recv_timeout(DEADLINE)? {
            Output::Batch(batch) => return Ok(batch),
            Output::Acknowledged(_) | Output::Ready => {}
            other => return Err(format!("gallery failed: {other:?}").into()),
        }
    }
}

/// Pins the realm's wall clock to 2026-11-17 09:30 local, the instant the gallery's
/// vitest realm uses. The engine reads `Date` from the host's wall clock and time zone
/// (no engine hook exists), while timers run on the runtime's monotonic clock. Unpinned,
/// card 42's calendar arms its midnight timer anywhere from hours to a second away:
/// near midnight it would hold back a heap answer and, once it fired, commit a stray
/// new-day batch into the presses. Pinned, every `new Date()` reads 09:30, so the
/// timer is armed at least 13 hours off (14.5, or one hour less or more across a
/// daylight-saving change) whatever the time of day: far beyond the heap request's
/// horizon and the test's length. `Date.now` and `Date()` are pinned too; arguments,
/// `Date.UTC`, `Date.parse` and the prototype are the engine's. The leading directive
/// keeps the bundle strict, as its own `"use strict"` stops being the first statement.
const PINNED_DATE: &str = r#""use strict";{
  const EngineDate = Date;
  const pinned = new EngineDate(2026, 10, 17, 9, 30).getTime();
  function PinnedDate(...parts) {
    if (new.target === undefined) return new EngineDate(pinned).toString();
    return Reflect.construct(EngineDate, parts.length > 0 ? parts : [pinned], new.target);
  }
  PinnedDate.prototype = EngineDate.prototype;
  PinnedDate.now = () => pinned;
  PinnedDate.UTC = EngineDate.UTC;
  PinnedDate.parse = EngineDate.parse;
  globalThis.Date = PinnedDate;
}
"#;

#[test]
fn the_pinned_date_arms_the_midnight_timer_hours_off_at_any_time_of_day() -> TestResult {
    // The calendar's own expression for the delay to the next local midnight.
    let outputs = evaluate(&format!(
        "{PINNED_DATE}const now = new Date();
        const midnight = new Date(now.getFullYear(), now.getMonth(), now.getDate() + 1);
        const hours = (midnight.getTime() - now.getTime()) / 3600000;
        console.log([Date.now() === now.getTime(), typeof Date(), now instanceof Date,
          now.getFullYear(), now.getMonth(), now.getDate(), now.getHours(),
          now.getMinutes(), hours >= 13.5 && hours <= 15.5].join(' '));"
    ))?;
    assert_eq!(
        console_text(&outputs),
        ["true string true 2026 10 17 9 30 true"],
        "{outputs:?}"
    );
    Ok(())
}

fn gallery_presses(bundle: &str, limits: Limits, heap_bound: Option<usize>) -> TestResult {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../examples/gallery/dist")
        .join(bundle);
    let source = std::fs::read_to_string(path)?;
    let mut config = options(&format!("{PINNED_DATE}{source}"));
    config.limits = limits;
    config.startup.roots = vec![NodeId::new(0)?];
    let (sender, receiver) = mpsc::channel();
    // Card 47 reads the notification permission and sends listen on mount. Native
    // answers both as a runner outside a .app does, so listen stays silent and the card
    // commits one batch that says unavailable.
    let handle = spawn(config, move |output| match output {
        Output::NotificationRequest { reply, .. } => {
            reply.complete(Err(HostApiError::Unavailable)).unwrap();
        }
        output => {
            let _ = sender.send(output);
        }
    })?;
    let result = (|| -> TestResult {
        let first = gallery_next_batch(&receiver)?;
        let permission = gallery_next_batch(&receiver)?;
        assert!(
            permission
                .ops
                .iter()
                .any(|op| matches!(op, Op::Text { text, .. } if text == "Permission: unavailable")),
            "card 47 did not show its unavailable permission: {permission:?}"
        );
        // Card 42's inline calendar is mounted from the start, with its midnight timer.
        let calendar = gallery_label(&first, "Day")?;
        assert!(
            first.ops.iter().any(|op| matches!(
                op,
                Op::Create { id, kind: Kind::View(props) }
                    if *id == calendar
                        && props.accessibility.as_ref().and_then(|value| value.role)
                            == Some(dekto_core::AccessibilityRole::Grid)
            )),
            "card 42's Day calendar is not a mounted grid"
        );
        let check_heap = || -> TestResult {
            let usage = handle.collected_heap()?.recv_timeout(DEADLINE)?;
            eprintln!(
                "{bundle} retained: {} engine bytes, {} allocator bytes",
                usage.memory_used_size, usage.malloc_size
            );
            if let Some(bound) = heap_bound {
                assert!(
                    usize::try_from(usage.memory_used_size)? < bound,
                    "{usage:?}"
                );
            }
            Ok(())
        };
        check_heap()?;
        let button = first
            .ops
            .iter()
            .find_map(|op| match op {
                Op::Create {
                    id,
                    kind: Kind::View(props),
                } if props.press => Some(*id),
                _ => None,
            })
            .ok_or("missing gallery button")?;
        // No forced collection between presses: retain the normal engine GC policy.
        for _ in 0..20 {
            handle.event(Event {
                node: button,
                kind: EventKind::Press,
            })?;
            let batch = gallery_next_batch(&receiver)?;
            assert!(!batch.ops.is_empty());
        }
        check_heap()?;
        check_gallery_window(&handle, &receiver, &first)?;
        check_heap()?;
        check_gallery_sections(&handle, &receiver, &first)?;
        check_heap()?;
        check_gallery_menus(&handle, &receiver, &first, &check_heap)?;
        check_heap()?;
        check_gallery_pickers(&handle, &receiver, &first, &check_heap)?;
        check_heap()?;
        check_gallery_progress(&handle, &receiver, &first)?;
        check_heap()
    })();
    handle.shutdown();
    handle.join()?;
    result?;
    let remaining: Vec<_> = receiver.try_iter().collect();
    assert!(
        matches!(
            remaining.as_slice(),
            [Output::Stopped(StopReason::Shutdown)]
        ),
        "{remaining:?}"
    );
    Ok(())
}

/// Exercises the showcase's logical tail, which is absent from the initial reservoir.
fn check_gallery_window(handle: &Handle, receiver: &Receiver<Output>, first: &Batch) -> TestResult {
    let rows = first
        .ops
        .iter()
        .find_map(|op| match op {
            Op::ListRows(rows) if rows.count() == 100_000 => Some(rows),
            _ => None,
        })
        .ok_or("missing 100,000-row windowed gallery list")?;
    assert_eq!(
        rows.mounted(),
        &[dekto_core::ListRun {
            start: 0,
            count: 10
        }]
    );
    handle.event(Event {
        node: rows.id(),
        kind: EventKind::ListRange(dekto_core::ListRange::new(
            rows.revision(),
            99_990,
            100_000,
            None,
        )?),
    })?;
    let batch = gallery_next_batch(receiver)?;
    assert!(batch.ops.iter().any(|op| matches!(op,
        Op::ListRows(rows) if rows.count() == 100_000
            && rows.mounted() == [dekto_core::ListRun { start: 99_990, count: 10 }]
    )));
    let button = batch
        .ops
        .iter()
        .find_map(|op| match op {
            Op::Create {
                id,
                kind: Kind::View(props),
            } if props.press => {
                assert!(!props.hover_style.is_empty());
                assert!(!props.focus_style.is_empty());
                Some(*id)
            }
            _ => None,
        })
        .ok_or("missing requested gallery row press target")?;
    handle.event(Event {
        node: button,
        kind: EventKind::Press,
    })?;
    let pressed = gallery_next_batch(receiver)?;
    assert!(
        pressed.ops.iter().any(|op| matches!(op,
            Op::Text { text, .. } if text == "Last pressed row: 99991"
        )),
        "{pressed:?}"
    );
    Ok(())
}

/// Rows of the gallery `SectionList`: 200 sections of a header, 50 items and a footer.
const GALLERY_SECTION_ROWS: u32 = 200 * 52;

/// Logical row of section 150's header, the first row of that section.
const GALLERY_SECTION_150_HEADER: u32 = 149 * 52;

/// Mounts a far window of the `SectionList` card and presses a row under its pinned header.
fn check_gallery_sections(
    handle: &Handle,
    receiver: &Receiver<Output>,
    first: &Batch,
) -> TestResult {
    let rows = first
        .ops
        .iter()
        .find_map(|op| match op {
            Op::ListRows(rows) if rows.count() == GALLERY_SECTION_ROWS => Some(rows),
            _ => None,
        })
        .ok_or("missing 10,400-row windowed gallery SectionList")?;
    assert_eq!(
        rows.mounted(),
        &[dekto_core::ListRun {
            start: 0,
            count: 10
        }]
    );
    let start = GALLERY_SECTION_150_HEADER + 12;
    handle.event(Event {
        node: rows.id(),
        kind: EventKind::ListRange(dekto_core::ListRange::new(
            rows.revision(),
            start,
            start + 20,
            None,
        )?),
    })?;
    let batch = gallery_next_batch(receiver)?;
    // The governing header mounts as its own one-row run ahead of the range.
    assert!(
        batch.ops.iter().any(|op| matches!(op,
            Op::ListRows(rows) if rows.count() == GALLERY_SECTION_ROWS
                && rows.mounted() == [
                    dekto_core::ListRun { start: GALLERY_SECTION_150_HEADER, count: 1 },
                    dekto_core::ListRun { start, count: 20 },
                ]
        )),
        "{batch:?}"
    );
    assert!(batch.ops.iter().any(|op| matches!(op,
        Op::Create { kind: Kind::Raw(text), .. } if text == "Section 150"
    )));
    let target = batch
        .ops
        .iter()
        .find_map(|op| match op {
            Op::Create {
                id,
                kind: Kind::View(props),
            } if props.press => Some(*id),
            _ => None,
        })
        .ok_or("missing SectionList press target")?;
    handle.event(Event {
        node: target,
        kind: EventKind::Press,
    })?;
    let pressed = gallery_next_batch(receiver)?;
    assert!(
        pressed.ops.iter().any(|op| matches!(op,
            Op::Text { text, .. } if text.starts_with("last pressed: Section 150 ")
        )),
        "{pressed:?}"
    );
    Ok(())
}

fn gallery_label(batch: &Batch, label: &str) -> Result<NodeId, Box<dyn StdError>> {
    batch
        .ops
        .iter()
        .find_map(|operation| match operation {
            Op::Create {
                id,
                kind: Kind::View(props) | Kind::Text(props),
            } if props.accessibility.as_ref().and_then(|value| {
                value
                    .label
                    .as_ref()
                    .map(dekto_core::AccessibilityText::as_str)
            }) == Some(label) =>
            {
                Some(*id)
            }
            _ => None,
        })
        .ok_or_else(|| format!("missing gallery control: {label}").into())
}

fn gallery_menu_item(batch: &Batch, title: &str) -> Result<NodeId, Box<dyn StdError>> {
    let raw = batch
        .ops
        .iter()
        .find_map(|operation| match operation {
            Op::Create {
                id,
                kind: Kind::Raw(text),
            } if text == title => Some(*id),
            _ => None,
        })
        .ok_or("missing menu title")?;
    let parent = |child| {
        batch
            .ops
            .iter()
            .find_map(|operation| match operation {
                Op::Append {
                    parent,
                    child: appended,
                } if *appended == child => Some(*parent),
                _ => None,
            })
            .ok_or("missing menu title parent")
    };
    Ok(parent(parent(raw)?)?)
}

fn gallery_press(
    handle: &Handle,
    receiver: &Receiver<Output>,
    node: NodeId,
) -> Result<Batch, Box<dyn StdError>> {
    handle.event(Event {
        node,
        kind: EventKind::Press,
    })?;
    gallery_next_batch(receiver)
}

fn gallery_action(batch: &Batch, label: &str) {
    assert!(
        batch.ops.iter().any(|operation| matches!(operation,
            Op::Text { text, .. } if text.starts_with(&format!("last action: {label} ·"))
        )),
        "{batch:?}"
    );
}

/// Real bundle interactions cover lazy rows, controlled state and both portal levels.
fn check_gallery_menus(
    handle: &Handle,
    receiver: &Receiver<Output>,
    first: &Batch,
    check_heap: &impl Fn() -> TestResult,
) -> TestResult {
    use dekto_core::{Checked, Finite, Layer, WindowPoint};
    let opened = gallery_press(handle, receiver, gallery_label(first, "File")?)?;
    assert!(opened.ops.iter().any(|operation| matches!(operation,
        Op::Create { kind: Kind::View(props), .. } if !props.focusable && props.accessibility.as_ref().is_some_and(|value| value.state.disabled)
    )));
    let selected = gallery_press(handle, receiver, gallery_menu_item(&opened, "Save")?)?;
    gallery_action(&selected, "Save");
    assert!(
        selected
            .ops
            .iter()
            .any(|operation| matches!(operation, Op::Destroy { .. }))
    );
    let view = gallery_label(first, "View")?;
    let opened = gallery_press(handle, receiver, view)?;
    let changed = gallery_press(
        handle,
        receiver,
        gallery_menu_item(&opened, "Show sidebar")?,
    )?;
    gallery_action(&changed, "Sidebar off");
    let opened = gallery_press(handle, receiver, view)?;
    let checkbox = gallery_menu_item(&opened, "Show sidebar")?;
    assert!(opened.ops.iter().any(|operation| matches!(operation,
        Op::Create { id, kind: Kind::View(props) } if *id == checkbox && props.accessibility.as_ref().is_some_and(|value| value.state.checked == Some(Checked::False))
    )));
    gallery_action(
        &gallery_press(handle, receiver, gallery_menu_item(&opened, "Compact")?)?,
        "Density Compact",
    );
    let opened = gallery_press(handle, receiver, gallery_label(first, "64 commands")?)?;
    check_heap()?;
    assert_eq!(
        opened
            .ops
            .iter()
            .filter(|operation| matches!(operation,
                Op::Create { kind: Kind::View(props), .. } if props.press
            ))
            .count(),
        64
    );
    gallery_action(
        &gallery_press(handle, receiver, gallery_menu_item(&opened, "Save as")?)?,
        "Save as",
    );
    for (label, action) in [
        ("Context menu area", "Context area opened"),
        ("Context menu text span", "Text span opened"),
    ] {
        handle.event(Event {
            node: gallery_label(first, label)?,
            kind: EventKind::ContextMenu(WindowPoint {
                x: Finite::new(620.0)?,
                y: Finite::new(460.0)?,
            }),
        })?;
        let opened = gallery_next_batch(receiver)?;
        gallery_action(&opened, action);
        assert!(opened.ops.iter().any(|operation| matches!(operation,
            Op::Create { kind: Kind::View(props), .. } if matches!(props.layer.as_deref(), Some(Layer::Popover(layer)) if matches!(layer.anchor, dekto_core::PopoverAnchor::Point(_)))
        )));
        gallery_action(
            &gallery_press(
                handle,
                receiver,
                gallery_menu_item(&opened, "Inspect target")?,
            )?,
            "Inspect target",
        );
    }
    let opened = gallery_press(
        handle,
        receiver,
        gallery_label(first, "Menu companion colour")?,
    )?;
    gallery_action(
        &gallery_press(handle, receiver, gallery_menu_item(&opened, "Green")?)?,
        "Colour green",
    );
    let dialog = gallery_press(handle, receiver, gallery_label(first, "Open menu dialog")?)?;
    let opened = gallery_press(handle, receiver, gallery_label(&dialog, "Dialog actions")?)?;
    gallery_action(
        &gallery_press(
            handle,
            receiver,
            gallery_menu_item(&opened, "Apply in dialog")?,
        )?,
        "Apply in dialog",
    );
    gallery_action(
        &gallery_press(
            handle,
            receiver,
            gallery_label(&dialog, "Close menu dialog")?,
        )?,
        "Close menu dialog",
    );
    Ok(())
}

/// The numeric value a `ProgressBar` track declares, from its create or patch op.
fn progress_value(accessibility: Option<&dekto_core::Accessibility>) -> Option<f64> {
    use dekto_core::AccessibilityRole;
    accessibility
        .filter(|declared| declared.role == Some(AccessibilityRole::ProgressBar))
        .and_then(|declared| declared.value.as_ref())
        .filter(|value| value.min() == Some(0.0) && value.max() == Some(1.0))
        .and_then(|value| value.now())
}

/// The card's two bars mount as numeric progress semantics and each press clamps,
/// patches and wraps them in one batch.
fn check_gallery_progress(
    handle: &Handle,
    receiver: &Receiver<Output>,
    first: &Batch,
) -> TestResult {
    use dekto_core::Patch;
    let download = gallery_label(first, "Download progress")?;
    let remaining = gallery_label(first, "Remaining progress")?;
    let created = |node: NodeId| {
        first.ops.iter().find_map(|operation| match operation {
            Op::Create {
                id,
                kind: Kind::View(props),
            } if *id == node => progress_value(props.accessibility.as_deref()),
            _ => None,
        })
    };
    assert_eq!(created(download), Some(0.4));
    assert_eq!(created(remaining), Some(0.6));
    let advance = gallery_label(first, "Advance progress")?;
    // 1.0000001 clamps to a full bar and its complement to an empty one, then wraps.
    for (now, rest) in [(1.0, 0.0), (0.0, 1.0), (0.4, 0.6)] {
        let batch = gallery_press(handle, receiver, advance)?;
        let patched = |node: NodeId| {
            batch.ops.iter().find_map(|operation| match operation {
                Op::Patch { id, props } if *id == node => match props.accessibility.as_deref() {
                    Some(Patch::Set(declared)) => progress_value(Some(declared)),
                    _ => None,
                },
                _ => None,
            })
        };
        assert_eq!(patched(download), Some(now), "{batch:?}");
        assert_eq!(patched(remaining), Some(rest), "{batch:?}");
    }
    Ok(())
}

/// Every specimen uses the real gallery bundle and controlled selection callbacks.
fn check_gallery_pickers(
    handle: &Handle,
    receiver: &Receiver<Output>,
    first: &Batch,
    check_heap: &impl Fn() -> TestResult,
) -> TestResult {
    use dekto_core::{AccessibilityRole, Layer, PopoverInitialFocus};
    let disabled = gallery_label(first, "Disabled size")?;
    assert!(first.ops.iter().any(|operation| matches!(operation,
        Op::Create { id, kind: Kind::View(props) } if *id == disabled && !props.press && !props.focusable && props.accessibility.as_ref().is_some_and(|value| value.state.disabled)
    )));
    for (label, expected) in [("Size", "Medium"), ("Optional size", "Choose a size")] {
        let target = gallery_label(first, label)?;
        assert!(first.ops.iter().any(|operation| matches!(operation,
            Op::Create { id, kind: Kind::View(props) } if *id == target && props.accessibility.as_ref().is_some_and(|value| value.role == Some(AccessibilityRole::ComboBox) && value.value.as_ref().and_then(|value| value.as_text().map(dekto_core::AccessibilityText::as_str)) == Some(expected))
        )));
    }
    for (label, choice, line, count) in [
        ("Size", "Small", "selected: size Small", 3),
        ("Optional size", "Small", "selected: optional Small", 3),
        ("Country", "Kosovo", "selected: country Kosovo", 250),
        ("List size First row", "Small", "selected: list Small", 3),
    ] {
        let trigger = gallery_label(first, label)?;
        let opened = gallery_press(handle, receiver, trigger)?;
        assert_eq!(opened.ops.iter().filter(|operation| matches!(operation,
            Op::Create { kind: Kind::View(props), .. } if props.accessibility.as_ref().is_some_and(|value| value.role == Some(AccessibilityRole::MenuItemRadio))
        )).count(), count);
        assert!(opened.ops.iter().any(|operation| matches!(operation,
            Op::Create { kind: Kind::View(props), .. } if matches!(props.layer.as_deref(), Some(Layer::Popover(layer)) if layer.initial_focus == PopoverInitialFocus::Checked)
        )));
        check_heap()?;
        let selected = gallery_press(handle, receiver, gallery_menu_item(&opened, choice)?)?;
        assert!(
            selected
                .ops
                .iter()
                .any(|operation| matches!(operation, Op::Text {text, ..} if text == line))
        );
        assert!(
            selected
                .ops
                .iter()
                .any(|operation| matches!(operation, Op::Destroy { .. }))
        );
        // Reopening then cancelling must preserve the controlled value.
        let reopened = gallery_press(handle, receiver, trigger)?;
        let layer = reopened
            .ops
            .iter()
            .find_map(|operation| match operation {
                Op::Create {
                    id,
                    kind: Kind::View(props),
                } if props.layer.is_some() => Some(*id),
                _ => None,
            })
            .ok_or("missing Picker layer")?;
        handle.event(Event {
            node: layer,
            kind: EventKind::RequestClose,
        })?;
        let closed = gallery_next_batch(receiver)?;
        assert!(
            !closed
                .ops
                .iter()
                .any(|operation| matches!(operation, Op::Text { .. }))
        );
    }
    let dialog = gallery_press(
        handle,
        receiver,
        gallery_label(first, "Open picker dialog")?,
    )?;
    let opened = gallery_press(handle, receiver, gallery_label(&dialog, "Dialog size")?)?;
    let selected = gallery_press(handle, receiver, gallery_menu_item(&opened, "Small")?)?;
    assert!(selected.ops.iter().any(
        |operation| matches!(operation, Op::Text {text, ..} if text == "selected: dialog Small")
    ));
    gallery_press(
        handle,
        receiver,
        gallery_label(&dialog, "Close picker dialog")?,
    )?;
    Ok(())
}

/// Observational `QuickJS` benchmark; timing has no assertion so CI remains deterministic.
#[test]
#[ignore = "release-only observational Picker re-render measurement"]
fn closed_picker_quickjs_rerender_benchmark() -> TestResult {
    // Stable children are the memoised path; fresh ones are an equal array with a new
    // identity, so every render parses all 1,000 items again.
    for fresh in [false, true] {
        let (median, p95, samples) = closed_picker_rerender_samples(fresh)?;
        let children = if fresh { "fresh" } else { "stable" };
        eprintln!(
            "closed Picker, 1000 {children} children, QuickJS body median_ms={median} p95_ms={p95} samples={samples}"
        );
    }
    Ok(())
}

/// Median, p95 and count of 200 closed Picker body timings after 20 warm-ups.
fn closed_picker_rerender_samples(fresh: bool) -> Result<(f64, f64, usize), Box<dyn StdError>> {
    let entry = r"
import {createElement as h, useState} from 'react';
import {createRoot, Pressable} from './src/renderer.ts';
import {Picker} from './src/picker.ts';
const children = Array.from({length:1000}, (_, index) => h(Picker.Item, {key:index, label:`Choice ${index}`, value:index}));
function App() {
  const [tick, setTick] = useState(0);
  // The copy is outside the timed region: only its new identity matters.
  const items = FRESH ? children.slice() : children;
  const start = performance.now();
  const picker = Picker({children:items, selectedValue:999, accessibilityLabel:'Bench Picker'});
  console.log('picker-ms:' + (performance.now() - start));
  return h(Pressable, {accessibilityLabel:'Rerender Picker', onPress:() => setTick(tick+1)}, picker);
}
createRoot(0).render(h(App));
"
    .replace("FRESH", if fresh { "true" } else { "false" });
    let source = bundle_app(entry.as_bytes())?;
    let mut config = options(&source);
    config.startup.roots = vec![NodeId::new(0)?];
    let (sender, receiver) = mpsc::channel();
    let handle = spawn(config, move |output| {
        let _ = sender.send(output);
    })?;
    let result = (|| -> Result<(f64, f64, usize), Box<dyn StdError>> {
        let first = loop {
            match receiver.recv_timeout(DEADLINE)? {
                Output::Batch(batch) => break batch,
                Output::Ready | Output::Acknowledged(_) | Output::Console { .. } => {}
                other => return Err(format!("Picker mount failed: {other:?}").into()),
            }
        };
        let button = gallery_label(&first, "Rerender Picker")?;
        let mut samples = Vec::new();
        for sample in 0..220 {
            handle.event(Event {
                node: button,
                kind: EventKind::Press,
            })?;
            loop {
                match receiver.recv_timeout(DEADLINE)? {
                    Output::Console { text, .. } if text.starts_with("picker-ms:") => {
                        if sample >= 20 {
                            samples.push(text.trim_start_matches("picker-ms:").parse::<f64>()?);
                        }
                        break;
                    }
                    Output::Ready => {}
                    other => return Err(format!("Picker benchmark failed: {other:?}").into()),
                }
            }
        }
        samples.sort_by(f64::total_cmp);
        Ok((
            *samples.get(100).ok_or("missing median sample")?,
            *samples.get(190).ok_or("missing p95 sample")?,
            samples.len(),
        ))
    })();
    handle.shutdown();
    handle.join()?;
    result
}

/// Measures the pinned engine's integer hash distribution without timing assertions.
#[test]
#[ignore = "release-only observational Map/Set integer-key measurement"]
fn integer_key_quickjs_benchmark() -> TestResult {
    let source = r"
for (const collection of ['Map', 'Set']) {
  for (const offset of [0, 65536, 1048576]) {
    for (const strings of [false, true]) {
      for (const count of [1000, 10000, 100000, 1000000]) {
        const keys = Array.from({length:count}, (_, index) => strings ? String(offset+index) : offset+index);
        const entries = collection === 'Map' ? new Map() : new Set();
        let stopped = false;
        for (const phase of ['insert', 'get', 'delete']) {
          const start = performance.now();
          let completed = 0;
          let checksum = 0;
          for (; completed<count; completed++) {
            const key = keys[completed];
            if (phase === 'insert') {
              if (collection === 'Map') entries.set(key, completed); else entries.add(key);
            } else if (phase === 'get') {
              checksum += collection === 'Map' ? entries.get(key) : entries.has(key);
            } else entries.delete(key);
            if ((completed & 255) === 255 && performance.now()-start >= 5000) { completed++; stopped=true; break; }
          }
          console.log(JSON.stringify({collection,offset,strings,count,phase,completed,ms:performance.now()-start,checksum,stopped}));
          if (stopped) break;
        }
      }
    }
  }
}
console.log('intkey-done');
";
    let mut config = options(source);
    // One million retained string keys deliberately exceeds the normal app budget.
    config.limits.memory_bytes = 512 * 1024 * 1024;
    let (sender, receiver) = mpsc::channel();
    let handle = spawn(config, move |output| {
        let _ = sender.send(output);
    })?;
    let result = (|| -> TestResult {
        loop {
            match receiver.recv_timeout(DEADLINE)? {
                Output::Console { text, .. } if text == "intkey-done" => return Ok(()),
                Output::Console { text, .. } => eprintln!("{text}"),
                Output::Ready => {}
                other => return Err(format!("integer key benchmark failed: {other:?}").into()),
            }
        }
    })();
    handle.shutdown();
    handle.join()?;
    result
}

/// Times the sibling shape from scripts/benchmark.mjs at the emitter boundary.
#[test]
#[ignore = "release-only observational emitter create/destroy measurement"]
fn integer_key_emitter_quickjs_benchmark() -> TestResult {
    let source = bundle_app(br"
import {createEmitter} from './src/op-emitter.ts';
import {makeElement, makeRaw, link} from './src/shadow-tree.ts';
for (let sample=0; sample<7; sample++) {
  let ops=0;
  const emitter=createEmitter({commit:batch=>{ops+=batch.ops.length}}, error=>{throw error}, ()=>false);
  const root={type:'Root',id:0,first:null,last:null};
  const parent=makeElement('View',{});
  for (let index=0; index<10000; index++) {
    const row=makeElement('View',{});
    const text=makeElement('Text',{});
    link(text,makeRaw(String(index))); link(row,text); link(parent,row);
  }
  let start=performance.now();
  emitter.place(root,parent); emitter.flush();
  console.log(JSON.stringify({sample,phase:'create',ms:performance.now()-start,ops}));
  ops=0; start=performance.now();
  emitter.remove(root,parent); emitter.flush();
  console.log(JSON.stringify({sample,phase:'destroy',ms:performance.now()-start,ops}));
}
console.log('emitter-done');
")?;
    for output in evaluate(&source)? {
        match output {
            Output::Console { text, .. } => eprintln!("{text}"),
            Output::Stopped(StopReason::Shutdown) => {}
            Output::Exception { .. } | Output::Stopped(_) => {
                return Err(format!("emitter benchmark failed: {output:?}").into());
            }
            _ => {}
        }
    }
    Ok(())
}
