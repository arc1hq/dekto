use super::*;
use crate::watchdog::STARVED_CALLS_LIMIT;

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
