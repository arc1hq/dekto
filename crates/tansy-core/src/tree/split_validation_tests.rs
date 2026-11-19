// These tests decode the serde wire format. The feature gate is an inner attribute so the
// `mod` line stays a bare `#[cfg(test)]`, which is what clippy treats as test code.
#![cfg(feature = "serde")]

use super::*;
use serde_json::{Value, json};

thread_local! {
    pub(super) static VISITS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

fn apply(tree: &mut Tree, ops: Value) -> Result<ChangeSet, ApplyError> {
    let mut object = serde_json::Map::new();
    object.insert("version".into(), json!(PROTOCOL_VERSION));
    object.insert("ops".into(), ops);
    let batch = serde_json::from_value(Value::Object(object)).expect("valid test batch");
    tree.apply(batch)
}

#[test]
fn split_validation_visits_only_touched_splits_once_and_stops_at_257() {
    let mut tree = Tree::new();
    let mut ops = vec![json!({"op":"create","id":65536,"kind":{"view":{"split":{}}}})];
    for child in 65537..65793 {
        ops.push(json!({"op":"create","id":child,"kind":{"view":{}}}));
        ops.push(json!({"op":"append","parent":65536,"child":child}));
    }
    VISITS.with(|visits| visits.set(0));
    assert!(apply(&mut tree, ops.into()).is_ok());
    VISITS.with(|visits| assert_eq!(visits.replace(0), 256));
    // An ordinary patch, pane declaration, request and new detached node leave
    // the untouched container's children alone.
    assert!(
        apply(
            &mut tree,
            json!([
                {"op":"patch","id":65537,"props":{"hidden":{"set":true}}},
                {"op":"patch","id":65538,"props":{"split_pane":{"set":{}}}},
                {"op":"set_split_pane","id":65538,"size":3},
                {"op":"create","id":70000,"kind":{"view":{}}}
            ])
        )
        .is_ok()
    );
    VISITS.with(|visits| assert_eq!(visits.replace(0), 0));
    assert!(
        apply(
            &mut tree,
            json!([
                {"op":"append","parent":65536,"child":70000},
                {"op":"remove","parent":65536,"child":65537},
                {"op":"append","parent":65536,"child":65537}
            ])
        )
        .is_err()
    );
    VISITS.with(|visits| assert_eq!(visits.replace(0), 257));
    // Rollback's link operations must not leave touched scratch for next apply.
    assert!(apply(&mut tree, json!([])).is_ok());
    VISITS.with(|visits| assert_eq!(visits.replace(0), 0));
}
