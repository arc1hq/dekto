//! What a session owns, apart from what its window and its process own, and how one
//! session replaces another in the same window.
//!
//! A session is one JS runtime's native half: a `Tree` and the [`Surface`] that draws
//! it, the bounded command channel its [`Handle`] feeds, its alert controller and its
//! callbacks. The window, the launch options, the exit, the quit driver and the run result
//! belong to the [`Process`], which starts a session in the window and may replace it there
//! ([`Process::replace`]). The last frame of a replaced session stays on screen until the
//! first commit of the next ([`Held`]). The inventory of both sides is in
//! `docs/gpui/components/window.md`.

use crate::{
    Callbacks, Command, Handle, Options, RunError,
    application::{
        CommandFailure, DiagnosticCallback, EventCallback, Exit, Surface, close_on_window_exit,
        correct_traffic_lights, environment, install_shutdown, observe_result, receive_quit,
        window_options,
    },
    prompt::EndSheet,
    quit_driver::QuitDriver,
    retained::LastFrame,
};
use dekto_core::{
    ApplyError, Batch, EnvironmentError, EnvironmentSnapshot, HostApiError, HostApiRateLimiter,
    NodeId, Tree,
};
use gpui::{App, AppContext, AsyncApp, Bounds, Context, FutureExt, Window, WindowHandle, px, size};
use std::{
    cell::RefCell,
    rc::Rc,
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    task::Poll,
    time::Duration,
};

/// Commands one session can queue before its submitters wait.
pub(crate) const QUEUED_COMMANDS: usize = 64;

/// How long a replaced session's last frame waits for the next session's first commit.
pub(crate) const HOLD: Duration = Duration::from_secs(2);

/// The run's result: `Err` while a failure decides the exit status.
pub(crate) type RunResult = Rc<RefCell<Result<(), RunError>>>;

/// The callbacks and native authority one session brings. All of them run on the main
/// thread, and none runs again once another session has replaced this one.
pub struct Session {
    /// Input, retirement, failure, diagnostic and alert callbacks. `error` reports this
    /// session's fatal apply error; only the first session's also becomes the run's
    /// result, and only until another session replaces it.
    pub callbacks: Callbacks,
    /// Native image authority; absent roots deny bundle and file sources but allow data
    /// URIs.
    pub image_roots: Option<Arc<dekto_assets::Roots>>,
    /// The session's file handles: the table its drops and its open and save panels
    /// admit to and its image workers resolve `{ dropped: handle }` through. Its windows
    /// share it, and whoever made it keeps a clone to resolve handles off the main
    /// thread. When the session ends, native empties the table in place, so a clone
    /// resolves no handle from then on. Each session must bring a table of its own:
    /// one shared with an earlier session would carry that session's handles and be
    /// emptied when that session ends.
    pub files: dekto_core::files::SharedGrants,
    /// The app's fonts, registered when the session is installed, before `ready`, so
    /// every window of the session, those it opens later included, draws its declared
    /// families in them from its first frame (FONTS-1).
    pub fonts: Fonts,
    /// Receives changed native snapshots outside rendering; must return immediately. The
    /// first snapshot goes to `ready` instead.
    pub environment: Option<Box<dyn Fn(EnvironmentSnapshot)>>,
    /// Reports invalid native sample episodes and revision exhaustion without stopping.
    pub environment_error: Option<Box<dyn Fn(EnvironmentError)>>,
    /// Called after a successful commit, outside tree borrows, with its revision.
    pub applied: Option<Box<dyn Fn(u64)>>,
    /// Called once, when this session is the window's, with its root, its handle and the
    /// window's environment at that moment (revision zero). By then the session it
    /// replaced accepts nothing and calls nothing back; its last frame stays on screen
    /// until this session's first commit, at most two seconds.
    pub ready: Ready,
}

/// Receives a session's root, handle and first environment snapshot.
pub type Ready = Box<dyn FnOnce(NodeId, Handle, EnvironmentSnapshot)>;

/// A session's app fonts, as it brings them (FONTS-1). The default declares no family.
#[derive(Default)]
pub struct Fonts {
    /// The faces read and checked for the session, off the main thread. When the session
    /// is installed, on the main thread, each face new to the process is registered with
    /// the text system and copied once into memory the process keeps (GPUI never
    /// unregisters a face), a face the process registered before is reused, and the set
    /// is dropped, so no face's bytes are held twice.
    pub set: dekto_assets::fonts::FontSet,
    /// Called once, on the main thread, when the session is installed: after its faces
    /// are registered and before `ready`, with each face its text does not use, in the
    /// set's order. A family left with no face draws in the system font; it stays
    /// declared. A session refused before it is installed registers nothing and is not
    /// called.
    pub registered: Option<Box<dyn FnOnce(Vec<UnusedFace>)>>,
}

impl Fonts {
    /// Registers the set's faces with this app's text system, drops the set, and reports
    /// the faces not used. Returns the families as the session's windows draw them.
    fn install(self, cx: &mut App) -> crate::fonts::SessionFonts {
        let Self { set, registered } = self;
        let registration = crate::fonts::register(cx, &set);
        // Registration copied each new face into memory the process keeps.
        drop(set);
        if let Some(registered) = registered {
            registered(registration.warnings.into_iter().map(UnusedFace).collect());
        }
        registration.fonts
    }
}

/// A face of a session's fonts that its text does not use, because the text system
/// refused it or does not resolve its name to it, or because the fonts the process
/// registered reached their limit. It reads `<Family>/<file>: <reason>`, with every byte
/// of the file name outside printable ASCII escaped.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error(transparent)]
pub struct UnusedFace(crate::fonts::FaceWarning);

impl Session {
    /// Splits into what its surface is built with and what the process wires up.
    pub(crate) fn split(self) -> (View, Link) {
        (
            View {
                event: Rc::from(self.callbacks.event),
                retired: self.callbacks.retired,
                diagnostic: Rc::from(self.callbacks.diagnostic),
                image_roots: self.image_roots,
                files: self.files,
                fonts: crate::fonts::SessionFonts::default(),
            },
            Link {
                fonts: self.fonts,
                error: self.callbacks.error,
                alert: Rc::from(self.callbacks.alert),
                quit: self.callbacks.quit,
                environment: self.environment,
                environment_error: self.environment_error,
                applied: self.applied,
                ready: self.ready,
            },
        )
    }
}

