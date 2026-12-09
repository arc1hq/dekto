//! The process's system notifications as the runner wires them (NTF-1): where clicks on
//! the app's notifications go, and the one line that says why this process cannot post
//! any.
use dekto_core::{HostApiError, NotificationPermission, NotificationResponse, NotificationResult};
use dekto_js::NotificationResponseError;
use std::{
    io::Write,
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
};

/// What a process says, once, the first time a call finds notifications unavailable: why,
/// and what to do about it.
pub(crate) const UNAVAILABLE: &str = "notifications are unavailable: this runner is not \
     inside a .app with a bundle identifier; they work in a packaged app (dekto package), and \
     under dekto dev when package.json sets \"dekto\".app";

/// Receives the text of the `[notifications]` line, without the prefix: [`stderr`] outside
/// tests. Called on whichever thread completed the call: the main thread or one of the
/// system's.
pub(crate) type Say = Arc<dyn Fn(&str) + Send + Sync>;

/// Prints the line on stderr as `[notifications] <text>`. A stderr nobody reads any more
/// loses the line; it never ends the process.
pub(crate) fn stderr() -> Say {
    Arc::new(|text| {
        let _ = writeln!(std::io::stderr(), "[notifications] {text}");
    })
}

/// The process's notifications: one per process, shared by every session, outliving each.
pub(crate) struct AppNotifications {
    target: Arc<Target>,
    /// Whether [`UNAVAILABLE`] was said.
    told: AtomicBool,
    say: Say,
}

impl AppNotifications {
    /// Clicks refused as no session until the first [`AppNotifications::route`], and the
    /// line said through `say`.
    pub(crate) fn new(say: Say) -> Self {
        Self {
            target: Arc::default(),
            told: AtomicBool::new(false),
            say,
        }
    }

    /// The window's sink for clicks: each goes to the session [`AppNotifications::route`]
    /// named last, without waiting for its JS.
    pub(crate) fn responses(&self) -> dekto_gpui::NotificationResponses {
        let target = self.target.clone();
        dekto_gpui::NotificationResponses::new(move |response| {
            // No session, or one whose JS has not taken the clicks queued before: the
            // click is dropped, as a module event is.
            let _ = target.post(response);
        })
    }

    /// Sends later clicks to `responses`, a session's whose JS runs, or with `None` refuses
    /// them as no session. A click posted before this call went to the previous target.
    pub(crate) fn route(&self, responses: Option<dekto_js::NotificationResponses>) {
        self.target.route(responses);
    }

    /// Posts a click as the window's sink does.
    #[cfg(test)]
    pub(crate) fn post(
        &self,
        response: NotificationResponse,
    ) -> Result<(), NotificationResponseError> {
        self.target.post(response)
    }

    /// Notes the answer to one notification call: the first that says notifications are
    /// unavailable in this process says [`UNAVAILABLE`]; every later one says nothing.
    /// `listen` resolves either way, so it never says it.
    pub(crate) fn answered(&self, result: &Result<NotificationResult, HostApiError>) {
        let unavailable = matches!(
            result,
            Ok(NotificationResult::Permission(
                NotificationPermission::Unavailable
            )) | Err(HostApiError::Unavailable)
        );
        if unavailable && !self.told.swap(true, Ordering::AcqRel) {
            (self.say)(UNAVAILABLE);
        }
    }
}

/// The session clicks go to: the one whose JS runs, if any.
#[derive(Default)]
struct Target(Mutex<Option<dekto_js::NotificationResponses>>);

impl Target {
    fn route(&self, responses: Option<dekto_js::NotificationResponses>) {
        let replaced = std::mem::replace(&mut *self.lock(), responses);
        drop(replaced);
    }

    /// Never waits for JS: the target's lock is held while the session's lane takes the
    /// click, which holds its own lock only to push it.
    fn post(&self, response: NotificationResponse) -> Result<(), NotificationResponseError> {
        match &*self.lock() {
            Some(responses) => responses.post(response),
            None => Err(NotificationResponseError::NoSession),
        }
    }

    /// The only critical sections replace the target or post one click through it, so a
    /// panic elsewhere while the lock was held cannot leave it half written.
    fn lock(&self) -> MutexGuard<'_, Option<dekto_js::NotificationResponses>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}
