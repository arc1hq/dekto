//! A trial the judge rejects is replaced in its window, once, by the package the store
//! would launch next; the window says that the app stopped only when nothing replaces it.
use super::{
    reports::signalling,
    stage::{HELLO, Single, WATCHDOG, Watch},
    stops::REJECTED,
    uncaught::{MOUNT, exception, inside_the_window},
    updates::{Launcher, count, holding_the_verdict, update, verdicts},
};
use crate::{Observer, Outcome};
use std::sync::{Arc, mpsc};
use tansy_js::Output;
use tansy_updates::{SETTLE, STARTUP_DEADLINE};

/// A bundle that throws as it starts, before it commits anything.
pub(super) fn throws(name: &str) -> String {
    format!("{HELLO}console.log('{name}');throw Error('bad update')")
}

/// A process launched with `launcher`'s settings whose engines signal each output `picked`
/// picks once its session has handled it, with every report going to `observer`.
pub(super) fn launched(
    launcher: &Launcher,
    observer: Arc<dyn Observer>,
    picked: fn(&Output) -> bool,
) -> (Single, mpsc::Receiver<()>) {
    let (spawn, exceptions) = signalling(picked);
    let launch = launcher.launch_to(observer).unwrap();
    (
        Single::launched_spawning(launch, spawn).unwrap(),
        exceptions,
    )
}

/// What the window shows once the main thread has settled: how many nodes, and whether
/// it says that the app stopped.
pub(super) fn shown(single: &mut Single) -> (Option<usize>, bool) {
    single.native.settle();
    let nodes = single.native.inspect(|tree| tree.nodes().count());
    let notice = single.native.stop_notice().is_some_and(inside_the_window);
    (nodes, notice)
}

/// The highest session number `watch` saw: the replacements made, plus one.
pub(super) fn sessions(watch: &Watch) -> Option<u64> {
    watch.all().iter().filter_map(|seen| seen.session).max()
}

#[test]
fn a_trial_that_throws_at_startup_is_replaced_by_current_and_never_shows_the_stop_notice() {
    let launcher = Launcher::new();
    launcher.commit(4);
    launcher.install(5, &throws("package 5"));
    let watch = Watch::new();
    let (observer, held) = holding_the_verdict(&watch);
    let (mut single, exceptions) = launched(&launcher, observer, exception);
    // The trial's exception has been handled and its rejection recorded; nothing has
    // replaced it yet.
    exceptions.recv_timeout(WATCHDOG).unwrap();
    held.wait();
    assert_eq!(shown(&mut single), (Some(1), false), "{:?}", watch.texts());
    let state = launcher.state();
    assert_eq!(state["trial"], serde_json::Value::Null);
    assert_eq!(state["current"], 4);
    assert_eq!(state["highest"], 5);
    held.release();
    watch.wait(&mut single.native, "log: package 4");
    watch.wait(&mut single.native, "applied");
    assert_eq!(shown(&mut single), (Some(2), false));
    // The exit status is that of the session the window shows.
    assert_eq!(single.close(), Outcome::Success);
    let texts = watch.texts();
    assert_eq!(texts[0], update("trying package 5"));
    assert_eq!(
        verdicts(&watch, 5),
        [update("package 5 rejected: it stopped")]
    );
    assert_eq!(
        count(
            &watch,
            &update("package 5 rejected (it stopped); running package 4")
        ),
        1,
        "{texts:?}"
    );
    assert_eq!(sessions(&watch), Some(2));
    assert_eq!(launcher.state(), state, "a replacement writes nothing");
    let next = Watch::new();
    let mut single = launcher.open(&next);
    next.wait(&mut single.native, "log: package 4");
    assert_eq!(single.close(), Outcome::Success);
    assert_eq!(next.texts()[0], update("running package 4"));
}

#[test]
fn a_trial_that_never_commits_is_replaced_by_current_at_the_startup_deadline() {
    let launcher = Launcher::new();
    launcher.commit(4);
    launcher.install(5, HELLO);
    let watch = Watch::new();
    let mut single = launcher.open(&watch);
    let ticker = single.ticker().expect("a trial is judged");
    watch.wait(&mut single.native, "loaded");
    assert_eq!(count(&watch, "log: package 4"), 0);
    launcher.set_clock(STARTUP_DEADLINE);
    ticker.tick();
    watch.wait(&mut single.native, "log: package 4");
    watch.wait(&mut single.native, "applied");
    assert_eq!(shown(&mut single), (Some(2), false));
    assert_eq!(launcher.state()["trial"], serde_json::Value::Null);
    assert_eq!(single.close(), Outcome::Success);
    assert_eq!(
        verdicts(&watch, 5),
        [update("package 5 rejected: no first commit in time")]
    );
    assert_eq!(
        count(
            &watch,
            &update("package 5 rejected (no first commit in time); running package 4")
        ),
        1,
        "{:?}",
        watch.texts()
    );
}

