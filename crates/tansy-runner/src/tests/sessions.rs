//! Sessions replacing one another in one process: real engines, the production wiring
//! and the headless renderer. Nothing waits on time: JS threads are held inside their
//! sink by the test, and the test is the main thread.
use super::{
    TestResult,
    stage::{Held, Seen, Stage, WATCHDOG, join_all},
};
use crate::{
    Error, Load, LoadError, MAX_BUNDLE_BYTES, Outcome, SessionNumber, image_roots, session::Phase,
};
use std::{
    sync::{atomic::Ordering, mpsc},
    time::Instant,
};
use tansy_core::{HostApiError, NodeId};
use tansy_gpui::headless::PendingAlert;

const COMMIT: &str = "const commit=()=>__tansy.commit({version:__tansy.startup.version,ops:[]});";

/// A 100 × 100 box at the window's top left corner, node 65,536.
const MOUNT: &str = "__tansy.commit({version:__tansy.startup.version,ops:[
    {op:'create',id:65536,kind:{view:{press:true,style:{width:{points:100},height:{points:100}}}}},
    {op:'append',parent:0,child:65536}]});";

fn alert(title: &str) -> String {
    format!(
        "__tansy.alert({{root:0,title:'{title}',buttons:[{{text:'{title} button'}}],level:'info'}})
            .then((result) => console.log('answered ' + result.kind),
                  (error) => console.log('rejected ' + error.code));"
    )
}

fn copy(text: &str) -> String {
    format!(
        "__tansy.clipboard({{root:0,op:'set_string',text:'{text}'}})
            .then(() => console.log('copied'), (error) => console.log('refused ' + error.code));"
    )
}

/// Whether nothing of an older session was reported after a newer one started.
fn assert_sessions_in_order(seen: &[Seen]) {
    let mut running = 0;
    for entry in seen {
        let Some(session) = entry.session else {
            continue;
        };
        if entry.what == "started" {
            assert!(session > running, "{session} started after {running}");
            running = session;
        }
        assert!(session >= running, "{entry:?} while {running} runs");
    }
}

#[test]
fn a_load_starts_in_the_empty_window_and_the_next_replaces_it() -> TestResult {
    let mut stage = Stage::open()?;
    assert_eq!(
        stage.all(),
        [Seen {
            session: None,
            what: "window".into()
        }]
    );
    let first = stage.load(&format!("{MOUNT}console.log('one');"));
    stage.wait(first, "loaded");
    stage.wait(first, "applied");
    assert!(stage.native.click_node(NodeId::new(65_536)?));
    let second = stage.load(&format!(
        "{MOUNT}{MOUNT_AGAIN}__tansy.listen({{event(e){{console.log(e.kind);}},fatal(){{}}}});"
    ));
    stage.wait(second, "applied");
    stage.wait(second, "loaded");
    let applied = stage
        .of(second)
        .iter()
        .filter(|what| *what == "applied")
        .count();
    assert_eq!(applied, 1, "reported for the first batch only");
    assert!(stage.native.click_node(NodeId::new(65_536)?));
    stage.wait(second, "log: press");
    assert_sessions_in_order(&stage.all());
    assert_eq!(stage.of(first)[0], "started");
    assert_eq!(stage.of(second)[0], "started");
    assert_eq!(stage.quit(), Outcome::Success);
    stage.join_replaced();
    assert_eq!(stage.engines.alive(), 0);
    Ok(())
}

/// A second batch, which changes nothing.
const MOUNT_AGAIN: &str = "__tansy.commit({version:__tansy.startup.version,ops:[]});";

/// One script doing work, and whether the main thread leaves its requests queued.
struct Workload {
    source: String,
    queued: bool,
}

