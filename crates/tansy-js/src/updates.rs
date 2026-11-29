//! The update status of one session (host interface 4): what it runs, the package the next
//! launch tries and the state of this launch's update source check. Native fills a feed
//! before the bundle runs and replaces its status later; JS reads it from a cache through
//! `__tansy.getUpdates()` and hears each change through `__tansy.listenUpdates`. JS asks
//! native to try the pending package now through `__tansy.applyUpdate()`, which only asks:
//! native decides on a thread of its own.
use super::{Arc, Error, Message, Mutex, SyncSender};
use std::{
    fmt,
    sync::{MutexGuard, PoisonError},
};

/// The largest sequence a status carries: a JS number holds every integer up to it
/// exactly (`Number.MAX_SAFE_INTEGER`). `tansy build` and `tansy publish` keep sequences
/// within it.
pub const MAX_STATUS_SEQUENCE: u64 = (1 << 53) - 1;

/// Where the package a session runs comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PackageKind {
    /// The bundle the runner was given: the embedded update package, or a plain bundle
    /// when the runner has no update settings.
    Embedded,
    /// A package from the update store.
    Stored,
}

/// The package a session runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RunningPackage {
    /// Where it comes from.
    pub kind: PackageKind,
    /// Its signed sequence; 0 for a plain bundle.
    pub sequence: u64,
    /// Whether it is a trial still being judged.
    pub trial: bool,
}

/// This launch's check of the update source.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UpdateCheck {
    /// No check: no source, a trial launch, an unavailable store or no update settings.
    None,
    /// The check is running.
    Checking,
    /// The check installed a package, which the next launch tries.
    Installed,
    /// The source has nothing newer than this runner has.
    NothingNewer,
    /// The check could not install anything; the store is unchanged.
    Failed,
}

/// A session's update status. Every sequence in it is at most [`MAX_STATUS_SEQUENCE`],
/// which [`UpdateStatus::new`] checks, so JS sees each one exactly.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UpdateStatus {
    running: RunningPackage,
    pending: Option<u64>,
    check: UpdateCheck,
}

/// Why a status cannot reach JS.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum UpdateStatusError {
    /// A sequence above [`MAX_STATUS_SEQUENCE`], which a JS number cannot hold exactly.
    #[error("sequence {0} is above 2^53 - 1, which a JS number cannot hold exactly")]
    Sequence(u64),
}

impl UpdateStatus {
    /// The status of a runner without update settings: the plain bundle it was given, as
    /// embedded package 0, below every sequence `tansy build` writes; nothing pending, no
    /// check.
    pub const OFF: Self = Self {
        running: RunningPackage {
            kind: PackageKind::Embedded,
            sequence: 0,
            trial: false,
        },
        pending: None,
        check: UpdateCheck::None,
    };

    /// A status running `running`, with `pending` the installed package the next launch
    /// tries.
    ///
    /// # Errors
    /// Returns [`UpdateStatusError::Sequence`] for a sequence above
    /// [`MAX_STATUS_SEQUENCE`].
    pub fn new(
        running: RunningPackage,
        pending: Option<u64>,
        check: UpdateCheck,
    ) -> Result<Self, UpdateStatusError> {
        for sequence in std::iter::once(running.sequence).chain(pending) {
            if sequence > MAX_STATUS_SEQUENCE {
                return Err(UpdateStatusError::Sequence(sequence));
            }
        }
        Ok(Self {
            running,
            pending,
            check,
        })
    }

    /// The package the session runs.
    #[must_use]
    pub fn running(&self) -> RunningPackage {
        self.running
    }

    /// The installed package the next launch tries, if any.
    #[must_use]
    pub fn pending(&self) -> Option<u64> {
        self.pending
    }

    /// This launch's check of the update source.
    #[must_use]
    pub fn check(&self) -> UpdateCheck {
        self.check
    }
}

impl Default for UpdateStatus {
    fn default() -> Self {
        Self::OFF
    }
}

/// What native does when a session's JS asks to try the pending package now.
pub trait Apply: Send + Sync {
    /// Asks for the installed package `pending` to be tried now, in a session whose
    /// newest status has `check`, and returns whether the request was taken. Called on the
    /// JS thread, so it never waits: it only hands the request to a thread that decides.
    fn request(&self, pending: u64, check: UpdateCheck) -> bool;
}

