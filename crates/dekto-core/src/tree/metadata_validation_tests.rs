// These tests decode the serde wire format. The feature gate is an inner attribute so the
// `mod` line stays a bare `#[cfg(test)]`, which is what clippy treats as test code.
#![cfg(feature = "serde")]

use super::*;
use serde_json::json;

fn decode(ops: Vec<serde_json::Value>) -> Batch {
    serde_json::from_value(json!({"version":PROTOCOL_VERSION,"ops":serde_json::Value::Array(ops)}))
        .unwrap()
}

#[test]
fn non_list_mount_does_not_access_child_count_map() {
    let mut tree = Tree::new();
    tree.add_root(NodeId::new(0).unwrap()).unwrap();
    let mut ops = Vec::new();
    for id in 65_536..85_536 {
        ops.push(json!({"op":"create","id":id,"kind":{"view":{}}}));
        ops.push(json!({"op":"append","parent":if id == 65_536 {0} else {65_536},"child":id}));
    }
    CHILD_COUNT_MAP_OPERATIONS.with(|count| count.set(0));
    tree.apply(decode(ops)).unwrap();
    CHILD_COUNT_MAP_OPERATIONS.with(|count| assert_eq!(count.get(), 0));
    assert!(tree.child_counts.0.is_empty());
}

#[test]
fn list_membership_counts_are_removed_and_restored_by_rollback() {
    let mut tree = Tree::new();
    let list = json!({"axis":"vertical","item_extent":20});
    let setup = vec![
        json!({"op":"create","id":65536,"kind":{"view":{"list":list}}}),
        json!({"op":"create","id":65537,"kind":{"view":{}}}),
        json!({"op":"append","parent":65536,"child":65537}),
    ];
    let empty = tree.clone();
    let mut rejected = setup.clone();
    rejected.push(json!({"op":"destroy","id":99999}));
    assert!(tree.apply(decode(rejected)).is_err());
    assert_eq!(tree, empty);
    assert!(tree.child_counts.0.is_empty());
    tree.apply(decode(setup)).unwrap();
    let mounted = tree.clone();
    let reset = json!({"op":"patch","id":65536,"props":{"list":"reset"}});
    assert!(
        tree.apply(decode(vec![
            reset.clone(),
            json!({"op":"remove","parent":65536,"child":65537}),
            json!({"op":"destroy","id":99999}),
        ]))
        .is_err()
    );
    assert_eq!(tree, mounted);
    tree.apply(decode(vec![reset])).unwrap();
    assert!(tree.child_counts.0.is_empty());
    let ordinary = tree.clone();
    assert!(
        tree.apply(decode(vec![
            json!({"op":"patch","id":65536,"props":{"list":{"set":list}}}),
            json!({"op":"remove","parent":65536,"child":65537}),
            json!({"op":"destroy","id":99999}),
        ]))
        .is_err()
    );
    assert_eq!(tree, ordinary);
    assert!(tree.child_counts.0.is_empty());
}

#[test]
fn unrelated_commits_do_not_visit_metadata_and_repeated_edits_validate_once() {
    let mut tree = Tree::new();
    let batch = |ops| {
        serde_json::from_value::<Batch>(json!({"version":PROTOCOL_VERSION,"ops":ops})).unwrap()
    };
    tree.apply(batch(json!([
        {"op":"create","id":65536,"kind":{"view":{"list":{"axis":"vertical","item_extent":20,"row_metadata":[{"index":0,"kind":"header"}]}}}},
        {"op":"create","id":65537,"kind":{"view":{}}},
        {"op":"append","parent":65536,"child":65537},
        {"op":"create","id":65538,"kind":{"raw":"old"}}
    ]))).unwrap();
    METADATA_VALIDATIONS.with(|count| count.set(0));
    tree.apply(batch(json!([{"op":"text","id":65538,"text":"new"}])))
        .unwrap();
    METADATA_VALIDATIONS.with(|count| assert_eq!(count.get(), 0));
    tree.apply(batch(json!([
        {"op":"remove","parent":65536,"child":65537},
        {"op":"append","parent":65536,"child":65537},
        {"op":"remove","parent":65536,"child":65537},
        {"op":"append","parent":65536,"child":65537}
    ])))
    .unwrap();
    METADATA_VALIDATIONS.with(|count| assert_eq!(count.get(), 1));
}
