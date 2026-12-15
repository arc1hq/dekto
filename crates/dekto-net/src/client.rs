//! The threads behind app `fetch` (unit net-d, §4.1–§4.4; NET-STREAM): at most
//! [`MAX_WORKERS`] workers, started as requests need them, run requests from one FIFO queue
//! that every [`Owner`] (one per session) submits to. A request keeps its thread until its
//! body has ended. A body that can wait for JS is lent its thread, at most [`MAX_STREAMS`]
//! at a time, and a replacement takes the worker's place, so open streams never hold up
//! other requests. One more thread, the clock, ends every body that is due.
//!
//! Each thread owns one [`Agent`], so shutting that agent down interrupts exactly the
//! request the thread runs; it then builds a fresh one. Which request an agent belongs to
//! is kept in each request's slot, under one lock: an ending shuts down only the agent it
//! finds there, and a thread clears the slot before it takes the next request, so a late
//! cancel or timeout can never reach the next request.
//!
//! A body can be ended by its reader, a cancel, its owner's close, the client's stop and the
//! clock. Each ends the body's pipe first, where the first ending wins, and all but the
//! reader shut the agent down after that.
//!
//! Nothing here blocks the caller but [`Client::stop`]: submitting, reading, cancelling,
//! closing an owner and dropping a lease are each a few short critical sections, and a
//! running request's cancel adds only the shutdown of its sockets.
//!
//! A request's deadline counts from when a worker starts it, so time spent in the queue does
//! not count against it.

use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use dekto_core::http::{BodyDemand, HttpError, HttpRequest};
/// What [`Client::stop`] did with the workers. One still running when the wait ran out is
/// inside a name lookup or a TCP connect, which a shutdown does not interrupt.
pub use dekto_thread::Stopped;
use dekto_thread::ThreadGroup;

use crate::exchange::{self, Bound};
use crate::transport::Deadline;
use crate::{Agent, Cancel, Config, OpenResponse};

mod clock;
mod job;
mod pipe;
mod pool;
mod queue;
mod receive;
mod worker;

#[cfg(test)]
mod tests;

use clock::Clock;
use job::{Job, Want, Work};
pub use pipe::AskError;
use pool::{Most, Pool};
use queue::{Closed, Queue};
use receive::Collect;
pub use receive::{Complete, Receive};
use worker::Wake;

/// The most worker threads a [`Client`] runs, over all owners and hosts: `NSURLSession`'s
/// default connections per host.
pub const MAX_WORKERS: usize = 6;

/// The most bodies a [`Client`] lends a thread of their own, over all owners: streams, and
/// bodies held until JS says how it wants them. One more keeps its worker's place until
/// another ends.
pub const MAX_STREAMS: usize = 32;

/// How long a quit waits for workers to end before the process exits without them: the
/// time the runner gives native module workers.
pub const STOP_WAIT: Duration = Duration::from_millis(200);

/// Why a submit was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refusal {
    /// The owner's untaken response bytes are at
    /// [`MAX_UNTAKEN_BYTES`](dekto_core::http::MAX_UNTAKEN_BYTES): those delivered, until
    /// their [`Lease`] is dropped, and those a held body or a stream keeps waiting beyond its
    /// first [`STREAM_WINDOW_BYTES`](dekto_core::http::STREAM_WINDOW_BYTES).
    Busy,
    /// The owner was closed.
    Closed,
    /// The client was stopped.
    Stopped,
}

/// A refused request, with its receiver or completion handed back unused.
pub struct Refused<C> {
    /// Why it was refused.
    pub reason: Refusal,
    /// The receiver or completion that was passed in, never called.
    pub completion: C,
}

impl<C> std::fmt::Debug for Refused<C> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Refused")
            .field("reason", &self.reason)
            .finish_non_exhaustive()
    }
}

/// Runs one request on a worker's agent up to its head; [`exchange::open`] outside tests.
type Open = dyn for<'cancel> Fn(
        &Agent,
        &HttpRequest,
        &'cancel Cancel,
        Deadline,
        Bound,
    ) -> Result<OpenResponse<'cancel>, HttpError>
    + Send
    + Sync;

