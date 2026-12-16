//! Refresh scripts in a process's sessions (HOT-1): real engines and the wiring of `--dev`.
//! Each refresh that is asked for ends in one report, whatever becomes of its session.
use super::{
    Printed, TestResult,
    stage::{HELLO, Single, Stage, WATCHDOG, Watch, join_all},
    uncaught::MOUNT,
    updates::{Launcher, update},
};
use crate::{
    Config, MAX_BUNDLE_BYTES, Outcome, Refresh, RefreshNumber, SessionNumber,
    files::tests::make_fifo,
    host,
    refresh::RefreshTarget,
    session::{Phase, Reporter, Scope, Settings, Spawn},
};
use dekto_gpui::headless::Headless;
use dekto_js::{Output, RefreshError, StopReason};
use dekto_updates::STARTUP_DEADLINE;
use std::{
    cell::RefCell,
    num::NonZeroU64,
    path::PathBuf,
    rc::Rc,
    sync::{Arc, mpsc},
};

/// A script no refresh can read, so one that is refused for anything else was not read.
const MISSING: &str = "/nonexistent/refresh.js";

fn asked(session: u64, number: u64, script: impl Into<PathBuf>) -> Refresh {
    Refresh {
        session: SessionNumber::new(NonZeroU64::new(session).unwrap()),
        number: RefreshNumber::new(number),
        script: script.into(),
    }
}

/// Asks for refresh `number` of `session` with a script of `source`.
fn refresh(stage: &Stage, session: u64, number: u64, source: &str) {
    let script = stage.path(&format!("refresh.{number}.js"));
    std::fs::write(&script, source).unwrap();
    stage.loader.refresh(asked(session, number, script));
}

/// How the refreshes of every session ended, in order.
fn ends(stage: &Stage) -> Vec<String> {
    ends_of(stage.all().into_iter().map(|seen| seen.what))
}

fn ends_of(reports: impl IntoIterator<Item = String>) -> Vec<String> {
    reports
        .into_iter()
        .filter_map(|what| what.strip_prefix("refresh ").map(str::to_owned))
        .collect()
}

#[test]
fn a_refresh_runs_in_the_running_session_which_keeps_its_state() -> TestResult {
    let mut stage = Stage::open()?;
    let session = stage.load(&format!("globalThis.count=41;{MOUNT}"));
    stage.wait(session, "applied");
    let commit = "__dekto.commit({version:__dekto.startup.version,ops:[
        {op:'create',id:65537,kind:{view:{}}},{op:'append',parent:0,child:65537}]});";
    let nodes = stage.nodes().expect("the session has the window");
    refresh(
        &stage,
        session,
        1,
        &format!("{commit}count+=1;'count '+count"),
    );
    stage.wait(session, "refresh 1: done count 42");
    stage.native.settle();
    assert_eq!(stage.nodes(), Some(nodes + 1));
    // Under its own name in stacks, and without a text result.
    refresh(&stage, session, 2, "console.log(Error().stack);42");
    stage.wait(session, "refresh 2: done");
    assert!(
        stage
            .of(session)
            .iter()
            .any(|what| what.contains("refresh.2.js")),
        "{:?}",
        stage.of(session)
    );
    let started = stage
        .all()
        .into_iter()
        .filter(|seen| seen.what == "started");
    assert_eq!(started.count(), 1);
    assert_eq!(stage.quit(), Outcome::Success);
    assert_eq!(ends(&stage), ["1: done count 42", "2: done"]);
    Ok(())
}

#[test]
fn a_refresh_of_a_session_without_the_window_is_refused_unread() -> TestResult {
    let refused = |number| format!("{number}: refused: the session does not have the window");
    let mut stage = Stage::open()?;
    stage.loader.refresh(asked(1, 1, MISSING));
    let first = stage.load("");
    stage.wait(first, "loaded");
    stage.loader.refresh(asked(first + 1, 2, MISSING));
    let second = stage.load("");
    stage.wait(second, "loaded");
    stage.loader.refresh(asked(first, 3, MISSING));
    stage.engines.refuse.set(true);
    let never = stage.load("");
    stage.loader.refresh(asked(never, 4, MISSING));
    assert_eq!(stage.quit(), Outcome::Success);
    stage.loader.refresh(asked(never, 5, MISSING));
    assert_eq!(ends(&stage), [1, 2, 3, 4, 5].map(refused));
    Ok(())
}

