//! The slider `value` channel: `value_change` is latest and coalesces like `change_text`,
//! `slide_start` and `slide_end` are ordered, retirement drops a destroyed slider's
//! pending value, the budgets charge it like every other latest value, and the live
//! engine receives all three kinds.

use super::*;
use crate::log::{Budgets, EventLog, Usage};
use crate::{ENTRY_OVERHEAD_BYTES, StateResource};
use dekto_core::{EventKind, NodeId, ValueChange};

fn value(node: u64, revision: u64, sync: bool) -> Result<Event, Box<dyn StdError>> {
    // Each revision has its own fractional value, so a popped snapshot names the post it
    // came from and JSON keeps it a float.
    #[expect(
        clippy::cast_precision_loss,
        reason = "test revisions are far below 2^52"
    )]
    let number = revision as f64 + 0.5;
    Ok(Event {
        node: NodeId::new(node)?,
        kind: EventKind::ValueChange(ValueChange::new(number, revision)?.with_sync(sync)),
    })
}

fn slide(node: u64, start: bool) -> Result<Event, Box<dyn StdError>> {
    Ok(Event {
        node: NodeId::new(node)?,
        kind: if start {
            EventKind::SlideStart
        } else {
            EventKind::SlideEnd
        },
    })
}

fn drain(log: &mut EventLog) -> Result<Vec<Event>, Box<dyn StdError>> {
    let mut popped = Vec::new();
    while let Some(event) = log.pop() {
        popped.push(event);
        log.audit()?;
    }
    Ok(popped)
}

#[test]
fn value_changes_of_one_slider_coalesce_to_the_newest_in_one_fixed_size_entry() -> TestResult {
    let mut log = EventLog::new(8);
    let mut displaced = 0;
    for revision in 1..=10_000 {
        if log.post(value(1, revision, false)?)?.is_some() {
            displaced += 1;
        }
    }
    log.audit()?;
    assert_eq!(displaced, 9_999);
    // A snapshot owns no heap data, so it is charged the entry overhead alone.
    assert_eq!(
        log.usage(),
        Usage {
            ordered: 0,
            sealed_bytes: 0,
            tail_keys: 1,
            tail_bytes: ENTRY_OVERHEAD_BYTES,
            entries: 1,
        }
    );
    assert_eq!(drain(&mut log)?, [value(1, 10_000, false)?]);
    assert_eq!(log.usage().tail_bytes, 0);
    Ok(())
}

/// The in-place replacement follows `ValueChange::coalesce` for every pair of flags: a
/// sync reply never hides a native change, and the newest value and revision win.
#[test]
fn replacement_applies_value_change_coalesce() -> TestResult {
    for older in [false, true] {
        for newer in [false, true] {
            let mut log = EventLog::new(8);
            log.post(value(1, 1, older)?)?;
            log.post(value(1, 2, newer)?)?;
            let expected = ValueChange::new(1.5, 1)?
                .with_sync(older)
                .coalesce(ValueChange::new(2.5, 2)?.with_sync(newer));
            assert_eq!(expected.sync(), older && newer);
            assert_eq!(
                drain(&mut log)?,
                [Event {
                    node: NodeId::new(1)?,
                    kind: EventKind::ValueChange(expected),
                }],
                "older {older}, newer {newer}"
            );
        }
    }
    // Many snapshots with one native change among replies still surface as a change.
    let mut log = EventLog::new(8);
    for revision in 1..=50 {
        log.post(value(1, revision, revision != 17)?)?;
    }
    assert_eq!(drain(&mut log)?, [value(1, 50, false)?]);
    Ok(())
}

/// Delivery rule 2 for a drag: `slide_end` pops after the newest `value_change` posted
/// before it, values after it are not merged across it, and slide events are FIFO.
#[test]
fn slide_events_are_ordered_and_follow_the_value_posted_before_them() -> TestResult {
    let mut log = EventLog::new(8);
    log.post(slide(1, true)?)?;
    for revision in 1..=5 {
        log.post(value(1, revision, false)?)?;
    }
    log.post(slide(1, false)?)?;
    // A post-release native change (a range re-snap) is queued behind the end.
    log.post(value(1, 6, false)?)?;
    log.post(slide(1, true)?)?;
    log.post(slide(1, false)?)?;
    log.audit()?;
    assert_eq!(
        drain(&mut log)?,
        [
            slide(1, true)?,
            value(1, 5, false)?,
            slide(1, false)?,
            value(1, 6, false)?,
            slide(1, true)?,
            slide(1, false)?,
        ]
    );
    Ok(())
}