/// A request's place in the FIFO: unique per client and increasing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
struct Sequence(u64);

/// One owner of a client.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct OwnerId(u64);

/// The HTTP client of one process: the queue and the threads. Dropping it stops it without
/// waiting.
pub struct Client {
    shared: Arc<Shared>,
}

/// What the client, its owners, tickets, leases and threads share.
///
/// # Lock order
///
/// A request has three locks of its own: its pipe's (`pipe::Pipe`), its slot's (`job::Job`)
/// and its receiver's (`job::Body`). The order between a pipe's and the client's, `state`
/// below, is the pipe's first and the client's second, never the reverse.
///
/// Nobody takes both today. A pipe returns what a call changed as a `Step`, and
/// [`Shared::settle`] takes the client's lock once the pipe's is gone. The clock copies the
/// bodies it looks at out of `state` before it asks their pipes when they are due. Code that
/// has to charge a pipe's bytes while it holds the pipe may take the client's lock inside;
/// code that holds the client's may not ask a pipe anything.
///
/// The slot's and the receiver's are leaves: no other lock of the client is taken inside.
struct Shared {
    config: Config,
    most: Most,
    /// Makes each thread's agent; [`Agent::new`] outside tests.
    agent: fn(&Config) -> Agent,
    open: Box<Open>,
    state: Mutex<State>,
    /// Signalled when a request becomes startable or the client stops.
    startable: Condvar,
    /// Signalled when the clock has to look at the bodies again or the client stops.
    due: Condvar,
    #[cfg(test)]
    reports: Reports,
}

/// What tells a test that a thread is about to wait, sent under the lock it waits with.
#[cfg(test)]
#[derive(Default)]
struct Reports {
    /// A body's thread that has no room to read into.
    parks: Option<std::sync::mpsc::Sender<()>>,
    /// The clock.
    sleeps: Option<std::sync::mpsc::Sender<clock::Slept>>,
}

#[cfg(test)]
impl Reports {
    fn sleeps(&self, slept: clock::Slept) {
        if let Some(sleeps) = &self.sleeps {
            // The test may have stopped listening.
            let _ = sleeps.send(slept);
        }
    }
}

/// Everything behind the client's one lock.
struct State {
    /// The client's threads; `None` once stopped, which is what closed means.
    threads: Option<ThreadGroup>,
    queue: Queue,
    pool: Pool,
    clock: Clock,
    next_sequence: Sequence,
    next_owner: OwnerId,
}

impl State {
    /// False once stopped.
    fn open(&self) -> bool {
        self.threads.is_some()
    }

    /// Whether the receiver of `job` may still be called: not once the client is stopped or
    /// the owner closed.
    fn admits(&mut self, job: &Job) -> bool {
        self.open() && self.queue.charge(job.owner, 0)
    }
}

/// What a [`Client`] is made of, besides what it starts out as.
struct Parts {
    config: Config,
    most: Most,
    agent: fn(&Config) -> Agent,
    open: Box<Open>,
    #[cfg(test)]
    reports: Reports,
}

impl Client {
    /// A client whose requests run with `config`. No thread starts until the first request.
    #[must_use]
    pub fn new(config: Config) -> Self {
        Self::with_parts(Parts {
            config,
            most: Most {
                workers: MAX_WORKERS,
                lent: MAX_STREAMS,
            },
            agent: Agent::new,
            open: Box::new(exchange::open),
            #[cfg(test)]
            reports: Reports::default(),
        })
    }

    fn with_parts(parts: Parts) -> Self {
        let state = State {
            threads: Some(ThreadGroup::new()),
            queue: Queue::default(),
            pool: Pool::new(parts.most),
            clock: Clock::default(),
            next_sequence: Sequence(0),
            next_owner: OwnerId(0),
        };
        Self {
            shared: Arc::new(Shared {
                config: parts.config,
                most: parts.most,
                agent: parts.agent,
                open: parts.open,
                state: Mutex::new(state),
                startable: Condvar::new(),
                due: Condvar::new(),
                #[cfg(test)]
                reports: parts.reports,
            }),
        }
    }