/// The part of a [`Session`] its [`Surface`] owns.
pub(crate) struct View {
    event: EventCallback,
    retired: crate::Retired,
    diagnostic: DiagnosticCallback,
    image_roots: Option<Arc<dekto_assets::Roots>>,
    files: dekto_core::files::SharedGrants,
    /// Empty until the session is installed ([`Fonts::install`]).
    fonts: crate::fonts::SessionFonts,
}

/// The part of a [`Session`] wired up once its surface exists, apart from its fonts,
/// which are registered before it is.
pub(crate) struct Link {
    fonts: Fonts,
    error: CommandFailure,
    alert: crate::prompt::Completion,
    quit: crate::QuitQuestions,
    environment: Option<Box<dyn Fn(EnvironmentSnapshot)>>,
    environment_error: Option<Box<dyn Fn(EnvironmentError)>>,
    applied: Option<Box<dyn Fn(u64)>>,
    ready: Ready,
}

/// One session's tree, root and channels, before anything is wired to them.
pub(crate) struct Transport {
    pub(crate) root: NodeId,
    pub(crate) tree: Tree,
    pub(crate) receiver: async_channel::Receiver<Command>,
    /// Shared with the clipboard controller: one budget per session.
    pub(crate) limiter: Arc<Mutex<HostApiRateLimiter>>,
    pub(crate) ends: Ends,
}

/// The ends of a session's channels the process hands out or listens on.
pub(crate) struct Ends {
    handle: Handle,
    quit: async_channel::Receiver<()>,
    appearance: crate::appearance::Receiver,
    quits: crate::quit_lane::NativeEnd,
    notices: crate::dev_notice::Receiver,
}

impl Transport {
    /// A tree with its native root registered, an empty command channel and fresh host
    /// API budgets under `policy`.
    ///
    /// # Errors
    /// Returns root identity or registration failures.
    pub(crate) fn new(policy: &dekto_core::HostApiPolicy) -> Result<Self, RunError> {
        let root = NodeId::new(0)?;
        let mut tree = Tree::default();
        tree.add_root(root)?;
        let (commands, receiver) = async_channel::bounded(QUEUED_COMMANDS);
        let (quit, quit_receiver) = async_channel::bounded(1);
        let (appearance, appearance_receiver) = crate::appearance::lane();
        let (quits, quit_answers) = crate::quit_lane::lane();
        let (notices, notice_receiver) = crate::dev_notice::lane();
        let linking = crate::linking::Admission::shared(root, policy.clone());
        let limiter = crate::linking::Admission::shared_limiter(&linking);
        let mut handle = Handle::new(commands, quit, linking);
        handle.appearance = appearance;
        handle.quits = quits;
        handle.notices = notices;
        Ok(Self {
            root,
            tree,
            receiver,
            limiter,
            ends: Ends {
                handle,
                quit: quit_receiver,
                appearance: appearance_receiver,
                quits: quit_answers,
                notices: notice_receiver,
            },
        })
    }
}

/// The platform readers and effects a session's native half uses; tests substitute
/// deterministic ones.
pub(crate) struct Platform {
    pub(crate) motion: fn() -> crate::motion::Preference,
    pub(crate) scroller: fn() -> crate::scroller::Preference,
    pub(crate) locale: fn() -> environment::NativeLocale,
    pub(crate) presenter: crate::prompt::Presenter,
    pub(crate) panel: Rc<dyn crate::file_dialog::Panel>,
}

impl Platform {
    pub(crate) fn native() -> Self {
        Self {
            motion: crate::motion::Preference::platform,
            scroller: crate::scroller::Preference::platform,
            locale: environment::NativeLocale::live,
            presenter: crate::prompt::native(),
            panel: crate::file_dialog::native(),
        }
    }
}

/// What launch decided for the window, which its sessions start from.
pub(crate) struct Launch {
    pub(crate) title: String,
    pub(crate) titlebar: crate::Titlebar,
    background: Option<dekto_core::Color>,
    policy: dekto_core::HostApiPolicy,
    platform: Platform,
}

impl Launch {
    pub(crate) fn new(options: Options, platform: Platform) -> Self {
        Self {
            title: options.title,
            titlebar: options.titlebar,
            background: options.background,
            policy: options.host_api_policy,
            platform,
        }
    }

    /// The clipboard controller of a session whose host requests `limiter` admits.
    pub(crate) fn clipboard(
        &self,
        limiter: Arc<Mutex<HostApiRateLimiter>>,
    ) -> crate::clipboard::Controller {
        crate::clipboard::Controller::new(self.policy.clone(), limiter)
    }

    /// The surface drawing `tree` from `root`, which becomes the window's event target.
    pub(crate) fn surface(
        &self,
        root: NodeId,
        tree: Tree,
        clipboard: crate::clipboard::Controller,
        view: View,
        window: &mut Window,
        cx: &mut Context<Surface>,
    ) -> Surface {
        let mut surface = Surface::new(tree, root, self.background, view.event, window, cx);
        surface
            .core
            .update(cx, |core, _| core.clipboard = clipboard);
        surface.launch_title.clone_from(&self.title);
        surface.titlebar_wash.opened_with(self.titlebar);
        surface.follow_motion((self.platform.motion)(), cx);
        surface.follow_scroller_style((self.platform.scroller)(), cx);
        surface.core.update(cx, |core, _| {
            core.retired = view.retired;
            core.diagnostic = view.diagnostic;
            core.image_roots = view.image_roots;
            core.dropped_files = view.files;
            core.fonts = view.fonts;
            core.windows.readers = Some(crate::windows::Readers {
                motion: self.platform.motion,
                scroller: self.platform.scroller,
            });
        });
        surface
    }
}

/// The running session's command channel as the window's and the process's own paths
/// (window close, quit, shutdown) see it, and whether the window's end has begun. A
/// closed channel says only that its session takes no more work;
/// [`Submissions::gone`] says the window is going.
#[derive(Clone)]
pub(crate) struct Submissions(Rc<SubmissionsState>);

struct SubmissionsState {
    /// Shared with every session's handles.
    gone: Arc<AtomicBool>,
    receiver: RefCell<async_channel::Receiver<Command>>,
    /// Told once when the window's end begins.
    ending: RefCell<Option<Box<dyn FnOnce()>>>,
}

