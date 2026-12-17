pub use crate::application::run_with_environment;
pub use crate::session::{
    Fonts, ProcessHooks, Ready, ReplaceClosed, Replacements, Replacer, Session, SessionSource,
    UnusedFace, replacements, run_sessions,
};

use dekto_core::{
    AlertRequest, AlertRequestId, AlertResult, AlertServiceError, ApplyError, Batch, Event,
};

/// Native titlebar configuration, fixed before the first window frame.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Titlebar {
    /// System titlebar outside the content viewport.
    #[default]
    Standard,
    /// Content beneath native controls, centred in a finite 28..=96 point bar.
    Transparent {
        /// Reserved logical-point height, retained in full screen.
        height: f32,
    },
}

impl Titlebar {
    /// Validates the native launch height without platform work.
    ///
    /// # Errors
    /// Returns [`RunError::Titlebar`] for non-finite or out-of-range heights.
    pub fn validate(self) -> Result<(), RunError> {
        if let Self::Transparent { height } = self
            && (!height.is_finite() || !(28.0..=96.0).contains(&height))
        {
            return Err(RunError::Titlebar);
        }
        Ok(())
    }
}

/// The initial window width, in logical points, when the app states none.
pub const DEFAULT_WINDOW_WIDTH: f32 = 640.0;

/// The initial window height, in logical points, when the app states none.
pub const DEFAULT_WINDOW_HEIGHT: f32 = 480.0;

/// A window axis, as a size error names it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WindowAxis {
    /// Horizontal.
    Width,
    /// Vertical.
    Height,
}

impl std::fmt::Display for WindowAxis {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(match self {
            Self::Width => "width",
            Self::Height => "height",
        })
    }
}

/// Why a window's minimum size cannot be used.
#[derive(Clone, Copy, Debug, PartialEq, thiserror::Error)]
pub enum MinimumSizeError {
    /// The minimum on this axis is not finite positive points.
    #[error("the minimum {0} must be finite positive points")]
    Invalid(WindowAxis),
    /// The minimum on this axis is larger than the initial size on it, so the window
    /// would open smaller than its own minimum.
    #[error(
        "the minimum {axis} ({minimum} points) is larger than the initial {axis} ({initial} points); the window would open smaller than its own minimum"
    )]
    AboveInitial {
        /// The axis.
        axis: WindowAxis,
        /// The minimum on it.
        minimum: f32,
        /// The initial size on it.
        initial: f32,
    },
}

impl MinimumSizeError {
    /// The axis whose minimum cannot be used.
    #[must_use]
    pub fn axis(self) -> WindowAxis {
        match self {
            Self::Invalid(axis) | Self::AboveInitial { axis, .. } => axis,
        }
    }
}

/// Initial logical-point window geometry and title.
#[derive(Clone, Debug)]
pub struct Options {
    /// Native authority for host services; bundles cannot change these grants.
    pub host_api_policy: dekto_core::HostApiPolicy,
    /// Native image authority; absent roots deny bundle/file sources but allow data URIs.
    /// [`run_sessions`] ignores it: there each [`Session`] brings its own.
    pub image_roots: Option<std::sync::Arc<dekto_assets::Roots>>,
    /// Native title bar text.
    pub title: String,
    /// Native titlebar style and reserved height; defaults to the system titlebar.
    pub titlebar: Titlebar,
    /// The app's name in the default menu bar's "Hide `<name>`" and "Quit `<name>`" items.
    pub app_name: String,
    /// Initial logical-point width; must be finite and positive.
    pub width: f32,
    /// Initial logical-point height; must be finite and positive.
    pub height: f32,
    /// The narrowest the user may make the window's content, in logical points; `None`,
    /// the default, sets no minimum width. Finite, positive and at most `width`.
    pub min_width: Option<f32>,
    /// The shortest the user may make the window's content, in logical points; `None`,
    /// the default, sets no minimum height. Finite, positive and at most `height`.
    pub min_height: Option<f32>,
    /// Root fill, including unoccupied window space. `None`, the default, fills with the
    /// system window background (`NSColor.windowBackgroundColor` under the window's
    /// effective appearance: white in Light, 30 grey in Dark) and repaints it natively,
    /// with no JS commit, in the same frame as text with no colour when the appearance
    /// changes. `Some` fills with exactly that colour in every appearance.
    pub background: Option<dekto_core::Color>,
    /// Where clicks on the app's notifications go, whichever session posted them; the
    /// default drops them.
    pub notification_responses: crate::NotificationResponses,
    /// Whether the app's quit removes its delivered notifications from Notification
    /// Center, only if this process installed the notification centre (a quit never
    /// installs it), and before the shutdown hook ([`RunHooks::shutdown`],
    /// [`ProcessHooks::shutdown`]) runs, which may end the process. For `dekto dev`, whose
    /// notifications a click cannot bring back to the run that posted them. Off by
    /// default; a process without a shutdown hook removes nothing.
    pub remove_delivered_notifications_at_quit: bool,
    /// Whether the app runs from the menu bar only (TRAY-1 Stage B). On macOS it then has
    /// no Dock icon (the Accessory activation policy, applied before the run loop), its
    /// main window opens hidden without activating the app, closing the main window hides
    /// it, the `open` status role and re-opening the app show it, and the status items
    /// always offer a way to open and quit it: a fallback item while none is declared,
    /// and a Quit appended when no declared menu has one. Ignored on other platforms,
    /// where status items show nothing. Off by default. It belongs to the process: the
    /// runner sets it from `--menu-bar-app` or a packaged app's `launch.json`, never from a
    /// bundle or an update.
    pub menu_bar_app: bool,
    /// The `Develop` menu, which `dekto dev` has after the app's own menus. `None`, the
    /// default, is an app without it. It belongs to the process: the runner sets it for
    /// `--dev` alone, never from a flag of its own, a file, a bundle or an update.
    pub develop_menu: Option<crate::DevelopMenu>,
}