    /// A new owner: one session's submitter, with its own byte gate.
    #[must_use]
    pub fn owner(&self) -> Owner {
        let mut state = self.shared.lock();
        let id = state.next_owner;
        state.next_owner = OwnerId(id.0 + 1);
        state.queue.add_owner(id);
        Owner {
            shared: Arc::clone(&self.shared),
            id,
        }
    }

    /// Stops the client, the first time: every later submit is refused
    /// [`Refusal::Stopped`], queued requests are dropped, and running ones are cancelled
    /// wherever they are (waiting for the network, or for JS), so nothing is delivered whose
    /// request was not over. Then waits for the threads to end, at most `wait`; one the
    /// shutdown cannot interrupt (in a name lookup or TCP connect) is left to end with the
    /// process. The second time it does nothing and returns zeros.
    ///
    /// It waits for every thread, and counts the clock and the first [`MAX_WORKERS`] started:
    /// those that replaced a lent one are not in the result.
    #[must_use]
    pub fn stop(&self, wait: Duration) -> Stopped {
        let (jobs, threads) = {
            let mut state = self.shared.lock();
            let Some(threads) = state.threads.take() else {
                return Stopped::default();
            };
            self.shared.startable.notify_all();
            self.shared.due.notify_all();
            let mut jobs = state.queue.drain();
            jobs.extend(state.queue.running().cloned());
            (jobs, threads)
        };
        for job in &jobs {
            self.shared.cancel(job);
        }
        threads.stop(wait)
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        let _ = self.stop(Duration::ZERO);
    }
}

/// One session's submitter. Closing or dropping it cancels every request it submitted.
pub struct Owner {
    shared: Arc<Shared>,
    id: OwnerId,
}

impl Owner {
    /// Queues `request` behind every request submitted before it, by any owner, and starts
    /// a worker if none is free and fewer than [`MAX_WORKERS`] run. `receiver` gets the
    /// response in pieces, its head as soon as that has arrived; [`Ticket::read`] asks for
    /// the body. Never blocks.
    ///
    /// # Errors
    /// [`Refused`], with `receiver` unused: [`Refusal::Busy`] while this owner's untaken
    /// response bytes are at the cap, [`Refusal::Closed`] once it is closed,
    /// [`Refusal::Stopped`] once the client is stopped.
    pub fn open<R: Receive>(
        &self,
        request: HttpRequest,
        receiver: R,
    ) -> Result<Ticket, Refused<R>> {
        match self.admit() {
            Ok(state) => {
                let receiver = Arc::new(receiver);
                Ok(self.queue(
                    state,
                    Work {
                        request,
                        receiver,
                        want: Want::Asked,
                    },
                ))
            }
            Err(reason) => Err(Refused {
                reason,
                completion: receiver,
            }),
        }
    }

    /// Like [`Owner::open`] for a response that is wanted whole: `completion` receives the
    /// result once, unless the request is cancelled first, and the whole request is held to
    /// its deadline. The ticket can only cancel.
    ///
    /// # Errors
    /// As [`Owner::open`], with `completion` unused.
    pub fn submit<C: Complete>(
        &self,
        request: HttpRequest,
        completion: C,
    ) -> Result<Ticket, Refused<C>> {
        match self.admit() {
            Ok(state) => {
                let receiver = Arc::new(Collect::new(completion));
                Ok(self.queue(
                    state,
                    Work {
                        request,
                        receiver,
                        want: Want::Whole,
                    },
                ))
            }
            Err(reason) => Err(Refused { reason, completion }),
        }
    }

