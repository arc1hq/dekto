//! The client's queue: one FIFO over every owner's requests, ordered by submission, with
//! each owner's byte gate. Every operation is a map lookup, insert or removal, so nothing
//! is quadratic in the number of queued requests.

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use dekto_core::http::MAX_UNTAKEN_BYTES;

use super::job::Job;
use super::{OwnerId, Sequence};

/// One owner's queued requests and accounting.
#[derive(Default)]
struct OwnerQueue {
    queued: BTreeMap<Sequence, Arc<Job>>,
    /// Response bytes delivered and not yet released by their lease.
    untaken: usize,
    closed: bool,
    /// This owner's key in [`Queue::ready`], when it has one.
    ready_key: Option<Sequence>,
}

impl OwnerQueue {
    /// Whether a worker may start this owner's next request: it is open and its delivered
    /// but untaken bytes are under the cap.
    fn open_gate(&self) -> bool {
        !self.closed && self.untaken < MAX_UNTAKEN_BYTES
    }
}

/// Why an owner cannot submit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Closed {
    /// The owner was closed.
    Owner,
    /// Its delivered but untaken bytes are at the cap.
    Gate,
}

/// The queue and the owners' accounting.
///
/// Invariants, upheld by every method:
/// - `ready` holds, for each owner whose gate is open and whose queue is not empty, the
///   sequence of its oldest request, and nothing else; the owner's `ready_key` names that
///   entry. So the first entry of `ready` is the oldest request any worker may start.
/// - An owner's entry exists from [`Queue::add_owner`] until it is closed with nothing
///   queued, nothing running and no untaken bytes; while a lease holds bytes against an
///   owner, its entry exists.
#[derive(Default)]
pub(super) struct Queue {
    owners: HashMap<OwnerId, OwnerQueue>,
    ready: BTreeMap<Sequence, OwnerId>,
    /// Requests queued over all owners.
    len: usize,
    /// Requests workers have taken and not finished, at most one per worker.
    running: BTreeMap<Sequence, Arc<Job>>,
}

impl Queue {
    pub(super) fn add_owner(&mut self, owner: OwnerId) {
        self.owners.insert(owner, OwnerQueue::default());
    }

    /// Whether `owner` may submit a request now.
    ///
    /// # Errors
    /// Why it may not.
    pub(super) fn admits(&self, owner: OwnerId) -> Result<(), Closed> {
        match self.owners.get(&owner) {
            // Forgotten owners are closed ones.
            None => Err(Closed::Owner),
            Some(queue) if queue.closed => Err(Closed::Owner),
            Some(queue) if queue.untaken >= MAX_UNTAKEN_BYTES => Err(Closed::Gate),
            Some(_) => Ok(()),
        }
    }

    /// Queues `job` behind every request submitted before it; its owner was just admitted
    /// ([`Queue::admits`]) under the same lock.
    pub(super) fn push(&mut self, job: Arc<Job>) {
        let owner = job.owner;
        let Some(queue) = self.owners.get_mut(&owner) else {
            unreachable!("push follows a successful admits under the same lock");
        };
        queue.queued.insert(job.sequence, job);
        self.len += 1;
        self.refresh(owner);
    }

    /// Requests queued over all owners.
    pub(super) fn len(&self) -> usize {
        self.len
    }

    /// Takes the oldest request whose owner's gate is open and records it as running.
    pub(super) fn pop(&mut self) -> Option<Arc<Job>> {
        let (sequence, owner) = self.ready.pop_first()?;
        let Some(queue) = self.owners.get_mut(&owner) else {
            unreachable!("a ready entry names a live owner");
        };
        queue.ready_key = None;
        let Some(job) = queue.queued.remove(&sequence) else {
            unreachable!("a ready entry is its owner's oldest queued request");
        };
        self.len -= 1;
        self.refresh(owner);
        self.running.insert(sequence, Arc::clone(&job));
        Some(job)
    }

