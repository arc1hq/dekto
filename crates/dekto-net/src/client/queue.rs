//! The client's queue: one FIFO over every owner's requests, ordered by submission, with
//! each owner's byte gate, and the requests that left it and are not over. Every operation
//! on a request is a map lookup, insert or removal, so nothing is quadratic in the number of
//! queued requests.

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use dekto_core::http::MAX_UNTAKEN_BYTES;

use super::job::Job;
use super::pipe::Gate;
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

/// Why an owner cannot submit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Closed {
    /// The owner was closed.
    Owner,
    /// Its untaken bytes, delivered or still in a pipe, are at the cap.
    Gate,
}

/// A request a worker has taken, until it is over: its thread is done with it, and its
/// receiver has had its last call or will get none.
struct Running {
    job: Arc<Job>,
    stage: Stage,
}

/// How far a running request has come.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Stage {
    /// Its thread has not handed out a head.
    Opening,
    /// Its head is out and its thread reads the body, under the clock's limits.
    Reading,
    /// Nothing more goes to its receiver, and its thread is not done yet.
    Over,
    /// Its thread is done, and JS has not asked for all of the stream.
    Unread,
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
/// - `held` is kept apart from the leases and from the owner's entry, because a pipe's
///   changes can come in any order and after everything else: it has an entry for exactly
///   the owners whose changes so far do not add up to zero.
#[derive(Default)]
pub(super) struct Queue {
    owners: HashMap<OwnerId, OwnerQueue>,
    ready: BTreeMap<Sequence, OwnerId>,
    /// Requests queued over all owners.
    len: usize,
    running: BTreeMap<Sequence, Running>,
    /// The bytes each owner's pipes hold against its gate. Below zero while a release has
    /// overtaken its charge.
    held: HashMap<OwnerId, isize>,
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
            Some(_) if self.is_full(owner) => Err(Closed::Gate),
            Some(_) => Ok(()),
        }
    }

    /// Whether `owner` is neither closed nor forgotten since.
    pub(super) fn is_open(&self, owner: OwnerId) -> bool {
        self.owners.get(&owner).is_some_and(|queue| !queue.closed)
    }

    /// Whether the bytes of `owner` that JS has not taken, delivered or still in a pipe, are
    /// at the cap.
    fn is_full(&self, owner: OwnerId) -> bool {
        let untaken = self.owners.get(&owner).map_or(0, |queue| queue.untaken);
        let held = self.held.get(&owner).copied().unwrap_or(0);
        untaken.cast_signed().saturating_add(held) >= MAX_UNTAKEN_BYTES.cast_signed()
    }

    /// Whether `owner` has a request a worker may start now.
    pub(super) fn is_ready(&self, owner: OwnerId) -> bool {
        self.owners
            .get(&owner)
            .is_some_and(|queue| queue.ready_key.is_some())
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
        self.running.insert(
            sequence,
            Running {
                job: Arc::clone(&job),
                stage: Stage::Opening,
            },
        );
        Some(job)
    }

    /// The thread of `job` handed its head out and reads its body from here.
    pub(super) fn reading(&mut self, job: &Job) {
        if let Some(running) = self.running.get_mut(&job.sequence)
            && running.stage == Stage::Opening
        {
            running.stage = Stage::Reading;
        }
    }

    /// The requests whose bodies are being read.
    pub(super) fn being_read(&self) -> impl Iterator<Item = &Arc<Job>> {
        self.running
            .values()
            .filter(|running| running.stage == Stage::Reading)
            .map(|running| &running.job)
    }

    /// Whether a thread is still on `job`.
    pub(super) fn has_thread(&self, job: &Job) -> bool {
        self.running
            .get(&job.sequence)
            .is_some_and(|running| running.stage != Stage::Unread)
    }

    /// Nothing more goes to the receiver of `job`. Idempotent.
    pub(super) fn over(&mut self, job: &Job) {
        match self.running.get_mut(&job.sequence) {
            Some(Running {
                stage: Stage::Unread,
                ..
            }) => {
                self.running.remove(&job.sequence);
                self.forget_if_done(job.owner);
            }
            Some(running) => running.stage = Stage::Over,
            // It was over before.
            None => {}
        }
    }

    /// The thread of `job` is done with it. A stream with bytes or an ending JS has not asked
    /// for stays, so that closing its owner still finds it.
    pub(super) fn finish(&mut self, job: &Job) {
        match self.running.get_mut(&job.sequence) {
            Some(running) if running.stage == Stage::Reading => running.stage = Stage::Unread,
            _ => {
                self.running.remove(&job.sequence);
                self.forget_if_done(job.owner);
            }
        }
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

    /// Charges `bytes` about to be delivered to `owner`, for a lease to release, and says
    /// whether they may be: not once it is closed.
    pub(super) fn charge(&mut self, owner: OwnerId, bytes: usize) -> bool {
        match self.owners.get_mut(&owner) {
            Some(queue) if !queue.closed => {
                queue.untaken += bytes;
                self.refresh(owner);
                true
            }
            _ => false,
        }
    }

    /// Adds a change in what one of `owner`'s pipes holds. The owner may be closed, and even
    /// forgotten.
    pub(super) fn hold(&mut self, owner: OwnerId, gate: Gate) {
        let change = match gate {
            Gate::Same => return,
            Gate::Charge(bytes) => bytes.cast_signed(),
            Gate::Release(bytes) => -bytes.cast_signed(),
        };
        let held = self.held.entry(owner).or_default();
        *held += change;
        if *held == 0 {
            self.held.remove(&owner);
        }
        self.refresh(owner);
    }

    /// A lease gave back `bytes` of `owner`'s untaken bytes.
    pub(super) fn release(&mut self, owner: OwnerId, bytes: usize) {
        let Some(queue) = self.owners.get_mut(&owner) else {
            unreachable!("an owner's entry exists while a lease holds bytes against it");
        };
        debug_assert!(
            queue.untaken >= bytes,
            "a lease releases what it was charged"
        );
        queue.untaken -= bytes;
        self.refresh(owner);
        self.forget_if_done(owner);
    }

    /// Closes `owner`: it submits nothing more, and its queued requests and its running ones,
    /// unread streams included, are returned for the caller to cancel outside the lock.
    /// Nothing the second time.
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
                .filter(|running| running.job.owner == owner)
                .map(|running| Arc::clone(&running.job)),
        );
        self.forget_if_done(owner);
        jobs
    }

    /// Takes every queued request, for the caller to cancel outside the lock. Owners keep
    /// their accounting, for leases still held.
    pub(super) fn drain(&mut self) -> Vec<Arc<Job>> {
        self.ready.clear();
        self.len = 0;
        let mut jobs = Vec::new();
        for queue in self.owners.values_mut() {
            queue.ready_key = None;
            jobs.extend(std::mem::take(&mut queue.queued).into_values());
        }
        jobs
    }

    /// Every running request, for a stop to cancel outside the lock.
    pub(super) fn running(&self) -> impl Iterator<Item = &Arc<Job>> {
        self.running.values().map(|running| &running.job)
    }

    /// Restores the `ready` invariant for `owner` after its queue, gate or state changed.
    fn refresh(&mut self, owner: OwnerId) {
        let full = self.is_full(owner);
        let Some(queue) = self.owners.get_mut(&owner) else {
            return;
        };
        if let Some(key) = queue.ready_key.take() {
            self.ready.remove(&key);
        }
        if !queue.closed
            && !full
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
            && !self
                .running
                .values()
                .any(|running| running.job.owner == owner);
        if done {
            self.owners.remove(&owner);
        }
    }
}

/// What an owner has against its gate, for tests.
#[cfg(test)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Account {
    /// Delivered and not released by its lease.
    pub(super) leased: usize,
    /// The sum of its pipes' changes.
    pub(super) held: isize,
}

#[cfg(test)]
impl Queue {
    /// `owner`'s account, also once it is forgotten.
    pub(super) fn account(&self, owner: OwnerId) -> Account {
        Account {
            leased: self.owners.get(&owner).map_or(0, |queue| queue.untaken),
            held: self.held.get(&owner).copied().unwrap_or(0),
        }
    }

    /// Whether anything is left of any request or owner but the open owners' empty entries.
    pub(super) fn is_settled(&self) -> bool {
        self.running.is_empty()
            && self.held.is_empty()
            && self
                .owners
                .values()
                .all(|queue| !queue.closed && queue.untaken == 0 && queue.queued.is_empty())
    }
}

#[cfg(test)]
mod tests;
