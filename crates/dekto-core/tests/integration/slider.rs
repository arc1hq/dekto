//! Slider native state, rollback and wire guarantees.
#![expect(
    clippy::float_cmp,
    reason = "exact numeric outputs and revision identity are the slider contract"
)]
use crate::support::{batch, id};
use dekto_core::*;
use serde_json::json;

fn slider(props: &serde_json::Value) -> Tree {
    let mut tree = Tree::new();
    tree.apply(
        serde_json::from_value(
            json!({"version":dekto_core::PROTOCOL_VERSION,"ops":[{"op":"create","id":65536,"kind":{"slider":props}}]}),
        )
        .unwrap(),
    )
    .unwrap();
    tree
}

fn patch(props: &serde_json::Value) -> Op {
    serde_json::from_value(json!({"op":"patch","id":65536,"props":props})).unwrap()
}

#[test]
fn defaults_clamping_snapping_and_continuous_values() {
    for (props, expected) in [
        (json!({}), 0.0),
        (json!({"min":-10,"max":10}), -10.0),
        (json!({"min":2,"max":2,"default_value":100}), 2.0),
        (json!({"max":10,"step":3,"default_value":10}), 9.0),
        (json!({"max":0.3,"step":0.1,"default_value":0.3}), 0.3),
        (json!({"max":10,"step":3,"default_value":4.5}), 6.0),
        (
            json!({"min":-10,"max":10,"step":3,"default_value":-8.5}),
            -7.0,
        ),
        (
            json!({"min":-10,"max":10,"step":0,"default_value":1.25}),
            1.25,
        ),
        (json!({"max":10,"default_value":100}), 10.0),
        (json!({"min":-10,"max":10,"default_value":-100}), -10.0),
        (json!({"step":5e-324,"default_value":0.5}), 0.5),
    ] {
        let tree = slider(&props);
        let state = tree.slider_state(id(65536)).unwrap();
        assert_eq!(state.value(), expected, "{props}");
        assert_eq!(state.revision(), 0);
        assert!(
            matches!(tree.get(id(65536)).unwrap().kind(), NodeKind::Element(Kind::Slider(props)) if props.props.focusable == Focusable::Yes)
        );
    }
}

#[test]
fn native_mutations_validate_refuse_disabled_and_do_not_advance_tree_revision() {
    let mut tree = slider(&json!({"max":10,"step":3}));
    let revision = tree.revision();
    assert!(tree.set_slider_value(id(65536), 10.0).unwrap());
    assert!(!tree.set_slider_value(id(65536), 100.0).unwrap());
    assert_eq!(tree.revision(), revision);
    assert_eq!(tree.slider_state(id(65536)).unwrap().revision(), 1);
    for value in [
        f64::NAN,
        f64::INFINITY,
        f64::NEG_INFINITY,
        9_007_199_254_740_992.0,
    ] {
        let before = tree.clone();
        assert!(tree.set_slider_value(id(65536), value).is_err());
        assert_eq!(tree, before);
    }
    tree.apply(batch(vec![patch(&json!({"disabled":{"set":true}}))]))
        .unwrap();
    assert!(!tree.set_slider_value(id(65536), 0.0).unwrap());
    assert_eq!(tree.slider_state(id(65536)).unwrap().value(), 9.0);
    assert_eq!(tree.slider_state(id(0)), None);
    assert!(matches!(
        tree.set_slider_value(id(0), 1.0),
        Err(Reason::Missing { .. })
    ));
}

#[test]
fn range_patches_emit_final_native_snapshot_and_rollback_state() {
    let mut tree = slider(&json!({"max":10,"default_value":8,"value_change":true}));
    let changes = tree
        .apply(batch(vec![patch(&json!({"step":{"set":3}}))]))
        .unwrap();
    assert!(changes.live.first().unwrap().slider);
    assert_eq!(
        changes.slider_events,
        vec![Event {
            node: id(65536),
            kind: EventKind::ValueChange(ValueChange::new(9.0, 1).unwrap())
        }]
    );
    let changes = tree
        .apply(batch(vec![
            patch(&json!({"default_value":{"set":-100}})),
            patch(&json!({"default_value":"reset"})),
        ]))
        .unwrap();
    assert!(changes.live.is_empty());
    assert!(changes.slider_events.is_empty());
    assert_eq!(tree.slider_state(id(65536)).unwrap().value(), 9.0);
    let before = tree.clone();
    assert!(
        tree.apply(batch(vec![
            patch(&json!({"max":{"set":5}})),
            patch(&json!({"min":{"set":6}}))
        ]))
        .is_err()
    );
    assert_eq!(tree, before);
    let changes = tree
        .apply(batch(vec![patch(
            &json!({"max":{"set":5},"disabled":{"set":true}}),
        )]))
        .unwrap();
    assert_eq!(tree.slider_state(id(65536)).unwrap().value(), 3.0);
    assert_eq!(tree.slider_state(id(65536)).unwrap().revision(), 2);
    assert_eq!(changes.slider_events.len(), 1);
    let changes = tree
        .apply(batch(vec![
            patch(&json!({"max":{"set":2}})),
            Op::Destroy { id: id(65536) },
            Op::Create {
                id: id(65537),
                kind: Kind::Slider(Box::default()),
            },
        ]))
        .unwrap();
    assert!(changes.slider_events.is_empty());
    assert_eq!(changes.retired_channels, vec![id(65536)]);
}

