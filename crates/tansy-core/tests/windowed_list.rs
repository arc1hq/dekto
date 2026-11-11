//! Windowed declarations validate atomically without allocating logical rows.
#![cfg(feature = "serde")]
// Test assertions and fixture construction intentionally fail at invalid values.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]
use serde_json::{Value, json};
use tansy_core::{ApplyError, Batch, NodeId, PROTOCOL_VERSION, Reason, Tree};

fn id(value: u64) -> NodeId {
    NodeId::new(value).unwrap()
}

fn batch(ops: Value) -> Batch {
    let mut object = serde_json::Map::new();
    object.insert("version".into(), json!(PROTOCOL_VERSION));
    object.insert("ops".into(), ops);
    serde_json::from_value(Value::Object(object)).unwrap()
}

fn create(node: u64, windowed: bool) -> Value {
    let mut list = json!({"axis":"vertical","item_extent":40});
    if windowed {
        list["windowed"] = json!(true);
    }
    json!({"op":"create","id":node,"kind":{"view":{"list":list}}})
}

fn rows(node: u64, revision: u64, count: u32, mounted: Value, splices: Value) -> Value {
    let mut op =
        json!({"op":"list_rows","id":node,"revision":revision,"count":count,"mounted":mounted});
    op["mounted"] = mounted;
    if !splices.is_null() {
        op["splices"] = splices;
    }
    op
}

fn initial() -> Tree {
    let mut tree = Tree::new();
    tree.apply(batch(json!([create(65536, true)]))).unwrap();
    tree
}

#[test]
fn mount_revision_splices_and_native_placeholders() {
    let mut tree = initial();
    let changes = tree
        .apply(batch(json!([rows(
            65536,
            1,
            tansy_core::MAX_LIST_COUNT,
            json!([]),
            json!([{"at":0,"remove":0,"insert":tansy_core::MAX_LIST_COUNT}])
        )])))
        .unwrap();
    let state = tree.list_rows(id(65536)).unwrap();
    assert_eq!(state.count(), tansy_core::MAX_LIST_COUNT);
    assert_eq!(state.revision(), 1);
    assert!(state.mounted().is_empty());
    assert_eq!(tree.nodes().count(), 1);
    assert_eq!(changes.list_splices.len(), 1);
    assert!(changes.live.iter().any(|change| change.list_rows));
    let changes = tree
        .apply(batch(json!([rows(
            65536,
            1,
            tansy_core::MAX_LIST_COUNT,
            json!([]),
            Value::Null
        )])))
        .unwrap();
    assert!(changes.list_splices.is_empty());
    assert!(changes.live.is_empty());
}

#[test]
fn apply_errors_follow_target_kind_revision_splice_run_order() {
    let mut tree = initial();
    let invalid = [
        (
            rows(65537, 3, 0, json!([]), Value::Null),
            Reason::Missing { id: id(65537) },
        ),
        (
            rows(65536, 1, 0, json!([]), Value::Null),
            Reason::ListRows { id: id(65536) },
        ),
        (
            rows(65536, 0, 1, json!([]), Value::Null),
            Reason::ListRows { id: id(65536) },
        ),
        (
            rows(
                65536,
                1,
                0,
                json!([]),
                json!([{"at":1,"remove":0,"insert":1}]),
            ),
            Reason::ListRows { id: id(65536) },
        ),
        (
            rows(
                65536,
                1,
                0,
                json!([]),
                json!([{"at":0,"remove":1,"insert":1}]),
            ),
            Reason::ListRows { id: id(65536) },
        ),
        (
            rows(65536, 0, 0, json!([{"start":0,"count":1}]), Value::Null),
            Reason::ListRows { id: id(65536) },
        ),
    ];
    for (op, reason) in invalid {
        let before = tree.clone();
        assert_eq!(
            tree.apply(batch(json!([op]))),
            Err(ApplyError::Op { op: 0, reason })
        );
        assert_eq!(tree, before);
    }
    for kind in [
        json!({"view":{}}),
        json!({"text":{}}),
        json!({"view":{"list":{"axis":"vertical","item_extent":40}}}),
    ] {
        let mut tree = Tree::new();
        let result = tree.apply(batch(
            json!([{"op":"create","id":65536,"kind":kind},rows(65536,9,1,json!([]),Value::Null)]),
        ));
        assert_eq!(
            result,
            Err(ApplyError::Op {
                op: 1,
                reason: Reason::Kind { id: id(65536) }
            })
        );
        assert_eq!(tree, Tree::new());
    }
}

#[test]
fn duplicate_and_later_failure_restore_rows_and_revision() {
    let mut tree = initial();
    let op = rows(
        65536,
        1,
        1,
        json!([]),
        json!([{"at":0,"remove":0,"insert":1}]),
    );
    let before = tree.clone();
    assert_eq!(
        tree.apply(batch(json!([op, op]))),
        Err(ApplyError::Op {
            op: 1,
            reason: Reason::ListRows { id: id(65536) }
        })
    );
    assert_eq!(tree, before);
    assert!(
        tree.apply(batch(json!([op,{"op":"destroy","id":65537}])))
            .is_err()
    );
    assert_eq!(tree, before);
}

