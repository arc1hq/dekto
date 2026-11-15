//! Combobox declarations retain compact storage and transactional input invalidation.
#![cfg(feature = "serde")]
// Test fixtures deliberately fail loudly on invalid construction.
#![allow(clippy::unwrap_used)]
use serde_json::{Value, json};
use tansy_core::*;

fn batch(ops: Value) -> Batch {
    let mut wire = serde_json::Map::new();
    wire.insert("version".into(), json!(PROTOCOL_VERSION));
    wire.insert("ops".into(), ops);
    serde_json::from_value(Value::Object(wire)).unwrap()
}

#[test]
fn combobox_patches_flag_changes_and_rollback() {
    assert_eq!(size_of::<Props>(), 64);
    assert_eq!(size_of::<PropsPatch>(), 120);
    assert_eq!(size_of::<Op>(), 128);
    let input = NodeId::new(65536).unwrap();
    let mut tree = Tree::new();
    tree.apply(batch(
        json!([{"op": "create", "id": 65536, "kind": {"text_input": {"combobox": {}}}}]),
    ))
    .unwrap();
    let update = |value| batch(json!([{"op": "patch", "id": 65536, "props": {"combobox": value}}]));
    for value in [json!("keep"), json!({"set": {}})] {
        assert!(tree.apply(update(value)).unwrap().live.is_empty());
    }
    for value in [
        json!({"set": {"list": 65536, "button": 9_007_199_254_740_991_u64}}),
        json!("reset"),
        json!({"set": {}}),
    ] {
        let changes = tree.apply(update(value)).unwrap();
        assert!(
            changes
                .live
                .iter()
                .any(|change| change.id == input && change.input && !change.style)
        );
    }
    let NodeKind::Element(Kind::TextInput(props)) = tree.get(input).unwrap().kind() else {
        unreachable!()
    };
    assert_eq!(props.combobox.as_deref(), Some(&Combobox::default()));
    let before = tree.clone();
    assert!(
        tree.apply(batch(json!([
            {"op": "patch", "id": 65536, "props": {"combobox": "reset"}},
            {"op": "destroy", "id": 65537}
        ])))
        .is_err()
    );
    assert_eq!(tree, before);
    let changes = tree
        .apply(batch(json!([
            {"op": "patch", "id": 65536, "props": {"combobox": "reset"}},
            {"op": "patch", "id": 65536, "props": {"combobox": {"set": {}}}}
        ])))
        .unwrap();
    assert!(changes.live.is_empty());
}

#[test]
fn none_navigation_round_trips_initial_focus() {
    let wire = json!({"popover": {"anchor": {"node": 65536}, "navigation": "none", "initial_focus": "checked"}});
    let layer: Layer = serde_json::from_value(wire).unwrap();
    let Layer::Popover(popover) = &layer else {
        unreachable!()
    };
    assert_eq!(popover.navigation, PopoverNavigation::None);
    assert_eq!(popover.initial_focus, PopoverInitialFocus::Checked);
    let serialized = serde_json::to_value(layer).unwrap();
    assert_eq!(
        serialized.pointer("/popover/navigation"),
        Some(&json!("none"))
    );
    assert_eq!(serde_json::from_value::<Layer>(serialized).unwrap(), layer);
}