impl Options {
    pub(crate) fn validate_size(&self) -> Result<(), RunError> {
        if !self.width.is_finite()
            || !self.height.is_finite()
            || self.width <= 0.0
            || self.height <= 0.0
        {
            return Err(RunError::Size);
        }
        self.validate_minimum()?;
        self.titlebar.validate()
    }

    /// Checks each axis's minimum on its own: an unset one passes; a set one must be
    /// finite positive points no larger than the initial size on its axis. Width is
    /// checked first.
    ///
    /// # Errors
    /// Returns the first axis whose minimum cannot be used, and why.
    pub fn validate_minimum(&self) -> Result<(), MinimumSizeError> {
        for (axis, minimum, initial) in [
            (WindowAxis::Width, self.min_width, self.width),
            (WindowAxis::Height, self.min_height, self.height),
        ] {
            let Some(minimum) = minimum else { continue };
            if !minimum.is_finite() || minimum <= 0.0 {
                return Err(MinimumSizeError::Invalid(axis));
            }
            if minimum > initial {
                return Err(MinimumSizeError::AboveInitial {
                    axis,
                    minimum,
                    initial,
                });
            }
        }
        Ok(())
    }

    /// The minimum content size GPUI is given: `None` when neither axis has a minimum, so
    /// the window keeps the system's own; otherwise both axes, an unset one as 0, which
    /// asks for no minimum on it.
    pub(crate) fn min_content_size(&self) -> Option<gpui::Size<gpui::Pixels>> {
        if self.min_width.is_none() && self.min_height.is_none() {
            return None;
        }
        Some(gpui::size(
            gpui::px(self.min_width.unwrap_or(0.0)),
            gpui::px(self.min_height.unwrap_or(0.0)),
        ))
    }
}

impl Default for Options {
    fn default() -> Self {
        Self {
            host_api_policy: dekto_core::HostApiPolicy::default(),
            image_roots: None,
            title: "Dekto".into(),
            titlebar: Titlebar::default(),
            app_name: "Dekto".into(),
            width: DEFAULT_WINDOW_WIDTH,
            height: DEFAULT_WINDOW_HEIGHT,
            min_width: None,
            min_height: None,
            background: None,
            notification_responses: crate::NotificationResponses::default(),
            remove_delivered_notifications_at_quit: false,
            menu_bar_app: false,
            develop_menu: None,
        }
    }
}

