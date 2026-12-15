//! What each of the client's threads counts as: a worker, which takes requests, or lent to
//! one body that can take as long as JS likes (NET-STREAM, "Lending").
//!
//! Every thread starts as a worker. When the body it reads is held or made a stream, the
//! body is lent the thread, and the worker's place is free for a replacement. At the most
//! lent bodies there can be, a further one keeps its thread in the worker's place until
//! another ends.

use std::collections::BTreeSet;

use super::Sequence;

/// The most threads of each kind a client runs.
#[derive(Debug, Clone, Copy)]
pub(super) struct Most {
    pub(super) workers: usize,
    pub(super) lent: usize,
}

/// The counts behind the client's lock.
///
/// Invariants, upheld by every method:
/// - `workers` and `lent` never pass their most, and together they are the client's threads,
///   started or being started.
/// - `kept` is empty unless `lent` is at its most, and every body in it has one of `workers`
///   reading it.
pub(super) struct Pool {
    most: Most,
    /// Threads that count as workers.
    workers: usize,
    /// Workers waiting for a request.
    idle: usize,
    /// The bodies that have a thread of their own.
    lent: BTreeSet<Sequence>,
    /// The bodies that should have one, oldest first.
    kept: BTreeSet<Sequence>,
    /// Threads ever started.
    started: u64,
}

/// What a thread does once the body it read is done with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Then {
    /// It is a worker, and takes the next request.
    Work,
    /// It ends: its place was taken, and every worker's place is.
    End,
}

/// A thread's number, 1 for the first, never used again.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct ThreadNumber(pub(super) u64);

impl Pool {
    pub(super) fn new(most: Most) -> Self {
        Self {
            most,
            workers: 0,
            idle: 0,
            lent: BTreeSet::new(),
            kept: BTreeSet::new(),
            started: 0,
        }
    }

    pub(super) fn workers(&self) -> usize {
        self.workers
    }

    pub(super) fn idle(&self) -> usize {
        self.idle
    }

    /// A worker starts waiting for a request.
    pub(super) fn rest(&mut self) {
        self.idle += 1;
    }

    /// A waiting worker looks again.
    pub(super) fn rouse(&mut self) {
        self.idle -= 1;
    }

    /// Counts a new worker if `queued` requests are more than the free workers can take and a
    /// worker's place is free. The caller starts its thread.
    pub(super) fn hire(&mut self, queued: usize) -> Option<ThreadNumber> {
        if queued <= self.idle || self.workers >= self.most.workers {
            return None;
        }
        self.workers += 1;
        self.started += 1;
        Some(ThreadNumber(self.started))
    }

    /// The thread of a worker just hired could not start.
    pub(super) fn unhire(&mut self) {
        self.workers -= 1;
    }

    /// `body` was held or made a stream while a worker reads it. Its thread stops counting as
    /// a worker, unless the most bodies have one already.
    pub(super) fn lend(&mut self, body: Sequence) {
        if self.lent.len() < self.most.lent {
            self.lent.insert(body);
            self.workers -= 1;
        } else {
            self.kept.insert(body);
        }
    }

    /// The thread that ran `request` is done with it. The thread of a lent body hands its
    /// place to the oldest body still waiting for one and takes that body's worker's place;
    /// with none waiting it takes a free worker's place, if there is one.
    pub(super) fn finish(&mut self, request: Sequence) -> Then {
        self.kept.remove(&request);
        if !self.lent.remove(&request) {
            return Then::Work;
        }
        if let Some(kept) = self.kept.pop_first() {
            self.lent.insert(kept);
            return Then::Work;
        }
        if self.workers >= self.most.workers {
            return Then::End;
        }
        self.workers += 1;
        Then::Work
    }

    /// How many bodies have a thread of their own, and how many wait for one.
    #[cfg(test)]
    pub(super) fn lent(&self) -> (usize, usize) {
        (self.lent.len(), self.kept.len())
    }
}

#[cfg(test)]
mod tests;
