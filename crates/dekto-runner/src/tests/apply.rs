//! `Updates.applyPending()`: the first session of a launch that is not a trial asks to try
//! the installed package now, and the window runs it as a trial, judged exactly as a
//! launched one, with its fallback in the same window; every refusal changes nothing.
use super::{
    fallback::{launched, sessions, shown, throws},
    stage::{HELLO, Held, Single, Stage, WATCHDOG, Watch, hold},
    uncaught::{MOUNT, exception},
    update_source::{latest, publish},
    update_status::{LOGS_STATUS, json},
    updates::{Launcher, count, holding_the_verdict, mounting, update, verdicts},
};
use crate::{Outcome, session::Spawn};
use dekto_js::Output;
use dekto_net::testing::tls::{Reply, TlsServer};
use dekto_updates::{
    HttpsSource, SETTLE, STARTUP_DEADLINE, Store, StoreError, testing::tls::trusted,
};
use std::{
    rc::Rc,
    sync::{Arc, Mutex},
    time::Duration,
};

/// Logs `name` and its update status, commits one node, and once the window is 700 points
/// wide asks twice to apply the pending package, logging both answers.
fn applying(name: &str) -> String {
    applying_after(name, "")
}

/// [`applying`], which runs `first` before it asks, and once the window is 800 points wide
/// logs `later`, its status and the answer to a third request.
fn applying_after(name: &str, first: &str) -> String {
    format!(
        "{HELLO}console.log('{name}');{LOGS_STATUS}let asked=false;
         __dekto.listenEnvironment((now)=>{{
             if(!asked&&now.window.width===700){{asked=true;{first}
                 console.log('apply '+__dekto.applyUpdate()+' '+__dekto.applyUpdate());}}
             if(now.window.width===800){{
                 console.log('later '+show()+' '+__dekto.applyUpdate());}}
         }});{MOUNT}"
    )
}

const INSTALLED: &str = "installed package 5 from the update source; the next launch tries it";

/// A checking launcher whose current package 4 asks to apply at 700 points wide, and whose
/// source publishes `trial` as package 5.
fn launcher_with(trial: &str) -> Launcher {
    let launcher = Launcher::new().checking();
    launcher.commit_source(4, &applying("package 4"));
    publish(&launcher, 5, trial);
    launcher
}

/// A checking launcher whose current package 4 holds its JS thread at `console.log('hold')`
/// before it asks at 700 points wide, and whose source publishes `trial` as package 5;
/// the test's end of the hold, and the process, its window open.
fn held_before_asking(trial: &str, watch: &Watch) -> (Launcher, Held, Single) {
    let launcher = Launcher::new().checking();
    launcher.commit_source(4, &applying_after("package 4", "console.log('hold');"));
    publish(&launcher, 5, trial);
    let (held, single) = holding_the_first(&launcher, watch);
    (launcher, held, single)
}

/// A process launched by `launcher` whose first engine's JS thread holds at
/// `console.log('hold')`, its window open, and the test's end of the hold.
pub(super) fn holding_the_first(launcher: &Launcher, watch: &Watch) -> (Held, Single) {
    let (stop, held) = hold();
    let first = Mutex::new(Some(stop));
    let spawn: Rc<Spawn> = Rc::new(move |options, sink: Box<dyn Fn(Output) + Send>| {
        let stop = first.lock().unwrap().take();
        dekto_js::spawn(options, move |output| {
            if let (Some(stop), Output::Console { text, .. }) = (&stop, &output)
                && text == "hold"
            {
                stop.here();
                return;
            }
            sink(output);
        })
    });
    let launch = launcher.launch_to(watch.recorder.clone()).unwrap();
    let single = Single::launched_spawning(launch, spawn).unwrap();
    (held, single)
}