#[test]
fn binding_checked_after_all_ops_and_rollback_preserves_child_counts() {
    let mut tree = initial();
    let before = tree.clone();
    let mount = json!([{"op":"create","id":65537,"kind":{"view":{}}},{"op":"append","parent":65536,"child":65537}]);
    assert_eq!(
        tree.apply(batch(mount.clone())),
        Err(ApplyError::Batch {
            reason: Reason::ListRows { id: id(65536) }
        })
    );
    assert_eq!(tree, before);
    let mut ops = mount.as_array().unwrap().clone();
    ops.push(rows(
        65536,
        1,
        5,
        json!([{"start":3,"count":1}]),
        json!([{"at":0,"remove":0,"insert":5}]),
    ));
    tree.apply(batch(json!(ops))).unwrap();
    assert_eq!(tree.get(id(65536)).unwrap().children().count(), 1);
    let before = tree.clone();
    assert_eq!(
        tree.apply(batch(json!([{"op":"remove","parent":65536,"child":65537}]))),
        Err(ApplyError::Batch {
            reason: Reason::ListRows { id: id(65536) }
        })
    );
    assert_eq!(tree, before);
    tree.apply(batch(
        json!([{"op":"remove","parent":65536,"child":65537},rows(65536,1,5,json!([]),Value::Null)]),
    ))
    .unwrap();
}

#[test]
fn mode_changes_reset_and_rollback_restores_mode_and_state() {
    let mut tree = initial();
    tree.apply(batch(json!([rows(
        65536,
        1,
        10,
        json!([]),
        json!([{"at":0,"remove":0,"insert":10}])
    )])))
    .unwrap();
    let disable = json!({"op":"patch","id":65536,"props":{"list":{"set":{"axis":"vertical","item_extent":40}}}});
    let enable = json!({"op":"patch","id":65536,"props":{"list":{"set":{"axis":"vertical","item_extent":40,"windowed":true}}}});
    let before = tree.clone();
    assert!(
        tree.apply(batch(json!([disable,{"op":"destroy","id":65537}])))
            .is_err()
    );
    assert_eq!(tree, before);
    tree.apply(batch(json!([disable]))).unwrap();
    assert!(tree.list_rows(id(65536)).is_none());
    tree.apply(batch(json!([enable]))).unwrap();
    let state = tree.list_rows(id(65536)).unwrap();
    assert_eq!(state.count(), 0);
    assert_eq!(state.revision(), 0);
    assert!(state.mounted().is_empty());
}

#[test]
fn splice_order_running_count_and_runs_reject_invalid_declarations() {
    let mut tree = initial();
    tree.apply(batch(json!([rows(
        65536,
        1,
        10,
        json!([]),
        json!([{"at":0,"remove":0,"insert":10}])
    )])))
    .unwrap();
    for splices in [
        json!([{"at":5,"remove":0,"insert":2},{"at":6,"remove":1,"insert":0}]),
        json!([{"at":8,"remove":0,"insert":1},{"at":2,"remove":1,"insert":0}]),
        json!([{"at":0,"remove":0,"insert":1}]),
    ] {
        let before = tree.clone();
        assert_eq!(
            tree.apply(batch(json!([rows(65536, 2, 10, json!([]), splices)]))),
            Err(ApplyError::Op {
                op: 0,
                reason: Reason::ListRows { id: id(65536) }
            })
        );
        assert_eq!(tree, before);
    }
    for mounted in [
        json!([{"start":5,"count":2},{"start":6,"count":1}]),
        json!([{"start":5,"count":1},{"start":2,"count":1}]),
        json!([{"start":9,"count":2}]),
        json!([{"start":u32::MAX,"count":u32::MAX}]),
    ] {
        let before = tree.clone();
        assert_eq!(
            tree.apply(batch(json!([rows(65536, 1, 10, mounted, Value::Null)]))),
            Err(ApplyError::Op {
                op: 0,
                reason: Reason::ListRows { id: id(65536) }
            })
        );
        assert_eq!(tree, before);
    }
}

#[test]
fn change_set_preserves_op_order_and_destroy_cleans_state() {
    let mut tree = initial();
    let changes = tree
        .apply(batch(json!([
            create(65537, true),
            rows(
                65537,
                1,
                1,
                json!([]),
                json!([{"at":0,"remove":0,"insert":1}])
            ),
            rows(
                65536,
                1,
                1,
                json!([]),
                json!([{"at":0,"remove":0,"insert":1}])
            )
        ])))
        .unwrap();
    assert_eq!(
        changes
            .list_splices
            .iter()
            .map(|(node, _)| *node)
            .collect::<Vec<_>>(),
        vec![id(65537), id(65536)]
    );
    tree.apply(batch(json!([{"op":"destroy","id":65536}])))
        .unwrap();
    assert!(tree.list_rows(id(65536)).is_none());
}

