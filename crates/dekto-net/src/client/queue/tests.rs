//! The owners' accounts: what is delivered and what pipes hold, in whatever order it is
//! reported.

use super::*;

const OWNER: OwnerId = OwnerId(7);

fn queue() -> Queue {
    let mut queue = Queue::default();
    queue.add_owner(OWNER);
    queue
}

fn held(queue: &Queue) -> isize {
    queue.account(OWNER).held
}

#[test]
fn a_release_that_overtakes_its_charge_is_neither_dropped_nor_clamped() {
    let mut queue = queue();
    queue.hold(OWNER, Gate::Charge(3));
    queue.hold(OWNER, Gate::Release(10));
    assert_eq!(held(&queue), -7);
    queue.hold(OWNER, Gate::Charge(7));
    assert_eq!(held(&queue), 0);
    assert!(queue.is_settled());
}

#[test]
fn a_change_can_come_after_its_owner_is_forgotten() {
    let mut queue = queue();
    queue.close(OWNER);
    assert!(queue.owners.is_empty());
    queue.hold(OWNER, Gate::Release(5));
    assert_eq!(held(&queue), -5);
    queue.hold(OWNER, Gate::Charge(5));
    assert!(queue.is_settled());
}

#[test]
fn the_gate_counts_pipes_and_leases_together() {
    let mut queue = queue();
    assert!(queue.charge(OWNER, MAX_UNTAKEN_BYTES - 10));
    queue.hold(OWNER, Gate::Charge(9));
    assert_eq!(queue.admits(OWNER), Ok(()));
    queue.hold(OWNER, Gate::Charge(1));
    assert_eq!(queue.admits(OWNER), Err(Closed::Gate));
    queue.hold(OWNER, Gate::Release(10));
    assert_eq!(queue.admits(OWNER), Ok(()));
    assert!(queue.charge(OWNER, 10));
    assert_eq!(queue.admits(OWNER), Err(Closed::Gate));
    queue.release(OWNER, 10);
    assert_eq!(queue.admits(OWNER), Ok(()));
}
