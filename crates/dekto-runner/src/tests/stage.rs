//! A whole process in a test window: real engines, the production session wiring and
//! the headless renderer. The test is the main thread; JS threads run beside it.
use super::ImageTestDirectory;
use crate::{
    Config, Load, LoadError, Loader, Observation, Observer, Outcome, RefreshEnd, Report,
    SessionNumber,
    modules::Running,
    net::AppNet,
    observer::console_level,
    refresh::RefreshTarget,
    session::{Scope, Settings, Spawn},
    sessions::{Bundle, Sessions, Wiring, refreshable_host},
    storage::AppStorage,
    updates::{Ending, Launched},
};
use dekto_gpui::headless;
use dekto_js::{ClipboardReply, Output};
use std::{
    cell::RefCell,
    error::Error,
    num::NonZeroU64,
    path::PathBuf,
    rc::Rc,
    sync::{Arc, Mutex, MutexGuard, PoisonError, mpsc},
    time::Duration,
};

/// Hang guard only: a correct run receives each signal without waiting on time.
pub(crate) const WATCHDOG: Duration = Duration::from_secs(60);

/// Acknowledges the protocol; every script starts with it.
pub(crate) const HELLO: &str = "__dekto.acknowledge({version:__dekto.startup.version});";

/// One report, as text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Seen {
    /// `None` for a report of the process.
    pub(super) session: Option<u64>,
    pub(super) what: String,
}

/// Keeps every report as text, and tells the main thread that something happened.
pub(super) struct Recorder {
    seen: Mutex<Vec<Seen>>,
    nudge: mpsc::SyncSender<()>,
}

impl Recorder {
    fn new(nudge: mpsc::SyncSender<()>) -> Arc<Self> {
        Arc::new(Self {
            seen: Mutex::default(),
            nudge,
        })
    }

    fn seen(&self) -> MutexGuard<'_, Vec<Seen>> {
        self.seen.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Observer for Recorder {
    fn observe(&self, observation: Observation) {
        let seen = match observation {
            Observation::Window => Seen {
                session: None,
                what: "window".into(),
            },
            Observation::Session { session, report } => Seen {
                session: Some(session.get()),
                what: describe(&report),
            },
            Observation::Refused { session, error } => Seen {
                session: Some(session.get()),
                what: format!("refused: {error}"),
            },
            Observation::Refresh {
                session,
                number,
                end,
            } => Seen {
                session: Some(session.get()),
                what: format!("refresh {}: {}", number.get(), ended(&end)),
            },
            Observation::Failed(error) => Seen {
                session: None,
                what: format!("failed: {error}"),
            },
            Observation::Update(update) => Seen {
                session: None,
                what: format!("update: {update}"),
            },
        };
        let mut all = self.seen();
        // A session that logs the same line without end is kept once.
        if !seen.what.starts_with("log: ") || all.last() != Some(&seen) {
            all.push(seen);
        }
        drop(all);
        let _ = self.nudge.try_send(());
    }
}

fn describe(report: &Report) -> String {
    match report {
        Report::Started => "started".into(),
        Report::Loaded => "loaded".into(),
        Report::Applied => "applied".into(),
        Report::Console { level, text } => format!("{}: {text}", console_level(*level)),
        Report::Exception {
            message, rejection, ..
        } => format!("exception: {message} (rejection {rejection})"),
        Report::Stopped(stop) => format!("stopped: {stop}"),
        Report::Warning(text) => format!("warning: {text}"),
        Report::JoinFailed(error) => format!("join failed: {error}"),
    }
}

fn ended(end: &RefreshEnd) -> String {
    match end {
        RefreshEnd::Done { result: None } => "done".into(),
        RefreshEnd::Done { result: Some(text) } => format!("done {text}"),
        RefreshEnd::Superseded => "superseded".into(),
        RefreshEnd::Refused(refusal) => format!("refused: {refusal}"),
        RefreshEnd::Failed => "failed".into(),
        RefreshEnd::Replaced => "replaced".into(),
        RefreshEnd::Stopped => "stopped".into(),
    }
}

/// Stops a thread where it is, until the test lets it go: a JS thread inside the sink call
/// for `console.log("hold")`, outside every lock of the runner, or a thread inside an
/// observer call.
pub(super) struct Hold {
    entered: mpsc::Sender<()>,
    released: mpsc::Receiver<()>,
}

/// The test's end of a [`Hold`]; dropping it releases the thread too.
pub(super) struct Held {
    entered: mpsc::Receiver<()>,
    release: mpsc::Sender<()>,
}

/// A hold and the test's end of it.
pub(super) fn hold() -> (Hold, Held) {
    let (entered, entry) = mpsc::channel();
    let (release, released) = mpsc::channel();
    (
        Hold { entered, released },
        Held {
            entered: entry,
            release,
        },
    )
}

impl Hold {
    /// Stops this thread until the test lets it go, or so that a test that waits for it
    /// fails.
    pub(super) fn here(&self) {
        let _ = self.entered.send(());
        if let Err(mpsc::RecvTimeoutError::Timeout) = self.released.recv_timeout(WATCHDOG) {
            // Before the thread goes on: see `Held::gave_up`.
            let _ = self.entered.send(());
        }
    }
}

impl Held {
    /// Waits until the JS thread is held.
    pub(super) fn wait(&self) {
        self.entered
            .recv_timeout(WATCHDOG)
            .expect("the session reaches its hold");
    }

