use super::*;
use crate::watchdog::{STARVED_CALLS_LIMIT, STARVED_ENTRIES_LIMIT};

#[test]
fn the_watchdog_fires_at_the_limit_th_refusal_of_an_entry() {
    let watchdog = Watchdog::new(4096);
    for _ in 1..STARVED_CALLS_LIMIT {
        assert!(!watchdog.check(|_| false));
    }
    assert!(watchdog.check(|_| false));
    // The stop flag stays raised after the first stop; later refusals agree.
    assert!(watchdog.check(|_| false));
}

#[test]
fn calls_with_headroom_neither_count_nor_forgive_refusals() {
    let watchdog = Watchdog::new(4096);
    for _ in 1..STARVED_CALLS_LIMIT {
        assert!(!watchdog.check(|_| false));
        // A turn that touches the limit and recovers is never stopped while it has room.
        for _ in 0..100 {
            assert!(!watchdog.check(|_| true));
        }
    }
    // Refusals add up over the entry even when they are not consecutive.
    assert!(watchdog.check(|_| false));
}

#[test]
fn a_reset_starts_the_count_again() {
    let watchdog = Watchdog::new(4096);
    for _ in 1..STARVED_CALLS_LIMIT {
        assert!(!watchdog.check(|_| false));
    }
    watchdog.reset();
    for _ in 1..STARVED_CALLS_LIMIT {
        assert!(!watchdog.check(|_| false));
    }
    assert!(watchdog.check(|_| false));
}

#[test]
fn the_watchdog_probes_for_one_reserve() {
    let probed = Cell::new(0);
    let watchdog = Watchdog::new(65_536);
    assert!(!watchdog.check(|bytes| {
        probed.set(bytes.get());
        true
    }));
    assert_eq!(probed.get(), 65_536);
    // A heap too small for any reserve still probes for something it can refuse.
    let watchdog = Watchdog::new(0);
    assert!(!watchdog.check(|bytes| {
        probed.set(bytes.get());
        true
    }));
    assert_eq!(probed.get(), 1);
}

/// Runs one entry refused at one handler call that ends without headroom, and
/// returns whether the watchdog stops the session at its end.
fn starved_entry(watchdog: &Watchdog) -> bool {
    watchdog.reset();
    assert!(!watchdog.check(|_| false));
    watchdog.finish(|_| false)
}

#[test]
fn the_watchdog_stops_at_the_limit_th_starved_entry_in_a_row() {
    let watchdog = Watchdog::new(4096);
    for _ in 1..STARVED_ENTRIES_LIMIT {
        assert!(!starved_entry(&watchdog));
    }
    assert!(starved_entry(&watchdog));
}

#[test]
fn an_entry_that_ends_with_headroom_closes_the_run() {
    let watchdog = Watchdog::new(4096);
    for _ in 0..3 {
        for _ in 1..STARVED_ENTRIES_LIMIT {
            assert!(!starved_entry(&watchdog));
        }
        // It touched the limit, then freed memory before it finished.
        watchdog.reset();
        assert!(!watchdog.check(|_| false));
        assert!(!watchdog.finish(|_| true));
    }
    for _ in 1..STARVED_ENTRIES_LIMIT {
        assert!(!starved_entry(&watchdog));
    }
    assert!(starved_entry(&watchdog));
}

#[test]
fn entries_without_refusals_close_the_run_only_with_headroom() {
    let watchdog = Watchdog::new(4096);
    for _ in 1..STARVED_ENTRIES_LIMIT {
        assert!(!starved_entry(&watchdog));
        // Short entries the handler never visits: still full, so the run stays open.
        for _ in 0..100 {
            watchdog.reset();
            assert!(!watchdog.finish(|_| false));
        }
    }
    assert!(starved_entry(&watchdog));

    let watchdog = Watchdog::new(4096);
    for _ in 1..STARVED_ENTRIES_LIMIT {
        assert!(!starved_entry(&watchdog));
    }
    // A short entry that frees memory without being visited by the handler.
    watchdog.reset();
    assert!(!watchdog.finish(|_| true));
    for _ in 1..STARVED_ENTRIES_LIMIT {
        assert!(!starved_entry(&watchdog));
    }
    assert!(starved_entry(&watchdog));
}

#[test]
fn ordinary_entries_never_probe_at_their_end() {
    let probes = Cell::new(0);
    let watchdog = Watchdog::new(4096);
    for _ in 0..100 {
        watchdog.reset();
        assert!(!watchdog.check(|_| true));
        assert!(!watchdog.finish(|_| {
            probes.set(probes.get() + 1);
            false
        }));
    }
    assert_eq!(probes.get(), 0);
    // A refused entry probes for one reserve, and so does every entry of the open run.
    watchdog.reset();
    assert!(!watchdog.check(|_| false));
    for _ in 0..2 {
        assert!(!watchdog.finish(|bytes| {
            assert_eq!(bytes.get(), 4096);
            probes.set(probes.get() + 1);
            false
        }));
    }
    assert_eq!(probes.get(), 2);
}

#[test]
fn finishing_an_entry_consumes_its_refusals() {
    let watchdog = Watchdog::new(4096);
    watchdog.reset();
    assert!(!watchdog.check(|_| false));
    // Finishing again without a new entry must not count that entry twice.
    for _ in 0..2 * STARVED_ENTRIES_LIMIT {
        assert!(!watchdog.finish(|_| false));
    }
    for _ in 2..STARVED_ENTRIES_LIMIT {
        assert!(!starved_entry(&watchdog));
    }
    assert!(starved_entry(&watchdog));
}

#[test]
fn an_entry_with_many_refusals_counts_once_in_the_run() {
    let watchdog = Watchdog::new(4096);
    for _ in 1..STARVED_ENTRIES_LIMIT {
        watchdog.reset();
        for _ in 1..STARVED_CALLS_LIMIT {
            assert!(!watchdog.check(|_| false));
        }
        assert!(!watchdog.finish(|_| false));
    }
    assert!(starved_entry(&watchdog));
}