impl Submissions {
    /// The running session receives on `receiver`.
    pub(crate) fn of(receiver: async_channel::Receiver<Command>) -> Self {
        Self(Rc::new(SubmissionsState {
            gone: Arc::default(),
            receiver: RefCell::new(receiver),
            ending: RefCell::default(),
        }))
    }

    /// The running session's receiver.
    pub(crate) fn receiver(&self) -> async_channel::Receiver<Command> {
        self.0.receiver.borrow().clone()
    }

    /// Makes `receiver` the running session's and returns the one it replaces.
    fn replace(
        &self,
        receiver: async_channel::Receiver<Command>,
    ) -> async_channel::Receiver<Command> {
        self.0.receiver.replace(receiver)
    }

    /// The window closed or the app is quitting: closes the running session's channel,
    /// which wakes its blocked submitters without waiting for them.
    pub(crate) fn end(&self) {
        self.0.gone.store(true, Ordering::Release);
        self.0.receiver.borrow().close();
        let ending = self.0.ending.borrow_mut().take();
        if let Some(ending) = ending {
            ending();
        }
    }

    /// Whether the window closed or the app is quitting.
    pub(crate) fn gone(&self) -> bool {
        self.0.gone.load(Ordering::Acquire)
    }

    /// Why a host request that a session queued on `receiver` is refused, if it is.
    pub(crate) fn refusal(
        &self,
        receiver: &async_channel::Receiver<Command>,
    ) -> Option<HostApiError> {
        if self.gone() {
            Some(HostApiError::WindowClosed)
        } else if receiver.is_closed() {
            Some(HostApiError::Stopped)
        } else {
            None
        }
    }
}

/// The window's and the process's own state, alive until the app quits. Its running
/// session's tasks live in `live`, not detached.
pub(crate) struct Process {
    /// Its root is a [`LastFrame`] while a session is [`Held`].
    pub(crate) window: WindowHandle<Surface>,
    pub(crate) launch: Rc<Launch>,
    pub(crate) exit: Exit,
    pub(crate) quits: QuitDriver,
    pub(crate) submissions: Submissions,
    pub(crate) result: RunResult,
    pub(crate) live: RefCell<Option<Live>>,
}

/// Keeps the process's state alive in the app.
pub(crate) struct Running {
    pub(crate) _process: Rc<Process>,
}

impl gpui::Global for Running {}

/// What the process holds of the running session.
pub(crate) struct Live {
    alerts: crate::prompt::Controller,
    /// Dropping the tasks cancels them.
    _commands: gpui::Task<()>,
    _quit: gpui::Task<()>,
    _appearance: gpui::Task<()>,
    _notices: gpui::Task<()>,
}

impl Process {
    /// Starts the first session on the window's surface: its fonts, environment
    /// tracking, the window's exit, then [`Process::attach`]. Its fatal apply error
    /// becomes the run's result.
    ///
    /// # Errors
    /// Returns an invalid initial environment sample or a window that is already gone;
    /// nothing is wired up then, though the session's fonts may be registered.
    pub(crate) fn start(
        &self,
        root: NodeId,
        ends: Ends,
        mut link: Link,
        cx: &mut App,
    ) -> Result<(), RunError> {
        let fonts = std::mem::take(&mut link.fonts).install(cx);
        self.window
            .update(cx, |surface, _, cx| {
                surface.core.update(cx, |core, _| core.fonts = fonts);
            })
            .map_err(|_| RunError::WindowClosed)?;
        let initial = environment::install(
            self.window,
            cx,
            self.launch.titlebar,
            (self.launch.platform.locale)(),
            link.environment.take(),
            link.environment_error.take(),
        )?;
        *self.result.borrow_mut() = Ok(());
        close_on_window_exit(
            cx,
            self.window.window_id(),
            self.submissions.clone(),
            self.exit.clone(),
        );
        let failure_result = self.result.clone();
        let error = link.error;
        link.error = Box::new(move |failure| {
            if failure_result.borrow().is_ok() {
                *failure_result.borrow_mut() = Err(RunError::Apply(failure.clone()));
            }
            error(failure);
        });
        let start = Start {
            initial,
            sheets: Vec::new(),
            held: None,
        };
        self.attach(root, ends, link, start, cx);
        Ok(())
    }

    /// Wires a session to its alert controller, the quit driver, its command channel and
    /// its quit channel, then calls it ready.
    fn attach(&self, root: NodeId, ends: Ends, link: Link, start: Start, cx: &mut App) {
        let Start {
            initial,
            sheets,
            held,
        } = start;
        let alerts = crate::prompt::Controller::install_with(
            cx,
            self.window,
            root,
            self.launch.platform.presenter.clone(),
            self.launch.platform.panel.clone(),
            link.alert,
        );
        // AppKit has the close button while a sheet is up. The task that ends these runs
        // before the command task, spawned below, shows the session, whose first frame
        // applies the button again.
        alerts.end_inherited(sheets, cx);
        self.exit.attach(alerts.clone());
        self.quits.start_session(
            self.window.into(),
            alerts.clone(),
            link.quit,
            ends.quits,
            cx,
        );
        let commands = Commands {
            window: self.window,
            receiver: self.submissions.receiver(),
            submissions: self.submissions.clone(),
            alerts: alerts.clone(),
            quits: self.quits.clone(),
            error: link.error,
            applied: link.applied,
        };
        let commands = cx.spawn(async move |cx| {
            if let Some(held) = held {
                held.until_shown(&commands, cx).await;
            }
            commands.run(cx).await;
        });
        let quit = receive_quit(cx, ends.quit, self.submissions.clone(), self.exit.clone());
        let window = self.window;
        let requests = ends.appearance;
        let appearance = cx.spawn(async move |cx| requests.run(window, cx).await);
        let notices = ends.notices;
        let notices = cx.spawn(async move |cx| notices.run(window, cx).await);
        let previous = self.live.replace(Some(Live {
            alerts,
            _commands: commands,
            _quit: quit,
            _appearance: appearance,
            _notices: notices,
        }));
        debug_assert!(previous.is_none(), "a replaced session is stopped first");
        let mut handle = ends.handle;
        handle.window_gone = self.submissions.0.gone.clone();
        (link.ready)(root, handle, initial);
    }