fn workloads() -> Vec<Workload> {
    let turns = |source: &str| Workload {
        source: source.to_owned(),
        queued: false,
    };
    let queued = |source: String| Workload {
        source,
        queued: true,
    };
    vec![
        // A pause between ticks, so the main thread runs out of commits to apply.
        turns(&format!(
            "{COMMIT}const tick=()=>{{console.log('tick');commit();setTimeout(tick,1);}};
             console.log('working');tick();"
        )),
        turns("console.log('working');for(;;){}"),
        turns("setTimeout(()=>{console.log('working');for(;;){}});"),
        turns("console.log('working');for(;;)console.log('spam');"),
        turns("const chain=()=>Promise.resolve().then(chain);console.log('working');chain();"),
        turns(&format!("{}console.log('working');", alert("Delete?"))),
        turns("setTimeout(()=>{throw Error('late');});console.log('working');"),
        queued(format!(
            "console.log('hold');{}console.log('working');",
            alert("Delete?")
        )),
        queued(format!(
            "console.log('hold');{}console.log('working');",
            copy("old")
        )),
        // The queue holds 64; the rest blocks in the renderer's own submission.
        queued(format!(
            "{COMMIT}console.log('hold');for(let n=0;n<64;n++)commit();
             console.log('working');for(;;)commit();"
        )),
    ]
}

#[test]
fn two_hundred_replacements_leave_no_thread_and_no_report_of_an_old_session() -> TestResult {
    let mut stage = Stage::open()?;
    let workloads = workloads();
    let mut queueing: Option<(u64, Held)> = None;
    for round in 0..200 {
        let workload = &workloads[round % workloads.len()];
        // Requested before the running session queues anything, so it is served first.
        let session = stage.request(&workload.source)?;
        if let Some((running, held)) = queueing.take() {
            held.release();
            stage.wait_still(running, "log: working");
        }
        if workload.queued {
            let held = stage.engines.hold_next();
            stage.native.settle();
            held.wait();
            queueing = Some((session, held));
        } else {
            stage.native.settle();
            stage.wait(session, "log: working");
        }
    }
    let last = stage.request(&format!("{MOUNT}console.log('done');"))?;
    let (running, held) = queueing.expect("the last workload queues");
    held.release();
    stage.wait_still(running, "log: working");
    stage.wait(last, "applied");
    stage.wait(last, "log: done");
    assert_eq!(last, 201);
    stage.join_replaced();
    assert_eq!(
        stage.engines.alive(),
        1,
        "only the running session's thread"
    );
    assert_eq!(stage.quit(), Outcome::Success);
    assert_eq!(stage.engines.alive(), 0);
    let seen = stage.all();
    assert_sessions_in_order(&seen);
    // The closed transport of a replaced session is its own end, not a warning.
    assert!(
        !seen
            .iter()
            .any(|entry| entry.what.starts_with("warning") || entry.what.starts_with("join")),
        "{seen:?}"
    );
    assert_ne!(stage.native.clipboard().as_deref(), Some("old"));
    Ok(())
}

#[test]
fn an_engine_still_evaluating_or_blocked_in_the_renderer_is_replaceable() -> TestResult {
    let mut stage = Stage::open()?;
    let evaluating = stage.load("console.log('working');for(;;){}");
    stage.wait(evaluating, "log: working");
    let held = stage.engines.hold_next();
    let blocked = stage.load(&format!(
        "{COMMIT}console.log('hold');for(let n=0;n<64;n++)commit();console.log('full');
         commit();console.log('unreached');"
    ));
    assert!(!stage.of(evaluating).contains(&"loaded".to_owned()));
    held.wait();
    // Requested before anything is queued, so it is served first.
    let last = stage.request("console.log('last');")?;
    held.release();
    // Full and not drained: the next commit can only wait for the main thread.
    stage.wait_still(blocked, "log: full");
    stage.wait(last, "log: last");
    stage.join_replaced();
    assert_eq!(stage.engines.alive(), 1);
    assert_eq!(
        stage.of(blocked),
        ["started", "log: full"],
        "nothing after its transport closed"
    );
    assert_eq!(stage.quit(), Outcome::Success);
    Ok(())
}

#[test]
fn a_thread_that_never_ends_delays_neither_replacements_nor_quit() -> TestResult {
    let mut stage = Stage::open()?;
    let held = stage.engines.hold_next();
    let stuck = stage.load("console.log('hold');console.log('late');");
    held.wait();
    for _ in 0..3 {
        let session = stage.load(&format!("{MOUNT}console.log('running');"));
        stage.wait(session, "applied");
        stage.wait(session, "log: running");
    }
    assert_eq!(stage.quit(), Outcome::Success);
    // The running session's thread was joined; the stuck one still runs.
    let joining = std::mem::take(&mut stage.sessions.borrow_mut().retiring.joining);
    assert!(joining.iter().any(|helper| !helper.is_finished()));
    assert!(stage.engines.alive() >= 1);
    held.release();
    join_all(joining);
    assert_eq!(stage.engines.alive(), 0);
    assert_eq!(stage.of(stuck), ["started"], "silenced for good");
    Ok(())
}