/// Main-thread callbacks. Each must return immediately; handles may be used reentrantly.
pub struct Callbacks {
    /// Receives native input, control, image and list range events without waiting on JS.
    pub event: Box<dyn Fn(Event)>,
    /// Discards pending latest values for channel-owning nodes after successful destruction.
    /// Must return without waiting on the JS thread.
    pub retired: Retired,
    /// Receives the first fatal apply error; later commits are discarded.
    pub error: Box<dyn Fn(ApplyError)>,
    /// Receives nonfatal rendering diagnostics after the frame or the window opening
    /// that found them, never from inside layout or paint. The session keeps running and
    /// accepting commits.
    pub diagnostic: Box<dyn Fn(RenderDiagnostic)>,
    /// Receives exactly one completion for every alert submitted through [`Handle`] whose
    /// session is not replaced first, never from inside render, layout or paint, and
    /// never while the window's surface is leased. Must return without waiting on the JS
    /// thread.
    pub alert: Alert,
    /// Asks the session's app whether it may quit (QUIT-2), only while
    /// [`Handle::set_quit_requests`] last said that it has a handler.
    pub quit: crate::QuitQuestions,
}

/// Exactly-once alert completion callback; see [`Callbacks::alert`].
pub type Alert = Box<dyn Fn(AlertRequestId, Result<AlertResult, AlertServiceError>)>;

/// A nonfatal rendering problem found natively while drawing accepted content or
/// opening a window it declares.
///
/// Diagnostics never reject a commit and never stop the session: the renderer has
/// already recovered when one is delivered. Menu failures report once per session, and a
/// status item icon once per failing source and session.
/// List failures report at most once per row and measurement signature (width, scale
/// and inherited text metrics), so a row reports again only after one changes.
/// Delivery order across lists is by list id.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum RenderDiagnostic {
    /// The session native menu action allocation budget was exhausted; the last bar remains.
    #[error("native menu rebuild budget exhausted; keeping the last menu bar")]
    MenuBudget,
    /// A native Stepper adjustment exhausted its value revision. The hold ends and
    /// the control keeps its previous value.
    #[error("stepper {} exhausted its value revision; keeping its previous value", .stepper.get())]
    StepperRevision {
        /// The Stepper whose native adjustment was refused.
        stepper: dekto_core::NodeId,
    },
    /// A shortcut from the validated closed grammar failed to load; the last bar remains.
    #[error("validated native menu shortcut failed to load; keeping the last menu bar")]
    MenuShortcut,
    /// A measured list row produced a non-finite, negative or over-cap main extent.
    /// The row keeps its previous extent (its estimate or last valid measurement) and
    /// is not measured again until its signature or content changes.
    #[error(
        "list {} row {} measured an invalid extent; keeping its previous extent",
        .list.get(),
        .row.get()
    )]
    InvalidExtent {
        /// The list that owns the row.
        list: dekto_core::NodeId,
        /// The row whose measurement was rejected.
        row: dekto_core::NodeId,
    },
    /// The platform could not open the window an accepted commit opened for `root`.
    /// The root stays open with nothing drawing it, and the app is asked to close it
    /// (`request_close` on `root`, after this diagnostic), as if the person had. Reported
    /// once per refused open.
    #[error("window {} could not open; asking the app to close it", .root.get())]
    WindowOpen {
        /// The window root the commit opened.
        root: dekto_core::NodeId,
    },
    /// A status item's icon cannot show (TRAY-1): its SF Symbol is unknown on this
    /// system, or its PNG is missing, outside the app's assets, not a PNG, over the icon
    /// limits or undecodable. The item shows its title, or the app's name without one.
    /// Neither the symbol nor the path is echoed: both come from the bundle.
    #[error("status item {item}: {problem}; showing its title or the app's name")]
    StatusIcon {
        /// The item's position in the declaration, from 0.
        item: usize,
        /// Why the icon cannot show.
        problem: StatusIconProblem,
    },
}

/// Why a status item's icon cannot show ([`RenderDiagnostic::StatusIcon`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StatusIconProblem {
    /// The SF Symbols name is not one this system has.
    UnknownSymbol,
    /// The bundle PNG failed to load, for the reason an Image's load failure gives:
    /// `TooLarge` covers the icon limits.
    Asset(dekto_core::ImageErrorCode),
}

