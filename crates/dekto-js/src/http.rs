//! App `fetch` as the engine sees it: the [`HttpHost`] a request leaves the JS thread
//! through, the [`HttpTicket`] that cancels it, and the [`HttpReply`] that brings its
//! result back through the session's lane.
//!
//! Everything here is engine-neutral owned data: a request is a checked
//! [`HttpRequest`], a result is an [`HttpResponse`] or an [`HttpError`], and a reply is an
//! endpoint any thread can complete. Promise resolvers stay on the JS thread, keyed by
//! the request's token, and never cross threads.

use std::collections::{HashSet, VecDeque};
use std::fmt;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, mpsc::SyncSender};

use dekto_core::http::{HttpError, HttpRequest, HttpResponse, MAX_IN_FLIGHT};

use super::Message;

/// The HTTP client one session's `fetch` submits to, or none.
///
/// [`NativeHttp::default`] has no client: every request is refused `unavailable` before
/// anything is decoded, so an embedder that gives none is unaffected. Clones share one
/// host.
#[derive(Clone, Default)]
pub struct NativeHttp {
    host: Option<Arc<dyn HttpHost>>,
    /// Test builds only: the session also exposes the request primitive the prelude
    /// receives to the bundle, as `__dektoHttpTest`, for the tests of what native refuses
    /// that the prelude never sends.
    #[cfg(test)]
    pub(crate) exposed: bool,
}

impl NativeHttp {
    /// Requests go to `host`.
    #[must_use]
    pub fn new(host: Arc<dyn HttpHost>) -> Self {
        Self {
            host: Some(host),
            #[cfg(test)]
            exposed: false,
        }
    }

    /// Like [`NativeHttp::new`] with `host`, or like [`NativeHttp::default`] for `None`,
    /// and the request primitive reachable from the bundle as `__dektoHttpTest`.
    #[cfg(test)]
    pub(crate) fn exposed(host: Option<Arc<dyn HttpHost>>) -> Self {
        Self {
            host,
            exposed: true,
        }
    }

    /// The host requests are submitted to; `None` refuses them all `unavailable`.
    pub(crate) fn host(&self) -> Option<&Arc<dyn HttpHost>> {
        self.host.as_ref()
    }
}

impl fmt::Debug for NativeHttp {
    /// Says whether a host is present; the host is not shown.
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("NativeHttp")
            .field("available", &self.host.is_some())
            .finish_non_exhaustive()
    }
}

/// Where one session's HTTP requests go: native code, usually a queue with worker threads
/// behind it.
///
/// The JS thread calls [`submit`](Self::submit) while JS waits, so it must return at once:
/// it may hand the request to a queue and must never block on I/O, a full queue or a
/// worker.
pub trait HttpHost: Send + Sync {
    /// Takes `request`, already admitted and checked, and its `reply`. The client
    /// completes `reply` from any thread, once; a reply dropped without completion
    /// completes as `crashed`. The returned ticket cancels the request.
    ///
    /// # Errors
    ///
    /// [`HttpBusy`] holding `reply`, unchanged, when the client cannot take another
    /// request now; JS then refuses the request `busy` and the reply is never delivered.
    fn submit(
        &self,
        request: HttpRequest,
        reply: HttpReply,
    ) -> Result<Box<dyn HttpTicket>, HttpBusy>;
}

/// Cancels one submitted request.
///
/// JS cancels a request it no longer waits for (an abort) and every request of a session
/// that ends. Once [`cancel`](Self::cancel) is called, nothing the request's reply
/// delivers reaches JS.
pub trait HttpTicket: Send {
    /// Asks the client to stop the request: a queued one never starts, a running one stops
    /// as soon as the client can interrupt it. It is idempotent, may be called after the
    /// reply completed, and never blocks on I/O: the JS thread calls it.
    fn cancel(&self);
}

/// The reply an [`HttpHost`] hands back with a refusal, for JS to disarm.
#[derive(Debug)]
pub struct HttpBusy(pub HttpReply);

/// One request's token, unique within its session and never reused. JS holds it as a
/// number, so it stays a safe integer: at most 2^53 − 1.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct HttpToken(u64);

impl HttpToken {
    pub(crate) const FIRST: Self = Self(1);

    /// The largest token, `Number.MAX_SAFE_INTEGER`.
    pub(crate) const LAST: Self = Self((1 << 53) - 1);

    /// The next token, or `None` once tokens cannot advance past [`HttpToken::LAST`].
    pub(crate) fn next(self) -> Option<Self> {
        (self.0 < Self::LAST.0).then_some(Self(self.0 + 1))
    }

    /// The token JS holds as `number`, when it is one this session could have given out.
    pub(crate) fn from_number(number: f64) -> Option<Self> {
        if number.fract() != 0.0 || !(1.0..=9_007_199_254_740_991.0).contains(&number) {
            return None;
        }
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "an integral number in 1..=2^53-1 converts exactly"
        )]
        Some(Self(number as u64))
    }

    /// The token as the JS number it is given out as; exact, since it is at most 2^53 − 1.
    pub(crate) fn number(self) -> f64 {
        #[expect(
            clippy::cast_precision_loss,
            reason = "a token is at most 2^53 - 1, which a double holds exactly"
        )]
        let number = self.0 as f64;
        number
    }
}

/// A completed request as JS takes it: the result, and the lease that holds the client's
/// accounting for the response's bytes until JS has copied them.
pub(crate) struct Completion {
    pub(crate) token: HttpToken,
    pub(crate) result: Result<HttpResponse, HttpError>,
    /// Dropped after the body is copied into the engine heap, or when the completion is
    /// dropped instead.
    pub(crate) lease: Box<dyn Send>,
}