    pub(super) fn release(&self) {
        let _ = self.release.send(());
    }

    /// Whether the held thread stopped waiting for the test and went on, after
    /// [`Held::wait`].
    pub(super) fn gave_up(&self) -> bool {
        self.entered.try_recv().is_ok()
    }
}

/// What tests do to the JS threads a stage starts.
pub(super) struct Engines {
    /// Taken by the next engine.
    hold: RefCell<Option<Hold>>,
    /// Whether clipboard requests come to the test instead of the renderer.
    steal: std::cell::Cell<bool>,
    stolen: Arc<Mutex<Vec<ClipboardReply>>>,
    /// Held by every engine's sink, so by every live JS thread.
    alive: Arc<()>,
    /// Makes the next engine's thread panic as it ends.
    pub(super) panic: std::cell::Cell<bool>,
    /// Run as the next engine is started.
    pub(super) on_start: RefCell<Option<Box<dyn FnOnce()>>>,
    /// Refuses the next engine.
    pub(super) refuse: std::cell::Cell<bool>,
}

impl Engines {
    /// Holds the next engine at its `console.log("hold")`.
    pub(super) fn hold_next(&self) -> Held {
        let (next, held) = hold();
        *self.hold.borrow_mut() = Some(next);
        held
    }

    /// Keeps later engines' clipboard requests from the renderer.
    pub(super) fn steal_clipboard(&self) {
        self.steal.set(true);
    }

    pub(super) fn take_stolen(&self) -> Vec<ClipboardReply> {
        std::mem::take(&mut *self.stolen.lock().unwrap())
    }

    /// JS threads that have not ended.
    pub(super) fn alive(&self) -> usize {
        Arc::strong_count(&self.alive) - 1
    }