#[test]
fn a_failed_session_refuses_a_refresh_its_engine_would_still_take() -> TestResult {
    let mut stage = Stage::open()?;
    let failed = stage.load("setTimeout(()=>{throw Error('late');});");
    stage.wait(failed, "exception: late (rejection false)");
    stage.loader.refresh(asked(failed, 1, MISSING));
    assert_eq!(ends(&stage), ["1: refused: the session has failed"]);
    let current = stage.sessions.borrow().current.clone().expect("a session");
    let engine = match &current.borrow().phase {
        Phase::Running(live) | Phase::Failed(live) => live.runtime.refreshes(),
        _ => panic!("its engine started"),
    };
    engine.post(dekto_js::Refresh {
        number: 7,
        name: "engine.js".into(),
        source: "console.log('the engine goes on');".into(),
    })?;
    stage.wait(failed, "log: the engine goes on");
    // An unhandled rejection does not fail its session.
    let rejected = stage.load("Promise.reject(Error('only reported'));");
    stage.wait(rejected, "exception: only reported (rejection true)");
    refresh(&stage, rejected, 2, "'taken'");
    stage.wait(rejected, "refresh 2: done taken");
    assert_eq!(stage.quit(), Outcome::Success);
    assert_eq!(ends(&stage).len(), 2, "{:?}", ends(&stage));
    Ok(())
}

#[test]
fn a_script_that_cannot_be_read_is_refused_by_the_bundle_s_rules() -> TestResult {
    let mut stage = Stage::open()?;
    let session = stage.load("");
    stage.wait(session, "loaded");
    let huge = stage.path("huge.js");
    std::fs::File::create(&huge)?.set_len(MAX_BUNDLE_BYTES + 1)?;
    let binary = stage.path("binary.js");
    std::fs::write(&binary, [0xff])?;
    stage.loader.refresh(asked(session, 1, huge));
    stage.loader.refresh(asked(session, 2, binary));
    stage.loader.refresh(asked(session, 3, MISSING));
    refresh(&stage, session, 4, "'goes on'");
    stage.wait(session, "refresh 4: done goes on");
    assert_eq!(stage.quit(), Outcome::Success);
    let ends = ends(&stage);
    assert_eq!(ends[0], "1: refused: bundle exceeds 32 MiB");
    assert!(
        ends[1].starts_with("2: refused: bundle is not UTF-8: "),
        "{ends:?}"
    );
    assert!(
        ends[2].starts_with("3: refused: could not read bundle: "),
        "{ends:?}"
    );
    assert_eq!(ends.len(), 4, "{ends:?}");
    Ok(())
}

#[test]
fn only_the_newest_of_the_refreshes_asked_for_behind_a_running_one_runs() -> TestResult {
    let mut stage = Stage::open()?;
    let held = stage.engines.hold_next();
    let session = stage.load("");
    stage.wait(session, "loaded");
    refresh(&stage, session, 1, "console.log('hold');'one'");
    held.wait();
    refresh(&stage, session, 2, "console.log('never');'two'");
    refresh(&stage, session, 3, "'three'");
    assert_eq!(ends(&stage), ["2: superseded"], "at once");
    held.release();
    stage.wait(session, "refresh 3: done three");
    refresh(&stage, session, 4, "'four'");
    stage.wait(session, "refresh 4: done four");
    assert_eq!(stage.quit(), Outcome::Success);
    assert_eq!(
        ends(&stage),
        [
            "2: superseded",
            "1: done one",
            "3: done three",
            "4: done four"
        ]
    );
    assert!(!stage.of(session).contains(&"log: never".to_owned()));
    Ok(())
}

