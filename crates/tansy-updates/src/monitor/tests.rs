use std::time::Duration;

use super::*;

#[derive(Debug, Clone, Copy)]
enum Event {
    Started(u64),
    Applied(u64),
    Stopped(u64),
    Quit(u64),
    Tick(u64),
}

const fn millis(value: u64) -> Duration {
    Duration::from_millis(value)
}

const SETTLE_MS: u64 = 10_000;

const STARTUP_MS: u64 = 30_000;

/// Feeds `events` (times in milliseconds) and returns the verdict after each.
fn run(events: &[Event]) -> (TrialMonitor, Vec<Verdict>) {
    let mut monitor = TrialMonitor::new();
    let verdicts = events
        .iter()
        .map(|event| match *event {
            Event::Started(at) => monitor.started(millis(at)),
            Event::Applied(at) => monitor.applied(millis(at)),
            Event::Stopped(at) => monitor.stopped(millis(at)),
            Event::Quit(at) => monitor.quit(millis(at)),
            Event::Tick(at) => monitor.tick(millis(at)),
        })
        .collect();
    (monitor, verdicts)
}

const STOPPED: Verdict = Verdict::Reject(RejectReason::Stopped);

const NO_FIRST_COMMIT: Verdict = Verdict::Reject(RejectReason::NoFirstCommit);

#[test]
fn the_constants_have_their_documented_values() {
    assert_eq!(SETTLE, millis(SETTLE_MS));
    assert_eq!(STARTUP_DEADLINE, millis(STARTUP_MS));
}

#[test]
fn every_transition_gives_its_verdict() {
    use Event::{Applied, Quit, Started, Stopped, Tick};
    use Verdict::{Commit, Inconclusive, Pending};
    let cases: &[(&str, &[Event], &[Verdict])] = &[
        (
            "settles after the first commit",
            &[
                Started(5),
                Applied(100),
                Tick(SETTLE_MS + 99),
                Tick(SETTLE_MS + 100),
            ],
            &[Pending, Pending, Pending, Commit],
        ),
        (
            "a clean quit after the first commit commits",
            &[Started(5), Applied(100), Quit(200)],
            &[Pending, Pending, Commit],
        ),
        (
            "a stop after the first commit and before settling rejects",
            &[Started(5), Applied(100), Stopped(SETTLE_MS + 99)],
            &[Pending, Pending, STOPPED],
        ),
        (
            "a stop before the first commit rejects",
            &[Started(5), Stopped(50)],
            &[Pending, STOPPED],
        ),
        (
            "a stop before the session started rejects",
            &[Stopped(1)],
            &[STOPPED],
        ),
        (
            "no first commit by the startup deadline rejects",
            &[Started(5), Tick(STARTUP_MS - 1), Tick(STARTUP_MS)],
            &[Pending, Pending, NO_FIRST_COMMIT],
        ),
        (
            "a session that never starts is caught by the startup deadline",
            &[Tick(STARTUP_MS)],
            &[NO_FIRST_COMMIT],
        ),
        (
            "a clean quit before the first commit is inconclusive",
            &[Started(5), Quit(STARTUP_MS - 1)],
            &[Pending, Inconclusive],
        ),
        (
            "a clean quit before the session started is inconclusive",
            &[Quit(0)],
            &[Inconclusive],
        ),
        (
            "a first commit just before the deadline then settles",
            &[
                Applied(STARTUP_MS - 1),
                Tick(STARTUP_MS),
                Tick(STARTUP_MS - 1 + SETTLE_MS),
            ],
            &[Pending, Pending, Commit],
        ),
        (
            "only the first commit starts the settle period",
            &[Applied(100), Applied(5_000), Tick(SETTLE_MS + 100)],
            &[Pending, Pending, Commit],
        ),
    ];
    for (name, events, expected) in cases {
        let (_, verdicts) = run(events);
        assert_eq!(verdicts, *expected, "{name}");
    }
}