    fn spawn(
        &self,
        options: dekto_js::Options,
        output: Box<dyn Fn(Output) + Send>,
        nudge: mpsc::SyncSender<()>,
    ) -> Result<dekto_js::Handle, dekto_js::Error> {
        if self.refuse.replace(false) {
            return Err(dekto_js::Error::Limits);
        }
        if let Some(check) = self.on_start.borrow_mut().take() {
            check();
        }
        let hold = self.hold.borrow_mut().take();
        let panics = self.panic.replace(false);
        let steal = self.steal.get();
        let stolen = self.stolen.clone();
        let alive = self.alive.clone();
        dekto_js::spawn(options, move |received| {
            let _ = &alive;
            if let Output::Console { text, .. } = &received
                && text == "hold"
                && let Some(hold) = &hold
            {
                hold.here();
                return;
            }
            assert!(
                !(panics && matches!(received, Output::Stopped(_))),
                "the JS thread fails as it ends"
            );
            match received {
                Output::ClipboardRequest { reply, .. } if steal => {
                    stolen.lock().unwrap().push(reply);
                }
                received => output(received),
            }
            let _ = nudge.try_send(());
        })
    }
}

/// A client under which a stalled connection outlives the test's patience unless the runner
/// closes it: the default idle timeout equals the watchdog, and would close it just in time.
fn patient_net() -> Rc<AppNet> {
    Rc::new(AppNet::new(
        dekto_net::Config::default().with_idle_timeout(WATCHDOG * 10),
    ))
}

/// A process, its window and what it reported.
pub(super) struct Stage {
    pub(super) native: headless::Sessions,
    pub(super) loader: Loader,
    pub(super) engines: Rc<Engines>,
    pub(super) recorder: Arc<Recorder>,
    pub(super) sessions: Rc<RefCell<Sessions>>,
    /// The outcomes the process exited with.
    pub(super) exits: Rc<RefCell<Vec<Outcome>>>,
    /// How many nodes the window's tree had after each turn a wait gave the main thread,
    /// without repetitions; `None` while it shows the last frame of an ended session.
    pub(super) shown: Vec<Option<usize>>,
    nudged: mpsc::Receiver<()>,
    directory: ImageTestDirectory,
    next: u64,
}

impl Stage {
    /// A process with an empty window that loads on request, as `--dev` will run it.
    pub(super) fn open() -> Result<Self, Box<dyn Error>> {
        Self::start(
            dekto_js::Limits::default(),
            None,
            Rc::new(Running::none()),
            None,
            false,
        )
    }

    /// [`Stage::open`] for a menu-bar-only app, as `--menu-bar-app` starts it.
    pub(super) fn open_menu_bar_app() -> Result<Self, Box<dyn Error>> {
        Self::start(
            dekto_js::Limits::default(),
            None,
            Rc::new(Running::none()),
            None,
            true,
        )
    }

    pub(super) fn open_with(limits: dekto_js::Limits) -> Result<Self, Box<dyn Error>> {
        Self::start(limits, None, Rc::new(Running::none()), None, false)
    }

    /// Requests session 1 of `source` before there is a window.
    pub(super) fn open_loaded(source: &str) -> Result<Self, Box<dyn Error>> {
        Self::start(
            dekto_js::Limits::default(),
            Some(source),
            Rc::new(Running::none()),
            None,
            false,
        )
    }

    /// A process whose sessions call `modules`, which its quit stops.
    pub(super) fn open_modules(modules: Rc<Running>) -> Result<Self, Box<dyn Error>> {
        Self::start(dekto_js::Limits::default(), None, modules, None, false)
    }

    /// A process whose sessions share `storage`, which its quit stops.
    pub(super) fn open_storage(storage: Rc<AppStorage>) -> Result<Self, Box<dyn Error>> {
        Self::start(
            dekto_js::Limits::default(),
            None,
            Rc::new(Running::none()),
            Some(storage),
            false,
        )
    }

    fn start(
        limits: dekto_js::Limits,
        early: Option<&str>,
        modules: Rc<Running>,
        storage: Option<Rc<AppStorage>>,
        menu_bar_app: bool,
    ) -> Result<Self, Box<dyn Error>> {
        // One slot: a full one already makes the main thread look again.
        let (nudge, nudged) = mpsc::sync_channel(1);
        let recorder = Recorder::new(nudge.clone());
        let engines = Rc::new(Engines {
            hold: RefCell::default(),
            steal: std::cell::Cell::default(),
            stolen: Arc::default(),
            alive: Arc::default(),
            panic: std::cell::Cell::default(),
            on_start: RefCell::default(),
            refuse: std::cell::Cell::default(),
        });
        let spawning = engines.clone();
        let window = dekto_gpui::Options {
            host_api_policy: dekto_core::HostApiPolicy {
                write_clipboard: true,
                // So a test sees the runner's listings follow the window's grant.
                reveal_picked_paths: true,
                ..dekto_core::HostApiPolicy::default()
            },
            menu_bar_app,
            ..dekto_gpui::Options::default()
        };
        let (loader, host) = refreshable_host(Config {
            window,
            development: true,
            observer: recorder.clone(),
        });
        let mut settings = host.settings();
        settings.spawn =
            Rc::new(move |options, output| spawning.spawn(options, output, nudge.clone()));
        settings.limits = limits;
        settings.modules = modules;
        settings.net = patient_net();
        if let Some(storage) = storage {
            settings.storage = storage;
        }
        let exits = Rc::new(RefCell::new(Vec::new()));
        let exited = exits.clone();
        let wiring = host.wiring(
            settings,
            Box::new(move |outcome| exited.borrow_mut().push(outcome)),
        );
        let Wiring {
            window,
            first,
            hooks,
            source,
            sessions,
        } = wiring;
        let directory = ImageTestDirectory::new()?;
        if let Some(source) = early {
            let bundle = directory.0.join("app.js");
            std::fs::write(&bundle, format!("{HELLO}{source}"))?;
            loader.load(Load {
                session: SessionNumber::FIRST,
                bundle,
                assets: None,
            })?;
        }
        let mut stage = Self {
            native: headless::Sessions::run(window, first, hooks, source)?,
            loader,
            engines,
            recorder,
            sessions,
            exits,
            shown: Vec::new(),
            nudged,
            directory,
            next: 1 + u64::from(early.is_some()),
        };
        stage.native.settle();
        Ok(stage)
    }

