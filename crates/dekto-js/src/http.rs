//! App `fetch` as the engine sees it: the [`HttpHost`] a request leaves the JS thread
//! through, the [`HttpTicket`] that asks for its response's body and cancels it, and the
//! [`HttpReply`] and [`HttpBody`] that bring the response back through the session's lane,
//! its head first and then its body in parts.
//!
//! Everything here is engine-neutral owned data: a request is a checked
//! [`HttpRequest`], a response is an [`HttpHead`] and [`BodyPart`]s or an [`HttpError`], and
//! a reply is an endpoint any thread can use. Promise resolvers stay on the JS thread, keyed
//! by the request's token, and never cross threads.

use std::collections::HashMap;
use std::fmt;
use std::sync::Arc;

use dekto_core::http::{BodyDemand, BodyPart, HttpError, HttpHead, HttpRequest, MAX_IN_FLIGHT};

use crate::lane::{self, Armed, Crash, Ledger, Unqueued};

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
    /// Takes `request`, already admitted and checked, and its `reply`. From any thread the
    /// client gives `reply` the response's head or a failure, once; a reply dropped without
    /// either fails `crashed`. The returned ticket asks for the body and cancels the request.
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

/// Reads and cancels one submitted request. The JS thread calls it while JS waits, so
/// neither method may block on I/O.
pub trait HttpTicket: Send + Sync {
    /// Asks the client to stop the request: a queued one never starts, a running one stops
    /// as soon as the client can interrupt it, its body included. JS cancels a request it no
    /// longer waits for (an abort), a response it let go of before its body ended, and every
    /// request of a session that ends. After the call nothing the request's endpoint delivers
    /// reaches JS. It is idempotent, and may come after the body ended.
    fn cancel(&self);

    /// Asks for bytes of the response's body, which come through its [`HttpBody`]: the next
    /// ones, or everything not yet delivered, in one last part. Exactly one part or failure
    /// answers an ask, from any thread and also from inside this call, unless the request is
    /// cancelled first.
    ///
    /// The engine asks only once JS has taken the head, never while an earlier ask waits for
    /// its answer or the answer for JS, and never for everything after it asked for the next
    /// bytes. An ask can cross the body's ending, delivered before anything was asked or by a
    /// dropped endpoint, which then answers it: a client whose body is over ignores it.
    fn read(&self, demand: BodyDemand);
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

/// What a client delivers for one request, as JS takes it.
pub(crate) struct Arrival {
    pub(crate) token: HttpToken,
    pub(crate) piece: Piece,
}

/// One piece of a response.
pub(crate) enum Piece {
    /// Everything but the body.
    Head(HttpHead),
    /// The body's next bytes, the last ones if the part says so.
    Part {
        part: BodyPart,
        /// The client's accounting for the bytes. Dropped after they are copied into the
        /// engine heap, or when the piece is dropped instead.
        lease: Box<dyn Send>,
    },
    /// The request failed, or its body did. Nothing follows.
    Failure(HttpError),
}

impl Piece {
    /// Whether nothing follows it.
    fn is_last(&self) -> bool {
        match self {
            Self::Head(_) => false,
            Self::Part { part, .. } => part.end,
            Self::Failure(_) => true,
        }
    }
}

impl Crash for Arrival {
    type Token = HttpToken;

    fn crashed(token: HttpToken) -> Self {
        Self {
            token,
            piece: Piece::Failure(HttpError::Crashed),
        }
    }
}

/// The endpoint one request's response starts at: its head, or the failure of a request that
/// never had one. Using it never waits for JS: what it delivers waits in the session's lane
/// until JS takes it in a later native turn.
///
/// Both methods take it by value, and dropping it unused fails the request `crashed`, so no
/// request stays pending in JS because its endpoint was lost. What is delivered for a request
/// JS cancelled, or for a session that has ended, is dropped at once.
pub struct HttpReply(Armed<Arrival, Expected>);

impl HttpReply {
    pub(crate) fn new(lane: Arc<HttpLane>, token: HttpToken) -> Self {
        Self(Armed::new(lane, token))
    }

    /// Fails the request before it had a response.
    pub fn fail(self, error: HttpError) {
        self.0.complete(|token| Arrival {
            token,
            piece: Piece::Failure(error),
        });
    }

    /// Delivers the response's head and returns the endpoint of its body. A response without
    /// a body still ends with an empty last part.
    #[must_use = "dropping the body's endpoint fails the body `crashed`"]
    pub fn head(self, head: HttpHead) -> HttpBody {
        // Refused only when JS no longer waits for the request, and then so is all of its body.
        let _ = self.0.offer(|token| Arrival {
            token,
            piece: Piece::Head(head),
        });
        HttpBody(Some(self.0))
    }