    /// The client's state if this owner may submit a request now.
    fn admit(&self) -> Result<MutexGuard<'_, State>, Refusal> {
        let state = self.shared.lock();
        if !state.open() {
            return Err(Refusal::Stopped);
        }
        match state.queue.admits(self.id) {
            Ok(()) => Ok(state),
            Err(Closed::Owner) => Err(Refusal::Closed),
            Err(Closed::Gate) => Err(Refusal::Busy),
        }
    }

    /// Queues `work`, which [`Owner::admit`] let in under `state`.
    fn queue(&self, mut state: MutexGuard<'_, State>, work: Work) -> Ticket {
        let sequence = state.next_sequence;
        state.next_sequence = Sequence(sequence.0 + 1);
        let job = Arc::new(Job::new(sequence, self.id, work));
        state.queue.push(Arc::clone(&job));
        let wake = self.shared.wake(&mut state);
        drop(state);
        match wake {
            Wake::Done => {}
            Wake::Spawn(spawn) => self.shared.spawn(spawn),
            Wake::Stranded => self.shared.fail_stranded(),
        }
        Ticket {
            shared: Arc::clone(&self.shared),
            job,
        }
    }

    /// Closes the owner: later submits are refused [`Refusal::Closed`], its queued requests
    /// are dropped, and its running ones are cancelled, with what JS has not read of their
    /// bodies. Idempotent; never blocks.
    pub fn close(&self) {
        let jobs = self.shared.lock().queue.close(self.id);
        for job in &jobs {
            self.shared.cancel(job);
        }
    }
}

impl Drop for Owner {
    fn drop(&mut self) {
        self.close();
    }
}

/// One submitted request: reads its body and cancels it. Dropping the ticket does neither.
pub struct Ticket {
    shared: Arc<Shared>,
    job: Arc<Job>,
}

impl std::fmt::Debug for Ticket {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Ticket")
            .field("sequence", &self.job.sequence.0)
            .finish_non_exhaustive()
    }
}

impl Ticket {
    /// Asks for the body's next bytes, or for all of it, once the receiver has its head.
    /// Never waits: bytes that are there already go to the receiver from inside this call,
    /// and otherwise they follow from another thread. Exactly one part or failure answers an
    /// ask, unless the request is cancelled first; none does once the body's last part or
    /// failure is out, since an ask can cross the one that comes unasked.
    ///
    /// The first [`BodyDemand::Next`] makes the body a stream: no size cap and no deadline,
    /// and `timeout` once no byte moved for the stream idle limit, in from the server or out
    /// to the receiver. A stream that has ended waits for its reader without a limit.
    ///
    /// # Errors
    /// [`AskError`], which changes nothing.
    pub fn read(&self, demand: BodyDemand) -> Result<(), AskError> {
        let Some(body) = self.job.body() else {
            return Err(AskError::NoBody);
        };
        let step = body.pipe.read(demand, Instant::now())?;
        if matches!(step.answer, Some(Err(_))) {
            // The body is over, and its thread may still be waiting for the network.
            self.job.shut_down();
        }
        self.shared.settle(&self.job, body, step);
        Ok(())
    }

    /// Cancels the request: a queued one is removed and never starts; a running one has its
    /// connection closed, which interrupts its thread at once unless it is inside a name
    /// lookup or TCP connect (bounded by the connect timeout); one that is over is left
    /// alone. What the receiver has not been given of the body is dropped, and the receiver
    /// with it, uncalled from here on. Idempotent, and never blocks on I/O.
    pub fn cancel(&self) {
        self.shared.cancel(&self.job);
    }
}

/// Holds a delivered response's bytes against its owner's byte gate until dropped: drop
/// it once the bytes are copied where they are going.
pub struct Lease {
    held: Option<Held>,
}

/// The bytes a lease holds, and whose they are.
struct Held {
    shared: Arc<Shared>,
    owner: OwnerId,
    bytes: usize,
}

impl std::fmt::Debug for Lease {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Lease")
            .field("bytes", &self.bytes())
            .finish()
    }
}

impl Lease {
    /// Holds nothing, as for a response without a body.
    fn empty() -> Self {
        Self { held: None }
    }

    /// The bytes this lease holds against its owner's gate.
    #[must_use]
    pub fn bytes(&self) -> usize {
        self.held.as_ref().map_or(0, |held| held.bytes)
    }
}

impl Drop for Lease {
    fn drop(&mut self) {
        if let Some(held) = self.held.take() {
            let mut state = held.shared.lock();
            let was_ready = state.queue.is_ready(held.owner);
            state.queue.release(held.owner, held.bytes);
            if state.queue.is_ready(held.owner) && !was_ready {
                held.shared.startable.notify_all();
            }
        }
    }
}

impl Shared {
    /// The only critical sections are queue and counter updates that leave the state whole
    /// at every step, so a panic elsewhere while it was held cannot leave it half written.
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}
