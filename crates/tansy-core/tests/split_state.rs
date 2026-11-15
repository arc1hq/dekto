//! Native split state, command effects and bounded child-count validation.
#![cfg(feature = "serde")]
// Invalid fixtures should fail immediately during test construction.
#![allow(clippy::unwrap_used)]
use serde_json::{Value, json};
use tansy_core::{
    ApplyError, Batch, ChangeSet, NodeId, NonNegative, PROTOCOL_VERSION, PaneState, Reason,
    Resource, Tree,
};

fn id(value: u64) -> NodeId {
    NodeId::new(value).unwrap()
}

fn apply(tree: &mut Tree, ops: Value) -> Result<ChangeSet, ApplyError> {
    let mut object = serde_json::Map::new();
    object.insert("version".into(), json!(PROTOCOL_VERSION));
    object.insert("ops".into(), ops);
    let batch: Batch = serde_json::from_value(Value::Object(object)).unwrap();
    tree.apply(batch)
}

fn state(size: Option<f64>, collapsed: bool) -> PaneState {
    PaneState {
        size: size.map(|size| NonNegative::new(size).unwrap()),
        collapsed,
    }
}

fn tree() -> Tree {
    let mut tree = Tree::new();
    apply(&mut tree, json!([
        {"op":"create","id":65536,"kind":{"view":{"split":{}}}},
        {"op":"create","id":65537,"kind":{"view":{"split_pane":{"default_size":200,"default_collapsed":true}}}},
        {"op":"create","id":65538,"kind":{"view":{}}},
        {"op":"append","parent":65536,"child":65537},
        {"op":"append","parent":65536,"child":65538}
    ])).unwrap();
    tree
}

#[test]
fn defaults_initialize_once_and_native_changes_survive_later_sets() {
    let mut tree = tree();
    assert_eq!(tree.pane_state(id(65537)), Some(&state(Some(200.0), true)));
    assert_eq!(tree.pane_state(id(65538)), None);
    assert!(tree.set_pane_state(id(65537), state(Some(300.0), false)));
    apply(&mut tree, json!([
        {"op":"patch","id":65537,"props":{"split_pane":{"set":{"default_size":5,"default_collapsed":true,"min":10}}}}
    ])).unwrap();
    assert_eq!(tree.pane_state(id(65537)), Some(&state(Some(300.0), false)));
    tree.ensure_pane_state(id(65537)).unwrap();
    assert_eq!(tree.pane_state(id(65537)), Some(&state(Some(300.0), false)));
}

#[test]
fn declaration_set_over_none_and_reset_start_new_state_epochs() {
    let mut tree = tree();
    tree.ensure_pane_state(id(65538)).unwrap();
    assert_eq!(tree.pane_state(id(65538)), Some(&state(None, false)));
    tree.set_pane_state(id(65538), state(Some(123.0), true));
    apply(
        &mut tree,
        json!([
            {"op":"patch","id":65538,"props":{"split_pane":{"set":{"default_size":50}}}},
            {"op":"patch","id":65537,"props":{"split_pane":"reset"}}
        ]),
    )
    .unwrap();
    assert_eq!(tree.pane_state(id(65538)), Some(&state(Some(50.0), false)));
    assert_eq!(tree.pane_state(id(65537)), None);
    apply(
        &mut tree,
        json!([
            {"op":"patch","id":65537,"props":{"split_pane":{"set":{"default_collapsed":true}}}}
        ]),
    )
    .unwrap();
    assert_eq!(tree.pane_state(id(65537)), Some(&state(None, true)));
    // Reset also clears a renderer-created default pane with no declaration.
    tree.ensure_pane_state(id(65539)).unwrap_err();
    tree.ensure_pane_state(id(65537)).unwrap();
    apply(
        &mut tree,
        json!([{"op":"patch","id":65537,"props":{"split_pane":"reset"}}]),
    )
    .unwrap();
    tree.ensure_pane_state(id(65537)).unwrap();
    apply(
        &mut tree,
        json!([{"op":"patch","id":65537,"props":{"split_pane":"reset"}}]),
    )
    .unwrap();
    assert_eq!(tree.pane_state(id(65537)), None);
}

