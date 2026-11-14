//! Retained native selection and atomic commit behavior.
#![cfg(feature = "serde")]
// Tests intentionally fail loudly on setup and unexpected protocol results.
#![allow(clippy::unwrap_used)]
use serde_json::{Value, json};
use tansy_core::{Batch, EventKind, NodeId, SelectionRange, Tree};

fn batch(ops: Value) -> Batch {
    serde_json::from_value(Value::Object(
        [
            (String::from("version"), json!(tansy_core::PROTOCOL_VERSION)),
            (String::from("ops"), ops),
        ]
        .into_iter()
        .collect(),
    ))
    .unwrap()
}

fn id() -> NodeId {
    NodeId::new(65536).unwrap()
}

fn setup(count: u32) -> Tree {
    let mut tree = Tree::new();
    tree.apply(batch(json!([
        {"op":"create","id":65536,"kind":{"view":{"list":{"axis":"vertical","item_extent":20,"windowed":true,"selection":{"mode":"multiple"}}}}},
        {"op":"list_rows","id":65536,"revision":1,"count":count,"mounted":[],"splices":[{"at":0,"remove":0,"insert":count}]}
    ]))).unwrap();
    tree
}

fn request(revision: u64, start: u32) -> Value {
    json!({"op":"set_list_selection","id":65536,"expected_revision":revision,"ranges":[{"start":start,"count":1}],"anchor":start,"cursor":start})
}

fn snapshot(changes: &tansy_core::ChangeSet) -> &tansy_core::SelectionChange {
    assert_eq!(changes.selection_events.len(), 1);
    let EventKind::SelectionChange(snapshot) = &changes.selection_events.first().unwrap().kind
    else {
        unreachable!()
    };
    snapshot
}

#[test]
fn ack_resync_echo_ahead_and_rollback() {
    let mut tree = setup(100_000);
    let changes = tree.apply(batch(json!([request(0, 7),
        {"op":"patch","id":65536,"props":{"list":{"set":{"axis":"vertical","item_extent":20,"windowed":true,"selection":{"mode":"multiple","highlight":"none"}}}}}
    ]))).unwrap();
    assert!(snapshot(&changes).sync);
    assert!(
        changes
            .live
            .iter()
            .any(|change| change.selection_reply() == Some(tansy_core::SelectionReply::Ack))
    );
    assert_eq!(snapshot(&changes).revision, 1);
    assert!(changes.live.iter().any(|change| change.selection()));
    assert!(
        tree.apply(batch(json!([request(1, 7)])))
            .unwrap()
            .selection_events
            .is_empty()
    );
    let changes = tree.apply(batch(json!([request(0, 9)]))).unwrap();
    assert_eq!(snapshot(&changes).cursor, Some(7));
    assert!(changes.live.iter().any(|change| change.selection_reply()
        == Some(tansy_core::SelectionReply::Resync)
        && !change.selection()));
    assert!(snapshot(&changes).sync);
    let before = tree.clone();
    assert!(tree.apply(batch(json!([request(2, 9)]))).is_err());
    assert_eq!(tree, before);
    assert!(
        tree.apply(batch(json!([request(1, 9),{"op":"destroy","id":99999}])))
            .is_err()
    );
    assert_eq!(tree, before);
    // A successful native change leaves the tree commit revision alone.
    let revision = tree.revision();
    assert!(
        tree.select_rows(
            id(),
            Box::new([SelectionRange { start: 9, count: 1 }]),
            Some(9),
            Some(9)
        )
        .unwrap()
    );
    assert_eq!(tree.revision(), revision);
    assert_eq!(tree.list_selection(id()).unwrap().revision(), 2);
}