/// One session's update status, shared between the native code that posts it and the JS
/// thread that reads it. Clones share one feed; give each runtime its own. Posting never
/// waits for JS: the feed keeps the newest status, and JS takes it in a later native turn.
#[derive(Clone, Debug, Default)]
pub struct UpdateFeed(Arc<Mutex<Feed>>);

#[derive(Debug, Default)]
struct Feed {
    latest: UpdateStatus,
    /// `latest` is newer than what JS last took.
    pending: bool,
    /// The runtime stopped: nothing more reaches JS.
    closed: bool,
    /// Wakes the runtime the feed was given to, once it is spawned.
    wake: Option<SyncSender<Message>>,
    /// Takes the session's request to try the pending package now; without it, every
    /// request is refused.
    apply: Option<Applier>,
}

#[derive(Clone)]
struct Applier(Arc<dyn Apply>);

impl fmt::Debug for Applier {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("Applier")
    }
}

impl UpdateFeed {
    /// A feed whose status starts as `initial`.
    #[must_use]
    pub fn new(initial: UpdateStatus) -> Self {
        Self(Arc::new(Mutex::new(Feed {
            latest: initial,
            ..Feed::default()
        })))
    }

    /// A feed whose status starts as `initial`, and whose session's requests to try the
    /// pending package now go to `apply`.
    #[must_use]
    pub fn applying(initial: UpdateStatus, apply: Arc<dyn Apply>) -> Self {
        Self(Arc::new(Mutex::new(Feed {
            latest: initial,
            apply: Some(Applier(apply)),
            ..Feed::default()
        })))
    }

    /// The session's JS asks to try the pending package now. Refused, without asking
    /// native, unless the newest status names a pending package, runs no trial and has no
    /// check running, and the feed has somewhere to send the request; otherwise the
    /// feed's [`Apply`] decides. Never waits: the lock is not held while it is asked.
    pub(super) fn request_apply(&self) -> bool {
        let (apply, pending, check) = {
            let feed = self.lock();
            let status = feed.latest;
            match (&feed.apply, status.pending) {
                (Some(apply), Some(pending))
                    if !feed.closed
                        && !status.running.trial
                        && status.check != UpdateCheck::Checking =>
                {
                    (apply.clone(), pending, status.check)
                }
                _ => return false,
            }
        };
        apply.0.request(pending, check)
    }

    /// Replaces the status. A status equal to the newest is ignored, so JS hears at most
    /// one change per different status. Before the runtime has read its initial status,
    /// the new one becomes that initial status instead of a change.
    ///
    /// # Errors
    /// Returns [`Error::Stopped`] once the runtime has stopped or shut down.
    pub fn post(&self, status: UpdateStatus) -> Result<(), Error> {
        let wake = {
            let mut feed = self.lock();
            if feed.closed {
                return Err(Error::Stopped);
            }
            if feed.latest == status {
                return Ok(());
            }
            feed.latest = status;
            feed.pending = true;
            feed.wake.clone()
        };
        if let Some(wake) = wake {
            // Full means a wake is already pending, and JS looks at the feed again.
            let _ = wake.try_send(Message::Wake);
        }
        Ok(())
    }

    /// The newest status, as JS has it.
    #[must_use]
    pub fn status(&self) -> UpdateStatus {
        self.lock().latest
    }

    /// Lets later posts wake the runtime behind `wake`.
    pub(super) fn connect(&self, wake: &SyncSender<Message>) {
        let mut feed = self.lock();
        if !feed.closed {
            feed.wake = Some(wake.clone());
        }
    }

    /// The status JS starts with, read before the bundle runs: a status posted before now
    /// is part of it, not a change.
    pub(super) fn initial(&self) -> UpdateStatus {
        let mut feed = self.lock();
        feed.pending = false;
        feed.latest
    }

    /// The newest status, once per post JS has not taken yet.
    pub(super) fn take(&self) -> Option<UpdateStatus> {
        let mut feed = self.lock();
        (!feed.closed && std::mem::take(&mut feed.pending)).then_some(feed.latest)
    }

    pub(super) fn pending(&self) -> bool {
        let feed = self.lock();
        !feed.closed && feed.pending
    }

    /// Ends delivery: later posts return [`Error::Stopped`].
    pub(super) fn close(&self) {
        let mut feed = self.lock();
        feed.closed = true;
        feed.pending = false;
        feed.wake = None;
    }

    /// The status is plain `Copy` data written whole, so a panic elsewhere while the lock
    /// was held cannot leave it half written.
    fn lock(&self) -> MutexGuard<'_, Feed> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}
