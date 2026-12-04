//! The worker pool behind app `fetch` (unit net-d, §4.1–§4.4): at most [`MAX_WORKERS`]
//! threads, started as requests need them, run requests from one FIFO queue that every
//! [`Owner`] (one per session) submits to.
//!
//! Each worker owns one [`Agent`], so shutting that agent down interrupts exactly the
//! request the worker runs; it then builds a fresh one. Which request an agent belongs to
//! is kept in each request's slot, under one lock: a cancel shuts down only the agent it
//! finds there, and a worker clears the slot before it takes the next request, so a late
//! cancel can never reach the next request.
//!
//! Nothing here blocks the caller but [`Client::stop`]: submitting, cancelling, closing
//! an owner and dropping a lease are each a few short critical sections, and a running
//! request's cancel adds only the shutdown of its sockets.
//!
//! [`Agent::execute`]'s deadline counts from when a worker starts the request, so time
//! spent in the queue does not count against it.

use std::convert::Infallible;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError, mpsc};
use std::thread::JoinHandle;
use std::time::Duration;

use dekto_core::http::{HttpError, HttpRequest, HttpResponse};

use crate::{Agent, Cancel, Config};

mod job;
mod queue;
mod worker;

#[cfg(test)]
mod tests;

use job::{Job, Work};
use queue::{Closed, Queue};
use worker::Wake;

/// The most worker threads a [`Client`] runs, over all owners and hosts: `NSURLSession`'s
/// default connections per host.
pub const MAX_WORKERS: usize = 6;

/// How long a quit waits for workers to end before the process exits without them: the
/// time the runner gives native module workers.
pub const STOP_WAIT: Duration = Duration::from_millis(200);

/// Receives one request's result, on a worker thread, at most once.
///
/// It is called with the result and a [`Lease`] that holds the response's bytes against
/// its owner's gate until dropped. When the request was cancelled, its owner closed or the
/// client stopped before its worker finished it, it is dropped uncalled instead; a cancel
/// that comes after the worker finished changes nothing, and the result is still
/// delivered. It runs on the worker thread outside every lock of the client, so it may
/// submit or cancel, but it holds up the worker, so it should only hand the result on.
pub trait Complete: Send + 'static {
    /// Takes the result.
    fn complete(self, result: Result<HttpResponse, HttpError>, lease: Lease);
}

impl<F> Complete for F
where
    F: FnOnce(Result<HttpResponse, HttpError>, Lease) + Send + 'static,
{
    fn complete(self, result: Result<HttpResponse, HttpError>, lease: Lease) {
        self(result, lease);
    }
}

/// Why a submit was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refusal {
    /// The owner's delivered but untaken response bytes are at
    /// [`MAX_UNTAKEN_BYTES`](dekto_core::http::MAX_UNTAKEN_BYTES); a [`Lease`] drop
    /// lowers them.
    Busy,
    /// The owner was closed.
    Closed,
    /// The client was stopped.
    Stopped,
}

/// A refused submit, with the completion handed back unused.
pub struct Refused<C> {
    /// Why it was refused.
    pub reason: Refusal,
    /// The completion that was passed in, never called.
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

/// What a stop did with the workers.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Stopped {
    /// Workers that ended within the wait and were joined.
    pub joined: usize,
    /// Workers still running when the wait ran out (inside a name lookup or a TCP connect,
    /// which a shutdown does not interrupt), left to end with the process.
    pub detached: usize,
}

/// Runs one request on a worker's agent; [`Agent::execute`] outside tests.
type Execute =
    dyn Fn(&Agent, &HttpRequest, &Cancel) -> Result<HttpResponse, HttpError> + Send + Sync;

/// A request's place in the FIFO: unique per client and increasing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
struct Sequence(u64);

/// One owner of a client.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct OwnerId(u64);

/// The HTTP client of one process: the queue and the workers. Dropping it stops it
/// without waiting.
pub struct Client {
    shared: Arc<Shared>,
}

/// What the client, its owners, tickets, leases and workers share.
struct Shared {
    config: Config,
    max_workers: usize,
    execute: Box<Execute>,
    state: Mutex<State>,
    /// Signalled when a request becomes startable or the client stops.
    startable: Condvar,
}

/// Everything behind the client's one lock.
struct State {
    /// False once stopped.
    open: bool,
    queue: Queue,
    next_sequence: Sequence,
    next_owner: OwnerId,
    /// Workers started or being started.
    workers: usize,
    /// Workers waiting for a request.
    idle: usize,
    threads: Vec<JoinHandle<()>>,
    /// Cloned into each worker, which holds it to its end; dropped at stop, so `ended`
    /// disconnects once the last worker has ended. Nothing is ever sent.
    ending: Option<mpsc::Sender<Infallible>>,
    ended: Option<mpsc::Receiver<Infallible>>,
}