    /// Replaces the running session with `session` in the same window, in one
    /// main-thread update that waits for nothing: the window's environment is sampled
    /// first as the system's look gives it, so `session` starts following the system, and
    /// a refusal leaves the running session untouched; then the running session stops for
    /// good, `session`'s fonts are registered ([`Fonts`]) and `session` is ready. The window
    /// keeps showing the last frame of the session it last showed, in the look that session
    /// forced, until `session` has its first commit or any other reason to show
    /// ([`Held::until_shown`]), and the two change together. The windows the stopped session
    /// opened beside its main window close before `session` is ready, without asking it
    /// and without quitting (mw-6b); a refusal leaves them open.
    ///
    /// Call it from a task of its own, outside every other update: then no deferred
    /// effect of the running session is pending that would call it back afterwards.
    ///
    /// # Errors
    /// Returns an invalid environment sample, or that the window is closed or closing.
    pub(crate) fn replace(&self, session: Session, cx: &mut App) -> Result<(), RunError> {
        if self.submissions.gone() {
            return Err(RunError::WindowClosed);
        }
        let Transport {
            root,
            tree,
            receiver,
            limiter,
            ends,
        } = Transport::new(&self.launch.policy)?;
        let locale = (self.launch.platform.locale)();
        let (mut view, mut link) = session.split();
        let callback = link.environment.take();
        let diagnostic = link.environment_error.take();
        let (first, mut stopped, beside) = cx
            .update_window(self.window.into(), |root_view, window, cx| {
                let first = crate::appearance::as_system(cx, |cx| {
                    environment::FirstSample::take(root, window, cx, self.launch.titlebar, locale)
                })?;
                let stopped = self.stop(receiver);
                let beside = match root_view.downcast::<Surface>() {
                    Ok(replaced) => {
                        let core = replaced.read(cx).core.clone();
                        let beside = core.update(cx, |core, _| core.windows.take_all());
                        hold_frame(replaced, window, cx);
                        beside
                    }
                    // The stopped session was still held, so it never showed a window: the
                    // frame it waited behind stays.
                    Err(root_view) => {
                        debug_assert!(root_view.downcast::<LastFrame>().is_ok());
                        Vec::new()
                    }
                };
                Ok::<_, EnvironmentError>((first, stopped, beside))
            })
            .map_err(|_| RunError::WindowClosed)?
            .map_err(RunError::Environment)?;
        // Outside the main window's update, as every window close runs (§3.4a).
        crate::windows::remove(beside, cx);
        // Past every refusal, so a refused session registers nothing; before `ready`, and
        // before the surface exists, which takes them from `view`.
        view.fonts = std::mem::take(&mut link.fonts).install(cx);
        // The run's result was the first session's to decide; its failure ended with it.
        *self.result.borrow_mut() = Ok(());
        stopped.refuse_queued();
        let start = Start {
            initial: first.snapshot().clone(),
            sheets: stopped.retired.sheets,
            held: Some(Held {
                launch: self.launch.clone(),
                root,
                tree,
                view,
                clipboard: self.launch.clipboard(limiter),
                environment: Rc::from(callback.unwrap_or_else(|| Box::new(|_| {}))),
                environment_error: Rc::from(diagnostic.unwrap_or_else(|| Box::new(|_| {}))),
                first,
                notice: ends.notices.newest.clone(),
                look: ends.appearance.newest.clone(),
            }),
        };
        self.attach(root, ends, link, start, cx);
        Ok(())
    }

    /// Stops the running session's transport and alerts without waiting for its
    /// threads, and makes `receiver` the running session's: blocked submitters wake,
    /// later submissions are refused, nothing queued is executed and no completion is
    /// delivered.
    fn stop(&self, receiver: async_channel::Receiver<Command>) -> Stopped {
        let queued = self.submissions.replace(receiver);
        queued.close();
        // Before its controller ends Dekto's alert, whose end means nothing then.
        self.quits.end_session();
        let live = self.live.take();
        Stopped {
            queued,
            retired: live.map_or_else(
                || crate::prompt::Retired {
                    sheets: Vec::new(),
                    dialog: None,
                },
                |live| live.alerts.retire(),
            ),
        }
    }
}

/// Where a session starts from, besides what it brings.
struct Start {
    initial: EnvironmentSnapshot,
    /// Native sheets the session it replaced left attached.
    sheets: Vec<EndSheet>,
    /// Until its first commit, unless the window already has its surface.
    held: Option<Held>,
}

/// One session's command channel and what its commands act on.
pub(crate) struct Commands {
    pub(crate) window: WindowHandle<Surface>,
    pub(crate) receiver: async_channel::Receiver<Command>,
    pub(crate) submissions: Submissions,
    pub(crate) alerts: crate::prompt::Controller,
    pub(crate) quits: QuitDriver,
    pub(crate) error: CommandFailure,
    pub(crate) applied: Option<Box<dyn Fn(u64)>>,
}

impl Commands {
    /// Applies commits and opens alerts in submission order, so an alert is presented only
    /// after every earlier commit applied, and a stop notice only after every earlier
    /// commit and alert. Alerts and notices never touch the tree. After the window
    /// goes, the remaining queue still drains so each queued alert resolves `window_closed`.
    pub(crate) async fn run(self, cx: &mut AsyncApp) {
        let mut executed = 0;
        while let Ok(command) = self.receiver.recv().await {
            let opened = self.execute(command, cx);
            executed += 1;
            // JS can refill the queue as fast as this drains it, and `recv` is then always
            // ready: input, a quit and a replacement must still get their turns. A commit
            // that opened a window yields at once, so one turn opens at most one commit's
            // windows (mw-6a).
            if opened || executed == QUEUED_COMMANDS {
                executed = 0;
                yield_to_main_thread().await;
            }
        }
        let _ = self
            .window
            .update(cx, |surface, _, _| surface.environment = None);
    }

