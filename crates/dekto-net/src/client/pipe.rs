//! One response body between the worker that reads it and the JS thread that asks for it
//! (NET-STREAM, "The pipe"): its buffer, its mode, the one ask JS may have waiting, its
//! ending, and when a byte last moved.
//!
//! The worker holds the [`Writer`]. Everyone else shares the [`Pipe`]: JS asks, a cancel
//! ends the body, and the client's clock ends it once it is due. Only the worker ever waits
//! here, in [`Writer::room`].
//!
//! The pipe calls nobody. Each call returns a [`Step`]: the answer to deliver and the change
//! in the bytes held against the owner's gate, for the caller to act on once the pipe's lock
//! is gone. It never reads the time either; callers pass it in.
//!
//! An answer is handed out in two cases only: to the ask that waits for it, or, for a body
//! JS has not asked for, once as everything it will ever get. So no two answers of one body
//! are under way at a time, and their order does not depend on which thread delivers them.

use std::collections::VecDeque;
use std::num::NonZeroUsize;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use dekto_core::http::{BodyDemand, BodyPart, HttpError, MAX_RESPONSE_BYTES, STREAM_WINDOW_BYTES};

use crate::body::CHUNK_BYTES;
use crate::transport::Deadline;

#[cfg(test)]
mod model_tests;
#[cfg(test)]
mod tests;

/// What JS gets: bytes of the body, or why there are no more.
pub(super) type Answer = Result<BodyPart, HttpError>;

/// What is known of a body when its head arrives.
#[derive(Debug, Clone, Copy)]
pub(super) struct Opening {
    /// Its `Content-Length`, as [`BodyReader::announced`](crate::BodyReader::announced).
    pub(super) announced: Option<u64>,
    /// How it is sent.
    pub(super) coding: Coding,
    /// The request's deadline, which bounds it while it is neither held nor a stream.
    pub(super) deadline: Deadline,
    /// How long no byte may move once it is held or a stream.
    pub(super) stream_idle: Duration,
}

/// How a body's bytes are sent, which says how far its wire count can run ahead.
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "str-2b names one per response it opens")
)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Coding {
    /// As they are: a read takes off the wire what it returns.
    Identity,
    /// Gzip: a read can also fill the decoder's input buffer.
    Gzip,
}

/// What one call changed, for its caller to act on outside the pipe's lock.
#[must_use]
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Step {
    /// What to deliver to JS now. From [`Pipe::read`], an error means the body is over while
    /// its worker may still be in a read, which only shutting its agent down ends.
    pub(super) answer: Option<Answer>,
    /// The change in what the pipe holds against its owner's gate. An answer's bytes are not
    /// in it any more: whoever delivers them charges them on their own.
    pub(super) gate: Gate,
    /// Whether the body just left the request's limits behind, by being held or made a
    /// stream; once per body at most. Its worker is then no longer one of the pool's, and
    /// this is the only change that can make the body due sooner.
    pub(super) lends: bool,
}

/// A change in the bytes a pipe holds against its owner's gate. The changes of one pipe add
/// up to what it holds, and to zero once the body is over. Two threads can act on theirs in
/// either order, so the sum can be below zero in between.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Gate {
    /// None.
    Same,
    /// This many bytes more.
    Charge(usize),
    /// This many bytes fewer.
    Release(usize),
}

impl Gate {
    fn between(before: usize, after: usize) -> Self {
        match before.cmp(&after) {
            std::cmp::Ordering::Less => Self::Charge(after - before),
            std::cmp::Ordering::Equal => Self::Same,
            std::cmp::Ordering::Greater => Self::Release(before - after),
        }
    }
}

/// Why an ask was refused. The body goes on as if it had not been made.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum AskError {
    /// An earlier ask waits for its answer.
    Waiting,
    /// All of it was asked for after it became a stream, part of which may be gone.
    Streaming,
}

/// The shared side of one body.
pub(super) struct Pipe {
    body: Mutex<Body>,
    /// Signalled when the worker may have room, or a reason to stop.
    changed: Condvar,
}

/// The worker's side of one body. Ending the body takes it, so nothing can be written after.
/// Dropping it ends nothing: a worker that stops for a reason of its own says so with
/// [`Writer::finish`].
pub(super) struct Writer {
    pipe: Arc<Pipe>,
    /// What [`Writer::room`] last allowed and [`Writer::write`] has not used.
    granted: usize,
    /// Told under the pipe's lock each time the worker is about to wait.
    #[cfg(test)]
    parks: Option<std::sync::mpsc::Sender<()>>,
}