#[test]
fn an_uncaught_exception_fails_the_unanswered_refreshes_after_its_own_report() -> TestResult {
    const THROWN: &str = "exception: boom (rejection false)";
    // The script's own, then one of a task the scripts wait for.
    for (bundle, script) in [
        ("", "console.log('hold');throw Error('boom');"),
        (
            "setTimeout(()=>{console.log('hold');throw Error('boom');});",
            "console.log('evaluated all the same');",
        ),
    ] {
        let mut stage = Stage::open()?;
        let held = stage.engines.hold_next();
        let session = stage.load(bundle);
        stage.wait(session, "loaded");
        if bundle.is_empty() {
            refresh(&stage, session, 1, script);
            held.wait();
        } else {
            held.wait();
            refresh(&stage, session, 1, script);
        }
        refresh(&stage, session, 2, "console.log('never');");
        held.release();
        stage.wait(session, "refresh 2: failed");
        stage.loader.refresh(asked(session, 3, MISSING));
        // Its engine answers a script that threw, too; that is no second end.
        assert_eq!(stage.quit(), Outcome::Success);
        assert_eq!(
            ends(&stage),
            [
                "1: failed",
                "2: failed",
                "3: refused: the session has failed"
            ]
        );
        let reports = stage.of(session);
        let thrown = reports.iter().position(|what| what == THROWN);
        let failed = reports.iter().position(|what| what == "refresh 1: failed");
        assert!(thrown.is_some() && thrown < failed, "{reports:?}");
        assert!(!reports.contains(&"log: never".to_owned()));
    }
    Ok(())
}

#[test]
fn a_script_that_stops_its_session_ends_as_stopped_after_the_stop() -> TestResult {
    // JS stops itself, or the window rejects the batch of a script that never returns.
    for script in [
        "try{__dekto.commit(null)}catch{}",
        "__dekto.commit({version:__dekto.startup.version,ops:[
            {op:'append',parent:0,child:65536}]});for(;;){}",
    ] {
        let mut stage = Stage::open()?;
        let session = stage.load("");
        stage.wait(session, "loaded");
        refresh(&stage, session, 1, script);
        stage.wait(session, "refresh 1: stopped");
        stage.loader.refresh(asked(session, 2, MISSING));
        let reports = stage.of(session);
        let stopped = reports
            .iter()
            .position(|what| what.starts_with("stopped: "));
        let ended = reports.iter().position(|what| what == "refresh 1: stopped");
        assert!(stopped.is_some() && stopped < ended, "{reports:?}");
        assert_eq!(stage.quit(), Outcome::Success);
        assert_eq!(
            ends(&stage),
            ["1: stopped", "2: refused: the session has failed"]
        );
    }
    Ok(())
}

#[test]
fn an_engine_that_has_stopped_unreported_refuses_the_next_refresh_and_the_one_that_waits()
-> TestResult {
    let mut stage = Stage::open()?;
    let held = stage.engines.hold_next();
    let session = stage.load("");
    stage.wait(session, "loaded");
    refresh(&stage, session, 1, "console.log('hold');");
    held.wait();
    refresh(&stage, session, 2, "");
    let current = stage.sessions.borrow().current.clone().expect("a session");
    {
        let current = current.borrow();
        let Phase::Running(live) = &current.phase else {
            panic!("the session runs")
        };
        // What the engine does between its stop and the report of it.
        live.runtime.shutdown();
        current.outputs.refreshes.answered(1, Some("one".into()));
    }
    refresh(&stage, session, 3, "");
    held.release();
    assert_eq!(stage.quit(), Outcome::Success);
    assert_eq!(
        ends(&stage),
        [
            "1: done one",
            "2: refused: the session's JS has stopped",
            "3: refused: the session's JS has stopped"
        ]
    );
    Ok(())
}