#[test]
fn parent_child_matrix_and_kind_specific_patches() {
    for parent in [
        Kind::View(Props::default()),
        Kind::Text(Props::default()),
        Kind::Slider(Box::default()),
        Kind::Raw(String::new()),
        Kind::ActivityIndicator(Box::default()),
    ] {
        let accepted = matches!(parent, Kind::View(_));
        let mut tree = Tree::new();
        tree.apply(batch(vec![
            Op::Create {
                id: id(65536),
                kind: parent,
            },
            Op::Create {
                id: id(65537),
                kind: Kind::Slider(Box::default()),
            },
        ]))
        .unwrap();
        assert_eq!(
            tree.apply(batch(vec![Op::Append {
                parent: id(65536),
                child: id(65537)
            }]))
            .is_ok(),
            accepted
        );
    }
    let mut tree = slider(&json!({}));
    for props in [
        json!({"scroll":"reset"}),
        json!({"list":"reset"}),
        json!({"default_value":{"set":"text"}}),
        json!({"editable":{"set":true}}),
    ] {
        assert!(matches!(
            tree.apply(batch(vec![patch(&props)])),
            Err(ApplyError::Op {
                reason: Reason::Kind { .. },
                ..
            })
        ));
    }
    tree.apply(batch(vec![Op::Create {
        id: id(65537),
        kind: Kind::View(Props::default()),
    }]))
    .unwrap();
    assert!(matches!(
        tree.apply(batch(vec![Op::Patch {
            id: id(65537),
            props: PropsPatch {
                slider: Some(Box::new(SliderPatch {
                    disabled: Patch::Set(true),
                    ..Default::default()
                })),
                ..Default::default()
            }
        }])),
        Err(ApplyError::Op {
            reason: Reason::Kind { .. },
            ..
        })
    ));
}

#[test]
fn snapshots_coalesce_sync_with_and_and_validate_safe_numbers() {
    for older in [false, true] {
        for newer in [false, true] {
            let result = ValueChange::new(0.25, 1)
                .unwrap()
                .with_sync(older)
                .coalesce(ValueChange::new(0.75, 2).unwrap().with_sync(newer));
            assert_eq!(result.value(), 0.75);
            assert_eq!(result.revision(), 2);
            assert_eq!(result.sync(), older && newer);
        }
    }
    assert!(ValueChange::new(f64::NAN, 0).is_err());
    assert!(ValueChange::new(f64::INFINITY, 0).is_err());
    assert!(ValueChange::new(0.0, MAX_ID + 1).is_err());
    // Protocol v20's out-of-line layer adds one pointer to each record.
    assert_eq!(size_of::<Op>(), 128);
    assert_eq!(size_of::<Props>(), 64);
    assert_eq!(size_of::<NodeChange>(), 32);
}

fn request(expected_revision: u64, value: f64) -> Op {
    Op::SetSliderValue(Box::new(
        SliderValueRequest::new(id(65536), expected_revision, value).unwrap(),
    ))
}

#[test]
fn controlled_requests_snap_ack_echo_and_resync_without_subscription() {
    let mut tree = slider(&json!({"value": 4, "max": 10, "step": 3}));
    assert_eq!(tree.slider_state(id(65536)).unwrap().value(), 3.0);
    let echo = tree.apply(batch(vec![request(0, 4.0)])).unwrap();
    assert!(echo.live.is_empty());
    assert!(echo.slider_events.is_empty());
    let ack = tree.apply(batch(vec![request(0, 8.0)])).unwrap();
    assert_eq!(
        ack.live.first().unwrap().slider_reply,
        Some(SliderReply::Ack)
    );
    assert_eq!(ack.slider_events.len(), 1);
    let expected = Event {
        node: id(65536),
        kind: EventKind::ValueChange(ValueChange::new(9.0, 1).unwrap().with_sync(true)),
    };
    assert_eq!(*ack.slider_events.first().unwrap(), expected);
    let stale = tree.apply(batch(vec![request(0, 0.0)])).unwrap();
    assert_eq!(
        stale.live.first().unwrap().slider_reply,
        Some(SliderReply::Resync)
    );
    assert_eq!(stale.slider_events, vec![expected]);
    let before = *tree.slider_state(id(65536)).unwrap();
    let error = tree.apply(batch(vec![request(2, 0.0)])).unwrap_err();
    assert_eq!(
        error,
        ApplyError::Op {
            op: 0,
            reason: Reason::SliderRevision { id: id(65536) }
        }
    );
    assert_eq!(*tree.slider_state(id(65536)).unwrap(), before);
}

