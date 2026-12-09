//! System notifications (NTF-1): the process's one notification centre and the calls
//! every session makes of it.
//!
//! [`Notifications`] is the process's GPUI global, created by `run_process` with nothing
//! touched. The first notification call of any session, whatever its op, installs the
//! centre through the [`Platform`] seam, never at launch: a gap in the platform's
//! eligibility guard can then only abort an app that uses notifications. The outcome,
//! installed or unavailable, holds for the process and is never retried. Its rate buckets
//! are the process's too, so a reload or an update apply never refills them.
//!
//! Every [`Centre`] call is made on the main thread and returns at once; its completion
//! may run on any thread. A completion that only settles a reply settles it where it
//! runs. One whose call has a second step (reading the permission after a request, adding
//! a post once it is allowed) posts it on a bounded channel, and one foreground task takes
//! it back to the main thread. Clicks the system delivers arrive the same way, through
//! [`Responses`], and reach [`crate::NotificationResponses`] on the main thread, so no
//! system callback waits on the app.

use dekto_core::{
    HostApiError, HostApiRateLimiter, NotificationCommand, NotificationOp, NotificationPermission,
    NotificationRequest, NotificationResponse, NotificationResult,
};
use std::{
    rc::Rc,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

/// Second steps waiting for the main thread. A completion that finds the queue full
/// rejects its call `busy`, so the system's completion thread never waits.
pub(crate) const FOLLOW_UP_QUEUE: usize = 32;

/// Clicks waiting for the foreground task. A click that finds the queue full is dropped,
/// so the system's delegate callback never waits on the app.
pub(crate) const RESPONSE_QUEUE: usize = 16;

/// The reply owed to one notification call: called exactly once, on any thread.
pub(crate) type Completion = Box<dyn FnOnce(Result<NotificationResult, HostApiError>) + Send>;

/// One notification call a session queued, with its session's liveness and its reply.
pub(crate) struct Pending {
    pub(crate) command: NotificationCommand,
    pub(crate) stopped: Arc<AtomicBool>,
    pub(crate) complete: Completion,
}

/// What a platform offers before the centre is installed.
pub(crate) trait Platform {
    /// Installs this process's notification centre, if notifications can work here, and
    /// gives it the queue its clicks go to. Called at most once per process, on the main
    /// thread. `None` says they cannot: nothing of the system's centre was touched.
    fn install(&self, responses: Responses) -> Option<Rc<dyn Centre>>;
}

/// The system's notification centre once installed. Called on the main thread only;
/// every call returns at once, and each `done` runs exactly once, later or at once, on
/// any thread.
pub(crate) trait Centre {
    /// Reads the current permission, never prompting.
    fn permission(&self, done: Box<dyn FnOnce(NotificationPermission) + Send>);

    /// Asks for alerts and sounds, prompting only while nobody has answered.
    fn request_permission(&self, done: Box<dyn FnOnce(Result<(), OsError>) + Send>);

    /// Posts `request` under `id`, replacing a delivered notification with the same id.
    fn add(
        &self,
        request: &NotificationRequest,
        id: &str,
        done: Box<dyn FnOnce(Result<(), OsError>) + Send>,
    );

    /// A new id no earlier notification of this app has, across launches.
    fn new_id(&self) -> String;

    /// Removes every notification of this app from Notification Center.
    fn remove_all_delivered(&self);
}

#[cfg(target_os = "macos")]
pub(crate) mod center;

/// The platform of a system without a notification centre Dekto adapts: notifications
/// are unavailable.
#[cfg(not(target_os = "macos"))]
pub(crate) struct Unavailable;

#[cfg(not(target_os = "macos"))]
impl Platform for Unavailable {
    fn install(&self, _: Responses) -> Option<Rc<dyn Centre>> {
        None
    }
}

/// The production platform: `UNUserNotificationCenter` on macOS, inside a `.app` only
/// (`center::System`); unavailable elsewhere.
pub(crate) fn native() -> Rc<dyn Platform> {
    #[cfg(target_os = "macos")]
    {
        Rc::new(center::System)
    }
    #[cfg(not(target_os = "macos"))]
    {
        Rc::new(Unavailable)
    }
}

/// An error the system's centre gave a call, by its `NSError` domain and code.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct OsError {
    pub(crate) domain: ErrorDomain,
    pub(crate) code: isize,
}

