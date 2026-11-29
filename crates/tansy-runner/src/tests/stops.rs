//! Every way the app's JavaScript stops, besides an uncaught exception
//! ([`super::uncaught`]): the window of a process that runs one bundle says so over its
//! last frame, and under `tansy dev` it does not, as the error screen follows. A React
//! render error that no boundary catches stops a production app as an exception does.
use super::{
    Printed, TestResult,
    reports::{bundle, no_engine, stopped, watched},
    stage::{Single, Stage, WATCHDOG},
    test_app,
    uncaught::{MOUNT, exception, inside_the_window},
};
use crate::{
    Bundle, Outcome, SessionNumber,
    observer::Line,
    session::{Scope, Session, Settings},
};
use std::{error::Error, sync::Arc};
use tansy_gpui::headless::{Headless, PaintedBounds};
use tansy_js::{Output, StopReason};

/// Appends node 65,536 to the root a second time: the window rejects the batch.
pub(super) const REJECTED: &str = "__tansy.commit({version:__tansy.startup.version,ops:[
    {op:'append',parent:0,child:65536}]});";

/// A batch the engine cannot decode, so JS stops before the window sees it.
const UNDECODABLE: &str = "try{__tansy.commit({bad:true})}catch{}";

/// What the window shows once, for each count of `rounds` in turn, the process's JS
/// thread has given that many picked outputs and the main thread has settled, and how
/// the process then ends.
#[derive(Debug)]
struct Shown {
    notice: Option<PaintedBounds>,
    nodes: Option<usize>,
    outcome: Outcome,
}

fn shown(
    bundle: Bundle,
    limits: &tansy_js::Limits,
    picked: fn(&Output) -> bool,
    rounds: &[usize],
) -> Result<Shown, Box<dyn Error>> {
    let mut process = watched(picked);
    process.settings.limits = limits.clone();
    let mut single = Single::open(process.settings, bundle, None)?;
    for &signals in rounds {
        for _ in 0..signals {
            process.signals.recv_timeout(WATCHDOG)?;
        }
        single.native.settle();
    }
    let notice = single.native.stop_notice();
    let nodes = single.native.inspect(|tree| tree.nodes().count());
    Ok(Shown {
        notice,
        nodes,
        outcome: single.close(),
    })
}

/// Asserts that the window says the app stopped over a frame of `nodes` nodes, and
/// that the process failed.
fn assert_announced(shown: &Shown, nodes: usize) {
    let notice = shown.notice.expect("the window says the app stopped");
    assert!(inside_the_window(notice), "{shown:?}");
    assert_eq!(shown.nodes, Some(nodes), "the frame stays under the notice");
    assert_eq!(shown.outcome, Outcome::Failed);
}

#[test]
fn a_batch_the_engine_cannot_decode_stops_the_app_and_its_window_says_so() -> TestResult {
    let source = format!("{MOUNT}{UNDECODABLE}");
    let shown = shown(bundle(&source), &tansy_js::Limits::default(), stopped, &[1])?;
    assert_announced(&shown, 2);
    Ok(())
}

#[test]
fn a_protocol_version_the_engine_does_not_speak_says_so_in_the_empty_window() -> TestResult {
    // Caught, so that no exception stops the app first.
    let source = Bundle::of("try{__tansy.acknowledge({version:2})}catch{}");
    let shown = shown(source, &tansy_js::Limits::default(), stopped, &[1])?;
    assert_announced(&shown, 1);
    Ok(())
}

#[test]
fn a_heap_the_app_exhausts_stops_it_and_its_window_says_so() -> TestResult {
    let small = tansy_js::Limits {
        memory_bytes: 8 * 1024 * 1024,
        ..tansy_js::Limits::default()
    };
    let source = format!("{MOUNT}setTimeout(()=>{{const hog=[];for(;;)hog.push({{}});}});");
    let shown = shown(bundle(&source), &small, stopped, &[1])?;
    assert_announced(&shown, 2);
    Ok(())
}

#[test]
fn a_batch_the_window_rejects_stops_the_app_and_its_window_says_so() -> TestResult {
    let source = format!("{MOUNT}{REJECTED}");
    let picked = |output: &Output| matches!(output, Output::Batch(_) | Output::Stopped(_));
    // Its JS thread stops only once the window has rejected the batch.
    let shown = shown(
        bundle(&source),
        &tansy_js::Limits::default(),
        picked,
        &[2, 1],
    )?;
    assert_announced(&shown, 2);
    Ok(())
}

#[test]
fn a_rejected_batch_is_announced_by_the_window_while_its_js_never_returns() -> TestResult {
    // JS never takes the stop in: the notice comes from the main thread alone.
    let source = format!("{MOUNT}{REJECTED}for(;;){{}}");
    let batch = |output: &Output| matches!(output, Output::Batch(_));
    let shown = shown(bundle(&source), &tansy_js::Limits::default(), batch, &[2])?;
    assert_announced(&shown, 2);
    Ok(())
}

