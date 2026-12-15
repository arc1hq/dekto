//! A process launched with update settings: the embedded package is the floor, the store
//! chooses what runs, a trial is judged by the session and the test's clock, and its
//! verdict is in the store when the process has ended.
use super::{
    ImageTestDirectory, LOGS_EVENTS, RED_PNG, SHOWS_RED_PNG, TestResult,
    stage::{HELLO, Held, Recorder, Single, Watch, hold},
    uncaught::MOUNT,
};
use crate::{
    Error, Observation, Observer, Outcome, Packaged, Running, StoreLocation, Update,
    UpdateSettings, UpdateSource,
    modules::ModuleVersions,
    observer::Line,
    packaged::tests::app as packaged_app,
    updates::{Clock, Launched, launch},
};
use dekto_gpui::headless::MainWindowCall;
use dekto_updates::{
    AppId, Launch, PackageError, SETTLE, STARTUP_DEADLINE, Store, StoreError, Trust, VerifyError,
    testing::{TEST_APP, TestPackage, base64, test_key},
};
use std::{
    path::PathBuf,
    sync::{Arc, Mutex},
    time::Duration,
};

/// The embedded package's sequence.
pub(super) const EMBEDDED: u64 = 1;

/// A package's files under `assets/`, by path.
type Assets<'contents> = &'contents [(&'contents str, &'contents [u8])];

/// A directory with an embedded package, an update store, the clock launches read, and,
/// when [`Launcher::checking`] or [`Launcher::fetching`] says so, an update source.
pub(super) struct Launcher {
    directory: ImageTestDirectory,
    now: Arc<Mutex<Duration>>,
    source: Option<UpdateSource>,
    /// The runner's native modules; none, as the stock runner has, unless
    /// [`Launcher::registering`] says otherwise.
    modules: ModuleVersions,
}

/// A bundle that logs `name` and commits one node.
pub(super) fn mounting(name: &str) -> String {
    format!("{HELLO}console.log('{name}');{MOUNT}")
}

impl Launcher {
    /// An embedded package of sequence [`EMBEDDED`] that logs `embedded`, and an empty
    /// store.
    pub(super) fn new() -> Self {
        let launcher = Self {
            directory: ImageTestDirectory::new().unwrap(),
            now: Arc::default(),
            source: None,
            modules: ModuleVersions::default(),
        };
        launcher.write(
            "embedded",
            EMBEDDED,
            mounting("embedded").as_bytes(),
            &[],
            dekto_core::PROTOCOL_VERSION,
        );
        launcher
    }

    /// Launches with the update source directory [`Self::source`].
    pub(super) fn checking(mut self) -> Self {
        self.source = Some(UpdateSource::Directory(self.source()));
        self
    }