#[test]
fn a_reload_ends_the_refreshes_of_the_session_it_replaces_before_the_next_starts() -> TestResult {
    let mut stage = Stage::open()?;
    let held = stage.engines.hold_next();
    let first = stage.load("");
    stage.wait(first, "loaded");
    refresh(&stage, first, 1, "console.log('hold');'late'");
    held.wait();
    refresh(&stage, first, 2, "console.log('never');");
    let second = stage.load("");
    stage.wait(second, "loaded");
    held.release();
    stage.join_replaced();
    stage.loader.refresh(asked(first, 3, MISSING));
    refresh(&stage, second, 4, "'new'");
    stage.wait(second, "refresh 4: done new");
    let seen = stage.all();
    let place = |session, what: &str| {
        seen.iter()
            .position(|seen| seen.session == Some(session) && seen.what == what)
    };
    let replaced = place(first, "refresh 2: replaced");
    assert!(
        replaced.is_some() && replaced < place(second, "started"),
        "{seen:?}"
    );
    assert_eq!(stage.quit(), Outcome::Success);
    assert_eq!(
        ends(&stage),
        [
            "1: replaced",
            "2: replaced",
            "3: refused: the session does not have the window",
            "4: done new"
        ]
    );
    assert!(!stage.of(first).contains(&"log: never".to_owned()));
    Ok(())
}

/// A reload silences the session's JS before it ends the session's refreshes itself.
#[test]
fn nothing_the_js_of_a_silenced_session_says_ends_a_refresh() -> TestResult {
    let mut stage = Stage::open()?;
    let held = stage.engines.hold_next();
    let session = stage.load("");
    stage.wait(session, "loaded");
    refresh(&stage, session, 1, "console.log('hold');");
    held.wait();
    let current = stage.sessions.borrow().current.clone().expect("a session");
    let mut outputs = current.borrow().outputs.clone();
    // With a gate and a failure latch of their own, since the session itself goes on.
    outputs.reporter = Arc::new(Reporter::new(SessionNumber::FIRST, stage.recorder.clone()));
    outputs.failed = Arc::default();
    outputs.reporter.silence();
    let native = Headless::new()?;
    for output in [
        Output::Refreshed {
            number: 1,
            result: None,
        },
        Output::Exception {
            name: Some("Error".into()),
            message: "late".into(),
            stack: String::new(),
            rejection: false,
        },
        Output::Stopped(StopReason::Apply),
    ] {
        outputs.received(output, &native.handle());
    }
    assert!(ends(&stage).is_empty(), "{:?}", ends(&stage));
    held.release();
    stage.wait(session, "refresh 1: done");
    assert_eq!(stage.quit(), Outcome::Success);
    Ok(())
}

/// The session is asked before the script is read and again after it, which can take long.
#[test]
fn a_session_that_ends_or_fails_while_the_script_is_read_is_given_nothing() -> TestResult {
    for (fails, refusal) in [
        (false, "the session does not have the window"),
        (true, "the session has failed"),
    ] {
        let mut stage = Stage::open()?;
        let held = stage.engines.hold_next();
        let first = stage.load("setTimeout(()=>{console.log('hold');throw Error('late');});");
        held.wait();
        let script = stage.path("slow.js");
        make_fifo(&script);
        let loader = stage.loader.clone();
        let reading = script.clone();
        let reader = std::thread::spawn(move || loader.refresh(asked(first, 1, reading)));
        // Opened only once the reader has it open, so the session has been asked by then.
        let (opened, open) = mpsc::channel();
        std::thread::spawn(move || {
            let _ = opened.send(std::fs::File::options().write(true).open(&script));
        });
        let mut slow = open.recv_timeout(WATCHDOG)??;
        if fails {
            held.release();
            stage.wait(first, "exception: late (rejection false)");
        } else {
            let second = stage.load("");
            stage.wait(second, "loaded");
        }
        std::io::Write::write_all(&mut slow, b"console.log('never');")?;
        drop(slow);
        join_all(vec![reader]);
        assert_eq!(ends(&stage), [format!("1: refused: {refusal}")]);
        held.release();
        assert_eq!(stage.quit(), Outcome::Success);
        assert_eq!(ends(&stage).len(), 1);
        assert!(!stage.of(first).contains(&"log: never".to_owned()));
    }
    Ok(())
}