#[test]
fn a_trial_with_nothing_stored_behind_it_is_replaced_by_the_embedded_package() {
    let launcher = Launcher::new();
    launcher.install(5, &throws("package 5"));
    let watch = Watch::new();
    let mut single = launcher.open(&watch);
    watch.wait(&mut single.native, "log: embedded");
    watch.wait(&mut single.native, "applied");
    assert_eq!(shown(&mut single), (Some(2), false));
    assert_eq!(single.close(), Outcome::Success);
    assert_eq!(
        count(
            &watch,
            &update("package 5 rejected (it stopped); running the embedded package 1")
        ),
        1,
        "{:?}",
        watch.texts()
    );
}

#[test]
fn a_replacement_that_also_throws_shows_the_stop_notice_and_is_not_replaced() {
    let launcher = Launcher::new();
    launcher.commit_source(4, &throws("package 4"));
    launcher.install(5, &throws("package 5"));
    let watch = Watch::new();
    let (mut single, exceptions) = launched(&launcher, watch.recorder.clone(), exception);
    // The main thread starts the replacement; then the trial's exception and the
    // replacement's have both been handled.
    watch.wait(&mut single.native, "log: package 4");
    exceptions.recv_timeout(WATCHDOG).unwrap();
    exceptions.recv_timeout(WATCHDOG).unwrap();
    assert_eq!(shown(&mut single), (Some(1), true), "{:?}", watch.texts());
    assert_eq!(single.close(), Outcome::Failed);
    let texts = watch.texts();
    assert_eq!(
        count(
            &watch,
            &update("package 5 rejected (it stopped); running package 4")
        ),
        1,
        "{texts:?}"
    );
    assert_eq!(sessions(&watch), Some(2), "exactly one replacement");
    // A replacement's stop is an ordinary app's: nothing is recorded for it.
    assert_eq!(verdicts(&watch, 4), Vec::<String>::new());
    assert_eq!(launcher.state()["current"], 4);
}

#[test]
fn a_current_package_that_fails_its_launch_check_is_passed_over_for_the_next() {
    let launcher = Launcher::new();
    launcher.commit(4);
    // Only the trial is checked when the launch chooses it.
    std::fs::write(launcher.store().join("packages/4/bundle.js"), "changed").unwrap();
    launcher.install(5, &throws("package 5"));
    let watch = Watch::new();
    let mut single = launcher.open(&watch);
    watch.wait(&mut single.native, "log: embedded");
    watch.wait(&mut single.native, "applied");
    assert_eq!(shown(&mut single), (Some(2), false));
    assert_eq!(single.close(), Outcome::Success);
    let texts = watch.texts();
    let passed_over = update("package 4 cannot replace the rejected trial: packages/4: ");
    assert!(
        texts.iter().any(|text| text.starts_with(&passed_over)),
        "{texts:?}"
    );
    assert_eq!(
        count(
            &watch,
            &update("package 5 rejected (it stopped); running the embedded package 1")
        ),
        1,
        "{texts:?}"
    );
    assert_eq!(count(&watch, "log: package 4"), 0);
}

#[test]
fn a_stopped_trial_nothing_can_replace_shows_the_stop_notice() {
    let launcher = Launcher::new();
    launcher.commit(4);
    std::fs::write(launcher.store().join("packages/4/bundle.js"), "changed").unwrap();
    // The embedded package's files are checked only when it runs.
    std::fs::write(launcher.path("embedded/bundle.js"), "changed").unwrap();
    launcher.install(5, &throws("package 5"));
    let watch = Watch::new();
    let (mut single, exceptions) = launched(&launcher, watch.recorder.clone(), exception);
    // Whichever of the judge and the JS thread is first, the notice is queued once both
    // are done.
    watch.wait(
        &mut single.native,
        &update("package 5 rejected (it stopped); nothing can replace it"),
    );
    exceptions.recv_timeout(WATCHDOG).unwrap();
    assert_eq!(shown(&mut single), (Some(1), true), "{:?}", watch.texts());
    assert_eq!(single.close(), Outcome::Failed);
    let texts = watch.texts();
    for candidate in ["package 4", "the embedded package 1"] {
        let failed = update(&format!("{candidate} cannot replace the rejected trial: "));
        assert!(
            texts.iter().any(|text| text.starts_with(&failed)),
            "{texts:?}"
        );
    }
    assert_eq!(sessions(&watch), Some(1));
}

#[test]
fn a_replacement_the_window_refuses_leaves_the_trial_showing_the_stop_notice() {
    let launcher = Launcher::new();
    launcher.commit(4);
    launcher.install(5, &throws("package 5"));
    let watch = Watch::new();
    let (observer, held) = holding_the_verdict(&watch);
    let (mut single, exceptions) = launched(&launcher, observer, exception);
    exceptions.recv_timeout(WATCHDOG).unwrap();
    held.wait();
    // The window cannot start a session at this scale.
    single.native.set_scale(0.0);
    held.release();
    watch.wait_for(
        &mut single.native,
        |text| text.starts_with("refused: "),
        "a refusal",
    );
    single.native.set_scale(1.0);
    assert_eq!(shown(&mut single), (Some(1), true), "{:?}", watch.texts());
    assert_eq!(single.close(), Outcome::Failed);
    assert_eq!(count(&watch, "log: package 4"), 0);
}