impl std::fmt::Display for StatusIconProblem {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        use dekto_core::ImageErrorCode as Code;
        let text = match self {
            Self::UnknownSymbol => "its icon names no SF Symbol this system has",
            Self::Asset(Code::NotFound) => "its icon file is missing",
            Self::Asset(Code::Denied) => "its icon file is outside the app's assets or unreadable",
            Self::Asset(Code::TooLarge) => {
                return write!(
                    formatter,
                    "its icon is over {} KiB, over {} px on a side or wider than {}:1",
                    dekto_assets::MAX_STATUS_ICON_BYTES / 1024,
                    dekto_assets::MAX_STATUS_ICON_DIMENSION,
                    dekto_assets::MAX_STATUS_ICON_ASPECT,
                );
            }
            Self::Asset(Code::UnsupportedFormat) => "its icon file is not a PNG",
            Self::Asset(Code::Decode) => "its icon PNG cannot be decoded",
            Self::Asset(Code::ResourceLimit) => "its icon could not load within the image budget",
        };
        formatter.write_str(text)
    }
}

/// Nonblocking submission failure. The rejected batch remains available to retry.
#[derive(Debug, thiserror::Error)]
pub enum SubmitError {
    /// The bounded queue has no free slots.
    #[error("renderer queue is full")]
    Full(Batch),
    /// The application has stopped receiving work.
    #[error("renderer is closed")]
    Closed(Batch),
}

/// Alert submission failure. The rejected request is returned and no completion for it
/// will be delivered.
#[derive(Debug, thiserror::Error)]
pub enum AlertSubmitError {
    /// The application has stopped receiving work.
    #[error("renderer is closed")]
    Closed(AlertRequest),
}

/// The window could not be told that its app stopped: the application has stopped
/// receiving work, so the window is closing or gone.
#[derive(Debug, thiserror::Error)]
#[error("renderer is closed")]
pub struct NoticeClosed;

/// The window could not be told at once that its app stopped.
#[derive(Debug, thiserror::Error)]
pub enum NoticeRefused {
    /// The bounded queue has no free slot.
    #[error("renderer queue is full")]
    Full,
    /// The application has stopped receiving work, so the window is closing or gone.
    #[error("renderer is closed")]
    Closed,
}

/// One unit of renderer work. Commits and alerts share one bounded FIFO, so an alert is
/// presented only after every commit submitted before it has been applied.
pub(crate) enum Command {
    /// One atomic commit.
    Commit(Batch),
    /// Bounded clipboard work and its reliable owned reply endpoint.
    Clipboard(crate::clipboard::Pending),
    /// Policy-checked URL work in the same ordered FIFO.
    Link(crate::linking::Pending),
    /// One open or save panel, presented only after every earlier commit applied.
    Dialog(crate::file_dialog::Pending),
    /// One call of the process's notification centre; needs no window.
    Notification(crate::notifications::Pending),
    /// One native alert; never changes the tree or its revision.
    Alert(AlertRequest),
    /// The app stopped: the window keeps its last frame and says so over it. Never
    /// changes the tree or its revision.
    Stopped,
}