#[test]
fn a_reload_the_window_refuses_leaves_the_refresh_to_its_session() -> TestResult {
    let mut stage = Stage::open()?;
    let held = stage.engines.hold_next();
    let running = stage.load("");
    stage.wait(running, "loaded");
    refresh(&stage, running, 1, "console.log('hold');'kept'");
    held.wait();
    stage.native.set_scale(0.0);
    let refused = stage.load("");
    assert!(stage.of(refused)[0].starts_with("refused: "));
    stage.native.set_scale(2.0);
    held.release();
    stage.wait(running, "refresh 1: done kept");
    refresh(&stage, running, 2, "'still the one'");
    stage.wait(running, "refresh 2: done still the one");
    assert_eq!(stage.quit(), Outcome::Success);
    assert_eq!(ends(&stage), ["1: done kept", "2: done still the one"]);
    Ok(())
}

#[test]
fn closing_the_window_ends_the_refreshes_and_refuses_later_ones() -> TestResult {
    let mut stage = Stage::open()?;
    let session = stage.load("");
    stage.wait(session, "loaded");
    refresh(&stage, session, 1, "console.log('running');for(;;){}");
    stage.wait(session, "log: running");
    refresh(&stage, session, 2, "console.log('never');");
    stage.native.close_window();
    stage.native.settle();
    assert_eq!(*stage.exits.borrow(), [Outcome::Success]);
    stage.loader.refresh(asked(session, 3, MISSING));
    assert_eq!(
        ends(&stage),
        [
            "1: stopped",
            "2: stopped",
            "3: refused: the session does not have the window"
        ]
    );
    assert_eq!(
        stage.of(session).last().map(String::as_str),
        Some("refresh 3: refused: the session does not have the window")
    );
    Ok(())
}

/// An engine as its session started it.
struct Engine {
    /// [`dekto_js::Options::refresh`].
    told: bool,
    refreshes: dekto_js::Refreshes,
}

/// Starts real engines, and keeps the newest one.
fn engine_kept() -> (Rc<Spawn>, Rc<RefCell<Option<Engine>>>) {
    let kept = Rc::new(RefCell::new(None));
    let keeping = kept.clone();
    let spawn = Rc::new(move |options: dekto_js::Options, output| {
        let told = options.refresh;
        let engine = dekto_js::spawn(options, output)?;
        *keeping.borrow_mut() = Some(Engine {
            told,
            refreshes: engine.refreshes(),
        });
        Ok(engine)
    });
    (spawn, kept)
}

/// Asserts that an engine was started since the last call, and refuses refresh scripts.
fn assert_refuses(kept: &RefCell<Option<Engine>>, run: &str) {
    let engine = kept.take().expect("the run started an engine");
    assert!(!engine.told, "{run}");
    let posted = engine.refreshes.post(dekto_js::Refresh {
        number: 1,
        name: "refresh.js".into(),
        source: "console.log('refreshed');".into(),
    });
    assert_eq!(posted, Err(RefreshError::Disabled), "{run}");
}

#[test]
fn no_engine_of_a_run_without_dev_takes_refresh_scripts() -> TestResult {
    // `dekto-runner bundle.js`, which a packaged app without updates is too, and the same
    // with `--development`, which has the heap of `--dev` and nothing else of it.
    for development in [false, true] {
        let (spawn, kept) = engine_kept();
        let observer = Arc::new(Printed::default());
        let mut settings = Settings::of(observer, development, Scope::Single);
        settings.spawn = spawn;
        let mut single = Single::open(settings, super::reports::bundle(MOUNT), None)?;
        single.native.settle();
        assert_refuses(&kept, &format!("development {development}"));
        assert_eq!(single.close(), Outcome::Success);
    }
    // A packaged app with updates: the trial, then the package that replaces it.
    let launcher = Launcher::new();
    launcher.commit(4);
    launcher.install(5, HELLO);
    let watch = Watch::new();
    let (spawn, kept) = engine_kept();
    let launch = launcher.launch_to(watch.recorder.clone())?;
    let mut single = Single::launched_spawning(launch, spawn)?;
    watch.wait(&mut single.native, "loaded");
    assert_refuses(&kept, "trial");
    launcher.set_clock(STARTUP_DEADLINE);
    single.ticker().expect("a trial is judged").tick();
    watch.wait(&mut single.native, "log: package 4");
    assert_refuses(&kept, "fallback");
    assert_eq!(single.close(), Outcome::Success);
    Ok(())
}