#[test]
fn a_deadline_applies_before_an_event_at_the_same_time() {
    use Event::{Applied, Quit, Stopped};
    let cases: &[(&str, &[Event], Verdict)] = &[
        (
            "a first commit at exactly the startup deadline is too late",
            &[Applied(STARTUP_MS)],
            NO_FIRST_COMMIT,
        ),
        (
            "a stop at exactly the settle deadline comes after the commit",
            &[Applied(100), Stopped(100 + SETTLE_MS)],
            Verdict::Commit,
        ),
        (
            "a quit at exactly the startup deadline comes after the rejection",
            &[Quit(STARTUP_MS)],
            NO_FIRST_COMMIT,
        ),
        (
            "a late stop with no tick in between still finds the settled commit",
            &[Applied(100), Stopped(100 + SETTLE_MS + 1_000)],
            Verdict::Commit,
        ),
        (
            "a late quit with no tick in between still finds the startup rejection",
            &[Quit(STARTUP_MS + 1_000)],
            NO_FIRST_COMMIT,
        ),
    ];
    for (name, events, expected) in cases {
        let (monitor, _) = run(events);
        assert_eq!(monitor.verdict(), *expected, "{name}");
    }
}

#[test]
fn events_after_a_verdict_change_nothing() {
    use Event::{Applied, Quit, Started, Stopped, Tick};
    let afterwards = [
        Started(40_000),
        Applied(40_001),
        Stopped(40_002),
        Quit(40_003),
        Tick(u64::MAX),
    ];
    let verdicts: &[(&[Event], Verdict)] = &[
        (&[Applied(100), Quit(200)], Verdict::Commit),
        (&[Applied(100), Tick(100 + SETTLE_MS)], Verdict::Commit),
        (&[Stopped(10)], STOPPED),
        (&[Tick(STARTUP_MS)], NO_FIRST_COMMIT),
        (&[Quit(10)], Verdict::Inconclusive),
    ];
    for (events, expected) in verdicts {
        let mut all = events.to_vec();
        all.extend_from_slice(&afterwards);
        let (monitor, given) = run(&all);
        assert_eq!(given[events.len() - 1], *expected, "{events:?}");
        assert!(
            given[events.len()..]
                .iter()
                .all(|verdict| verdict == expected),
            "{events:?}: {given:?}"
        );
        assert_eq!(monitor.verdict(), *expected);
        assert_eq!(monitor.next_deadline(), None);
    }
}

#[test]
fn events_out_of_order_are_judged_by_their_times() {
    use Event::{Applied, Started, Stopped, Tick};
    // Applied before Started is still the first commit.
    let (monitor, _) = run(&[Applied(100), Started(150), Tick(100 + SETTLE_MS)]);
    assert_eq!(monitor.verdict(), Verdict::Commit);
    // A stop delivered after a later tick still rejects.
    let (monitor, _) = run(&[Applied(100), Tick(5_000), Stopped(4_000)]);
    assert_eq!(monitor.verdict(), STOPPED);
    // An earlier `at` counts as the latest time seen: this first commit starts settling at
    // 20 s, not at 1 s, so 11 s is not yet settled.
    let (monitor, verdicts) = run(&[Tick(20_000), Applied(1_000), Tick(29_999)]);
    assert_eq!(verdicts, [Verdict::Pending; 3]);
    assert_eq!(monitor.next_deadline(), Some(millis(20_000 + SETTLE_MS)));
    // A first commit reported with an old time after the startup deadline was reached is
    // too late.
    let (monitor, _) = run(&[Tick(STARTUP_MS), Applied(5)]);
    assert_eq!(monitor.verdict(), NO_FIRST_COMMIT);
}

#[test]
fn the_next_deadline_is_the_one_timer_to_set() {
    let mut monitor = TrialMonitor::default();
    assert_eq!(monitor.next_deadline(), Some(STARTUP_DEADLINE));
    monitor.started(millis(5));
    assert_eq!(monitor.next_deadline(), Some(STARTUP_DEADLINE));
    monitor.applied(millis(1_234));
    assert_eq!(monitor.next_deadline(), Some(millis(1_234) + SETTLE));
    assert_eq!(
        monitor.tick(monitor.next_deadline().unwrap()),
        Verdict::Commit
    );
    assert_eq!(monitor.next_deadline(), None);
}

#[test]
fn the_largest_times_neither_overflow_nor_panic() {
    let mut monitor = TrialMonitor::new();
    assert_eq!(monitor.applied(Duration::MAX), NO_FIRST_COMMIT);
    let mut monitor = TrialMonitor::new();
    monitor.applied(millis(STARTUP_MS - 1));
    assert_eq!(monitor.tick(Duration::MAX), Verdict::Commit);
    let mut monitor = TrialMonitor {
        phase: Phase::Applied {
            applied_at: Duration::MAX,
        },
        latest: Duration::MAX,
    };
    assert_eq!(monitor.next_deadline(), Some(Duration::MAX));
    // The deadline saturates at the largest time, which has been reached.
    assert_eq!(monitor.tick(Duration::MAX), Verdict::Commit);
}
