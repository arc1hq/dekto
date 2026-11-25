use super::TestResult;
use crate::log::{AuditError, Budgets, Counter, EventLog, Tamper, Usage};
use crate::{ENTRY_OVERHEAD_BYTES, Error, QueueFullReason, StateResource};
use tansy_core::editing::Utf16Offset;
use tansy_core::{
    Event, EventKind, Key, MAX_TEXT_BYTES, Modifiers, NodeId, TextChange, TextSelection,
};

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
        log.post(event)?;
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
        log.post(press(node)?)?;
    }
    let line = log.seal_line();
    assert!(matches!(
        log.post(press(4)?),
        Err(Error::QueueFull {
            reason: QueueFullReason::Capacity
        })
    ));
    log.audit()?;
    assert_eq!(log.seal_line(), line);

    // Popping frees capacity; the refused event is never delivered.
    assert_eq!(log.pop(), Some(press(1)?));
    log.post(press(5)?)?;
    assert!(matches!(
        log.post(press(6)?),
        Err(Error::QueueFull {
            reason: QueueFullReason::Capacity
        })
    ));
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
    assert!(matches!(
        log.post(press(1)?),
        Err(Error::QueueFull {
            reason: QueueFullReason::Capacity
        })
    ));
    assert_eq!(log.seal_line(), None);
    assert_eq!(log.pop(), None);
    log.audit()?;
    Ok(())
}

#[test]
fn seal_line_is_an_absolute_position_that_survives_pops() -> TestResult {
    let mut log = EventLog::new(8);
    assert_eq!(log.seal_line(), None);
    log.post(press(1)?)?;
    let first = log.seal_line();
    log.post(press(2)?)?;
    let second = log.seal_line();
    assert!(second > first);

    // Draining does not move the line, and the next post lands past it rather than
    // reusing a freed position.
    assert!(log.pop().is_some());
    assert!(log.pop().is_some());
    assert_eq!(log.seal_line(), second);
    log.audit()?;
    log.post(press(3)?)?;
    assert!(log.seal_line() > second);
    log.audit()?;
    Ok(())
}