#[test]
fn finished_join_helpers_are_forgotten_at_the_next_replacement() -> TestResult {
    let mut stage = Stage::open()?;
    for _ in 0..4 {
        let session = stage.load("");
        stage.wait(session, "loaded");
    }
    // Each has been interrupted and idle: waiting for them here makes them finished.
    let joined = |stage: &Stage| {
        stage
            .sessions
            .borrow()
            .retiring
            .joining
            .iter()
            .all(std::thread::JoinHandle::is_finished)
    };
    let waiting = Instant::now();
    while !joined(&stage) {
        // A hang guard: a correct run leaves the loop whatever the clock says.
        assert!(
            waiting.elapsed() < WATCHDOG,
            "a replaced thread never ended"
        );
        std::thread::yield_now();
    }
    let session = stage.load("");
    stage.wait(session, "loaded");
    assert_eq!(stage.sessions.borrow().retiring.joining.len(), 1);
    assert_eq!(stage.quit(), Outcome::Success);
    Ok(())
}

#[test]
fn without_a_helper_thread_the_main_thread_still_does_not_join() -> TestResult {
    let mut stage = Stage::open()?;
    stage.sessions.borrow_mut().retiring.helper = |_| Err(std::io::Error::other("no more threads"));
    let held = stage.engines.hold_next();
    let stuck = stage.load("console.log('hold');console.log('late');");
    held.wait();
    let session = stage.load("console.log('running');");
    stage.wait(session, "log: running");
    assert_eq!(
        stage.engines.alive(),
        2,
        "the stuck thread was not waited for"
    );
    assert_eq!(
        stage.of(stuck),
        [
            "started",
            "join failed: could not start a thread to wait for JS: no more threads"
        ]
    );
    assert_eq!(stage.quit(), Outcome::Success);
    held.release();
    Ok(())
}

#[test]
fn the_old_engine_is_interrupted_before_the_new_one_exists() -> TestResult {
    let mut stage = Stage::open()?;
    let first = stage.load("console.log('working');for(;;){}");
    stage.wait(first, "log: working");
    let old = stage
        .sessions
        .borrow()
        .current
        .clone()
        .expect("the first session has the window");
    let (checked, checks) = mpsc::channel();
    let latched = old.clone();
    *stage.engines.on_start.borrow_mut() = Some(Box::new(move || {
        let old = latched.borrow();
        let _ = checked.send((
            matches!(old.phase, Phase::ShuttingDown),
            old.outputs.stopping.load(Ordering::Acquire),
        ));
    }));
    let second = stage.load("console.log('second');");
    stage.wait(second, "log: second");
    assert_eq!(checks.try_recv(), Ok((true, true)));
    // Nothing native reaches it again, whatever still holds it.
    old.borrow_mut().event(tansy_core::Event {
        node: NodeId::new(0)?,
        kind: tansy_core::EventKind::Press,
    });
    old.borrow_mut().alert_result(
        tansy_core::AlertRequestId::FIRST,
        Ok(tansy_core::AlertResult::Button { index: 0 }),
    );
    assert_eq!(stage.of(first), ["started", "log: working"]);
    assert_eq!(stage.quit(), Outcome::Success);
    Ok(())
}

#[test]
fn a_thread_that_fails_is_reported_when_it_is_joined() -> TestResult {
    let mut stage = Stage::open()?;
    for _ in 0..2 {
        stage.engines.panic.set(true);
        let failing = stage.load("console.log('running');");
        stage.wait(failing, "log: running");
    }
    stage.wait(1, "join failed: JS thread failed");
    assert_eq!(stage.quit(), Outcome::Success);
    assert!(
        stage
            .of(2)
            .contains(&"join failed: JS thread failed".to_owned())
    );
    Ok(())
}