#[test]
fn mixed_splices_remap_before_requests_and_publish_once() {
    let mut tree = setup(100_000);
    tree.select_rows(
        id(),
        Box::new([SelectionRange {
            start: 2,
            count: 10,
        }]),
        Some(4),
        Some(10),
    )
    .unwrap();
    let changes = tree.apply(batch(json!([
        {"op":"list_rows","id":65536,"revision":2,"count":100_001,"mounted":[],"splices":[{"at":4,"remove":2,"insert":3},{"at":10,"remove":1,"insert":1}]}
    ]))).unwrap();
    let selection = snapshot(&changes);
    assert!(!selection.sync);
    assert_eq!(selection.revision, 1);
    assert_eq!(selection.rows_revision, 2);
    assert_eq!(selection.anchor, None);
    assert_eq!(selection.cursor, Some(11));
    assert_eq!(
        selection.ranges.as_ref(),
        [
            SelectionRange { start: 2, count: 2 },
            SelectionRange { start: 7, count: 3 },
            SelectionRange {
                start: 11,
                count: 2
            }
        ]
    );
    let changes = tree.apply(batch(json!([
        request(1, 0),
        {"op":"list_rows","id":65536,"revision":3,"count":100_002,"mounted":[],"splices":[{"at":0,"remove":0,"insert":1}]}
    ]))).unwrap();
    assert_eq!(
        snapshot(&changes).ranges.as_ref(),
        [SelectionRange { start: 0, count: 1 }]
    );
    assert!(snapshot(&changes).sync);
    assert_eq!(snapshot(&changes).revision, 2);
    // Remap and its report flags must disappear when final validation fails.
    let before = tree.clone();
    assert!(tree.apply(batch(json!([
        {"op":"list_rows","id":65536,"revision":4,"count":100_001,"mounted":[],"splices":[{"at":0,"remove":1,"insert":0}]},
        request(2, 100_001)
    ]))).is_err());
    assert_eq!(tree, before);
}

#[test]
fn mode_changes_clear_but_policy_changes_preserve_and_channels_retire() {
    let mut tree = setup(10);
    tree.apply(batch(json!([request(0, 3)]))).unwrap();
    for (mode, revision, empty) in [("multiple", 1, false), ("single", 0, true)] {
        let changes = tree.apply(batch(json!([{"op":"patch","id":65536,"props":{"list":{"set":{"axis":"vertical","item_extent":20,"windowed":true,"selection":{"mode":mode,"highlight":"none","allow_empty":false}}}}}]))).unwrap();
        let selection = tree.list_selection(id()).unwrap();
        assert_eq!(selection.revision(), revision);
        assert_eq!(selection.ranges().is_empty(), empty);
        if empty {
            assert!(snapshot(&changes).ranges.is_empty());
        }
    }
    let changes = tree
        .apply(batch(json!([{"op":"destroy","id":65536}])))
        .unwrap();
    assert_eq!(changes.retired_channels, [id()]);
    assert!(changes.selection_events.is_empty());
    assert!(tree.list_selection(id()).is_none());
}

#[test]
fn native_cap_refuses_but_remap_split_overflow_extends() {
    let mut tree = setup(100_000);
    let ranges: Box<[_]> = (0..4096)
        .map(|index| SelectionRange {
            start: index * 4,
            count: 2,
        })
        .collect();
    tree.select_rows(id(), ranges, None, None).unwrap();
    let before = tree.clone();
    let too_many: Box<[_]> = (0..4097)
        .map(|index| SelectionRange {
            start: index * 4,
            count: 1,
        })
        .collect();
    assert!(tree.select_rows(id(), too_many, None, None).is_err());
    assert_eq!(tree, before);
    tree.apply(batch(json!([{"op":"list_rows","id":65536,"revision":2,"count":100_001,"mounted":[],"splices":[{"at":1,"remove":0,"insert":1}]}]))).unwrap();
    let selection = tree.list_selection(id()).unwrap();
    assert_eq!(selection.ranges().len(), 4096);
    assert_eq!(
        selection.ranges().first(),
        Some(&SelectionRange { start: 0, count: 3 })
    );
    assert_eq!(selection.revision(), 1);
    assert_eq!(tree.total_selection_ranges(), 4096);
}