    /// Launches as a runner whose registry holds `modules`, each name with its version.
    pub(super) fn registering(mut self, modules: &[(&'static str, u32)]) -> Self {
        self.modules = ModuleVersions::listing(modules);
        self
    }

    /// Launches with the HTTPS update source `source`.
    pub(super) fn fetching(mut self, source: dekto_updates::HttpsSource) -> Self {
        self.source = Some(UpdateSource::Https(source));
        self
    }

    pub(super) fn path(&self, name: &str) -> PathBuf {
        self.directory.0.join(name)
    }

    pub(super) fn store(&self) -> PathBuf {
        self.path("store")
    }

    /// The update source a [`Self::checking`] launcher launches with.
    pub(super) fn source(&self) -> PathBuf {
        self.path("source")
    }

    fn settings(&self) -> UpdateSettings {
        UpdateSettings {
            app: AppId::new(TEST_APP).unwrap(),
            key: test_key().unwrap(),
            store: StoreLocation::Directory(self.store()),
            source: self.source.clone(),
        }
    }

    /// What this runner trusts.
    pub(super) fn trust() -> Trust {
        Trust {
            app: AppId::new(TEST_APP).unwrap(),
            key: test_key().unwrap(),
            protocol: dekto_core::PROTOCOL_VERSION,
            host_interface: dekto_js::HOST_INTERFACE_VERSION,
            modules: std::collections::BTreeMap::new(),
        }
    }

    /// Writes a package of `bundle` and `assets` at `name`, signed for `protocol`.
    pub(super) fn write(
        &self,
        name: &str,
        sequence: u64,
        bundle: &[u8],
        assets: Assets<'_>,
        protocol: u32,
    ) -> PathBuf {
        self.write_package(
            name,
            &TestPackage {
                app: TEST_APP,
                sequence,
                protocol,
                host_interface: dekto_js::HOST_INTERFACE_VERSION,
                bundle,
                assets,
                modules: &[],
            },
        )
    }

    /// Writes `package` at `name`.
    pub(super) fn write_package(&self, name: &str, package: &TestPackage<'_>) -> PathBuf {
        let directory = self.path(name);
        package.write(&directory).unwrap();
        directory
    }

    /// Installs a package of `bundle` and `assets` on trial, signed for `protocol`, as an
    /// update would.
    fn install_for(&self, sequence: u64, bundle: &[u8], assets: Assets<'_>, protocol: u32) {
        let source = self.write(
            &format!("source-{sequence}"),
            sequence,
            bundle,
            assets,
            protocol,
        );
        let trust = Trust {
            protocol,
            ..Self::trust()
        };
        let mut store = Store::open(&self.store()).unwrap();
        store.install(&source, &trust, EMBEDDED).unwrap();
    }

    pub(super) fn install(&self, sequence: u64, source: &str) {
        self.install_for(
            sequence,
            source.as_bytes(),
            &[],
            dekto_core::PROTOCOL_VERSION,
        );
    }

    /// Installs a package that logs `package <sequence>` and makes it `current`.
    pub(super) fn commit(&self, sequence: u64) {
        self.commit_source(sequence, &mounting(&format!("package {sequence}")));
    }

    /// Installs a package of `source` and makes it `current`.
    pub(super) fn commit_source(&self, sequence: u64, source: &str) {
        self.install(sequence, source);
        let mut store = Store::open(&self.store()).unwrap();
        let choice = store.choose_launch(EMBEDDED, &Self::trust());
        assert!(matches!(choice.launch, Launch::Trial(_)), "{choice:?}");
        store.commit_trial(sequence).unwrap();
    }

    /// The clock the launch reads: the time this launcher's test set.
    fn clock(&self) -> Clock {
        let now = self.now.clone();
        Arc::new(move || *now.lock().unwrap())
    }

    pub(super) fn set_clock(&self, at: Duration) {
        *self.now.lock().unwrap() = at;
    }

    /// Launches as `run` does, with every report going to `watch`.
    fn launch(&self, watch: &Watch) -> Result<Launched, Error> {
        self.launch_to(watch.recorder.clone())
    }

    /// Launches as `run` does, with every report going to `observer`.
    pub(super) fn launch_to(&self, observer: Arc<dyn Observer>) -> Result<Launched, Error> {
        self.launch_as(&self.settings(), observer)
    }

    /// Launches as `run` does with `settings` instead of this launcher's, with every report
    /// going to `observer`.
    pub(super) fn launch_as(
        &self,
        settings: &UpdateSettings,
        observer: Arc<dyn Observer>,
    ) -> Result<Launched, Error> {
        launch(
            &self.path("embedded"),
            settings,
            &self.modules,
            observer,
            self.clock(),
        )
    }

    /// A process launched as `run` launches it, its window open.
    pub(super) fn open(&self, watch: &Watch) -> Single {
        Single::launched(self.launch(watch).unwrap()).unwrap()
    }

    pub(super) fn state(&self) -> serde_json::Value {
        serde_json::from_slice(&std::fs::read(self.store().join("state.json")).unwrap()).unwrap()
    }

    /// The trial's counted launches, or `None` when there is no trial.
    pub(super) fn trial_launches(&self) -> Option<u64> {
        self.state()["trial"]["launches"].as_u64()
    }
}

pub(super) fn update(text: &str) -> String {
    format!("update: {text}")
}

/// Every report of a verdict on `sequence`.
pub(super) fn verdicts(watch: &Watch, sequence: u64) -> Vec<String> {
    let prefix = update(&format!("package {sequence} "));
    let kinds = ["committed", "rejected:", "not judged"];
    watch
        .texts()
        .into_iter()
        .filter(|text| {
            text.strip_prefix(&prefix)
                .is_some_and(|rest| kinds.iter().any(|kind| rest.starts_with(kind)))
        })
        .collect()
}

/// How many of `watch`'s reports are `what`.
pub(super) fn count(watch: &Watch, what: &str) -> usize {
    watch.texts().iter().filter(|text| *text == what).count()
}

#[test]
fn a_committed_package_newer_than_the_embedded_one_runs_and_nothing_is_written() -> TestResult {
    let launcher = Launcher::new();
    launcher.commit(5);
    let before = std::fs::read(launcher.store().join("state.json"))?;
    let watch = Watch::new();
    let mut single = launcher.open(&watch);
    assert!(single.ticker().is_none(), "only a trial is judged");
    watch.wait(&mut single.native, "log: package 5");
    watch.wait(&mut single.native, "applied");
    // Held for the whole run, so no other instance changes what this one runs from.
    assert!(matches!(
        Store::open(&launcher.store()),
        Err(StoreError::Busy)
    ));
    assert_eq!(single.close(), Outcome::Success);
    drop(Store::open(&launcher.store()).expect("released at exit"));
    assert_eq!(watch.texts()[0], update("running package 5"));
    assert_eq!(count(&watch, "log: embedded"), 0);
    assert_eq!(std::fs::read(launcher.store().join("state.json"))?, before);
    Ok(())
}

/// Whether the app is a menu-bar-only one is the package's to say, in its launch.json. The
/// update that runs instead of the embedded package gets the same mode either way, and has
/// no place to state another: its manifest refuses the key
/// (`crates/dekto-updates/src/manifest/tests.rs`), as launch.json's `updates` does
/// (`packaged/tests.rs`).
#[test]
fn an_update_runs_in_the_mode_the_package_states() -> TestResult {
    for menu_bar_app in [false, true] {
        let launcher = Launcher::new();
        launcher.commit(5);
        let launch_json = format!(
            r#"{{"format":1,"app":"{TEST_APP}","menuBarApp":{menu_bar_app},"updates":{{"key":"{}"}}}}"#,
            base64(&test_key()?.to_bytes())
        );
        let executable = packaged_app(&launcher.directory.0, Some(&launch_json));
        let arguments = Packaged::find(&[], Some(&executable))
            .ok_or("not packaged")?
            .arguments(None)?;
        let settings = UpdateSettings {
            store: StoreLocation::Directory(launcher.store()),
            ..*arguments.updates.ok_or("no update settings")?
        };
        let watch = Watch::new();
        let launch = launcher.launch_as(&settings, watch.recorder.clone())?;
        let mut single = Single::launched_in(launch, arguments.window)?;
        watch.wait(&mut single.native, "log: package 5");
        watch.wait(&mut single.native, "applied");
        single.native.choose_close_window();
        // It hides in the one mode and quits in the other.
        let hidden = single
            .native
            .take_main_window_calls()
            .contains(&MainWindowCall::Hide);
        assert_eq!(hidden, menu_bar_app);
        assert_eq!(single.native.stopped(), !menu_bar_app);
    }
    Ok(())
}

#[test]
fn nothing_stored_runs_the_embedded_package() {
    let launcher = Launcher::new();
    let watch = Watch::new();
    let mut single = launcher.open(&watch);
    watch.wait(&mut single.native, "log: embedded");
    assert_eq!(single.close(), Outcome::Success);
    assert_eq!(watch.texts()[0], update("running the embedded package 1"));
    // An empty store writes no state.
    assert!(!launcher.store().join("state.json").exists());
}

#[test]
fn a_trial_that_commits_and_settles_becomes_current() {
    let launcher = Launcher::new();
    launcher.install(5, &mounting("package 5"));
    let watch = Watch::new();
    let mut single = launcher.open(&watch);
    let ticker = single.ticker().expect("a trial is judged");
    watch.wait(&mut single.native, "applied");
    // Counted before it ran, and not judged until the time says so.
    assert_eq!(launcher.trial_launches(), Some(1));
    launcher.set_clock(SETTLE);
    ticker.tick();
    watch.wait(&mut single.native, &update("package 5 committed"));
    let state = launcher.state();
    assert_eq!(state["current"], 5);
    assert_eq!(state["trial"], serde_json::Value::Null);
    // The quit after the verdict records nothing more.
    assert_eq!(single.close(), Outcome::Success);
    assert_eq!(verdicts(&watch, 5), [update("package 5 committed")]);
    assert_eq!(launcher.state(), state);
}

#[test]
fn the_judge_s_own_timer_applies_the_startup_deadline() {
    let launcher = Launcher::new();
    launcher.install(5, HELLO);
    // So that the judge's timer, a real wait for what the clock says is left, is short.
    launcher.set_clock(
        STARTUP_DEADLINE
            .checked_sub(Duration::from_millis(1))
            .unwrap(),
    );
    let watch = Watch::new();
    let mut single = launcher.open(&watch);
    watch.wait(&mut single.native, "loaded");
    // No tick and no session signal: only the timer reads the clock again.
    launcher.set_clock(STARTUP_DEADLINE);
    let rejected = update("package 5 rejected: no first commit in time");
    watch.wait(&mut single.native, &rejected);
    assert_eq!(single.close(), Outcome::Success);
    assert_eq!(verdicts(&watch, 5), [rejected]);
}

#[test]
fn a_clean_quit_before_the_first_commit_does_not_count_the_launch() {
    let launcher = Launcher::new();
    launcher.install(5, HELLO);
    let watch = Watch::new();
    let mut single = launcher.open(&watch);
    watch.wait(&mut single.native, "loaded");
    assert_eq!(launcher.trial_launches(), Some(1));
    // The verdict is written before the process exits.
    assert_eq!(single.close(), Outcome::Success);
    assert!(
        watch.texts().contains(&update(
            "package 5 not judged: the app quit before its first commit"
        )),
        "{:?}",
        watch.texts()
    );
    assert_eq!(launcher.trial_launches(), Some(0));
}

#[test]
fn a_package_for_another_protocol_is_dropped_and_the_embedded_package_runs() {
    let launcher = Launcher::new();
    let other = dekto_core::PROTOCOL_VERSION + 1;
    launcher.install_for(5, mounting("package 5").as_bytes(), &[], other);
    let watch = Watch::new();
    let mut single = launcher.open(&watch);
    watch.wait(&mut single.native, "log: embedded");
    assert_eq!(single.close(), Outcome::Success);
    let protocol = dekto_core::PROTOCOL_VERSION;
    assert_eq!(
        watch.texts()[..2],
        [
            update(&format!(
                "trial package 5 dropped: packages/5: the update needs protocol {other}, the runner speaks {protocol}"
            )),
            update("running the embedded package 1"),
        ]
    );
    assert_eq!(launcher.state()["trial"], serde_json::Value::Null);
}

#[test]
fn a_corrupt_state_is_recovered_reported_and_the_embedded_package_runs() -> TestResult {
    let launcher = Launcher::new();
    launcher.install(5, &mounting("package 5"));
    std::fs::write(launcher.store().join("state.json"), "not json")?;
    let watch = Watch::new();
    let mut single = launcher.open(&watch);
    watch.wait(&mut single.native, "log: embedded");
    assert_eq!(single.close(), Outcome::Success);
    let texts = watch.texts();
    assert!(
        texts[0].starts_with(&update("state.json was corrupt (")),
        "{texts:?}"
    );
    assert!(
        texts[0].ends_with(") and was replaced; highest sequence 5"),
        "{texts:?}"
    );
    assert_eq!(texts[1], update("running the embedded package 1"));
    let state = launcher.state();
    assert_eq!(state["highest"], 5);
    assert_eq!(state["trial"], serde_json::Value::Null);
    Ok(())
}

#[test]
fn a_store_another_instance_holds_runs_the_embedded_package_and_changes_nothing() -> TestResult {
    let launcher = Launcher::new();
    launcher.install(5, &mounting("package 5"));
    let before = std::fs::read(launcher.store().join("state.json"))?;
    let held = Store::open(&launcher.store())?;
    let watch = Watch::new();
    let mut single = launcher.open(&watch);
    assert!(single.ticker().is_none());
    watch.wait(&mut single.native, "log: embedded");
    assert_eq!(single.close(), Outcome::Success);
    assert_eq!(
        watch.texts()[..2],
        [
            update(
                "the update store is unavailable, so the embedded package runs: another instance holds the update store's lock"
            ),
            update("running the embedded package 1"),
        ]
    );
    drop(held);
    assert_eq!(std::fs::read(launcher.store().join("state.json"))?, before);
    Ok(())
}

#[test]
fn a_launch_that_never_exits_stays_counted_until_the_trial_is_rejected() {
    let launcher = Launcher::new();
    launcher.install(5, HELLO);
    for launches in 1..=2 {
        let watch = Watch::new();
        let mut single = launcher.open(&watch);
        watch.wait(&mut single.native, "loaded");
        assert_eq!(launcher.trial_launches(), Some(launches));
        // Never closed: the process dies with its trial unjudged.
        drop(single);
        assert_eq!(launcher.trial_launches(), Some(launches));
    }
    let watch = Watch::new();
    let mut single = launcher.open(&watch);
    watch.wait(&mut single.native, "log: embedded");
    assert_eq!(single.close(), Outcome::Success);
    assert_eq!(
        watch.texts()[..2],
        [
            update("package 5 rejected: 2 launches ended without a verdict"),
            update("running the embedded package 1"),
        ]
    );
    assert_eq!(launcher.state()["trial"], serde_json::Value::Null);
}

#[test]
fn a_trial_whose_bundle_is_not_utf_8_is_rejected_and_the_embedded_package_runs() {
    let launcher = Launcher::new();
    launcher.install_for(5, &[0xff], &[], dekto_core::PROTOCOL_VERSION);
    let watch = Watch::new();
    let mut single = launcher.open(&watch);
    assert!(single.ticker().is_none(), "nothing is left to judge");
    watch.wait(&mut single.native, "log: embedded");
    assert_eq!(single.close(), Outcome::Success);
    let texts = watch.texts();
    assert_eq!(texts[0], update("trying package 5"));
    assert!(
        texts[1].starts_with(&update(
            "package 5 cannot run, so the embedded package runs: bundle is not UTF-8"
        )),
        "{texts:?}"
    );
    assert_eq!(texts[2], update("package 5 rejected: it stopped"));
    assert_eq!(launcher.state()["trial"], serde_json::Value::Null);
}

#[test]
fn only_a_successful_exit_is_a_clean_quit() {
    let launcher = Launcher::new();
    launcher.install(5, HELLO);
    let watch = Watch::new();
    // A failed outcome records nothing: the launch stays counted, as a death would.
    launcher.launch(&watch).unwrap().ending.end(Outcome::Failed);
    assert_eq!(launcher.trial_launches(), Some(1));
    assert!(verdicts(&watch, 5).is_empty(), "{:?}", watch.texts());
    launcher
        .launch(&watch)
        .unwrap()
        .ending
        .end(Outcome::Success);
    assert_eq!(
        launcher.trial_launches(),
        Some(1),
        "counted 2, then uncounted"
    );
    assert_eq!(
        verdicts(&watch, 5),
        [update(
            "package 5 not judged: the app quit before its first commit"
        )],
        "{:?}",
        watch.texts()
    );
}

#[test]
fn a_stored_package_not_above_a_newer_embedded_one_is_dropped() {
    let launcher = Launcher::new();
    launcher.commit(5);
    // A new runner binary ships sequence 7.
    launcher.write(
        "embedded",
        7,
        mounting("embedded").as_bytes(),
        &[],
        dekto_core::PROTOCOL_VERSION,
    );
    let watch = Watch::new();
    let mut single = launcher.open(&watch);
    watch.wait(&mut single.native, "log: embedded");
    assert_eq!(single.close(), Outcome::Success);
    assert_eq!(
        watch.texts()[..2],
        [
            update("current package 5 dropped: not above the embedded package 7"),
            update("running the embedded package 7"),
        ]
    );
    assert_eq!(launcher.state()["current"], serde_json::Value::Null);
}

#[test]
fn an_embedded_package_that_does_not_verify_is_a_startup_error() -> TestResult {
    let watch = Watch::new();
    let missing = Launcher::new();
    std::fs::remove_dir_all(missing.path("embedded")).unwrap();
    assert!(matches!(
        missing.launch(&watch).err(),
        Some(Error::Embedded(PackageError::Directory(_)))
    ));
    let elsewhere = Launcher::new();
    TestPackage {
        app: "dev.dekto.other",
        sequence: EMBEDDED,
        protocol: dekto_core::PROTOCOL_VERSION,
        host_interface: dekto_js::HOST_INTERFACE_VERSION,
        bundle: HELLO.as_bytes(),
        assets: &[],
        modules: &[],
    }
    .write(&elsewhere.path("embedded"))
    .unwrap();
    assert!(matches!(
        elsewhere.launch(&watch).err(),
        Some(Error::Embedded(PackageError::Verify(VerifyError::App)))
    ));
    // Its files are checked when it runs.
    let tampered = Launcher::new();
    std::fs::write(tampered.path("embedded/bundle.js"), "changed")?;
    assert!(matches!(
        tampered.launch(&watch).err(),
        Some(Error::Embedded(PackageError::Content { .. }))
    ));
    Ok(())
}

#[test]
fn updates_are_printed_on_standard_error() {
    let update = Observation::Update(Update::Running(Running::Embedded { sequence: 3 }));
    assert_eq!(
        Line::of(&update),
        Some(Line::Error(
            "[update] running the embedded package 3".into()
        ))
    );
}

/// Passes every report to `inner`, and first runs `then`, on the reporting thread, for
/// each update that `when` picks.
struct OnUpdate {
    inner: Arc<Recorder>,
    when: fn(&Update) -> bool,
    then: Box<dyn Fn() + Send + Sync>,
}

impl Observer for OnUpdate {
    fn observe(&self, observation: Observation) {
        if let Observation::Update(update) = &observation
            && (self.when)(update)
        {
            (self.then)();
        }
        self.inner.observe(observation);
    }
}

/// Whether the launch reports what it runs: after a stored package was checked, before
/// its bundle reaches a session. (The embedded package is checked after that report, in
/// the same step that keeps its bytes.)
fn running(update: &Update) -> bool {
    matches!(update, Update::Running(_))
}

/// An observer that passes every report to `watch`, and holds the judge inside the report
/// of its verdict: after the store recorded it, before a rejected trial is replaced.
pub(super) fn holding_the_verdict(watch: &Watch) -> (Arc<dyn Observer>, Held) {
    let (judge, held) = hold();
    let judge = Mutex::new(judge);
    let observer = Arc::new(OnUpdate {
        inner: watch.recorder.clone(),
        when: |update| matches!(update, Update::Verdict { .. }),
        then: Box::new(move || judge.lock().unwrap().here()),
    });
    (observer, held)
}

#[test]
fn a_bundle_rewritten_after_its_launch_check_is_not_what_runs() {
    let launcher = Launcher::new();
    launcher.commit(5);
    let bundle = launcher.store().join("packages/5/bundle.js");
    let watch = Watch::new();
    let observer = Arc::new(OnUpdate {
        inner: watch.recorder.clone(),
        when: running,
        then: Box::new(move || std::fs::write(&bundle, mounting("rewritten")).unwrap()),
    });
    let mut single = Single::launched(launcher.launch_to(observer).unwrap()).unwrap();
    watch.wait(&mut single.native, "applied");
    assert_eq!(single.close(), Outcome::Success);
    let texts = watch.texts();
    assert_eq!(texts[0], update("running package 5"));
    assert_eq!(count(&watch, "log: package 5"), 1, "{texts:?}");
    assert_eq!(count(&watch, "log: rewritten"), 0, "{texts:?}");
}

#[test]
fn an_image_of_a_trial_rejected_while_it_runs_still_loads() {
    let launcher = Launcher::new();
    // Mounts at once, and shows its image only once the window is 700 points wide. The
    // log after the commit wakes the test once the batch is on its way to the window.
    let source = format!(
        "{HELLO}{LOGS_EVENTS}let shown=false;
         __dekto.listenEnvironment((now)=>{{
             if(!shown&&now.window.width===700){{shown=true;{SHOWS_RED_PNG}console.log('shown');}}
         }});{MOUNT}"
    );
    launcher.install_for(
        5,
        source.as_bytes(),
        &[("assets/red.png", &RED_PNG)],
        dekto_core::PROTOCOL_VERSION,
    );
    // Its first commit is at or past the deadline whatever thread is first, so it is
    // rejected while it runs.
    launcher.set_clock(STARTUP_DEADLINE);
    let watch = Watch::new();
    let (observer, held) = holding_the_verdict(&watch);
    let mut single = Single::launched(launcher.launch_to(observer).unwrap()).unwrap();
    watch.wait(&mut single.native, "applied");
    held.wait();
    assert_eq!(launcher.state()["trial"], serde_json::Value::Null);
    single.native.resize(700.0, 500.0);
    // Environment changes are published on the window's timer.
    single.native.advance_clock(1_000);
    let shown = watch.wait_any(&mut single.native, &["log: image_load", "log: image_error"]);
    assert_eq!(shown, "log: image_load", "{:?}", watch.texts());
    assert!(launcher.store().join("packages/5").is_dir());
    held.release();
    watch.wait(&mut single.native, "log: embedded");
    assert_eq!(single.close(), Outcome::Success);
    // The next launch's store collects it.
    drop(Store::open(&launcher.store()).unwrap());
    assert!(!launcher.store().join("packages/5").exists());
}