    /// The directory test files go in.
    pub(super) fn path(&self, name: &str) -> PathBuf {
        self.directory.0.join(name)
    }

    /// The next load's number, as a session number.
    pub(super) fn number(&mut self) -> SessionNumber {
        let number = NonZeroU64::new(self.next).expect("numbers start at one");
        self.next += 1;
        SessionNumber::new(number)
    }

    /// Writes `source`, after [`HELLO`], and requests its session, unsettled.
    pub(super) fn request(&mut self, source: &str) -> Result<u64, LoadError> {
        self.request_with_assets(source, None)
    }

    pub(super) fn request_with_assets(
        &mut self,
        source: &str,
        assets: Option<PathBuf>,
    ) -> Result<u64, LoadError> {
        self.request_bundle(&format!("{HELLO}{source}"), assets)
    }

    /// Writes `source` as it is and requests its session, unsettled.
    fn request_bundle(&mut self, source: &str, assets: Option<PathBuf>) -> Result<u64, LoadError> {
        let session = self.number();
        let bundle = self.path("app.js");
        std::fs::write(&bundle, source).expect("a writable test directory");
        self.loader.load(Load {
            session,
            bundle,
            assets,
        })?;
        Ok(session.get())
    }

    /// Requests a session of `source` and gives the main thread the turn that starts it.
    pub(super) fn load(&mut self, source: &str) -> u64 {
        let session = self.request(source).expect("the window is open");
        self.native.settle();
        session
    }

    /// [`Stage::load`] of a whole React app ([`super::test_app::bundle`]), which acknowledges
    /// the protocol itself.
    pub(super) fn load_app(&mut self, bundle: &str) -> u64 {
        let session = self
            .request_bundle(bundle, None)
            .expect("the window is open");
        self.native.settle();
        session
    }

    pub(super) fn all(&self) -> Vec<Seen> {
        self.recorder.seen().clone()
    }

    /// What `session` reported so far.
    pub(super) fn of(&self, session: u64) -> Vec<String> {
        self.recorder
            .seen()
            .iter()
            .filter(|seen| seen.session == Some(session))
            .map(|seen| seen.what.clone())
            .collect()
    }

    /// Waits for `session` to report `what`, giving the main thread its turns.
    pub(super) fn wait(&mut self, session: u64, what: &str) {
        self.wait_until(session, what, true, |reported| reported == what);
    }

    /// Waits for `session` to report something that starts with `prefix`, giving the main
    /// thread its turns.
    pub(super) fn wait_prefix(&mut self, session: u64, prefix: &str) {
        self.wait_until(session, prefix, true, |reported| {
            reported.starts_with(prefix)
        });
    }

    /// Waits for `session` to report `what` while the main thread does nothing.
    pub(super) fn wait_still(&mut self, session: u64, what: &str) {
        self.wait_until(session, what, false, |reported| reported == what);
    }

