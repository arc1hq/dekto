//! One app session: its JS runtime, its failure and what it reports. The main thread
//! owns it; its JS thread holds only the latches and the reporter in [`Outputs`].
use crate::{
    Outcome,
    files::{AppFiles, SessionFiles},
    modules::Running,
    net::{AppNet, SessionNet},
    notice::HeldNotice,
    notifications::AppNotifications,
    observer::{JoinError, Observation, Observer, Report, SessionNumber, Stop},
    refresh::{RefreshEnd, RefreshTarget, SessionRefreshes, Unanswered},
    storage::AppStorage,
    timings::Timings,
};
use dekto_core::EnvironmentSnapshot;
use dekto_js::{Output, StopReason};
use std::{
    rc::Rc,
    sync::{
        Arc, Condvar, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
};

/// Starts a JS thread; [`dekto_js::spawn`] outside tests.
pub(crate) type Spawn = dyn Fn(
    dekto_js::Options,
    Box<dyn Fn(Output) + Send>,
) -> Result<dekto_js::Handle, dekto_js::Error>;

/// Whether a process runs one session for its whole life.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Scope {
    /// One: its failure decides the exit status.
    Single,
    /// Each load replaces the session, and a failed one is only reported.
    Replaceable,
}

/// What every session of a process is started with.
#[derive(Clone)]
pub(crate) struct Settings {
    pub(crate) observer: Arc<dyn Observer>,
    pub(crate) spawn: Rc<Spawn>,
    pub(crate) limits: dekto_js::Limits,
    /// Whether `limits` are the development budgets, which a stop's text depends on.
    pub(crate) development: bool,
    pub(crate) scope: Scope,
    /// The process's native modules, which every session calls and none ends.
    pub(crate) modules: Rc<Running>,
    /// The app's key-value storage, which every session calls and none ends: a reload or
    /// an update replacement sees every change made before it.
    pub(crate) storage: Rc<AppStorage>,
    /// The HTTP client behind `fetch`, which every session submits to through an owner of
    /// its own and none ends.
    pub(crate) net: Rc<AppNet>,
    /// The worker behind `__dekto.files`, which every session queues on through a host of
    /// its own and none ends.
    pub(crate) files: Rc<AppFiles>,
    /// Where clicks on the app's notifications go, whichever session posted them, and
    /// whether the process said notifications are unavailable here.
    pub(crate) notifications: Arc<AppNotifications>,
    /// Where refresh scripts go, and whether the engines take any.
    pub(crate) refreshes: RefreshTarget,
    /// The window's `reveal_picked_paths` grant, which a session's listings follow as its
    /// picks do. The wiring copies it from the window's options.
    pub(crate) reveal_picked_paths: bool,
}

/// What a session's JS thread starts from, apart from the window's side of it.
pub(crate) struct Script {
    pub(crate) source: String,
    /// The script's name in stacks.
    pub(crate) name: String,
}

pub(crate) enum Phase {
    Starting,
    Running(LiveSession),
    Failed(LiveSession),
    /// No engine started. The handle keeps the session's queue open, as a failed engine's
    /// does, so that the window goes on waiting for the next session.
    NotStarted(dekto_gpui::Handle),
    ShuttingDown,
    Finished(Outcome),
}

pub(crate) struct LiveSession {
    pub(crate) runtime: dekto_js::Handle,
    renderer: dekto_gpui::Handle,
}

pub(crate) struct Session {
    pub(crate) phase: Phase,
    pub(crate) outputs: Outputs,
    pub(crate) overflow: Overflow,
    spawn: Rc<Spawn>,
    limits: dekto_js::Limits,
    modules: dekto_js::NativeModules,
    storage: dekto_storage::Storage,
    /// Whether the engine takes refresh scripts.
    refresh: bool,
    /// Closed in the turn that ends or replaces the session, whether or not its JS thread
    /// ever ends.
    net: SessionNet,
    /// The session's file handles, one table per session: its window admits drops and
    /// panel choices to it, and native empties it when the session ends.
    pub(crate) files: dekto_core::files::SharedGrants,
    /// The session's file calls over [`Session::files`], closed in the turn that ends or
    /// replaces the session, whether or not its JS thread ever ends.
    file_calls: SessionFiles,
    /// The newest environment sample taken before the engine was attached.
    retained: Option<EnvironmentSnapshot>,
}

