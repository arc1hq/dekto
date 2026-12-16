//! A process's app sessions, one after another in one window: the loads that ask for
//! them from any thread, and the main-thread state that replaces and ends them.
use crate::{
    Error, Outcome, bundle_image_roots,
    files::{AppFiles, FILES_STOP_WAIT},
    image_roots,
    modules::Running,
    net::AppNet,
    notice::HeldNotice,
    notifications::{self, AppNotifications},
    observer::{JoinError, Observation, Observer, Report, SessionNumber},
    read_bundle,
    refresh::{Asked, Refresh, RefreshTarget},
    session::{Retired, Scope, Script, Session, Settings},
    storage::AppStorage,
    timings::Timings,
};
use dekto_assets::fonts::FontSet;
use dekto_gpui::{
    Callbacks, ProcessHooks, ReplaceClosed, Replacements, Replacer, RunError, SessionSource,
};
use std::{
    cell::{Cell, RefCell},
    path::{Path, PathBuf},
    rc::Rc,
    sync::Arc,
    thread::JoinHandle,
};

/// A request to run a bundle in the window, in a new session that replaces the running
/// one.
#[derive(Clone, Debug)]
pub struct Load {
    /// The new session's number.
    pub session: SessionNumber,
    /// The classic-script bundle, whose path as given is the script's name in stacks.
    pub bundle: PathBuf,
    /// The directory its bundle images come from; without one, or if it does not exist,
    /// bundle images are denied.
    pub assets: Option<PathBuf>,
}

/// Why a load was refused before it reached the main thread; the running session goes
/// on untouched.
#[derive(Debug, thiserror::Error)]
pub enum LoadError {
    /// The bundle or its assets directory could not be read.
    #[error(transparent)]
    Bundle(#[from] Error),
    /// The window is closed or the app is quitting.
    #[error("the window takes no more sessions")]
    Closed,
}

/// Asks, from any thread, for sessions and for the end of the app. Clones share one
/// request slot.
#[derive(Clone)]
pub struct Loader {
    sessions: Replacer<Bundle>,
    refreshes: RefreshTarget,
}

impl Loader {
    /// A loader whose refreshes go to `refreshes`, and the main thread's end of it.
    pub(crate) fn pair(refreshes: RefreshTarget) -> (Self, Replacements<Bundle>) {
        let (sessions, requests) = dekto_gpui::replacements();
        let loader = Self {
            sessions,
            refreshes,
        };
        (loader, requests)
    }

    /// Reads the bundle on this thread, at most [`crate::MAX_BUNDLE_BYTES`] of it, and
    /// asks for its session without waiting for the main thread. Returns the session of
    /// an earlier load this one supersedes, which then never starts. A load the main
    /// thread refuses later is reported as [`Observation::Refused`].
    ///
    /// # Errors
    /// Returns why the bundle could not be read, or that the window takes no more
    /// sessions.
    pub fn load(&self, load: Load) -> Result<Option<SessionNumber>, LoadError> {
        self.request(Bundle::read(load)?)
    }

    /// Asks for the session of a bundle already read, as [`Loader::load`] does.
    pub(crate) fn request(&self, bundle: Bundle) -> Result<Option<SessionNumber>, LoadError> {
        match self.sessions.request(bundle) {
            Ok(superseded) => Ok(superseded.map(|bundle| bundle.session)),
            Err(ReplaceClosed(_)) => Err(LoadError::Closed),
        }
    }

    /// Evaluates a script in the running session, which keeps its state. Reads it on this
    /// thread, at most [`crate::MAX_BUNDLE_BYTES`] of it, and gives it to the session's JS
    /// without waiting for JS or the main thread. One script waits at most for the one
    /// before it: a newer one takes its place.
    ///
    /// Ends in one [`Observation::Refresh`], whatever happens. Only a `--dev` process takes
    /// refreshes; every other refuses each without reading its script, as does a session
    /// that has failed or does not have the window.
    pub fn refresh(&self, refresh: Refresh) {
        self.serve_refresh(self.ask_refresh(refresh));
    }