    /// Waits for a report of `session` that `found` accepts; `wanted` says what for a failure.
    fn wait_until(
        &mut self,
        session: u64,
        wanted: &str,
        turns: bool,
        found: impl Fn(&str) -> bool,
    ) {
        loop {
            // Taken first, so a report after the check is still signalled.
            let _ = self.nudged.try_recv();
            if turns {
                self.native.settle();
                let nodes = self.nodes();
                if self.shown.last() != Some(&nodes) {
                    self.shown.push(nodes);
                }
            }
            let reported = self
                .recorder
                .seen()
                .iter()
                .any(|seen| seen.session == Some(session) && found(&seen.what));
            if reported {
                return;
            }
            assert!(
                self.nudged.recv_timeout(WATCHDOG).is_ok(),
                "session {session} never reported {wanted:?}: {:?}",
                self.all()
            );
        }
    }

    /// Waits for the window's tree to satisfy `found`, giving the main thread its turns;
    /// `wanted` says what for a failure.
    pub(super) fn wait_tree(&mut self, wanted: &str, found: impl Fn(&dekto_core::Tree) -> bool) {
        loop {
            // Taken first, so a batch after the check is still signalled.
            let _ = self.nudged.try_recv();
            self.native.settle();
            if self.native.inspect(&found) == Some(true) {
                return;
            }
            assert!(
                self.nudged.recv_timeout(WATCHDOG).is_ok(),
                "the tree never had {wanted}: {:?}",
                self.all()
            );
        }
    }

    /// How many nodes the window's tree has; `None` while it shows the last frame of an
    /// ended session.
    pub(super) fn nodes(&mut self) -> Option<usize> {
        self.native.inspect(|tree| tree.nodes().count())
    }

    /// Ends the app and returns its outcome.
    pub(super) fn quit(&mut self) -> Outcome {
        self.loader.quit();
        self.native.settle();
        assert!(self.native.stopped());
        self.outcome()
    }

    /// Waits for the app to end by itself, giving the main thread its turns, and returns its
    /// outcome.
    pub(super) fn wait_exit(&mut self) -> Outcome {
        loop {
            // Taken first, so an output after the check is still signalled.
            let _ = self.nudged.try_recv();
            self.native.settle();
            if self.native.stopped() {
                return self.outcome();
            }
            assert!(
                self.nudged.recv_timeout(WATCHDOG).is_ok(),
                "the app never ended: {:?}",
                self.all()
            );
        }
    }

    /// The one outcome the app ended with.
    fn outcome(&self) -> Outcome {
        let exits = self.exits.borrow();
        assert_eq!(exits.len(), 1);
        exits[0]
    }

    /// Waits for every replaced session's JS thread.
    pub(super) fn join_replaced(&mut self) {
        let joining = std::mem::take(&mut self.sessions.borrow_mut().retiring.joining);
        join_all(joining);
    }
}

impl Drop for Stage {
    /// Ends the running engine when a test fails: it may be in an endless loop, and the
    /// rest of the test binary would run beside it.
    fn drop(&mut self) {
        if let Ok(mut sessions) = self.sessions.try_borrow_mut() {
            sessions.finish(Ok(()));
        }
    }
}

/// Waits for `helpers`, and fails instead of hanging when one never ends.
pub(super) fn join_all(helpers: Vec<std::thread::JoinHandle<()>>) {
    let (done, joined) = mpsc::channel();
    let waiter = std::thread::spawn(move || {
        for helper in helpers {
            helper.join().expect("a join helper does not panic");
        }
        let _ = done.send(());
    });
    joined
        .recv_timeout(WATCHDOG)
        .expect("every replaced JS thread ends");
    waiter.join().expect("the waiter does not panic");
}

/// Every report of a process, as text, for a process whose window a test drives itself.
pub(super) struct Watch {
    pub(super) recorder: Arc<Recorder>,
    nudged: mpsc::Receiver<()>,
}

impl Watch {
    pub(super) fn new() -> Self {
        let (nudge, nudged) = mpsc::sync_channel(1);
        Self {
            recorder: Recorder::new(nudge),
            nudged,
        }
    }