/// The completion endpoint of one request. Completing it never waits for JS: the result
/// waits in its session's lane until JS takes it in a later native turn.
///
/// It completes exactly once: [`complete`](Self::complete) takes it by value, and dropping
/// it uncompleted completes it as `crashed`, so no request stays pending in JS because its
/// endpoint was lost. A completion for a request JS cancelled, or for a session that has
/// ended, is dropped at once, lease included.
pub struct HttpReply {
    lane: Arc<HttpLane>,
    token: HttpToken,
    /// False once completed or disarmed, so `Drop` posts nothing.
    armed: bool,
}

impl HttpReply {
    pub(crate) fn new(lane: Arc<HttpLane>, token: HttpToken) -> Self {
        Self {
            lane,
            token,
            armed: true,
        }
    }

    /// Completes the request with `result`. `lease` is the client's hold on the response's
    /// bytes: it is dropped once JS has copied the body into the engine heap, or as soon
    /// as the completion is dropped (the request was cancelled or the session ended). A
    /// client that accounts for nothing passes `Box::new(())`.
    pub fn complete(mut self, result: Result<HttpResponse, HttpError>, lease: Box<dyn Send>) {
        self.armed = false;
        self.lane.complete(Completion {
            token: self.token,
            result,
            lease,
        });
    }

    /// Drops the endpoint without completing it, for a request JS never admitted.
    pub(crate) fn disarm(mut self) {
        self.armed = false;
    }
}

impl Drop for HttpReply {
    fn drop(&mut self) {
        if self.armed {
            self.lane.complete(Completion {
                token: self.token,
                result: Err(HttpError::Crashed),
                lease: Box::new(()),
            });
        }
    }
}

impl fmt::Debug for HttpReply {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("HttpReply")
            .field("token", &self.token)
            .finish_non_exhaustive()
    }
}

/// One session's HTTP completions, in the order they arrived, until JS takes them.
///
/// It holds at most [`MAX_IN_FLIGHT`] entries: a request is `waiting` from admission until
/// its reply completes, then `ready` until JS takes it, and JS admits at most that many at
/// a time. A request JS forgets (it cancelled it, or the host refused it) leaves both at
/// once, so a completion that arrives for it later is dropped instead of queued: a bundle
/// that sends and cancels in a loop cannot grow the lane.
#[derive(Default)]
pub(crate) struct HttpLane(Mutex<LaneState>);

#[derive(Default)]
struct LaneState {
    /// Admitted requests whose reply has not completed.
    waiting: HashSet<HttpToken>,
    ready: VecDeque<Completion>,
    /// The session ended: what waits is dropped, and so is every later completion.
    closed: bool,
    /// Wakes the runtime the lane belongs to, once it is spawned.
    wake: Option<SyncSender<Message>>,
}

impl HttpLane {
    /// Lets later completions wake the runtime behind `wake`.
    pub(crate) fn connect(&self, wake: &SyncSender<Message>) {
        let mut state = self.lock();
        if !state.closed {
            state.wake = Some(wake.clone());
        }
    }

    /// Expects one completion for `token`. False, changing nothing, once the lane is
    /// closed: the session has ended and nothing may be submitted.
    pub(crate) fn admit(&self, token: HttpToken) -> bool {
        let mut state = self.lock();
        if state.closed {
            return false;
        }
        debug_assert!(
            state.waiting.len() + state.ready.len() < MAX_IN_FLIGHT,
            "JS admits at most MAX_IN_FLIGHT requests"
        );
        let inserted = state.waiting.insert(token);
        debug_assert!(inserted, "tokens are never reused");
        true
    }

    fn complete(&self, completion: Completion) {
        let (wake, dropped) = {
            let mut state = self.lock();
            if !state.closed && state.waiting.remove(&completion.token) {
                state.ready.push_back(completion);
                (state.wake.clone(), None)
            } else {
                (None, Some(completion))
            }
        };
        // A dropped body may be large and a lease may run client code; both go after the
        // lock is released.
        drop(dropped);
        if let Some(wake) = wake {
            // Full means a wake is already pending, and JS looks at the lane again.
            let _ = wake.try_send(Message::Wake);
        }
    }

    /// Stops expecting `token`'s completion: a later one is dropped, and one already
    /// waiting is handed back for the caller to drop outside the lock.
    pub(crate) fn forget(&self, token: HttpToken) -> Option<Completion> {
        let mut state = self.lock();
        if state.waiting.remove(&token) {
            return None;
        }
        // At most MAX_IN_FLIGHT entries to scan.
        let position = state
            .ready
            .iter()
            .position(|completion| completion.token == token)?;
        state.ready.remove(position)
    }

    /// The oldest completion JS has not taken.
    pub(crate) fn take(&self) -> Option<Completion> {
        self.lock().ready.pop_front()
    }

    pub(crate) fn ready(&self) -> bool {
        !self.lock().ready.is_empty()
    }

    /// Ends the session's lane: what waits is dropped, and so is every later completion.
    pub(crate) fn close(&self) {
        let ready = {
            let mut state = self.lock();
            state.closed = true;
            state.wake = None;
            state.waiting.clear();
            std::mem::take(&mut state.ready)
        };
        drop(ready);
    }

    /// Every critical section is one set or queue operation, or a flag write, so a panic
    /// elsewhere while the lock was held cannot leave the state half written.
    fn lock(&self) -> MutexGuard<'_, LaneState> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[cfg(test)]
pub(crate) mod tests;