/// The domain of an [`OsError`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(
    all(not(test), not(target_os = "macos")),
    expect(
        dead_code,
        reason = "only a centre makes one, and only macOS has a system centre"
    )
)]
pub(crate) enum ErrorDomain {
    /// `UNErrorDomain`.
    UserNotifications,
    /// Any other domain.
    Other,
}

impl OsError {
    /// `UNErrorCodeNotificationsNotAllowed` in `UNErrorDomain`.
    const NOT_ALLOWED: isize = 1;

    /// What a post the system refused rejects with: `not_allowed` when the system does
    /// not allow this app notifications, `notification_failed` otherwise.
    fn post_refusal(self) -> HostApiError {
        if self.domain == ErrorDomain::UserNotifications && self.code == Self::NOT_ALLOWED {
            HostApiError::NotAllowed
        } else {
            HostApiError::NotificationFailed
        }
    }
}

/// Where the installed centre posts clicks: from any thread, without waiting.
#[derive(Clone)]
pub(crate) struct Responses(async_channel::Sender<NotificationResponse>);

impl Responses {
    /// Queues a click on the notification `id`, posted with `data`, for the sink. A
    /// click whose id fails the id rule is dropped and data that fails the data rule
    /// becomes `None` ([`NotificationResponse::from_os`]); a full queue drops the click.
    #[cfg_attr(
        all(not(test), not(target_os = "macos")),
        expect(
            dead_code,
            reason = "only the macOS centre's delegate offers clicks; elsewhere only tests do"
        )
    )]
    pub(crate) fn offer(&self, id: String, data: Option<String>) {
        if let Some(response) = NotificationResponse::from_os(id, data) {
            // A full queue is the bound working, and the receiver lives as long as the
            // process's slot; either way the click is dropped.
            let _ = self.0.try_send(response);
        }
    }
}

/// Where clicks on this app's notifications go (NTF-1).
///
/// The process calls it on the main thread, once per click, in the order the clicks
/// arrived, outside every render, layout and paint, with a click whose id passed the id
/// rule and whose data passed the data rule or is `None`. Clicks arrive only once a
/// session has made a notification call, which installs the centre. It must return
/// without waiting on the JS thread. The default drops every click.
#[derive(Clone)]
pub struct NotificationResponses(Arc<dyn Fn(NotificationResponse) + Send + Sync>);

impl NotificationResponses {
    /// A sink that calls `deliver` with each click.
    pub fn new(deliver: impl Fn(NotificationResponse) + Send + Sync + 'static) -> Self {
        Self(Arc::new(deliver))
    }
}

impl Default for NotificationResponses {
    fn default() -> Self {
        Self::new(|_| {})
    }
}

impl std::fmt::Debug for NotificationResponses {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("NotificationResponses")
    }
}

/// Whether the process has its centre yet.
enum Installation {
    /// No call has come yet; the platform has not been asked.
    Waiting(Rc<dyn Platform>),
    /// The first call installed it.
    Installed(Rc<dyn Centre>),
    /// The policy is off, or the first call found notifications cannot work here.
    Unavailable,
}

/// The process's notification centre: one per process, outliving every session.
pub(crate) struct Notifications {
    installation: Installation,
    /// Posts and permission calls, process-wide, on the executor's clock since `epoch`.
    limiter: HostApiRateLimiter,
    epoch: Instant,
    follow_ups: FollowUps,
    responses: Responses,
    /// [`crate::Options::remove_delivered_notifications_at_quit`].
    remove_at_quit: bool,
    /// Take second steps and clicks off their queues for as long as the slot exists.
    _follow_up: gpui::Task<()>,
    _delivery: gpui::Task<()>,
}

impl gpui::Global for Notifications {}