    /// Takes `job` out of the queue if it is still there; a worker may have taken it first.
    pub(super) fn remove(&mut self, job: &Job) {
        let Some(queue) = self.owners.get_mut(&job.owner) else {
            // A closed owner's queue was emptied by the close.
            return;
        };
        if queue.queued.remove(&job.sequence).is_some() {
            self.len -= 1;
            self.refresh(job.owner);
            self.forget_if_done(job.owner);
        }
    }

    /// A worker finished `job`. When `bytes` is given and its owner is open, those bytes
    /// are charged to the owner, the owner's gate closes at the cap, and the result may be
    /// delivered (true).
    pub(super) fn finish(&mut self, job: &Job, bytes: Option<usize>) -> bool {
        self.running.remove(&job.sequence);
        let delivered = match (bytes, self.owners.get_mut(&job.owner)) {
            (Some(bytes), Some(queue)) if !queue.closed => {
                queue.untaken += bytes;
                self.refresh(job.owner);
                true
            }
            _ => false,
        };
        self.forget_if_done(job.owner);
        delivered
    }

    /// A lease gave back `bytes` of `owner`'s untaken bytes. Says whether this opened the
    /// owner's gate on a queued request.
    pub(super) fn release(&mut self, owner: OwnerId, bytes: usize) -> bool {
        let Some(queue) = self.owners.get_mut(&owner) else {
            unreachable!("an owner's entry exists while a lease holds bytes against it");
        };
        debug_assert!(
            queue.untaken >= bytes,
            "a lease releases what it was charged"
        );
        let was_ready = queue.ready_key.is_some();
        queue.untaken -= bytes;
        self.refresh(owner);
        let ready = self
            .owners
            .get(&owner)
            .is_some_and(|queue| queue.ready_key.is_some());
        self.forget_if_done(owner);
        ready && !was_ready
    }

    /// Closes `owner`: it submits nothing more, and its queued requests and the requests
    /// running for it are returned for the caller to cancel outside the lock. Nothing the
    /// second time.
    pub(super) fn close(&mut self, owner: OwnerId) -> Vec<Arc<Job>> {
        let Some(queue) = self.owners.get_mut(&owner) else {
            return Vec::new();
        };
        if queue.closed {
            return Vec::new();
        }
        queue.closed = true;
        let queued = std::mem::take(&mut queue.queued);
        self.len -= queued.len();
        self.refresh(owner);
        let mut jobs: Vec<Arc<Job>> = queued.into_values().collect();
        jobs.extend(
            self.running
                .values()
                .filter(|job| job.owner == owner)
                .cloned(),
        );
        self.forget_if_done(owner);
        jobs
    }

    /// Empties the queue for a stop: every queued and running request, for the caller to
    /// cancel outside the lock. Owners keep their accounting, for leases still held.
    pub(super) fn drain(&mut self) -> Vec<Arc<Job>> {
        self.ready.clear();
        self.len = 0;
        let mut jobs: Vec<Arc<Job>> = self.running.values().cloned().collect();
        for queue in self.owners.values_mut() {
            queue.ready_key = None;
            jobs.extend(std::mem::take(&mut queue.queued).into_values());
        }
        jobs
    }

    /// Restores the `ready` invariant for `owner` after its queue, gate or state changed.
    fn refresh(&mut self, owner: OwnerId) {
        let Some(queue) = self.owners.get_mut(&owner) else {
            return;
        };
        if let Some(key) = queue.ready_key.take() {
            self.ready.remove(&key);
        }
        if queue.open_gate()
            && let Some(&head) = queue.queued.keys().next()
        {
            self.ready.insert(head, owner);
            queue.ready_key = Some(head);
        }
    }

    /// Drops `owner`'s entry once nothing can refer to it again: closed, with nothing
    /// queued, nothing running and no bytes held by a lease.
    fn forget_if_done(&mut self, owner: OwnerId) {
        let Some(queue) = self.owners.get(&owner) else {
            return;
        };
        let done = queue.closed
            && queue.queued.is_empty()
            && queue.untaken == 0
            && !self.running.values().any(|job| job.owner == owner);
        if done {
            self.owners.remove(&owner);
        }
    }
}