/// A session of a process that runs one bundle, whose engine is never started: the
/// test plays its JS thread.
fn alone(printed: &Arc<Printed>) -> Session {
    let settings = Settings::of(printed.clone(), false, Scope::Single);
    Session::new(SessionNumber::FIRST, &settings, None)
}

#[test]
fn a_notice_the_full_queue_refuses_is_shown_once_js_takes_the_rejection_in() -> TestResult {
    let mut native = Headless::new()?;
    let handle = native.handle();
    let session = alone(&Arc::default());
    let empty = || tansy_core::Batch {
        version: tansy_core::PROTOCOL_VERSION,
        ops: vec![],
    };
    // JS refilled the queue behind the batch the window rejected.
    while handle.submit(empty()).is_ok() {}
    session.outputs.announce_now(&handle);
    native.apply_pending()?;
    assert_eq!(native.stop_notice(), None, "the full queue refused it");
    session
        .outputs
        .received(Output::Stopped(StopReason::Apply), &handle);
    native.apply_pending()?;
    assert!(native.stop_notice().is_some());
    Ok(())
}

#[test]
fn a_notice_the_closed_window_refuses_is_reported() -> TestResult {
    let native = Headless::new()?;
    let handle = native.handle();
    handle.close_submissions();
    let printed = Arc::new(Printed::default());
    alone(&printed).outputs.announce_now(&handle);
    assert_eq!(
        *printed.0.lock().unwrap(),
        [Line::Error(
            "[warn] stop notice discarded: renderer is closed".into()
        )]
    );
    Ok(())
}

#[test]
fn an_engine_that_cannot_start_says_so_in_its_empty_window() -> TestResult {
    let mut settings = Settings::of(Arc::new(Printed::default()), false, Scope::Single);
    settings.spawn = no_engine();
    let mut single = Single::open(settings, Bundle::of(""), None)?;
    single.native.settle();
    let notice = single
        .native
        .stop_notice()
        .ok_or("the window does not say the app stopped")?;
    assert!(inside_the_window(notice), "{notice:?}");
    assert_eq!(single.native.inspect(|tree| tree.nodes().count()), Some(1));
    assert_eq!(single.close(), Outcome::Failed);
    Ok(())
}

#[test]
fn under_tansy_dev_a_stop_shows_no_notice_as_the_error_screen_follows() -> TestResult {
    for (source, stop) in [
        (UNDECODABLE, "stopped: invalid batch"),
        (REJECTED, "stopped: batch rejected"),
    ] {
        let mut stage = Stage::open()?;
        let app = stage.load(&format!("{MOUNT}{source}"));
        stage.wait(app, stop);
        stage.native.settle();
        assert_eq!(stage.native.stop_notice(), None, "{stop}");
        assert_eq!(stage.quit(), Outcome::Success);
    }
    Ok(())
}

/// The production test app of `render_error.js`, with or without its error boundary.
fn render_error(boundary: bool) -> Result<Bundle, Box<dyn Error>> {
    let source = test_app::production("render_error.js")?;
    Ok(Bundle::of(&format!(
        "globalThis.boundary = {boundary};\n{source}"
    )))
}

/// Whether a line printed to standard error starts with `prefix`.
fn printed_error(printed: &Printed, prefix: &str) -> bool {
    let lines = printed.0.lock().unwrap();
    lines
        .iter()
        .any(|line| matches!(line, Line::Error(text) if text.starts_with(prefix)))
}

#[test]
fn a_render_error_no_boundary_catches_stops_a_production_app_and_its_window_says_so() -> TestResult
{
    let process = watched(exception);
    let printed = process.printed.clone();
    let mut single = Single::open(process.settings, render_error(false)?, None)?;
    process.signals.recv_timeout(WATCHDOG)?;
    single.native.settle();
    let notice = single
        .native
        .stop_notice()
        .ok_or("the window does not say the app stopped")?;
    assert!(inside_the_window(notice), "{notice:?}");
    // React removed what the root showed before the error was thrown again.
    assert_eq!(single.native.inspect(|tree| tree.nodes().count()), Some(1));
    assert!(printed_error(&printed, "[exception] broken row\n"));
    assert_eq!(single.close(), Outcome::Failed);
    Ok(())
}

#[test]
fn a_render_error_a_boundary_catches_leaves_a_production_app_running() -> TestResult {
    let process =
        watched(|output| matches!(output, Output::Console { text, .. } if text == "shown"));
    let printed = process.printed.clone();
    let mut single = Single::open(process.settings, render_error(true)?, None)?;
    // Once for the first frame, again for the boundary's.
    process.signals.recv_timeout(WATCHDOG)?;
    process.signals.recv_timeout(WATCHDOG)?;
    single.native.settle();
    assert_eq!(single.native.stop_notice(), None);
    assert!(printed_error(&printed, "[error] Tansy React error"));
    assert!(!printed_error(&printed, "[exception]"));
    assert_eq!(single.close(), Outcome::Success);
    Ok(())
}
