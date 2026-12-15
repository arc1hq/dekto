//! One submitted request and its slot, the state that closes the cancel race (unit net-d,
//! §4.2): a late cancel, or a late timeout, must never shut down the agent of the next
//! request on the same worker.

use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};

use dekto_core::http::HttpRequest;

use super::pipe::Pipe;
use super::{OwnerId, Receive, Sequence};
use crate::exchange::Bound;
use crate::{Cancel, StreamSwitch};

/// What a queued request carries until a worker takes it or a cancel drops it.
pub(super) struct Work {
    pub(super) request: HttpRequest,
    pub(super) receiver: Arc<dyn Receive>,
    pub(super) want: Want,
}

/// How much of the body is wanted when the request is submitted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Want {
    /// All of it at once, as [`Owner::submit`](super::Owner::submit) does. It can never be
    /// held or a stream, so ureq bounds the whole exchange.
    Whole,
    /// That is said later, with [`Ticket::read`](super::Ticket::read).
    Asked,
}

impl Want {
    pub(super) fn bound(self) -> Bound {
        match self {
            Self::Whole => Bound::Exchange,
            Self::Asked => Bound::Head,
        }
    }
}

/// Where a request is.
///
/// - `Queued`: waiting, holding its work.
/// - `Running`: a thread took the work and runs it on the agent this clone shares a pool
///   with; shutting the clone down interrupts exactly that request.
/// - `Shut`: the same, but that agent was shut down, so nothing can run on it again.
/// - `Done`: finished, or cancelled before it ran. It holds nothing.
enum Slot {
    Queued(Box<Work>),
    Running(ureq::Agent),
    Shut,
    Done,
}

/// Whether the agent a request ran on can run another.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum AgentIs {
    Usable,
    /// It was shut down, or a panic left it in an unknown state.
    Spent,
}

/// What a cancel leaves its caller to do, outside the slot's lock.
pub(super) enum Left<'job> {
    /// Nothing: the request is over, or its thread sees the shutdown.
    Nothing,
    /// Drop the work of a request that never ran.
    Work(Box<Work>),
    /// End the pipe, and only then [`Job::shut_down`].
    Body(&'job Body),
}

/// The body of a request whose head has arrived, which outlives its thread: a stream that has
/// ended still has what JS has not read.
pub(super) struct Body {
    pub(super) pipe: Arc<Pipe>,
    /// Used once the body is held or a stream.
    pub(super) switch: StreamSwitch,
    /// `None` once the last call was made, or nothing may be.
    receiver: Mutex<Option<Arc<dyn Receive>>>,
}

impl Body {
    pub(super) fn new(pipe: Arc<Pipe>, switch: StreamSwitch, receiver: Arc<dyn Receive>) -> Self {
        Self {
            pipe,
            switch,
            receiver: Mutex::new(Some(receiver)),
        }
    }

    /// The receiver, for a call that others follow.
    pub(super) fn receiver(&self) -> Option<Arc<dyn Receive>> {
        self.lock().clone()
    }

    /// The receiver, for the last call or to drop it.
    pub(super) fn take_receiver(&self) -> Option<Arc<dyn Receive>> {
        self.lock().take()
    }

    /// Every critical section copies or takes one pointer.
    fn lock(&self) -> MutexGuard<'_, Option<Arc<dyn Receive>>> {
        self.receiver.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// One request: its place in the queue, its owner, its slot, its cancel flag, and its body
/// once there is one.
pub(super) struct Job {
    pub(super) sequence: Sequence,
    pub(super) owner: OwnerId,
    /// Set together with the agent's shutdown, and like it never before the pipe has ended:
    /// the reader reports it as an error of the body.
    pub(super) cancel: Cancel,
    slot: Mutex<Slot>,
    /// Set at most once, under the slot's lock.
    body: OnceLock<Body>,
}

impl Job {
    pub(super) fn new(sequence: Sequence, owner: OwnerId, work: Work) -> Self {
        Self {
            sequence,
            owner,
            cancel: Cancel::new(),
            slot: Mutex::new(Slot::Queued(Box::new(work))),
            body: OnceLock::new(),
        }
    }

    /// A worker takes the request to run it on `agent`, or `None` when it was cancelled
    /// after leaving the queue. The slot holds a clone of `agent` until [`Job::end`].
    pub(super) fn start(&self, agent: &ureq::Agent) -> Option<Box<Work>> {
        let mut slot = self.slot();
        match std::mem::replace(&mut *slot, Slot::Done) {
            Slot::Queued(work) => {
                *slot = Slot::Running(agent.clone());
                Some(work)
            }
            Slot::Done => None,
            Slot::Running(_) | Slot::Shut => {
                unreachable!("a job leaves the queue once, so only one worker starts it")
            }
        }
    }

    /// The head has arrived: from here an ending ends `body`'s pipe first.
    ///
    /// # Errors
    /// `body` back when the request was cancelled before.
    pub(super) fn publish(&self, body: Body) -> Result<&Body, Body> {
        let slot = self.slot();
        if !matches!(*slot, Slot::Running(_)) {
            return Err(body);
        }
        Ok(self.body.get_or_init(|| body))
    }

    /// The request's body, once its head has arrived.
    pub(super) fn body(&self) -> Option<&Body> {
        self.body.get()
    }

    /// The thread is done with the request: from here nothing reaches the agent through it.
    pub(super) fn end(&self) -> AgentIs {
        match std::mem::replace(&mut *self.slot(), Slot::Done) {
            Slot::Running(_) => AgentIs::Usable,
            Slot::Shut => AgentIs::Spent,
            Slot::Queued(_) | Slot::Done => {
                unreachable!("the thread that started a job ends it, once")
            }
        }
    }

    /// Cancels the request as far as its slot goes: a queued one gives up its work, and the
    /// worker then skips it; one that waits for its head is shut down; one with a body is
    /// left to the caller, because its pipe has to end first. Idempotent; never waits on I/O.
    pub(super) fn cancel(&self) -> Left<'_> {
        let mut slot = self.slot();
        if let Some(body) = self.body.get() {
            return Left::Body(body);
        }
        self.cancel.cancel();
        match std::mem::replace(&mut *slot, Slot::Done) {
            Slot::Queued(work) => Left::Work(work),
            Slot::Running(agent) => {
                *slot = Slot::Shut;
                agent.shutdown();
                Left::Nothing
            }
            over @ (Slot::Shut | Slot::Done) => {
                *slot = over;
                Left::Nothing
            }
        }
    }

    /// Shuts the request's agent down if the request still runs on it, which ends a read that
    /// waits on the network. Only for a body whose pipe has ended: what such a read returns
    /// can look like the body's clean end. Idempotent; never waits on I/O.
    pub(super) fn shut_down(&self) {
        self.cancel.cancel();
        let mut slot = self.slot();
        match std::mem::replace(&mut *slot, Slot::Done) {
            Slot::Running(agent) => {
                *slot = Slot::Shut;
                // Under the slot's lock, so it can only reach this request. ureq closes the
                // transports outside its pool lock, so it never waits on the network.
                agent.shutdown();
            }
            other => *slot = other,
        }
    }

    /// Every critical section is one change of the slot, with the shutdown of the agent in
    /// it or the publishing of the body, so a panic elsewhere cannot leave it half written.
    fn slot(&self) -> MutexGuard<'_, Slot> {
        self.slot.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[cfg(test)]
mod tests;