#[test]
fn a_failed_session_is_replaceable_and_does_not_decide_the_exit() -> TestResult {
    let mut stage = Stage::open_with(tansy_js::Limits {
        memory_bytes: 8 * 1024 * 1024,
        ..tansy_js::Limits::default()
    })?;
    for (source, failure) in [
        (
            "throw Error('boom');".to_owned(),
            "exception: boom (rejection false)",
        ),
        (
            "Promise.reject(Error('later'));".to_owned(),
            "exception: later (rejection true)",
        ),
        (
            "try{__tansy.commit({bad:true})}catch{}".to_owned(),
            "stopped: invalid batch",
        ),
        (
            "__tansy.commit({version:__tansy.startup.version,ops:[{op:'append',parent:0,child:65536}]});"
                .to_owned(),
            "stopped: batch rejected",
        ),
        (
            "setTimeout(()=>{const hog=[];for(;;)hog.push({});});".to_owned(),
            "stopped: JS heap exhausted (out of memory)",
        ),
    ] {
        let failed = stage.load(&source);
        stage.wait(failed, failure);
        // Frozen: what it would still do natively is refused, whatever it reports.
        let good = stage.load(&format!("{MOUNT}{}", copy("good")));
        stage.wait(good, "applied");
        stage.wait(good, "log: copied");
        assert_eq!(stage.native.inspect(|tree| tree.nodes().count()), Some(2));
    }
    // The rejection's own report comes first and carries the detail.
    let rejected = stage.of(7);
    let stops: Vec<_> = rejected
        .iter()
        .filter(|what| what.starts_with("stopped: "))
        .collect();
    assert_eq!(stops.len(), 2);
    assert!(
        stops[0].contains("65536") || stops[0].contains("op"),
        "{stops:?}"
    );
    assert_eq!(stops[1], "stopped: batch rejected");
    let broken = stage.load("throw Error('last');");
    stage.wait(broken, "exception: last (rejection false)");
    assert_eq!(stage.quit(), Outcome::Success);
    Ok(())
}

#[test]
fn an_engine_that_cannot_start_is_reported_and_replaceable() -> TestResult {
    let mut stage = Stage::open()?;
    let first = stage.load("console.log('one');");
    stage.wait(first, "log: one");
    stage.engines.refuse.set(true);
    let failed = stage.load("");
    let reports = stage.of(failed);
    assert_eq!(
        reports,
        ["stopped: resource limits must be positive and stack must not exceed 1 MiB"]
    );
    let good = stage.load(&format!("{MOUNT}console.log('good');"));
    stage.wait(good, "applied");
    assert_eq!(stage.quit(), Outcome::Success);
    assert_eq!(stage.engines.alive(), 0);
    Ok(())
}

/// Scripts that fail their session before it shows anything, and how each is reported.
const EARLY_FAILURES: [(&str, &str); 3] = [
    (
        "throw Error('early');",
        "exception: early (rejection false)",
    ),
    (
        "Promise.reject(Error('early'));",
        "exception: early (rejection true)",
    ),
    // Caught, so that only the stop fails the session.
    ("try{__tansy.commit(null)}catch{}", "stopped: invalid batch"),
];

#[test]
fn a_session_that_fails_before_it_shows_anything_keeps_the_window_waiting() -> TestResult {
    for (source, failure) in EARLY_FAILURES {
        let mut stage = Stage::open()?;
        let shown = stage.load(MOUNT);
        stage.wait(shown, "applied");
        let failed = stage.load(source);
        stage.wait(failed, failure);
        stage.native.advance_clock(1999);
        assert_eq!(stage.nodes(), None, "{failure}");
        stage.native.advance_clock(1);
        assert_eq!(stage.nodes(), Some(1), "its own empty tree, {failure}");
        let good = stage.load(MOUNT);
        stage.wait(good, "applied");
        assert_eq!(stage.quit(), Outcome::Success);
    }
    Ok(())
}

#[test]
fn nothing_empty_is_shown_between_a_session_that_fails_at_once_and_the_next() -> TestResult {
    for (source, failure) in EARLY_FAILURES {
        let mut stage = Stage::open()?;
        let app = stage.load(MOUNT);
        stage.wait(app, "applied");
        stage.shown.clear();
        let broken = stage.load(source);
        stage.wait(broken, failure);
        stage.native.advance_clock(1500);
        let held = stage.engines.hold_next();
        let screen = stage.load(&format!("console.log('hold');{MOUNT}"));
        held.wait();
        stage.native.advance_clock(1500);
        assert_eq!(
            stage.nodes(),
            None,
            "the bound starts again with the screen"
        );
        held.release();
        stage.wait(screen, "applied");
        assert!(
            stage
                .shown
                .iter()
                .all(|nodes| matches!(nodes, None | Some(2))),
            "{failure}: {:?}",
            stage.shown
        );
        assert_eq!(stage.nodes(), Some(2));
        assert_eq!(stage.quit(), Outcome::Success);
    }
    Ok(())
}