impl Client {
    /// A client whose requests run with `config`. No thread starts until the first request.
    #[must_use]
    pub fn new(config: Config) -> Self {
        Self::with_parts(config, MAX_WORKERS, Box::new(Agent::execute))
    }

    fn with_parts(config: Config, max_workers: usize, execute: Box<Execute>) -> Self {
        let (ending, ended) = mpsc::channel();
        let state = State {
            open: true,
            queue: Queue::default(),
            next_sequence: Sequence(0),
            next_owner: OwnerId(0),
            workers: 0,
            idle: 0,
            threads: Vec::new(),
            ending: Some(ending),
            ended: Some(ended),
        };
        Self {
            shared: Arc::new(Shared {
                config,
                max_workers,
                execute,
                state: Mutex::new(state),
                startable: Condvar::new(),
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
    /// [`Refusal::Stopped`], queued requests are dropped and running ones cancelled (their
    /// agents shut down), so no request a worker had not finished is delivered. Then waits
    /// for the workers to end, at most `wait`; a worker the shutdown cannot interrupt (in a
    /// name lookup or TCP connect) is left to end with the process. The second time it does
    /// nothing and returns zeros.
    #[must_use]
    pub fn stop(&self, wait: Duration) -> Stopped {
        let (jobs, threads, ended) = {
            let mut state = self.shared.lock();
            if !state.open {
                return Stopped::default();
            }
            state.open = false;
            state.ending = None;
            self.shared.startable.notify_all();
            (
                state.queue.drain(),
                std::mem::take(&mut state.threads),
                state.ended.take(),
            )
        };
        for job in jobs {
            drop(job.cancel());
        }
        if let Some(ended) = ended {
            // One wait for all: it ends early once the last worker has ended.
            let _ = ended.recv_timeout(wait);
        }
        let mut stopped = Stopped::default();
        for thread in threads {
            if thread.is_finished() {
                // A worker that panicked outside a request has nothing left to report.
                let _ = thread.join();
                stopped.joined += 1;
            } else {
                stopped.detached += 1;
            }
        }
        stopped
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
    /// a worker if none is free and fewer than [`MAX_WORKERS`] run. `completion` receives
    /// the result once, unless the request is cancelled first. Never blocks.
    ///
    /// # Errors
    /// [`Refused`], with `completion` unused: [`Refusal::Busy`] while this owner's
    /// delivered but untaken response bytes are at the cap, [`Refusal::Closed`] once it is
    /// closed, [`Refusal::Stopped`] once the client is stopped.
    pub fn submit<C: Complete>(
        &self,
        request: HttpRequest,
        completion: C,
    ) -> Result<Ticket, Refused<C>> {
        let mut state = self.shared.lock();
        if !state.open {
            return Err(Refused {
                reason: Refusal::Stopped,
                completion,
            });
        }
        if let Err(closed) = state.queue.admits(self.id) {
            let reason = match closed {
                Closed::Owner => Refusal::Closed,
                Closed::Gate => Refusal::Busy,
            };
            return Err(Refused { reason, completion });
        }
        let sequence = state.next_sequence;
        state.next_sequence = Sequence(sequence.0 + 1);
        let job = Arc::new(Job::new(
            sequence,
            self.id,
            Work {
                request,
                deliver: Box::new(move |result, lease| completion.complete(result, lease)),
            },
        ));
        state.queue.push(Arc::clone(&job));
        let wake = self.shared.wake(&mut state);
        drop(state);
        match wake {
            Wake::Done => {}
            Wake::Spawn(spawn) => Arc::clone(&self.shared).spawn(spawn),
            Wake::Stranded => self.shared.fail_stranded(),
        }
        Ok(Ticket {
            shared: Arc::clone(&self.shared),
            job,
        })
    }

    /// Closes the owner: later submits are refused [`Refusal::Closed`], its queued requests
    /// are dropped and its running ones cancelled. Idempotent; never blocks.
    pub fn close(&self) {
        let jobs = self.shared.lock().queue.close(self.id);
        for job in jobs {
            drop(job.cancel());
        }
    }
}

impl Drop for Owner {
    fn drop(&mut self) {
        self.close();
    }
}

/// Cancels one submitted request.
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
    /// Cancels the request: a queued one is removed and never starts; a running one has
    /// its worker's agent shut down, which interrupts it at once unless it is inside a
    /// name lookup or TCP connect (bounded by the connect timeout); one whose worker
    /// already finished it is left alone. The completion is dropped uncalled unless the
    /// worker finished first. Idempotent, and never blocks on I/O.
    pub fn cancel(&self) {
        if let Some(work) = self.job.cancel() {
            self.shared.lock().queue.remove(&self.job);
            // The request and its completion go outside every lock.
            drop(work);
        }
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
            if state.queue.release(held.owner, held.bytes) {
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