    /// Executes `command` on the window's surface. Returns whether a commit opened a
    /// window.
    fn execute(&self, command: Command, cx: &mut AsyncApp) -> bool {
        match command {
            Command::Commit(batch) => {
                let result = self.window.update(cx, |surface, _, cx| {
                    (surface.apply_observed(batch, cx), cx.entity())
                });
                let opened = result
                    .as_ref()
                    .is_ok_and(|(_, main)| cx.update(|cx| crate::windows::settle(main, cx)));
                self.applied(result.ok().map(|(result, _)| result), cx);
                return opened;
            }
            Command::Alert(request) => cx.update(|cx| self.alerts.open(request, cx)),
            Command::Dialog(pending) => match self.submissions.refusal(&self.receiver) {
                Some(refusal) => (pending.complete)(Err(refusal)),
                None => cx.update(|cx| self.alerts.open_dialog(pending, cx)),
            },
            Command::Stopped => {
                cx.update(|cx| self.quits.stop_session(cx));
                let _ = self
                    .window
                    .update(cx, |surface, _, cx| surface.show_stopped(cx));
            }
            Command::Notification(pending) => self.notification(pending, cx),
            Command::Link(pending) => {
                let result = self.host_request(|| {
                    self.window
                        .update(cx, |surface, _, cx| {
                            surface.core.read(cx).execute_linking(&pending)
                        })
                        .unwrap_or(Err(HostApiError::WindowClosed))
                });
                (pending.complete)(result);
            }
            Command::Clipboard(pending) => {
                let result = self.host_request(|| {
                    self.window
                        .update(cx, |surface, _, cx| {
                            surface.core.update(cx, |core, cx| {
                                core.execute_clipboard(pending.command, &pending.stopped, cx)
                            })
                        })
                        .unwrap_or(Err(HostApiError::WindowClosed))
                });
                (pending.complete)(result);
            }
        }
        false
    }

    /// Runs a queued notification call unless it must be refused by now. It needs no
    /// surface, and the process's centre settles its reply, maybe later.
    fn notification(&self, pending: crate::notifications::Pending, cx: &mut AsyncApp) {
        match self.submissions.refusal(&self.receiver) {
            Some(refusal) => (pending.complete)(Err(refusal)),
            None => cx.update(|cx| crate::notifications::execute(pending, cx)),
        }
    }

    /// Runs a queued host request unless it must be refused by now.
    fn host_request<T>(
        &self,
        run: impl FnOnce() -> Result<T, HostApiError>,
    ) -> Result<T, HostApiError> {
        match self.submissions.refusal(&self.receiver) {
            Some(refusal) => Err(refusal),
            None => run(),
        }
    }

    /// Reports a commit's `result`, outside every entity lease; `None` says the window
    /// was removed, which wakes any backpressured JS sender. A session that failed is not
    /// asked before a quit any more.
    fn applied(&self, result: Option<Result<Option<u64>, ApplyError>>, cx: &mut AsyncApp) {
        if let Some(Err(_)) = &result {
            cx.update(|cx| self.quits.stop_session(cx));
        }
        match result {
            Some(result) => observe_result(result, &*self.error, self.applied.as_deref()),
            None => self.submissions.end(),
        }
    }
}

/// Lets the main thread do its other pending work before the calling task goes on.
async fn yield_to_main_thread() {
    let mut yielded = false;
    std::future::poll_fn(|context| {
        if yielded {
            return Poll::Ready(());
        }
        yielded = true;
        context.waker().wake_by_ref();
        Poll::Pending
    })
    .await;
}

/// Ends the session `surface` draws and leaves the frame it drew last, and nothing that
/// reacts to anything, as the window's root.
fn hold_frame(surface: gpui::Entity<Surface>, window: &mut Window, cx: &mut App) {
    surface.update(cx, Surface::end_session);
    // Commits applied since the last frame changed what its recording names, so it cannot
    // be drawn again; a frame of them can. An occluded window may not have drawn for long.
    window.draw(cx).clear(cx);
    surface.update(cx, |surface, cx| {
        surface.cancel_wakes();
        // The held frame is the page with its sheets. A stop notice is not part of it, so its
        // wash leaves a standard title bar too.
        let wash = surface.renderer.sheet_wash();
        surface
            .titlebar_wash
            .follow(wash, cx.weak_entity(), window, cx);
        surface.titlebar_wash.present(false, window);
    });
    let frame = LastFrame::of(surface, window, cx);
    window.replace_root(cx, |_, _| frame);
    // GPUI keeps the last frame's listeners and input handler until it draws again, which
    // an occluded window does not.
    window.draw(cx).clear(cx);
}

/// A running session whose surface does not exist yet, while the window shows the last
/// frame of a session before it: what the surface will be made of. At most one exists,
/// in its session's command task, and dropping that task drops it.
struct Held {
    launch: Rc<Launch>,
    root: NodeId,
    tree: Tree,
    view: View,
    clipboard: crate::clipboard::Controller,
    environment: Rc<dyn Fn(EnvironmentSnapshot)>,
    environment_error: Rc<dyn Fn(EnvironmentError)>,
    /// What the session was told the window's environment is.
    first: environment::FirstSample,
    /// What `dekto dev` shows over the session by the time it is shown.
    notice: crate::dev_notice::Newest,
    /// The look the session asks for by the time it is shown. The window has that of the
    /// frame it shows until then.
    look: crate::appearance::Newest,
}

impl Held {
    /// Shows the session with its first commit, or without one when it opens an alert or
    /// a file panel or says it stopped, when it takes no more work (its channel closed,
    /// the window's end began) or after [`HOLD`]. Host requests before that run at once;
    /// they need no surface. A file panel request of a JS session that stopped is
    /// refused without showing it.
    async fn until_shown(mut self, commands: &Commands, cx: &mut AsyncApp) {
        let executor = cx.background_executor().clone();
        let deadline = executor.now() + HOLD;
        loop {
            let left = deadline.saturating_duration_since(executor.now());
            let received = commands.receiver.recv().with_timeout(left, &executor).await;
            match received.ok().and_then(Result::ok) {
                Some(Command::Clipboard(pending)) => {
                    let result = commands.host_request(|| {
                        cx.update(|cx| {
                            self.clipboard.execute(
                                pending.command,
                                self.root,
                                &pending.stopped,
                                |text| crate::clipboard::write(text, cx),
                            )
                        })
                    });
                    (pending.complete)(result);
                }
                Some(Command::Link(pending)) => {
                    let result = commands.host_request(|| {
                        pending.execute(self.root, &self.clipboard.policy, crate::linking::native)
                    });
                    (pending.complete)(result);
                }
                Some(Command::Notification(pending)) => commands.notification(pending, cx),
                // A failed session reaches nothing: its request is refused as the shown
                // session would refuse it, and the previous session's frame stays.
                Some(Command::Dialog(pending)) if pending.stopped.load(Ordering::Acquire) => {
                    let refusal = commands.host_request(|| Err(HostApiError::Stopped));
                    (pending.complete)(refusal);
                }
                Some(Command::Commit(batch)) => {
                    let result = cx.update(|cx| {
                        let result = self.show(commands, Some(batch), cx);
                        // The windows the first commit opened open after the main window
                        // drew it, outside its update (mw-6a).
                        if let Ok(main) = commands.window.entity(cx) {
                            crate::windows::settle(&main, cx);
                        }
                        result
                    });
                    commands.applied(result, cx);
                    return;
                }
                Some(shown @ (Command::Alert(_) | Command::Dialog(_) | Command::Stopped)) => {
                    cx.update(|cx| self.show(commands, None, cx));
                    commands.execute(shown, cx);
                    return;
                }
                None => {
                    cx.update(|cx| self.show(commands, None, cx));
                    return;
                }
            }
        }
    }

