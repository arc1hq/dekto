use super::Cell;
use std::num::NonZeroUsize;

/// Decides when a JS entry that keeps running on an exhausted heap must stop.
///
/// A bundle that catches every allocation failure and retries, as React's render loop
/// does, never lets the failure reach native, and the engine records no trace of a
/// refused allocation. So at every interrupt-handler call the handler asks the engine
/// allocator for one reserve of headroom. An entry that is refused at
/// [`STARVED_CALLS_LIMIT`] handler calls must stop. The count covers one native turn
/// or one microtask drain, and native resets it before each.
pub(super) struct Watchdog {
    probe_bytes: NonZeroUsize,
    starved_calls: Cell<u32>,
}

/// Refused probes after which an entry is stopped.
///
/// `QuickJS` calls the handler once per 10,000 interpreter checks (a call or a
/// backward jump), so 16 refusals mean at least 160,000 checks spent with less than
/// one reserve of headroom left. A computation that touches the limit and recovers by
/// catching the failure and freeing memory spends a handful of checks there, not
/// 160,000. One that runs that long with under 64 KiB free cannot allocate anything
/// sizeable and would fail at its next allocation. Stopping the incident's loop takes
/// 16 handler calls, a few milliseconds in a release build.
pub(super) const STARVED_CALLS_LIMIT: u32 = 16;

impl Watchdog {
    /// A watchdog that probes for `probe_bytes` of headroom. Zero bytes probe for one.
    pub(super) fn new(probe_bytes: usize) -> Self {
        Self {
            probe_bytes: NonZeroUsize::new(probe_bytes).unwrap_or(NonZeroUsize::MIN),
            starved_calls: Cell::new(0),
        }
    }

    /// Records one interrupt-handler call. `has_headroom` asks the engine whether it
    /// would grant the given number of bytes. Returns true when this call is the
    /// entry's [`STARVED_CALLS_LIMIT`]th refusal or a later one: the entry must stop.
    pub(super) fn check(&self, has_headroom: impl FnOnce(NonZeroUsize) -> bool) -> bool {
        let starved = !has_headroom(self.probe_bytes);
        #[cfg(test)]
        tally::record(starved);
        if !starved {
            return false;
        }
        let calls = self.starved_calls.get().saturating_add(1);
        self.starved_calls.set(calls);
        calls >= STARVED_CALLS_LIMIT
    }

    /// Starts a new native turn or microtask drain with no refusals counted.
    pub(super) fn reset(&self) {
        self.starved_calls.set(0);
    }
}

/// Per-thread totals of watchdog checks, for tests that run the event loop on the
/// test thread and must show how many interrupt checks a bundle really spanned.
#[cfg(test)]
pub(super) mod tally {
    use std::cell::Cell;

    thread_local! {
        static CHECKS: Cell<Totals> = const { Cell::new(Totals { calls: 0, starved: 0 }) };
    }

    /// Handler calls and refused probes recorded on this thread.
    #[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
    pub(crate) struct Totals {
        pub(crate) calls: u64,
        pub(crate) starved: u64,
    }

    pub(super) fn record(starved: bool) {
        CHECKS.with(|checks| {
            let totals = checks.get();
            checks.set(Totals {
                calls: totals.calls + 1,
                starved: totals.starved + u64::from(starved),
            });
        });
    }

    /// Returns this thread's totals and starts counting again from zero.
    pub(crate) fn take() -> Totals {
        CHECKS.with(|checks| checks.replace(Totals::default()))
    }
}
