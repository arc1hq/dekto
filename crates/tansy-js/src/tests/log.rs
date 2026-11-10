use super::TestResult;
use crate::Error;
use crate::log::{AuditError, EventLog, Tamper};
use tansy_core::{Event, EventKind, Key, Modifiers, NodeId};

fn press(node: u64) -> Result<Event, Box<dyn std::error::Error>> {
    Ok(Event {
        node: NodeId::new(node)?,
        kind: EventKind::Press,
    })
}

fn key_down(node: u64) -> Result<Event, Box<dyn std::error::Error>> {
    Ok(Event {
        node: NodeId::new(node)?,
        kind: EventKind::KeyDown {
            key: Key::new("a".into())?,
            modifiers: Modifiers::default(),
            repeat: false,
        },
    })
}

#[test]
fn ordered_entries_pop_in_post_order_across_interleaved_pops() -> TestResult {
    let mut log = EventLog::new(64);
    assert_eq!(log.pop(), None);
    let mut expected = Vec::new();
    let mut popped = Vec::new();
    for node in 1..=40 {
        let event = if node % 3 == 0 {
            key_down(node)?
        } else {
            press(node)?
        };
        expected.push(event.clone());
        log.post_ordered(event)?;
        log.audit()?;
        if node % 4 == 0 {
            popped.extend(log.pop());
            log.audit()?;
        }
    }
    while let Some(event) = log.pop() {
        popped.push(event);
        log.audit()?;
    }
    assert_eq!(popped, expected);
    assert_eq!(log.pop(), None);
    log.audit()?;
    Ok(())
}

#[test]
fn post_past_capacity_is_refused_and_leaves_the_log_unchanged() -> TestResult {
    let mut log = EventLog::new(3);
    for node in 1..=3 {
        log.post_ordered(press(node)?)?;
    }
    let line = log.seal_line();
    assert!(matches!(log.post_ordered(press(4)?), Err(Error::QueueFull)));
    log.audit()?;
    assert_eq!(log.seal_line(), line);

    // Popping frees capacity; the refused event is never delivered.
    assert_eq!(log.pop(), Some(press(1)?));
    log.post_ordered(press(5)?)?;
    assert!(matches!(log.post_ordered(press(6)?), Err(Error::QueueFull)));
    log.audit()?;
    let mut drained = Vec::new();
    while let Some(event) = log.pop() {
        drained.push(event);
    }
    assert_eq!(drained, [press(2)?, press(3)?, press(5)?]);
    log.audit()?;
    Ok(())
}

#[test]
fn zero_capacity_refuses_every_ordered_post() -> TestResult {
    let mut log = EventLog::new(0);
    assert!(matches!(log.post_ordered(press(1)?), Err(Error::QueueFull)));
    assert_eq!(log.seal_line(), None);
    assert_eq!(log.pop(), None);
    log.audit()?;
    Ok(())
}

#[test]
fn seal_line_is_an_absolute_position_that_survives_pops() -> TestResult {
    let mut log = EventLog::new(8);
    assert_eq!(log.seal_line(), None);
    log.post_ordered(press(1)?)?;
    let first = log.seal_line();
    log.post_ordered(press(2)?)?;
    let second = log.seal_line();
    assert!(second > first);

    // Draining does not move the line, and the next post lands past it rather than
    // reusing a freed position.
    assert!(log.pop().is_some());
    assert!(log.pop().is_some());
    assert_eq!(log.seal_line(), second);
    log.audit()?;
    log.post_ordered(press(3)?)?;
    assert!(log.seal_line() > second);
    log.audit()?;
    Ok(())
}

#[test]
fn audit_detects_a_miscounted_ordered_entry() -> TestResult {
    let mut log = EventLog::new(8);
    log.post_ordered(press(1)?)?;
    log.post_ordered(press(2)?)?;
    log.tamper(Tamper::OrderedCount(3));
    assert_eq!(
        log.audit(),
        Err(AuditError::OrderedCount {
            stored: 3,
            actual: 2
        })
    );
    Ok(())
}

#[test]
fn audit_detects_a_seal_line_that_misses_the_newest_ordered_entry() -> TestResult {
    let mut log = EventLog::new(8);
    log.post_ordered(press(1)?)?;
    let line = log.seal_line();
    log.tamper(Tamper::ForgetSealLine);
    assert_eq!(
        log.audit(),
        Err(AuditError::SealLine {
            stored: None,
            actual: line,
        })
    );
    Ok(())
}