#[test]
fn replies_precede_other_lists_and_row_revision_alone_is_reported() {
    let mut tree = setup(100);
    tree.apply(batch(json!([
        {"op":"create","id":65537,"kind":{"view":{"list":{"axis":"vertical","item_extent":20,"windowed":true,"selection":{"mode":"multiple"}}}}},
        {"op":"list_rows","id":65537,"revision":1,"count":100,"mounted":[],"splices":[{"at":0,"remove":0,"insert":100}]}
    ]))).unwrap();
    let changes = tree.apply(batch(json!([
        {"op":"list_rows","id":65537,"revision":2,"count":101,"mounted":[],"splices":[{"at":0,"remove":0,"insert":1}]}, request(0, 3)
    ]))).unwrap();
    assert_eq!(changes.selection_events.len(), 2);
    assert_eq!(changes.selection_events.first().unwrap().node, id());
    let EventKind::SelectionChange(change) = &changes.selection_events.last().unwrap().kind else {
        unreachable!()
    };
    assert!(!change.sync);
    assert_eq!(change.revision, 0);
    assert_eq!(change.rows_revision, 2);
}

#[test]
fn destroyed_or_mode_reset_selection_restores_on_failed_batch() {
    let mut tree = setup(10);
    tree.apply(batch(json!([request(0, 3)]))).unwrap();
    let before = tree.clone();
    assert!(
        tree.apply(batch(
            json!([{"op":"destroy","id":65536},{"op":"destroy","id":99999}])
        ))
        .is_err()
    );
    assert_eq!(tree, before);
    assert!(tree.apply(batch(json!([
        {"op":"patch","id":65536,"props":{"list":{"set":{"axis":"vertical","item_extent":20,"windowed":true,"selection":{"mode":"single"}}}}},
        {"op":"destroy","id":99999}
    ]))).is_err());
    assert_eq!(tree, before);
    let changes = tree.apply(batch(json!([
        {"op":"patch","id":65536,"props":{"list":{"set":{"axis":"vertical","item_extent":20,"windowed":true}}}},
        {"op":"patch","id":65536,"props":{"list":{"set":{"axis":"vertical","item_extent":20,"windowed":true,"selection":{"mode":"multiple"}}}}}
    ]))).unwrap();
    assert_eq!(changes.retired_channels, [id()]);
    assert!(snapshot(&changes).ranges.is_empty());
    assert_eq!(tree.list_selection(id()).unwrap().revision(), 0);
    assert!(changes.live.iter().any(|change| change.selection()));
}

#[test]
fn native_replacement_validates_shape_bounds_cardinality_and_endpoint_changes() {
    let mut tree = setup(10);
    let before = tree.clone();
    for (ranges, anchor, cursor) in [
        (
            vec![SelectionRange {
                start: 10,
                count: 1,
            }],
            None,
            None,
        ),
        (vec![SelectionRange { start: 0, count: 0 }], None, None),
        (
            vec![
                SelectionRange { start: 0, count: 1 },
                SelectionRange { start: 1, count: 1 },
            ],
            None,
            None,
        ),
        (vec![], Some(10), None),
        (vec![], None, Some(10)),
    ] {
        assert!(
            tree.select_rows(id(), ranges.into_boxed_slice(), anchor, cursor)
                .is_err()
        );
        assert_eq!(tree, before);
    }
    assert!(
        tree.select_rows(id(), Box::default(), Some(1), Some(2))
            .unwrap()
    );
    assert!(
        !tree
            .select_rows(id(), Box::default(), Some(1), Some(2))
            .unwrap()
    );
    assert_eq!(tree.list_selection(id()).unwrap().revision(), 1);
    tree.apply(batch(json!([{"op":"patch","id":65536,"props":{"list":{"set":{"axis":"vertical","item_extent":20,"windowed":true,"selection":{"mode":"single"}}}}}]))).unwrap();
    let before = tree.clone();
    assert!(
        tree.select_rows(
            id(),
            Box::new([SelectionRange { start: 0, count: 2 }]),
            None,
            None
        )
        .is_err()
    );
    assert_eq!(tree, before);
}