/// Waits until the check installed package 5 and package 4 is in the window, then makes
/// the window 700 points wide, which makes package 4 ask.
pub(super) fn ask(watch: &Watch, single: &mut Single) {
    watch.wait(&mut single.native, &update(INSTALLED));
    watch.wait_of(&mut single.native, 1, "applied");
    single.native.resize(700.0, 500.0);
    // Environment changes are published on the window's timer.
    single.native.advance_clock(1_000);
}

/// The trial's counted launches in `store`'s state.json, read on any thread.
fn launches_in(store: &std::path::Path) -> Option<u64> {
    let state: serde_json::Value =
        serde_json::from_slice(&std::fs::read(store.join("state.json")).unwrap()).unwrap();
    state["trial"]["launches"].as_u64()
}

#[test]
fn a_package_applied_now_runs_in_the_window_as_a_trial_and_commits_once_it_settles() {
    let launcher = launcher_with(&format!("{HELLO}{LOGS_STATUS}{MOUNT}"));
    let watch = Watch::new();
    // What state.json said as package 5's engine started, before its bundle ran.
    let counted = Arc::new(Mutex::new(Vec::new()));
    let spawn: Rc<Spawn> = Rc::new({
        let counted = counted.clone();
        let store = launcher.store();
        move |options: dekto_js::Options, sink| {
            if options.name.ends_with("packages/5/bundle.js") {
                counted.lock().unwrap().push(launches_in(&store));
            }
            dekto_js::spawn(options, sink)
        }
    });
    let launch = launcher.launch_to(watch.recorder.clone()).unwrap();
    let mut single = Single::launched_spawning(launch, spawn).unwrap();
    assert!(
        single.ticker().is_none(),
        "nothing is judged before an apply"
    );
    ask(&watch, &mut single);
    // Asked once: the second request in the process is refused.
    watch.wait(&mut single.native, "log: apply true false");
    let trial = format!("log: status {}", json("stored", 5, true, None, "installed"));
    watch.wait_of(&mut single.native, 2, &trial);
    watch.wait_of(&mut single.native, 2, "applied");
    // Counted on storage before package 5's engine started.
    assert_eq!(*counted.lock().unwrap(), [Some(1)]);
    assert_eq!(count(&watch, &update("trying package 5")), 1);
    let ticker = single.ticker().expect("an applied trial is judged");
    launcher.set_clock(SETTLE);
    ticker.tick();
    watch.wait(&mut single.native, &update("package 5 committed"));
    let judged = format!(
        "log: change {}",
        json("stored", 5, false, None, "installed")
    );
    watch.wait_of(&mut single.native, 2, &judged);
    let state = launcher.state();
    assert_eq!(
        (&state["current"], &state["previous"], &state["trial"]),
        (&5.into(), &4.into(), &serde_json::Value::Null)
    );
    assert!(!shown(&mut single).1);
    // The window shows package 5, and its clean quit records nothing more.
    assert_eq!(single.close(), Outcome::Success);
    assert_eq!(verdicts(&watch, 5), [update("package 5 committed")]);
    assert_eq!(launcher.state(), state);
    assert_eq!(sessions(&watch), Some(2));
    // The next launch runs it as current.
    let next = Watch::new();
    let mut single = launcher.open(&next);
    next.wait(&mut single.native, "applied");
    assert_eq!(single.close(), Outcome::Success);
    assert_eq!(next.texts()[0], update("running package 5"));
}

