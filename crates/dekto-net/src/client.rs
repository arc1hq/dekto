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
//!
//! An owner's sockets ([`Owner::connect`]) have threads of their own and share nothing with
//! its requests but the owner's close and the client's stop.

use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use dekto_core::http::{BodyDemand, HttpError, HttpRequest};
/// What [`Client::stop`] did with the workers. One still running when the wait ran out is
/// inside a name lookup or a TCP connect, which a shutdown does not interrupt.
pub use dekto_thread::Stopped;
use dekto_thread::ThreadGroup;

use crate::exchange::{self, Bound};
use crate::socket::{Link, Setup};
use crate::transport::Deadline;
use crate::{Agent, Cancel, Config, OpenResponse};

mod clock;
mod job;
mod pipe;
mod pool;
mod queue;
mod receive;
mod sockets;
mod worker;

#[cfg(test)]
mod tests;

use clock::Clock;
use job::{Job, Work};
pub use pipe::AskError;
use pool::{Most, Pool};
use queue::{Closed, Queue};
pub use receive::Receive;
pub(crate) use receive::caught;
use sockets::Sockets;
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
    /// first [`STREAM_WINDOW_BYTES`](dekto_core::http::STREAM_WINDOW_BYTES). For a socket: the
    /// owner has [`MAX_SOCKETS`](dekto_core::socket::MAX_SOCKETS), or the system has no thread
    /// or file left for one more.
    Busy,
    /// The owner was closed.
    Closed,
    /// The client was stopped.
    Stopped,
}

/// A refused request or socket, with its receiver handed back unused.
pub struct Refused<R> {
    /// Why it was refused.
    pub reason: Refusal,
    /// The receiver that was passed in, never called.
    pub receiver: R,
}

impl<R> std::fmt::Debug for Refused<R> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Refused")
            .field("reason", &self.reason)
            .finish_non_exhaustive()
    }
}

/// Runs one request on a worker's agent up to its head; [`open_to_head`] outside tests.
type Open = dyn for<'cancel> Fn(
        &Agent,
        &HttpRequest,
        &'cancel Cancel,
        Deadline,
    ) -> Result<OpenResponse<'cancel>, HttpError>
    + Send
    + Sync;

/// Opens `request` with each phase before its head held to what is left of `deadline`. ureq
/// may not hold all of it to the deadline, because the body may become a stream.
fn open_to_head<'cancel>(
    agent: &Agent,
    request: &HttpRequest,
    cancel: &'cancel Cancel,
    deadline: Deadline,
) -> Result<OpenResponse<'cancel>, HttpError> {
    exchange::open(agent, request, cancel, deadline, Bound::Head)
}

/// A request's place in the FIFO: unique per client and increasing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
struct Sequence(u64);

/// One owner of a client.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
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
///
/// A socket's lock (`socket::Link`) is a leaf too, and is not taken while `state` is held
/// either: whoever ends sockets copies them out first.
struct Shared {
    config: Config,
    most: Most,
    /// Makes each thread's agent; [`Agent::new`] outside tests.
    agent: fn(&Config) -> Agent,
    open: Box<Open>,
    /// What every socket runs with.
    sockets: Arc<Setup>,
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
    sockets: Sockets,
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
    fn admits(&self, job: &Job) -> bool {
        self.open() && self.queue.is_open(job.owner)
    }
}

/// What a [`Client`] is made of, besides what it starts out as.
struct Parts {
    config: Config,
    most: Most,
    agent: fn(&Config) -> Agent,
    open: Box<Open>,
    sockets: Setup,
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
            open: Box::new(open_to_head),
            sockets: Setup::default(),
            #[cfg(test)]
            reports: Reports::default(),
        })
    }

    /// A client whose sockets run with `sockets` and trust what `agent`'s agents do.
    #[cfg(test)]
    pub(crate) fn with_sockets(agent: fn(&Config) -> Agent, sockets: Setup) -> Self {
        Self::with_parts(Parts {
            config: Config::default(),
            most: Most {
                workers: 0,
                lent: 0,
            },
            agent,
            open: Box::new(open_to_head),
            sockets,
            reports: Reports::default(),
        })
    }

    /// How many sockets have a slot, over all owners.
    #[cfg(test)]
    pub(crate) fn sockets(&self) -> usize {
        self.shared.lock().sockets.all().count()
    }

    fn with_parts(parts: Parts) -> Self {
        let state = State {
            threads: Some(ThreadGroup::new()),
            queue: Queue::default(),
            pool: Pool::new(parts.most),
            clock: Clock::default(),
            sockets: Sockets::default(),
            next_sequence: Sequence(0),
            next_owner: OwnerId(0),
        };
        Self {
            shared: Arc::new(Shared {
                config: parts.config,
                most: parts.most,
                agent: parts.agent,
                open: parts.open,
                sockets: Arc::new(parts.sockets),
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
    /// request was not over. Every socket is ended as by [`Owner::close`]. Then waits for the
    /// threads to end, at most `wait`; one the shutdown cannot interrupt (in a name lookup or
    /// TCP connect) is left to end with the process. The second time it does nothing and
    /// returns zeros.
    ///
    /// It waits for every thread, and counts the clock and the first [`MAX_WORKERS`] started:
    /// those that replaced a lent one, and the sockets' own, are not in the result. A socket's
    /// helper is not waited for while it is inside a name lookup or a TCP connect: it shares
    /// nothing with the client by then but the socket's slot.
    #[must_use]
    pub fn stop(&self, wait: Duration) -> Stopped {
        let (jobs, links, threads) = {
            let mut state = self.shared.lock();
            let Some(threads) = state.threads.take() else {
                return Stopped::default();
            };
            self.shared.startable.notify_all();
            self.shared.due.notify_all();
            let mut jobs = state.queue.drain();
            jobs.extend(state.queue.running().cloned());
            let links: Vec<Arc<Link>> = state.sockets.all().cloned().collect();
            (jobs, links, threads)
        };
        for link in &links {
            link.leave();
        }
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

/// One session's submitter. Closing or dropping it cancels every request it submitted and ends
/// every socket it opened.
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
                Ok(self.queue(state, Work { request, receiver }))
            }
            Err(reason) => Err(Refused { reason, receiver }),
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
    /// bodies. Its sockets end without another call to their receivers: each server is told
    /// 1001, going away, if that can be sent without waiting, and the connection is closed.
    /// Idempotent; never blocks.
    pub fn close(&self) {
        let (jobs, links) = {
            let mut state = self.shared.lock();
            let links: Vec<Arc<Link>> = state.sockets.of(self.id).cloned().collect();
            (state.queue.close(self.id), links)
        };
        for link in &links {
            link.leave();
        }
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