#[test]
fn audit_detects_a_miscounted_ordered_entry() -> TestResult {
    let mut log = EventLog::new(8);
    log.post(press(1)?)?;
    log.post(press(2)?)?;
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
    log.post(press(1)?)?;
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

fn text(node: u64, revision: u64, body: &str) -> Result<Event, Box<dyn std::error::Error>> {
    let caret = TextSelection {
        anchor: Utf16Offset(0),
        head: Utf16Offset(0),
    };
    Ok(Event {
        node: NodeId::new(node)?,
        kind: EventKind::ChangeText(TextChange::new(body.into(), revision, caret, None)?),
    })
}

fn charge(body: &str) -> usize {
    ENTRY_OVERHEAD_BYTES + body.len()
}

fn revision(event: &Event) -> Option<u64> {
    match &event.kind {
        EventKind::ChangeText(change) => Some(change.revision()),
        _ => None,
    }
}

fn drain(log: &mut EventLog) -> Result<Vec<Event>, AuditError> {
    let mut popped = Vec::new();
    while let Some(event) = log.pop() {
        popped.push(event);
        log.audit()?;
    }
    Ok(popped)
}

/// Sorts a run of latest values whose relative order rule 4 leaves open.
fn unordered(events: &[Event]) -> Vec<(u64, Option<u64>)> {
    let mut keys: Vec<_> = events
        .iter()
        .map(|event| (event.node.get(), revision(event)))
        .collect();
    keys.sort_unstable();
    keys
}

#[test]
fn latest_posts_for_one_key_coalesce_in_place() -> TestResult {
    let mut log = EventLog::new(8);
    let mut displaced = 0;
    for edit in 1..=10_000 {
        let body = format!("rev {edit}");
        if let Some(old) = log.post(text(1, edit, &body)?)? {
            assert_eq!(revision(&old), Some(edit - 1));
            displaced += 1;
        }
    }
    log.audit()?;
    assert_eq!(displaced, 9_999);
    let last = "rev 10000";
    assert_eq!(
        log.usage(),
        Usage {
            ordered: 0,
            sealed_bytes: 0,
            tail_keys: 1,
            tail_bytes: charge(last),
            entries: 1,
        }
    );
    assert_eq!(drain(&mut log)?, [text(1, 10_000, last)?]);
    assert_eq!(log.usage().tail_bytes, 0);
    Ok(())
}

fn synced(event: Event, sync: bool) -> Event {
    match event.kind {
        EventKind::ChangeText(change) => Event {
            node: event.node,
            kind: EventKind::ChangeText(change.with_sync(sync)),
        },
        kind => Event {
            node: event.node,
            kind,
        },
    }
}

fn is_sync(event: &Event) -> Option<bool> {
    match &event.kind {
        EventKind::ChangeText(change) => Some(change.sync()),
        _ => None,
    }
}

/// A user edit then a resync of the same revision, both undelivered: JS must still see
/// an edit (`sync: false`), or the user's `onChangeText` for it would be lost.
#[test]
fn a_resync_replacing_an_undelivered_edit_stays_an_edit() -> TestResult {
    let mut log = EventLog::new(8);
    log.post(synced(text(1, 2, "ab")?, false))?;
    let displaced = log.post(synced(text(1, 2, "ab")?, true))?;
    assert_eq!(displaced.as_ref().and_then(is_sync), Some(false));
    log.audit()?;
    let popped = drain(&mut log)?;
    assert_eq!(popped, [synced(text(1, 2, "ab")?, false)]);
    Ok(())
}

/// An acknowledgement then a user edit: the edit's payload and `sync: false` survive.
#[test]
fn a_user_edit_replacing_an_undelivered_ack_stays_an_edit() -> TestResult {
    let mut log = EventLog::new(8);
    log.post(synced(text(1, 3, "A")?, true))?;
    log.post(synced(text(1, 4, "Ab")?, false))?;
    assert_eq!(drain(&mut log)?, [synced(text(1, 4, "Ab")?, false)]);
    // Two replies in a row stay a reply, with the newer payload.
    log.post(synced(text(1, 5, "x")?, true))?;
    log.post(synced(text(1, 6, "y")?, true))?;
    assert_eq!(drain(&mut log)?, [synced(text(1, 6, "y")?, true)]);
    Ok(())
}

/// The in-place replacement follows `TextChange::coalesce` for every pair of flags, and
/// a sealed value is delivered on its own, never merged across an ordered event.
#[test]
fn replacement_applies_text_change_coalesce() -> TestResult {
    for older in [false, true] {
        for newer in [false, true] {
            let mut log = EventLog::new(8);
            let first = synced(text(1, 1, "a")?, older);
            let second = synced(text(1, 2, "ab")?, newer);
            log.post(first.clone())?;
            log.post(second.clone())?;
            let (EventKind::ChangeText(first), EventKind::ChangeText(second)) =
                (first.kind, second.kind)
            else {
                unreachable!("both are text snapshots");
            };
            let expected = Event {
                node: NodeId::new(1)?,
                kind: EventKind::ChangeText(first.coalesce(second)),
            };
            assert_eq!(drain(&mut log)?, [expected], "older {older}, newer {newer}");
        }
    }
    let mut log = EventLog::new(8);
    log.post(synced(text(1, 1, "a")?, false))?;
    log.post(press(1)?)?;
    log.post(synced(text(1, 2, "a")?, true))?;
    assert_eq!(
        drain(&mut log)?,
        [
            synced(text(1, 1, "a")?, false),
            press(1)?,
            synced(text(1, 2, "a")?, true)
        ]
    );
    Ok(())
}

#[test]
fn an_ordered_post_seals_values_before_it() -> TestResult {
    let mut log = EventLog::new(8);
    log.post(text(1, 1, "a")?)?;
    log.post(press(1)?)?;
    log.post(text(1, 2, "ab")?)?;
    log.audit()?;
    assert_eq!(log.usage().sealed_bytes, charge("a"));
    assert_eq!(log.usage().tail_bytes, charge("ab"));
    assert_eq!(
        drain(&mut log)?,
        [text(1, 1, "a")?, press(1)?, text(1, 2, "ab")?]
    );

    // A, B, Press(B), A', B': both keys seal, then both reopen past the line.
    log.post(text(1, 3, "A")?)?;
    log.post(text(2, 1, "B")?)?;
    log.post(press(2)?)?;
    log.post(text(1, 4, "A'")?)?;
    log.post(text(2, 2, "B'")?)?;
    // Values posted again after the seal replace only the tail entry.
    log.post(text(1, 5, "A''")?)?;
    log.audit()?;
    let popped = drain(&mut log)?;
    assert_eq!(popped.len(), 5);
    let (before, rest) = popped.split_at(2);
    let (ordered, after) = rest.split_at(1);
    assert_eq!(unordered(before), [(1, Some(3)), (2, Some(1))]);
    assert_eq!(ordered, [press(2)?]);
    assert_eq!(unordered(after), [(1, Some(5)), (2, Some(2))]);
    Ok(())
}

#[test]
fn an_ordered_post_seals_every_node_not_only_its_own() -> TestResult {
    let mut log = EventLog::new(8);
    log.post(text(1, 1, "typed in A")?)?;
    log.post(press(2)?)?;
    log.post(text(1, 2, "later")?)?;
    log.audit()?;
    assert_eq!(
        drain(&mut log)?,
        [text(1, 1, "typed in A")?, press(2)?, text(1, 2, "later")?]
    );
    Ok(())
}

#[test]
fn ordered_capacity_never_refuses_latest_values() -> TestResult {
    let mut log = EventLog::new(3);
    for node in 1..=3 {
        log.post(press(node)?)?;
    }
    assert!(matches!(
        log.post(press(4)?),
        Err(Error::QueueFull {
            reason: QueueFullReason::Capacity
        })
    ));
    log.post(text(9, 1, "x")?)?;
    log.post(text(9, 2, "xy")?)?;
    log.audit()?;
    let popped = drain(&mut log)?;
    assert_eq!(popped, [press(1)?, press(2)?, press(3)?, text(9, 2, "xy")?]);
    Ok(())
}

#[test]
fn the_ordered_post_that_would_seal_past_the_budget_is_refused() -> TestResult {
    let body = "x".repeat(MAX_TEXT_BYTES);
    let mut log = EventLog::new(1024);
    let mut admitted = 0_u64;
    let refused = loop {
        log.post(text(1, admitted + 1, &body)?)?;
        match log.post(press(1)?) {
            Ok(_) => admitted += 1,
            Err(error) => break error,
        }
        assert!(admitted < 64, "the sealed budget never refused");
    };
    assert!(matches!(
        refused,
        Error::QueueFull {
            reason: QueueFullReason::StateBudget
        }
    ));
    // 8 MiB holds seven sealed maximal texts; the eighth would cross it.
    assert_eq!(admitted, 7);
    log.audit()?;
    assert_eq!(log.usage().sealed_bytes, 7 * charge(&body));

    // State still coalesces in place, and the refusal itself changed nothing.
    let entries = log.usage().entries;
    log.post(text(1, 100, &body)?)?;
    assert_eq!(log.usage().entries, entries);
    log.audit()?;

    let popped = drain(&mut log)?;
    let presses = popped
        .iter()
        .filter(|event| event.kind == EventKind::Press)
        .count();
    assert_eq!(presses, 7);
    assert_eq!(popped.last().and_then(revision), Some(100));
    assert_eq!(log.usage().sealed_bytes, 0);
    // Draining frees the budget, so ordered posts are admitted again.
    log.post(press(1)?)?;
    Ok(())
}

#[test]
fn retire_frees_every_entry_of_a_node_and_nothing_else() -> TestResult {
    let mut log = EventLog::new(8);
    log.post(text(1, 1, "sealed one")?)?;
    log.post(text(2, 1, "other")?)?;
    log.post(press(3)?)?;
    log.post(text(1, 2, "sealed two")?)?;
    log.post(press(3)?)?;
    log.post(text(1, 3, "tail")?)?;
    log.audit()?;
    let retired = log.retire(&[NodeId::new(1)?]);
    log.audit()?;
    let mut revisions: Vec<_> = retired.iter().filter_map(revision).collect();
    revisions.sort_unstable();
    assert_eq!(revisions, [1, 2, 3]);
    assert_eq!(log.usage().sealed_bytes, charge("other"));
    assert_eq!(log.usage().tail_bytes, 0);
    assert_eq!(log.usage().tail_keys, 0);

    // Retiring again, or an unknown node, changes nothing.
    let before = log.usage();
    assert!(log.retire(&[NodeId::new(1)?, NodeId::new(77)?]).is_empty());
    assert_eq!(log.usage(), before);
    log.audit()?;

    assert_eq!(
        drain(&mut log)?,
        [text(2, 1, "other")?, press(3)?, press(3)?]
    );
    // Tombstones popped with the entries around them.
    assert_eq!(log.usage().entries, 0);
    assert!(log.park());
    Ok(())
}

#[test]
fn retire_stops_at_entries_that_already_popped() -> TestResult {
    let mut log = EventLog::new(8);
    log.post(text(1, 1, "a")?)?;
    log.post(press(1)?)?;
    log.post(text(1, 2, "ab")?)?;
    assert_eq!(log.pop(), Some(text(1, 1, "a")?));
    log.audit()?;
    let retired = log.retire(&[NodeId::new(1)?]);
    assert_eq!(retired, [text(1, 2, "ab")?]);
    log.audit()?;
    assert_eq!(drain(&mut log)?, [press(1)?]);
    Ok(())
}

#[test]
fn a_retired_node_posted_again_starts_a_new_chain() -> TestResult {
    let mut log = EventLog::new(8);
    log.post(text(1, 1, "old")?)?;
    log.retire(&[NodeId::new(1)?]);
    log.post(text(1, 2, "new")?)?;
    log.audit()?;
    assert_eq!(drain(&mut log)?, [text(1, 2, "new")?]);
    Ok(())
}

#[test]
fn retire_with_no_latest_entry_takes_the_fast_path() -> TestResult {
    let mut log = EventLog::new(8);
    log.post(press(1)?)?;
    let nodes: Vec<_> = (1..=1_000).map(NodeId::new).collect::<Result<_, _>>()?;
    assert!(log.retire(&nodes).is_empty());
    assert_eq!(log.retire_lookups(), 0);

    // With one key held, the same call looks up every node on each of the six channels.
    log.post(text(5, 1, "x")?)?;
    assert_eq!(log.retire(&nodes).len(), 1);
    assert_eq!(log.retire_lookups(), 6_000);
    log.audit()?;
    Ok(())
}

fn small_budgets() -> Budgets {
    Budgets {
        sealed_bytes: 1024,
        tail_keys: 2,
        tail_bytes: 3 * ENTRY_OVERHEAD_BYTES + 10,
    }
}

#[test]
fn tail_backstops_refuse_and_leave_the_log_unchanged() -> TestResult {
    let mut log = EventLog::with_budgets(8, small_budgets());
    log.post(text(1, 1, "")?)?;
    log.post(text(2, 1, "")?)?;
    let before = log.usage();
    assert!(matches!(
        log.post(text(3, 1, "")?),
        Err(Error::StateFull {
            resource: StateResource::TailKeys
        })
    ));
    assert_eq!(log.usage(), before);
    log.audit()?;

    // An in-place replacement that grows past the byte cap is refused as well.
    let grown = "y".repeat(ENTRY_OVERHEAD_BYTES + 11);
    assert!(matches!(
        log.post(text(1, 2, &grown)?),
        Err(Error::StateFull {
            resource: StateResource::TailBytes
        })
    ));
    assert_eq!(log.usage(), before);
    log.audit()?;

    // Sealing clears the tail caps, so a new key is admitted after an ordered post.
    log.post(press(1)?)?;
    log.post(text(3, 1, "0123456789")?)?;
    // A new key whose value alone exceeds the byte cap is refused.
    let mut fresh = EventLog::with_budgets(8, small_budgets());
    assert!(matches!(
        fresh.post(text(1, 1, &"z".repeat(3 * ENTRY_OVERHEAD_BYTES))?),
        Err(Error::StateFull {
            resource: StateResource::TailBytes
        })
    ));
    fresh.audit()?;
    assert_eq!(fresh.usage().entries, 0);
    log.audit()?;
    assert_eq!(
        drain(&mut log)?,
        [
            text(1, 1, "")?,
            text(2, 1, "")?,
            press(1)?,
            text(3, 1, "0123456789")?
        ]
    );
    Ok(())
}

#[test]
fn park_refuses_while_a_latest_value_is_pending() -> TestResult {
    let mut log = EventLog::new(8);
    assert!(log.park());
    assert!(log.take_idle());
    log.post(text(1, 1, "x")?)?;
    assert!(!log.park());
    assert!(!log.take_idle());
    assert!(log.pop().is_some());
    assert!(log.park());
    Ok(())
}

fn populated() -> Result<EventLog, Box<dyn std::error::Error>> {
    let mut log = EventLog::new(8);
    log.post(text(1, 1, "a")?)?;
    log.post(press(1)?)?;
    log.post(text(1, 2, "ab")?)?;
    log.audit()?;
    Ok(log)
}

#[test]
fn audit_detects_each_corrupted_latest_counter() -> TestResult {
    for (tamper, counter, stored, actual) in [
        (Tamper::SealedBytes(0), Counter::SealedBytes, 0, charge("a")),
        (Tamper::TailBytes(1), Counter::TailBytes, 1, charge("ab")),
        (Tamper::TailKeys(5), Counter::TailKeys, 5, 1),
    ] {
        let mut log = populated()?;
        log.tamper(tamper);
        assert_eq!(
            log.audit(),
            Err(AuditError::Counter {
                counter,
                stored,
                actual
            })
        );
    }
    Ok(())
}

#[test]
fn audit_detects_lost_slots_and_cut_chains() -> TestResult {
    let mut log = populated()?;
    log.tamper(Tamper::ForgetSlots);
    assert_eq!(log.audit(), Err(AuditError::Slots));
    let mut log = populated()?;
    log.tamper(Tamper::CutChains);
    assert!(matches!(log.audit(), Err(AuditError::Chain { .. })));
    Ok(())
}

#[test]
fn image_lifecycle_shares_one_latest_channel_and_retires() -> TestResult {
    let mut log = crate::log::EventLog::new(0);
    let node = tansy_core::NodeId::new(65536)?;
    let request = tansy_core::ImageRequestId::new(1)?;
    for kind in [
        tansy_core::EventKind::ImageLoadStart { request },
        tansy_core::EventKind::ImageLoad {
            request,
            width: 1.try_into()?,
            height: 1.try_into()?,
        },
        tansy_core::EventKind::ImageError {
            request,
            code: tansy_core::ImageErrorCode::Decode,
        },
    ] {
        log.post(tansy_core::Event { node, kind })?;
    }
    assert!(matches!(
        log.pop().ok_or("missing terminal image event")?.kind,
        tansy_core::EventKind::ImageError { .. }
    ));
    assert!(log.pop().is_none());
    log.post(tansy_core::Event {
        node,
        kind: tansy_core::EventKind::ImageLoadStart { request },
    })?;
    log.retire(&[node]);
    assert!(log.pop().is_none());
    Ok(())
}

fn list_range(node: u64, revision: u64) -> Result<Event, Box<dyn std::error::Error>> {
    Ok(Event {
        node: NodeId::new(node)?,
        kind: EventKind::ListRange(tansy_core::ListRange::new(revision, 0, 512, None)?),
    })
}

#[test]
fn range_replaces_in_place_and_ordered_events_seal_it() -> TestResult {
    let mut log = EventLog::new(4);
    log.post(list_range(1, 1)?)?;
    log.post(list_range(2, 1)?)?;
    log.post(list_range(1, 2)?)?;
    assert_eq!(log.usage().tail_keys, 2);
    assert_eq!(log.usage().tail_bytes, 2 * ENTRY_OVERHEAD_BYTES);
    assert_eq!(log.pop(), Some(list_range(1, 2)?));
    assert_eq!(log.pop(), Some(list_range(2, 1)?));
    assert_eq!(log.pop(), None);
    log.post(list_range(1, 3)?)?;
    log.post(press(2)?)?;
    log.post(list_range(1, 4)?)?;
    assert_eq!(log.pop(), Some(list_range(1, 3)?));
    assert_eq!(log.pop(), Some(press(2)?));
    assert_eq!(log.pop(), Some(list_range(1, 4)?));
    assert_eq!(log.pop(), None);
    log.audit()?;
    Ok(())
}

#[test]
fn destroyed_windowed_list_retires_sealed_and_tail_ranges() -> TestResult {
    let windowed = NodeId::new(65_536)?;
    let ordinary = NodeId::new(65_537)?;
    let mut tree = tansy_core::Tree::new();
    let batch = |ops| tansy_core::Batch {
        version: tansy_core::PROTOCOL_VERSION,
        ops,
    };
    let extent = tansy_core::ItemExtent::new(40.0)?;
    let config = |windowed| tansy_core::ListConfig {
        outline: false,
        reorder: false,
        selection: None,
        row_metadata: tansy_core::ListMetadata::default(),
        windowed,
        axis: tansy_core::ListAxis::Vertical,
        extent: tansy_core::ListExtent::Fixed(extent),
        overscan: None,
    };
    tree.apply(batch(vec![
        tansy_core::Op::Create {
            id: windowed,
            kind: tansy_core::Kind::View(tansy_core::Props {
                list: Some(Box::new(config(true))),
                ..tansy_core::Props::default()
            }),
        },
        tansy_core::Op::Create {
            id: ordinary,
            kind: tansy_core::Kind::View(tansy_core::Props {
                list: Some(Box::new(config(false))),
                ..tansy_core::Props::default()
            }),
        },
    ]))?;
    let mut log = EventLog::new(4);
    log.post(list_range(windowed.get(), 1)?)?;
    log.post(press(1)?)?;
    log.post(list_range(windowed.get(), 2)?)?;
    let changes = tree.apply(batch(vec![
        tansy_core::Op::Destroy { id: windowed },
        tansy_core::Op::Destroy { id: ordinary },
    ]))?;
    assert_eq!(changes.retired_channels, [windowed]);
    assert_eq!(log.retire(&changes.retired_channels).len(), 2);
    assert_eq!(log.usage().tail_keys, 0);
    assert_eq!(log.usage().tail_bytes, 0);
    assert_eq!(log.usage().sealed_bytes, 0);
    assert_eq!(log.pop(), Some(press(1)?));
    assert_eq!(log.pop(), None);
    log.audit()?;
    Ok(())
}

fn selection_snapshot(
    node: u64,
    revision: u64,
    sync: bool,
) -> Result<Event, Box<dyn std::error::Error>> {
    Ok(Event {
        node: NodeId::new(node)?,
        kind: EventKind::SelectionChange(Box::new(tansy_core::SelectionChange {
            revision,
            rows_revision: 1,
            ranges: Box::new([tansy_core::SelectionRange { start: 2, count: 3 }]),
            anchor: None,
            cursor: Some(2),
            sync,
        })),
    })
}

#[test]
fn selection_coalesces_sync_and_retires_both_list_channels() -> TestResult {
    let mut log = EventLog::new(8);
    for older_sync in [false, true] {
        for newer_sync in [false, true] {
            log.post(selection_snapshot(1, 1, older_sync)?)?;
            log.post(selection_snapshot(1, 2, newer_sync)?)?;
            assert_eq!(log.usage().tail_bytes, ENTRY_OVERHEAD_BYTES + 8);
            assert_eq!(
                log.pop(),
                Some(selection_snapshot(1, 2, older_sync && newer_sync)?)
            );
        }
    }
    log.post(list_range(1, 1)?)?;
    log.post(selection_snapshot(1, 3, false)?)?;
    log.post(press(2)?)?;
    log.post(list_range(1, 2)?)?;
    log.post(selection_snapshot(1, 4, true)?)?;
    assert_eq!(log.retire(&[NodeId::new(1)?]).len(), 4);
    assert_eq!(log.pop(), Some(press(2)?));
    assert_eq!(log.pop(), None);
    log.audit()?;
    Ok(())
}

/// A selectable list keeps its logical rows and its selection when it stops being
/// windowed, so the switch retires nothing: `retire` empties all of a node's channels and
/// would drop the selection snapshot too. The stale range still pops; JS ignores it, as
/// it must ignore one popped between its commit and the native apply.
#[test]
fn a_selectable_list_that_stops_being_windowed_keeps_its_pending_selection() -> TestResult {
    use tansy_core::{
        Batch, ItemExtent, Kind, ListAxis, ListConfig, ListExtent, ListMetadata, Op, Patch, Props,
        PropsPatch, SelectionConfig, SelectionHighlight, SelectionMode, Tree,
    };
    let list = NodeId::new(65_536)?;
    let extent = ItemExtent::new(40.0)?;
    let config = |windowed| ListConfig {
        outline: false,
        reorder: false,
        selection: Some(SelectionConfig {
            mode: SelectionMode::Multiple,
            allow_empty: true,
            highlight: SelectionHighlight::Native,
        }),
        row_metadata: ListMetadata::default(),
        windowed,
        axis: ListAxis::Vertical,
        extent: ListExtent::Fixed(extent),
        overscan: None,
    };
    let batch = |op| Batch {
        version: tansy_core::PROTOCOL_VERSION,
        ops: vec![op],
    };
    let mut tree = Tree::new();
    tree.apply(batch(Op::Create {
        id: list,
        kind: Kind::View(Props {
            list: Some(Box::new(config(true))),
            ..Props::default()
        }),
    }))?;
    let mut log = EventLog::new(4);
    log.post(list_range(list.get(), 0)?)?;
    log.post(selection_snapshot(list.get(), 1, false)?)?;
    let changes = tree.apply(batch(Op::Patch {
        id: list,
        props: PropsPatch {
            list: Some(Box::new(Patch::Set(config(false)))),
            ..PropsPatch::default()
        },
    }))?;
    assert!(tree.list_rows(list).is_some());
    assert_eq!(changes.retired_channels, []);
    log.retire(&changes.retired_channels);
    assert_eq!(log.pop(), Some(list_range(list.get(), 0)?));
    assert_eq!(log.pop(), Some(selection_snapshot(list.get(), 1, false)?));
    assert_eq!(log.pop(), None);
    log.post(list_range(list.get(), 0)?)?;
    log.post(selection_snapshot(list.get(), 2, false)?)?;
    let changes = tree.apply(batch(Op::Destroy { id: list }))?;
    assert_eq!(changes.retired_channels, [list]);
    assert_eq!(log.retire(&changes.retired_channels).len(), 2);
    log.audit()?;
    Ok(())
}

fn split_snapshot(node: u64, size: f64, active: bool) -> Result<Event, Box<dyn std::error::Error>> {
    let pane = tansy_core::SplitPaneSnapshot {
        node: NodeId::new(node + 1)?,
        size: tansy_core::NonNegative::new(size)?,
        collapsed: false,
    };
    Ok(Event {
        node: NodeId::new(node)?,
        kind: EventKind::SplitChange(Box::new(tansy_core::SplitChange::new(
            vec![pane; 2].into(),
            active,
        )?)),
    })
}

#[test]
fn split_snapshots_replace_in_place_and_retire_with_their_view() -> TestResult {
    let mut log = EventLog::new(8);
    log.post(split_snapshot(1, 10.0, true)?)?;
    log.post(split_snapshot(1, 20.0, false)?)?;
    assert_eq!(log.usage().tail_keys, 1);
    assert_eq!(log.usage().tail_bytes, ENTRY_OVERHEAD_BYTES + 2 * 24);
    assert_eq!(log.pop(), Some(split_snapshot(1, 20.0, false)?));
    log.post(split_snapshot(1, 30.0, true)?)?;
    log.post(press(2)?)?;
    log.post(split_snapshot(1, 40.0, false)?)?;
    assert_eq!(log.retire(&[NodeId::new(1)?]).len(), 2);
    assert_eq!(log.pop(), Some(press(2)?));
    assert_eq!(log.pop(), None);
    log.audit()?;
    Ok(())
}

#[test]
fn selection_tail_budget_matches_documented_aggregate_arithmetic() {
    assert_eq!(crate::MAX_TAIL_KEYS, 2 * tansy_core::MAX_NODES);
    assert_eq!(tansy_core::MAX_TOTAL_SELECTION_RANGES, 262_144);
    assert_eq!(size_of::<tansy_core::SplitPaneSnapshot>(), 24);
    assert_eq!(crate::MAX_TAIL_BYTES, 59_674_368);
    assert_eq!(
        crate::MAX_TAIL_BYTES,
        tansy_core::MAX_TOTAL_TEXT_BYTES
            + crate::MAX_TAIL_KEYS * crate::ENTRY_OVERHEAD_BYTES
            + tansy_core::MAX_NODES * crate::MAX_FIXED_PAYLOAD_BYTES
            + tansy_core::MAX_TOTAL_SELECTION_RANGES * size_of::<tansy_core::SelectionRange>()
            + tansy_core::MAX_NODES * size_of::<tansy_core::SplitPaneSnapshot>()
    );
}

#[test]
fn resetting_split_declaration_retires_pending_native_snapshots() -> TestResult {
    use tansy_core::{Batch, Kind, Op, Patch, Props, PropsPatch, Split, Tree, ViewDeclarations};
    let split = NodeId::new(65_536)?;
    let mut tree = Tree::default();
    let batch = |ops| Batch {
        version: tansy_core::PROTOCOL_VERSION,
        ops,
    };
    tree.apply(batch(vec![Op::Create {
        id: split,
        kind: Kind::View(Props {
            view: ViewDeclarations {
                split: Some(Split::default()),
                ..ViewDeclarations::default()
            }
            .into(),
            ..Props::default()
        }),
    }]))?;
    let mut log = EventLog::new(8);
    log.post(split_snapshot(split.get(), 20.0, true)?)?;
    log.post(press(2)?)?;
    log.post(split_snapshot(split.get(), 30.0, false)?)?;
    let changes = tree.apply(batch(vec![Op::Patch {
        id: split,
        props: PropsPatch {
            view: tansy_core::ViewPatch {
                split: Patch::Reset,
                ..tansy_core::ViewPatch::default()
            }
            .into(),
            ..PropsPatch::default()
        },
    }]))?;
    assert_eq!(changes.retired_channels, [split]);
    assert_eq!(log.retire(&changes.retired_channels).len(), 2);
    assert_eq!(log.pop(), Some(press(2)?));
    assert_eq!(log.pop(), None);
    log.audit()?;
    Ok(())
}