#[test]
fn an_applied_trial_that_throws_is_replaced_by_current_without_the_stop_notice() {
    let launcher = launcher_with(&throws("package 5"));
    let watch = Watch::new();
    let (observer, held) = holding_the_verdict(&watch);
    let (mut single, exceptions) = launched(&launcher, observer, exception);
    ask(&watch, &mut single);
    // The main thread starts the trial's session.
    watch.wait_of(&mut single.native, 2, "log: package 5");
    // The trial's exception has been handled and its rejection recorded; nothing has
    // replaced it yet, and its notice is held.
    exceptions.recv_timeout(WATCHDOG).unwrap();
    held.wait();
    assert!(!shown(&mut single).1, "{:?}", watch.texts());
    let state = launcher.state();
    assert_eq!(
        (&state["current"], &state["trial"], &state["highest"]),
        (&4.into(), &serde_json::Value::Null, &5.into())
    );
    held.release();
    watch.wait_of(&mut single.native, 3, "log: package 4");
    watch.wait_of(&mut single.native, 3, "applied");
    assert!(!shown(&mut single).1);
    assert_eq!(single.close(), Outcome::Success);
    assert_eq!(
        verdicts(&watch, 5),
        [update("package 5 rejected: it stopped")]
    );
    let replaced = update("package 5 rejected (it stopped); running package 4");
    assert_eq!(count(&watch, &replaced), 1, "{:?}", watch.texts());
    // One apply and one fallback: the fallback, already 700 points wide, never asks.
    assert_eq!(sessions(&watch), Some(3));
    assert_eq!(count(&watch, "log: apply true false"), 1);
    assert_eq!(launcher.state(), state, "a replacement writes nothing");
}

#[test]
fn an_applied_trial_that_never_commits_is_replaced_at_its_startup_deadline() {
    let launcher = launcher_with(&format!("{HELLO}console.log('package 5');"));
    let watch = Watch::new();
    let mut single = launcher.open(&watch);
    ask(&watch, &mut single);
    watch.wait_of(&mut single.native, 2, "log: package 5");
    let ticker = single.ticker().expect("an applied trial is judged");
    launcher.set_clock(STARTUP_DEADLINE);
    ticker.tick();
    let replaced = update("package 5 rejected (no first commit in time); running package 4");
    watch.wait(&mut single.native, &replaced);
    watch.wait_of(&mut single.native, 3, "log: package 4");
    // What replaces an applied trial keeps the launch's check.
    let fallback = format!(
        "log: status {}",
        json("stored", 4, false, None, "installed")
    );
    watch.wait_of(&mut single.native, 3, &fallback);
    assert_eq!(single.close(), Outcome::Success);
    assert_eq!(
        verdicts(&watch, 5),
        [update("package 5 rejected: no first commit in time")]
    );
    assert_eq!(launcher.state()["trial"], serde_json::Value::Null);
    assert_eq!(launcher.state()["current"], 4);
}

#[test]
fn quitting_during_an_applied_trial_records_it_as_a_launch_that_showed_nothing() {
    let launcher = launcher_with(&format!("{HELLO}console.log('package 5');"));
    // The apply begins long after a launched trial's deadline: its own count from the
    // apply, so the quit comes before them.
    launcher.set_clock(STARTUP_DEADLINE.saturating_mul(2));
    let watch = Watch::new();
    let mut single = launcher.open(&watch);
    ask(&watch, &mut single);
    watch.wait_of(&mut single.native, 2, "loaded");
    assert_eq!(launcher.trial_launches(), Some(1));
    assert_eq!(single.close(), Outcome::Success);
    assert_eq!(
        verdicts(&watch, 5),
        [update(
            "package 5 not judged: the app quit before its first commit"
        )]
    );
    assert_eq!(launcher.trial_launches(), Some(0));
}