impl Session {
    /// A session that has not started. Only a process's first session is measured: the
    /// measurement counts batches from its own start.
    pub(crate) fn new(
        number: SessionNumber,
        settings: &Settings,
        measurement: Option<Timings>,
    ) -> Self {
        let files = dekto_core::files::SharedGrants::default();
        Self {
            phase: Phase::Starting,
            outputs: Outputs {
                reporter: Arc::new(Reporter::new(number, settings.observer.clone())),
                failed: Arc::default(),
                stopping: Arc::default(),
                announced: Arc::default(),
                measurement,
                development: settings.development,
                announces: settings.scope == Scope::Single,
                held: None,
                refreshes: Arc::default(),
                notifications: settings.notifications.clone(),
            },
            overflow: Overflow::default(),
            spawn: settings.spawn.clone(),
            limits: settings.limits.clone(),
            modules: settings.modules.native(),
            storage: settings.storage.handle(),
            refresh: settings.refreshes.is_on(),
            net: settings.net.session(),
            files: files.clone(),
            file_calls: settings.files.session(files, settings.reveal_picked_paths),
            retained: None,
        }
    }

    /// Holds this session's stop notice in `held` until it is released. Called before the
    /// session starts.
    pub(crate) fn hold_notice(&mut self, held: Arc<HeldNotice>) {
        debug_assert!(matches!(self.phase, Phase::Starting));
        self.outputs.held = Some(held);
    }

    /// Shows the notice this session's stop owed while it was held, on the main thread,
    /// and lets later stops show theirs: the session that was to replace it never came.
    pub(crate) fn release_notice(&self) {
        if let Some(held) = &self.outputs.held
            && let Err(error) = held.release_now()
        {
            self.warn(format!("stop notice discarded: {error}"));
        }
    }

    /// Starts `script` on a JS thread of its own, with `root`, the window's `environment`,
    /// the update status in `updates` and the font families its assets declare, or fails
    /// the session.
    pub(crate) fn launch(
        &mut self,
        script: Script,
        updates: dekto_js::UpdateFeed,
        fonts: dekto_core::FontFamilies,
        root: dekto_core::NodeId,
        environment: EnvironmentSnapshot,
        renderer: dekto_gpui::Handle,
    ) {
        let options = dekto_js::Options {
            source: script.source,
            name: script.name,
            startup: dekto_core::Startup {
                version: dekto_core::PROTOCOL_VERSION,
                roots: vec![root],
                environment,
                fonts,
            },
            limits: self.limits.clone(),
            updates,
            modules: self.modules.clone(),
            http: self.net.http(),
            sockets: self.net.sockets(),
            files: self.file_calls.native(),
            storage: self.storage.clone(),
            refresh: self.refresh,
        };
        self.start(options, renderer);
    }

    pub(crate) fn start(&mut self, options: dekto_js::Options, renderer: dekto_gpui::Handle) {
        let output = self.output_handler(renderer.clone());
        self.start_with_output(options, renderer, output);
    }