    pub(super) fn all(&self) -> Vec<Seen> {
        self.recorder.seen().clone()
    }

    /// The text of every report, in order.
    pub(super) fn texts(&self) -> Vec<String> {
        self.all().into_iter().map(|seen| seen.what).collect()
    }

    /// Waits for a report whose text is `what`, giving `native` the main thread's turns.
    pub(super) fn wait(&self, native: &mut headless::Sessions, what: &str) {
        self.wait_any(native, &[what]);
    }

    /// Waits for a report whose text is one of `whats`, giving `native` the main thread's
    /// turns, and returns the first such text reported.
    pub(super) fn wait_any(&self, native: &mut headless::Sessions, whats: &[&str]) -> String {
        self.wait_for(
            native,
            |what| whats.contains(&what),
            &format!("any of {whats:?}"),
        )
    }

    /// Waits for a report whose text `found` accepts, giving `native` the main thread's
    /// turns, and returns the first such text reported; `wanted` says what for a failure.
    pub(super) fn wait_for(
        &self,
        native: &mut headless::Sessions,
        found: impl Fn(&str) -> bool,
        wanted: &str,
    ) -> String {
        self.wait_seen(native, |seen| found(&seen.what), wanted)
    }

    /// Waits for `session` to report `what`, giving `native` the main thread's turns.
    pub(super) fn wait_of(&self, native: &mut headless::Sessions, session: u64, what: &str) {
        self.wait_seen(
            native,
            |seen| seen.session == Some(session) && seen.what == what,
            &format!("{what:?} from session {session}"),
        );
    }

    /// Waits for a report whose text is `what` while the main thread does nothing.
    pub(super) fn wait_still(&self, what: &str) {
        self.wait_turning(None, |seen| seen.what == what, &format!("{what:?}"));
    }

    fn wait_seen(
        &self,
        native: &mut headless::Sessions,
        found: impl Fn(&Seen) -> bool,
        wanted: &str,
    ) -> String {
        self.wait_turning(Some(native), found, wanted)
    }

    /// Waits for a report `found` accepts, giving `native`, if any, the main thread's turns.
    fn wait_turning(
        &self,
        mut native: Option<&mut headless::Sessions>,
        found: impl Fn(&Seen) -> bool,
        wanted: &str,
    ) -> String {
        loop {
            // Taken first, so a report after the check is still signalled.
            let _ = self.nudged.try_recv();
            if let Some(native) = native.as_deref_mut() {
                native.settle();
            }
            let reported = self
                .recorder
                .seen()
                .iter()
                .find(|seen| found(seen))
                .map(|seen| seen.what.clone());
            if let Some(reported) = reported {
                return reported;
            }
            assert!(
                self.nudged.recv_timeout(WATCHDOG).is_ok(),
                "never reported {wanted}: {:?}",
                self.texts()
            );
        }
    }
}

/// The window of a process that runs one bundle.
pub(super) struct Single {
    pub(super) native: headless::Sessions,
    exits: Rc<RefCell<Vec<Outcome>>>,
    /// What a launch with update settings ends as the process exits.
    ending: Rc<RefCell<Option<Ending>>>,
    sessions: Rc<RefCell<Sessions>>,
}

impl Single {
    pub(super) fn open(
        settings: Settings,
        bundle: Bundle,
        measurement: Option<crate::timings::Timings>,
    ) -> Result<Self, Box<dyn Error>> {
        Self::wired(
            settings,
            dekto_gpui::Options::default(),
            bundle,
            measurement,
            None,
            None,
        )
    }

    /// A process launched with update settings, as `run` wires it: `launched`'s bundle runs,
    /// its observer hears the session, its ending runs as the process exits, and a trial's
    /// judge may replace its session.
    pub(super) fn launched(launched: Launched) -> Result<Self, Box<dyn Error>> {
        Self::launched_in(launched, dekto_gpui::Options::default())
    }

    /// [`Self::launched`] in the window a packaged app's `launch.json` describes.
    pub(super) fn launched_in(
        launched: Launched,
        window: dekto_gpui::Options,
    ) -> Result<Self, Box<dyn Error>> {
        let settings = Settings::of(launched.observer, false, Scope::Single);
        Self::wired(
            settings,
            window,
            launched.bundle,
            None,
            Some(launched.ending),
            launched.replaceable,
        )
    }

