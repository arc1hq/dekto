//! One submitted request and its slot, the state that closes the cancel race (unit net-d,
//! §4.2): a late cancel must never shut down the agent of the next request on the same
//! worker.

use std::sync::{Mutex, MutexGuard, PoisonError};

use dekto_core::http::{HttpError, HttpRequest, HttpResponse};

use super::{Lease, OwnerId, Sequence};
use crate::Cancel;

/// Hands a request's result to its submitter; the erased form of a
/// [`Complete`](super::Complete).
pub(super) type Deliver = Box<dyn FnOnce(Result<HttpResponse, HttpError>, Lease) + Send>;

/// What a queued request carries until a worker takes it or a cancel drops it.
pub(super) struct Work {
    pub(super) request: HttpRequest,
    pub(super) deliver: Deliver,
}

/// Where a request is.
///
/// - `Queued`: waiting, holding its work.
/// - `Running`: a worker took the work and runs it on the agent this clone shares a pool
///   with; shutting the clone down interrupts exactly that request.
/// - `Done`: finished, cancelled or failed. It holds nothing, so a ticket that outlives the
///   request keeps no body, callback or connection alive.
enum Slot {
    Queued(Box<Work>),
    Running(ureq::Agent),
    Done,
}

/// One request: its place in the queue, its owner, its cancel flag and its slot.
pub(super) struct Job {
    pub(super) sequence: Sequence,
    pub(super) owner: OwnerId,
    pub(super) cancel: Cancel,
    slot: Mutex<Slot>,
}

impl Job {
    pub(super) fn new(sequence: Sequence, owner: OwnerId, work: Work) -> Self {
        Self {
            sequence,
            owner,
            cancel: Cancel::new(),
            slot: Mutex::new(Slot::Queued(Box::new(work))),
        }
    }

    /// The worker takes the request to run it on `agent`, or `None` when it was cancelled
    /// after leaving the queue. The slot holds a clone of `agent` until [`Job::end`].
    pub(super) fn start(&self, agent: &ureq::Agent) -> Option<Box<Work>> {
        let mut slot = self.slot();
        match std::mem::replace(&mut *slot, Slot::Done) {
            Slot::Queued(work) => {
                *slot = Slot::Running(agent.clone());
                Some(work)
            }
            Slot::Done => None,
            Slot::Running(_) => {
                unreachable!("a job leaves the queue once, so only one worker starts it")
            }
        }
    }

    /// The worker is done with the request: from here a cancel touches nothing. Says
    /// whether it was cancelled first, in which case its agent was shut down.
    pub(super) fn end(&self) -> bool {
        *self.slot() = Slot::Done;
        self.cancel.is_cancelled()
    }

    /// Cancels the request: a queued one gives up its work, which the caller drops outside
    /// every lock and the worker then skips; a running one has its flag set and its agent
    /// shut down while the slot is locked, so the shutdown can only reach this request; a
    /// done one is left alone. Idempotent; never waits on I/O.
    pub(super) fn cancel(&self) -> Option<Box<Work>> {
        self.cancel.cancel();
        let mut slot = self.slot();
        match std::mem::replace(&mut *slot, Slot::Done) {
            Slot::Queued(work) => Some(work),
            Slot::Running(agent) => {
                // ureq closes the transports outside its pool lock, so this never waits on
                // the network.
                agent.shutdown();
                None
            }
            Slot::Done => None,
        }
    }

    /// Every critical section is one replacement of the slot (and the shutdown of the agent
    /// taken out of it), so a panic elsewhere cannot leave it half written.
    fn slot(&self) -> MutexGuard<'_, Slot> {
        self.slot.lock().unwrap_or_else(PoisonError::into_inner)
    }
}
