use super::*;
use std::sync::mpsc;

fn script(number: u64) -> Refresh {
    Refresh {
        number,
        name: format!("app.{number}.refresh.js"),
        source: format!("secret({number})"),
    }
}

#[test]
fn a_slot_that_never_opened_refuses_every_script_even_after_it_closed() {
    let slot = RefreshSlot::default();
    assert_eq!(slot.post(script(1)), Err(RefreshError::Disabled));
    assert!(!slot.ready());
    assert_eq!(slot.take(), None);
    slot.close();
    assert_eq!(slot.post(script(2)), Err(RefreshError::Disabled));
}

#[test]
fn an_open_slot_keeps_the_newest_script_and_wakes_for_each() {
    let slot = RefreshSlot::default();
    let (wake, wakes) = mpsc::sync_channel(4);
    slot.open(&wake);
    assert!(!slot.ready());
    slot.post(script(1)).unwrap();
    // The newest is the one posted last; the numbers are the caller's.
    slot.post(script(7)).unwrap();
    slot.post(script(3)).unwrap();
    assert_eq!(wakes.try_iter().count(), 3);
    assert!(slot.ready());
    assert_eq!(slot.take(), Some(script(3)));
    assert!(!slot.ready());
    assert_eq!(slot.take(), None);
}

#[test]
fn a_closed_slot_drops_the_waiting_script_and_never_opens_again() {
    let slot = RefreshSlot::default();
    let (wake, wakes) = mpsc::sync_channel(4);
    slot.open(&wake);
    slot.post(script(1)).unwrap();
    slot.close();
    assert_eq!(wakes.try_iter().count(), 1);
    assert!(!slot.ready());
    assert_eq!(slot.take(), None);
    slot.open(&wake);
    assert_eq!(slot.post(script(2)), Err(RefreshError::Stopped));
    assert_eq!(wakes.try_iter().count(), 0);
}

#[test]
fn debug_output_shows_the_size_of_a_source_and_not_its_text() {
    assert_eq!(
        format!("{:?}", script(1)),
        r#"Refresh { number: 1, name: "app.1.refresh.js", source_bytes: 9 }"#
    );
}