    /// Gives the window the session's look and its surface with `batch` applied and draws
    /// it, in one update, and frees the frame shown until now with its surface and images.
    /// Returns the batch's result; `None` once the window is gone.
    fn show(
        self,
        commands: &Commands,
        batch: Option<Batch>,
        cx: &mut App,
    ) -> Option<Result<Option<u64>, ApplyError>> {
        let Self {
            launch,
            root,
            tree,
            view,
            clipboard,
            environment,
            environment_error,
            first,
            notice,
            look,
        } = self;
        let locale = (launch.platform.locale)();
        cx.update_window(commands.window.into(), |root_view, window, cx| {
            let Ok(frame) = root_view.downcast::<LastFrame>() else {
                unreachable!("only a held session's own showing ends its frame")
            };
            // Before the surface, which resolves its colours by it.
            let turns = look.begin(cx);
            let replaced = frame.read(cx).surface().clone();
            let heir = replaced.update(cx, Surface::bequeath);
            let surface = window.replace_root(cx, |window, cx| {
                let mut surface = launch.surface(root, tree, clipboard, view, window, cx);
                surface.inherit(heir, cx);
                surface
            });
            let result = surface.update(cx, |surface, cx| {
                surface
                    .core
                    .update(cx, |core, _| commands.alerts.serve(core));
                surface.install_sampled(window, cx, environment, environment_error, first);
                // Nothing followed the window since `first`.
                surface.resample(window, locale, cx);
                surface.show_dev_notice(notice.get(), cx);
                batch.map_or(Ok(None), |batch| surface.apply_observed(batch, cx))
            });
            // The frame that replaces the held one must not be drawn before the batch, and
            // GPUI keeps the held one's sprites until it draws again.
            window.draw(cx).clear(cx);
            // The session before may have left a wash on the title bar, or another look.
            surface.read(cx).titlebar_wash.present(turns, window);
            result
        })
        .ok()
    }
}

/// What a stopped session leaves to settle.
struct Stopped {
    /// Its closed channel and the commands still in it.
    queued: async_channel::Receiver<Command>,
    /// What its sheet controller left: sheets to end and a panel request to answer.
    retired: crate::prompt::Retired,
}

impl Stopped {
    /// Completes the file panel request that was up `window_closed`, then each queued
    /// clipboard, link, panel and notification request `Stopped`, as each endpoint is
    /// owed one reply, and drops queued commits and alerts.
    fn refuse_queued(&mut self) {
        if let Some(dialog) = self.retired.dialog.take() {
            dialog(Err(HostApiError::WindowClosed));
        }
        while let Ok(command) = self.queued.try_recv() {
            match command {
                Command::Clipboard(pending) => (pending.complete)(Err(HostApiError::Stopped)),
                Command::Link(pending) => (pending.complete)(Err(HostApiError::Stopped)),
                Command::Dialog(pending) => (pending.complete)(Err(HostApiError::Stopped)),
                Command::Notification(pending) => (pending.complete)(Err(HostApiError::Stopped)),
                Command::Commit(_) | Command::Alert(_) | Command::Stopped => {}
            }
        }
    }
}

/// The window's own state a surface passes to the one that replaces it.
struct Heir {
    close_button_effect: crate::application::CloseButtonEffect,
    titlebar_wash: crate::titlebar_wash::TitlebarWash,
    input: crate::input_method::Session,
    menu_rebuilt: usize,
    menu_declared: bool,
}

impl Surface {
    /// Ends this surface's part of its session and releases what it holds outside itself,
    /// except the decoded images its last frame shows ([`Surface::bequeath`]). Nothing
    /// reaches its callbacks any more and no commit reaches it. Its wakes are still to be
    /// dropped ([`Surface::cancel_wakes`]), after the last frame it draws itself.
    fn end_session(&mut self, cx: &mut Context<Self>) {
        // Its task runs before any of the next session's, all spawned after it, so no
        // input method meets the next surface in this one's composition.
        if self.session.composing() {
            self.discard_composition(cx);
        }
        let event = self.core.update(cx, |core, _| {
            core.failed = true;
            core.event = Rc::new(|_| {});
            core.retired = Box::new(|_| {});
            core.diagnostic = Rc::new(|_| {});
            core.event.clone()
        });
        // Until the next surface takes it over: an item of this session's bar is inert.
        let session = cx.entity_id();
        cx.set_global(crate::app_menu::CommandTarget {
            session,
            root: self.root,
            event,
        });
        crate::status_item::end(session, cx);
        self.renderer.end_secure_input();
        self.environment = None;
        self.selection_colors = None;
        drop(std::mem::replace(
            &mut self.subscriptions,
            gpui::Subscription::new(|| {}),
        ));
        self.core.update(cx, |core, _| {
            core.alerts.take();
            core.menu_timer = None;
            core.status_timer = None;
            // A worker may still hold the table; emptied, it resolves no path for it.
            *core
                .dropped_files
                .write()
                .unwrap_or_else(PoisonError::into_inner) = crate::dropped_files::Table::default();
            core.images.shut_down();
        });
    }

    /// Drops every armed wake; a frame drawn after [`Surface::end_session`] arms them.
    fn cancel_wakes(&mut self) {
        self.stepper_timer.cancel();
        self.date_timer.cancel();
        self.modal_timer.cancel();
        self.tooltip_timer.cancel();
        self.indicator_timer.cancel();
        self.caret_timer.cancel();
    }