#[test]
fn an_applied_trial_the_window_refuses_did_not_run_so_nothing_is_judged_or_counted() {
    let watch = Watch::new();
    let (launcher, held, mut single) = held_before_asking(&mounting("package 5"), &watch);
    ask(&watch, &mut single);
    // Package 4's JS is about to ask, and the window cannot start a session at this scale.
    held.wait();
    single.native.set_scale(0.0);
    held.release();
    let refused = watch.wait_for(
        &mut single.native,
        |text| text.starts_with("refused: "),
        "the window's refusal",
    );
    single.native.set_scale(1.0);
    watch.wait(
        &mut single.native,
        &update("package 5 is not applied now: the window refused it"),
    );
    // Counted by the apply, then written back: nothing ran. The apply still holds the store.
    assert_eq!(launcher.trial_launches(), Some(0), "{refused}");
    assert!(matches!(
        Store::open(&launcher.store()),
        Err(StoreError::Busy)
    ));
    let before = shown(&mut single);
    assert_eq!(before, (Some(2), false));
    // Past the startup deadline of a trial that never started, nothing is judged.
    let ticker = single.ticker().expect("the apply took the store");
    launcher.set_clock(STARTUP_DEADLINE.saturating_mul(2));
    ticker.tick();
    assert_eq!(shown(&mut single), before);
    // Package 4 runs on: it hears the window, its status still names package 5 as
    // pending, and it may not ask again.
    single.native.resize(800.0, 500.0);
    single.native.advance_clock(1_000);
    let later = format!(
        "log: later {} false",
        json("stored", 4, false, Some(5), "installed")
    );
    watch.wait_of(&mut single.native, 1, &later);
    watch.wait_of(&mut single.native, 1, "log: apply true false");
    // The quit comes after the tick: nothing was recorded for either.
    assert_eq!(single.close(), Outcome::Success);
    assert!(verdicts(&watch, 5).is_empty(), "{:?}", watch.texts());
    assert_eq!(launcher.trial_launches(), Some(0));
    // Reported once the window took the request, before it refused the session.
    assert_eq!(count(&watch, &update("trying package 5")), 1);
    let replaced = watch.all().into_iter().filter(|seen| {
        seen.session.is_some_and(|session| session > 1) && !seen.what.starts_with("refused: ")
    });
    assert_eq!(replaced.count(), 0, "{:?}", watch.texts());
    assert_eq!(count(&watch, "log: package 5"), 0);
    // The next launch tries it, as its first counted launch.
    launcher.set_clock(Duration::ZERO);
    let next = Watch::new();
    let mut single = launcher.open(&next);
    next.wait(&mut single.native, "applied");
    assert_eq!(next.texts()[0], update("trying package 5"));
    assert_eq!(launcher.trial_launches(), Some(1));
    drop(single);
}

#[test]
fn a_window_that_closes_during_an_apply_quits_as_a_trial_that_showed_nothing() {
    let watch = Watch::new();
    let (launcher, held, mut single) = held_before_asking(&mounting("package 5"), &watch);
    ask(&watch, &mut single);
    held.wait();
    held.release();
    // Requested, and closed before the window took it.
    watch.wait_still(&update("trying package 5"));
    assert_eq!(launcher.trial_launches(), Some(1));
    assert_eq!(single.close(), Outcome::Success);
    // The quit's one write is the verdict of a clean quit before the first commit.
    assert_eq!(
        verdicts(&watch, 5),
        [update(
            "package 5 not judged: the app quit before its first commit"
        )]
    );
    assert_eq!(launcher.trial_launches(), Some(0));
    let unapplied = update("package 5 is not applied now");
    assert!(
        !watch
            .texts()
            .iter()
            .any(|text| text.starts_with(&unapplied)),
        "{:?}",
        watch.texts()
    );
    assert_eq!(sessions(&watch), Some(1), "{:?}", watch.texts());
}

#[test]
fn a_pending_package_that_fails_its_launch_check_is_reported_and_the_app_runs_on() {
    let launcher = launcher_with(&mounting("package 5"));
    let watch = Watch::new();
    let mut single = launcher.open(&watch);
    watch.wait(&mut single.native, &update(INSTALLED));
    std::fs::write(
        launcher.store().join("packages/5/bundle.js"),
        mounting("tampered"),
    )
    .unwrap();
    ask(&watch, &mut single);
    let refused = watch.wait_for(
        &mut single.native,
        |text| text.starts_with(&update("package 5 is not applied now: packages/5: ")),
        "the refusal",
    );
    watch.wait(&mut single.native, "log: apply true false");
    // Counted before the check, as a launch that died would be; the next launch's
    // choice drops it.
    assert_eq!(launcher.trial_launches(), Some(1));
    assert!(!shown(&mut single).1);
    assert_eq!(single.close(), Outcome::Success);
    assert_eq!(sessions(&watch), Some(1), "{refused}");
    assert_eq!(count(&watch, "log: tampered"), 0);
    assert_eq!(count(&watch, &update("trying package 5")), 0);
    assert!(verdicts(&watch, 5).is_empty(), "{:?}", watch.texts());
}