    /// `refresh`, from here on owed its one [`Observation::Refresh`], for
    /// [`Loader::serve_refresh`] to serve on a thread that can wait for its script.
    pub(crate) fn ask_refresh(&self, refresh: Refresh) -> Asked {
        self.refreshes.ask(refresh)
    }

    /// [`Loader::refresh`] for one asked for earlier.
    pub(crate) fn serve_refresh(&self, asked: Asked) {
        self.refreshes.serve(asked);
    }

    /// Shows `notice` over the app of `session`, or nothing any more with `None`, without
    /// waiting for the main thread. Does nothing in a run other than `--dev`, or when
    /// `session` does not have the window.
    pub(crate) fn show_notice(
        &self,
        session: SessionNumber,
        notice: Option<dekto_gpui::DevNotice>,
    ) {
        self.refreshes.show_notice(session, notice);
    }

    /// Closes the window and ends the app, whatever session runs or is requested.
    /// Never waits.
    pub fn quit(&self) {
        self.sessions.quit();
    }
}

/// Everything read for one session, before the main thread sees it.
pub(crate) struct Bundle {
    session: SessionNumber,
    script: Script,
    image_roots: Arc<dekto_assets::Roots>,
    /// The app fonts of its assets, read and checked on the thread that read the script
    /// (FONTS-1); registered when its session is installed.
    fonts: FontSet,
    /// The update status its JS reads: [`dekto_js::UpdateStatus::OFF`] unless the launch
    /// with update settings gives it its own.
    updates: dekto_js::UpdateFeed,
    /// Where its stop notice waits while another session may still replace it: a trial's,
    /// until its judge decides.
    notice: Option<Arc<HeldNotice>>,
}

impl Bundle {
    pub(crate) fn new(
        session: SessionNumber,
        script: Script,
        image_roots: Arc<dekto_assets::Roots>,
        fonts: FontSet,
    ) -> Self {
        Self {
            session,
            script,
            image_roots,
            fonts,
            updates: dekto_js::UpdateFeed::default(),
            notice: None,
        }
    }

    /// The bundle whose JS reads its update status from `updates`.
    #[cfg(any(target_vendor = "apple", target_os = "linux"))]
    pub(crate) fn with_updates(self, updates: dekto_js::UpdateFeed) -> Self {
        Self { updates, ..self }
    }

    /// The bundle whose session holds its stop notice in `notice` until it is released.
    #[cfg(any(target_vendor = "apple", target_os = "linux"))]
    pub(crate) fn holding(self, notice: Arc<HeldNotice>) -> Self {
        Self {
            notice: Some(notice),
            ..self
        }
    }

    /// Gives `session`, made for this bundle and not yet started, the notice it holds.
    fn hold_notice(&mut self, session: &Rc<RefCell<Session>>) {
        if let Some(notice) = self.notice.take() {
            session.borrow_mut().hold_notice(notice);
        }
    }

    /// Reads a requested load: its script, then the fonts in its assets directory.
    pub(crate) fn read(load: Load) -> Result<Self, Error> {
        let script = Script::read(&load.bundle)?;
        let roots = image_roots(load.assets)?;
        let fonts = scanned_fonts(&roots);
        Ok(Self::new(load.session, script, roots, fonts))
    }

    /// The bundle of `session` from bytes already read (and checked) elsewhere, named
    /// `name` in stacks, with its images in `roots` and its fonts in `fonts`. The bytes
    /// obey [`read_bundle`]'s rules.
    #[cfg(any(target_vendor = "apple", target_os = "linux"))]
    pub(crate) fn from_bytes(
        session: SessionNumber,
        name: &Path,
        bytes: Vec<u8>,
        roots: Arc<dekto_assets::Roots>,
        fonts: FontSet,
    ) -> Result<Self, Error> {
        let script = Script {
            source: crate::bundle_source(bytes)?,
            name: name.to_string_lossy().into_owned(),
        };
        Ok(Self::new(session, script, roots, fonts))
    }

