//! The workers: started as requests need them, each owning one agent, each running one
//! request at a time until the client stops.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Arc, PoisonError};

use dekto_core::http::HttpError;
use dekto_thread::Reservation;

use super::job::{Job, Work};
use super::{Held, Lease, Shared, State};
use crate::Agent;

/// What a submit must do once the lock is released.
pub(super) enum Wake {
    /// Nothing more: a free worker was signalled, or every worker is busy and there are
    /// [`Shared::max_workers`] of them.
    Done,
    /// Start a worker.
    Spawn(Spawn),
    /// No worker exists or can start, so nothing would ever run the queue.
    Stranded,
}

/// A worker to start: its number for the thread name, and its place in the client's
/// threads.
pub(super) struct Spawn {
    number: usize,
    reservation: Reservation,
}

impl Shared {
    /// After a request was queued: signals a free worker, and reserves a new one when the
    /// queue is longer than the free workers and fewer than the most run.
    pub(super) fn wake(&self, state: &mut State) -> Wake {
        if state.idle > 0 {
            self.startable.notify_one();
        }
        if state.queue.len() > state.idle
            && state.workers < self.max_workers
            && let Some(threads) = &state.threads
        {
            let reservation = threads.reserve();
            state.workers += 1;
            return Wake::Spawn(Spawn {
                number: state.workers,
                reservation,
            });
        }
        if state.workers == 0 {
            Wake::Stranded
        } else {
            Wake::Done
        }
    }

    /// Starts the worker `spawn` reserved, named `dekto-net-<n>`. If the thread cannot
    /// start and no other worker exists, the queued requests complete as `crashed`.
    pub(super) fn spawn(self: Arc<Self>, spawn: Spawn) {
        let shared = Arc::clone(&self);
        let started = spawn.reservation.spawn(
            std::thread::Builder::new().name(format!("dekto-net-{}", spawn.number)),
            move || shared.run_worker(),
        );
        let mut state = self.lock();
        match (started, &mut state.threads) {
            (Ok(worker), Some(threads)) => threads.adopt(worker),
            // After a stop the thread is left alone; it sees the stop and ends.
            (Ok(_), None) => {}
            (Err(_), _) => {
                state.workers -= 1;
                if state.workers == 0 {
                    drop(state);
                    self.fail_stranded();
                }
            }
        }
    }

    /// With no worker to run them, completes every queued request as `crashed`.
    pub(super) fn fail_stranded(&self) {
        let jobs = {
            let mut state = self.lock();
            if state.workers > 0 {
                return;
            }
            state.queue.drain()
        };
        for job in jobs {
            if let Some(work) = job.cancel() {
                deliver(work.deliver, Err(HttpError::Crashed), Lease { held: None });
            }
        }
    }

    /// One worker's life: requests in FIFO order until the client stops, on an agent that is
    /// rebuilt after each cancel and each panic.
    fn run_worker(self: Arc<Self>) {
        let mut agent = Agent::new(&self.config);
        while let Some(job) = self.next() {
            if self.run(&agent, &job) {
                agent = Agent::new(&self.config);
            }
        }
    }

    /// The next request a worker may start, waiting for one; `None` once the client stops.
    fn next(&self) -> Option<Arc<Job>> {
        let mut state = self.lock();
        loop {
            if !state.open() {
                return None;
            }
            if let Some(job) = state.queue.pop() {
                return Some(job);
            }
            state.idle += 1;
            state = self
                .startable
                .wait(state)
                .unwrap_or_else(PoisonError::into_inner);
            state.idle -= 1;
        }
    }

    /// Runs `job` on `agent` and delivers its result unless it was cancelled, its owner
    /// closed or the client stopped first. Says whether the agent must be rebuilt: it was
    /// shut down by a cancel, or a panic left it in an unknown state.
    fn run(self: &Arc<Self>, agent: &Agent, job: &Job) -> bool {
        let Some(work) = job.start(&agent.agent) else {
            self.lock().queue.finish(job, None);
            return false;
        };
        let Work {
            request,
            deliver: completion,
        } = *work;
        let outcome = catch_unwind(AssertUnwindSafe(|| {
            (self.execute)(agent, &request, &job.cancel)
        }));
        drop(request);
        let cancelled = job.end();
        let (result, panicked) = match outcome {
            Ok(result) => (result, false),
            Err(payload) => {
                // A payload whose own drop panicked would end this worker; one box per
                // crash at most.
                std::mem::forget(payload);
                (Err(HttpError::Crashed), true)
            }
        };
        let bytes = result
            .as_ref()
            .map_or(0, |response| response.body.as_bytes().len());
        let delivered = {
            let mut state = self.lock();
            let charge = (!cancelled && state.open()).then_some(bytes);
            state.queue.finish(job, charge)
        };
        if delivered {
            let held = (bytes > 0).then(|| Held {
                shared: Arc::clone(self),
                owner: job.owner,
                bytes,
            });
            deliver(completion, result, Lease { held });
        } else if let Err(payload) = catch_unwind(AssertUnwindSafe(move || drop(completion))) {
            std::mem::forget(payload);
        }
        cancelled || panicked
    }
}

/// Calls `completion`; a panic in it is the caller's and must not end the worker.
fn deliver(
    completion: super::job::Deliver,
    result: Result<dekto_core::http::HttpResponse, HttpError>,
    lease: Lease,
) {
    if let Err(payload) = catch_unwind(AssertUnwindSafe(move || completion(result, lease))) {
        std::mem::forget(payload);
    }
}
