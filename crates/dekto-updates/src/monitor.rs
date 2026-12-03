//! Deciding whether a trial launch was healthy, from the session's signals and the time.
//!
//! [`TrialMonitor`] reads no clock: every event carries `at`, the monotonic time since the
//! launch, so the runner owns timing and tests are exact. The verdict depends only on the
//! events' timestamps, not on the order a timer and a session signal happen to arrive in:
//! before an event is applied, every deadline its `at` has reached is applied first.

use std::time::Duration;

/// How long a trial must stay up after its first commit, with no stop, to be healthy.
pub const SETTLE: Duration = Duration::from_secs(10);

/// How long after launch a trial has to reach its first commit; one that has not is bad
/// (a bundle that spins or never renders produces no stop).
pub const STARTUP_DEADLINE: Duration = Duration::from_secs(30);

/// Why a trial was judged bad.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RejectReason {
    /// The session stopped (uncaught exception, renderer rejection, decode or version error,
    /// out of memory, failure to start) before the trial was committed.
    Stopped,
    /// No first commit reached the tree within [`STARTUP_DEADLINE`] of launch.
    NoFirstCommit,
}

/// What a trial launch has shown so far.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    /// Nothing decided yet.
    Pending,
    /// The trial is healthy: commit it.
    Commit,
    /// The trial is bad: reject it.
    Reject(RejectReason),
    /// The app quit cleanly before the trial showed anything: the launch does not count.
    Inconclusive,
}

/// Where the trial is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phase {
    /// No first commit yet.
    Starting,
    /// The first commit reached the tree at `applied_at`.
    Applied { applied_at: Duration },
    /// A verdict other than [`Verdict::Pending`]; nothing changes it.
    Decided(Verdict),
}

/// The state machine that judges one trial launch.
///
/// Rules, with `at` the time since launch:
/// - no first commit (`applied`) by [`STARTUP_DEADLINE`]: `Reject(NoFirstCommit)`;
/// - [`SETTLE`] after the first commit with no stop: `Commit`;
/// - a clean quit after the first commit: `Commit`; before it: `Inconclusive`;
/// - a stop before the verdict: `Reject(Stopped)`.
///
/// A deadline is reached when `at` is at or past it, and it applies before an event with
/// the same `at`: a first commit at exactly [`STARTUP_DEADLINE`] is too late, and a stop at
/// exactly [`SETTLE`] after the first commit comes after the commit. Once the verdict is
/// not `Pending`, every later event returns it unchanged. An `at` earlier than one already
/// seen counts as the latest time seen, so time never runs backwards.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TrialMonitor {
    phase: Phase,
    latest: Duration,
}

impl Default for TrialMonitor {
    fn default() -> Self {
        Self::new()
    }
}

impl TrialMonitor {
    /// A monitor for a trial launched at time zero.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            phase: Phase::Starting,
            latest: Duration::ZERO,
        }
    }

    /// The session started. It does not change the verdict: the startup deadline counts
    /// from launch, so a session that never starts is caught as well.
    pub fn started(&mut self, at: Duration) -> Verdict {
        self.advance(at)
    }

    /// The session's first commit reached the tree. Only the first one counts.
    pub fn applied(&mut self, at: Duration) -> Verdict {
        let at = self.advance_to(at);
        if self.phase == Phase::Starting {
            self.phase = Phase::Applied { applied_at: at };
        }
        self.verdict()
    }

    /// The session stopped.
    pub fn stopped(&mut self, at: Duration) -> Verdict {
        self.advance(at);
        self.decide(Verdict::Reject(RejectReason::Stopped))
    }

    /// The app is quitting cleanly.
    pub fn quit(&mut self, at: Duration) -> Verdict {
        self.advance(at);
        let verdict = if matches!(self.phase, Phase::Applied { .. }) {
            Verdict::Commit
        } else {
            Verdict::Inconclusive
        };
        self.decide(verdict)
    }

    /// The time is `at`: applies any deadline it has reached.
    pub fn tick(&mut self, at: Duration) -> Verdict {
        self.advance(at)
    }

    /// The verdict so far.
    #[must_use]
    pub const fn verdict(&self) -> Verdict {
        match self.phase {
            Phase::Decided(verdict) => verdict,
            Phase::Starting | Phase::Applied { .. } => Verdict::Pending,
        }
    }

    /// When the next deadline falls, for the caller's one timer: [`STARTUP_DEADLINE`] before
    /// the first commit, [`SETTLE`] after it, `None` once decided.
    #[must_use]
    pub const fn next_deadline(&self) -> Option<Duration> {
        match self.phase {
            Phase::Starting => Some(STARTUP_DEADLINE),
            Phase::Applied { applied_at } => Some(applied_at.saturating_add(SETTLE)),
            Phase::Decided(_) => None,
        }
    }

    /// Moves time to `at` and applies the deadline it reaches.
    fn advance(&mut self, at: Duration) -> Verdict {
        self.advance_to(at);
        self.verdict()
    }

    /// Moves time to `at` (never backwards), applies the deadline it reaches and returns
    /// the time now.
    fn advance_to(&mut self, at: Duration) -> Duration {
        self.latest = self.latest.max(at);
        let verdict = match self.phase {
            Phase::Starting if self.latest >= STARTUP_DEADLINE => {
                Verdict::Reject(RejectReason::NoFirstCommit)
            }
            Phase::Applied { applied_at } if self.latest >= applied_at.saturating_add(SETTLE) => {
                Verdict::Commit
            }
            Phase::Starting | Phase::Applied { .. } | Phase::Decided(_) => return self.latest,
        };
        self.phase = Phase::Decided(verdict);
        self.latest
    }

    /// Records `verdict` unless one was already given; returns the verdict now.
    fn decide(&mut self, verdict: Verdict) -> Verdict {
        if !matches!(self.phase, Phase::Decided(_)) {
            self.phase = Phase::Decided(verdict);
        }
        self.verdict()
    }
}

#[cfg(test)]
mod tests;
