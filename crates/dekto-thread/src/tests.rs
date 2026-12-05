use super::{Stopped, ThreadGroup};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, mpsc};
use std::thread::Builder;
use std::time::{Duration, Instant};

/// Long enough that no test reaches it unless the wait failed to end early.
const LONG_WAIT: Duration = Duration::from_secs(120);

/// A generous bound on a stop that must not wait for `LONG_WAIT`.
const PROMPTLY: Duration = Duration::from_secs(60);

fn named(name: &str) -> Builder {
    Builder::new().name(name.to_owned())
}

/// Counts its drops, so a test sees that a thread's captures were dropped.
struct Dropped(Arc<AtomicUsize>);

impl Drop for Dropped {
    fn drop(&mut self) {
        self.0.fetch_add(1, Ordering::SeqCst);
    }
}

/// A payload whose own drop panics.
struct PanicsOnDrop;

impl Drop for PanicsOnDrop {
    fn drop(&mut self) {
        panic!("a panic payload that panics when dropped");
    }
}

/// A thread held inside its work until the gate's sender is dropped or sends.
fn held(group: &mut ThreadGroup, name: &str) -> mpsc::Sender<()> {
    let (release, gate) = mpsc::channel::<()>();
    let (entered, entering) = mpsc::channel();
    group
        .spawn(named(name), move || {
            entered.send(()).unwrap();
            let _ = gate.recv();
        })
        .unwrap();
    entering.recv().unwrap();
    release
}

#[test]
fn a_group_with_no_threads_stops_at_once() {
    let started = Instant::now();
    assert_eq!(ThreadGroup::new().stop(LONG_WAIT), Stopped::default());
    assert!(started.elapsed() < PROMPTLY);
}

#[test]
fn threads_that_end_within_the_wait_are_all_joined_without_waiting_it_out() {
    let ran = Arc::new(AtomicUsize::new(0));
    let dropped = Arc::new(AtomicUsize::new(0));
    let mut group = ThreadGroup::default();
    for number in 0..3 {
        let ran = ran.clone();
        let captured = Dropped(dropped.clone());
        group
            .spawn(named(&format!("worker-{number}")), move || {
                let _captured = &captured;
                ran.fetch_add(1, Ordering::SeqCst);
            })
            .unwrap();
    }
    let started = Instant::now();
    assert_eq!(
        group.stop(LONG_WAIT),
        Stopped {
            joined: 3,
            detached: 0
        }
    );
    assert!(started.elapsed() < PROMPTLY);
    // Joined, so everything each thread did and dropped happened before the stop returned.
    assert_eq!(ran.load(Ordering::SeqCst), 3);
    assert_eq!(dropped.load(Ordering::SeqCst), 3);
}

#[test]
fn a_thread_that_does_not_end_is_detached_once_the_wait_runs_out() {
    let mut group = ThreadGroup::new();
    let (finished, finishing) = mpsc::channel();
    let (release, gate) = mpsc::channel::<()>();
    let (entered, entering) = mpsc::channel();
    group
        .spawn(named("held"), move || {
            entered.send(()).unwrap();
            let _ = gate.recv();
            finished.send(()).unwrap();
        })
        .unwrap();
    entering.recv().unwrap();
    // The gate stays shut through the whole stop, so the thread cannot have ended: the
    // stop returned on its wait alone.
    let started = Instant::now();
    assert_eq!(
        group.stop(Duration::from_millis(10)),
        Stopped {
            joined: 0,
            detached: 1
        }
    );
    assert!(started.elapsed() < PROMPTLY);
    // Detached, it still runs and ends once let go.
    release.send(()).unwrap();
    finishing.recv().unwrap();
}

#[test]
fn a_zero_wait_detaches_a_held_thread_and_joins_none() {
    let mut group = ThreadGroup::new();
    let first = held(&mut group, "first");
    let second = held(&mut group, "second");
    assert_eq!(
        group.stop(Duration::ZERO),
        Stopped {
            joined: 0,
            detached: 2
        }
    );
    drop((first, second));
}

