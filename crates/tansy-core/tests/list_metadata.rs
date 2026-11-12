//! Final-coordinate validation and retained sparse-table budgets.
#![cfg(feature = "serde")]
// Fixture construction and assertions deliberately fail at the invalid test value.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use serde_json::{Value, json};
use tansy_core::{ApplyError, Batch, NodeId, PROTOCOL_VERSION, Reason, Resource, Tree};

fn batch(ops: Vec<Value>) -> Batch {
    serde_json::from_value(json!({"version":PROTOCOL_VERSION,"ops":Value::Array(ops)})).unwrap()
}

fn config(windowed: bool, indices: &[u32]) -> Value {
    let mut config = json!({"axis":"vertical","item_extent":20,"row_metadata":indices.iter().map(|index| json!({"index":index,"kind":"header"})).collect::<Vec<_>>()});
    if windowed {
        config["windowed"] = json!(true);
    }
    config
}

fn create(id: u64, config: &Value) -> Value {
    json!({"op":"create","id":id,"kind":{"view":{"list":config}}})
}

fn patch(id: u64, config: &Value) -> Value {
    json!({"op":"patch","id":id,"props":{"list":{"set":config}}})
}

fn rows(id: u64, revision: u64, count: u32, splices: &Value) -> Value {
    json!({"op":"list_rows","id":id,"revision":revision,"count":count,"mounted":[],"splices":splices})
}

fn metadata_error(tree: &mut Tree, ops: Vec<Value>, id: u64) {
    let before = tree.clone();
    assert_eq!(
        tree.apply(batch(ops)).unwrap_err(),
        ApplyError::Batch {
            reason: Reason::ListMetadata {
                id: NodeId::new(id).unwrap()
            }
        }
    );
    assert_eq!(*tree, before);
}

#[test]
fn final_counts_accept_both_orders_and_reject_shrink_without_patch() {
    for windowed in [false, true] {
        for patch_first in [false, true] {
            let mut tree = Tree::new();
            tree.apply(batch(vec![create(65_536, &config(windowed, &[]))]))
                .unwrap();
            let change = patch(65_536, &config(windowed, &[1]));
            let mut edits = if windowed {
                vec![rows(65_536, 1, 2, &json!([{"at":0,"remove":0,"insert":2}]))]
            } else {
                vec![
                    json!({"op":"create","id":65_537,"kind":{"view":{}}}),
                    json!({"op":"create","id":65_538,"kind":{"view":{}}}),
                    json!({"op":"append","parent":65_536,"child":65_537}),
                    json!({"op":"append","parent":65_536,"child":65_538}),
                ]
            };
            if patch_first {
                edits.insert(0, change);
            } else {
                edits.push(change);
            }
            tree.apply(batch(edits)).unwrap();
            assert_eq!(tree.list_metadata_entries(), 1);
            let shrink = if windowed {
                rows(65_536, 2, 1, &json!([{"at":1,"remove":1,"insert":0}]))
            } else {
                json!({"op":"remove","parent":65_536,"child":65_538})
            };
            metadata_error(&mut tree, vec![shrink.clone()], 65_536);
            let change = patch(65_536, &config(windowed, &[0]));
            let edits = if patch_first {
                vec![change, shrink]
            } else {
                vec![shrink, change]
            };
            tree.apply(batch(edits)).unwrap();
        }
    }
}

#[test]
fn smallest_surviving_id_and_mode_exit_use_final_count() {
    let mut tree = Tree::new();
    metadata_error(
        &mut tree,
        vec![
            create(65_536, &config(false, &[0])),
            create(65_537, &config(true, &[0])),
        ],
        65_536,
    );
    tree.apply(batch(vec![
        create(65_536, &config(true, &[4])),
        rows(65_536, 1, 5, &json!([{"at":0,"remove":0,"insert":5}])),
    ]))
    .unwrap();
    metadata_error(&mut tree, vec![patch(65_536, &config(false, &[4]))], 65_536);
    tree.apply(batch(vec![patch(65_536, &config(false, &[]))]))
        .unwrap();
    assert_eq!(tree.list_metadata_entries(), 0);
}

#[test]
fn later_failure_restores_metadata_rows_counts_and_budget() {
    let mut tree = Tree::new();
    tree.apply(batch(vec![
        create(65_536, &config(true, &[0])),
        rows(65_536, 1, 1, &json!([{"at":0,"remove":0,"insert":1}])),
    ]))
    .unwrap();
    let before = tree.clone();
    assert!(
        tree.apply(batch(vec![
            patch(65_536, &config(true, &[0, 1])),
            rows(65_536, 2, 2, &json!([{"at":1,"remove":0,"insert":1}])),
            json!({"op":"destroy","id":99_999})
        ]))
        .is_err()
    );
    assert_eq!(tree, before);
    assert_eq!(tree.list_metadata_entries(), 1);
    // A later final validation must observe the restored logical count.
    metadata_error(&mut tree, vec![patch(65_536, &config(true, &[1]))], 65_536);
}

fn large_list(id: u64) -> Vec<Value> {
    let indices: Vec<_> = (0..65_536).collect();
    vec![
        create(id, &config(true, &indices)),
        rows(id, 1, 65_536, &json!([{"at":0,"remove":0,"insert":65_536}])),
    ]
}