#[test]
fn an_engine_that_cannot_start_keeps_the_window_waiting() -> TestResult {
    let mut stage = Stage::open()?;
    let shown = stage.load(MOUNT);
    stage.wait(shown, "applied");
    stage.engines.refuse.set(true);
    let failed = stage.load("");
    assert_eq!(stage.of(failed).len(), 1);
    assert_eq!(stage.nodes(), None);
    let good = stage.load(MOUNT);
    stage.wait(good, "applied");
    assert_eq!(stage.nodes(), Some(2));
    assert_eq!(stage.quit(), Outcome::Success);
    Ok(())
}

#[test]
fn a_session_that_shows_nothing_and_does_not_fail_keeps_the_window_waiting() -> TestResult {
    let mut stage = Stage::open()?;
    let shown = stage.load(MOUNT);
    stage.wait(shown, "applied");
    let silent = stage.load("console.log('nothing to show');");
    stage.wait(silent, "loaded");
    assert!(stage.native.inspect(|_| ()).is_none());
    stage.native.advance_clock(2000);
    assert!(stage.native.inspect(|_| ()).is_some());
    assert_eq!(stage.quit(), Outcome::Success);
    Ok(())
}

#[test]
fn what_a_session_queued_before_it_failed_is_still_shown() -> TestResult {
    let mut stage = Stage::open()?;
    let shown = stage.load(MOUNT_AGAIN);
    stage.wait(shown, "applied");
    let failed = stage.load(&format!("{MOUNT}throw Error('after');"));
    stage.wait_still(failed, "exception: after (rejection false)");
    stage.wait(failed, "applied");
    assert_eq!(stage.native.inspect(|tree| tree.nodes().count()), Some(2));
    // Its window still follows the clipboard requests of a session that is not failed.
    let good = stage.load(&copy("good"));
    stage.wait(good, "log: copied");
    assert_eq!(stage.quit(), Outcome::Success);
    Ok(())
}

#[test]
fn the_engine_of_a_failed_session_goes_on_and_reaches_nothing() -> TestResult {
    let mut stage = Stage::open()?;
    let failed = stage.load(&format!(
        "setTimeout(()=>{{{MOUNT}__tansy.alert({{root:0,title:'t',buttons:[{{text:'b'}}],level:'info'}});
        __tansy.clipboard({{root:0,op:'set_string',text:'x'}}).catch(e=>console.log('refused',e.code));
        console.log('committed');}});throw Error('early');"
    ));
    stage.wait(failed, "log: committed");
    stage.wait(failed, "log: refused stopped");
    // Nothing of it reaches the window, which waits for the next session.
    assert_eq!(stage.nodes(), None);
    assert_eq!(stage.native.pending_alert(), None);
    assert_eq!(stage.native.clipboard(), None);
    assert!(
        !stage
            .of(failed)
            .iter()
            .any(|what| what.starts_with("warning"))
    );
    assert!(!stage.of(failed).contains(&"applied".to_owned()));
    assert_eq!(stage.quit(), Outcome::Success);
    Ok(())
}

#[test]
fn a_load_that_cannot_be_read_leaves_the_running_session_untouched() -> TestResult {
    let mut stage = Stage::open()?;
    let running = stage.load(&format!(
        "{MOUNT}__tansy.listen({{event(e){{console.log(e.kind);}},fatal(){{}}}});"
    ));
    stage.wait(running, "loaded");
    let before = stage.all();
    let huge = stage.path("huge.js");
    std::fs::File::create(&huge)?.set_len(MAX_BUNDLE_BYTES + 1)?;
    let binary = stage.path("binary.js");
    std::fs::write(&binary, [0xff])?;
    let good = stage.path("good.js");
    std::fs::write(&good, "")?;
    let mut load = |bundle, assets| {
        let session = stage.number();
        stage.loader.load(Load {
            session,
            bundle,
            assets,
        })
    };
    let missing = load("/nonexistent/app.js".into(), None).expect_err("no such file");
    assert!(matches!(missing, LoadError::Bundle(Error::Read(_))));
    assert!(missing.to_string().starts_with("could not read bundle: "));
    assert!(matches!(
        load(huge, None),
        Err(LoadError::Bundle(Error::Size))
    ));
    assert!(matches!(
        load(binary, None),
        Err(LoadError::Bundle(Error::Utf8(_)))
    ));
    assert!(matches!(
        load(good.clone(), Some(good)),
        Err(LoadError::Bundle(Error::ImageRoot(_)))
    ));
    stage.native.settle();
    assert_eq!(stage.all(), before);
    assert!(stage.native.click_node(NodeId::new(65_536)?));
    stage.wait(running, "log: press");
    assert_eq!(stage.quit(), Outcome::Success);
    Ok(())
}

