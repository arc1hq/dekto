//! Host interface 9 through the runner's session wiring (NTF-1): a `__dekto.notifications`
//! call of a session that has not failed reaches the process's notification centre behind
//! earlier commits. A test binary is not inside a `.app`, so the centre's eligibility guard
//! finds notifications unavailable here: `listen` resolves, `get_permission` resolves
//! `"unavailable"` and the other ops reject `unavailable`. A failed session's call completes
//! `stopped`. Clicks reach the session whose JS runs, whichever session posted.
use super::{TestResult, stage::Stage};
use crate::Outcome;
use dekto_core::NotificationResponse;
use dekto_js::NotificationResponseError;

/// Makes the call `op`, which takes no other member, and logs `<op> resolved <value>` or
/// `<op> code <code>`.
fn ask(op: &str) -> String {
    format!(
        "__dekto.notifications({{op:'{op}'}})
           .then((value)=>console.log('{op} resolved '+value),
                 (error)=>console.log('{op} code '+error.code))"
    )
}

/// Logs `click <id> <data>` for each click.
const LISTEN: &str =
    "__dekto.listenNotifications((click)=>console.log('click '+click.id+' '+click.data));";

fn click(id: &str, data: Option<&str>) -> NotificationResponse {
    NotificationResponse::from_os(id.into(), data.map(str::to_owned)).unwrap()
}

/// What `session` logged, in order.
fn logs(stage: &Stage, session: u64) -> Vec<String> {
    stage
        .of(session)
        .into_iter()
        .filter_map(|what| what.strip_prefix("log: ").map(str::to_owned))
        .collect()
}

#[test]
fn every_notification_call_completes_unavailable_and_frees_its_slot() -> TestResult {
    let mut stage = Stage::open()?;
    let session = stage.load(&format!(
        "__dekto.commit({{version:__dekto.startup.version,ops:[]}});
         {};{};{};
         // Past MAX_PENDING_NOTIFICATION_REQUESTS (8), one after another: each answer
         // frees its slot.
         const codes = [];
         const post = (index) => __dekto.notifications({{op:'post',title:'Title '+index}})
           .then(() => console.log('BAD'),
                 (error) => {{ codes.push(error.code); if (index < 9) return post(index + 1); }});
         post(0).then(() => console.log('posts '+codes.length+' '+new Set(codes).size+' '+codes[0]));",
        ask("listen"),
        ask("get_permission"),
        ask("request_permission"),
    ));
    stage.wait(session, "log: posts 10 1 unavailable");
    let mut answers = logs(&stage, session);
    answers.sort();
    assert_eq!(
        answers,
        [
            "get_permission resolved unavailable",
            "listen resolved undefined",
            "posts 10 1 unavailable",
            "request_permission code unavailable",
        ]
    );
    assert_eq!(stage.quit(), Outcome::Success);
    Ok(())
}

#[test]
fn a_notification_call_of_a_failed_session_completes_stopped() -> TestResult {
    let mut stage = Stage::open()?;
    let failed = stage.load(&format!(
        "setTimeout(()=>{{{};{}}});throw Error('early');",
        ask("listen"),
        ask("get_permission")
    ));
    stage.wait(failed, "log: get_permission code stopped");
    assert_eq!(
        logs(&stage, failed),
        ["listen code stopped", "get_permission code stopped"]
    );
    assert_eq!(stage.quit(), Outcome::Success);
    Ok(())
}

#[test]
fn a_click_reaches_the_session_whose_js_runs_and_follows_a_replacement() -> TestResult {
    let mut stage = Stage::open()?;
    let notifications = stage.sessions.borrow().settings.notifications.clone();
    assert_eq!(
        notifications.post(click("early", None)),
        Err(NotificationResponseError::NoSession)
    );
    let old = stage.load(&format!("{LISTEN}console.log('old listening');"));
    stage.wait(old, "log: old listening");
    notifications.post(click("first", Some("chat-7")))?;
    stage.wait(old, "log: click first chat-7");
    let new = stage.load(&format!("{LISTEN}console.log('new listening');"));
    stage.wait(new, "log: new listening");
    // Posted by the replaced session, clicked now: the running one hears it.
    notifications.post(click("second", None))?;
    stage.wait(new, "log: click second null");
    stage.join_replaced();
    assert_eq!(logs(&stage, old), ["old listening", "click first chat-7"]);
    assert_eq!(logs(&stage, new), ["new listening", "click second null"]);
    assert_eq!(stage.quit(), Outcome::Success);
    assert_eq!(
        notifications.post(click("late", None)),
        Err(NotificationResponseError::NoSession)
    );
    Ok(())
}