    /// Reads the one bundle of a process, then the fonts in the `assets` beside it, where
    /// its images are too, marking each in `timings`.
    pub(crate) fn beside_assets(bundle: &Path, timings: Option<&Timings>) -> Result<Self, Error> {
        let script = Script::read(bundle)?;
        if let Some(timings) = timings {
            timings.mark("bundle read");
        }
        let roots = bundle_image_roots(bundle)?;
        let fonts = scanned_fonts(&roots);
        if let Some(timings) = timings {
            timings.mark("fonts read");
        }
        Ok(Self::new(SessionNumber::FIRST, script, roots, fonts))
    }
}

/// The fonts in `roots`' assets directory, found by listing it; none without one.
fn scanned_fonts(roots: &dekto_assets::Roots) -> FontSet {
    roots
        .assets
        .as_ref()
        .map_or_else(FontSet::default, FontSet::from_directory)
}

impl Script {
    /// Reads `bundle` by the rules of [`read_bundle`], named as its path is given.
    pub(crate) fn read(bundle: &Path) -> Result<Self, Error> {
        Ok(Self {
            source: read_bundle(bundle)?,
            name: bundle.to_string_lossy().into_owned(),
        })
    }
}

/// How a process that loads sessions on request runs.
pub struct Config {
    /// The window, whose image roots are ignored: each load names its own.
    pub window: dekto_gpui::Options,
    /// Whether engines get the development budgets.
    pub development: bool,
    /// Receives every session's reports.
    pub observer: Arc<dyn Observer>,
}

/// The main thread's end of a [`Loader`].
pub struct Host {
    config: Config,
    requests: Replacements<Bundle>,
    refreshes: RefreshTarget,
}

/// A loader and the host that serves it, whose sessions take no refresh scripts.
#[must_use]
pub fn host(config: Config) -> (Loader, Host) {
    let refreshes = RefreshTarget::off(config.observer.clone());
    hosting(config, refreshes)
}

/// [`host`] for `--dev`, whose sessions take refresh scripts. The one place outside tests
/// that turns them on (HOT-1).
pub(crate) fn refreshable_host(config: Config) -> (Loader, Host) {
    let refreshes = RefreshTarget::on(config.observer.clone());
    hosting(config, refreshes)
}

fn hosting(config: Config, refreshes: RefreshTarget) -> (Loader, Host) {
    let (loader, requests) = Loader::pair(refreshes.clone());
    let host = Host {
        config,
        requests,
        refreshes,
    };
    (loader, host)
}

impl Host {
    /// Runs the app on the main thread: an empty window, then each loaded session in it,
    /// until it quits; `exit` is then called with the outcome, once the last session has
    /// ended. The outcome is a failure only if the process itself could not run; a failed
    /// session is reported and stays replaceable. On macOS this does not return once the
    /// app has run, so `exit` must end the process.
    ///
    /// # Errors
    /// Returns an insufficient main-thread stack before opening the window.
    pub fn run(self, exit: Box<dyn FnOnce(Outcome)>) -> Result<Outcome, Error> {
        crate::stack::check()?;
        let settings = self.settings();
        Ok(self.wiring(settings, exit).run())
    }

    /// What the app's sessions are started with.
    pub(crate) fn settings(&self) -> Settings {
        Settings {
            refreshes: self.refreshes.clone(),
            ..Settings::of(
                self.config.observer.clone(),
                self.config.development,
                Scope::Replaceable,
            )
        }
    }

