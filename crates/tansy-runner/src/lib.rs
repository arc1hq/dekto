//! Main-thread application lifecycle and bounded, engine-independent runner wiring.
mod args;
mod stack;
mod timings;
pub use args::{Arguments, Dimension, UsageError};
use std::{
    cell::RefCell,
    io::Read,
    rc::Rc,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Instant,
};
use tansy_js::{ConsoleLevel, Output, StopReason};

/// Maximum UTF-8 bundle size (32 MiB), checked again while reading growing files.
pub const MAX_BUNDLE_BYTES: u64 = 32 * 1024 * 1024;

/// Runner failures retain their underlying typed cause.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// Native image root could not be opened.
    #[error(transparent)]
    ImageRoot(#[from] tansy_assets::LoadError),
    /// Main-thread stack cannot support the renderer depth budget.
    #[error(transparent)]
    Stack(#[from] stack::StackError),
    /// Reading the bundle failed.
    #[error("could not read bundle: {0}")]
    Read(#[from] std::io::Error),
    /// Bundle exceeded the allocation budget.
    #[error("bundle exceeds 32 MiB")]
    Size,
    /// Bundle is not a UTF-8 classic script.
    #[error("bundle is not UTF-8: {0}")]
    Utf8(#[from] std::string::FromUtf8Error),
}

/// Reads bounded UTF-8 source without trusting file metadata alone.
///
/// # Errors
/// Returns read, size or UTF-8 errors before opening a window.
pub fn read_bundle(path: &std::path::Path) -> Result<String, Error> {
    let file = std::fs::File::open(path)?;
    if file.metadata()?.len() > MAX_BUNDLE_BYTES {
        return Err(Error::Size);
    }
    let mut bytes = Vec::new();
    file.take(MAX_BUNDLE_BYTES + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_BUNDLE_BYTES {
        return Err(Error::Size);
    }
    Ok(String::from_utf8(bytes)?)
}

/// Final session status, including asynchronous JavaScript failures.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// No runtime or renderer failure occurred.
    Success,
    /// At least one runtime or renderer failure occurred.
    Failed,
}

impl Outcome {
    /// Returns the conventional process status for this outcome.
    #[must_use]
    pub fn exit_code(self) -> i32 {
        i32::from(self == Self::Failed)
    }
}

enum Phase {
    Starting,
    Running(LiveSession),
    Failed(Option<LiveSession>),
    ShuttingDown,
    Finished(Outcome),
}

struct LiveSession {
    runtime: tansy_js::Handle,
    renderer: tansy_gpui::Handle,
}

struct Session {
    phase: Phase,
    failed: Arc<AtomicBool>,
    overflow: Overflow,
    stopping: Arc<AtomicBool>,
    measurement: Option<timings::Timings>,
    development: bool,
}

impl Session {
    fn new(measurement: Option<timings::Timings>, development: bool) -> Self {
        Self {
            phase: Phase::Starting,
            failed: Arc::default(),
            overflow: Overflow::default(),
            stopping: Arc::default(),
            measurement,
            development,
        }
    }

    fn start(&mut self, options: tansy_js::Options, renderer: tansy_gpui::Handle) {
        debug_assert!(matches!(self.phase, Phase::Starting));
        let output = self.output_handler(renderer.clone());
        self.start_with_output(options, renderer, output);
    }

    fn output_handler(&self, sink: tansy_gpui::Handle) -> impl Fn(Output) + Send + 'static {
        let failure = self.failed.clone();
        let measurement = self.measurement.clone();
        let stopping = self.stopping.clone();
        let development = self.development;
        move |output| {
            // Teardown interruptions must not turn a successful session into failure.
            if !stopping.load(Ordering::Acquire) {
                output_received(output, &sink, &failure, measurement.as_ref(), development);
            }
        }
    }

    fn start_with_output(
        &mut self,
        options: tansy_js::Options,
        renderer: tansy_gpui::Handle,
        output: impl Fn(Output) + Send + 'static,
    ) {
        debug_assert!(matches!(self.phase, Phase::Starting));
        match tansy_js::spawn(options, output) {
            Ok(runtime) => self.phase = Phase::Running(LiveSession { runtime, renderer }),
            Err(error) => {
                renderer.close_submissions();
                self.failed.store(true, Ordering::Release);
                self.phase = Phase::Failed(None);
                eprintln!("[fatal] {error}");
            }
        }
    }

    fn refresh_failure(&mut self) {
        // Worker failures are owned data in an atomic latch. Only the main thread
        // transitions resource ownership; every callback reconciles that latch.
        if self.failed.load(Ordering::Acquire) && matches!(self.phase, Phase::Running(_)) {
            let previous = std::mem::replace(&mut self.phase, Phase::ShuttingDown);
            let Phase::Running(live) = previous else {
                unreachable!("running state was checked without intervening callbacks")
            };
            self.phase = Phase::Failed(Some(live));
        }
    }

    fn event(&mut self, event: tansy_core::Event) {
        self.refresh_failure();
        if let Phase::Running(live) = &self.phase {
            forward_event(&live.runtime, event, &self.overflow, |warning| {
                eprintln!("[warn] {warning}");
            });
        }
    }

    fn retired(&mut self, nodes: &[tansy_core::NodeId]) {
        self.refresh_failure();
        if let Phase::Running(live) = &self.phase {
            // Retirement touches only the transport log, never the engine.
            let _ = live.runtime.retire(nodes);
        }
    }

    /// Forwards one native alert completion to the reliable JS completion slot.
    /// A stopped or failed runtime has discarded its resolvers, so there is nothing to
    /// settle and the completion is dropped.
    fn alert_result(
        &mut self,
        id: tansy_core::AlertRequestId,
        result: Result<tansy_core::AlertResult, tansy_core::AlertServiceError>,
    ) {
        self.refresh_failure();
        if let Phase::Running(live) = &self.phase {
            match live.runtime.alert_result(id, result) {
                Ok(()) | Err(tansy_js::Error::Stopped) => {}
                Err(error) => eprintln!("[warn] alert completion: {error}"),
            }
        }
    }

    /// Forwards one environment sample to a running engine and returns `Some` only for a
    /// sample captured before the engine starts, which the caller retains. Once JS has
    /// stopped, samples are dropped without a warning: the stop is the reported failure.
    /// Between the engine closing its environment slot and its `Stopped` output setting
    /// the failure latch, the engine refuses with `Stopped`, which is dropped the same way.
    fn environment(
        &mut self,
        snapshot: tansy_core::EnvironmentSnapshot,
        warn: impl FnOnce(&tansy_js::Error),
    ) -> Option<tansy_core::EnvironmentSnapshot> {
        self.refresh_failure();
        match &self.phase {
            Phase::Starting => Some(snapshot),
            Phase::Running(live) => {
                match live.runtime.environment(snapshot) {
                    Ok(()) | Err(tansy_js::Error::Stopped) => {}
                    Err(error) => warn(&error),
                }
                None
            }
            Phase::Failed(_) | Phase::ShuttingDown | Phase::Finished(_) => None,
        }
    }

    fn apply_error(&mut self, error: tansy_core::ApplyError) {
        self.failed.store(true, Ordering::Release);
        eprintln!("[fatal] {error}");
        self.refresh_failure();
        if let Phase::Failed(Some(live)) = &self.phase {
            // Stopped means JS already failed; the retained native frame stays frozen.
            if let Err(failure) = live.runtime.apply_error(error) {
                eprintln!("[warn] fatal delivery: {failure}");
            }
        }
    }

    fn finish(&mut self, result: Result<(), tansy_gpui::RunError>) -> Outcome {
        if let Phase::Finished(outcome) = self.phase {
            return outcome;
        }
        if let Err(error) = result {
            eprintln!("[fatal] {error}");
            self.failed.store(true, Ordering::Release);
        }
        if let Some(timings) = &self.measurement {
            timings.mark("shutdown requested");
        }
        self.stopping.store(true, Ordering::Release);
        let previous = std::mem::replace(&mut self.phase, Phase::ShuttingDown);
        if let Phase::Running(LiveSession { runtime, renderer })
        | Phase::Failed(Some(LiveSession { runtime, renderer })) = previous
        {
            // Release backpressure before interrupting and joining the engine.
            renderer.close_submissions();
            runtime.shutdown();
            if let Err(error) = runtime.join() {
                self.failed.store(true, Ordering::Release);
                eprintln!("[fatal] shutdown: {error}");
            }
        }
        let outcome = if self.failed.load(Ordering::Acquire) {
            Outcome::Failed
        } else {
            Outcome::Success
        };
        self.phase = Phase::Finished(outcome);
        if let Some(timings) = &self.measurement {
            timings.mark("JS joined");
            timings.report();
        }
        outcome
    }
}

#[derive(Default)]
struct Overflow {
    capacity: AtomicBool,
    state_budget: AtomicBool,
    state_full: AtomicBool,
}

impl Overflow {
    fn observe(&self, result: &Result<(), tansy_js::Error>) -> Option<&'static str> {
        let (latch, warning) = match result {
            Ok(()) => {
                self.capacity.store(false, Ordering::Relaxed);
                self.state_budget.store(false, Ordering::Relaxed);
                self.state_full.store(false, Ordering::Relaxed);
                return None;
            }
            Err(tansy_js::Error::QueueFull {
                reason: tansy_js::QueueFullReason::Capacity,
            }) => (
                &self.capacity,
                "JS ordered event capacity reached; dropping input",
            ),
            Err(tansy_js::Error::QueueFull {
                reason: tansy_js::QueueFullReason::StateBudget,
            }) => (
                &self.state_budget,
                "JS sealed state budget reached; dropping ordered input",
            ),
            Err(tansy_js::Error::StateFull { .. }) => (
                &self.state_full,
                "JS latest state backstop reached; dropping state",
            ),
            Err(_) => return None,
        };
        (!latch.swap(true, Ordering::Relaxed)).then_some(warning)
    }
}

fn forward_event(
    handle: &tansy_js::Handle,
    event: tansy_core::Event,
    overflow: &Overflow,
    mut report: impl FnMut(&str),
) {
    if let Some(warning) = overflow.observe(&handle.event(event)) {
        report(warning);
    }
}

/// Formats a nonfatal rendering diagnostic as a warning line. The renderer has
/// already recovered, so this neither latches failure nor stops the session.
fn render_diagnostic(diagnostic: tansy_gpui::RenderDiagnostic, mut report: impl FnMut(&str)) {
    report(&format!("[warn] render: {diagnostic}"));
}

fn bundle_image_roots(
    bundle: &std::path::Path,
) -> Result<Arc<tansy_assets::Roots>, tansy_assets::LoadError> {
    let directory = bundle
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or_else(|| std::path::Path::new("."))
        .join("assets");
    let assets = match tansy_assets::AssetRoot::new(directory) {
        Ok(root) => Some(root),
        Err(tansy_assets::LoadError::Io(error)) if error.kind() == std::io::ErrorKind::NotFound => {
            None
        }
        Err(error) => return Err(error),
    };
    Ok(Arc::new(tansy_assets::Roots {
        assets,
        files: None,
    }))
}

/// The app's name for the default menu bar: the `<Name>` of an executable inside
/// `<Name>.app/Contents/MacOS/`, which is what Tansy's packager also writes as the
/// bundle's `CFBundleName`; otherwise the window title; otherwise `"Tansy"`.
fn app_name(executable: Option<&std::path::Path>, title: &str) -> String {
    if let Some(name) = executable.and_then(bundle_name) {
        return name.to_owned();
    }
    if title.trim().is_empty() {
        "Tansy".to_owned()
    } else {
        title.to_owned()
    }
}

/// `<Name>` when `executable` is `…/<Name>.app/Contents/MacOS/<file>`.
fn bundle_name(executable: &std::path::Path) -> Option<&str> {
    executable.file_name()?;
    let macos = executable.parent()?;
    let contents = macos.parent()?;
    if macos.file_name()? != "MacOS" || contents.file_name()? != "Contents" {
        return None;
    }
    let name = contents
        .parent()?
        .file_name()?
        .to_str()?
        .strip_suffix(".app")?;
    (!name.trim().is_empty()).then_some(name)
}

/// Runs a desktop session, preserving the last published frame after failure.
/// On macOS `AppKit` terminates without returning; the runner finishes synchronously
/// in the quit callback and exits with the joined session's status.
///
/// # Errors
/// Returns bundle or stack validation errors. Native and JS failures produce
/// `Outcome::Failed`. `started` selects the timing reference when enabled;
/// absent timestamps are acquired only on the enabled path.
pub fn run(mut arguments: Arguments, started: Option<Instant>) -> Result<Outcome, Error> {
    let source = read_bundle(&arguments.bundle)?;
    let limits = arguments.limits();
    arguments.window.image_roots = Some(bundle_image_roots(&arguments.bundle)?);
    arguments.window.app_name = app_name(
        std::env::current_exe().ok().as_deref(),
        &arguments.window.title,
    );
    stack::check()?;
    let session = Rc::new(RefCell::new(Session::new(
        arguments
            .timings
            .then(|| timings::Timings::new(started.unwrap_or_else(Instant::now))),
        arguments.development,
    )));
    let events = session.clone();
    let errors = session.clone();
    let retired = session.clone();
    let ready = session.clone();
    let alerts = session.clone();
    let shutdown = session.clone();
    let applied = session
        .borrow()
        .measurement
        .clone()
        .map(|timings| Box::new(move |revision| timings.applied(revision)) as Box<dyn Fn(u64)>);
    let startup = session
        .borrow()
        .measurement
        .clone()
        .map(|timings| Box::new(move |name| timings.mark(name)) as Box<dyn Fn(&'static str)>);
    // Retain samples captured before the engine is attached.
    let latest_environment = Rc::new(RefCell::new(None));
    let environment_updates = latest_environment.clone();
    let environment_session = session.clone();
    let result = tansy_gpui::run_with_environment(
        arguments.window,
        tansy_gpui::Callbacks {
            event: Box::new(move |event| events.borrow_mut().event(event)),
            retired: Box::new(move |nodes| retired.borrow_mut().retired(nodes)),
            error: Box::new(move |error| errors.borrow_mut().apply_error(error)),
            // Never touches the session: a diagnostic is not a failure.
            diagnostic: Box::new(|diagnostic| {
                render_diagnostic(diagnostic, |line| eprintln!("{line}"));
            }),
            alert: Box::new(move |id, result| alerts.borrow_mut().alert_result(id, result)),
        },
        move |root, renderer, environment| {
            latest_environment
                .borrow_mut()
                .get_or_insert_with(|| environment.clone());
            let mut session = ready.borrow_mut();
            if let Some(timings) = &session.measurement {
                timings.mark("window ready");
            }
            session.start(
                tansy_js::Options {
                    source,
                    name: arguments.bundle.to_string_lossy().into_owned(),
                    startup: tansy_core::Startup {
                        version: tansy_core::PROTOCOL_VERSION,
                        roots: vec![root],
                        environment,
                    },
                    limits,
                },
                renderer,
            );
            let retained = latest_environment.borrow_mut().take();
            if let Some(snapshot) = retained {
                // `start` left the phase Running or Failed, so nothing is retained again.
                let _ = session.environment(snapshot, environment_discarded);
            }
        },
        tansy_gpui::RunHooks {
            environment_error: Some(Box::new(|error| eprintln!("[warn] environment: {error}"))),
            environment: Some(Box::new(move |snapshot| {
                let retained = environment_session
                    .borrow_mut()
                    .environment(snapshot, environment_discarded);
                if let Some(snapshot) = retained {
                    *environment_updates.borrow_mut() = Some(snapshot);
                }
            })),
            startup,
            applied,
            shutdown: Some(Box::new(move |result| {
                let outcome = shutdown.borrow_mut().finish(result);
                // AppKit's terminate: does not return to main. Run teardown before
                // GPUI starts its timed future wait (app.rs:1285-1287).
                #[cfg(target_os = "macos")]
                std::process::exit(outcome.exit_code());
                #[cfg(not(target_os = "macos"))]
                let _ = outcome;
            })),
        },
    );
    Ok(session.borrow_mut().finish(result))
}

fn environment_discarded(error: &tansy_js::Error) {
    eprintln!("[warn] environment discarded: {error}");
}

fn output_received(
    output: Output,
    handle: &tansy_gpui::Handle,
    failure: &Arc<AtomicBool>,
    sink_measurement: Option<&timings::Timings>,
    development: bool,
) {
    match output {
        Output::Batch(batch) => {
            if !failure.load(Ordering::Acquire) {
                if let Some(timings) = &sink_measurement {
                    timings.submitted();
                }
                // Closure means shutdown has closed transport and preserved the last frame.
                if let Err(error) = handle.submit_blocking(batch) {
                    eprintln!("[warn] commit discarded: {error}");
                }
            }
        }
        Output::Console { level, text } => match level {
            ConsoleLevel::Warn | ConsoleLevel::Error => {
                eprintln!("[{}] {text}", console_level(level));
            }
            _ => println!("[{}] {text}", console_level(level)),
        },
        Output::Exception { message, stack, .. } => {
            failure.store(true, Ordering::Release);
            eprintln!("[exception] {message}\n{stack}");
        }
        Output::Stopped(reason) if reason != StopReason::Shutdown => {
            failure.store(true, Ordering::Release);
            eprintln!("[fatal] JS stopped: {}", stop_reason(&reason, development));
        }
        Output::Ready => {
            if let Some(timings) = &sink_measurement {
                timings.mark("bundle evaluated");
            }
        }
        Output::AlertRequest(request) => {
            // A failed session shows a frozen frame and its runtime discards resolvers.
            if !failure.load(Ordering::Acquire) {
                // Same queue as commits: the sheet opens only after earlier commits apply.
                // Closure means teardown, whose runtime shutdown discards the resolver.
                if let Err(error) = handle.alert_blocking(request) {
                    eprintln!("[warn] alert discarded: {error}");
                }
            }
        }
        Output::ClipboardRequest { command, reply } => {
            handle.clipboard(command, failure.clone(), move |result| {
                let _ = reply.complete(result);
            });
        }
        Output::LinkRequest { command, reply } => {
            handle.linking(command, failure.clone(), move |result| {
                let _ = reply.complete(result);
            });
        }
        Output::Acknowledged(_) | Output::Stopped(_) => {}
    }
}

#[cfg(test)]
mod tests;

fn console_level(level: ConsoleLevel) -> &'static str {
    match level {
        ConsoleLevel::Log => "log",
        ConsoleLevel::Info => "info",
        ConsoleLevel::Warn => "warn",
        ConsoleLevel::Error => "error",
        ConsoleLevel::Debug => "debug",
    }
}

fn stop_reason(reason: &StopReason, development: bool) -> &'static str {
    match reason {
        StopReason::Shutdown => "shutdown",
        StopReason::Decode => "invalid batch",
        StopReason::Version => "protocol version mismatch",
        StopReason::Apply => "batch rejected",
        StopReason::Engine => "engine failure",
        StopReason::OutOfMemory { .. } if !development => {
            "JS heap exhausted (out of memory); for development bundles, retry with --development (256 MiB heap)"
        }
        StopReason::OutOfMemory { .. } => "JS heap exhausted (out of memory)",
    }
}

// Test fixtures do not open a native window. Production captures through GPUI.
#[cfg(test)]
fn initial_environment(
    root: tansy_core::NodeId,
    width: f64,
    height: f64,
) -> tansy_core::EnvironmentSnapshot {
    tansy_core::EnvironmentSnapshot {
        root,
        revision: 0,
        color_scheme: None,
        titlebar: tansy_core::Titlebar::default(),
        locale: std::sync::Arc::new(tansy_core::Locale::en_us()),
        window: tansy_core::WindowDimensions {
            width,
            height,
            scale: 1.0,
            font_scale: 1.0,
        },
    }
}
