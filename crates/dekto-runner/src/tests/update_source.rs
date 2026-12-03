//! A launch with an update source: a launch that is not a trial installs the source's
//! newest package on a thread of its own, the next launch tries it, and nothing the source
//! holds can change the store, stop the app or hold up its exit.
use super::{
    stage::{Recorder, Single, WATCHDOG, Watch},
    updates::{EMBEDDED, Launcher, mounting, update, verdicts},
};
use crate::{Observation, Observer, Outcome, Update};
use dekto_updates::{
    SETTLE, Store, StoreError,
    testing::{TEST_SEED, base64, signature_bytes},
};
use std::{
    path::Path,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
};

/// Writes `latest.json` into `source` exactly as `dekto publish` does.
pub(super) fn latest(source: &Path, sequence: u64, path: &str) {
    std::fs::create_dir_all(source).unwrap();
    std::fs::write(
        source.join("latest.json"),
        format!("{{\"format\":1,\"sequence\":{sequence},\"path\":\"{path}\"}}\n"),
    )
    .unwrap();
}

/// Publishes a package of `bundle` with `sequence` into the launcher's source, as
/// `dekto publish` lays it out: at `<sequence>/`, named by `latest.json`.
pub(super) fn publish(launcher: &Launcher, sequence: u64, bundle: &str) {
    launcher.write(
        &format!("source/{sequence}"),
        sequence,
        bundle.as_bytes(),
        &[],
        dekto_core::PROTOCOL_VERSION,
    );
    latest(&launcher.source(), sequence, &sequence.to_string());
}

/// What a check could change in the store: `state.json` and the installed packages.
pub(super) fn store_contents(launcher: &Launcher) -> (Vec<u8>, Vec<String>) {
    let state = std::fs::read(launcher.store().join("state.json")).unwrap();
    let mut packages: Vec<String> = std::fs::read_dir(launcher.store().join("packages"))
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    packages.sort();
    (state, packages)
}

/// Whether any report is about the update source.
pub(super) fn mentions_the_source(watch: &Watch) -> bool {
    watch
        .texts()
        .iter()
        .any(|text| text.contains("update source"))
}

#[test]
fn a_newer_package_is_installed_from_the_source_and_tried_at_the_next_launch() {
    let launcher = Launcher::new().checking();
    launcher.commit(4);
    publish(&launcher, 5, &mounting("package 5"));
    let watch = Watch::new();
    let mut single = launcher.open(&watch);
    assert!(single.checks_source());
    let installed = update("installed package 5 from the update source; the next launch tries it");
    watch.wait(&mut single.native, &installed);
    // The app runs what it ran before; the package waits for the next launch.
    watch.wait(&mut single.native, "log: package 4");
    let state = launcher.state();
    assert_eq!(state["current"], 4);
    assert_eq!(
        state["trial"],
        serde_json::json!({"sequence": 5, "launches": 0})
    );
    // The check hands the store back, and the launch holds it until it exits.
    assert!(matches!(
        Store::open(&launcher.store()),
        Err(StoreError::Busy)
    ));
    assert_eq!(single.close(), Outcome::Success);
    assert_eq!(watch.texts()[0], update("running package 4"));
    assert_eq!(
        watch
            .texts()
            .iter()
            .filter(|text| **text == installed)
            .count(),
        1
    );

    // The next launch tries it, and checks nothing while it does, even with a newer one
    // in the source.
    publish(&launcher, 6, &mounting("package 6"));
    let next = Watch::new();
    let mut single = launcher.open(&next);
    assert!(!single.checks_source(), "a trial launch checks no source");
    let ticker = single.ticker().expect("a trial is judged");
    next.wait(&mut single.native, "applied");
    launcher.set_clock(SETTLE);
    ticker.tick();
    next.wait(&mut single.native, &update("package 5 committed"));
    assert_eq!(single.close(), Outcome::Success);
    assert_eq!(next.texts()[0], update("trying package 5"));
    assert!(next.texts().contains(&"log: package 5".to_owned()));
    assert_eq!(verdicts(&next, 5), [update("package 5 committed")]);
    assert!(!mentions_the_source(&next), "{:?}", next.texts());
    let state = launcher.state();
    assert_eq!(
        (&state["current"], &state["previous"]),
        (&5.into(), &4.into())
    );
    assert_eq!(state["highest"], 5);
}

/// Spoils a launcher's source; each case says what the check reports.
type Spoil = fn(&Launcher);