    /// The app, started with `settings`.
    pub(crate) fn wiring(self, settings: Settings, exit: Exit) -> Wiring {
        Wiring::empty(settings, self.config.window, self.requests, exit)
    }
}

impl Settings {
    /// Settings whose sessions take no refresh scripts.
    pub(crate) fn of(observer: Arc<dyn Observer>, development: bool, scope: Scope) -> Self {
        Self {
            refreshes: RefreshTarget::off(observer.clone()),
            observer,
            spawn: Rc::new(dekto_js::spawn),
            limits: crate::args::limits(development),
            development,
            scope,
            modules: Rc::new(Running::none()),
            storage: Rc::new(AppStorage::memory()),
            net: Rc::new(AppNet::new(dekto_net::Config::default())),
            files: Rc::new(AppFiles::new(FILES_STOP_WAIT)),
            notifications: Arc::new(AppNotifications::new(notifications::stderr())),
            reveal_picked_paths: false,
        }
    }
}

/// What ends the process once its last session has ended.
pub(crate) type Exit = Box<dyn FnOnce(Outcome)>;

/// Ends the process where the platform does not return from its event loop.
pub(crate) fn exit_process(outcome: Outcome) {
    // AppKit's terminate: does not return to main. Run teardown before
    // GPUI starts its timed future wait (app.rs:1285-1287).
    #[cfg(target_os = "macos")]
    std::process::exit(outcome.exit_code());
    #[cfg(not(target_os = "macos"))]
    let _ = outcome;
}

/// What lets a process that runs one bundle replace its session in its window: the main
/// thread's end of the [`Loader`] that asks. A bundle whose stop notice a replacement may
/// cover carries the notice itself ([`Bundle::holding`]).
pub(crate) struct Replaceable {
    pub(crate) requests: Replacements<Bundle>,
}

/// The arguments of [`dekto_gpui::run_sessions`] and the state their callbacks share.
pub(crate) struct Wiring {
    pub(crate) window: dekto_gpui::Options,
    pub(crate) first: dekto_gpui::Session,
    pub(crate) hooks: ProcessHooks,
    pub(crate) source: SessionSource<Bundle>,
    pub(crate) sessions: Rc<RefCell<Sessions>>,
}

impl Wiring {
    /// A process that runs `bundle`'s session, and is never asked for another unless it is
    /// `replaceable`. Every session it runs decides the exit status while it has the window.
    pub(crate) fn single(
        settings: Settings,
        window: dekto_gpui::Options,
        mut bundle: Bundle,
        measurement: Option<Timings>,
        exit: Exit,
        replaceable: Option<Replaceable>,
    ) -> Self {
        let sessions = Sessions::new(settings, &window);
        let session = sessions.borrow().session(bundle.session, measurement);
        let startup = session.borrow().outputs.measurement().cloned();
        sessions.borrow_mut().current = Some(session.clone());
        bundle.hold_notice(&session);
        let requests = if let Some(Replaceable { requests }) = replaceable {
            requests
        } else {
            // The replacer is dropped at once, so no request can come.
            let (_, requests) = dekto_gpui::replacements();
            requests
        };
        let first = native(&sessions, session, bundle);
        let mut wiring = Self::new(sessions, window, first, requests, exit);
        wiring.hooks.startup = startup
            .map(|timings| Box::new(move |name| timings.mark(name)) as Box<dyn Fn(&'static str)>);
        wiring
    }

    /// A process whose window is empty until `requests` brings a load.
    pub(crate) fn empty(
        settings: Settings,
        window: dekto_gpui::Options,
        requests: Replacements<Bundle>,
        exit: Exit,
    ) -> Self {
        let first = placeholder(settings.observer.clone());
        let sessions = Sessions::new(settings, &window);
        Self::new(sessions, window, first, requests, exit)
    }

    fn new(
        sessions: Rc<RefCell<Sessions>>,
        mut window: dekto_gpui::Options,
        first: dekto_gpui::Session,
        requests: Replacements<Bundle>,
        exit: Exit,
    ) -> Self {
        // Requests are served one at a time: a refusal is of the session `next` made last,
        // but does not name it.
        let made = Rc::new(Cell::new(None));
        let refused = made.clone();
        let making = sessions.clone();
        let refusing = sessions.clone();
        let observer = sessions.borrow().settings.observer.clone();
        // Once per process: the centre outlives every session, and so does this sink.
        window.notification_responses = sessions.borrow().settings.notifications.responses();
        let shutdown = sessions.clone();
        Self {
            window,
            first,
            hooks: ProcessHooks {
                startup: None,
                shutdown: Some(Box::new(move |result| {
                    let outcome = shutdown.borrow_mut().finish(result);
                    exit(outcome);
                })),
            },
            source: SessionSource {
                requests,
                next: Box::new(move |mut bundle: Bundle| {
                    made.set(Some(bundle.session));
                    let session = making.borrow().attempt(bundle.session);
                    bundle.hold_notice(&session);
                    Some(native(&making, session, bundle))
                }),
                refused: Box::new(move |error| {
                    let Some(session) = refused.take() else {
                        unreachable!("only a session that `next` made is refused")
                    };
                    refusing.borrow().attempt_refused();
                    observer.observe(Observation::Refused { session, error });
                }),
            },
            sessions,
        }
    }

    /// Runs the app until it quits.
    pub(crate) fn run(self) -> Outcome {
        let result = dekto_gpui::run_sessions(self.window, self.first, self.hooks, self.source);
        self.sessions.borrow_mut().finish(result)
    }
}

/// The process's sessions as the main thread sees them.
pub(crate) struct Sessions {
    pub(crate) settings: Settings,
    /// The session that has the window. Its callbacks hold it themselves, so nothing of
    /// a replaced session arrives here.
    pub(crate) current: Option<Rc<RefCell<Session>>>,
    pub(crate) retiring: Retiring,
    outcome: Option<Outcome>,
}

impl Sessions {
    /// The sessions of `window`, whose listings reveal paths exactly when its
    /// `reveal_picked_paths` grant lets its picks do so.
    fn new(mut settings: Settings, window: &dekto_gpui::Options) -> Rc<RefCell<Self>> {
        settings.reveal_picked_paths = window.host_api_policy.reveal_picked_paths;
        Rc::new(RefCell::new(Self {
            settings,
            current: None,
            retiring: Retiring::default(),
            outcome: None,
        }))
    }

    fn session(&self, number: SessionNumber, measurement: Option<Timings>) -> Rc<RefCell<Session>> {
        Rc::new(RefCell::new(Session::new(
            number,
            &self.settings,
            measurement,
        )))
    }

    /// A session to try in the window, with the running one's reports waiting for it.
    fn attempt(&self, number: SessionNumber) -> Rc<RefCell<Session>> {
        if let Some(running) = &self.current {
            running.borrow().pause();
        }
        self.session(number, None)
    }

    /// The window refused the attempted session: the running one goes on, and shows the
    /// stop notice it held for the replacement.
    fn attempt_refused(&self) {
        if let Some(running) = &self.current {
            let running = running.borrow();
            running.resume();
            running.release_notice();
        }
    }

    /// Makes `session` the one that has the window. The session it replaces reports and
    /// delivers nothing more; its JS thread is interrupted and joined elsewhere, and its
    /// module queue is closed, so the module events still waiting in it are dropped.
    fn take_over(&mut self, session: &Rc<RefCell<Session>>) {
        let replaced = self.current.replace(session.clone());
        if let Some(replaced) = replaced
            && !Rc::ptr_eq(&replaced, session)
            && let Some(retired) = replaced.borrow_mut().retire()
        {
            self.retiring.join(retired);
        }
    }

    /// Sends the native modules' events, the clicks on the app's notifications and the
    /// refreshes to the session that has the window while its JS runs, and refuses them as
    /// no session otherwise: before the first session, after its engine failed to start, and
    /// once the app has quit. The one place any of these targets changes, called once a
    /// session has taken over the window and started, and once the running one has ended. A
    /// session the window refused never took it over, so the session that kept the window
    /// keeps them; a session that stopped keeps the targets until it is replaced: its closed
    /// queues refuse events and clicks as no session, and its failure refuses refreshes.
    fn route_events(&self) {
        let session = self.current.as_ref().map(|session| session.borrow());
        let session = session.as_deref();
        let events = session.and_then(Session::module_events);
        let responses = session.and_then(Session::notification_responses);
        let refreshes = session.and_then(Session::refreshes);
        self.settings.modules.route(events);
        self.settings.notifications.route(responses);
        self.settings.refreshes.route(refreshes);
    }

    /// Ends the running session, waiting for its JS thread and for no replaced one's:
    /// an older JS thread that still runs ends with the process. Then stops the native
    /// modules, waiting for their workers at most for the stop wait, the HTTP client, whose
    /// running requests it interrupts, waiting for its workers at most for its own, the file
    /// worker, whose queued calls complete `stopped`, waiting at most for its own, and the
    /// storage writer, which writes and flushes the last changes, waiting at most for its
    /// own.
    pub(crate) fn finish(&mut self, result: Result<(), RunError>) -> Outcome {
        if let Some(outcome) = self.outcome {
            return outcome;
        }
        let ran = if result.is_ok() {
            Outcome::Success
        } else {
            Outcome::Failed
        };
        let ended = if let Some(session) = &self.current {
            session.borrow_mut().finish(result)
        } else {
            if let Err(error) = result {
                self.settings.observer.observe(Observation::Failed(error));
            }
            ran
        };
        self.route_events();
        // After the session's JS thread, so the calls a stop drops reply into its closed
        // queue.
        self.settings.modules.stop();
        // After the session's JS thread, which sends no more requests; the session closed
        // its own on the way.
        self.settings.net.stop();
        // After the session's JS thread, which queues no more calls; the session closed its
        // own on the way.
        self.settings.files.stop();
        // After the session's JS thread, so its last changes are in the batch the writer
        // takes. A replaced session's JS thread that still runs is interrupted, which
        // refuses its storage calls.
        self.settings.storage.stop();
        let outcome = match self.settings.scope {
            Scope::Single => ended,
            Scope::Replaceable => ran,
        };
        self.outcome = Some(outcome);
        outcome
    }
}

/// Starts a helper thread; `std::thread` outside tests.
pub(crate) type Helper = fn(Box<dyn FnOnce() + Send>) -> std::io::Result<JoinHandle<()>>;

/// Replaced sessions' JS threads, each joined by a helper thread of its own, so one
/// that never ends delays no other.
pub(crate) struct Retiring {
    pub(crate) helper: Helper,
    /// The helpers that have not ended, as of the last replacement.
    pub(crate) joining: Vec<JoinHandle<()>>,
}

impl Default for Retiring {
    fn default() -> Self {
        Self {
            helper: |join| {
                std::thread::Builder::new()
                    .name("dekto-join".into())
                    .spawn(join)
            },
            joining: Vec::new(),
        }
    }
}

impl Retiring {
    /// Joins an interrupted JS thread without waiting for it here.
    pub(crate) fn join(&mut self, retired: Retired) {
        self.joining.retain(|helper| !helper.is_finished());
        let retired = Arc::new(retired);
        let joining = retired.clone();
        let started = (self.helper)(Box::new(move || {
            if let Err(error) = joining.runtime.join() {
                joining.join_failed(JoinError::Thread(error));
            }
        }));
        match started {
            Ok(helper) => {
                self.joining.push(helper);
                // The helper's clone outlives this one, or has already joined: dropping
                // the last runtime handle waits only for a thread nobody has joined.
                drop(retired);
            }
            Err(error) => {
                retired.join_failed(JoinError::Helper(error));
                // Dropping the runtime would join its thread here, on the main thread.
                std::mem::forget(retired);
            }
        }
    }
}

/// `session`'s callbacks, which hold it and nothing of any other session.
fn native(
    sessions: &Rc<RefCell<Sessions>>,
    session: Rc<RefCell<Session>>,
    bundle: Bundle,
) -> dekto_gpui::Session {
    let Bundle {
        script,
        image_roots,
        fonts,
        updates,
        ..
    } = bundle;
    let (outputs, files) = {
        let session = session.borrow();
        (session.outputs.clone(), session.files.clone())
    };
    // What JS and the renderer need of the set once it is registered and dropped. Every
    // family the set declares stays declared, even one with no usable face, which then
    // draws in the system font, so a broken font never turns the app's commits invalid.
    let declared = fonts.declared().clone();
    let read: Vec<String> = fonts.warnings().iter().map(ToString::to_string).collect();
    let font_reports = outputs.clone();
    let events = session.clone();
    let retired = session.clone();
    let errors = session.clone();
    let alerts = session.clone();
    let questions = session.clone();
    let taken_back = session.clone();
    let environments = session.clone();
    let diagnostics = outputs.reporter.clone();
    let environment_errors = outputs.reporter.clone();
    let sessions = sessions.clone();
    dekto_gpui::Session {
        callbacks: Callbacks {
            event: Box::new(move |event| events.borrow_mut().event(event)),
            retired: Box::new(move |nodes| retired.borrow_mut().retired(nodes)),
            error: Box::new(move |error| errors.borrow_mut().apply_error(error)),
            // Never touches the session: a diagnostic is not a failure. The renderer has
            // already recovered.
            diagnostic: Box::new(move |diagnostic| {
                diagnostics.report_main(Report::Warning(format!("render: {diagnostic}")));
            }),
            alert: Box::new(move |id, result| alerts.borrow_mut().alert_result(id, result)),
            quit: dekto_gpui::QuitQuestions {
                ask: Box::new(move |request| questions.borrow().ask_quit(request)),
                take_back: Box::new(move |request| taken_back.borrow().take_back_quit(request)),
            },
        },
        image_roots: Some(image_roots),
        files,
        fonts: dekto_gpui::Fonts {
            set: fonts,
            registered: Some(Box::new(move |unused| {
                if let Some(timings) = font_reports.measurement() {
                    timings.mark("fonts registered");
                }
                let unused = unused.iter().map(ToString::to_string);
                for warning in read.into_iter().chain(unused) {
                    font_reports
                        .reporter
                        .report_main(Report::Warning(format!("fonts: {warning}")));
                }
            })),
        },
        environment: Some(Box::new(move |snapshot| {
            environments.borrow_mut().environment(snapshot);
        })),
        environment_error: Some(Box::new(move |error| {
            environment_errors.report_main(Report::Warning(format!("environment: {error}")));
        })),
        applied: Some(Box::new(outputs.applied())),
        ready: Box::new(move |root, renderer, environment| {
            if let Some(timings) = outputs.measurement() {
                timings.mark("window ready");
            }
            sessions.borrow_mut().take_over(&session);
            session
                .borrow_mut()
                .launch(script, updates, declared, root, environment, renderer);
            sessions.borrow().route_events();
        }),
    }
}

/// The session of an empty window: no engine, nothing drawn.
fn placeholder(observer: Arc<dyn Observer>) -> dekto_gpui::Session {
    dekto_gpui::Session {
        callbacks: Callbacks {
            event: Box::new(|_| {}),
            retired: Box::new(|_| {}),
            error: Box::new(|_| {}),
            diagnostic: Box::new(|_| {}),
            alert: Box::new(|_, _| {}),
            quit: dekto_gpui::QuitQuestions::unheard(),
        },
        image_roots: None,
        files: dekto_core::files::SharedGrants::default(),
        fonts: dekto_gpui::Fonts::default(),
        environment: None,
        environment_error: None,
        applied: None,
        ready: Box::new(move |_, _, _| observer.observe(Observation::Window)),
    }
}