impl Pipe {
    /// JS asks for bytes at `now`. Never waits: what is there comes back as the answer, and
    /// otherwise the worker's next write or its ending answers. Nothing happens, and no
    /// answer comes, once the body's last answer was handed out or it was cancelled; an ask
    /// can cross the answer an undecided body gets unasked.
    ///
    /// The first [`BodyDemand::Next`] makes the body a stream. [`BodyDemand::Rest`] fails
    /// `TooLarge` at once when the body is already known to be over the cap.
    ///
    /// # Errors
    /// [`AskError`], which changes nothing.
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "str-2b runs app requests through it")
    )]
    pub(super) fn read(&self, demand: BodyDemand, now: Instant) -> Result<Step, AskError> {
        let mut body = self.lock();
        let before = body.standing();
        let answer = body.ask(demand, now)?;
        self.changed.notify_all();
        Ok(body.since(before, answer))
    }

    /// Ends the body for a JS side that wants nothing more of it: its bytes are dropped, no
    /// ask is answered, and the worker is told to stop. An answer handed out before is still
    /// its caller's to deliver or drop. Idempotent, and after the body's last answer it does
    /// nothing.
    ///
    /// It comes before the shutdown of the worker's agent, because a read that a shutdown
    /// cuts off can look like the body's clean end.
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "str-2b runs app requests through it")
    )]
    pub(super) fn cancel(&self) -> Step {
        let mut body = self.lock();
        let before = body.standing();
        body.state = State::Over;
        self.changed.notify_all();
        body.since(before, None)
    }

    /// How long after `now` the body is due, zero once it is; `None` when no limit runs,
    /// because it has ended.
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "str-2b runs app requests through it")
    )]
    pub(super) fn due_in(&self, now: Instant) -> Option<Duration> {
        self.lock().due_in(now)
    }

    /// Ends the body with `Timeout` if it is due at `now`, and says nothing if it is not: a
    /// byte may have moved, or the body ended, since the clock looked. A stream's waiting
    /// bytes are dropped. As with a cancel, the agent is shut down after this, not before.
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "str-2b runs app requests through it")
    )]
    pub(super) fn expire(&self, now: Instant) -> Option<Step> {
        let mut body = self.lock();
        let before = body.standing();
        if body.due_in(now) != Some(Duration::ZERO) {
            return None;
        }
        let answer = body.time_out();
        self.changed.notify_all();
        Some(body.since(before, answer))
    }

    /// Every critical section replaces the state whole, or appends to or takes from its
    /// buffer, so a panic elsewhere cannot leave it half written.
    fn lock(&self) -> MutexGuard<'_, Body> {
        self.body.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Writer {
    /// The pipe of a body whose head arrived at `now`.
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "str-2b runs app requests through it")
    )]
    pub(super) fn new(opening: Opening, now: Instant) -> Self {
        Self::with_sizes(opening, Sizes::FETCH, now)
    }

    fn with_sizes(opening: Opening, sizes: Sizes, now: Instant) -> Self {
        let body = Body {
            limits: Limits::new(opening, sizes),
            moved: now,
            state: State::Undecided(Whole::default()),
        };
        Self {
            pipe: Arc::new(Pipe {
                body: Mutex::new(body),
                changed: Condvar::new(),
            }),
            granted: 0,
            #[cfg(test)]
            parks: None,
        }
    }

    /// The side the others share.
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "str-2b runs app requests through it")
    )]
    pub(super) fn pipe(&self) -> &Arc<Pipe> {
        &self.pipe
    }

    /// The most bytes the worker may read and write next, waiting while there is no room
    /// for any. `None` once the body has ended, on which the worker closes the connection.
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "str-2b runs app requests through it")
    )]
    pub(super) fn room(&mut self) -> Option<NonZeroUsize> {
        let mut body = self.pipe.lock();
        loop {
            match body.room() {
                Room::Free(bytes) => {
                    self.granted = bytes.get();
                    return Some(bytes);
                }
                Room::Over => return None,
                Room::Full => {
                    #[cfg(test)]
                    if let Some(parks) = &self.parks {
                        // The test may have stopped listening.
                        let _ = parks.send(());
                    }
                    body = self
                        .pipe
                        .changed
                        .wait(body)
                        .unwrap_or_else(PoisonError::into_inner);
                }
            }
        }
    }

    /// The worker read `bytes` at `now`, at most what [`Writer::room`] last allowed, having
    /// taken `wire` bytes of the body off the connection since its start. They are dropped
    /// when the body has ended meanwhile, and no bytes change nothing. A body JS asked for
    /// whole ends here with `TooLarge` once it or its wire count passes the cap.
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "str-2b runs app requests through it")
    )]
    pub(super) fn write(&mut self, bytes: &[u8], wire: usize, now: Instant) -> Step {
        debug_assert!(
            bytes.len() <= self.granted,
            "the worker reads at most the room it was given"
        );
        self.granted = 0;
        let mut body = self.pipe.lock();
        let before = body.standing();
        let answer = body.write(bytes, wire, now);
        body.since(before, answer)
    }

    /// The reader reached the body's end, or failed. Ignored when the body already ended:
    /// after a cancel or a timeout the connection was shut down, so what the reader says is
    /// no news of the body. A stream's waiting bytes are still delivered first.
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "str-2b runs app requests through it")
    )]
    pub(super) fn finish(self, ending: Result<(), HttpError>) -> Step {
        let mut body = self.pipe.lock();
        let before = body.standing();
        let answer = body.finish(ending);
        body.since(before, answer)
    }
}