/// Makes the process's notification slot without touching the platform: `platform` is
/// asked for the centre at the first call, unless `options`' policy turns notifications
/// off, and clicks go to `options`' sink.
pub(crate) fn create(platform: Rc<dyn Platform>, options: &crate::Options, cx: &mut gpui::App) {
    let responses = options.notification_responses.clone();
    let (follow_ups, steps) = async_channel::bounded::<FollowUp>(FOLLOW_UP_QUEUE);
    let (clicks, clicked) = async_channel::bounded(RESPONSE_QUEUE);
    let follow_up = cx.spawn(async move |cx| {
        while let Ok(step) = steps.recv().await {
            cx.update(|cx| step.run(cx));
        }
    });
    let delivery = cx.spawn(async move |_| {
        while let Ok(response) = clicked.recv().await {
            (responses.0)(response);
        }
    });
    let epoch = cx.background_executor().now();
    cx.set_global(Notifications {
        installation: if options.host_api_policy.notifications {
            Installation::Waiting(platform)
        } else {
            Installation::Unavailable
        },
        limiter: HostApiRateLimiter::new(Duration::ZERO),
        epoch,
        follow_ups: FollowUps(follow_ups),
        responses: Responses(clicks),
        remove_at_quit: options.remove_delivered_notifications_at_quit,
        _follow_up: follow_up,
        _delivery: delivery,
    });
}

impl Notifications {
    /// The installed centre, installing it at the first call; `None` where notifications
    /// are unavailable.
    fn centre(&mut self) -> Option<Rc<dyn Centre>> {
        let centre = match std::mem::replace(&mut self.installation, Installation::Unavailable) {
            Installation::Waiting(platform) => platform.install(self.responses.clone()),
            Installation::Installed(centre) => Some(centre),
            Installation::Unavailable => None,
        };
        if let Some(centre) = &centre {
            self.installation = Installation::Installed(centre.clone());
        }
        centre
    }
}

/// A call admitted to the installed centre.
struct Admitted {
    centre: Rc<dyn Centre>,
    follow_ups: FollowUps,
}

/// Runs one notification call on the main thread and settles its reply, at once or
/// once the system answers, in this order (NTF-1): a stopped session's call
/// reaches nothing; the first call installs the centre; where notifications are
/// unavailable `listen` resolves, `get_permission` resolves `unavailable` and the other
/// ops reject `unavailable`; a post's fields are checked again; a token is taken from
/// the process's post or permission bucket (`listen` takes none); then the op runs. A
/// process with no slot, as in a harness that made none, answers as an unavailable one.
pub(crate) fn execute(pending: Pending, cx: &mut gpui::App) {
    let Pending {
        command,
        stopped,
        complete,
    } = pending;
    match admit(&command, &stopped, cx) {
        Err(refusal) => complete(Err(refusal)),
        Ok(None) => complete(unavailable(command.op())),
        Ok(Some(admitted)) => run(admitted, command, stopped, complete),
    }
}

fn admit(
    command: &NotificationCommand,
    stopped: &AtomicBool,
    cx: &mut gpui::App,
) -> Result<Option<Admitted>, HostApiError> {
    if stopped.load(Ordering::Acquire) {
        return Err(HostApiError::Stopped);
    }
    let now = cx.background_executor().now();
    if !cx.has_global::<Notifications>() {
        return Ok(None);
    }
    let notifications = cx.global_mut::<Notifications>();
    let Some(centre) = notifications.centre() else {
        return Ok(None);
    };
    command.validate()?;
    if let Some(kind) = command.rate_kind() {
        let elapsed = now.saturating_duration_since(notifications.epoch);
        notifications.limiter.admit(kind, elapsed, Ok(()))?;
    }
    Ok(Some(Admitted {
        centre,
        follow_ups: notifications.follow_ups.clone(),
    }))
}

/// The answer to `op` where notifications are unavailable.
fn unavailable(op: NotificationOp) -> Result<NotificationResult, HostApiError> {
    match op {
        NotificationOp::Listen => Ok(NotificationResult::Listening),
        NotificationOp::GetPermission => Ok(NotificationResult::Permission(
            NotificationPermission::Unavailable,
        )),
        NotificationOp::RequestPermission | NotificationOp::Post => Err(HostApiError::Unavailable),
    }
}