    /// Drops the endpoint without using it, for a request JS never admitted.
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

/// The endpoint of one response's body, on the same terms as its [`HttpReply`]. Dropping it
/// before the body's last part or failure fails the body `crashed`, behind a part that still
/// waits for JS.
///
/// A client delivers a part or a failure for each [`HttpTicket::read`]. If the body is over
/// before anything was asked, the client may deliver it unasked, whole in one part, or its
/// failure.
pub struct HttpBody(
    /// `None` once the last part, or a part out of turn, was delivered.
    Option<Armed<Arrival, Expected>>,
);

impl HttpBody {
    /// Delivers `part`. `lease` is the client's hold on its bytes: it is dropped once JS has
    /// copied them into the engine heap, or as soon as the part is dropped (the request was
    /// cancelled or the session ended). A client that accounts for nothing passes
    /// `Box::new(())`. After the last part nothing more is delivered.
    ///
    /// A part nothing asked for, one while another waits for JS included, is dropped and ends
    /// the body `crashed`: passing over its bytes would give JS a body with a hole.
    pub fn part(&mut self, part: BodyPart, lease: Box<dyn Send>) {
        let Some(endpoint) = self.0.take() else {
            return;
        };
        let last = part.end;
        let offered = endpoint.offer(|token| Arrival {
            token,
            piece: Piece::Part { part, lease },
        });
        match offered {
            Ok(()) if last => endpoint.disarm(),
            // Dropped, the endpoint delivers the failure.
            Err(Unqueued::Refused(_, refusal)) if refusal != Refusal::Forgotten => drop(endpoint),
            Ok(()) | Err(_) => self.0 = Some(endpoint),
        }
    }

    /// Fails the body: JS gets no more of it. Nothing is delivered after its last part.
    pub fn fail(self, error: HttpError) {
        if let Some(endpoint) = self.0 {
            endpoint.complete(|token| Arrival {
                token,
                piece: Piece::Failure(error),
            });
        }
    }
}

impl fmt::Debug for HttpBody {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("HttpBody")
            .field("token", &self.0.as_ref().map(Armed::token))
            .finish_non_exhaustive()
    }
}

/// What one session's clients delivered, in the order it arrived, until JS takes it.
///
/// It holds at most two arrivals for each of at most [`MAX_IN_FLIGHT`] requests: a head with
/// the body's ending behind it, or a part with the failure of a lost endpoint behind it. A
/// request is expected from admission until JS takes its last arrival. One that JS forgets
/// (it cancelled it, let go of its response, or the host refused it) leaves with everything
/// queued for it, so what arrives for it later is dropped instead of queued: a bundle that
/// sends and cancels in a loop cannot grow the lane.
pub(crate) type HttpLane = lane::Lane<Arrival, Expected>;

/// Where each request in flight is. The lane queues an arrival only when it is the request's
/// turn for it, so JS never takes one it has no use for.
#[derive(Default)]
pub(crate) struct Expected(HashMap<HttpToken, Progress>);

/// How far one request is.
#[derive(Debug, Clone, Copy)]
struct Progress {
    stage: Stage,
    /// Whether the request's last arrival waits for JS, behind what the stage says waits.
    last_queued: bool,
}

/// What JS has of a response and what it waits for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Stage {
    /// It waits for the head.
    Head,
    /// The head waits for JS.
    HeadQueued,
    /// JS has the head and asked for nothing yet. The body's ending may come unasked.
    Undecided,
    /// It waits for everything.
    Rest,
    /// It waits for the next bytes.
    Next,
    /// The next bytes wait for JS, and they are not the last.
    PartQueued,
    /// JS took them and asked for nothing since.
    Idle,
}

/// Why the ledger refused an arrival.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Refusal {
    /// JS does not wait for the request: it forgot it, or took its last arrival.
    Forgotten,
    /// The response's head came before.
    SecondHead,
    /// A part of a body whose head has not come.
    BeforeHead,
    /// A part while another waits for JS.
    PartWaits,
    /// A part that answers no ask and is not a whole body.
    Unasked,
    /// The request's last arrival came before.
    AfterLast,
}

/// Why an ask for a body's bytes was refused. The body goes on as if it had not been made.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum AskRefusal {
    /// JS does not wait for the request.
    Forgotten,
    /// JS has not taken the head. A client may have the body ready by then, so an answer
    /// could overtake the head.
    NoHead,
    /// An earlier ask waits for its answer, or the answer for JS.
    Waiting,
    /// Everything was asked for after a part was, so some of it may be gone.
    Streaming,
}