#[test]
fn default_leaf_panes_are_lazy_and_native_updates_do_not_advance_revision() {
    let mut tree = tree();
    apply(
        &mut tree,
        json!([{"op":"create","id":65539,"kind":{"text":{}}}]),
    )
    .unwrap();
    let revision = tree.revision();
    assert_eq!(tree.pane_state(id(65539)), None);
    tree.ensure_pane_state(id(65539)).unwrap();
    assert_eq!(tree.pane_state(id(65539)), Some(&state(None, false)));
    assert!(tree.set_pane_state(id(65539), state(Some(42.0), true)));
    assert!(!tree.set_pane_state(id(65539), state(Some(42.0), true)));
    tree.ensure_pane_state(id(65539)).unwrap();
    assert_eq!(tree.pane_state(id(65539)), Some(&state(Some(42.0), true)));
    assert_eq!(tree.revision(), revision);
    assert!(!tree.set_pane_state(id(70000), state(None, false)));
    assert_eq!(
        tree.ensure_pane_state(id(70000)),
        Err(Reason::Missing { id: id(70000) })
    );
    assert_eq!(tree.pane_state(id(70000)), None);
    tree.add_root(id(1)).unwrap();
    assert_eq!(
        tree.ensure_pane_state(id(1)),
        Err(Reason::Kind { id: id(1) })
    );
    assert_eq!(tree.pane_state(id(1)), None);
}

#[test]
fn commands_apply_immediately_record_pins_and_ignore_user_collapsibility() {
    let mut tree = tree();
    let changes = apply(
        &mut tree,
        json!([
            {"op":"set_split_pane","id":65537,"size":999,"collapsed":false},
            {"op":"patch","id":65538,"props":{"split_pane":{"set":{}}}},
            {"op":"set_split_pane","id":65538,"collapsed":true}
        ]),
    )
    .unwrap();
    assert_eq!(changes.split_requests, [id(65537), id(65538)]);
    assert_eq!(tree.pane_state(id(65537)), Some(&state(Some(999.0), false)));
    assert_eq!(tree.pane_state(id(65538)), Some(&state(None, true)));
    // A size command preserves collapse and is not clamped until layout.
    let changes = apply(
        &mut tree,
        json!([{"op":"set_split_pane","id":65538,"size":10}]),
    )
    .unwrap();
    assert_eq!(changes.split_requests, [id(65538)]);
    assert_eq!(tree.pane_state(id(65538)), Some(&state(Some(10.0), true)));
    assert!(changes.live.is_empty());
    let changes = apply(
        &mut tree,
        json!([{"op":"set_split_pane","id":65538,"size":10}]),
    )
    .unwrap();
    assert_eq!(changes.split_requests, [id(65538)]);
    assert!(
        apply(&mut tree, json!([]))
            .unwrap()
            .split_requests
            .is_empty()
    );
}

#[test]
fn requests_require_declaration_at_op_and_preserve_check_order_after_reset() {
    let mut tree = tree();
    tree.ensure_pane_state(id(65538)).unwrap();
    for (ops, expected) in [
        (
            json!([{"op":"set_split_pane","id":70000,"size":1}]),
            Reason::Missing { id: id(70000) },
        ),
        (
            json!([{"op":"set_split_pane","id":65538,"size":1}]),
            Reason::Kind { id: id(65538) },
        ),
        (
            json!([
                {"op":"set_split_pane","id":65537,"size":1},
                {"op":"patch","id":65537,"props":{"split_pane":"reset"}},
                {"op":"set_split_pane","id":65537,"size":2}
            ]),
            Reason::Kind { id: id(65537) },
        ),
        (
            json!([
                {"op":"set_split_pane","id":65537,"size":1},
                {"op":"patch","id":65537,"props":{"split_pane":"reset"}},
                {"op":"patch","id":65537,"props":{"split_pane":{"set":{}}}},
                {"op":"set_split_pane","id":65537,"size":2}
            ]),
            Reason::SplitRequest { id: id(65537) },
        ),
    ] {
        let before = tree.clone();
        assert!(
            matches!(apply(&mut tree,ops), Err(ApplyError::Op {reason,..}) if reason == expected)
        );
        assert_eq!(tree, before);
    }
}