#[test]
fn a_pending_package_that_cannot_run_as_a_script_is_rejected_and_the_app_runs_on() {
    let launcher = Launcher::new().checking();
    launcher.commit_source(4, &applying("package 4"));
    // Signed as it is, so it passes the launch check, but it is not UTF-8.
    launcher.write("source/5", 5, &[0xff], &[], dekto_core::PROTOCOL_VERSION);
    latest(&launcher.source(), 5, "5");
    let watch = Watch::new();
    let mut single = launcher.open(&watch);
    ask(&watch, &mut single);
    watch.wait(
        &mut single.native,
        &update("package 5 rejected: it stopped"),
    );
    watch.wait(&mut single.native, "log: apply true false");
    assert!(
        watch.texts().iter().any(|text| text.starts_with(&update(
            "package 5 is not applied now: it cannot run: bundle is not UTF-8"
        ))),
        "{:?}",
        watch.texts()
    );
    assert_eq!(launcher.state()["trial"], serde_json::Value::Null);
    assert_eq!(launcher.state()["current"], 4);
    assert!(!shown(&mut single).1);
    assert_eq!(single.close(), Outcome::Success);
    assert_eq!(sessions(&watch), Some(1));
}

/// Launches `launcher` with its store's root read-only while the launch chooses, so the
/// trial's launch cannot be counted and it stays pending; the root is writable again before
/// the launch returns, so an apply can count it.
fn uncounted(launcher: &Launcher, watch: &Watch) -> Single {
    use std::os::unix::fs::PermissionsExt;
    let root = launcher.store();
    let writable = std::fs::metadata(&root).unwrap().permissions();
    std::fs::set_permissions(&root, std::fs::Permissions::from_mode(0o555)).unwrap();
    let launch = launcher.launch_to(watch.recorder.clone());
    std::fs::set_permissions(&root, writable).unwrap();
    assert_eq!(
        count(
            watch,
            &update("package 5 is not tried: its launch could not be counted")
        ),
        1,
        "{:?}",
        watch.texts()
    );
    Single::launched(launch.unwrap()).unwrap()
}

#[test]
fn a_trial_its_launch_could_not_count_is_applied_without_an_update_source() {
    let launcher = Launcher::new();
    launcher.commit_source(4, &applying("package 4"));
    launcher.install(5, &format!("{HELLO}{LOGS_STATUS}{MOUNT}"));
    let watch = Watch::new();
    let mut single = uncounted(&launcher, &watch);
    assert!(!single.checks_source());
    let pending = format!("log: status {}", json("stored", 4, false, Some(5), "none"));
    watch.wait_of(&mut single.native, 1, &pending);
    assert_eq!(launcher.trial_launches(), Some(0));
    watch.wait_of(&mut single.native, 1, "applied");
    single.native.resize(700.0, 500.0);
    single.native.advance_clock(1_000);
    watch.wait(&mut single.native, "log: apply true false");
    let trial = format!("log: status {}", json("stored", 5, true, None, "none"));
    watch.wait_of(&mut single.native, 2, &trial);
    watch.wait_of(&mut single.native, 2, "applied");
    assert_eq!(launcher.trial_launches(), Some(1));
    let ticker = single.ticker().expect("an applied trial is judged");
    launcher.set_clock(SETTLE);
    ticker.tick();
    watch.wait(&mut single.native, &update("package 5 committed"));
    assert_eq!(single.close(), Outcome::Success);
    assert_eq!(launcher.state()["current"], 5);
    assert_eq!(sessions(&watch), Some(2));
}