    /// Receives the JS thread's outputs, until the session is ending.
    pub(crate) fn output_handler(
        &self,
        sink: dekto_gpui::Handle,
    ) -> impl Fn(Output) + Send + 'static {
        let outputs = self.outputs.clone();
        move |output| {
            // Teardown interruptions must not turn a successful session into failure.
            if !outputs.stopping.load(Ordering::Acquire) {
                outputs.received(output, &sink);
            }
        }
    }

    pub(crate) fn start_with_output(
        &mut self,
        options: dekto_js::Options,
        renderer: dekto_gpui::Handle,
        output: impl Fn(Output) + Send + 'static,
    ) {
        debug_assert!(matches!(self.phase, Phase::Starting));
        let spawn = self.spawn.clone();
        match self
            .outputs
            .reporter
            .started(|| spawn(options, Box::new(output)))
        {
            Ok(runtime) => self.phase = Phase::Running(LiveSession { runtime, renderer }),
            Err(error) => {
                self.outputs.failed.store(true, Ordering::Release);
                self.outputs.announce_now(&renderer);
                self.phase = Phase::NotStarted(renderer);
                self.stopped(Stop::NotStarted(error));
            }
        }
        if let Some(snapshot) = self.retained.take() {
            self.environment(snapshot);
        }
    }

    fn stopped(&self, stop: Stop) {
        self.outputs.reporter.report_main(Report::Stopped(stop));
    }

    fn warn(&self, text: String) {
        self.outputs.reporter.report_main(Report::Warning(text));
    }

    fn refresh_failure(&mut self) {
        // Worker failures are owned data in an atomic latch. Only the main thread
        // transitions resource ownership; every callback reconciles that latch.
        if self.outputs.failed.load(Ordering::Acquire) && matches!(self.phase, Phase::Running(_)) {
            let previous = std::mem::replace(&mut self.phase, Phase::ShuttingDown);
            let Phase::Running(live) = previous else {
                unreachable!("running state was checked without intervening callbacks")
            };
            self.phase = Phase::Failed(live);
        }
    }

    pub(crate) fn event(&mut self, event: dekto_core::Event) {
        self.refresh_failure();
        if let Phase::Running(live) = &self.phase {
            forward_event(&live.runtime, event, &self.overflow, |warning| {
                self.warn(warning.to_owned());
            });
        }
    }

    pub(crate) fn retired(&mut self, nodes: &[dekto_core::NodeId]) {
        self.refresh_failure();
        if let Phase::Running(live) = &self.phase {
            // Retirement touches only the transport log, never the engine.
            let _ = live.runtime.retire(nodes);
        }
    }

    /// Forwards one native alert completion to the reliable JS completion slot.
    /// A stopped or failed runtime has discarded its resolvers, so there is nothing to
    /// settle and the completion is dropped.
    pub(crate) fn alert_result(
        &mut self,
        id: dekto_core::AlertRequestId,
        result: Result<dekto_core::AlertResult, dekto_core::AlertServiceError>,
    ) {
        self.refresh_failure();
        if let Phase::Running(live) = &self.phase {
            match live.runtime.alert_result(id, result) {
                Ok(()) | Err(dekto_js::Error::Stopped) => {}
                Err(error) => self.warn(format!("alert completion: {error}")),
            }
        }
    }

    /// Asks the app of a live engine whether it may quit, without waiting for its JS.
    ///
    /// A failed session's too: its failure cleared the flag that has native ask
    /// ([`Outputs::fail`]), so this is a question from the moment before, and only the engine
    /// knows what becomes of it. One that goes on may still take it, and one that stopped
    /// gives it back.
    pub(crate) fn ask_quit(&self, request: dekto_core::QuitRequestId) {
        if let Some(questions) = self.quit_requests() {
            questions.ask(request);
        }
    }

    /// Takes the question back and returns whether the app will not answer it, without
    /// waiting for its JS. True also when no engine runs.
    pub(crate) fn take_back_quit(&self, request: dekto_core::QuitRequestId) -> bool {
        self.quit_requests()
            .is_none_or(|questions| questions.withdraw(request))
    }

    /// Where native asks the engine's app whether it may quit; `None` while none runs.
    fn quit_requests(&self) -> Option<dekto_js::QuitRequests> {
        match &self.phase {
            Phase::Running(live) | Phase::Failed(live) => Some(live.runtime.quit_requests()),
            Phase::Starting | Phase::NotStarted(_) | Phase::ShuttingDown | Phase::Finished(_) => {
                None
            }
        }
    }

    /// Forwards one environment sample to a running engine. One captured before the
    /// engine starts is retained for it, the newest replacing an older one. Once JS has
    /// stopped, samples are dropped without a warning: the stop is the reported failure.
    /// Between the engine closing its environment slot and its `Stopped` output setting
    /// the failure latch, the engine refuses with `Stopped`, which is dropped the same way.
    pub(crate) fn environment(&mut self, snapshot: EnvironmentSnapshot) {
        self.refresh_failure();
        match &self.phase {
            Phase::Starting => self.retained = Some(snapshot),
            Phase::Running(live) => match live.runtime.environment(snapshot) {
                Ok(()) | Err(dekto_js::Error::Stopped) => {}
                Err(error) => self.warn(format!("environment discarded: {error}")),
            },
            Phase::Failed(_) | Phase::NotStarted(_) | Phase::ShuttingDown | Phase::Finished(_) => {}
        }
    }

    pub(crate) fn apply_error(&mut self, error: dekto_core::ApplyError) {
        self.outputs.failed.store(true, Ordering::Release);
        self.stopped(Stop::Rejected(error.clone()));
        self.outputs.refreshes.end_all(|| RefreshEnd::Stopped);
        self.refresh_failure();
        if let Phase::Failed(live) = &self.phase {
            // Here, not when JS takes the stop in: its JS may never return to do so.
            self.outputs.announce_now(&live.renderer);
            // Stopped means JS already failed; the retained native frame stays frozen.
            if let Err(failure) = live.runtime.apply_error(error) {
                self.warn(format!("fatal delivery: {failure}"));
            }
        }
    }

    /// Where native modules' events reach this session's JS while it runs; `None` once it
    /// has failed or ended, or when its engine never started.
    pub(crate) fn module_events(&self) -> Option<dekto_js::ModuleEvents> {
        match &self.phase {
            Phase::Running(live) => Some(live.runtime.module_events()),
            Phase::Starting
            | Phase::Failed(_)
            | Phase::NotStarted(_)
            | Phase::ShuttingDown
            | Phase::Finished(_) => None,
        }
    }

    /// Where clicks on the app's notifications reach this session's JS while it runs;
    /// `None` once it has failed or ended, or when its engine never started.
    pub(crate) fn notification_responses(&self) -> Option<dekto_js::NotificationResponses> {
        match &self.phase {
            Phase::Running(live) => Some(live.runtime.notification_responses()),
            Phase::Starting
            | Phase::Failed(_)
            | Phase::NotStarted(_)
            | Phase::ShuttingDown
            | Phase::Finished(_) => None,
        }
    }

    /// Where refresh scripts reach this session while it has the window; `None` once it has
    /// ended, or when its engine never started. A failed session is named too, so that it
    /// refuses a refresh for the failure.
    pub(crate) fn refreshes(&self) -> Option<SessionRefreshes> {
        match &self.phase {
            Phase::Running(live) | Phase::Failed(live) => Some(SessionRefreshes {
                number: self.outputs.reporter.session,
                engine: live.runtime.refreshes(),
                unanswered: self.outputs.refreshes.clone(),
                failed: self.outputs.failed.clone(),
                stopping: self.outputs.stopping.clone(),
                window: live.renderer.clone(),
            }),
            Phase::Starting | Phase::NotStarted(_) | Phase::ShuttingDown | Phase::Finished(_) => {
                None
            }
        }
    }

    /// Makes the JS thread's reports wait while another session is tried in the window:
    /// the replacement closes this one's transport before it retires it, and what that
    /// makes JS report is noise. `resume` ends it if the other session was refused.
    pub(crate) fn pause(&self) {
        self.outputs.reporter.pause();
    }

    pub(crate) fn resume(&self) {
        self.outputs.reporter.resume();
    }

    /// Ends this session because another takes its window: from here on it reports and
    /// delivers nothing, its engine is interrupted and its HTTP requests are cancelled.
    /// Returns the runtime, which the caller must not join or drop on the main thread;
    /// `None` when none was started.
    /// Waits at most for an [`Observer`] call in progress.
    pub(crate) fn retire(&mut self) -> Option<Retired> {
        self.outputs.stopping.store(true, Ordering::Release);
        self.outputs.reporter.silence();
        // After the silence, so no answer of its JS thread is reported once this returns.
        self.outputs.refreshes.end_all(|| RefreshEnd::Replaced);
        match std::mem::replace(&mut self.phase, Phase::ShuttingDown) {
            Phase::Running(live) | Phase::Failed(live) => {
                // The window closed its transport first, so an engine that waited for
                // queue space is awake.
                live.runtime.shutdown();
                // Here, not when the JS thread ends, which it may never do; after the
                // shutdown, which closed its lane, so no reply the close drops reaches JS.
                self.net.close();
                self.file_calls.close();
                Some(Retired {
                    runtime: live.runtime,
                    reporter: self.outputs.reporter.clone(),
                })
            }
            Phase::Starting | Phase::NotStarted(_) | Phase::ShuttingDown | Phase::Finished(_) => {
                None
            }
        }
    }

    pub(crate) fn finish(&mut self, result: Result<(), dekto_gpui::RunError>) -> Outcome {
        if let Phase::Finished(outcome) = self.phase {
            return outcome;
        }
        let outputs = &self.outputs;
        if let Err(error) = result {
            outputs
                .reporter
                .observer
                .observe(Observation::Failed(error));
            outputs.failed.store(true, Ordering::Release);
        }
        if let Some(timings) = &outputs.measurement {
            timings.mark("shutdown requested");
        }
        outputs.stopping.store(true, Ordering::Release);
        // The join below must not wait for a report that waits for this thread.
        outputs.reporter.resume();
        match std::mem::replace(&mut self.phase, Phase::ShuttingDown) {
            Phase::Running(LiveSession { runtime, renderer })
            | Phase::Failed(LiveSession { runtime, renderer }) => {
                // Release backpressure before interrupting and joining the engine.
                renderer.close_submissions();
                runtime.shutdown();
                // Before the join, which a JS thread that never ends would hold up; after
                // the shutdown, which closed its lane, so no reply the close drops reaches
                // JS.
                self.net.close();
                self.file_calls.close();
                if let Err(error) = runtime.join() {
                    outputs.failed.store(true, Ordering::Release);
                    outputs
                        .reporter
                        .report_main(Report::JoinFailed(JoinError::Thread(error)));
                }
            }
            Phase::NotStarted(renderer) => renderer.close_submissions(),
            Phase::Starting | Phase::ShuttingDown | Phase::Finished(_) => {}
        }
        outputs.refreshes.end_all(|| RefreshEnd::Stopped);
        let outcome = if outputs.failed.load(Ordering::Acquire) {
            Outcome::Failed
        } else {
            Outcome::Success
        };
        self.phase = Phase::Finished(outcome);
        if let Some(timings) = &outputs.measurement {
            timings.mark("JS joined");
            timings.report();
        }
        outcome
    }
}