    /// [`Self::launched`], whose sessions call `modules`.
    pub(super) fn launched_with_modules(
        launched: Launched,
        modules: Rc<Running>,
    ) -> Result<Self, Box<dyn Error>> {
        let mut settings = Settings::of(launched.observer, false, Scope::Single);
        settings.modules = modules;
        Self::wired(
            settings,
            dekto_gpui::Options::default(),
            launched.bundle,
            None,
            Some(launched.ending),
            launched.replaceable,
        )
    }

    /// [`Self::launched`] with its refreshes going to `refreshes`, as no launch with update
    /// settings has them: every one of those refuses them.
    pub(super) fn launched_refreshing(
        launched: Launched,
        refreshes: RefreshTarget,
    ) -> Result<Self, Box<dyn Error>> {
        let mut settings = Settings::of(launched.observer, false, Scope::Single);
        settings.refreshes = refreshes;
        Self::wired(
            settings,
            dekto_gpui::Options::default(),
            launched.bundle,
            None,
            Some(launched.ending),
            launched.replaceable,
        )
    }

    /// [`Self::launched`], with every session's engine started by `spawn`, and connections
    /// that only the runner closes.
    pub(super) fn launched_spawning(
        launched: Launched,
        spawn: Rc<Spawn>,
    ) -> Result<Self, Box<dyn Error>> {
        let mut settings = Settings::of(launched.observer, false, Scope::Single);
        settings.spawn = spawn;
        settings.net = patient_net();
        Self::wired(
            settings,
            dekto_gpui::Options::default(),
            launched.bundle,
            None,
            Some(launched.ending),
            launched.replaceable,
        )
    }

    fn wired(
        settings: Settings,
        window: dekto_gpui::Options,
        bundle: Bundle,
        measurement: Option<crate::timings::Timings>,
        ending: Option<Ending>,
        replaceable: Option<crate::sessions::Replaceable>,
    ) -> Result<Self, Box<dyn Error>> {
        let exits = Rc::new(RefCell::new(Vec::new()));
        let exited = exits.clone();
        let ending = Rc::new(RefCell::new(ending));
        let ended = ending.clone();
        let Wiring {
            window,
            first,
            hooks,
            source,
            sessions,
        } = Wiring::single(
            settings,
            window,
            bundle,
            measurement,
            Box::new(move |outcome| {
                if let Some(ending) = ended.borrow_mut().take() {
                    ending.end(outcome);
                }
                exited.borrow_mut().push(outcome);
            }),
            replaceable,
        );
        Ok(Self {
            native: headless::Sessions::run(window, first, hooks, source)?,
            exits,
            ending,
            sessions,
        })
    }

    /// Ticks the trial judge's clock, which tests set themselves.
    pub(super) fn ticker(&self) -> Option<crate::updates::Ticker> {
        self.ending.borrow().as_ref().and_then(Ending::ticker)
    }

    /// Whether this launch checks the update source.
    pub(super) fn checks_source(&self) -> bool {
        self.ending
            .borrow()
            .as_ref()
            .is_some_and(Ending::checks_source)
    }

    /// Closes the window as a person does and returns the exit's outcome.
    pub(super) fn close(&mut self) -> Outcome {
        self.native.close_window();
        self.native.settle();
        self.outcome()
    }

    /// The outcome of a process that ended.
    pub(super) fn outcome(&self) -> Outcome {
        assert!(self.native.stopped());
        let exits = self.exits.borrow();
        assert_eq!(exits.len(), 1);
        exits[0]
    }
}

impl Drop for Single {
    /// A process that never exits, as one that died: a trial's judge ends without a
    /// verdict and the store's lock is released. Then its engine is ended, as
    /// [`Stage`]'s is, so that it does not run beside the rest of the test binary.
    fn drop(&mut self) {
        drop(self.ending.borrow_mut().take());
        if let Ok(mut sessions) = self.sessions.try_borrow_mut() {
            sessions.finish(Ok(()));
        }
    }
}