#[test]
fn a_loader_of_a_run_without_dev_refuses_a_refresh_unread() {
    let watch = Watch::new();
    let (loader, host) = host(Config {
        window: dekto_gpui::Options::default(),
        development: true,
        observer: watch.recorder.clone(),
    });
    assert!(!host.settings().refreshes.is_on());
    loader.refresh(asked(1, 1, MISSING));
    assert_eq!(
        ends_of(watch.texts()),
        ["1: refused: this run takes no refresh scripts"]
    );
}

#[test]
fn only_a_run_that_takes_refreshes_shows_the_notice_of_a_build() -> TestResult {
    for (target, shown) in [
        (RefreshTarget::on as fn(_) -> _, Some("Build failed")),
        (RefreshTarget::off, None),
    ] {
        let launcher = Launcher::new();
        launcher.commit(4);
        let watch = Watch::new();
        let launch = launcher.launch_to(watch.recorder.clone())?;
        let refreshes = target(launch.observer.clone());
        let mut single = Single::launched_refreshing(launch, refreshes.clone())?;
        watch.wait(&mut single.native, "loaded");
        for session in 1..=2 {
            let session = SessionNumber::new(NonZeroU64::new(session).unwrap());
            refreshes.show_notice(session, dekto_gpui::DevNotice::new("Build failed"));
        }
        single.native.settle();
        assert_eq!(single.native.dev_notice().as_deref(), shown);
        assert_eq!(single.close(), Outcome::Success);
    }
    Ok(())
}

/// No launch with update settings takes refreshes, so this one is made to: were it ever
/// to, the judge's replacement would end them as a reload does.
#[test]
fn a_rejected_update_trial_ends_the_refreshes_of_its_session() -> TestResult {
    let launcher = Launcher::new();
    launcher.commit(4);
    launcher.install(5, HELLO);
    let watch = Watch::new();
    let launch = launcher.launch_to(watch.recorder.clone())?;
    // Through the observer the judge listens to, which no refresh may tell a verdict.
    let refreshes = RefreshTarget::on(launch.observer.clone());
    let serve = |session, number, source: &str| {
        let script = launcher.path(&format!("refresh.{number}.js"));
        std::fs::write(&script, source).unwrap();
        refreshes.serve(refreshes.ask(asked(session, number, script)));
    };
    let mut single = Single::launched_refreshing(launch, refreshes.clone())?;
    watch.wait(&mut single.native, "loaded");
    serve(1, 1, "console.log('running');for(;;){}");
    watch.wait(&mut single.native, "log: running");
    serve(1, 2, "console.log('never');");
    launcher.set_clock(STARTUP_DEADLINE);
    single.ticker().expect("a trial is judged").tick();
    watch.wait(&mut single.native, "log: package 4");
    serve(1, 3, "");
    serve(2, 4, "'fallback'");
    watch.wait(&mut single.native, "refresh 4: done fallback");
    assert_eq!(single.close(), Outcome::Success);
    let texts = watch.texts();
    assert_eq!(
        ends_of(texts.clone()),
        [
            "1: replaced",
            "2: replaced",
            "3: refused: the session does not have the window",
            "4: done fallback"
        ]
    );
    let rejected = update("package 5 rejected: no first commit in time");
    assert!(texts.contains(&rejected), "{texts:?}");
    Ok(())
}