/// The interrupted runtime of a session that another has replaced. Dropping it can join
/// its JS thread.
pub(crate) struct Retired {
    pub(crate) runtime: dekto_js::Handle,
    reporter: Arc<Reporter>,
}

impl Retired {
    /// Reports that the JS thread was not seen to end, whatever was silenced.
    pub(crate) fn join_failed(&self, error: JoinError) {
        self.reporter.report_main(Report::JoinFailed(error));
    }
}

/// A session's latches and reporter, shared with its JS thread.
#[derive(Clone)]
pub(crate) struct Outputs {
    pub(crate) reporter: Arc<Reporter>,
    /// The session failed: it sends no more batches and starts no more native effects.
    pub(crate) failed: Arc<AtomicBool>,
    /// The session is ending: later outputs are dropped.
    pub(crate) stopping: Arc<AtomicBool>,
    /// The window was told that the app stopped.
    announced: Arc<AtomicBool>,
    measurement: Option<Timings>,
    development: bool,
    /// Whether the window says that the app stopped when the session fails, for any
    /// reason but shutdown. Only a process that runs one session does: under `dekto dev`
    /// the command's error screen replaces the session instead.
    announces: bool,
    /// Where the notice waits while another session may still replace this one.
    held: Option<Arc<HeldNotice>>,
    /// The refreshes the session has not answered.
    pub(crate) refreshes: Arc<Unanswered>,
    /// The process's notifications, which note each call's answer.
    notifications: Arc<AppNotifications>,
}

