use super::Cell;
use std::num::NonZeroUsize;

/// Decides when a JS entry that keeps running on an exhausted heap must stop.
///
/// A bundle that catches every allocation failure and retries, as React's render loop
/// does, never lets the failure reach native, and the engine records no trace of a
/// refused allocation. So at every interrupt-handler call the handler asks the engine
/// allocator for one reserve of headroom. Two rules use the answers:
///
/// - An entry (one native turn or one microtask drain) that is refused at
///   [`STARVED_CALLS_LIMIT`] handler calls must stop. Native resets this count before
///   each entry.
/// - An entry is *starved* when at least one of its handler calls was refused and it
///   ends without one reserve of headroom. [`STARVED_ENTRIES_LIMIT`] starved entries
///   in a row stop the session, however few refusals each had. Any entry that ends
///   with headroom closes the run; entries with no refusal that end without headroom
///   neither extend nor close it.
pub(super) struct Watchdog {
    probe_bytes: NonZeroUsize,
    starved_calls: Cell<u32>,
    starved_entries: Cell<u32>,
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

/// Consecutive starved entries after which the session is stopped.
///
/// Each starved entry was refused at one handler call at least, so a run of 16 means
/// at least 160,000 interpreter checks spent with less than one reserve of headroom,
/// the same evidence [`STARVED_CALLS_LIMIT`] asks of one entry, and in addition that
/// none of those entries, nor any entry between them, finished with a reserve free.
/// A scheduler that yields every few milliseconds and retries on the next task, as
/// React's concurrent work loop does, keeps its work in progress on the heap, so its
/// entries stay starved and the run grows by one at every entry the handler visits.
/// An application that touches the limit and frees memory closes the run at the end
/// of the first entry that frees it, so it never reaches 16.
pub(super) const STARVED_ENTRIES_LIMIT: u32 = 16;

impl Watchdog {
    /// A watchdog that probes for `probe_bytes` of headroom. Zero bytes probe for one.
    pub(super) fn new(probe_bytes: usize) -> Self {
        Self {
            probe_bytes: NonZeroUsize::new(probe_bytes).unwrap_or(NonZeroUsize::MIN),
            starved_calls: Cell::new(0),
            starved_entries: Cell::new(0),
        }
    }

    /// Records one interrupt-handler call. `has_headroom` asks the engine whether it
    /// would grant the given number of bytes. Returns true when this call is the
    /// entry's [`STARVED_CALLS_LIMIT`]th refusal or a later one: the entry must stop.
    pub(super) fn check(&self, has_headroom: impl FnOnce(NonZeroUsize) -> bool) -> bool {
        let starved = !has_headroom(self.probe_bytes);
        if starved {
            self.starved_calls
                .set(self.starved_calls.get().saturating_add(1));
        }
        #[cfg(test)]
        tally::record(starved, self.starved_calls.get());
        starved && self.starved_calls.get() >= STARVED_CALLS_LIMIT
    }

    /// Starts a new native turn or microtask drain with no refusals counted.
    pub(super) fn reset(&self) {
        self.starved_calls.set(0);
    }

    /// Records the end of an entry. `has_headroom` asks the engine, with no JS
    /// running, whether it would grant the given number of bytes; it is called only
    /// while a run of starved entries is open or this entry was refused, so ordinary
    /// entries pay nothing. Returns true when this entry is the
    /// [`STARVED_ENTRIES_LIMIT`]th starved entry in a row: the session must stop.
    /// The entry's refusals are consumed, so a second call without a [`Self::reset`]
    /// counts nothing twice.
    pub(super) fn finish(&self, has_headroom: impl FnOnce(NonZeroUsize) -> bool) -> bool {
        let refused = self.starved_calls.replace(0) > 0;
        let open = self.starved_entries.get() > 0;
        if !refused && !open {
            return false;
        }
        if has_headroom(self.probe_bytes) {
            self.starved_entries.set(0);
            return false;
        }
        if !refused {
            return false;
        }
        let entries = self.starved_entries.get().saturating_add(1);
        self.starved_entries.set(entries);
        #[cfg(test)]
        tally::record_starved_entry();
        entries >= STARVED_ENTRIES_LIMIT
    }
}

/// Per-thread totals of watchdog checks, for tests that run the event loop on the
/// test thread and must show how many interrupt checks and entries a bundle really
/// spanned.
#[cfg(test)]
pub(super) mod tally {
    use std::cell::Cell;

    thread_local! {
        static CHECKS: Cell<Totals> = const {
            Cell::new(Totals {
                calls: 0,
                starved: 0,
                most_starved_in_an_entry: 0,
                starved_entries: 0,
            })
        };
    }

    /// Handler calls, refused probes and starved entries recorded on this thread.
    #[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
    pub(crate) struct Totals {
        pub(crate) calls: u64,
        pub(crate) starved: u64,
        /// The most refusals any one entry reached.
        pub(crate) most_starved_in_an_entry: u32,
        /// Entries that ended starved, over every run.
        pub(crate) starved_entries: u64,
    }

    /// Records one handler call; `entry_starved` is the entry's refusals so far.
    pub(super) fn record(starved: bool, entry_starved: u32) {
        CHECKS.with(|checks| {
            let totals = checks.get();
            checks.set(Totals {
                calls: totals.calls + 1,
                starved: totals.starved + u64::from(starved),
                most_starved_in_an_entry: totals.most_starved_in_an_entry.max(entry_starved),
                ..totals
            });
        });
    }

    /// Records one entry that ended starved.
    pub(super) fn record_starved_entry() {
        CHECKS.with(|checks| {
            let totals = checks.get();
            checks.set(Totals {
                starved_entries: totals.starved_entries + 1,
                ..totals
            });
        });
    }

    /// Returns this thread's totals and starts counting again from zero.
    pub(crate) fn take() -> Totals {
        CHECKS.with(|checks| checks.replace(Totals::default()))
    }
}