#[test]
fn a_source_that_cannot_be_used_is_reported_and_the_app_runs_as_before() {
    let protocol = dekto_core::PROTOCOL_VERSION;
    let refused = |reason: &str| {
        update(&format!(
            "nothing installed from the update source: {reason}"
        ))
    };
    let not_valid = |reason: &str| refused(&format!("the update package is not valid: {reason}"));
    let cases: [(Spoil, String); 8] = [
        (
            |launcher| {
                publish(launcher, 5, &mounting("package 5"));
                std::fs::write(launcher.source().join("5/bundle.js"), "x").unwrap();
            },
            not_valid("the bundle: the file is shorter than the manifest says"),
        ),
        (
            |launcher| {
                publish(launcher, 5, &mounting("package 5"));
                let package = launcher.source().join("5");
                let manifest = std::fs::read(package.join("manifest.json")).unwrap();
                let other = TEST_SEED.map(|byte| !byte);
                let signature = format!("{}\n", base64(&signature_bytes(&other, &manifest)));
                std::fs::write(package.join("manifest.sig"), signature).unwrap();
            },
            not_valid("the manifest signature does not verify"),
        ),
        (
            |launcher| {
                let other = dekto_core::PROTOCOL_VERSION + 1;
                launcher.write("source/5", 5, mounting("package 5").as_bytes(), &[], other);
                latest(&launcher.source(), 5, "5");
            },
            not_valid(&format!(
                "the update needs protocol {}, the runner speaks {protocol}",
                protocol + 1
            )),
        ),
        (
            |launcher| {
                publish(launcher, 5, &mounting("package 5"));
                let source = launcher.source();
                std::fs::rename(source.join("5"), source.join("real")).unwrap();
                std::os::unix::fs::symlink(source.join("real"), source.join("5")).unwrap();
            },
            refused(
                "the package latest.json names could not be opened: it or a directory on its path is a symlink",
            ),
        ),
        (
            |launcher| {
                publish(launcher, 5, &mounting("package 5"));
                std::fs::remove_file(launcher.source().join("latest.json")).unwrap();
            },
            refused("latest.json could not be opened: it does not exist"),
        ),
        (
            |_| {},
            refused(
                "the update source directory could not be opened: No such file or directory (os error 2)",
            ),
        ),
        (
            // latest.json is not signed: it says 9, the package is signed 3.
            |launcher| {
                launcher.write(
                    "source/9",
                    3,
                    mounting("package 3").as_bytes(),
                    &[],
                    dekto_core::PROTOCOL_VERSION,
                );
                latest(&launcher.source(), 9, "9");
            },
            refused(&format!(
                "update 3 is not newer than both the highest accepted sequence, 4, and the embedded bundle's, {EMBEDDED}"
            )),
        ),
        (
            |launcher| publish(launcher, 4, &mounting("package 4 again")),
            update("the update source has nothing newer: it names 4, and packages must be above 4"),
        ),
    ];
    for (spoil, reported) in cases {
        let launcher = Launcher::new().checking();
        launcher.commit(4);
        spoil(&launcher);
        let before = store_contents(&launcher);
        let watch = Watch::new();
        let mut single = launcher.open(&watch);
        assert!(single.checks_source());
        watch.wait(&mut single.native, &reported);
        watch.wait(&mut single.native, "log: package 4");
        assert_eq!(single.close(), Outcome::Success, "{reported}");
        assert_eq!(store_contents(&launcher), before, "{reported}");
        let about_the_source: Vec<String> = watch
            .texts()
            .into_iter()
            .filter(|text| text.contains("update source"))
            .collect();
        assert_eq!(about_the_source, [reported]);
    }
}

#[test]
fn a_store_another_instance_holds_starts_no_check() {
    let launcher = Launcher::new().checking();
    launcher.commit(4);
    publish(&launcher, 5, &mounting("package 5"));
    let before = store_contents(&launcher);
    let held = Store::open(&launcher.store()).unwrap();
    let watch = Watch::new();
    let mut single = launcher.open(&watch);
    assert!(!single.checks_source(), "there is no store to install into");
    watch.wait(&mut single.native, "log: embedded");
    assert_eq!(single.close(), Outcome::Success);
    drop(held);
    assert!(!mentions_the_source(&watch), "{:?}", watch.texts());
    assert_eq!(store_contents(&launcher), before);
}

/// Passes every report on, but holds the check's thread inside its report until the test
/// releases it, and records whether it ever stopped waiting on its own.
pub(super) struct Parking {
    inner: Arc<Recorder>,
    entered: mpsc::SyncSender<()>,
    release: Mutex<mpsc::Receiver<()>>,
    waited_out: AtomicBool,
}

/// A [`Parking`] observer, where the check's report is signalled, and how the test
/// releases it.
pub(super) struct Parked {
    pub(super) observer: Arc<Parking>,
    /// Receives once the check is inside its report.
    pub(super) entered: mpsc::Receiver<()>,
    /// Lets the check's report go on.
    pub(super) release: mpsc::Sender<()>,
}

/// A [`Parking`] observer that passes every report on to `watch`.
pub(super) fn parking(watch: &Watch) -> Parked {
    let (signal, entered) = mpsc::sync_channel(1);
    let (release, released) = mpsc::channel();
    Parked {
        observer: Arc::new(Parking {
            inner: watch.recorder.clone(),
            entered: signal,
            release: Mutex::new(released),
            waited_out: AtomicBool::new(false),
        }),
        entered,
        release,
    }
}

impl Parking {
    /// Whether the check's report stopped waiting for the test on its own.
    pub(super) fn waited_out(&self) -> bool {
        self.waited_out.load(Ordering::Acquire)
    }
}

impl Observer for Parking {
    fn observe(&self, observation: Observation) {
        if matches!(
            observation,
            Observation::Update(
                Update::Installed { .. } | Update::NothingNewer { .. } | Update::SourceRefused(_)
            )
        ) {
            let _ = self.entered.try_send(());
            let release = self.release.lock().unwrap();
            if release.recv_timeout(WATCHDOG).is_err() {
                self.waited_out.store(true, Ordering::Release);
            }
        }
        self.inner.observe(observation);
    }
}

#[test]
fn the_exit_neither_waits_for_the_check_nor_keeps_the_store() {
    let launcher = Launcher::new().checking();
    publish(&launcher, 5, &mounting("package 5"));
    let watch = Watch::new();
    let Parked {
        observer,
        entered: parked,
        release,
    } = parking(&watch);
    let mut single = Single::launched(launcher.launch_to(observer.clone()).unwrap()).unwrap();
    parked
        .recv_timeout(WATCHDOG)
        .expect("the check reports what it did");
    // The check's thread is still running, held inside its report.
    assert_eq!(single.close(), Outcome::Success);
    assert!(!observer.waited_out(), "the exit waited for the check");
    // The store went back before the report, and the exit released it.
    drop(Store::open(&launcher.store()).expect("released at exit"));
    release.send(()).unwrap();
    assert_eq!(
        launcher.state()["trial"],
        serde_json::json!({"sequence": 5, "launches": 0})
    );
}