#[test]
fn every_revision_reset_reports_even_when_selection_stays_empty() {
    let mut tree = setup(10);
    tree.select_rows(id(), Box::default(), Some(1), None)
        .unwrap();
    tree.select_rows(id(), Box::default(), None, None).unwrap();
    assert_eq!(tree.list_selection(id()).unwrap().revision(), 2);
    let patch = |mode| json!({"op":"patch","id":65536,"props":{"list":{"set":{"axis":"vertical","item_extent":20,"windowed":true,"selection":{"mode":mode}}}}});
    let changes = tree.apply(batch(json!([patch("single")]))).unwrap();
    assert_eq!(snapshot(&changes).revision, 0);
    assert!(snapshot(&changes).ranges.is_empty());
    assert!(!snapshot(&changes).sync);
    // The final declaration and empty value can match the pre-batch state while
    // the revision has still been reset inside the batch.
    let changes = tree
        .apply(batch(json!([patch("multiple"), patch("single")])))
        .unwrap();
    assert_eq!(snapshot(&changes).revision, 0);
    assert!(snapshot(&changes).ranges.is_empty());
    assert_eq!(changes.retired_channels, [id()]);
}

#[test]
fn empty_nonwindowed_selection_accepts_rows_revision_zero_and_reports_addition() {
    let mut tree = Tree::new();
    let changes = tree.apply(batch(json!([
        {"op":"create","id":65536,"kind":{"view":{"list":{"axis":"vertical","item_extent":20,"selection":{"mode":"multiple"}}}}},
        {"op":"list_rows","id":65536,"revision":0,"count":0,"mounted":[]}
    ]))).unwrap();
    assert_eq!(snapshot(&changes).revision, 0);
    assert_eq!(snapshot(&changes).rows_revision, 0);
    assert!(snapshot(&changes).ranges.is_empty());
    tree.apply(batch(json!([{"op":"patch","id":65536,"props":{"list":{"set":{"axis":"vertical","item_extent":20}}}}]))).unwrap();
    let changes = tree.apply(batch(json!([
        {"op":"patch","id":65536,"props":{"list":{"set":{"axis":"vertical","item_extent":20,"selection":{"mode":"multiple"}}}}},
        {"op":"list_rows","id":65536,"revision":0,"count":0,"mounted":[]}
    ]))).unwrap();
    assert_eq!(snapshot(&changes).revision, 0);
    assert_eq!(snapshot(&changes).rows_revision, 0);
}

#[test]
fn removing_gap_merges_adjacent_selected_ranges() {
    let mut tree = setup(10);
    tree.select_rows(
        id(),
        Box::new([
            SelectionRange { start: 0, count: 2 },
            SelectionRange { start: 4, count: 2 },
        ]),
        Some(3),
        Some(5),
    )
    .unwrap();
    let changes = tree.apply(batch(json!([{"op":"list_rows","id":65536,"revision":2,"count":8,"mounted":[],"splices":[{"at":2,"remove":2,"insert":0}]}]))).unwrap();
    let change = snapshot(&changes);
    assert_eq!(
        change.ranges.as_ref(),
        [SelectionRange { start: 0, count: 4 }]
    );
    assert_eq!(change.anchor, None);
    assert_eq!(change.cursor, Some(3));
    assert_eq!(change.revision, 1);
    assert!(!change.sync);
}

fn recount(tree: &Tree, last: u64) {
    let actual: usize = (65536..=last)
        .filter_map(|raw| tree.list_selection(NodeId::new(raw).unwrap()))
        .map(|selection| selection.ranges().len())
        .sum();
    assert_eq!(tree.total_selection_ranges(), actual);
}

fn fragmented(count: u32) -> Box<[SelectionRange]> {
    (0..count)
        .map(|index| SelectionRange {
            start: index * 4,
            count: 2,
        })
        .collect()
}

fn tree_at_aggregate_budget(last: u64) -> Tree {
    let mut tree = Tree::new();
    for raw in 65536..=last {
        tree.apply(batch(json!([
            {"op":"create","id":raw,"kind":{"view":{"list":{"axis":"vertical","item_extent":20,"windowed":true,"selection":{"mode":"multiple"}}}}},
            {"op":"list_rows","id":raw,"revision":1,"count":100_000,"mounted":[],"splices":[{"at":0,"remove":0,"insert":100_000}]}
        ]))).unwrap();
        let count = match raw.cmp(&(last - 1)) {
            std::cmp::Ordering::Less => 4096,
            std::cmp::Ordering::Equal => 4095,
            std::cmp::Ordering::Greater => 1,
        };
        tree.select_rows(NodeId::new(raw).unwrap(), fragmented(count), None, None)
            .unwrap();
        recount(&tree, last);
    }
    tree
}