/// Startup failures reported without leaking native UI types.
#[derive(Debug, thiserror::Error)]
pub enum RunError {
    /// Actual initial native environment failed validation before JS startup.
    #[error(transparent)]
    Environment(#[from] dekto_core::EnvironmentError),
    /// The runtime froze after a fatal commit failure.
    #[error(transparent)]
    Apply(#[from] ApplyError),
    /// The platform event loop returned without invoking application startup.
    #[error("native event loop returned before startup")]
    Startup,
    /// Window geometry must be finite and positive.
    #[error("invalid initial window size")]
    Size,
    /// A minimum window size is not finite positive points or exceeds the initial size.
    #[error(transparent)]
    MinimumSize(#[from] MinimumSizeError),
    /// Transparent titlebar height must be finite and in 28..=96 points.
    #[error("transparent titlebar height must be finite points in 28..=96")]
    Titlebar,
    /// The window closed or the app is quitting; no session was replaced.
    #[error("the window is closed")]
    WindowClosed,
    /// Native window creation failed.
    #[error("native window creation failed: {0}")]
    Window(Box<dyn std::error::Error + Send + Sync>),
    /// Native root registration failed.
    #[error(transparent)]
    Root(#[from] dekto_core::Reason),
    /// Native root identity construction failed.
    #[error(transparent)]
    Identity(#[from] dekto_core::ValueError),
    /// A default menu shortcut failed to load; no menu or listener was installed.
    #[error(transparent)]
    Menu(#[from] crate::MenuError),
}

/// Cheap, cloneable Send handle for one session's ordered commits and alerts and
/// independent exit, quit answer and appearance requests. Once another session has replaced
/// it, submissions return `Closed`, clipboard and link requests complete with `Stopped`,
/// and appearance requests and quit answers do nothing.
#[derive(Clone)]
pub struct Handle {
    pub(crate) commands: async_channel::Sender<Command>,
    pub(crate) quit: async_channel::Sender<()>,
    pub(crate) linking: crate::linking::SharedAdmission,
    pub(crate) appearance: crate::appearance::Requests,
    pub(crate) quits: crate::quit_lane::AppEnd,
    pub(crate) notices: crate::dev_notice::Posts,
    /// Set once the window closed or the app is quitting, before the channel closes.
    pub(crate) window_gone: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

impl Handle {
    /// A handle whose appearance requests, quit answers and notices go nowhere until a
    /// session's lanes replace `appearance`, `quits` and `notices`.
    pub(crate) fn new(
        commands: async_channel::Sender<Command>,
        quit: async_channel::Sender<()>,
        linking: crate::linking::SharedAdmission,
    ) -> Self {
        Self {
            commands,
            quit,
            linking,
            appearance: crate::appearance::lane().0,
            quits: crate::quit_lane::lane().0,
            notices: crate::dev_notice::lane().0,
            window_gone: std::sync::Arc::default(),
        }
    }

    /// Why a closed channel refuses a host request: its window is gone, or else only its
    /// session takes no more work.
    fn closed(&self) -> dekto_core::HostApiError {
        if self.window_gone.load(std::sync::atomic::Ordering::Acquire) {
            dekto_core::HostApiError::WindowClosed
        } else {
            dekto_core::HostApiError::Stopped
        }
    }

    /// Enqueues one atomic commit in channel order.
    ///
    /// # Errors
    /// Returns the batch when the bounded queue is full or closed.
    pub fn submit(&self, batch: Batch) -> Result<(), SubmitError> {
        self.commands
            .try_send(Command::Commit(batch))
            .map_err(|error| match error {
                async_channel::TrySendError::Full(command) => SubmitError::Full(commit(command)),
                async_channel::TrySendError::Closed(command) => {
                    SubmitError::Closed(commit(command))
                }
            })
    }

    /// Waits for queue space and enqueues one atomic commit without losing it.
    ///
    /// Call only from a worker (normally the JS thread), never the main/UI thread.
    /// Closing the renderer wakes blocked senders and returns their unqueued batch.
    ///
    /// # Errors
    /// Returns `SubmitError::Closed` if the renderer stops receiving.
    pub fn submit_blocking(&self, batch: Batch) -> Result<(), SubmitError> {
        self.commands
            .send_blocking(Command::Commit(batch))
            .map_err(|error| SubmitError::Closed(commit(error.0)))
    }

    /// Waits for queue space and enqueues one alert behind every earlier commit.
    ///
    /// Once queued, the renderer delivers exactly one completion for `request.id`
    /// through [`Callbacks::alert`]: the chosen button, a dismissal, or a service
    /// error, unless another session replaces this one first. The alert never changes the tree. Call only from a worker (normally the
    /// JS thread), never the main/UI thread; closing the renderer wakes a blocked call.
    ///
    /// # Errors
    /// Returns `AlertSubmitError::Closed`, with no completion to follow, if the
    /// renderer stops receiving.
    pub fn alert_blocking(&self, request: AlertRequest) -> Result<(), AlertSubmitError> {
        self.commands
            .send_blocking(Command::Alert(request))
            .map_err(|error| match error.0 {
                Command::Alert(request) => AlertSubmitError::Closed(request),
                Command::Commit(_)
                | Command::Clipboard(_)
                | Command::Link(_)
                | Command::Dialog(_)
                | Command::Notification(_)
                | Command::Stopped => {
                    unreachable!("the alert path sends only alerts")
                }
            })
    }

    /// Waits for queue space and tells the window, behind every earlier commit and alert,
    /// that its app stopped. From then on the window shows a notice over its last frame
    /// that says so, until it closes. Call only from a worker (normally the JS thread),
    /// never the main/UI thread; closing the renderer wakes a blocked call.
    ///
    /// # Errors
    /// Returns [`NoticeClosed`] if the renderer stops receiving.
    pub fn show_stopped(&self) -> Result<(), NoticeClosed> {
        self.commands
            .send_blocking(Command::Stopped)
            .map_err(|_| NoticeClosed)
    }

    /// [`Handle::show_stopped`] without waiting, for the main thread: a full queue
    /// refuses it, and nothing is queued.
    ///
    /// # Errors
    /// Returns [`NoticeRefused::Full`] when the bounded queue has no free slot and
    /// [`NoticeRefused::Closed`] once the renderer stops receiving.
    pub fn try_show_stopped(&self) -> Result<(), NoticeRefused> {
        self.commands
            .try_send(Command::Stopped)
            .map_err(|error| match error {
                async_channel::TrySendError::Full(_) => NoticeRefused::Full,
                async_channel::TrySendError::Closed(_) => NoticeRefused::Closed,
            })
    }

    /// Try-submits clipboard work behind earlier commits without blocking JS.
    /// Queue refusal completes `submission`; a revoked native session starts no effect.
    pub fn clipboard(
        &self,
        command: dekto_core::ClipboardCommand,
        stopped: std::sync::Arc<std::sync::atomic::AtomicBool>,
        complete: impl FnOnce(Result<dekto_core::ClipboardResult, dekto_core::HostApiError>)
        + Send
        + 'static,
    ) {
        let pending = crate::clipboard::Pending {
            command,
            stopped,
            complete: Box::new(complete),
        };
        if let Err(error) = self.commands.try_send(Command::Clipboard(pending)) {
            let (pending, reason) = match error {
                async_channel::TrySendError::Full(Command::Clipboard(pending)) => {
                    (pending, dekto_core::HostApiError::Submission)
                }
                async_channel::TrySendError::Closed(Command::Clipboard(pending)) => {
                    (pending, self.closed())
                }
                _ => unreachable!("the clipboard path sends only clipboard work"),
            };
            (pending.complete)(Err(reason));
        }
    }

    /// Try-submits an open or save panel request behind earlier commits without
    /// blocking JS, so a panel on a window a commit opened is presented only after that
    /// commit applied. `request` is one that passed
    /// [`dekto_core::files::DialogRequest::validate`]; native checks it again.
    ///
    /// `complete` is called exactly once, with no native borrow held, and must return
    /// without waiting on the JS thread: `submission` when the queue is full;
    /// `window_closed` or `stopped` when it is closed, as for clipboard work; otherwise
    /// the panel's result (`Cancelled` when the person cancels) or the reason none was
    /// shown or answered: `stopped` once `stopped` is set or the session failed,
    /// `permission_denied` without the `file_dialogs` grant, `busy` while the session's
    /// alert, About sheet or another panel is up, `unavailable` where no panel can be
    /// shown, and `window_closed` when the window closes, the app quits or another
    /// session replaces this one first. Picks and save targets are admitted to the
    /// session's file handles only when the result is delivered.
    pub fn dialog(
        &self,
        request: dekto_core::files::DialogRequest,
        stopped: std::sync::Arc<std::sync::atomic::AtomicBool>,
        complete: impl FnOnce(Result<dekto_core::files::DialogResult, dekto_core::HostApiError>)
        + Send
        + 'static,
    ) {
        let pending = crate::file_dialog::Pending {
            request,
            stopped,
            complete: Box::new(complete),
        };
        if let Err(error) = self.commands.try_send(Command::Dialog(pending)) {
            let (pending, reason) = match error {
                async_channel::TrySendError::Full(Command::Dialog(pending)) => {
                    (pending, dekto_core::HostApiError::Submission)
                }
                async_channel::TrySendError::Closed(Command::Dialog(pending)) => {
                    (pending, self.closed())
                }
                _ => unreachable!("the dialog path sends only dialog work"),
            };
            (pending.complete)(Err(reason));
        }
    }

    /// Try-submits one call of the process's notification centre behind earlier commits
    /// without blocking JS (NTF-1). `command` is one that passed
    /// [`dekto_core::NotificationCommand::validate`]; native checks it again.
    ///
    /// `complete` is called exactly once, on the main thread or on a thread of the
    /// system's, and must return without waiting on the JS thread: `submission` when the
    /// queue is full; `window_closed` or `stopped` when it is closed, as for clipboard
    /// work; `stopped` once `stopped` is set before the call runs, or before an allowed
    /// post is added. Otherwise, where notifications are unavailable (the native policy
    /// is off, or the process cannot use them), `listen` resolves, `get_permission`
    /// resolves [`dekto_core::NotificationPermission::Unavailable`] and the other ops
    /// reject `unavailable`; the first call of the process installs the centre, which no
    /// launch does. Then `invalid_argument` or `too_large` for a post's fields;
    /// `rate_limited` when the process's post bucket (for `post`) or permission bucket
    /// (for `get_permission` and `request_permission`) is empty, whichever session
    /// emptied it; `not_allowed` for a post while the permission is not granted, or when
    /// the system does not allow this app notifications; `notification_failed` when the
    /// system refused the call otherwise; `busy` when too many answers wait for the main
    /// thread. A request resolves the permission it leaves, and a post resolves its id:
    /// the app's, or a new one.
    pub fn notification(
        &self,
        command: dekto_core::NotificationCommand,
        stopped: std::sync::Arc<std::sync::atomic::AtomicBool>,
        complete: impl FnOnce(Result<dekto_core::NotificationResult, dekto_core::HostApiError>)
        + Send
        + 'static,
    ) {
        let pending = crate::notifications::Pending {
            command,
            stopped,
            complete: Box::new(complete),
        };
        if let Err(error) = self.commands.try_send(Command::Notification(pending)) {
            let (pending, reason) = match error {
                async_channel::TrySendError::Full(Command::Notification(pending)) => {
                    (pending, dekto_core::HostApiError::Submission)
                }
                async_channel::TrySendError::Closed(Command::Notification(pending)) => {
                    (pending, self.closed())
                }
                _ => unreachable!("the notification path sends only notification calls"),
            };
            (pending.complete)(Err(reason));
        }
    }

    /// Try-submits Linking behind earlier commits and Alerts without waiting for queue space.
    /// Full/closed queues complete immediately and consume no rate admission.
    pub fn linking(
        &self,
        command: dekto_core::LinkCommand,
        stopped: std::sync::Arc<std::sync::atomic::AtomicBool>,
        complete: impl FnOnce(Result<dekto_core::LinkResult, dekto_core::HostApiError>) + Send + 'static,
    ) {
        use dekto_core::HostApiError;
        let mut session = self
            .linking
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let admission = std::sync::Arc::new(std::sync::Mutex::new(Err(HostApiError::Submission)));
        // Execution takes this short lease outside render/layout/paint. It cannot see
        // a partially admitted request if the main thread receives immediately.
        let mut admitted = admission
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let command = std::sync::Arc::new(command);
        let admission_stopped = stopped.clone();
        let pending = crate::linking::Pending {
            command: command.clone(),
            admission: admission.clone(),
            stopped,
            complete: Box::new(complete),
        };
        match self.commands.try_send(Command::Link(pending)) {
            Ok(()) => {
                *admitted = session.admit(&command, &admission_stopped);
            }
            Err(error) => {
                let (pending, reason) = match error {
                    async_channel::TrySendError::Full(Command::Link(pending)) => {
                        (pending, HostApiError::Submission)
                    }
                    async_channel::TrySendError::Closed(Command::Link(pending)) => {
                        (pending, self.closed())
                    }
                    _ => unreachable!("the linking path sends only linking work"),
                };
                drop(admitted);
                drop(session);
                (pending.complete)(Err(reason));
            }
        }
    }

    /// Closes command transport and wakes blocked submitters without waiting for them.
    /// The last published frame is preserved until the window closes.
    pub fn close_submissions(&self) {
        self.commands.close();
    }

    /// Requests exit independently of commit queue capacity. Repeated requests coalesce.
    /// Once another session has replaced this one, a request does nothing. The app quits
    /// without being asked ([`Handle::set_quit_requests`]): this is for a quit the app or
    /// the developer decided, not one the person asked for.
    pub fn quit(&self) {
        let _ = self.quit.try_send(());
    }

    /// Says whether the session's app has a handler for the person's requests to quit
    /// (QUIT-2). While it has none, each such request quits at once; while it has one, the
    /// app is asked first through [`Callbacks::quit`]. A session starts with none.
    ///
    /// The newest call wins and counts from the person's next request; a question already
    /// asked stays open. Never waits and never fails, independently of commit queue
    /// capacity and unordered with commits. It does nothing once another session has
    /// replaced this one, or this one stopped or failed.
    pub fn set_quit_requests(&self, handled: bool) {
        self.quits.set_handler(handled);
    }

    /// Answers the request [`Callbacks::quit`] asked: `quit` lets the app quit, and false
    /// keeps it running.
    ///
    /// Only the first answer to the open request counts. Any other does nothing: for a
    /// request already answered, taken back or never asked, for one Dekto's own alert has
    /// taken over, and once another session has replaced this one, or this one stopped or
    /// failed. Never waits and never fails, independently of commit queue capacity and
    /// unordered with commits.
    pub fn answer_quit(&self, request: dekto_core::QuitRequestId, quit: bool) {
        self.quits.answer(request, quit);
    }

    /// Asks for the app's own appearance: `Some` forces light or dark, `None` follows the
    /// system again. Never waits and never fails: requests the main thread has not
    /// taken yet coalesce to the newest, independently of commit queue capacity and
    /// unordered with commits. The main thread then forces it app-wide and re-resolves
    /// the environment sample and the system colours, as a system appearance change
    /// does; a request equal to what is forced changes nothing. The session's
    /// environment listener hears the effective appearance after the usual 100 ms
    /// sample interval. A session starts following the system, and what the one before
    /// forced ends when this one is first shown, with the frame it was forced for. A
    /// request before that is forced then. Once another session has replaced this one, a
    /// request does nothing.
    pub fn set_color_scheme(&self, scheme: Option<dekto_core::ColorScheme>) {
        self.appearance.post(scheme);
    }

    /// Shows `notice` in a strip over the session's main window while its app runs on, in
    /// place of the one before, or takes it away with `None`. The strip takes no focus, no
    /// key and no click outside its own box, and moves nothing in the app. Never waits and
    /// never fails: notices the main thread has not taken yet coalesce to the newest,
    /// unordered with commits. One that comes before the session is shown is shown with it.
    /// A session that failed or stopped shows none, and once another has replaced this one,
    /// this does nothing. A hidden window shows it once the window is shown again.
    pub fn show_dev_notice(&self, notice: Option<crate::DevNotice>) {
        self.notices.post(notice);
    }
}

/// Recovers the batch a commit path sent and the channel handed back.
fn commit(command: Command) -> Batch {
    match command {
        Command::Commit(batch) => batch,
        Command::Alert(_)
        | Command::Clipboard(_)
        | Command::Link(_)
        | Command::Dialog(_)
        | Command::Notification(_)
        | Command::Stopped => {
            unreachable!("the commit path sends only commits")
        }
    }
}

/// Required main-thread stack size in bytes for core's 256-level tree budget.
///
/// Measured for the retained renderer on macOS ARM64 (2026-11-10): the smallest thread
/// stack on which a headless window mounts, lays out, paints twice and drops a 256-deep
/// chain of views, of scroll containers, or of views ending in a paragraph, found by
/// bisecting the stack size at 4 KiB resolution, is 2,244 KiB in debug builds and
/// 596 KiB in release (about 8.5 and 2.3 KiB per level over a 2-deep tree; Taffy's
/// recursive layout is the deep path). 4 MiB leaves 1.8 MiB above the debug figure, and
/// over 3.4 MiB above release, for the platform event loop's frames beneath the draw.
/// Windows independently reserves 8 MiB at link time. Other platforms must verify this
/// requirement with their native toolchain.
pub const REQUIRED_STACK_BYTES: usize = 4 * 1024 * 1024;

/// Optional apply observations and synchronous, one-shot termination handling.
#[derive(Default)]
pub struct RunHooks {
    /// Reports invalid native sample episodes and revision exhaustion without stopping.
    pub environment_error: Option<Box<dyn Fn(dekto_core::EnvironmentError)>>,
    /// Receives changed native snapshots outside rendering; must return immediately.
    /// The initial snapshot goes to the ready callback instead.
    pub environment: Option<Box<dyn Fn(dekto_core::EnvironmentSnapshot)>>,
    /// Optional startup milestones, invoked only when observation is enabled.
    pub startup: Option<Box<dyn Fn(&'static str)>>,
    /// Called after a successful commit, outside tree borrows, with its revision.
    pub applied: Option<Box<dyn Fn(u64)>>,
    /// Called after closing submissions, before GPUI's timed quit-future wait.
    /// Teardown may join interrupted workers here; never runs in rendering paths.
    pub shutdown: Option<Shutdown>,
}

/// One-shot synchronous teardown receiving the final renderer outcome.
pub type Shutdown = Box<dyn FnOnce(Result<(), RunError>)>;

/// Nonblocking retirement callback receiving only channel-owning destroyed identities.
pub type Retired = Box<dyn Fn(&[dekto_core::NodeId])>;