#[test]
fn controlled_requests_roll_back_duplicates_and_later_failures() {
    let duplicate = Reason::SliderRevision { id: id(65536) };
    for (operations, reason) in [
        // A second request is a duplicate even when its revision is the one the first
        // produced, and even when the first changed nothing.
        (vec![request(0, 0.5), request(1, 0.75)], duplicate.clone()),
        (vec![request(0, 0.0), request(0, 0.0)], duplicate),
        (
            vec![request(0, 0.5), Op::Destroy { id: id(99999) }],
            Reason::Missing { id: id(99999) },
        ),
    ] {
        let mut tree = slider(&json!({"value":0}));
        let before = *tree.slider_state(id(65536)).unwrap();
        assert_eq!(
            tree.apply(batch(operations)).unwrap_err(),
            ApplyError::Op { op: 1, reason }
        );
        assert_eq!(*tree.slider_state(id(65536)).unwrap(), before);
        let changes = tree.apply(batch(vec![request(0, 0.5)])).unwrap();
        assert_eq!(
            changes.live.first().unwrap().slider_reply,
            Some(SliderReply::Ack)
        );
    }
}

#[test]
fn controlled_created_and_destroyed_replies_and_disabled_requests() {
    let mut tree = Tree::new();
    let create = Op::Create {
        id: id(65536),
        kind: Kind::Slider(Box::new(SliderProps {
            value: Some(0.0),
            disabled: true,
            ..SliderProps::default()
        })),
    };
    let changes = tree.apply(batch(vec![create, request(0, 0.5)])).unwrap();
    assert!(changes.live.first().unwrap().created);
    assert_eq!(
        changes.live.first().unwrap().slider_reply,
        Some(SliderReply::Ack)
    );
    assert_eq!(changes.slider_events.len(), 1);
    assert!(!tree.set_slider_value(id(65536), 0.75).unwrap());
    let destroyed = tree
        .apply(batch(vec![request(0, 1.0), Op::Destroy { id: id(65536) }]))
        .unwrap();
    assert!(destroyed.live.is_empty());
    assert!(destroyed.slider_events.is_empty());
}

#[test]
fn slider_modes_and_request_target_errors_are_typed() {
    let mut uncontrolled = slider(&json!({}));
    assert_eq!(
        uncontrolled
            .apply(batch(vec![request(0, 1.0)]))
            .unwrap_err(),
        ApplyError::Op {
            op: 0,
            reason: Reason::SliderMode { id: id(65536) }
        }
    );
    for props in [json!({}), json!({"value":0})] {
        for value in [json!("reset"), json!({"set":0.5}), json!({"set":"text"})] {
            let mut tree = slider(&props);
            assert_eq!(
                tree.apply(batch(vec![patch(&json!({"value":value}))]))
                    .unwrap_err(),
                ApplyError::Op {
                    op: 0,
                    reason: Reason::SliderMode { id: id(65536) }
                }
            );
        }
    }
    let mut tree = Tree::new();
    assert_eq!(
        tree.apply(batch(vec![request(0, 0.0)])).unwrap_err(),
        ApplyError::Op {
            op: 0,
            reason: Reason::Missing { id: id(65536) }
        }
    );
    tree.apply(batch(vec![Op::Create {
        id: id(65536),
        kind: Kind::View(Props::default()),
    }]))
    .unwrap();
    assert_eq!(
        tree.apply(batch(vec![request(0, 0.0)])).unwrap_err(),
        ApplyError::Op {
            op: 0,
            reason: Reason::Kind { id: id(65536) }
        }
    );
}

#[test]
fn controlled_range_changes_post_unsubscribed_native_snapshot() {
    let mut tree = slider(&json!({"value":0.75}));
    let changes = tree
        .apply(batch(vec![patch(&json!({"max":{"set":0.5}}))]))
        .unwrap();
    assert_eq!(
        changes.slider_events,
        vec![Event {
            node: id(65536),
            kind: EventKind::ValueChange(ValueChange::new(0.5, 1).unwrap())
        }]
    );
}

#[test]
fn typed_slider_value_reset_survives_wire_round_trip() {
    let operation = Op::Patch {
        id: id(65536),
        props: PropsPatch {
            slider: Some(Box::new(SliderPatch {
                value: Patch::Reset,
                ..SliderPatch::default()
            })),
            ..PropsPatch::default()
        },
    };
    let wire = serde_json::to_value(operation).unwrap();
    assert_eq!(
        *wire.get("props").unwrap().get("value").unwrap(),
        json!("reset")
    );
    let mut tree = slider(&json!({"value":0}));
    assert_eq!(
        tree.apply(batch(vec![serde_json::from_value(wire).unwrap()]))
            .unwrap_err(),
        ApplyError::Op {
            op: 0,
            reason: Reason::SliderMode { id: id(65536) }
        }
    );
}