impl Ledger<Arrival> for Expected {
    type Refusal = Refusal;

    fn admit(&mut self, arrival: &Arrival) -> Result<(), Refusal> {
        let progress = self.0.get_mut(&arrival.token).ok_or(Refusal::Forgotten)?;
        if progress.last_queued {
            return Err(Refusal::AfterLast);
        }
        match (&arrival.piece, progress.stage) {
            (Piece::Head(_), Stage::Head) => progress.stage = Stage::HeadQueued,
            (Piece::Head(_), _) => return Err(Refusal::SecondHead),
            (Piece::Failure(_), _) => progress.last_queued = true,
            (Piece::Part { .. }, Stage::Head) => return Err(Refusal::BeforeHead),
            (Piece::Part { .. }, Stage::PartQueued) => return Err(Refusal::PartWaits),
            (Piece::Part { part, .. }, Stage::Next) if !part.end => {
                progress.stage = Stage::PartQueued;
            }
            (
                Piece::Part { part, .. },
                Stage::HeadQueued | Stage::Undecided | Stage::Rest | Stage::Next,
            ) if part.end => progress.last_queued = true,
            (Piece::Part { .. }, _) => return Err(Refusal::Unasked),
        }
        Ok(())
    }

    fn taken(&mut self, arrival: &Arrival) {
        if arrival.piece.is_last() {
            self.0.remove(&arrival.token);
            return;
        }
        let Some(progress) = self.0.get_mut(&arrival.token) else {
            unreachable!("a request forgotten by JS leaves nothing in the queue")
        };
        progress.stage = match progress.stage {
            Stage::HeadQueued => Stage::Undecided,
            Stage::PartQueued => Stage::Idle,
            Stage::Head | Stage::Undecided | Stage::Rest | Stage::Next | Stage::Idle => {
                unreachable!("the stage says what of the request is queued before its last arrival")
            }
        };
    }
}

impl HttpLane {
    /// Expects a response for `token`. False, changing nothing, once the lane is closed: the
    /// session has ended and nothing may be submitted.
    pub(crate) fn admit(&self, token: HttpToken) -> bool {
        self.with_open(|expected, _| {
            debug_assert!(
                expected.0.len() < MAX_IN_FLIGHT,
                "JS admits at most MAX_IN_FLIGHT requests"
            );
            let previous = expected.0.insert(
                token,
                Progress {
                    stage: Stage::Head,
                    last_queued: false,
                },
            );
            debug_assert!(previous.is_none(), "tokens are never reused");
        })
        .is_some()
    }

    /// JS asks for bytes of `token`'s body: from here one part may come, or the ending. Only
    /// an ask this accepts may reach the request's ticket.
    ///
    /// # Errors
    ///
    /// [`AskRefusal`], changing nothing. A closed lane waits for nothing, so it refuses every
    /// ask as [`AskRefusal::Forgotten`].
    pub(crate) fn ask(&self, token: HttpToken, demand: BodyDemand) -> Result<(), AskRefusal> {
        self.with_open(|expected, _| {
            let progress = expected.0.get_mut(&token).ok_or(AskRefusal::Forgotten)?;
            progress.stage = match (progress.stage, demand) {
                (Stage::Head | Stage::HeadQueued, _) => return Err(AskRefusal::NoHead),
                (Stage::Rest | Stage::Next | Stage::PartQueued, _) => {
                    return Err(AskRefusal::Waiting);
                }
                (Stage::Idle, BodyDemand::Rest) => return Err(AskRefusal::Streaming),
                (Stage::Undecided, BodyDemand::Rest) => Stage::Rest,
                (Stage::Undecided | Stage::Idle, BodyDemand::Next) => Stage::Next,
            };
            Ok(())
        })
        .unwrap_or(Err(AskRefusal::Forgotten))
    }

    /// Stops expecting anything for `token`: what comes later is dropped, and what already
    /// waits, at most two arrivals, is handed back for the caller to drop outside the lock.
    #[must_use = "drop it outside every borrow: a lease can run client code"]
    pub(crate) fn forget(&self, token: HttpToken) -> Vec<Arrival> {
        self.with_open(|expected, ready| {
            let mut forgotten = Vec::new();
            if expected.0.remove(&token).is_some() {
                // At most two arrivals for each of MAX_IN_FLIGHT requests to scan.
                while let Some(position) = ready.iter().position(|arrival| arrival.token == token) {
                    forgotten.extend(ready.remove(position));
                }
            }
            forgotten
        })
        .unwrap_or_default()
    }
}

#[cfg(test)]
pub(crate) mod tests;
