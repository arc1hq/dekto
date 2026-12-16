//! Windowed declarations validate atomically without allocating logical rows.
use crate::support::{id, wire::batch};
use dekto_core::{ApplyError, Reason, Tree};
use serde_json::{Value, json};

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
            dekto_core::MAX_LIST_COUNT,
            json!([]),
            json!([{"at":0,"remove":0,"insert":dekto_core::MAX_LIST_COUNT}])
        )])))
        .unwrap();
    let state = tree.list_rows(id(65536)).unwrap();
    assert_eq!(state.count(), dekto_core::MAX_LIST_COUNT);
    assert_eq!(state.revision(), 1);
    assert!(state.mounted().is_empty());
    assert_eq!(tree.nodes().count(), 1);
    assert_eq!(changes.list_splices.len(), 1);
    assert!(changes.live.iter().any(|change| change.list_rows));
    let changes = tree
        .apply(batch(json!([rows(
            65536,
            1,
            dekto_core::MAX_LIST_COUNT,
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
    let splices = (0..dekto_core::MAX_LIST_SPLICES)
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
    let count = dekto_core::MAX_LIST_COUNT;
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
    use dekto_core::{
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

fn mode_patch(windowed: bool) -> Value {
    let mut config = json!({"axis":"vertical","item_extent":40});
    if windowed {
        config["windowed"] = json!(true);
    }
    json!({"op":"patch","id":65536,"props":{"list":{"set":config}}})
}

#[test]
fn in_batch_resets_invalidate_equal_props_and_discard_only_earlier_splices() {
    for declaration_before_reset in [false, true] {
        let mut tree = initial();
        tree.apply(batch(json!([rows(
            65536,
            1,
            1000,
            json!([]),
            json!([{"at":0,"remove":0,"insert":1000}])
        )])))
        .unwrap();
        let declaration = if declaration_before_reset {
            rows(
                65536,
                2,
                1005,
                json!([]),
                json!([{"at":0,"remove":0,"insert":5}]),
            )
        } else {
            rows(
                65536,
                1,
                7,
                json!([]),
                json!([{"at":0,"remove":0,"insert":7}]),
            )
        };
        let ops = if declaration_before_reset {
            json!([declaration, mode_patch(false), mode_patch(true)])
        } else {
            json!([mode_patch(false), mode_patch(true), declaration])
        };
        let changes = tree.apply(batch(ops)).unwrap();
        let change = changes
            .live
            .iter()
            .find(|change| change.id == id(65536))
            .unwrap();
        assert!(change.list);
        assert!(change.list_rows);
        assert_eq!(changes.retired_channels, [id(65536)]);
        assert_eq!(changes.list_resets, [id(65536)]);
        if declaration_before_reset {
            assert!(changes.list_splices.is_empty());
            assert_eq!(tree.list_rows(id(65536)).unwrap().count(), 0);
        } else {
            assert_eq!(changes.list_splices.len(), 1);
            assert_eq!(changes.list_splices[0].1[0].insert, 7);
            assert_eq!(tree.list_rows(id(65536)).unwrap().count(), 7);
        }
    }
}

#[test]
fn leaving_windowed_mode_retires_the_surviving_identity_once() {
    let mut tree = initial();
    let before = tree.clone();
    assert!(
        tree.apply(batch(
            json!([mode_patch(false), {"op":"destroy","id":65537}])
        ))
        .is_err()
    );
    assert_eq!(tree, before);
    let changes = tree.apply(batch(json!([mode_patch(false)]))).unwrap();
    assert_eq!(changes.retired_channels, [id(65536)]);
    assert!(tree.get(id(65536)).is_some());
    assert!(tree.list_rows(id(65536)).is_none());
}

#[test]
fn multiple_binding_mismatches_report_the_smallest_identity() {
    for parents in [[65536, 65537], [65537, 65536]] {
        let mut tree = Tree::new();
        tree.apply(batch(json!([create(65536, true), create(65537, true)])))
            .unwrap();
        let before = tree.clone();
        let mut ops = Vec::new();
        for (offset, parent) in parents.into_iter().enumerate() {
            let child = 65538 + offset;
            ops.push(json!({"op":"create","id":child,"kind":{"view":{}}}));
            ops.push(json!({"op":"append","parent":parent,"child":child}));
        }
        assert_eq!(
            tree.apply(batch(json!(ops))),
            Err(ApplyError::Batch {
                reason: Reason::ListRows { id: id(65536) }
            })
        );
        assert_eq!(tree, before);
    }
}

#[test]
fn cached_counts_track_children_edited_while_mode_is_disabled_and_rollback() {
    let mut tree = initial();
    let ops = json!([
        mode_patch(false), mode_patch(true), mode_patch(false),
        {"op":"create","id":65537,"kind":{"view":{}}},
        {"op":"append","parent":65536,"child":65537},
        mode_patch(true),
        rows(65536,1,1,json!([{"start":0,"count":1}]),json!([{"at":0,"remove":0,"insert":1}]))
    ]);
    let before = tree.clone();
    let mut rejected = ops.as_array().unwrap().clone();
    rejected.push(json!({"op":"destroy","id":65538}));
    assert!(tree.apply(batch(json!(rejected))).is_err());
    assert_eq!(tree, before);
    tree.apply(batch(ops)).unwrap();
    tree.apply(batch(json!([
        mode_patch(false), mode_patch(true), mode_patch(false),
        {"op":"remove","parent":65536,"child":65537}, mode_patch(true)
    ])))
    .unwrap();
    assert_eq!(tree.get(id(65536)).unwrap().children().count(), 0);
}

/// What native knows of a list's rows ends where their declaration does, and only there.
#[test]
fn a_list_is_reset_where_its_row_declaration_begins_starts_over_or_ends() {
    let mut tree = initial();
    let row_edit = || {
        let splices = json!([{"at":0,"remove":0,"insert":9}]);
        rows(65536, 1, 9, json!([]), splices)
    };
    let mut resets = |ops: Value| tree.apply(batch(ops)).unwrap().list_resets;
    assert!(resets(json!([mode_patch(true)])).is_empty(), "the same one");
    assert!(resets(json!([row_edit()])).is_empty(), "an edit");
    assert_eq!(resets(json!([mode_patch(false)])), [id(65536)], "it ends");
    assert_eq!(resets(json!([mode_patch(true)])), [id(65536)], "it begins");
    let twice = json!([mode_patch(false), mode_patch(true)]);
    assert_eq!(resets(twice), [id(65536)], "it starts over");
    let destroyed = json!([mode_patch(false), {"op":"destroy","id":65536}]);
    assert!(resets(destroyed).is_empty(), "nothing is left to reset");
    // Native knows nothing of a list that this commit creates.
    let created = json!([create(65536, true), mode_patch(false), mode_patch(true)]);
    let changes = Tree::new().apply(batch(created)).unwrap();
    assert!(changes.list_resets.is_empty());
}