/// The sizes a pipe works with: [`Sizes::FETCH`], or small ones in tests.
#[derive(Debug, Clone, Copy)]
struct Sizes {
    /// The most bytes a body read whole may have, inflated and on the wire.
    whole: usize,
    /// The bytes a stream reads ahead of JS, and the most in one part of it.
    window: usize,
    /// The most wire bytes one read of a gzip body takes.
    gzip_read: usize,
}

impl Sizes {
    const FETCH: Self = Self {
        whole: MAX_RESPONSE_BYTES,
        window: STREAM_WINDOW_BYTES,
        // A read ends with the decoder's first output. Before the buffer fill that yields it
        // can come input that yields none, such as a block's header, and never near as much
        // as a second fill unless the server means it.
        gzip_read: 2 * CHUNK_BYTES,
    };
}

/// What bounds one body, fixed when its head arrives.
#[derive(Debug)]
struct Limits {
    sizes: Sizes,
    /// Whether the server announced more than can be read whole.
    announced: Announced,
    /// The wire count at which an undecided body is held. The reader of a body that is not a
    /// stream fails for good past [`Sizes::whole`] on the wire, which would take the choice
    /// away from JS, so this leaves room for one more read.
    hold_wire: usize,
    deadline: Deadline,
    stream_idle: Duration,
}

/// What a body's `Content-Length` says about reading it whole.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Announced {
    /// It may fit, as far as is known.
    Fits,
    /// It does not.
    TooLarge,
}

impl Limits {
    fn new(opening: Opening, sizes: Sizes) -> Self {
        let over = |bytes| usize::try_from(bytes).map_or(true, |bytes: usize| bytes > sizes.whole);
        Self {
            sizes,
            announced: if opening.announced.is_some_and(over) {
                Announced::TooLarge
            } else {
                Announced::Fits
            },
            hold_wire: match opening.coding {
                Coding::Identity => sizes.whole,
                Coding::Gzip => sizes.whole.saturating_sub(sizes.gzip_read),
            },
            deadline: opening.deadline,
            stream_idle: opening.stream_idle,
        }
    }

    /// The bytes at which an undecided body is held.
    fn hold(&self) -> usize {
        match self.announced {
            Announced::Fits => self.sizes.whole,
            Announced::TooLarge => self.sizes.window,
        }
    }
}

/// One body, without its lock.
struct Body {
    limits: Limits,
    /// When a byte last moved, into the pipe or out of it; its head's arrival before that.
    moved: Instant,
    state: State,
}

/// Where a body is. A mode is only ever left for one further down, because [`Stream`] holds
/// nothing the first two could be made from.
enum State {
    /// JS has not asked. The worker reads ahead, until it is held.
    Undecided(Whole),
    /// JS asked for everything, and that ask waits.
    Rest(Whole),
    /// JS asked for the next bytes at least once.
    Stream(Stream),
    /// A stream that has ended, with an answer JS has not asked for.
    Ended(Ended),
    /// The last answer was handed out, or JS gave the body up.
    Over,
}

/// A body kept to be handed over whole.
#[derive(Default)]
struct Whole {
    buffer: Buffer,
    /// Bytes taken off the wire so far.
    wire: usize,
    hold: Hold,
}

/// Whether a body has ever had to wait for JS.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum Hold {
    /// It has not: its bytes are those of a running request, which the gate does not count,
    /// and its request's deadline runs.
    #[default]
    Never,
    /// It has: its bytes count against the gate, and silence is its limit, also after JS
    /// asked for the rest.
    Held,
}

