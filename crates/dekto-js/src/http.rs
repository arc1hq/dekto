//! App `fetch` as the engine sees it: the [`HttpHost`] a request leaves the JS thread
//! through, the [`HttpTicket`] that cancels it, and the [`HttpReply`] that brings its
//! result back through the session's lane.
//!
//! Everything here is engine-neutral owned data: a request is a checked
//! [`HttpRequest`], a result is an [`HttpResponse`] or an [`HttpError`], and a reply is an
//! endpoint any thread can complete. Promise resolvers stay on the JS thread, keyed by
//! the request's token, and never cross threads.

use std::collections::HashSet;
use std::fmt;
use std::sync::Arc;

use dekto_core::http::{HttpError, HttpRequest, HttpResponse, MAX_IN_FLIGHT};

use crate::lane::{self, Armed, Crash, Ledger};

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

impl Crash for Completion {
    type Token = HttpToken;

    fn crashed(token: HttpToken) -> Self {
        Self {
            token,
            result: Err(HttpError::Crashed),
            lease: Box::new(()),
        }
    }
}

/// The completion endpoint of one request. Completing it never waits for JS: the result
/// waits in its session's lane until JS takes it in a later native turn.
///
/// It completes exactly once: [`complete`](Self::complete) takes it by value, and dropping
/// it uncompleted completes it as `crashed`, so no request stays pending in JS because its
/// endpoint was lost. A completion for a request JS cancelled, or for a session that has
/// ended, is dropped at once, lease included.
pub struct HttpReply(Armed<Completion, Waiting>);

impl HttpReply {
    pub(crate) fn new(lane: Arc<HttpLane>, token: HttpToken) -> Self {
        Self(Armed::new(lane, token))
    }

    /// Completes the request with `result`. `lease` is the client's hold on the response's
    /// bytes: it is dropped once JS has copied the body into the engine heap, or as soon
    /// as the completion is dropped (the request was cancelled or the session ended). A
    /// client that accounts for nothing passes `Box::new(())`.
    pub fn complete(self, result: Result<HttpResponse, HttpError>, lease: Box<dyn Send>) {
        self.0.complete(|token| Completion {
            token,
            result,
            lease,
        });
    }

    /// Drops the endpoint without completing it, for a request JS never admitted.
    pub(crate) fn disarm(self) {
        self.0.disarm();
    }
}

impl fmt::Debug for HttpReply {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("HttpReply")
            .field("token", &self.0.token())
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
pub(crate) type HttpLane = lane::Lane<Completion, Waiting>;

/// Admitted requests whose reply has not completed. The lane queues a completion only for
/// a token in this set, and removes the token as it queues it.
#[derive(Default)]
pub(crate) struct Waiting(HashSet<HttpToken>);

/// The ledger's refusal: the completion's request is not waiting, because JS forgot it.
#[derive(Debug)]
pub(crate) struct NotWaiting;

impl Ledger<Completion> for Waiting {
    type Refusal = NotWaiting;

    fn admit(&mut self, completion: &Completion) -> Result<(), NotWaiting> {
        if self.0.remove(&completion.token) {
            Ok(())
        } else {
            Err(NotWaiting)
        }
    }

    fn taken(&mut self, _: &Completion) {}
}

impl HttpLane {
    /// Expects one completion for `token`. False, changing nothing, once the lane is
    /// closed: the session has ended and nothing may be submitted.
    pub(crate) fn admit(&self, token: HttpToken) -> bool {
        self.with_open(|waiting, ready| {
            debug_assert!(
                waiting.0.len() + ready.len() < MAX_IN_FLIGHT,
                "JS admits at most MAX_IN_FLIGHT requests"
            );
            let inserted = waiting.0.insert(token);
            debug_assert!(inserted, "tokens are never reused");
        })
        .is_some()
    }

    /// Stops expecting `token`'s completion: a later one is dropped, and one already
    /// waiting is handed back for the caller to drop outside the lock.
    pub(crate) fn forget(&self, token: HttpToken) -> Option<Completion> {
        self.with_open(|waiting, ready| {
            if waiting.0.remove(&token) {
                return None;
            }
            // At most MAX_IN_FLIGHT entries to scan. `Waiting` records nothing on a take,
            // so removing a ready completion needs no ledger update.
            let position = ready
                .iter()
                .position(|completion| completion.token == token)?;
            ready.remove(position)
        })
        .flatten()
    }
}

#[cfg(test)]
pub(crate) mod tests;
