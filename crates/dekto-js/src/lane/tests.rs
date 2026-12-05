//! The generic lane and armed reply, with a ledger and an item made for the tests; and
//! the connected lane the module and HTTP lane tests share.
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Weak, mpsc};

use super::*;

/// A lane connected to a fresh wake channel with four slots, as a runtime connects it.
pub(crate) fn connected<T, X: Ledger<T>>() -> (Arc<Lane<T, X>>, mpsc::Receiver<Message>) {
    let (sender, receiver) = mpsc::sync_channel(4);
    let lane = Arc::new(Lane::default());
    lane.connect(&sender);
    (lane, receiver)
}

type Probed = Lane<Item, Ids>;

/// An item named by `id`; a crashed one has `crashed` set. A probed item counts, when
/// dropped, whether its lane's lock was free.
#[derive(Debug)]
struct Item {
    id: u32,
    crashed: bool,
    probe: Option<Probe>,
}

#[derive(Debug)]
struct Probe {
    lane: Weak<Probed>,
    /// Drops that found the lock free.
    unlocked: Arc<AtomicUsize>,
}

impl Drop for Item {
    fn drop(&mut self) {
        if let Some(probe) = &self.probe
            && let Some(lane) = probe.lane.upgrade()
            && lane.state.try_lock().is_ok()
        {
            probe.unlocked.fetch_add(1, Ordering::SeqCst);
        }
    }
}

impl Crash for Item {
    type Token = u32;

    fn crashed(id: u32) -> Self {
        Self {
            id,
            crashed: true,
            probe: None,
        }
    }
}

fn item(id: u32) -> Item {
    Item {
        id,
        crashed: false,
        probe: None,
    }
}

/// Admits ids below 100 and records what it admitted and what was taken.
#[derive(Default)]
struct Ids {
    queued: Vec<u32>,
    taken: Vec<u32>,
}

#[derive(Debug, PartialEq, Eq)]
struct TooLarge(u32);

impl Ledger<Item> for Ids {
    type Refusal = TooLarge;

    fn admit(&mut self, item: &Item) -> Result<(), TooLarge> {
        if item.id >= 100 {
            return Err(TooLarge(item.id));
        }
        self.queued.push(item.id);
        Ok(())
    }

    fn taken(&mut self, item: &Item) {
        self.taken.push(item.id);
    }
}

fn ids(lane: &Lane<Item, Ids>) -> Vec<u32> {
    std::iter::from_fn(|| lane.take().map(|item| item.id)).collect()
}

fn ledger(lane: &Lane<Item, Ids>) -> (Vec<u32>, Vec<u32>) {
    let state = lane.lock();
    (state.ledger.queued.clone(), state.ledger.taken.clone())
}

#[test]
fn items_leave_in_the_order_they_were_offered_through_the_ledger_and_each_wakes() {
    let (lane, wakes) = connected::<Item, Ids>();
    assert!(!lane.ready());
    for id in [3, 1, 2] {
        lane.offer(item(id)).unwrap();
    }
    assert!(lane.ready());
    assert_eq!(wakes.try_iter().count(), 3);
    assert_eq!(lane.take().map(|item| item.id), Some(3));
    assert_eq!(ledger(&lane), (vec![3, 1, 2], vec![3]));
    assert_eq!(ids(&lane), [1, 2]);
    assert_eq!(ledger(&lane), (vec![3, 1, 2], vec![3, 1, 2]));
    assert!(!lane.ready());
    assert_eq!(wakes.try_iter().count(), 0);
}

#[test]
fn a_full_or_disconnected_wake_channel_never_blocks_or_refuses_an_offer() {
    let lane = Lane::<Item, Ids>::default();
    let (sender, wakes) = mpsc::sync_channel(1);
    lane.connect(&sender);
    for id in 0..3 {
        lane.offer(item(id)).unwrap();
    }
    // One wake fits; the rest found it pending.
    assert_eq!(wakes.try_iter().count(), 1);
    drop(wakes);
    lane.offer(item(3)).unwrap();
    assert_eq!(ids(&lane), [0, 1, 2, 3]);
}

#[test]
fn items_offered_before_connect_queue_without_a_wake() {
    let lane = Lane::<Item, Ids>::default();
    lane.offer(item(1)).unwrap();
    let (sender, wakes) = mpsc::sync_channel(4);
    lane.connect(&sender);
    assert_eq!(wakes.try_iter().count(), 0);
    lane.offer(item(2)).unwrap();
    assert_eq!(wakes.try_iter().count(), 1);
    assert_eq!(ids(&lane), [1, 2]);
}