#[test]
fn ascending_splices_use_running_final_coordinates_and_can_replace_at_same_count() {
    let mut tree = initial();
    tree.apply(batch(json!([rows(
        65536,
        1,
        10,
        json!([]),
        json!([{"at":0,"remove":0,"insert":10}])
    )])))
    .unwrap();
    let splices = json!([{"at":2,"remove":2,"insert":3},{"at":7,"remove":1,"insert":0}]);
    let changes = tree
        .apply(batch(json!([rows(65536, 2, 10, json!([]), splices)])))
        .unwrap();
    assert_eq!(changes.list_splices[0].1.len(), 2);
    assert_eq!(tree.list_rows(id(65536)).unwrap().revision(), 2);
    let before = tree.clone();
    assert!(
        tree.apply(batch(json!([rows(65536, 3, 10, json!([]), Value::Null)])))
            .is_err()
    );
    assert_eq!(tree, before);
    let splices = (0..tansy_core::MAX_LIST_SPLICES)
        .map(|_| json!({"at":0,"remove":1,"insert":0}))
        .collect::<Vec<_>>();
    // Each removal consumes the running count; validation stops before it underflows.
    assert!(
        tree.apply(batch(json!([rows(65536, 3, 0, json!([]), json!(splices))])))
            .is_err()
    );
    assert_eq!(tree, before);
}

#[test]
fn bounded_final_count_allows_larger_intermediate_running_counts() {
    let mut tree = initial();
    let count = tansy_core::MAX_LIST_COUNT;
    tree.apply(batch(json!([rows(
        65536,
        1,
        count,
        json!([]),
        json!([{"at":0,"remove":0,"insert":count}])
    )])))
    .unwrap();
    tree.apply(batch(json!([rows(
        65536,
        2,
        count,
        json!([]),
        json!([{"at":0,"remove":0,"insert":1},{"at":1,"remove":1,"insert":0}])
    )])))
    .unwrap();
    assert_eq!(tree.list_rows(id(65536)).unwrap().count(), count);
}

#[test]
fn native_range_constructor_and_delivery_guarantees() {
    use tansy_core::{
        Channel, Delivery, EventKind, ListRange, MAX_ID, MAX_LIST_COUNT, MAX_REQUEST_ROWS, Priority,
    };
    let range = ListRange::new(
        MAX_ID,
        MAX_LIST_COUNT - MAX_REQUEST_ROWS,
        MAX_LIST_COUNT,
        Some(0),
    )
    .unwrap();
    let kind = EventKind::ListRange(range);
    assert_eq!(kind.priority(), Priority::Continuous);
    assert_eq!(kind.delivery(), Delivery::Latest(Channel::Range));
    assert_eq!(kind.payload_bytes(), 0);
    for (revision, start, end, focus) in [
        (MAX_ID + 1, 0, 0, None),
        (0, 1, 0, None),
        (0, 0, MAX_REQUEST_ROWS + 1, None),
        (0, MAX_LIST_COUNT, MAX_LIST_COUNT + 1, None),
        (0, 0, 0, Some(MAX_LIST_COUNT)),
    ] {
        assert!(ListRange::new(revision, start, end, focus).is_err());
    }
}

#[test]
fn range_retirement_survives_mode_changes_and_rolls_back_with_destroy() {
    let mut tree = initial();
    let snapshot = tree.clone();
    assert!(
        tree.apply(batch(json!([
            {"op":"destroy","id":65536},
            {"op":"destroy","id":65537}
        ])))
        .is_err()
    );
    assert_eq!(tree, snapshot);
    let changes = tree
        .apply(batch(json!([
            {"op":"patch","id":65536,"props":{"list":{"set":{"axis":"vertical","item_extent":40}}}},
            {"op":"destroy","id":65536}
        ])))
        .unwrap();
    assert_eq!(changes.retired_channels, [id(65536)]);
}

#[test]
fn windowed_views_own_only_one_latest_channel_even_after_multiple_mode_patches() {
    let mut tree = initial();
    let changes = tree.apply(batch(json!([
        {"op":"patch","id":65536,"props":{"list":{"set":{"axis":"vertical","item_extent":40}}}},
        {"op":"patch","id":65536,"props":{"list":{"set":{"axis":"vertical","item_extent":40,"windowed":true}}}},
        {"op":"destroy","id":65536}
    ]))).unwrap();
    assert_eq!(changes.retired_channels, [id(65536)]);
    let mut tree = Tree::new();
    let changes = tree
        .apply(batch(json!([
            create(65536, true), {"op":"destroy","id":65536}
        ])))
        .unwrap();
    assert!(changes.retired_channels.is_empty());
}