#[test]
fn a_panicked_thread_counts_as_joined_and_its_panic_stays_there() {
    let mut group = ThreadGroup::new();
    group
        .spawn(named("panics"), || panic!("a worker's panic"))
        .unwrap();
    group
        .spawn(named("panics-twice"), || {
            std::panic::panic_any(PanicsOnDrop);
        })
        .unwrap();
    group.spawn(named("returns"), || {}).unwrap();
    assert_eq!(
        group.stop(LONG_WAIT),
        Stopped {
            joined: 3,
            detached: 0
        }
    );
}

#[test]
fn a_reserved_thread_is_counted_once_adopted() {
    let mut group = ThreadGroup::new();
    let reservation = group.reserve();
    let (release, gate) = mpsc::channel::<()>();
    let (entered, entering) = mpsc::channel();
    // Started on another thread, as dekto-net starts a worker outside its lock.
    let member = std::thread::spawn(move || {
        reservation
            .spawn(named("reserved"), move || {
                entered.send(()).unwrap();
                let _ = gate.recv();
            })
            .unwrap()
    })
    .join()
    .unwrap();
    entering.recv().unwrap();
    group.adopt(member);
    assert_eq!(
        group.stop(Duration::ZERO),
        Stopped {
            joined: 0,
            detached: 1
        }
    );
    drop(release);
}

#[test]
fn a_thread_never_adopted_is_not_counted() {
    let group = ThreadGroup::new();
    let (release, gate) = mpsc::channel::<()>();
    let (entered, entering) = mpsc::channel();
    let member = group
        .reserve()
        .spawn(named("orphan"), move || {
            entered.send(()).unwrap();
            let _ = gate.recv();
        })
        .unwrap();
    entering.recv().unwrap();
    assert_eq!(group.stop(Duration::ZERO), Stopped::default());
    drop((release, member));
}

#[test]
fn a_reservation_dropped_unspawned_does_not_hold_the_wait() {
    let group = ThreadGroup::new();
    drop(group.reserve());
    let started = Instant::now();
    assert_eq!(group.stop(LONG_WAIT), Stopped::default());
    assert!(started.elapsed() < PROMPTLY);
}

/// Blocks in its drop until the gate opens, after saying it got there.
struct HeldInDrop {
    entered: mpsc::Sender<()>,
    gate: mpsc::Receiver<()>,
}

impl Drop for HeldInDrop {
    fn drop(&mut self) {
        self.entered.send(()).unwrap();
        let _ = self.gate.recv();
    }
}

#[test]
fn a_thread_still_dropping_what_it_captured_has_not_ended() {
    let mut group = ThreadGroup::new();
    let (release, gate) = mpsc::channel::<()>();
    let (entered, entering) = mpsc::channel();
    let captured = HeldInDrop { entered, gate };
    group
        .spawn(named("dropping"), move || {
            let _captured = &captured;
        })
        .unwrap();
    entering.recv().unwrap();
    // Its work has returned but a capture is still being dropped, so the channel has not
    // disconnected; were it, the stop would join and wait for the gate forever.
    assert_eq!(
        group.stop(Duration::ZERO),
        Stopped {
            joined: 0,
            detached: 1
        }
    );
    drop(release);
}

#[test]
fn a_stop_joins_the_threads_that_ended_and_detaches_the_rest() {
    let mut group = ThreadGroup::new();
    group.spawn(named("returns"), || {}).unwrap();
    let release = held(&mut group, "held");
    // Polls the handle itself, not a clock: the stop must join a thread that has ended even
    // though the wait ran out because another has not.
    while !group.threads[0].is_finished() {
        std::thread::yield_now();
    }
    assert_eq!(
        group.stop(Duration::ZERO),
        Stopped {
            joined: 1,
            detached: 1
        }
    );
    drop(release);
}