#[test]
fn slide_events_count_against_ordered_capacity_and_values_never_do() -> TestResult {
    let mut log = EventLog::new(1);
    log.post(slide(1, true)?)?;
    assert!(matches!(
        log.post(slide(1, false)?),
        Err(Error::QueueFull {
            reason: crate::QueueFullReason::Capacity
        })
    ));
    for revision in 1..=3 {
        log.post(value(1, revision, false)?)?;
        log.post(value(2, revision, false)?)?;
    }
    log.audit()?;
    let popped = drain(&mut log)?;
    assert_eq!(popped.first(), Some(&slide(1, true)?));
    assert_eq!(popped.len(), 3);
    assert!(popped.contains(&value(1, 3, false)?) && popped.contains(&value(2, 3, false)?));
    Ok(())
}

#[test]
fn a_retired_slider_drops_its_sealed_and_pending_values_only() -> TestResult {
    let mut log = EventLog::new(8);
    log.post(value(1, 1, false)?)?;
    log.post(value(2, 1, false)?)?;
    log.post(slide(1, false)?)?;
    log.post(value(1, 2, false)?)?;
    log.audit()?;
    assert_eq!(log.usage().sealed_bytes, 2 * ENTRY_OVERHEAD_BYTES);
    assert_eq!(log.usage().tail_bytes, ENTRY_OVERHEAD_BYTES);

    let retired = log.retire(&[NodeId::new(1)?]);
    log.audit()?;
    assert_eq!(retired, [value(1, 2, false)?, value(1, 1, false)?]);
    assert_eq!(log.usage().sealed_bytes, ENTRY_OVERHEAD_BYTES);
    assert_eq!(log.usage().tail_bytes, 0);
    assert_eq!(log.usage().tail_keys, 0);
    // The ordered event stays; the other slider's value is untouched.
    assert_eq!(drain(&mut log)?, [value(2, 1, false)?, slide(1, false)?]);
    assert_eq!(log.usage().entries, 0);
    Ok(())
}

/// The nodes core reports for retirement when a batch destroys a slider are exactly what
/// the log needs: its pending re-snap is dropped and never delivered.
#[test]
fn destroying_a_slider_retires_the_value_its_range_patch_posted() -> TestResult {
    let slider = NodeId::new(65_536)?;
    let mut tree = dekto_core::Tree::default();
    tree.add_root(NodeId::new(0)?)?;
    let batch = |ops| dekto_core::Batch {
        version: dekto_core::PROTOCOL_VERSION,
        ops,
    };
    tree.apply(batch(vec![dekto_core::Op::Create {
        id: slider,
        kind: dekto_core::Kind::Slider(Box::new(dekto_core::SliderProps {
            max: 10.0,
            default_value: Some(8.0),
            value_change: true,
            ..dekto_core::SliderProps::default()
        })),
    }]))?;
    let changes = tree.apply(batch(vec![dekto_core::Op::Patch {
        id: slider,
        props: dekto_core::PropsPatch {
            slider: Some(Box::new(dekto_core::SliderPatch {
                max: dekto_core::Patch::Set(4.0),
                ..dekto_core::SliderPatch::default()
            })),
            ..dekto_core::PropsPatch::default()
        },
    }]))?;
    let mut log = EventLog::new(8);
    for event in changes.slider_events {
        log.post(event)?;
    }
    log.post(slide(1, true)?)?;
    let changes = tree.apply(batch(vec![dekto_core::Op::Destroy { id: slider }]))?;
    assert_eq!(changes.retired_channels, [slider]);
    let retired = log.retire(&changes.retired_channels);
    assert_eq!(
        retired,
        [Event {
            node: slider,
            kind: EventKind::ValueChange(ValueChange::new(4.0, 1)?),
        }]
    );
    log.audit()?;
    assert_eq!(drain(&mut log)?, [slide(1, true)?]);
    assert_eq!(log.usage().sealed_bytes, 0);
    Ok(())
}