#[test]
fn a_committed_trial_that_stops_later_shows_the_stop_notice() {
    let launcher = Launcher::new();
    launcher.install(
        5,
        &format!(
            "{HELLO}__tansy.listenEnvironment((now)=>{{
                 if(now.window.width===700){{throw Error('late')}}
             }});{MOUNT}"
        ),
    );
    let watch = Watch::new();
    let (mut single, exceptions) = launched(&launcher, watch.recorder.clone(), exception);
    let ticker = single.ticker().expect("a trial is judged");
    watch.wait(&mut single.native, "applied");
    launcher.set_clock(SETTLE);
    ticker.tick();
    watch.wait(&mut single.native, &update("package 5 committed"));
    single.native.resize(700.0, 500.0);
    // Environment changes are published on the window's timer.
    single.native.advance_clock(1_000);
    watch.wait_for(
        &mut single.native,
        |text| text.starts_with("exception: "),
        "the late exception",
    );
    exceptions.recv_timeout(WATCHDOG).unwrap();
    assert_eq!(shown(&mut single), (Some(2), true), "{:?}", watch.texts());
    assert_eq!(single.close(), Outcome::Failed);
    assert_eq!(sessions(&watch), Some(1));
}

#[test]
fn a_current_package_that_throws_shows_the_stop_notice_and_is_not_replaced() {
    let launcher = Launcher::new();
    launcher.commit_source(4, &throws("package 4"));
    let watch = Watch::new();
    let (mut single, exceptions) = launched(&launcher, watch.recorder.clone(), exception);
    assert!(single.ticker().is_none(), "only a trial is judged");
    exceptions.recv_timeout(WATCHDOG).unwrap();
    assert_eq!(shown(&mut single), (Some(1), true), "{:?}", watch.texts());
    assert_eq!(single.close(), Outcome::Failed);
    assert_eq!(sessions(&watch), Some(1));
    assert_eq!(count(&watch, "log: embedded"), 0);
}

#[test]
fn a_current_package_that_cannot_replace_the_trial_leaves_it_to_the_previous_one() {
    let launcher = Launcher::new();
    launcher.commit(3);
    launcher.commit(4);
    std::fs::write(launcher.store().join("packages/4/bundle.js"), "changed").unwrap();
    launcher.install(5, &throws("package 5"));
    let watch = Watch::new();
    let mut single = launcher.open(&watch);
    watch.wait(&mut single.native, "log: package 3");
    watch.wait(&mut single.native, "applied");
    assert_eq!(shown(&mut single), (Some(2), false));
    assert_eq!(single.close(), Outcome::Success);
    assert_eq!(
        count(
            &watch,
            &update("package 5 rejected (it stopped); running the previous package 3")
        ),
        1,
        "{:?}",
        watch.texts()
    );
}

#[test]
fn a_trial_the_window_stops_is_replaced_without_the_notice_its_main_thread_owes() {
    let launcher = Launcher::new();
    launcher.commit(4);
    // The window rejects its second batch, and its JS never returns to take the stop in:
    // only the main thread announces it.
    launcher.install(5, &format!("{HELLO}{MOUNT}{REJECTED}for(;;){{}}"));
    let watch = Watch::new();
    let (observer, held) = holding_the_verdict(&watch);
    let batch = |output: &Output| matches!(output, Output::Batch(_));
    let (mut single, batches) = launched(&launcher, observer, batch);
    // Both batches are queued; the window applies the first and rejects the second.
    batches.recv_timeout(WATCHDOG).unwrap();
    batches.recv_timeout(WATCHDOG).unwrap();
    watch.wait_for(
        &mut single.native,
        |text| text.starts_with("stopped: "),
        "the rejected batch",
    );
    held.wait();
    assert_eq!(shown(&mut single), (Some(2), false), "{:?}", watch.texts());
    held.release();
    watch.wait(&mut single.native, "log: package 4");
    assert_eq!(single.close(), Outcome::Success);
    assert_eq!(
        count(
            &watch,
            &update("package 5 rejected (it stopped); running package 4")
        ),
        1,
        "{:?}",
        watch.texts()
    );
}

#[test]
fn a_trial_that_never_commits_and_nothing_can_replace_runs_on() {
    let launcher = Launcher::new();
    std::fs::write(launcher.path("embedded/bundle.js"), "changed").unwrap();
    launcher.install(5, HELLO);
    let watch = Watch::new();
    let mut single = launcher.open(&watch);
    let ticker = single.ticker().expect("a trial is judged");
    watch.wait(&mut single.native, "loaded");
    launcher.set_clock(STARTUP_DEADLINE);
    ticker.tick();
    watch.wait(
        &mut single.native,
        &update("package 5 rejected (no first commit in time); nothing can replace it"),
    );
    // It has not stopped, so nothing says it did.
    assert_eq!(shown(&mut single), (Some(1), false));
    assert_eq!(single.close(), Outcome::Success);
    assert_eq!(sessions(&watch), Some(1));
}