impl Outputs {
    /// Handles one output on the JS thread; `handle` is the session's own renderer.
    pub(crate) fn received(&self, output: Output, handle: &dekto_gpui::Handle) {
        match output {
            Output::Batch(batch) => {
                if !self.failed.load(Ordering::Acquire) {
                    if let Some(timings) = &self.measurement {
                        timings.submitted();
                    }
                    // Closure means shutdown has closed transport and preserved the last frame.
                    if let Err(error) = handle.submit_blocking(batch) {
                        self.reporter
                            .report(Report::Warning(format!("commit discarded: {error}")));
                    }
                }
            }
            Output::Console { level, text } => {
                self.reporter.report(Report::Console { level, text });
            }
            Output::Exception {
                name,
                message,
                stack,
                rejection,
            } => {
                // A rejection nobody handled is only reported: the app goes on, as React
                // Native's release builds do. An exception ends it.
                if !rejection {
                    self.fail(handle);
                }
                self.reporter.report(Report::Exception {
                    name,
                    message,
                    stack,
                    rejection,
                });
                if !rejection {
                    self.end_refreshes(|| RefreshEnd::Failed);
                    self.announce(handle);
                }
            }
            Output::Stopped(reason) if reason != StopReason::Shutdown => {
                self.fail(handle);
                self.reporter.report(Report::Stopped(Stop::Ended {
                    reason,
                    development: self.development,
                }));
                self.end_refreshes(|| RefreshEnd::Stopped);
                self.announce(handle);
            }
            Output::Ready => {
                if let Some(timings) = &self.measurement {
                    timings.mark("bundle evaluated");
                }
                self.reporter.report(Report::Loaded);
            }
            Output::AlertRequest(request) => {
                // A failed session shows a frozen frame and its runtime discards resolvers.
                if !self.failed.load(Ordering::Acquire) {
                    // Same queue as commits: the sheet opens only after earlier commits apply.
                    // Closure means teardown, whose runtime shutdown discards the resolver.
                    if let Err(error) = handle.alert_blocking(request) {
                        self.reporter
                            .report(Report::Warning(format!("alert discarded: {error}")));
                    }
                }
            }
            Output::ClipboardRequest { command, reply } => {
                handle.clipboard(command, self.failed.clone(), move |result| {
                    let _ = reply.complete(result);
                });
            }
            Output::LinkRequest { command, reply } => {
                handle.linking(command, self.failed.clone(), move |result| {
                    let _ = reply.complete(result);
                });
            }
            Output::DialogRequest { command, reply } => {
                if self.failed.load(Ordering::Acquire) {
                    // A failed session's frozen frame stays as it is: its request never
                    // reaches the window, which would show a held session for it.
                    let _ = reply.complete(Err(dekto_core::HostApiError::Stopped));
                } else {
                    // Behind earlier commits, like clipboard work. Native reads the flag
                    // again, so a session that fails while it is queued gets `stopped`.
                    handle.dialog(command.request, self.failed.clone(), move |result| {
                        let _ = reply.complete(result);
                    });
                }
            }
            Output::NotificationRequest { command, reply } => {
                if self.failed.load(Ordering::Acquire) {
                    // A failed session reaches nothing native: its call neither installs
                    // the process's centre nor takes a token.
                    let _ = reply.complete(Err(dekto_core::HostApiError::Stopped));
                } else {
                    // Behind earlier commits, like clipboard work. Native reads the flag
                    // again, so a session that fails while it is queued gets `stopped`.
                    let notifications = self.notifications.clone();
                    handle.notification(command, self.failed.clone(), move |result| {
                        notifications.answered(&result);
                        let _ = reply.complete(result);
                    });
                }
            }
            Output::ColorScheme(scheme) => {
                // A failed session's frozen frame keeps the appearance it had.
                if !self.failed.load(Ordering::Acquire) {
                    handle.set_color_scheme(scheme);
                }
            }
            Output::QuitRequests(handled) => {
                // A failed app's listener is never asked, whatever it mounts from then on.
                handle.set_quit_requests(handled && !self.failed.load(Ordering::Acquire));
            }
            // A failed session's too: its engine may go on, and the person who was asked
            // just before the failure still decides.
            Output::QuitAnswer { request, quit } => handle.answer_quit(request, quit),
            Output::Refreshed { number, result } => self.refreshed(number, result),
            Output::Acknowledged(_) | Output::Stopped(_) => {}
        }
    }