#[test]
fn aggregate_budget_refuses_atomically_and_tracks_every_lifecycle_path() {
    let last = 65536 + 64;
    let mut tree = tree_at_aggregate_budget(last);
    assert_eq!(
        tree.total_selection_ranges(),
        tansy_core::MAX_TOTAL_SELECTION_RANGES
    );
    let before = tree.clone();
    assert!(matches!(
        tree.select_rows(NodeId::new(last).unwrap(), fragmented(2), None, None),
        Err(tansy_core::Reason::ListSelection { .. })
    ));
    assert_eq!(tree, before);
    // The first request fits and is journaled; the second overflows after it.
    let change = |raw, ranges| json!({"op":"set_list_selection","id":raw,"expected_revision":1,"ranges":ranges});
    let error = tree
        .apply(batch(json!([
            change(65536, fragmented(4095)),
            change(last, fragmented(3))
        ])))
        .unwrap_err();
    assert!(matches!(
        error,
        tansy_core::ApplyError::Batch {
            reason: tansy_core::Reason::ListSelection { .. }
        }
    ));
    assert_eq!(tree, before);
    recount(&tree, last);
    // A sub-cap list must also extend its selection when the aggregate is full.
    let target = last - 1;
    let rows = json!({"op":"list_rows","id":target,"revision":2,"count":100_001,"mounted":[],"splices":[{"at":1,"remove":0,"insert":1}]});
    let changes = tree.apply(batch(json!([rows]))).unwrap();
    assert_eq!(snapshot(&changes).rows_revision, 2);
    assert_eq!(snapshot(&changes).ranges.len(), 4095);
    assert_eq!(
        tree.list_selection(NodeId::new(target).unwrap())
            .unwrap()
            .ranges()
            .first(),
        Some(&SelectionRange { start: 0, count: 3 })
    );
    recount(&tree, last);
    let before = tree.clone();
    let reset = json!({"op":"patch","id":last,"props":{"list":{"set":{"axis":"vertical","item_extent":20,"windowed":true,"selection":{"mode":"single"}}}}});
    assert!(
        tree.apply(batch(json!([reset, {"op":"destroy","id":99999}])))
            .is_err()
    );
    assert_eq!(tree, before);
    recount(&tree, last);
    assert!(
        tree.apply(batch(
            json!([{"op":"destroy","id":last}, {"op":"destroy","id":99999}])
        ))
        .is_err()
    );
    assert_eq!(tree, before);
    recount(&tree, last);
    // Removing the gap merges ranges and releases one unit of budget.
    let merge = json!({"op":"list_rows","id":target,"revision":3,"count":99_999,"mounted":[],"splices":[{"at":3,"remove":2,"insert":0}]});
    let before = tree.clone();
    assert!(
        tree.apply(batch(json!([merge, {"op":"destroy","id":99999}])))
            .is_err()
    );
    assert_eq!(tree, before);
    tree.apply(batch(json!([merge]))).unwrap();
    assert_eq!(
        tree.total_selection_ranges(),
        tansy_core::MAX_TOTAL_SELECTION_RANGES - 1
    );
    recount(&tree, last);
    let split = json!({"op":"list_rows","id":target,"revision":4,"count":100_000,"mounted":[],"splices":[{"at":1,"remove":0,"insert":1}]});
    let before = tree.clone();
    assert!(
        tree.apply(batch(json!([split, {"op":"destroy","id":99999}])))
            .is_err()
    );
    assert_eq!(tree, before);
    recount(&tree, last);
    tree.apply(batch(json!([split]))).unwrap();
    assert_eq!(
        tree.total_selection_ranges(),
        tansy_core::MAX_TOTAL_SELECTION_RANGES
    );
    recount(&tree, last);
    tree.apply(batch(json!([reset]))).unwrap();
    recount(&tree, last);
    tree.apply(batch(json!([{"op":"destroy","id":target}])))
        .unwrap();
    recount(&tree, last);
}