    /// Releases the images of an ended surface's last frame, which the next surface's
    /// first frame replaces in this update, and the window's state it passes on.
    fn bequeath(&mut self, cx: &mut Context<Self>) -> Heir {
        let window = self.window;
        let menu = self.lease(cx, |renderer, core, cx| {
            core.clear_evicted_images(renderer, window, cx);
            (core.menu_budget.rebuilt, core.menu_budget.declared)
        });
        Heir {
            close_button_effect: self.close_button_effect.clone(),
            titlebar_wash: self.titlebar_wash.successor(),
            input: self.session.successor(),
            menu_rebuilt: menu.0,
            menu_declared: menu.1,
        }
    }

    /// Takes over the window from the surface `heir` describes, with the window's
    /// chrome back at its launch state.
    fn inherit(&mut self, heir: Heir, cx: &mut Context<Self>) {
        self.close_button_effect = heir.close_button_effect;
        // Unknown until this surface's first frame applies it: an in-window sheet or an
        // alert's native one may have disabled it.
        self.close_button_enabled = None;
        self.titlebar_wash = heir.titlebar_wash;
        self.session = heir.input;
        self.core.update(cx, |core, cx| {
            core.menu_budget.rebuilt = heir.menu_rebuilt;
            core.menu_budget.declared = heir.menu_declared;
            core.restore_default_menu(cx);
        });
        self.update_window_declaration(cx);
    }
}

/// Optional process-wide observations and one-shot termination handling; see
/// [`crate::RunHooks`], whose other hooks each [`Session`] brings itself.
#[derive(Default)]
pub struct ProcessHooks {
    /// Optional startup milestones, invoked only when observation is enabled.
    pub startup: Option<Box<dyn Fn(&'static str)>>,
    /// Called after closing submissions, before GPUI's timed quit-future wait.
    pub shutdown: Option<crate::Shutdown>,
}

/// Asks, from any thread and without blocking, for another session in the window.
/// Cloning shares the same single request slot.
pub struct Replacer<T> {
    requests: Arc<Requests<T>>,
    wake: async_channel::Sender<()>,
}

impl<T> Clone for Replacer<T> {
    fn clone(&self) -> Self {
        Self {
            requests: self.requests.clone(),
            wake: self.wake.clone(),
        }
    }
}

/// A replacement request refused because the window is closed or the app is quitting,
/// with its payload.
#[derive(Debug, thiserror::Error)]
#[error("the window takes no more sessions")]
pub struct ReplaceClosed<T>(pub T);

/// The main-thread end of a [`Replacer`]; dropping it refuses pending and later
/// requests.
pub struct Replacements<T> {
    requests: Arc<Requests<T>>,
    wake: async_channel::Receiver<()>,
}

/// A connected pair for [`run_sessions`].
#[must_use]
pub fn replacements<T>() -> (Replacer<T>, Replacements<T>) {
    let (sender, receiver) = async_channel::bounded(1);
    let requests = Arc::new(Requests {
        slot: Mutex::new(Slot {
            pending: None,
            quit: false,
            closed: false,
        }),
    });
    (
        Replacer {
            requests: requests.clone(),
            wake: sender,
        },
        Replacements {
            requests,
            wake: receiver,
        },
    )
}

struct Requests<T> {
    slot: Mutex<Slot<T>>,
}

/// At most one request: the newest. A quit outlives every request.
struct Slot<T> {
    pending: Option<T>,
    quit: bool,
    closed: bool,
}

impl<T> Requests<T> {
    /// Held only to move values in and out and across the wake that tells the main thread,
    /// never across a callback or a drop of `T`. Because the wake is sent under it, no
    /// thread wakes the main thread once [`Requests::close`] has returned.
    fn slot(&self) -> MutexGuard<'_, Slot<T>> {
        // Nothing panics while the slot is leased, so a poisoned slot is still whole.
        self.slot.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Refuses later requests and drops the pending one.
    fn close(&self) {
        let dropped = {
            let mut slot = self.slot();
            slot.closed = true;
            slot.pending.take()
        };
        drop(dropped);
    }
}

impl<T> Replacer<T> {
    /// Requests a session made from `payload`, replacing a request not served yet,
    /// whose payload is returned. Never blocks and never waits for the main thread.
    ///
    /// # Errors
    /// Returns the payload once the window is closed or the app is quitting.
    pub fn request(&self, payload: T) -> Result<Option<T>, ReplaceClosed<T>> {
        let mut slot = self.requests.slot();
        if slot.closed {
            drop(slot);
            return Err(ReplaceClosed(payload));
        }
        let superseded = slot.pending.replace(payload);
        // A full channel already holds a wake; the slot holds the newest request.
        let _ = self.wake.try_send(());
        drop(slot);
        Ok(superseded)
    }

    /// Requests exit, whatever session is running or requested. Repeated requests
    /// coalesce; a request for a session not served yet is dropped with its payload. Once
    /// requests are refused (after a quit, or once the window's end has begun) the app is
    /// already quitting, and this does nothing.
    pub fn quit(&self) {
        let mut slot = self.requests.slot();
        if slot.closed {
            // A wake now could reach the main thread while its shutdown waits, a wait
            // GPUI's test scheduler can deadlock in when another thread wakes a task.
            return;
        }
        slot.quit = true;
        slot.closed = true;
        let dropped = slot.pending.take();
        let _ = self.wake.try_send(());
        drop(slot);
        drop(dropped);
    }
}

/// One unit of work a request asks of the main thread.
enum Requested<T> {
    Session(T),
    Quit,
}

impl<T> Replacements<T> {
    /// Waits for a request; `None` once every [`Replacer`] is gone.
    async fn next(&self) -> Option<Requested<T>> {
        while self.wake.recv().await.is_ok() {
            let mut slot = self.requests.slot();
            if slot.quit {
                return Some(Requested::Quit);
            }
            if let Some(payload) = slot.pending.take() {
                return Some(Requested::Session(payload));
            }
        }
        None
    }
}

impl<T> Drop for Replacements<T> {
    fn drop(&mut self) {
        self.requests.close();
    }
}

/// Where a window's later sessions come from.
pub struct SessionSource<T> {
    /// The requests; their [`Replacer`] may be used from any thread.
    pub requests: Replacements<T>,
    /// Makes the session a request's payload asks for, on the main thread, while the
    /// running session still runs. `None` refuses the request and keeps it. Must return
    /// without waiting on the JS thread.
    pub next: Box<dyn FnMut(T) -> Option<Session>>,
    /// Receives why a session `next` made was not started; the running session goes on.
    pub refused: Box<dyn FnMut(RunError)>,
}

/// Runs the native application as [`crate::run_with_environment`] does, with `first` in
/// its window, and replaces the running session with each one `source` makes: in the
/// same window, which keeps its position, size, full screen and key state. The new
/// session gets a fresh tree and root, a fresh handle and fresh host API budgets. The
/// window keeps showing the replaced session's last frame, inert, until the new session's
/// first commit, until it opens an alert or stops, or for two seconds; the menu bar, window
/// title, close button and input method then return to their launch state.
/// [`Options::image_roots`] is ignored.
///
/// # Errors
/// Returns the same failures as [`crate::run_with_environment`]; an apply error only if
/// no session ever replaced the one it stopped.
pub fn run_sessions<T: 'static>(
    options: Options,
    first: Session,
    hooks: ProcessHooks,
    source: SessionSource<T>,
) -> Result<(), RunError> {
    run_process(options, first, hooks, move |process, cx| {
        serve(process, source, cx);
    })
}