/// A stream whose body goes on.
enum Stream {
    /// An ask waits, so no bytes do.
    Asked,
    /// No ask waits; these bytes do.
    Idle(Buffer),
}

/// What is left of a stream after its ending.
struct Ended {
    buffer: Buffer,
    ending: Result<(), HttpError>,
}

/// What [`Step`] compares before and after a call.
#[derive(Debug, Clone, Copy)]
struct Standing {
    charged: usize,
    lent: bool,
}

/// What the worker may do now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Room {
    /// Read at most this many bytes.
    Free(NonZeroUsize),
    /// Wait.
    Full,
    /// Stop.
    Over,
}

impl Body {
    fn standing(&self) -> Standing {
        Standing {
            charged: self.charged(),
            lent: self.is_lent(),
        }
    }

    /// The step from `before` to now, which answers with `answer`.
    fn since(&self, before: Standing, answer: Option<Answer>) -> Step {
        Step {
            answer,
            gate: Gate::between(before.charged, self.charged()),
            lends: self.is_lent() && !before.lent,
        }
    }

    /// The bytes held against the owner's gate: all of a body that was held, and what a
    /// stream holds over its window, which is read ahead from before it was one. A worker's
    /// own body and every stream's window are bounded by how many of them there can be.
    fn charged(&self) -> usize {
        match &self.state {
            State::Undecided(whole) | State::Rest(whole) => match whole.hold {
                Hold::Never => 0,
                Hold::Held => whole.buffer.len(),
            },
            State::Stream(Stream::Idle(buffer)) | State::Ended(Ended { buffer, .. }) => {
                buffer.len().saturating_sub(self.limits.sizes.window)
            }
            State::Stream(Stream::Asked) | State::Over => 0,
        }
    }

    /// Whether the body goes on and can wait for JS, so that silence bounds it and not its
    /// request's deadline.
    fn is_lent(&self) -> bool {
        match &self.state {
            State::Undecided(whole) | State::Rest(whole) => whole.hold == Hold::Held,
            State::Stream(_) => true,
            State::Ended(_) | State::Over => false,
        }
    }

    fn due_in(&self, now: Instant) -> Option<Duration> {
        let limit = match &self.state {
            State::Ended(_) | State::Over => return None,
            _ if self.is_lent() => Deadline::new(self.moved, self.limits.stream_idle),
            _ => self.limits.deadline,
        };
        Some(limit.remaining(now).unwrap_or(Duration::ZERO))
    }

    fn room(&self) -> Room {
        let Sizes { whole, window, .. } = self.limits.sizes;
        let free = match &self.state {
            State::Undecided(body) => match body.hold {
                Hold::Never => self.limits.hold().saturating_sub(body.buffer.len()),
                Hold::Held => 0,
            },
            // One byte past the cap tells a body that ends there from one that is too large.
            State::Rest(body) => (whole + 1).saturating_sub(body.buffer.len()),
            State::Stream(Stream::Asked) => window,
            State::Stream(Stream::Idle(buffer)) => window.saturating_sub(buffer.len()),
            State::Ended(_) | State::Over => return Room::Over,
        };
        NonZeroUsize::new(free).map_or(Room::Full, Room::Free)
    }

    fn write(&mut self, bytes: &[u8], wire: usize, now: Instant) -> Option<Answer> {
        if bytes.is_empty() {
            return None;
        }
        self.moved(now);
        let Sizes { whole, window, .. } = self.limits.sizes;
        match &mut self.state {
            State::Undecided(body) => {
                body.wire = wire;
                body.buffer.append(bytes, whole);
                if body.buffer.len() >= self.limits.hold() || wire >= self.limits.hold_wire {
                    body.hold = Hold::Held;
                }
                None
            }
            State::Rest(body) => {
                if wire > whole || body.buffer.len() + bytes.len() > whole {
                    self.state = State::Over;
                    return Some(Err(HttpError::TooLarge));
                }
                body.wire = wire;
                body.buffer.append(bytes, whole);
                None
            }
            State::Stream(Stream::Asked) => {
                let mut buffer = Buffer::default();
                buffer.append(bytes, window);
                Some(Ok(self.stream_part(buffer)))
            }
            State::Stream(Stream::Idle(buffer)) => {
                buffer.append(bytes, window);
                None
            }
            State::Ended(_) | State::Over => None,
        }
    }