#[test]
fn the_newest_load_wins_and_quit_refuses_later_ones() -> TestResult {
    let mut stage = Stage::open()?;
    let bundle = stage.path("app.js");
    std::fs::write(&bundle, "console.log('hello');")?;
    let mut load = || {
        let session = stage.number();
        (
            session,
            stage.loader.load(Load {
                session,
                bundle: bundle.clone(),
                assets: None,
            }),
        )
    };
    let (first, superseded) = load();
    assert_eq!(superseded?, None);
    let (second, superseded) = load();
    assert_eq!(superseded?, Some(first));
    stage.wait(second.get(), "log: hello");
    assert!(stage.of(first.get()).is_empty());
    stage.request("console.log('never');")?;
    stage.loader.quit();
    assert!(matches!(stage.request(""), Err(LoadError::Closed)));
    stage.native.settle();
    assert_eq!(*stage.exits.borrow(), [Outcome::Success]);
    assert!(stage.of(3).is_empty());
    Ok(())
}

#[test]
fn a_stage_dropped_by_a_failing_test_leaves_no_engine_running() -> TestResult {
    let mut stage = Stage::open()?;
    for _ in 0..2 {
        let session = stage.load("console.log('working');for(;;){}");
        stage.wait(session, "log: working");
    }
    let engines = stage.engines.clone();
    let joining = std::mem::take(&mut stage.sessions.borrow_mut().retiring.joining);
    drop(stage);
    join_all(joining);
    assert_eq!(engines.alive(), 0);
    Ok(())
}

#[test]
fn a_load_before_the_window_is_kept_until_it_exists() -> TestResult {
    let mut stage = Stage::open_loaded("console.log('early');")?;
    stage.wait(1, "log: early");
    let seen = stage.all();
    assert_eq!(seen[0].what, "window");
    assert_eq!(seen[1].what, "started");
    assert_eq!(stage.load(""), 2);
    stage.wait(2, "loaded");
    assert_eq!(stage.quit(), Outcome::Success);
    Ok(())
}

#[test]
fn only_the_process_s_own_failure_decides_its_outcome() -> TestResult {
    for loaded in [false, true] {
        let mut stage = Stage::open()?;
        if loaded {
            let session = stage.load("console.log('working');for(;;){}");
            stage.wait(session, "log: working");
        }
        let mut sessions = stage.sessions.borrow_mut();
        assert_eq!(
            sessions.finish(Err(tansy_gpui::RunError::Size)),
            Outcome::Failed
        );
        // Ended once, whatever asks again.
        assert_eq!(sessions.finish(Ok(())), Outcome::Failed);
        assert_eq!(stage.engines.alive(), 0);
        let failures: Vec<_> = stage
            .all()
            .into_iter()
            .filter(|seen| seen.what.starts_with("failed"))
            .collect();
        assert_eq!(
            failures,
            [Seen {
                session: None,
                what: "failed: invalid initial window size".into()
            }]
        );
    }
    Ok(())
}

#[test]
fn quitting_before_any_load_succeeds() -> TestResult {
    let mut stage = Stage::open()?;
    assert_eq!(stage.quit(), Outcome::Success);
    let mut stage = Stage::open()?;
    stage.native.close_window();
    stage.native.settle();
    assert_eq!(*stage.exits.borrow(), [Outcome::Success]);
    assert!(matches!(stage.request(""), Err(LoadError::Closed)));
    Ok(())
}