#[test]
fn a_refused_item_comes_back_with_the_refusal_records_nothing_and_wakes_nothing() {
    let (lane, wakes) = connected::<Item, Ids>();
    let Err(Unqueued::Refused(refused, refusal)) = lane.offer(item(100)) else {
        panic!("the ledger refuses ids from 100");
    };
    assert_eq!((refused.id, refusal), (100, TooLarge(100)));
    assert!(!lane.ready());
    assert_eq!(ledger(&lane), (vec![], vec![]));
    assert_eq!(wakes.try_iter().count(), 0);
}

#[test]
fn a_closed_lane_drops_what_waits_resets_its_ledger_and_hands_back_every_later_item() {
    let (lane, wakes) = connected::<Item, Ids>();
    lane.offer(item(1)).unwrap();
    lane.offer(item(2)).unwrap();
    lane.take().unwrap();
    assert_eq!(wakes.try_iter().count(), 2);
    lane.close();
    assert!(!lane.ready());
    assert_eq!(ledger(&lane), (vec![], vec![]));
    assert!(matches!(
        lane.offer(item(3)),
        Err(Unqueued::Closed(Item { id: 3, .. }))
    ));
    // Closed first, even for an item the ledger would refuse.
    assert!(matches!(
        lane.offer(item(100)),
        Err(Unqueued::Closed(Item { id: 100, .. }))
    ));
    // A later connect installs nothing.
    let (sender, late_wakes) = mpsc::sync_channel(4);
    lane.connect(&sender);
    assert!(lane.offer(item(4)).is_err());
    assert!(lane.take().is_none());
    assert_eq!(ledger(&lane), (vec![], vec![]));
    assert_eq!(wakes.try_iter().count() + late_wakes.try_iter().count(), 0);
}

#[test]
fn with_open_runs_under_the_lock_only_while_the_lane_is_open() {
    let (lane, _wakes) = connected::<Item, Ids>();
    lane.offer(item(1)).unwrap();
    let seen = lane.with_open(|ids, ready| {
        assert!(lane.state.try_lock().is_err());
        (ids.queued.clone(), ready.len())
    });
    assert_eq!(seen, Some((vec![1], 1)));
    lane.close();
    assert_eq!(
        lane.with_open(|_, _| unreachable!("the lane is closed")),
        None::<()>
    );
}

#[test]
fn refused_closed_out_and_drained_items_are_dropped_after_the_lock_is_released() {
    let (lane, _wakes) = connected::<Item, Ids>();
    let unlocked = Arc::new(AtomicUsize::new(0));
    let probed = |id| Item {
        id,
        crashed: false,
        probe: Some(Probe {
            lane: Arc::downgrade(&lane),
            unlocked: unlocked.clone(),
        }),
    };
    drop(lane.offer(probed(100)));
    lane.offer(probed(1)).unwrap();
    lane.offer(probed(2)).unwrap();
    lane.close();
    drop(lane.offer(probed(3)));
    // The refused one, the two drained by close and the closed-out one.
    assert_eq!(unlocked.load(Ordering::SeqCst), 4);
}

#[test]
fn an_armed_reply_queues_once_with_its_token_and_crashed_when_dropped() {
    let (lane, wakes) = connected::<Item, Ids>();
    Armed::new(lane.clone(), 1).complete(item);
    drop(Armed::new(lane.clone(), 2));
    Armed::new(lane.clone(), 3).disarm();
    let reply = Armed::new(lane.clone(), 4);
    assert_eq!(reply.token(), 4);
    reply.complete(|token| item(token * 10));
    let taken: Vec<_> =
        std::iter::from_fn(|| lane.take().map(|item| (item.id, item.crashed))).collect();
    assert_eq!(taken, [(1, false), (2, true), (40, false)]);
    assert_eq!(wakes.try_iter().count(), 3);
}

#[test]
fn an_armed_reply_on_a_closed_lane_queues_nothing_whether_completed_or_dropped() {
    let (lane, wakes) = connected::<Item, Ids>();
    let completed = Armed::new(lane.clone(), 1);
    let dropped = Armed::new(lane.clone(), 2);
    lane.close();
    completed.complete(item);
    drop(dropped);
    assert!(lane.take().is_none());
    assert_eq!(wakes.try_iter().count(), 0);
}

#[test]
fn a_poisoned_lock_is_recovered_and_the_lane_goes_on() {
    let (lane, wakes) = connected::<Item, Ids>();
    lane.offer(item(1)).unwrap();
    let poisoned = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let _guard = lane.lock();
        // Deliberately unwind while locked to poison the lock.
        panic!("test poison");
    }));
    assert!(poisoned.is_err());
    assert!(lane.state.is_poisoned());
    lane.offer(item(2)).unwrap();
    drop(Armed::new(lane.clone(), 3));
    assert!(lane.ready());
    assert_eq!(ids(&lane), [1, 2, 3]);
    assert_eq!(wakes.try_iter().count(), 3);
    lane.close();
    assert!(lane.offer(item(4)).is_err());
}