#[test]
fn failed_batches_restore_native_state_and_discard_requests() {
    let mut tree = tree();
    tree.ensure_pane_state(id(65538)).unwrap();
    tree.set_pane_state(id(65538), state(Some(123.0), true));
    let before = tree.clone();
    for ops in [
        json!([
            {"op":"set_split_pane","id":65537,"size":8},
            {"op":"patch","id":65538,"props":{"split_pane":{"set":{"default_size":4}}}},
            {"op":"patch","id":65537,"props":{"split_pane":"reset"}},
            {"op":"patch","id":65537,"props":{"split_pane":{"set":{"min":10,"max":9}}}}
        ]),
        json!([
            {"op":"set_split_pane","id":65537,"collapsed":false},
            {"op":"destroy","id":65536},
            {"op":"create","id":65539,"kind":{"view":{"split_pane":{}}}},
            {"op":"set_split_pane","id":65539,"size":3},
            {"op":"set_split_pane","id":70000,"size":1}
        ]),
    ] {
        assert!(apply(&mut tree, ops).is_err());
        assert_eq!(tree, before);
    }
    let changes = apply(
        &mut tree,
        json!([{"op":"set_split_pane","id":65537,"size":7}]),
    )
    .unwrap();
    assert_eq!(changes.split_requests, [id(65537)]);
}

#[test]
fn destroy_drops_declared_and_default_states_and_retires_split_channel() {
    let mut tree = tree();
    tree.ensure_pane_state(id(65538)).unwrap();
    let changes = apply(&mut tree, json!([{"op":"destroy","id":65536}])).unwrap();
    assert_eq!(tree.pane_state(id(65537)), None);
    assert_eq!(tree.pane_state(id(65538)), None);
    assert_eq!(changes.retired_channels, [id(65536)]);
    let changes = apply(
        &mut tree,
        json!([
            {"op":"create","id":65539,"kind":{"view":{"split":{}}}},
            {"op":"destroy","id":65539}
        ]),
    )
    .unwrap();
    assert!(changes.retired_channels.is_empty());
}

#[test]
fn concealment_requires_current_split_parent_and_follows_moves() {
    let mut tree = tree();
    assert!(tree.get(id(65537)).unwrap().pane_concealed());
    assert!(!tree.get(id(65538)).unwrap().pane_concealed());
    apply(
        &mut tree,
        json!([{"op":"remove","parent":65536,"child":65537}]),
    )
    .unwrap();
    assert!(!tree.get(id(65537)).unwrap().pane_concealed());
    apply(
        &mut tree,
        json!([{"op":"append","parent":65538,"child":65537}]),
    )
    .unwrap();
    assert!(!tree.get(id(65537)).unwrap().pane_concealed());
    apply(
        &mut tree,
        json!([{"op":"patch","id":65538,"props":{"split":{"set":{}}}}]),
    )
    .unwrap();
    assert!(tree.get(id(65537)).unwrap().pane_concealed());
    apply(
        &mut tree,
        json!([{"op":"patch","id":65538,"props":{"split":"reset"}}]),
    )
    .unwrap();
    assert!(!tree.get(id(65537)).unwrap().pane_concealed());
    assert_eq!(tree.pane_state(id(65537)), Some(&state(Some(200.0), true)));
}

fn children_ops(count: u64, split: bool) -> Vec<Value> {
    let mut ops = vec![
        json!({"op":"create","id":65536,"kind":{"view":if split {json!({"split":{}})} else {json!({})}}}),
    ];
    for child in 65537..65537 + count {
        ops.push(json!({"op":"create","id":child,"kind":{"view":{"hidden":true}}}));
        ops.push(json!({"op":"append","parent":65536,"child":child}));
    }
    ops
}

