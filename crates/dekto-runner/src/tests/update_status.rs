//! What each session's JS reads as its update status (host interface 4): the launch's
//! choice before the bundle runs, then one change when the source check ends or the trial
//! is judged, and for a replacement the status of what replaces the trial.
use super::{
    stage::{HELLO, Stage, Watch},
    uncaught::MOUNT,
    update_source::publish,
    updates::{EMBEDDED, Launcher, mounting, update},
};
use crate::Outcome;
use dekto_updates::{
    SETTLE, STARTUP_DEADLINE, Store, Trust,
    testing::{TEST_APP, TestPackage},
};

/// Logs the status as `status <json>`, then each change as `change <json>`.
pub(super) const LOGS_STATUS: &str = "const show = () => JSON.stringify(__dekto.getUpdates());\
    console.log('status ' + show());\
    __dekto.listenUpdates(() => console.log('change ' + show()));";

/// A bundle that logs its status and commits one node.
fn status_bundle() -> String {
    format!("{HELLO}{LOGS_STATUS}{MOUNT}")
}

/// The JSON `__dekto.getUpdates()` has for this status.
pub(super) fn json(
    kind: &str,
    sequence: u64,
    trial: bool,
    pending: Option<u64>,
    check: &str,
) -> String {
    let pending = pending.map_or_else(|| "null".to_owned(), |sequence| sequence.to_string());
    format!(
        r#"{{"running":{{"kind":"{kind}","sequence":{sequence},"trial":{trial}}},"pending":{pending},"check":"{check}"}}"#
    )
}

/// Every status line the app logged, in order.
fn statuses(watch: &Watch) -> Vec<String> {
    watch
        .texts()
        .into_iter()
        .filter(|text| text.starts_with("log: status ") || text.starts_with("log: change "))
        .collect()
}

#[test]
fn a_runner_without_update_settings_gives_js_a_plain_bundle_s_status() {
    let mut stage = Stage::open_loaded(&format!("{LOGS_STATUS}{MOUNT}")).unwrap();
    let off = format!("log: status {}", json("embedded", 0, false, None, "none"));
    stage.wait(1, &off);
    assert_eq!(stage.quit(), Outcome::Success);
}

#[test]
fn a_trial_runs_as_a_trial_without_a_check_until_its_verdict() {
    // A source is configured, but a trial launch checks none.
    let launcher = Launcher::new().checking();
    launcher.install(5, &status_bundle());
    let watch = Watch::new();
    let mut single = launcher.open(&watch);
    let ticker = single.ticker().expect("a trial is judged");
    let trial = format!("log: status {}", json("stored", 5, true, None, "none"));
    watch.wait(&mut single.native, &trial);
    watch.wait(&mut single.native, "applied");
    launcher.set_clock(SETTLE);
    ticker.tick();
    watch.wait(&mut single.native, &update("package 5 committed"));
    let judged = format!("log: change {}", json("stored", 5, false, None, "none"));
    watch.wait(&mut single.native, &judged);
    assert_eq!(single.close(), Outcome::Success);
    assert_eq!(statuses(&watch), [trial, judged]);
}

/// Launches a checking launcher whose current package 4 logs its status, after `prepare`
/// readied its source, and returns every status the app logged once one with `check` has.
fn checked(prepare: fn(&Launcher), check: &str, pending: Option<u64>) -> Vec<String> {
    let launcher = Launcher::new().checking();
    launcher.commit_source(4, &status_bundle());
    prepare(&launcher);
    let watch = Watch::new();
    let mut single = launcher.open(&watch);
    let ended = json("stored", 4, false, pending, check);
    let initially = format!("log: status {ended}");
    let changed = format!("log: change {ended}");
    watch.wait_any(&mut single.native, &[&initially, &changed]);
    assert_eq!(single.close(), Outcome::Success);
    let seen = statuses(&watch);
    // A directory check may end before the session starts; then its result is the status
    // the session starts with, not a change.
    let checking = format!("log: status {}", json("stored", 4, false, None, "checking"));
    assert!(
        seen == [initially] || seen == [checking, changed],
        "{seen:?}"
    );
    seen
}

#[test]
fn a_check_that_installs_tells_the_running_session_once() {
    checked(
        |launcher| publish(launcher, 5, &mounting("package 5")),
        "installed",
        Some(5),
    );
}

#[test]
fn a_check_that_finds_nothing_newer_says_so_once() {
    checked(
        |launcher| publish(launcher, 4, &mounting("package 4")),
        "nothing_newer",
        None,
    );
}

#[test]
fn a_check_that_fails_says_so_once() {
    // No source directory at all.
    checked(|_| {}, "failed", None);
}

#[test]
fn a_rejected_trial_s_replacement_starts_with_the_status_of_what_it_runs() {
    let launcher = Launcher::new();
    launcher.commit_source(4, &status_bundle());
    // Never commits: rejected at the startup deadline.
    launcher.install(5, &format!("{HELLO}{LOGS_STATUS}"));
    let watch = Watch::new();
    let mut single = launcher.open(&watch);
    let ticker = single.ticker().expect("a trial is judged");
    let trial = format!("log: status {}", json("stored", 5, true, None, "none"));
    watch.wait(&mut single.native, &trial);
    launcher.set_clock(STARTUP_DEADLINE);
    ticker.tick();
    let replacement = format!("log: status {}", json("stored", 4, false, None, "none"));
    watch.wait(&mut single.native, &replacement);
    assert_eq!(single.close(), Outcome::Success);
    let replacing: Vec<_> = watch
        .all()
        .into_iter()
        .filter(|seen| seen.what.starts_with("log: status "))
        .map(|seen| (seen.session, seen.what))
        .collect();
    assert_eq!(replacing, [(Some(1), trial), (Some(2), replacement)]);
}

#[test]
fn a_package_for_host_interface_3_in_the_store_is_dropped_and_the_embedded_package_runs() {
    let launcher = Launcher::new();
    let old = 3;
    assert_ne!(old, dekto_js::HOST_INTERFACE_VERSION);
    let source = launcher.path("source-5");
    TestPackage {
        app: TEST_APP,
        sequence: 5,
        protocol: dekto_core::PROTOCOL_VERSION,
        host_interface: old,
        bundle: mounting("package 5").as_bytes(),
        assets: &[],
        modules: &[],
    }
    .write(&source)
    .unwrap();
    let trust = Trust {
        host_interface: old,
        ..Launcher::trust()
    };
    Store::open(&launcher.store())
        .unwrap()
        .install(&source, &trust, EMBEDDED)
        .unwrap();
    let watch = Watch::new();
    let mut single = launcher.open(&watch);
    watch.wait(&mut single.native, "log: embedded");
    assert_eq!(single.close(), Outcome::Success);
    let dropped = update(&format!(
        "trial package 5 dropped: packages/5: the update needs host interface {old}, the runner has {}",
        dekto_js::HOST_INTERFACE_VERSION
    ));
    assert!(watch.texts().contains(&dropped), "{:?}", watch.texts());
    assert!(!watch.texts().contains(&"log: package 5".to_owned()));
    assert_eq!(launcher.state()["trial"], serde_json::Value::Null);
}