#[test]
fn value_snapshots_are_charged_against_the_sealed_and_tail_budgets() -> TestResult {
    // One sealed value fits; a second would seal past the budget.
    let budgets = Budgets {
        sealed_bytes: ENTRY_OVERHEAD_BYTES,
        tail_keys: 2,
        tail_bytes: 2 * ENTRY_OVERHEAD_BYTES,
    };
    let mut log = EventLog::with_budgets(8, budgets);
    log.post(value(1, 1, false)?)?;
    log.post(slide(1, true)?)?;
    log.post(value(2, 1, false)?)?;
    let before = log.usage();
    assert!(matches!(
        log.post(slide(2, true)?),
        Err(Error::QueueFull {
            reason: crate::QueueFullReason::StateBudget
        })
    ));
    assert_eq!(log.usage(), before);
    // The tail key cap counts value keys like any other.
    log.post(value(3, 1, false)?)?;
    assert!(matches!(
        log.post(value(4, 1, false)?),
        Err(Error::StateFull {
            resource: StateResource::TailKeys
        })
    ));
    assert_eq!(log.usage().tail_keys, 2);
    log.audit()?;
    Ok(())
}

/// Every channel retires together in one lookup per channel, even for a hostile producer.
#[test]
fn retire_visits_all_six_latest_channels() -> TestResult {
    let mut log = EventLog::new(8);
    let node = NodeId::new(9)?;
    log.post(value(9, 1, false)?)?;
    log.post(Event {
        node,
        kind: EventKind::ImageLoadStart {
            request: dekto_core::ImageRequestId::new(1)?,
        },
    })?;
    log.post(Event {
        node,
        kind: EventKind::ChangeText(dekto_core::TextChange::new(
            "t".into(),
            1,
            dekto_core::TextSelection {
                anchor: dekto_core::editing::Utf16Offset(0),
                head: dekto_core::editing::Utf16Offset(0),
            },
            None,
        )?),
    })?;
    log.post(Event {
        node,
        kind: EventKind::ListRange(dekto_core::ListRange::new(1, 0, 1, None)?),
    })?;
    assert_eq!(log.retire(&[node]).len(), 4);
    assert_eq!(log.retire_lookups(), 6);
    log.audit()?;
    assert!(log.pop().is_none());
    Ok(())
}

const LOGGER: &str =
    "__dekto.listen({event(e){console.log(JSON.stringify(e, Object.keys(e).sort()))},fatal(){}})";

/// The live engine receives each kind with its exact wire shape, and a drag reaches JS as
/// start, the newest value, end: the value it ends at is known before `slide_end` runs.
#[test]
fn javascript_receives_a_drag_as_start_newest_value_end() -> TestResult {
    let mut steps = vec![Step::Post(slide(65_536, true)?)];
    for revision in 1..=20 {
        steps.push(Step::Post(value(65_536, revision, false)?));
    }
    steps.push(Step::Post(slide(65_536, false)?));
    steps.push(Step::Post(Event {
        node: NodeId::new(65_537)?,
        kind: EventKind::ValueChange(
            ValueChange::new(-9_007_199_254_740_991.0, dekto_core::MAX_ID)?.with_sync(true),
        ),
    }));
    let outputs = manual(LOGGER, steps)?;
    let lines = console_text(&outputs)
        .into_iter()
        .map(serde_json::from_str)
        .collect::<Result<Vec<serde_json::Value>, _>>()?;
    assert_eq!(
        lines,
        [
            serde_json::json!({"kind": "slide_start", "node": 65_536, "priority": "discrete"}),
            serde_json::json!({
                "kind": "value_change", "node": 65_536, "priority": "discrete",
                "revision": 20, "sync": false, "value": 20.5,
            }),
            serde_json::json!({"kind": "slide_end", "node": 65_536, "priority": "discrete"}),
            serde_json::json!({
                "kind": "value_change", "node": 65_537, "priority": "discrete",
                "revision": 9_007_199_254_740_991_u64, "sync": true,
                "value": -9_007_199_254_740_991_i64,
            }),
        ]
    );
    // Core's own wire form of each event agrees with what the engine delivered.
    let wire = [
        serde_json::to_value(slide(65_536, true)?)?,
        serde_json::to_value(value(65_536, 20, false)?)?,
        serde_json::to_value(slide(65_536, false)?)?,
    ];
    assert_eq!(lines.get(..3), Some(&wire[..]));
    Ok(())
}