fn split_limit(error: &ApplyError) {
    assert!(
        matches!(
            error,
            ApplyError::Batch {
                reason: Reason::Limit {
                    resource: Resource::SplitPanes,
                    limit: 256,
                    value: 257
                }
            }
        ),
        "{error:?}"
    );
}

#[test]
fn split_child_limit_counts_hidden_children_and_rolls_back_at_257() {
    let mut tree = Tree::new();
    apply(&mut tree, children_ops(256, true).into()).unwrap();
    let before = tree.clone();
    split_limit(
        &apply(
            &mut tree,
            json!([
                {"op":"patch","id":65537,"props":{"split_pane":{"set":{}}}},
                {"op":"set_split_pane","id":65537,"size":123},
                {"op":"create","id":70000,"kind":{"view":{}}},
                {"op":"append","parent":65536,"child":70000}
            ]),
        )
        .unwrap_err(),
    );
    assert_eq!(tree, before);
    // Batch-end validation permits a temporary 257th child.
    apply(
        &mut tree,
        json!([
            {"op":"create","id":70000,"kind":{"view":{}}},
            {"op":"append","parent":65536,"child":70000},
            {"op":"remove","parent":65536,"child":65537}
        ]),
    )
    .unwrap();
}

#[test]
fn setting_split_checks_existing_children_and_final_reset_or_destroy_skips_limit() {
    let mut tree = Tree::new();
    apply(&mut tree, children_ops(300, false).into()).unwrap();
    let before = tree.clone();
    split_limit(
        &apply(
            &mut tree,
            json!([{"op":"patch","id":65536,"props":{"split":{"set":{}}}}]),
        )
        .unwrap_err(),
    );
    assert_eq!(tree, before);
    apply(
        &mut tree,
        json!([
            {"op":"patch","id":65536,"props":{"split":{"set":{}}}},
            {"op":"patch","id":65536,"props":{"split":"reset"}}
        ]),
    )
    .unwrap();
    apply(
        &mut tree,
        json!([
            {"op":"patch","id":65536,"props":{"split":{"set":{}}}},
            {"op":"destroy","id":65536}
        ]),
    )
    .unwrap();
}

#[test]
fn resetting_split_before_destroy_still_retires_its_pending_channel() {
    let mut tree = tree();
    let changes = apply(
        &mut tree,
        json!([
            {"op":"patch","id":65536,"props":{"split":"reset"}},
            {"op":"destroy","id":65536}
        ]),
    )
    .unwrap();
    assert_eq!(changes.retired_channels, [id(65536)]);
}

#[test]
fn split_reset_retires_once_even_when_redeclared_in_the_same_batch() {
    for redeclare in [false, true] {
        let mut tree = tree();
        let mut ops = vec![json!({"op":"patch","id":65536,"props":{"split":"reset"}})];
        if redeclare {
            ops.push(json!({"op":"patch","id":65536,"props":{"split":{"set":{}}}}));
        }
        let changes = apply(&mut tree, Value::Array(ops)).unwrap();
        assert_eq!(changes.retired_channels, [id(65536)]);
        let changes = apply(
            &mut tree,
            json!([
                {"op":"patch","id":65536,"props":{"split":"reset"}}
            ]),
        )
        .unwrap();
        if redeclare {
            assert_eq!(changes.retired_channels, [id(65536)]);
        } else {
            assert!(changes.retired_channels.is_empty());
        }
    }
}

#[test]
fn rolled_back_split_reset_does_not_retire_the_channel() {
    let mut tree = tree();
    assert!(
        apply(
            &mut tree,
            json!([
                {"op":"patch","id":65536,"props":{"split":"reset"}},
                {"op":"destroy","id":99999}
            ])
        )
        .is_err()
    );
    assert!(
        apply(&mut tree, json!([]))
            .unwrap()
            .retired_channels
            .is_empty()
    );
    assert_eq!(
        apply(
            &mut tree,
            json!([
                {"op":"patch","id":65536,"props":{"split":"reset"}}
            ])
        )
        .unwrap()
        .retired_channels,
        [id(65536)]
    );
}
