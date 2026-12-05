//! Worker threads that stop together within one bounded wait: the shutdown the runner's
//! native module workers, its storage writer and dekto-net's request workers share.
//!
//! A [`ThreadGroup`] starts named threads and, at [`ThreadGroup::stop`], waits once for all
//! of them, at most a given time, then joins those that ended and detaches the rest. The
//! caller tells its threads to end before the stop (closes their queue, drops their
//! channel); this crate only bounds how long the stop waits for them to do so.
//!
//! This crate depends on std only. It must never have a dependency of any kind, so every
//! crate can use it without building anything else: `pnpm check:repo` enforces that on its
//! manifest.

use std::convert::Infallible;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::thread::{Builder, JoinHandle};
use std::time::Duration;

#[cfg(test)]
mod tests;

/// What a stop did with a group's threads. `joined + detached` is the number of threads
/// the group had started or adopted.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Stopped {
    /// Threads that ended within the wait and were joined, a panicked one among them.
    pub joined: usize,
    /// Threads still running when the wait ran out, left to end with the process.
    pub detached: usize,
}

/// Threads that stop together: [`ThreadGroup::spawn`] starts one directly, and
/// [`ThreadGroup::reserve`], [`Reservation::spawn`] and [`ThreadGroup::adopt`] start one
/// outside whatever lock guards the group.
///
/// Each thread holds one end of a channel on which nothing is ever sent, from before its
/// work starts until after its work has returned or unwound and dropped everything it
/// captured. So once the channel disconnects, every thread's work is over and only its
/// exit (its thread-local destructors) is left.
///
/// Dropping a group without [`ThreadGroup::stop`] detaches every thread at once.
#[derive(Debug)]
pub struct ThreadGroup {
    threads: Vec<JoinHandle<()>>,
    /// Cloned into every reservation; dropped at stop, so `ended` disconnects once the
    /// last thread or unspawned reservation lets its clone go.
    ending: mpsc::Sender<Infallible>,
    ended: mpsc::Receiver<Infallible>,
}

/// The right to start one thread of a [`ThreadGroup`] without access to the group, so a
/// thread can be started outside the lock that guards it. Until it is spawned or dropped it
/// counts as a running thread of the group: a stop waits for it as for one.
#[derive(Debug)]
pub struct Reservation(mpsc::Sender<Infallible>);

/// A thread started from a [`Reservation`]. [`ThreadGroup::adopt`] makes the group join or
/// detach it at stop; dropping it instead detaches it, though a stop that comes before it
/// has ended still waits for it.
#[derive(Debug)]
pub struct Member(JoinHandle<()>);

impl Default for ThreadGroup {
    fn default() -> Self {
        Self::new()
    }
}

impl ThreadGroup {
    /// A group with no threads; nothing starts here.
    #[must_use]
    pub fn new() -> Self {
        let (ending, ended) = mpsc::channel();
        Self {
            threads: Vec::new(),
            ending,
            ended,
        }
    }

    /// The right to start one more thread of this group later, possibly on another thread
    /// and without access to the group.
    #[must_use]
    pub fn reserve(&self) -> Reservation {
        Reservation(self.ending.clone())
    }

    /// Makes `member` one of the threads this group joins or detaches at stop.
    pub fn adopt(&mut self, member: Member) {
        self.threads.push(member.0);
    }

    /// Starts `work` on a new thread `builder` describes (its name, its stack size) and
    /// adds it to the group.
    ///
    /// # Errors
    /// The operating system's error when the thread cannot start; `work` is then dropped
    /// without running, and the group is as it was.
    pub fn spawn<F>(&mut self, builder: Builder, work: F) -> std::io::Result<()>
    where
        F: FnOnce() + Send + 'static,
    {
        let member = self.reserve().spawn(builder, work)?;
        self.adopt(member);
        Ok(())
    }

    /// Stops the group: waits once, at most `wait`, for every thread and unspawned
    /// reservation to end, then joins the threads that ended and detaches the rest.
    ///
    /// - The wait ends as soon as the last thread's work is over, so a group whose threads
    ///   have all ended returns without waiting. Past `wait` it adds only the joining of
    ///   threads whose work is over, which waits for their exit alone: std reports a
    ///   thread finished before its thread-local destructors run, so `is_finished` cannot
    ///   bound that either, and `JoinHandle` has no timed join.
    /// - A thread whose work panicked counts as joined. Its panic is not propagated, and
    ///   its payload is leaked rather than dropped, since a payload whose drop panics would
    ///   panic the stop.
    /// - A detached thread keeps running. Nothing waits for it again, so it ends when its
    ///   work returns or with the process, whichever comes first.
    #[must_use]
    pub fn stop(self, wait: Duration) -> Stopped {
        let Self {
            threads,
            ending,
            ended,
        } = self;
        drop(ending);
        // One wait for all: it ends early once the last thread has ended.
        let all_ended = match ended.recv_timeout(wait) {
            Ok(never) => match never {},
            Err(RecvTimeoutError::Disconnected) => true,
            Err(RecvTimeoutError::Timeout) => false,
        };
        let mut stopped = Stopped::default();
        for thread in threads {
            if all_ended || thread.is_finished() {
                // A thread's panic has nobody left to report to.
                if let Err(payload) = thread.join() {
                    std::mem::forget(payload);
                }
                stopped.joined += 1;
            } else {
                stopped.detached += 1;
            }
        }
        stopped
    }
}

impl Reservation {
    /// Starts `work` on a new thread `builder` describes. The thread holds this
    /// reservation's place in the group until `work` has returned or unwound and dropped
    /// everything it captured.
    ///
    /// # Errors
    /// The operating system's error when the thread cannot start; `work` and the
    /// reservation are then dropped, so a stop no longer waits for it.
    pub fn spawn<F>(self, builder: Builder, work: F) -> std::io::Result<Member>
    where
        F: FnOnce() + Send + 'static,
    {
        let ending = self.0;
        builder
            .spawn(move || {
                work();
                drop(ending);
            })
            .map(Member)
    }
}
