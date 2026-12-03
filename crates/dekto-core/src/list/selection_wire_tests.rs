// These tests decode the serde wire format. The feature gate is an inner attribute so the
// `mod` line stays a bare `#[cfg(test)]`, which is what clippy treats as test code.
#![cfg(feature = "serde")]

use crate::{Batch, Event, NodeId, PROTOCOL_VERSION, Tree};
use serde_json::{Value, json};

fn batch(ops: Value) -> Batch {
    serde_json::from_value(Value::Object(
        [
            (String::from("version"), json!(PROTOCOL_VERSION)),
            (String::from("ops"), ops),
        ]
        .into_iter()
        .collect(),
    ))
    .unwrap()
}

fn setup() -> Tree {
    let mut tree = Tree::new();
    tree.add_root(NodeId::new(0).unwrap()).unwrap();
    tree.apply(batch(json!([
        {"op":"create","id":65536,"kind":{"view":{"list":{"axis":"vertical","item_extent":28,"selection":{"mode":"multiple"}}}}},
        {"op":"create","id":65537,"kind":{"view":{}}},
        {"op":"create","id":65538,"kind":{"text":{}}},
        {"op":"append","parent":65536,"child":65537},
        {"op":"append","parent":65536,"child":65538},
        {"op":"list_rows","id":65536,"revision":1,"count":2,"mounted":[{"start":0,"count":2}],"splices":[{"at":0,"remove":0,"insert":2}]}
    ]))).unwrap();
    tree
}

#[test]
fn nonwindowed_selection_requires_rows_on_every_children_change() {
    let mut tree = setup();
    let before = tree.clone();
    let error = tree
        .apply(batch(json!([{"op":"remove","parent":65536,"child":65537},{"op":"append","parent":65536,"child":65537}])))
        .unwrap_err();
    assert_eq!(
        serde_json::to_value(error).unwrap(),
        json!({"level":"batch","reason":{"code":"list_rows","id":65536}})
    );
    assert_eq!(tree, before);
    tree.apply(batch(json!([{"op":"patch","id":65536,"props":{}}])))
        .unwrap();
    tree.apply(batch(json!([
        {"op":"remove","parent":65536,"child":65537},{"op":"append","parent":65536,"child":65537},
        {"op":"list_rows","id":65536,"revision":2,"count":2,"mounted":[{"start":0,"count":2}],"splices":[{"at":0,"remove":1,"insert":0},{"at":1,"remove":0,"insert":1}]}
    ]))).unwrap();
}

#[test]
fn full_mounted_run_and_final_selection_bounds_are_checked_atomically() {
    let mut tree = setup();
    for mounted in [
        json!([]),
        json!([{"start":1,"count":1}]),
        json!([{"start":0,"count":1},{"start":1,"count":1}]),
    ] {
        assert!(
            tree.apply(batch(
                json!([{"op":"list_rows","id":65536,"revision":1,"count":2,"mounted":mounted}])
            ))
            .is_err()
        );
    }
    for fields in [
        json!({"ranges":[{"start":1,"count":2}]}),
        json!({"ranges":[],"cursor":2}),
        json!({"ranges":[],"anchor":2}),
    ] {
        let mut request = json!({"op":"set_list_selection","id":65536,"expected_revision":0});
        request
            .as_object_mut()
            .unwrap()
            .extend(fields.as_object().unwrap().clone());
        let before = tree.clone();
        assert_eq!(
            serde_json::to_value(tree.apply(batch(json!([request]))).unwrap_err()).unwrap(),
            json!({"level":"batch","reason":{"code":"list_selection","id":65536}})
        );
        assert_eq!(tree, before);
    }
    tree.apply(batch(json!([{"op":"set_list_selection","id":65536,"expected_revision":0,"ranges":[{"start":0,"count":2}]}]))).unwrap();
}

