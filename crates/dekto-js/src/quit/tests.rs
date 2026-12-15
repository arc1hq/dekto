use super::*;
use std::sync::{Barrier, atomic::AtomicU64, atomic::Ordering, mpsc};

fn first() -> QuitRequestId {
    QuitRequestId::FIRST
}

fn second() -> QuitRequestId {
    first().next().unwrap()
}

/// What the JS thread does when it looks at the slot.
fn take_waiting(slot: &QuitSlot) -> Option<QuitRequestId> {
    slot.waiting().filter(|request| slot.take(*request))
}

#[test]
fn a_question_taken_back_first_is_never_delivered() {
    let slot = QuitSlot::default();
    slot.ask(first());
    assert_eq!(slot.waiting(), Some(first()));
    assert!(slot.take_back(first()));
    assert_eq!(slot.waiting(), None);
    assert!(!slot.take(first()));
}

#[test]
fn a_question_js_took_first_is_not_taken_back() {
    let slot = QuitSlot::default();
    slot.ask(first());
    assert!(slot.take(first()));
    assert!(!slot.take_back(first()));
    // Nor is it delivered again.
    assert_eq!(slot.waiting(), None);
    assert!(!slot.take(first()));
}

#[test]
fn a_question_taken_back_between_the_look_and_the_take_is_not_delivered() {
    let slot = QuitSlot::default();
    slot.ask(first());
    let seen = slot.waiting().unwrap();
    assert!(slot.take_back(first()));
    assert!(!slot.take(seen));
    // A newer question in its place is not taken for the one that was seen.
    slot.ask(second());
    assert!(!slot.take(seen));
    assert_eq!(slot.waiting(), Some(second()));
}

#[test]
fn a_newer_question_takes_the_place_of_one_that_waits() {
    let slot = QuitSlot::default();
    slot.ask(first());
    slot.ask(second());
    // Taking back a question that is not there leaves the one that is.
    assert!(!slot.take_back(first()));
    assert_eq!(take_waiting(&slot), Some(second()));
}

#[test]
fn a_closed_slot_gives_back_every_question_and_delivers_none() {
    let slot = QuitSlot::default();
    slot.ask(first());
    slot.close();
    assert_eq!(slot.waiting(), None);
    assert!(!slot.take(first()));
    assert!(slot.take_back(first()));
    slot.ask(second());
    assert_eq!(slot.waiting(), None);
    assert!(slot.take_back(second()));

    // The app did not answer a question its session ended on, so native gets it back too.
    let slot = QuitSlot::default();
    slot.ask(first());
    assert!(slot.take(first()));
    slot.close();
    assert!(slot.take_back(first()));
}

#[test]
fn each_question_wakes_the_runtime_until_the_slot_closes() {
    let slot = QuitSlot::default();
    // No runtime yet: the question waits for the first look.
    slot.ask(first());
    let (wake, wakes) = mpsc::sync_channel(1);
    slot.connect(&wake);
    slot.ask(second());
    assert_eq!(wakes.try_iter().count(), 1);
    // A wake that is already pending is enough, and asking never waits for room.
    wake.try_send(Message::Wake).unwrap();
    slot.ask(second());
    assert_eq!(wakes.try_iter().count(), 1);
    slot.close();
    slot.ask(second());
    slot.connect(&wake);
    slot.ask(second());
    assert_eq!(wakes.try_iter().count(), 0);
    // The closed slot holds the runtime's queue open no longer.
    drop(wake);
    assert!(matches!(
        wakes.try_recv(),
        Err(mpsc::TryRecvError::Disconnected)
    ));
}

/// Both sides race for the same question, over and over, on two threads that meet before each
/// round: exactly one of them gets it every time.
#[test]
fn a_question_is_delivered_or_taken_back_and_never_both_however_the_two_race() {
    const ROUNDS: u64 = 20_000;
    let slot = QuitSlot::default();
    let start = Barrier::new(2);
    let end = Barrier::new(2);
    let delivered = AtomicU64::new(0);
    // The first round that went wrong. Asserted after both threads have ended: a panic in
    // between would leave the other one waiting for this one for ever.
    let mut wrong = None;
    std::thread::scope(|scope| {
        scope.spawn(|| {
            for _ in 0..ROUNDS {
                start.wait();
                if take_waiting(&slot).is_some() {
                    delivered.fetch_add(1, Ordering::Relaxed);
                }
                end.wait();
            }
        });
        let mut request = first();
        for round in 0..ROUNDS {
            slot.ask(request);
            let before = delivered.load(Ordering::Relaxed);
            start.wait();
            let taken_back = slot.take_back(request);
            end.wait();
            let delivered = delivered.load(Ordering::Relaxed) - before;
            // JS looked while the question could still be there, so if it did not get it,
            // native did.
            if delivered + u64::from(taken_back) != 1 || slot.waiting().is_some() {
                wrong.get_or_insert((round, delivered, taken_back));
            }
            request = request.next().unwrap();
        }
    });
    assert_eq!(wrong, None, "(round, delivered, taken back)");
}

#[test]
fn the_public_end_asks_and_withdraws_and_shows_nothing_of_the_slot() {
    let slot = Arc::new(QuitSlot::default());
    let requests = QuitRequests(slot.clone());
    requests.clone().ask(first());
    assert_eq!(slot.waiting(), Some(first()));
    assert!(requests.withdraw(first()));
    assert!(!requests.withdraw(first()));
    assert_eq!(format!("{requests:?}"), "QuitRequests { .. }");
}