#[test]
fn asking_while_the_source_is_checked_is_refused_without_asking_the_runner() {
    // Every request stalls, so the check stays `checking` until the server goes; a read
    // timeout of twice WATCHDOG never ends it first.
    let server = TlsServer::start(|_| Reply::Stall(Vec::new())).unwrap();
    let config = trusted().with_read_timeout(2 * WATCHDOG);
    let source = HttpsSource::new(&server.url("/u"), config).unwrap();
    let launcher = Launcher::new().fetching(source);
    launcher.commit_source(4, &applying_after("package 4", ""));
    launcher.install(5, &mounting("package 5"));
    let watch = Watch::new();
    let mut single = uncounted(&launcher, &watch);
    let checking = format!(
        "log: status {}",
        json("stored", 4, false, Some(5), "checking")
    );
    watch.wait_of(&mut single.native, 1, &checking);
    watch.wait_of(&mut single.native, 1, "applied");
    single.native.resize(700.0, 500.0);
    single.native.advance_clock(1_000);
    watch.wait_of(&mut single.native, 1, "log: apply false false");
    assert_eq!(launcher.trial_launches(), Some(0));
    // Once the check ends, the app may ask: the refusal never reached the runner, whose
    // one request per process is still unused.
    drop(server);
    let failed = format!(
        "log: change {}",
        json("stored", 4, false, Some(5), "failed")
    );
    watch.wait_of(&mut single.native, 1, &failed);
    single.native.resize(800.0, 500.0);
    single.native.advance_clock(1_000);
    let later = format!(
        "log: later {} true",
        json("stored", 4, false, Some(5), "failed")
    );
    watch.wait_of(&mut single.native, 1, &later);
    watch.wait_of(&mut single.native, 2, "log: package 5");
    assert_eq!(launcher.trial_launches(), Some(1));
    assert_eq!(single.close(), Outcome::Success);
}

/// Opens `launcher`, makes its first session ask to apply, waits for it to log `logged`,
/// and returns every report once the app has quit; nothing replaced the session.
fn refused(launcher: &Launcher, logged: &str) -> Watch {
    let watch = Watch::new();
    let mut single = launcher.open(&watch);
    watch.wait_of(&mut single.native, 1, "applied");
    single.native.resize(700.0, 500.0);
    single.native.advance_clock(1_000);
    watch.wait_of(&mut single.native, 1, logged);
    assert_eq!(single.close(), Outcome::Success);
    assert_eq!(sessions(&watch), Some(1));
    watch
}

#[test]
fn nothing_pending_a_running_trial_or_no_update_settings_refuse_and_change_nothing() {
    // Nothing pending: no source, and the store holds only current.
    let launcher = Launcher::new();
    launcher.commit_source(4, &applying("package 4"));
    let before = std::fs::read(launcher.store().join("state.json")).unwrap();
    refused(&launcher, "log: apply false false");
    assert_eq!(
        std::fs::read(launcher.store().join("state.json")).unwrap(),
        before
    );
    // The session runs the trial.
    let launcher = Launcher::new();
    launcher.install(5, &applying("package 5"));
    let watch = refused(&launcher, "log: apply false false");
    assert_eq!(count(&watch, &update("trying package 5")), 1);
    // No update settings: a runner given a plain bundle.
    let source = applying("plain");
    let mut stage = Stage::open_loaded(source.strip_prefix(HELLO).unwrap()).unwrap();
    stage.wait(1, "applied");
    stage.native.resize(700.0, 500.0);
    stage.native.advance_clock(1_000);
    stage.wait(1, "log: apply false false");
    assert_eq!(stage.quit(), Outcome::Success);
}
