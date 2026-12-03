//! What an uncaught failure of the app's JavaScript does to its session: an unhandled
//! rejection is reported and the app goes on; an uncaught exception stops it, and the
//! window of a process that runs it alone says so over its last frame.
use super::{
    Printed, TestResult,
    reports::{bundle, watched},
    stage::{Single, Stage, WATCHDOG},
};
use crate::{Outcome, observer::Line};
use dekto_core::NodeId;
use dekto_gpui::headless::PaintedBounds;
use dekto_js::Output;
use std::sync::atomic::Ordering;

/// A 100 × 100 pressable box, node 65,536, mounted from a later task.
const MOUNT_LATER: &str = "setTimeout(()=>{__dekto.commit({version:__dekto.startup.version,ops:[
    {op:'create',id:65536,kind:{view:{press:true,style:{width:{points:100},height:{points:100}}}}},
    {op:'append',parent:0,child:65536}]});console.log('mounted');});";

/// Logs the kind of every event, and copies `pressed` to the clipboard on each.
const LISTEN: &str = "__dekto.listen({event(e){console.log(e.kind);
    __dekto.clipboard({root:0,op:'set_string',text:'pressed'})
        .then(()=>console.log('copied'),(error)=>console.log('refused '+error.code));},fatal(){}});";

/// Whether the session that has the window is failed.
fn failed(stage: &Stage) -> bool {
    stage
        .sessions
        .borrow()
        .current
        .as_ref()
        .expect("a session has the window")
        .borrow()
        .outputs
        .failed
        .load(Ordering::Acquire)
}

#[test]
fn an_unhandled_rejection_is_reported_and_later_commits_and_events_still_apply() -> TestResult {
    let mut stage = Stage::open()?;
    let app = stage.load(&format!(
        "{LISTEN}Promise.reject(Error('nobody caught it'));{MOUNT_LATER}"
    ));
    stage.wait(app, "exception: nobody caught it (rejection true)");
    stage.wait(app, "log: mounted");
    assert!(!failed(&stage), "a rejection does not fail the session");
    stage.native.settle();
    assert_eq!(stage.nodes(), Some(2), "the later commit applied");
    assert!(stage.native.click_node(NodeId::new(65_536)?));
    stage.wait(app, "log: press");
    stage.wait(app, "log: copied");
    assert_eq!(stage.native.clipboard().as_deref(), Some("pressed"));
    assert_eq!(stage.quit(), Outcome::Success);
    Ok(())
}

#[test]
fn a_host_request_nobody_awaits_rejects_without_ending_the_app() -> TestResult {
    let mut stage = Stage::open()?;
    // The read is refused natively (`permission_denied`) on a later task, so its
    // rejection is reported after the box is mounted.
    let app = stage.load(&format!(
        "{LISTEN}{MOUNT_LATER}__dekto.clipboard({{root:0,op:'get_string'}});"
    ));
    stage.wait(app, "log: mounted");
    stage.wait(
        app,
        "exception: host API: permission_denied (rejection true)",
    );
    assert!(!failed(&stage), "a rejection does not fail the session");
    assert_eq!(stage.nodes(), Some(2));
    // The clipboard slot is free again and the session's host requests still run.
    assert!(stage.native.click_node(NodeId::new(65_536)?));
    stage.wait(app, "log: press");
    stage.wait(app, "log: copied");
    assert_eq!(stage.native.clipboard().as_deref(), Some("pressed"));
    assert_eq!(stage.quit(), Outcome::Success);
    Ok(())
}

#[test]
fn a_throw_in_a_promise_callback_rejects_its_promise_and_the_app_goes_on() -> TestResult {
    let mut stage = Stage::open()?;
    let app = stage.load(&format!(
        "{LISTEN}Promise.resolve().then(()=>{{throw Error('in then');}});{MOUNT_LATER}"
    ));
    stage.wait(app, "exception: in then (rejection true)");
    stage.wait(app, "log: mounted");
    assert!(
        !failed(&stage),
        "the promise rejected; nothing escaped a task"
    );
    stage.native.settle();
    assert_eq!(stage.nodes(), Some(2));
    assert_eq!(stage.quit(), Outcome::Success);
    Ok(())
}