/// Runs the native application with `first` in its window; `started` then receives the
/// process, with its first session running.
///
/// # Errors
/// Returns the same failures as [`crate::run_with_environment`].
pub(crate) fn run_process(
    options: Options,
    first: Session,
    hooks: ProcessHooks,
    started: impl FnOnce(&Rc<Process>, &mut App) + 'static,
) -> Result<(), RunError> {
    options.validate_size()?;
    let transport = Transport::new(&options.host_api_policy)?;
    let result: RunResult = Rc::new(RefCell::new(Err(RunError::Startup)));
    let result_out = result.clone();
    let mode = crate::main_window::LaunchMode::of(&options);
    let application = gpui_platform::application();
    // Before the run loop, so a menu-bar-only app never shows a Dock icon, and GPUI
    // re-applies this policy when launching finishes. On macOS "headless" is GPUI's name
    // for the Accessory policy; elsewhere it would mean no display server.
    #[cfg(target_os = "macos")]
    let application = if mode.accessory() {
        application.with_windowing(gpui::WindowingRequest::Headless)
    } else {
        application
    };
    if mode == crate::main_window::LaunchMode::MenuBarOnly {
        application.on_reopen(crate::main_window::reopen);
    }
    application.run(move |cx| {
        let submissions = Submissions::of(transport.receiver);
        let exit = Exit::new(Rc::new(|cx: &mut App| cx.quit()));
        let quits = QuitDriver::new(exit.clone(), &options.app_name);
        // Before the shutdown hook, which may end the process: a quit answers its events first.
        #[cfg(target_os = "macos")]
        crate::application::install_system_quit(cx, &exit, quits.clone());
        // Before it too, and before any window opens, whose surface claims it (PWD-1).
        if let Some(native) = crate::secure_input::NATIVE {
            crate::secure_input::install(native(), cx);
        }
        if let Some(shutdown) = hooks.shutdown {
            install_shutdown(cx, submissions.clone(), result.clone(), shutdown);
        }
        let effects = Rc::new(crate::app_menu::Native {
            quits: quits.clone(),
        });
        crate::app_menu::develop::install(options.develop_menu.clone(), cx);
        if let Err(error) = crate::app_menu::install(cx, &options.app_name, effects) {
            *result.borrow_mut() = Err(error.into());
            exit.quit(cx);
            return;
        }
        // Before the window opens: the surface takes its first activation state from
        // whether the window is key when it is built, and only an active app's window is.
        if mode.activates() {
            cx.activate(true);
        }
        let bounds = Bounds::centered(None, size(px(options.width), px(options.height)), cx);
        let window_options = mode.window_options(window_options(&options, bounds));
        let menu_bar_app =
            (mode == crate::main_window::LaunchMode::MenuBarOnly).then(|| options.app_name.clone());
        // The slot only: the first notification call takes the centre (NTF-1).
        crate::notifications::create(crate::notifications::native(), &options, cx);
        let launch = Rc::new(Launch::new(options, Platform::native()));
        let Transport {
            root,
            tree,
            limiter,
            ends,
            ..
        } = transport;
        let (view, link) = first.split();
        let window = cx.open_window(window_options, |window, cx| {
            correct_traffic_lights(window, launch.titlebar);
            window.set_window_title(&launch.title);
            let clipboard = launch.clipboard(limiter);
            cx.new(|cx| launch.surface(root, tree, clipboard, view, window, cx))
        });
        let window = match window {
            Ok(window) => window,
            Err(error) => {
                *result.borrow_mut() = Err(RunError::Window(error.into()));
                exit.quit(cx);
                return;
            }
        };
        crate::main_window::install(window.into(), menu_bar_app, quits.clone(), cx);
        #[cfg(target_os = "macos")]
        crate::main_window::follow_unhide(
            objc2_foundation::NSNotificationCenter::defaultCenter(),
            cx,
        );
        crate::status_item::install_native(window.into(), cx);
        let process = Rc::new(Process {
            window,
            launch,
            exit: exit.clone(),
            quits,
            submissions,
            result: result.clone(),
            live: RefCell::default(),
        });
        if let Err(error) = process.start(root, ends, link, cx) {
            *result.borrow_mut() = Err(error);
            exit.quit(cx);
            return;
        }
        started(&process, cx);
        cx.set_global(Running { _process: process });
        if let Some(mark) = hooks.startup {
            cx.spawn(async move |_| mark("foreground task entered"))
                .detach();
        }
    });
    result_out.replace(Ok(()))
}

/// Serves `source`'s requests, one at a time and each from a task turn of its own,
/// until the window's end begins.
pub(crate) fn serve<T: 'static>(process: &Rc<Process>, source: SessionSource<T>, cx: &App) {
    let SessionSource {
        requests,
        mut next,
        mut refused,
    } = source;
    let ending = requests.requests.clone();
    process
        .submissions
        .0
        .ending
        .replace(Some(Box::new(move || ending.close())));
    let process = process.clone();
    cx.spawn(async move |cx| {
        while let Some(requested) = requests.next().await {
            match requested {
                Requested::Session(payload) => {
                    if let Some(session) = next(payload)
                        && let Err(error) = cx.update(|cx| process.replace(session, cx))
                    {
                        refused(error);
                    }
                }
                Requested::Quit => {
                    process.submissions.end();
                    cx.update(|cx| process.exit.quit(cx));
                    break;
                }
            }
        }
    })
    .detach();
}
