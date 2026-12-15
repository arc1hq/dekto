//! The `focus` op (CTL-1): targets are checked when the op runs, requests keep their op
//! order without deduplication, and a target destroyed later takes its requests with it.
use crate::support::{id, wire::batch};
use dekto_core::{ApplyError, Batch, FocusRequest, MAX_OPS, Op, PROTOCOL_VERSION, Reason, Tree};
use serde_json::{Value, json};

const INPUT: u64 = 65_536;
const VIEW: u64 = 65_537;
const RAW: u64 = 65_538;

fn focus(node: u64) -> Value {
    json!({"op":"focus","id":node,"focused":true})
}

fn blur(node: u64) -> Value {
    json!({"op":"focus","id":node,"focused":false})
}

fn request(node: u64, focused: bool) -> FocusRequest {
    FocusRequest {
        id: id(node),
        focused,
    }
}

fn create(node: u64, kind: &Value) -> Value {
    json!({"op":"create","id":node,"kind":kind})
}

/// A root holding a text input and a plain View, and a detached raw text.
fn initial() -> Tree {
    let mut tree = Tree::new();
    tree.add_root(id(0)).unwrap();
    tree.apply(batch(json!([
        create(INPUT, &json!({"text_input":{}})),
        create(VIEW, &json!({"view":{}})),
        create(RAW, &json!({"raw":"old"})),
        {"op":"append","parent":0,"child":INPUT},
        {"op":"append","parent":0,"child":VIEW},
    ])))
    .unwrap();
    tree
}

#[test]
fn requests_keep_op_order_and_repeats_and_are_never_retained() {
    let mut tree = initial();
    let revision = tree.revision();
    let changes = tree
        .apply(batch(json!([
            focus(INPUT),
            focus(VIEW),
            blur(INPUT),
            focus(INPUT),
            focus(INPUT)
        ])))
        .unwrap();
    assert_eq!(tree.revision(), revision + 1);
    assert_eq!(
        changes.focuses,
        [
            request(INPUT, true),
            request(VIEW, true),
            request(INPUT, false),
            request(INPUT, true),
            request(INPUT, true),
        ]
    );
    assert!(changes.live.is_empty());
    assert!(changes.list_scrolls.is_empty());
    assert!(tree.apply(batch(json!([]))).unwrap().focuses.is_empty());
}

#[test]
fn a_request_beside_a_text_change_is_published() {
    let mut tree = initial();
    let changes = tree
        .apply(batch(
            json!([{"op":"text","id":RAW,"text":"new"}, focus(INPUT)]),
        ))
        .unwrap();
    assert_eq!(changes.focuses, [request(INPUT, true)]);
    assert!(changes.live.iter().any(|change| change.text));
}

#[test]
fn every_kind_with_props_is_a_target_whatever_its_state() {
    for kind in [
        json!({"view":{}}),
        json!({"view":{"hidden":true}}),
        json!({"text":{}}),
        json!({"text_input":{"focusable":false}}),
        json!({"slider":{}}),
        json!({"stepper":{"step":1}}),
        json!({"activity_indicator":{}}),
        json!({"image":{"source":{"request":1,"value":{"bundle":"x.png"}}}}),
    ] {
        // Detached and created in the same batch: only existence and the kind count.
        let mut tree = Tree::new();
        let changes = tree
            .apply(batch(json!([create(INPUT, &kind), focus(INPUT)])))
            .unwrap();
        assert_eq!(changes.focuses, [request(INPUT, true)], "{kind}");
    }
}

#[test]
fn an_unknown_target_is_missing_and_a_root_or_raw_text_is_the_wrong_kind() {
    let mut tree = initial();
    for (target, reason) in [
        (99_999, Reason::Missing { id: id(99_999) }),
        (0, Reason::Kind { id: id(0) }),
        (RAW, Reason::Kind { id: id(RAW) }),
    ] {
        for ask in [focus(target), blur(target)] {
            let before = tree.clone();
            assert_eq!(
                tree.apply(batch(json!([focus(INPUT), ask]))),
                Err(ApplyError::Op {
                    op: 1,
                    reason: reason.clone()
                })
            );
            assert_eq!(tree, before);
            // The refused batch's first request does not leak into the next commit.
            assert!(tree.apply(batch(json!([]))).unwrap().focuses.is_empty());
        }
    }
    // The op runs in order, so a target created after it does not exist yet.
    assert_eq!(
        tree.apply(batch(json!([
            focus(65_540),
            create(65_540, &json!({"view":{}}))
        ]))),
        Err(ApplyError::Op {
            op: 0,
            reason: Reason::Missing { id: id(65_540) }
        })
    );
}

#[test]
fn a_target_the_batch_destroys_later_is_dropped_with_its_subtree() {
    let mut tree = initial();
    let changes = tree
        .apply(batch(json!([
            create(65_540, &json!({"view":{}})),
            {"op":"append","parent":VIEW,"child":65_540},
            create(65_541, &json!({"view":{}})),
            focus(65_540),
            focus(INPUT),
            focus(VIEW),
            focus(65_541),
            {"op":"destroy","id":65_541},
            {"op":"remove","parent":0,"child":VIEW},
            {"op":"destroy","id":VIEW},
        ])))
        .unwrap();
    assert_eq!(changes.focuses, [request(INPUT, true)]);
    // After the destroy the identity is gone for good.
    assert_eq!(
        tree.apply(batch(json!([focus(VIEW)]))),
        Err(ApplyError::Op {
            op: 0,
            reason: Reason::Missing { id: id(VIEW) }
        })
    );
}

#[test]
fn a_batch_of_nothing_but_requests_is_bounded_by_the_op_cap_alone() {
    let mut tree = initial();
    let ops = vec![Op::Focus(request(INPUT, true)); MAX_OPS];
    let changes = tree
        .apply(Batch {
            version: PROTOCOL_VERSION,
            ops,
        })
        .unwrap();
    assert_eq!(changes.focuses.len(), MAX_OPS);
}

#[test]
fn the_wire_shape_is_exact() {
    let decode = |value: &Value| serde_json::from_value::<Op>(value.clone());
    for focused in [true, false] {
        let wire = json!({"op":"focus","id":INPUT,"focused":focused});
        let op = decode(&wire).unwrap();
        assert_eq!(op, Op::Focus(request(INPUT, focused)));
        assert_eq!(json!(op), wire);
    }
    for hostile in [
        json!({"op":"focus","id":INPUT}),
        json!({"op":"focus","focused":true}),
        json!({"op":"focus","id":INPUT,"focused":1}),
        json!({"op":"focus","id":INPUT,"focused":null}),
        json!({"op":"focus","id":-1,"focused":true}),
        json!({"op":"focus","id":INPUT,"focused":true,"animated":true}),
    ] {
        assert!(decode(&hostile).is_err(), "{hostile}");
    }
}