    fn finish(&mut self, ending: Result<(), HttpError>) -> Option<Answer> {
        let buffer = match std::mem::replace(&mut self.state, State::Over) {
            State::Undecided(whole) | State::Rest(whole) => whole.buffer,
            State::Stream(Stream::Asked) => Buffer::default(),
            State::Stream(Stream::Idle(buffer)) => {
                self.state = State::Ended(Ended { buffer, ending });
                return None;
            }
            // The first ending wins.
            ended @ (State::Ended(_) | State::Over) => {
                self.state = ended;
                return None;
            }
        };
        Some(ending.map(|()| BodyPart {
            bytes: buffer.into_vec(),
            end: true,
        }))
    }

    /// The clock's ending. Bytes only wait in a stream that JS has stopped reading, and this
    /// is what gives them back.
    fn time_out(&mut self) -> Option<Answer> {
        if let State::Stream(Stream::Idle(buffer)) = &mut self.state {
            *buffer = Buffer::default();
        }
        self.finish(Err(HttpError::Timeout))
    }

    fn ask(&mut self, demand: BodyDemand, now: Instant) -> Result<Option<Answer>, AskError> {
        match (std::mem::replace(&mut self.state, State::Over), demand) {
            (State::Undecided(whole), BodyDemand::Rest) => {
                if self.limits.announced == Announced::TooLarge
                    || whole.wire > self.limits.sizes.whole
                {
                    return Ok(Some(Err(HttpError::TooLarge)));
                }
                self.state = State::Rest(whole);
                Ok(None)
            }
            (
                State::Undecided(Whole { buffer, .. }) | State::Stream(Stream::Idle(buffer)),
                BodyDemand::Next,
            ) => {
                if buffer.is_empty() {
                    self.state = State::Stream(Stream::Asked);
                    return Ok(None);
                }
                self.moved(now);
                Ok(Some(Ok(self.stream_part(buffer))))
            }
            (State::Ended(ended), BodyDemand::Next) => Ok(Some(self.ended_part(ended))),
            (State::Over, _) => Ok(None),
            (waiting @ (State::Rest(_) | State::Stream(Stream::Asked)), _) => {
                self.state = waiting;
                Err(AskError::Waiting)
            }
            (stream @ (State::Stream(Stream::Idle(_)) | State::Ended(_)), BodyDemand::Rest) => {
                self.state = stream;
                Err(AskError::Streaming)
            }
        }
    }

    /// The next part of a stream that goes on, from the bytes it holds, and the stream as it
    /// is after that.
    fn stream_part(&mut self, mut buffer: Buffer) -> BodyPart {
        let bytes = buffer.take(self.limits.sizes.window);
        self.state = State::Stream(Stream::Idle(buffer));
        BodyPart { bytes, end: false }
    }

    /// The next answer of a stream that has ended: its bytes, the last of them marked when
    /// it ended well, and a failure on its own after them.
    fn ended_part(&mut self, ended: Ended) -> Answer {
        let Ended { mut buffer, ending } = ended;
        let bytes = buffer.take(self.limits.sizes.window);
        match ending {
            Ok(()) if buffer.is_empty() => Ok(BodyPart { bytes, end: true }),
            Err(error) if bytes.is_empty() => Err(error),
            _ => {
                self.state = State::Ended(Ended { buffer, ending });
                Ok(BodyPart { bytes, end: false })
            }
        }
    }

    /// Records that a byte moved at `now`. Two threads read the time before they take the
    /// lock, so the later call can bring the earlier time.
    fn moved(&mut self, now: Instant) {
        self.moved = self.moved.max(now);
    }
}

/// Bytes in order, added at the back and taken from the front.
#[derive(Default)]
struct Buffer(VecDeque<u8>);

impl Buffer {
    fn len(&self) -> usize {
        self.0.len()
    }

    fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Adds `bytes`, growing by doubling but not past `most` unless they need it.
    fn append(&mut self, bytes: &[u8], most: usize) {
        let total = self.len() + bytes.len();
        let capacity = self.0.capacity();
        if total > capacity {
            let grown = capacity.saturating_mul(2).min(most).max(total);
            self.0.reserve_exact(grown - self.len());
        }
        self.0.extend(bytes);
    }

    /// Takes the first bytes, at most `most`. Once no more than that are left, it gives back
    /// the memory a longer buffer had: a stream that read far ahead may go on for hours.
    fn take(&mut self, most: usize) -> Vec<u8> {
        let count = self.len().min(most);
        let taken = self.0.range(..count).copied().collect();
        self.0.drain(..count);
        if self.len() <= most {
            self.0.shrink_to(most);
        }
        taken
    }

    /// All of it, without a copy while nothing was taken.
    fn into_vec(self) -> Vec<u8> {
        self.0.into()
    }
}