    /// Answers refresh `number`, on the JS thread, as one report of the session.
    fn refreshed(&self, number: u64, result: Option<String>) {
        self.reporter
            .admit(|| self.refreshes.answered(number, result));
    }

    /// Ends the unanswered refreshes as `end`, on the JS thread, behind the report that says
    /// why. A session silenced by then is being replaced, which ends them instead.
    fn end_refreshes(&self, end: fn() -> RefreshEnd) {
        self.reporter.admit(|| self.refreshes.end_all(end));
    }

    /// Fails the session. Its engine may go on: its commits and alerts are discarded, its
    /// host requests refused, and its app no longer asked before a quit. Its queue stays
    /// open, so a window that still shows the last frame of the session before goes on
    /// waiting, for the session that follows or until the renderer's bound, instead of
    /// showing nothing.
    fn fail(&self, handle: &dekto_gpui::Handle) {
        self.failed.store(true, Ordering::Release);
        handle.set_quit_requests(false);
    }

    /// Tells the window that the app stopped, on the JS thread, unless it was told: behind
    /// every batch queued before, so the frame it covers is the last.
    fn announce(&self, handle: &dekto_gpui::Handle) {
        if self.announces
            && !self.announced.swap(true, Ordering::AcqRel)
            && !self.held(handle)
            && let Err(error) = handle.show_stopped()
        {
            self.reporter
                .report(Report::Warning(format!("stop notice discarded: {error}")));
        }
    }