#[test]
fn closing_the_window_ends_the_session_that_has_it() -> TestResult {
    let mut stage = Stage::open()?;
    stage.load("for(;;){}");
    let session = stage.load("console.log('working');for(;;){}");
    stage.wait(session, "log: working");
    stage.native.close_window();
    stage.native.settle();
    assert_eq!(*stage.exits.borrow(), [Outcome::Success]);
    stage.join_replaced();
    assert_eq!(stage.engines.alive(), 0);
    Ok(())
}

#[test]
fn a_session_the_window_refuses_is_reported_and_the_running_one_goes_on() -> TestResult {
    let mut stage = Stage::open()?;
    let running = stage.load(&format!(
        "{MOUNT}__tansy.listen({{event(e){{console.log(e.kind);}},fatal(){{}}}});"
    ));
    stage.wait(running, "loaded");
    stage.wait(running, "applied");
    stage.native.set_scale(0.0);
    let refused = stage.load("console.log('never');");
    let reports = stage.of(refused);
    assert_eq!(reports.len(), 1);
    assert!(reports[0].starts_with("refused: "), "{reports:?}");
    stage.native.set_scale(2.0);
    assert!(stage.native.click_node(NodeId::new(65_536)?));
    stage.wait(running, "log: press");
    let next = stage.load("console.log('next');");
    stage.wait(next, "log: next");
    stage.native.set_scale(0.0);
    let again = stage.load("");
    assert!(stage.of(again)[0].starts_with("refused: "));
    assert_eq!(stage.of(refused).len(), 1);
    assert_eq!(stage.quit(), Outcome::Success);
    Ok(())
}

#[test]
fn a_late_alert_answer_of_the_replaced_session_settles_nothing() -> TestResult {
    let mut stage = Stage::open()?;
    let first = stage.load(&alert("Old"));
    stage.wait(first, "loaded");
    stage.native.settle();
    assert_eq!(
        stage.native.pending_alert(),
        Some(PendingAlert {
            title: "Old".into(),
            detail: String::new(),
        })
    );
    // The same request id: ids restart with the runtime.
    let held = stage.engines.hold_next();
    let second = stage.load(&format!(
        "{}console.log('asked');setTimeout(()=>{{console.log('hold');console.log('after');}});",
        alert("New")
    ));
    stage.wait(second, "log: asked");
    held.wait();
    stage.native.answer_alert("Old button");
    held.release();
    stage.wait(second, "log: after");
    assert!(
        !stage
            .of(second)
            .contains(&"log: answered button".to_owned())
    );
    assert_eq!(
        stage.native.pending_alert(),
        Some(PendingAlert {
            title: "New".into(),
            detail: String::new(),
        })
    );
    stage.native.answer_alert("New button");
    stage.wait(second, "log: answered button");
    assert_eq!(stage.of(first), ["started", "loaded"]);
    assert_eq!(stage.quit(), Outcome::Success);
    Ok(())
}

#[test]
fn a_late_clipboard_completion_of_the_replaced_session_settles_nothing() -> TestResult {
    let mut stage = Stage::open()?;
    stage.engines.steal_clipboard();
    let first = stage.load(&copy("old"));
    stage.wait(first, "loaded");
    let second = stage.load(&copy("new"));
    stage.wait(second, "loaded");
    let replies = stage.engines.take_stolen();
    let [old, new] = replies.as_slice() else {
        panic!("one request of each session: {replies:?}")
    };
    // The two requests carry the same token.
    assert_eq!(format!("{old:?}"), format!("{new:?}"));
    let _ = old.complete(Err(HostApiError::Unavailable));
    new.complete(Ok(tansy_core::ClipboardResult::Written))?;
    stage.wait(second, "log: copied");
    assert_eq!(stage.of(first), ["started", "loaded"]);
    assert!(!stage.of(second).iter().any(|what| what.contains("refused")));
    assert_eq!(stage.quit(), Outcome::Success);
    Ok(())
}

