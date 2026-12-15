//! The clock: one thread per client that ends a body once it is due, whatever its reader is
//! doing (NET-STREAM, "The clock"). A reader looks at its limits between two reads only, and
//! one read can go on for as long as a server sends bytes that yield nothing.
//!
//! It starts with the first opened body, sleeps until the earliest due time of the bodies
//! being read, and sleeps without a time while there is none.

use std::sync::{Arc, PoisonError};
use std::time::{Duration, Instant};

use super::job::Job;
use super::{Shared, State};

/// The clock's part of the client's state.
#[derive(Default)]
pub(super) struct Clock {
    started: bool,
    /// Counts what the clock has to look at again. It looks without the client's lock, so it
    /// compares this before it sleeps.
    changes: u64,
    sleep: Sleep,
}

/// What the clock thread is doing.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum Sleep {
    /// Not started, or looking at the bodies.
    #[default]
    No,
    /// Asleep until the earliest of them is due.
    Until(Instant),
    /// Asleep until it is woken, since no body is being read.
    Idle,
}

impl Shared {
    /// Starts the clock's thread unless it runs. False when it cannot start: then no body may
    /// be read, since nothing would bound it.
    pub(super) fn start_clock(self: &Arc<Self>) -> bool {
        let reservation = {
            let mut state = self.lock();
            let state = &mut *state;
            match &state.threads {
                Some(threads) if !state.clock.started => {
                    state.clock.started = true;
                    threads.reserve()
                }
                // Stopped: every body is being cancelled.
                _ => return true,
            }
        };
        let shared = Arc::clone(self);
        let started = reservation.spawn(
            std::thread::Builder::new().name("dekto-net-clock".to_owned()),
            move || shared.run_clock(),
        );
        let mut state = self.lock();
        let Ok(clock) = started else {
            state.clock.started = false;
            return false;
        };
        if let Some(threads) = &mut state.threads {
            threads.adopt(clock);
        }
        true
    }

    /// A body being read is due at `due`, or never. Wakes the clock if it would sleep past
    /// that.
    pub(super) fn watch(&self, state: &mut State, due: Option<Instant>) {
        let covered = match (state.clock.sleep, due) {
            (Sleep::Until(wakes), Some(due)) => wakes <= due,
            (Sleep::Until(_), None) => true,
            (Sleep::Idle | Sleep::No, _) => false,
        };
        if !covered {
            self.look_again(state);
        }
    }

    /// Makes the clock look at every body again.
    pub(super) fn look_again(&self, state: &mut State) {
        state.clock.changes += 1;
        self.due.notify_one();
    }

    /// Lets the clock sleep without a time if no body is being read any more, rather than be
    /// woken later for nothing. One that is looking may have seen the last body still being
    /// read, so it is told too.
    pub(super) fn unwatch(&self, state: &mut State) {
        if state.clock.sleep != Sleep::Idle && state.queue.being_read().next().is_none() {
            self.look_again(state);
        }
    }

    fn run_clock(self: Arc<Self>) {
        loop {
            let (seen, jobs) = {
                let state = self.lock();
                if !state.open() {
                    return;
                }
                let jobs: Vec<Arc<Job>> = state.queue.being_read().cloned().collect();
                (state.clock.changes, jobs)
            };
            let mut next = if jobs.is_empty() {
                Sleep::Idle
            } else {
                Sleep::No
            };
            for job in jobs {
                let now = Instant::now();
                let Some(left) = self.time_out_if_due(&job, now) else {
                    continue;
                };
                next = match (next, now.checked_add(left)) {
                    (Sleep::Until(at), Some(due)) => Sleep::Until(at.min(due)),
                    (_, Some(due)) => Sleep::Until(due),
                    // Further off than time goes.
                    (next, None) => next,
                };
            }
            if !self.sleep(seen, next) {
                return;
            }
        }
    }

    /// Ends the body of `job` with `timeout` if it is due at `now`, the pipe first and then
    /// the agent. Otherwise how long it still has, or `None` when it has ended.
    fn time_out_if_due(self: &Arc<Self>, job: &Arc<Job>, now: Instant) -> Option<Duration> {
        let Some(body) = job.body() else {
            unreachable!("a job whose body is being read has one")
        };
        let Some(step) = body.pipe.expire(now) else {
            return body.pipe.due_in(now);
        };
        job.shut_down();
        self.settle(job, body, step);
        None
    }

    /// Sleeps as `next` says unless something changed since `seen`. False once the client
    /// stops.
    fn sleep(&self, seen: u64, next: Sleep) -> bool {
        let mut state = self.lock();
        while state.open() && state.clock.changes == seen {
            let left = match next {
                Sleep::Until(at) => match at.checked_duration_since(Instant::now()) {
                    Some(left) if !left.is_zero() => Some(left),
                    _ => break,
                },
                Sleep::Idle | Sleep::No => None,
            };
            state.clock.sleep = if left.is_some() { next } else { Sleep::Idle };
            #[cfg(test)]
            self.reports.sleeps(Slept {
                sleep: state.clock.sleep,
                seen,
            });
            state = match left {
                Some(left) => {
                    self.due
                        .wait_timeout(state, left)
                        .unwrap_or_else(PoisonError::into_inner)
                        .0
                }
                None => self.due.wait(state).unwrap_or_else(PoisonError::into_inner),
            };
        }
        state.clock.sleep = Sleep::No;
        state.open()
    }
}

/// What the clock tells a test each time it goes to sleep.
#[cfg(test)]
pub(super) struct Slept {
    pub(super) sleep: Sleep,
    /// How many changes it had seen.
    pub(super) seen: u64,
}

#[cfg(test)]
impl Clock {
    pub(super) fn has_started(&self) -> bool {
        self.started
    }

    pub(super) fn sleep(&self) -> Sleep {
        self.sleep
    }

    /// How often it was told to look again.
    pub(super) fn changes(&self) -> u64 {
        self.changes
    }
}