    /// [`Outputs::announce`] on the main thread, which never waits for queue space. Only a
    /// running JS thread fills the queue, and it announces the stop when it takes the
    /// failure in, so a full queue leaves the notice to it. One that never returns to its
    /// loop never takes it in, and its window then shows no notice.
    pub(crate) fn announce_now(&self, handle: &dekto_gpui::Handle) {
        if !self.announces || self.announced.load(Ordering::Acquire) {
            return;
        }
        if self.held(handle) {
            self.announced.store(true, Ordering::Release);
            return;
        }
        match handle.try_show_stopped() {
            Ok(()) => self.announced.store(true, Ordering::Release),
            Err(dekto_gpui::NoticeRefused::Full) => {}
            Err(error @ dekto_gpui::NoticeRefused::Closed) => {
                self.announced.store(true, Ordering::Release);
                self.reporter
                    .report_main(Report::Warning(format!("stop notice discarded: {error}")));
            }
        }
    }

    /// Whether the notice is held instead of shown; it then shows when it is released.
    fn held(&self, handle: &dekto_gpui::Handle) -> bool {
        self.held.as_ref().is_some_and(|held| held.hold(handle))
    }

    /// The first milestones and timings of applied batches, for the main thread.
    pub(crate) fn applied(&self) -> impl Fn(u64) + 'static {
        let reporter = self.reporter.clone();
        let measurement = self.measurement.clone();
        let first = std::cell::Cell::new(true);
        move |revision| {
            if let Some(timings) = &measurement {
                timings.applied(revision);
            }
            if first.replace(false) {
                reporter.report_main(Report::Applied);
            }
        }
    }

    pub(crate) fn measurement(&self) -> Option<&Timings> {
        self.measurement.as_ref()
    }
}

/// Reports for one session until it is silenced. Nothing its JS thread reports is
/// observed before [`Report::Started`], or after [`Reporter::silence`] returns.
pub(crate) struct Reporter {
    session: SessionNumber,
    observer: Arc<dyn Observer>,
    /// Held only to read or change it, so the main thread never queues behind a busy
    /// JS thread for it.
    gate: Mutex<Gate>,
    opened: Condvar,
    /// Held across one observer call, taken while the gate that admits it is held, and
    /// across the start of the JS thread; never across a renderer call.
    delivering: Mutex<()>,
}

/// What becomes of a report from the JS thread.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Gate {
    Open,
    /// It waits for the main thread to resume or silence the session.
    Paused,
    /// It is dropped.
    Silenced,
}