/// A 100 × 100 box, node 65,536, mounted by the script itself.
pub(super) const MOUNT: &str = "__dekto.commit({version:__dekto.startup.version,ops:[
    {op:'create',id:65536,kind:{view:{style:{width:{points:100},height:{points:100}}}}},
    {op:'append',parent:0,child:65536}]});";

pub(super) fn exception(output: &Output) -> bool {
    matches!(output, Output::Exception { .. })
}

/// Whether the first line printed starts with `prefix`, on standard error.
fn printed_first(printed: &Printed, prefix: &str) -> bool {
    let lines = printed.0.lock().unwrap();
    matches!(lines.first(), Some(Line::Error(text)) if text.starts_with(prefix))
}

/// Whether `notice` lies inside the 640 × 480 test window and has room for its text.
pub(super) fn inside_the_window(notice: PaintedBounds) -> bool {
    notice.x >= 0.0
        && notice.y >= 0.0
        && notice.x + notice.width <= 640.0
        && notice.y + notice.height <= 480.0
        && notice.width > 40.0
        && notice.height > 24.0
}

#[test]
fn a_timer_that_throws_stops_the_app_and_its_window_says_so_over_the_last_frame() -> TestResult {
    let process = watched(exception);
    let source = format!("{MOUNT}setTimeout(()=>{{throw Error('in a timer');}});");
    let mut single = Single::open(process.settings, bundle(&source), None)?;
    process.signals.recv_timeout(WATCHDOG)?;
    single.native.settle();
    let notice = single
        .native
        .stop_notice()
        .ok_or("the window does not say the app stopped")?;
    assert!(inside_the_window(notice), "{notice:?}");
    // The frame stays under it.
    assert_eq!(single.native.inspect(|tree| tree.nodes().count()), Some(2));
    assert!(printed_first(&process.printed, "[exception] in a timer\n"));
    assert_eq!(single.close(), Outcome::Failed);
    Ok(())
}

#[test]
fn an_app_that_throws_before_it_shows_anything_says_so_in_its_empty_window() -> TestResult {
    let process = watched(exception);
    let mut single = Single::open(process.settings, bundle("throw Error('at once');"), None)?;
    process.signals.recv_timeout(WATCHDOG)?;
    single.native.settle();
    assert_eq!(single.native.inspect(|tree| tree.nodes().count()), Some(1));
    let notice = single
        .native
        .stop_notice()
        .ok_or("the window does not say the app stopped")?;
    assert!(inside_the_window(notice), "{notice:?}");
    assert_eq!(single.close(), Outcome::Failed);
    Ok(())
}

#[test]
fn an_app_whose_rejection_nobody_handles_shows_no_notice_and_succeeds() -> TestResult {
    let process = watched(exception);
    let source = format!("{MOUNT}Promise.reject(Error('nobody'));");
    let mut single = Single::open(process.settings, bundle(&source), None)?;
    process.signals.recv_timeout(WATCHDOG)?;
    single.native.settle();
    assert_eq!(single.native.stop_notice(), None);
    assert_eq!(single.close(), Outcome::Success);
    Ok(())
}

#[test]
fn under_dekto_dev_an_exception_shows_no_notice_as_the_error_screen_follows() -> TestResult {
    let mut stage = Stage::open()?;
    let app = stage.load(&format!(
        "{MOUNT}setTimeout(()=>{{throw Error('later');}});"
    ));
    stage.wait(app, "exception: later (rejection false)");
    stage.native.settle();
    assert_eq!(stage.nodes(), Some(2));
    assert_eq!(stage.native.stop_notice(), None);
    assert_eq!(stage.quit(), Outcome::Success);
    Ok(())
}