#[test]
fn a_queued_clipboard_write_of_the_replaced_session_never_reaches_the_platform() -> TestResult {
    let mut stage = Stage::open()?;
    let held = stage.engines.hold_next();
    let first = stage.load(&format!(
        "console.log('hold');{}console.log('asked');",
        copy("old")
    ));
    held.wait();
    // Requested before anything is queued, so it is served first.
    let second = stage.request("console.log('second');")?;
    held.release();
    stage.wait_still(first, "log: asked");
    stage.wait(second, "log: second");
    assert_eq!(stage.native.clipboard(), None);
    // A failed session's own requests are refused; its successor's are its own.
    let third = stage.load(&format!(
        "setTimeout(()=>{{throw Error('boom');}});setTimeout(()=>{{{}}},1);",
        copy("failed")
    ));
    stage.wait(third, "log: refused stopped");
    assert_eq!(stage.native.clipboard(), None);
    let fourth = stage.load(&copy("new"));
    stage.wait(fourth, "log: copied");
    assert_eq!(stage.native.clipboard().as_deref(), Some("new"));
    assert_eq!(stage.quit(), Outcome::Success);
    Ok(())
}

#[test]
fn an_environment_change_while_the_engine_starts_reaches_it() -> TestResult {
    let mut stage = Stage::open()?;
    let first = stage.load("");
    stage.wait(first, "loaded");
    let held = stage.engines.hold_next();
    let second = stage.request(&format!(
        "console.log('start '+__tansy.getEnvironment().window.width);
         console.log('hold');
         __tansy.listenEnvironment((now)=>console.log('now '+now.window.width));
         {MOUNT}"
    ))?;
    // Before it has the window: part of what it starts from.
    stage.native.resize(700.0, 500.0);
    stage.native.settle();
    stage.wait(second, "log: start 700");
    held.wait();
    // After, and before its script has run.
    stage.native.resize(800.0, 500.0);
    stage.native.advance_clock(1_000);
    held.release();
    stage.wait(second, "applied");
    stage.native.advance_clock(1_000);
    stage.wait(second, "log: now 800");
    let reported = stage.of(second);
    let changes = reported.iter().filter(|what| what.starts_with("log: now"));
    assert_eq!(changes.count(), 1, "{reported:?}");
    assert_eq!(stage.quit(), Outcome::Success);
    Ok(())
}

#[test]
fn each_session_draws_images_from_its_own_assets() -> TestResult {
    let mut stage = Stage::open()?;
    let assets = stage.path("assets");
    std::fs::create_dir(&assets)?;
    std::fs::write(assets.join("red.png"), super::RED_PNG)?;
    let other = stage.path("other");
    std::fs::create_dir(&other)?;
    let source = "__tansy.listen({event(e){console.log(e.kind);},fatal(){}});
        __tansy.commit({version:__tansy.startup.version,ops:[
            {op:'create',id:65536,kind:{image:{source:{request:1,value:{bundle:'red.png'}},
                load:true,error:true,style:{width:{points:10},height:{points:10}}}}},
            {op:'append',parent:0,child:65536}]});";
    for (assets, event) in [
        (Some(assets.clone()), "log: image_load"),
        (Some(other), "log: image_error"),
        (None, "log: image_error"),
        (Some(stage.path("missing")), "log: image_error"),
        (Some(assets), "log: image_load"),
    ] {
        let session = stage.request_with_assets(source, assets)?;
        stage.native.settle();
        stage.wait(session, event);
    }
    assert!(image_roots(None)?.assets.is_none());
    assert_eq!(stage.quit(), Outcome::Success);
    Ok(())
}

#[test]
fn a_load_from_a_worker_thread_never_waits_for_the_main_thread() -> TestResult {
    let mut stage = Stage::open()?;
    let running = stage.load("console.log('working');for(;;){}");
    stage.wait(running, "log: working");
    let bundle = stage.path("worker.js");
    std::fs::write(&bundle, "console.log('from a worker');")?;
    let loader = stage.loader.clone();
    let numbers: Vec<SessionNumber> = (0..20).map(|_| stage.number()).collect();
    let last = numbers[19].get();
    let (done, finished) = mpsc::channel();
    let worker = std::thread::spawn(move || {
        for session in numbers {
            loader.load(Load {
                session,
                bundle: bundle.clone(),
                assets: None,
            })?;
        }
        let _ = done.send(());
        Ok::<_, LoadError>(())
    });
    // The main thread takes no turn until every load has returned.
    finished.recv_timeout(WATCHDOG)?;
    worker.join().expect("the worker does not panic")?;
    stage.wait(last, "log: from a worker");
    assert_eq!(
        stage
            .all()
            .iter()
            .filter(|seen| seen.what == "started")
            .count(),
        2
    );
    assert_eq!(stage.quit(), Outcome::Success);
    Ok(())
}