impl Reporter {
    pub(crate) fn new(session: SessionNumber, observer: Arc<dyn Observer>) -> Self {
        Self {
            session,
            observer,
            gate: Mutex::new(Gate::Open),
            opened: Condvar::new(),
            delivering: Mutex::new(()),
        }
    }

    fn deliver(&self, report: Report) {
        self.observer.observe(Observation::Session {
            session: self.session,
            report,
        });
    }

    /// Starts the JS thread and reports that it did, before anything it reports.
    pub(crate) fn started<T, E>(&self, spawn: impl FnOnce() -> Result<T, E>) -> Result<T, E> {
        let _delivering = lock(&self.delivering);
        let started = spawn()?;
        self.deliver(Report::Started);
        Ok(started)
    }

    /// Reports from the JS thread.
    pub(crate) fn report(&self, report: Report) {
        self.admit(|| self.deliver(report));
    }

    /// Runs `deliver`, which calls the observer, on the JS thread as one report of the
    /// session: it waits while the session is paused and is dropped once it is silenced.
    fn admit(&self, deliver: impl FnOnce()) {
        let gate = lock(&self.gate);
        let gate = self
            .opened
            .wait_while(gate, |gate| *gate == Gate::Paused)
            .unwrap_or_else(PoisonError::into_inner);
        if *gate == Gate::Open {
            let _delivering = lock(&self.delivering);
            drop(gate);
            deliver();
        }
    }

    /// Reports from the main thread, which silences and so needs no gate, or from the
    /// thread that joins.
    pub(crate) fn report_main(&self, report: Report) {
        self.deliver(report);
    }

    /// Makes the JS thread's later reports wait, until [`Reporter::resume`] or
    /// [`Reporter::silence`]. Waits for one in progress.
    pub(crate) fn pause(&self) {
        self.set(Gate::Paused);
        drop(lock(&self.delivering));
    }

    /// Lets the reports of a paused session through.
    pub(crate) fn resume(&self) {
        self.set(Gate::Open);
    }

    /// Drops the JS thread's later reports. Waits for one in progress.
    pub(crate) fn silence(&self) {
        self.set(Gate::Silenced);
        drop(lock(&self.delivering));
    }

    fn set(&self, next: Gate) {
        let mut gate = lock(&self.gate);
        debug_assert!(*gate != Gate::Silenced, "a silenced session stays silent");
        *gate = next;
        drop(gate);
        self.opened.notify_all();
    }
}

/// A gate that outlives an observer's panic is still whole.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[derive(Default)]
pub(crate) struct Overflow {
    pub(crate) capacity: AtomicBool,
    pub(crate) state_budget: AtomicBool,
    state_full: AtomicBool,
}

impl Overflow {
    pub(crate) fn observe(&self, result: &Result<(), dekto_js::Error>) -> Option<&'static str> {
        let (latch, warning) = match result {
            Ok(()) => {
                self.capacity.store(false, Ordering::Relaxed);
                self.state_budget.store(false, Ordering::Relaxed);
                self.state_full.store(false, Ordering::Relaxed);
                return None;
            }
            Err(dekto_js::Error::QueueFull {
                reason: dekto_js::QueueFullReason::Capacity,
            }) => (
                &self.capacity,
                "JS ordered event capacity reached; dropping input",
            ),
            Err(dekto_js::Error::QueueFull {
                reason: dekto_js::QueueFullReason::StateBudget,
            }) => (
                &self.state_budget,
                "JS sealed state budget reached; dropping ordered input",
            ),
            Err(dekto_js::Error::StateFull { .. }) => (
                &self.state_full,
                "JS latest state backstop reached; dropping state",
            ),
            Err(_) => return None,
        };
        (!latch.swap(true, Ordering::Relaxed)).then_some(warning)
    }
}

pub(crate) fn forward_event(
    handle: &dekto_js::Handle,
    event: dekto_core::Event,
    overflow: &Overflow,
    mut report: impl FnMut(&str),
) {
    if let Some(warning) = overflow.observe(&handle.event(event)) {
        report(warning);
    }
}