#[test]
fn retained_budget_replacement_reset_destroy_subtree_and_rollback() {
    let mut tree = Tree::new();
    tree.apply(batch(
        (0..4)
            .flat_map(|offset| large_list(65_536 + offset))
            .collect(),
    ))
    .unwrap();
    assert_eq!(tree.list_metadata_entries(), 262_144);
    let before = tree.clone();
    assert_eq!(
        tree.apply(batch(vec![create(65_540, &config(false, &[0]))]))
            .unwrap_err(),
        ApplyError::Op {
            op: 0,
            reason: Reason::Limit {
                resource: Resource::TotalListMetadataEntries,
                limit: 262_144,
                value: 262_145
            }
        }
    );
    assert_eq!(tree, before);
    // Destroy releases before a later create, and rollback restores reused slots too.
    let mut ops = vec![json!({"op":"destroy","id":65_536})];
    ops.extend(large_list(65_540));
    ops.push(json!({"op":"destroy","id":99_999}));
    assert!(tree.apply(batch(ops.clone())).is_err());
    assert_eq!(tree, before);
    ops.pop();
    tree.apply(batch(ops)).unwrap();
    assert_eq!(tree.list_metadata_entries(), 262_144);
    // Destroying a parent releases every nested list's table too.
    tree.apply(batch(vec![
        json!({"op":"append","parent":65_537,"child":65_538}),
        json!({"op":"destroy","id":65_537}),
    ]))
    .unwrap();
    assert_eq!(tree.list_metadata_entries(), 131_072);
    tree.apply(batch(large_list(65_541))).unwrap();
    assert_eq!(tree.list_metadata_entries(), 196_608);
    tree.apply(batch(vec![patch(65_539, &config(true, &[0]))]))
        .unwrap();
    assert_eq!(tree.list_metadata_entries(), 131_073);
    tree.apply(batch(vec![
        patch(65_539, &config(true, &[])),
        json!({"op":"patch","id":65_540,"props":{"list":"reset"}}),
    ]))
    .unwrap();
    assert_eq!(tree.list_metadata_entries(), 65_536);
}

#[test]
fn child_move_validates_both_parents_and_destroyed_lists_are_skipped() {
    let mut tree = Tree::new();
    tree.apply(batch(vec![
        create(65_536, &config(false, &[0])),
        create(65_537, &config(false, &[])),
        json!({"op":"create","id":65_538,"kind":{"view":{}}}),
        json!({"op":"append","parent":65_536,"child":65_538}),
    ]))
    .unwrap();
    let movement = vec![
        json!({"op":"remove","parent":65_536,"child":65_538}),
        json!({"op":"append","parent":65_537,"child":65_538}),
    ];
    metadata_error(&mut tree, movement.clone(), 65_536);
    let mut edits = movement;
    edits.push(json!({"op":"destroy","id":65_536}));
    tree.apply(batch(edits)).unwrap();
    assert_eq!(tree.list_metadata_entries(), 0);
}

#[test]
fn leaving_windowed_mode_accepts_final_mounted_coordinates_in_both_orders() {
    for patch_first in [false, true] {
        let mut tree = Tree::new();
        tree.apply(batch(vec![
            create(65_536, &config(true, &[4])),
            rows(65_536, 1, 5, &json!([{"at":0,"remove":0,"insert":5}])),
            json!({"op":"create","id":65537,"kind":{"view":{}}}),
            json!({"op":"create","id":65538,"kind":{"view":{}}}),
        ]))
        .unwrap();
        let change = patch(65_536, &config(false, &[1]));
        let mut edits = vec![
            json!({"op":"append","parent":65536,"child":65537}),
            json!({"op":"append","parent":65536,"child":65538}),
        ];
        if patch_first {
            edits.insert(0, change);
        } else {
            edits.push(change);
        }
        tree.apply(batch(edits)).unwrap();
        assert_eq!(tree.list_metadata_entries(), 1);
        assert!(tree.list_rows(NodeId::new(65_536).unwrap()).is_none());
    }
}

#[test]
fn declaring_list_on_existing_children_seeds_final_count() {
    let mut tree = Tree::new();
    let mut setup = vec![json!({"op":"create","id":65536,"kind":{"view":{}}})];
    for child in 65_537..66_537 {
        setup.push(json!({"op":"create","id":child,"kind":{"view":{}}}));
        setup.push(json!({"op":"append","parent":65536,"child":child}));
    }
    tree.apply(batch(setup)).unwrap();
    let ordinary = tree.clone();
    metadata_error(
        &mut tree,
        vec![patch(65_536, &config(false, &[1000]))],
        65_536,
    );
    assert_eq!(tree, ordinary);
    tree.apply(batch(vec![patch(65_536, &config(false, &[999]))]))
        .unwrap();
    metadata_error(
        &mut tree,
        vec![json!({"op":"remove","parent":65536,"child":66536})],
        65_536,
    );
    tree.apply(batch(vec![
        json!({"op":"patch","id":65536,"props":{"list":"reset"}}),
    ]))
    .unwrap();
    assert_eq!(tree.list_metadata_entries(), 0);
    tree.apply(batch(vec![
        json!({"op":"remove","parent":65536,"child":66536}),
    ]))
    .unwrap();
    metadata_error(
        &mut tree,
        vec![patch(65_536, &config(false, &[999]))],
        65_536,
    );
    tree.apply(batch(vec![patch(65_536, &config(false, &[998]))]))
        .unwrap();
}