fn run(
    Admitted { centre, follow_ups }: Admitted,
    command: NotificationCommand,
    stopped: Arc<AtomicBool>,
    complete: Completion,
) {
    match command {
        NotificationCommand::Listen => complete(Ok(NotificationResult::Listening)),
        NotificationCommand::GetPermission => read_permission(&*centre, complete),
        NotificationCommand::RequestPermission => {
            centre.request_permission(Box::new(move |requested| match requested {
                Ok(()) => follow_ups.offer(FollowUp::Requested(complete)),
                Err(_) => complete(Err(HostApiError::NotificationFailed)),
            }));
        }
        NotificationCommand::Post(request) => {
            let id = request.id.clone().unwrap_or_else(|| centre.new_id());
            let post = Post {
                request,
                id,
                stopped,
                complete,
            };
            centre.permission(Box::new(move |permission| {
                if permission == NotificationPermission::Granted {
                    follow_ups.offer(FollowUp::Add(post));
                } else {
                    (post.complete)(Err(HostApiError::NotAllowed));
                }
            }));
        }
    }
}

fn read_permission(centre: &dyn Centre, complete: Completion) {
    centre.permission(Box::new(move |permission| {
        complete(Ok(NotificationResult::Permission(permission)));
    }));
}

/// A post the system allows, waiting to be added.
struct Post {
    request: NotificationRequest,
    id: String,
    stopped: Arc<AtomicBool>,
    complete: Completion,
}

/// The second step of a call, taken back to the main thread.
enum FollowUp {
    /// A permission request was answered: read what it decided.
    Requested(Completion),
    /// A post found the permission granted: add it.
    Add(Post),
}

impl FollowUp {
    fn refuse(self, refusal: HostApiError) {
        match self {
            Self::Requested(complete) | Self::Add(Post { complete, .. }) => {
                complete(Err(refusal));
            }
        }
    }

    fn run(self, cx: &gpui::App) {
        let centre = match cx
            .try_global::<Notifications>()
            .map(|slot| &slot.installation)
        {
            Some(Installation::Installed(centre)) => centre.clone(),
            _ => unreachable!(
                "a second step comes only from the installed centre of the slot whose task delivers it"
            ),
        };
        match self {
            Self::Requested(complete) => read_permission(&*centre, complete),
            Self::Add(Post {
                request,
                id,
                stopped,
                complete,
            }) => {
                // The session may have stopped while the system read the permission.
                if stopped.load(Ordering::Acquire) {
                    complete(Err(HostApiError::Stopped));
                    return;
                }
                let posted = id.clone();
                centre.add(
                    &request,
                    &id,
                    Box::new(move |added| {
                        complete(
                            added
                                .map(|()| NotificationResult::Posted(posted))
                                .map_err(OsError::post_refusal),
                        );
                    }),
                );
            }
        }
    }
}

/// Where completions post second steps: from any thread, without waiting.
#[derive(Clone)]
struct FollowUps(async_channel::Sender<FollowUp>);

impl FollowUps {
    /// Queues `step` for the main thread, or rejects its call at once: `busy` when the
    /// queue is full, `stopped` once the process's slot is gone.
    fn offer(&self, step: FollowUp) {
        match self.0.try_send(step) {
            Ok(()) => {}
            Err(async_channel::TrySendError::Full(step)) => step.refuse(HostApiError::Busy),
            Err(async_channel::TrySendError::Closed(step)) => step.refuse(HostApiError::Stopped),
        }
    }
}

/// The app is quitting: removes its delivered notifications if the process's options
/// ask for that ([`crate::Options::remove_delivered_notifications_at_quit`]); a process
/// with no slot removes nothing.
pub(crate) fn at_quit(cx: &gpui::App) {
    if cx
        .try_global::<Notifications>()
        .is_some_and(|slot| slot.remove_at_quit)
    {
        remove_all_delivered(cx);
    }
}

/// Removes this app's delivered notifications if this process installed the centre,
/// never installing it (the end of a `dekto dev` run, ntf-6).
pub(crate) fn remove_all_delivered(cx: &gpui::App) {
    if let Some(Installation::Installed(centre)) = cx
        .try_global::<Notifications>()
        .map(|slot| &slot.installation)
    {
        centre.remove_all_delivered();
    }
}
