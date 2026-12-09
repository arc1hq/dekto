//! System notifications (host interface 9, NTF-1): the [`NotificationReply`] a
//! `__dekto.notifications` call's result comes back through, and the
//! [`NotificationResponses`] endpoint clicks reach a session through.
//!
//! Both are engine-neutral owned data on a session's lanes ([`crate::lane`]): any thread
//! completes a reply or posts a click without waiting for JS, and JS takes each in a
//! later native turn. Promise resolvers stay on the JS thread, keyed by the call's token,
//! and never cross threads.

use std::fmt;
use std::sync::Arc;

use dekto_core::{
    HostApiError, HostApiReplyError, MAX_QUEUED_NOTIFICATION_RESPONSES, NotificationOp,
    NotificationResponse, NotificationResult,
};

use crate::lane::{self, Armed, Crash, Ledger, Unqueued};

/// A notification call's token, unique within its session and never reused.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct CallId(u64);

impl CallId {
    pub(crate) const FIRST: Self = Self(1);

    /// The next token, or `None` once tokens cannot advance without wrapping.
    pub(crate) fn next(self) -> Option<Self> {
        self.0.checked_add(1).map(Self)
    }
}

/// One completed call, as JS takes it.
#[derive(Debug)]
pub(crate) struct Completion {
    pub(crate) id: CallId,
    pub(crate) outcome: Result<NotificationResult, HostApiError>,
}

impl Crash for Completion {
    type Token = CallId;

    /// A reply dropped uncompleted: native never answered, which JS sees as the
    /// notification service failing.
    fn crashed(id: CallId) -> Self {
        Self {
            id,
            outcome: Err(HostApiError::NotificationFailed),
        }
    }
}

/// Completions pass uncounted: each admitted call has one reply, which completes at most
/// once, and JS admits at most
/// [`MAX_PENDING_NOTIFICATION_REQUESTS`](dekto_core::MAX_PENDING_NOTIFICATION_REQUESTS)
/// calls at a time.
#[derive(Default)]
pub(crate) struct Uncounted;

impl Ledger<Completion> for Uncounted {
    type Refusal = std::convert::Infallible;

    fn admit(&mut self, _: &Completion) -> Result<(), Self::Refusal> {
        Ok(())
    }

    fn taken(&mut self, _: &Completion) {}
}

/// One session's notification completions, in the order they were completed, until JS
/// takes them.
pub(crate) type ReplyLane = lane::Lane<Completion, Uncounted>;

/// The completion endpoint of one notification call. Any thread may complete it, and
/// completing never waits for JS: the result waits in its session's queue until JS takes
/// it in a later native turn.
///
/// It completes exactly once: [`complete`](Self::complete) takes it by value, and
/// dropping it uncompleted rejects the call `notification_failed`. So a lost endpoint
/// never leaves JS waiting, nor holds one of the session's
/// [`MAX_PENDING_NOTIFICATION_REQUESTS`](dekto_core::MAX_PENDING_NOTIFICATION_REQUESTS)
/// slots for good. A completion for a session that has ended is dropped.
pub struct NotificationReply {
    armed: Armed<Completion, Uncounted>,
    op: NotificationOp,
}

impl NotificationReply {
    pub(crate) fn new(lane: Arc<ReplyLane>, id: CallId, op: NotificationOp) -> Self {
        Self {
            armed: Armed::new(lane, id),
            op,
        }
    }

    /// The op of the call this endpoint answers.
    #[must_use]
    pub fn op(&self) -> NotificationOp {
        self.op
    }

    /// Completes the call: `Ok` resolves it with the result's value, `Err` rejects it
    /// with the error's code. The result is checked against the call's op with
    /// [`NotificationResult::validate`] on the completing thread first.
    ///
    /// # Errors
    ///
    /// The [`HostApiReplyError`] of a result that does not answer the call's op (`Kind`)
    /// or posts an id over `MAX_NOTIFICATION_ID_BYTES` (`TooLarge`): native broke its
    /// contract, and JS sees the call rejected `notification_failed`. The endpoint is
    /// consumed either way.
    pub fn complete(
        self,
        result: Result<NotificationResult, HostApiError>,
    ) -> Result<(), HostApiReplyError> {
        let checked = match &result {
            Ok(value) => value.validate(self.op),
            Err(_) => Ok(()),
        };
        let outcome = match checked {
            Ok(()) => result,
            Err(_) => Err(HostApiError::NotificationFailed),
        };
        self.armed.complete(|id| Completion { id, outcome });
        checked
    }
}

impl fmt::Debug for NotificationReply {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("NotificationReply")
            .field("id", &self.armed.token())
            .field("op", &self.op)
            .finish_non_exhaustive()
    }
}

/// The clicks a response lane holds, at most [`MAX_QUEUED_NOTIFICATION_RESPONSES`].
#[derive(Default)]
pub(crate) struct ResponseCap {
    queued: usize,
}

impl Ledger<NotificationResponse> for ResponseCap {
    /// Only [`NotificationResponseError::Full`]: the lane itself reports a closed
    /// session.
    type Refusal = NotificationResponseError;

    fn admit(&mut self, _: &NotificationResponse) -> Result<(), Self::Refusal> {
        if self.queued == MAX_QUEUED_NOTIFICATION_RESPONSES {
            return Err(NotificationResponseError::Full);
        }
        self.queued += 1;
        Ok(())
    }

    fn taken(&mut self, _: &NotificationResponse) {
        debug_assert!(self.queued > 0, "only an admitted response is taken");
        self.queued -= 1;
    }
}

/// One session's clicks, in the order they were posted, until JS takes them.
pub(crate) type ResponseLane = lane::Lane<NotificationResponse, ResponseCap>;

/// Why [`NotificationResponses::post`] dropped a click.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum NotificationResponseError {
    /// The session's runtime has stopped: a fatal, a shutdown or the end of its run.
    #[error("no session receives notification responses")]
    NoSession,
    /// The session holds [`MAX_QUEUED_NOTIFICATION_RESPONSES`] clicks JS has not taken.
    #[error("the session's notification responses are full")]
    Full,
}

/// Where clicks on this app's notifications reach one session. Clones share its queue.
///
/// [`post`](Self::post) never waits for JS: it holds the queue's lock only to check the
/// cap and push the click, then wakes JS, which calls the listener `listenNotifications`
/// set in a later native turn. A click taken while no listener is set is dropped, so an
/// app that never listens cannot fill the queue.
#[derive(Clone)]
pub struct NotificationResponses(pub(crate) Arc<ResponseLane>);

impl NotificationResponses {
    /// Queues `response` for the session's JS.
    ///
    /// # Errors
    ///
    /// [`NotificationResponseError::NoSession`] once the session's runtime has stopped,
    /// and [`NotificationResponseError::Full`] while it holds
    /// [`MAX_QUEUED_NOTIFICATION_RESPONSES`] clicks; the click is dropped.
    pub fn post(&self, response: NotificationResponse) -> Result<(), NotificationResponseError> {
        match self.0.offer(response) {
            Ok(()) => Ok(()),
            Err(Unqueued::Closed(_)) => Err(NotificationResponseError::NoSession),
            Err(Unqueued::Refused(_, error)) => Err(error),
        }
    }
}

impl fmt::Debug for NotificationResponses {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("NotificationResponses")
            .finish_non_exhaustive()
    }
}
