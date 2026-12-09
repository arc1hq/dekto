//! Host interface 9 through the runner's session wiring: a `__dekto.dialog` request of a
//! session that has not failed reaches the window's sheet controller behind earlier
//! commits and is answered there. The production panel shows nothing until the native
//! panels of dlg-5 exist, so a request the controller lets through completes
//! `unavailable`; the controller's own refusals (`window_closed`, `busy`, `stopped`) show
//! that the request got that far. A failed session's request completes `stopped`
//! without reaching it.
use super::{TestResult, stage::Stage};
use crate::Outcome;
use std::sync::Arc;

/// Asks for a save panel on `root` and logs `code <code>` or `resolved <result>`, then
/// `answered`.
fn ask(root: u32) -> String {
    format!(
        "__dekto.dialog({{root:{root},op:'save',types:['txt']}})
           .then((result)=>console.log('resolved '+JSON.stringify(result)),
                 (error)=>console.log('code '+error.code))
           .then(()=>console.log('answered'));"
    )
}

/// What `session` logged about its dialogs, in order.
fn answers(stage: &Stage, session: u64) -> Vec<String> {
    stage
        .of(session)
        .iter()
        .filter_map(|what| what.strip_prefix("log: "))
        .filter(|line| line.starts_with("code ") || line.starts_with("resolved "))
        .map(str::to_owned)
        .collect()
}

#[test]
fn every_dialog_completes_unavailable_and_frees_the_slot() -> TestResult {
    let mut stage = Stage::open()?;
    let session = stage.load(
        "__dekto.commit({version:__dekto.startup.version,ops:[]});
         const ask = () => __dekto.dialog({root:0,op:'save',types:['txt']});
         ask()
           .catch((error)=>{console.log('first '+error.code);return ask();})
           .catch((error)=>console.log('second '+error.code));",
    );
    stage.wait(session, "log: first unavailable");
    stage.wait(session, "log: second unavailable");
    assert_eq!(stage.quit(), Outcome::Success);
    Ok(())
}

#[test]
fn a_dialog_for_a_root_with_no_open_window_completes_window_closed() -> TestResult {
    let mut stage = Stage::open()?;
    let session = stage.load(&format!(
        "__dekto.commit({{version:__dekto.startup.version,ops:[]}});{}",
        ask(7)
    ));
    stage.wait(session, "log: answered");
    assert_eq!(answers(&stage, session), ["code window_closed"]);
    assert_eq!(stage.quit(), Outcome::Success);
    Ok(())
}

#[test]
fn a_dialog_while_an_alert_is_up_completes_busy_and_one_after_it_reaches_the_panel() -> TestResult {
    let mut stage = Stage::open()?;
    let session = stage.load(&format!(
        "__dekto.commit({{version:__dekto.startup.version,ops:[]}});
         __dekto.alert({{root:0,title:'Up',buttons:[{{text:'OK'}}],level:'info'}})
           .then(()=>{{console.log('alert answered');{}}});
         {}",
        ask(0),
        ask(0)
    ));
    stage.wait(session, "log: answered");
    assert_eq!(answers(&stage, session), ["code busy"]);
    assert!(stage.native.pending_alert().is_some());
    stage.native.answer_alert("OK");
    stage.wait(session, "log: alert answered");
    stage.wait(session, "log: code unavailable");
    assert_eq!(answers(&stage, session), ["code busy", "code unavailable"]);
    assert_eq!(stage.quit(), Outcome::Success);
    Ok(())
}

#[test]
fn a_dialog_of_a_failed_session_completes_stopped_and_reaches_nothing() -> TestResult {
    let mut stage = Stage::open()?;
    let failed = stage.load(&format!(
        "setTimeout(()=>{{{}}});throw Error('early');",
        ask(0)
    ));
    stage.wait(failed, "log: answered");
    assert_eq!(answers(&stage, failed), ["code stopped"]);
    // The window still waits for the next session.
    assert_eq!(stage.nodes(), None);
    assert_eq!(stage.quit(), Outcome::Success);
    Ok(())
}

#[test]
fn a_dialog_queued_before_its_session_failed_completes_stopped() -> TestResult {
    let mut stage = Stage::open()?;
    let held = stage.engines.hold_next();
    let failed = stage.load(&format!(
        "console.log('hold');{}throw Error('late');",
        ask(0)
    ));
    held.wait();
    held.release();
    // The main thread takes the request only after the session failed.
    stage.wait_still(failed, "exception: late (rejection false)");
    stage.wait(failed, "log: answered");
    assert_eq!(answers(&stage, failed), ["code stopped"]);
    assert_eq!(stage.quit(), Outcome::Success);
    Ok(())
}

#[test]
fn the_window_shares_the_file_table_its_runner_session_keeps() -> TestResult {
    let mut stage = Stage::open()?;
    let session = stage.load("__dekto.commit({version:__dekto.startup.version,ops:[]});");
    stage.wait(session, "applied");
    let files = stage
        .sessions
        .borrow()
        .current
        .as_ref()
        .expect("a running session")
        .borrow()
        .files
        .clone();
    // The runner session's table, its file worker's, this clone and the window's: picks
    // are admitted to the table the runner reads and writes through.
    assert_eq!(Arc::strong_count(&files), 4);
    assert_eq!(stage.quit(), Outcome::Success);
    Ok(())
}