#[test]
fn selected_overlay_flags_equality_reset_and_rollback() {
    let mut tree = setup();
    let target = NodeId::new(65538).unwrap();
    for value in [json!("keep"), json!("reset"), json!({"set":{}})] {
        let changes = tree
            .apply(batch(
                json!([{"op":"patch","id":65538,"props":{"selected_style":value}}]),
            ))
            .unwrap();
        assert!(changes.live.iter().all(|change| !change.selected_style()));
    }
    let update =
        json!({"op":"patch","id":65538,"props":{"selected_style":{"set":{"opacity":0.5}}}});
    let changes = tree.apply(batch(json!([update.clone()]))).unwrap();
    assert!(
        changes
            .live
            .iter()
            .any(|change| change.id == target && change.selected_style() && !change.layout_style)
    );
    assert!(tree.apply(batch(json!([update]))).unwrap().live.is_empty());
    let before = tree.clone();
    assert!(tree.apply(batch(json!([{"op":"patch","id":65538,"props":{"selected_style":"reset"}},{"op":"destroy","id":99999}]))).is_err());
    assert_eq!(tree, before);
    for id in [0, 65536] {
        let update = json!({"op":"patch","id":id,"props":{"selected_style":{"set":{"width":{"points":22}}}}});
        if id == 0 {
            assert!(tree.apply(batch(json!([update]))).is_err());
        } else {
            assert!(
                tree.apply(batch(json!([update])))
                    .unwrap()
                    .live
                    .iter()
                    .any(|change| change.selected_style() && change.layout_style)
            );
        }
    }
}

#[test]
fn selection_kind_single_mode_and_net_zero_overlay_rules() {
    let mut tree = setup();
    let selection_patch =
        json!({"list":{"set":{"axis":"vertical","item_extent":28,"selection":{"mode":"single"}}}});
    let before = tree.clone();
    let error = tree
        .apply(batch(
            json!([{"op":"patch","id":65538,"props":selection_patch}]),
        ))
        .unwrap_err();
    assert_eq!(
        serde_json::to_value(error).unwrap(),
        json!({"level":"op","op":0,"reason":{"code":"kind","id":65538}})
    );
    assert_eq!(tree, before);
    tree.apply(batch(
        json!([{"op":"patch","id":65536,"props":selection_patch}]),
    ))
    .unwrap();
    for ranges in [
        json!([{"start":0,"count":2}]),
        json!([{"start":0,"count":1},{"start":2,"count":1}]),
    ] {
        assert!(tree.apply(batch(json!([{"op":"set_list_selection","id":65536,"expected_revision":0,"ranges":ranges}]))).is_err());
    }
    let changes = tree
        .apply(batch(json!([
            {"op":"patch","id":65538,"props":{"selected_style":{"set":{"opacity":0.5}}}},
            {"op":"patch","id":65538,"props":{"selected_style":"reset"}}
        ])))
        .unwrap();
    assert!(changes.live.is_empty());
    tree.apply(batch(
        json!([{"op":"patch","id":65538,"props":{"selected_style":{"set":{"opacity":0.5}}}}]),
    ))
    .unwrap();
    let changes = tree
        .apply(batch(
            json!([{"op":"patch","id":65538,"props":{"selected_style":"reset"}}]),
        ))
        .unwrap();
    assert!(
        changes
            .live
            .iter()
            .any(|change| change.selected_style() && !change.layout_style)
    );
}

#[test]
fn selection_coalescing_keeps_native_change_and_counts_payload() {
    let event: Event = serde_json::from_value(json!({"node":65536,"kind":"selection_change","revision":1,"rows_revision":2,"ranges":[{"start":0,"count":1}],"anchor":null,"cursor":0,"sync":false,"priority":"discrete"})).unwrap();
    assert_eq!(event.kind.payload_bytes(), 8);
    assert_eq!(
        event.kind.delivery(),
        crate::Delivery::Latest(crate::Channel::Selection)
    );
    let crate::EventKind::SelectionChange(change) = event.kind else {
        unreachable!()
    };
    let mut next = (*change).clone();
    next.sync = true;
    next.revision = 2;
    let coalesced = change.coalesce(next);
    assert!(!coalesced.sync);
    assert_eq!(coalesced.revision, 2);
    assert_eq!(size_of::<crate::Props>(), 64);
    assert_eq!(size_of::<crate::PropsPatch>(), 120);
    assert_eq!(size_of::<crate::EventKind>(), 80);
    assert_eq!(size_of::<crate::NodeChange>(), 32);
    assert_eq!(size_of::<crate::SelectionRange>(), 8);
}
