//! Wire boundaries, transactional declarations and native privacy defaults.
#![cfg(feature = "serde")]
// Tests use known-valid fixtures and assert directly on failures.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]
use serde_json::{Value, json};
use tansy_core::*;

fn batch(ops: Value) -> Batch {
    let mut wire = serde_json::Map::new();
    wire.insert("version".into(), json!(PROTOCOL_VERSION));
    wire.insert("ops".into(), ops);
    serde_json::from_value(Value::Object(wire)).unwrap()
}

fn id(value: u64) -> NodeId {
    NodeId::new(value).unwrap()
}

#[test]
fn declarations_are_atomic_and_net_classified() {
    let mut tree = Tree::new();
    tree.add_root(id(0)).unwrap();
    tree.apply(batch(json!([
        {"op": "create", "id": 65536, "kind": {"view": {}}},
        {"op": "create", "id": 65537, "kind": {"text": {}}}
    ])))
    .unwrap();
    let set = json!({
        "op": "patch", "id": 65536,
        "props": {
            "drop": {"set": {"files": true}},
            "drop_style": {"set": {"opacity": 0.5}}
        }
    });
    let changes = tree.apply(batch(json!([set.clone()]))).unwrap();
    assert!(changes.live[0].press);
    assert!(changes.live[0].drop_style());
    assert!(!changes.live[0].layout_style);
    assert!(
        tree.apply(batch(json!([set.clone()])))
            .unwrap()
            .live
            .is_empty()
    );
    let before = tree.clone();
    assert!(
        tree.apply(batch(json!([
            {"op": "patch", "id": 65536, "props": {"drop": "reset", "drop_style": "reset"}},
            {"op": "patch", "id": 65537, "props": {"drop": "reset"}}
        ])))
        .is_err()
    );
    assert_eq!(tree, before);
    assert!(
        tree.apply(batch(json!([
            {"op": "patch", "id": 65536, "props": {"drop": "reset", "drop_style": "reset"}}, set
        ])))
        .unwrap()
        .live
        .is_empty()
    );
    let changes = tree
        .apply(batch(json!([{
            "op": "patch", "id": 65536,
            "props": {"drop_style": {"set": {"width": {"points": 20}}}}
        }])))
        .unwrap();
    assert!(changes.live[0].drop_style());
    assert!(changes.live[0].layout_style);
    for node in [0, 65537] {
        for field in ["drop", "drop_style"] {
            let props = json!({field:"reset"});
            let error = tree
                .apply(batch(json!([{"op": "patch", "id": node, "props": props}])))
                .unwrap_err();
            assert_eq!(
                error,
                ApplyError::Op {
                    op: 0,
                    reason: Reason::Kind { id: id(node) }
                }
            );
        }
    }
    let changes = tree
        .apply(batch(json!([{
            "op": "patch", "id": 65536,
            "props": {"accessibility": {"set": {"live": "assertive"}}}
        }])))
        .unwrap();
    assert!(changes.live[0].accessibility);
}

fn drop_event(files: Vec<Value>) -> Value {
    let count = files.len();
    let files = Value::Array(files);
    json!({
        "node": 65536, "kind": "drop_files", "x": 0, "y": 0,
        "total": count, "files": files, "priority": "discrete"
    })
}

#[test]
fn event_caps_and_delivery() {
    let entry = json!({"name": "a", "handle": 1, "path": null});
    let event: Event =
        serde_json::from_value(drop_event(vec![entry.clone(); MAX_DROP_FILES])).unwrap();
    assert_eq!(event.kind.delivery(), Delivery::Ordered);
    assert_eq!(event.kind.priority(), Priority::Discrete);
    assert_eq!(event.kind.payload_bytes(), MAX_DROP_FILES);
    assert!(serde_json::from_value::<Event>(drop_event(vec![entry; MAX_DROP_FILES + 1])).is_err());
    for (field, cap) in [("name", MAX_DROP_NAME_BYTES), ("path", MAX_DROP_PATH_BYTES)] {
        for extra in [0, 1] {
            let mut entry = json!({"name": "a", "handle": 4_294_967_295_u64, "path": null});
            entry[field] = json!(if field == "path" {
                format!("/{}", "a".repeat(cap - 1 + extra))
            } else {
                "a".repeat(cap + extra)
            });
            assert_eq!(
                serde_json::from_value::<Event>(drop_event(vec![entry])).is_ok(),
                extra == 0
            );
        }
    }
    // 64 entries each own 4096 bytes; the next byte exceeds the combined cap.
    let mut entries =
        vec![json!({"name": "a", "handle": 1, "path": format!("/{}", "a".repeat(4094))}); 64];
    let event: Event = serde_json::from_value(drop_event(entries.clone())).unwrap();
    assert_eq!(event.kind.payload_bytes(), MAX_DROP_BYTES);
    entries[0]["name"] = json!("aa");
    assert!(serde_json::from_value::<Event>(drop_event(entries)).is_err());
    for input in ["pointer", "keyboard"] {
        let event: Event = serde_json::from_value(json!({
            "node": 65536, "kind": "reorder", "row": 65537,
            "from": 0, "to": 16_777_215, "input": input, "priority": "discrete"
        }))
        .unwrap();
        assert_eq!(event.kind.delivery(), Delivery::Ordered);
    }
    assert!(
        ListRange::new(0, 0, 1, None)
            .unwrap()
            .with_drag(Some(MAX_LIST_COUNT))
            .is_err()
    );
}

#[test]
fn policy_and_size_budgets() {
    let policy = HostApiPolicy::default();
    assert!(policy.file_drops);
    assert!(!policy.reveal_dropped_paths);
    assert_eq!(size_of::<Props>(), 64);
    assert_eq!(size_of::<PropsPatch>(), 120);
    assert_eq!(size_of::<Op>(), 128);
    assert_eq!(size_of::<NodeChange>(), 32);
    assert_eq!(size_of::<EventKind>(), 80);
    println!(
        "Props={} PropsPatch={} Op={} NodeChange={} EventKind={}",
        size_of::<Props>(),
        size_of::<PropsPatch>(),
        size_of::<Op>(),
        size_of::<NodeChange>(),
        size_of::<EventKind>()
    );
}

#[test]
fn rust_built_non_views_reject_drop_declarations() {
    for wire in [
        json!({"text": {}}),
        json!({"text_input": {}}),
        json!({"image": {"source": {"request": 1, "value": {"dropped": 1}}}}),
        json!({"activity_indicator": {}}),
        json!({"slider": {}}),
    ] {
        for overlay in [false, true] {
            let mut kind: Kind = serde_json::from_value(wire.clone()).unwrap();
            let props = match &mut kind {
                Kind::Text(props) => props,
                Kind::TextInput(input) => &mut input.props,
                Kind::Image(image) => &mut image.props,
                Kind::ActivityIndicator(indicator) => &mut indicator.props,
                Kind::Stepper(stepper) => &mut stepper.props,
                Kind::Slider(slider) => &mut slider.props,
                Kind::View(_) | Kind::Raw(_) => {
                    unreachable!("test cases contain only non-Views with props")
                }
            };
            if overlay {
                props.drop_style = Overlay::new(Style {
                    opacity: Some(Opacity::new(0.5).unwrap()),
                    ..Style::default()
                });
            } else {
                props.drop = Some(Drop { files: true });
            }
            let mut tree = Tree::new();
            let error = tree
                .apply(Batch {
                    version: PROTOCOL_VERSION,
                    ops: vec![Op::Create {
                        id: id(65536),
                        kind,
                    }],
                })
                .unwrap_err();
            assert_eq!(
                error,
                ApplyError::Op {
                    op: 0,
                    reason: Reason::Kind { id: id(65536) }
                }
            );
            assert!(tree.nodes().next().is_none());
        }
    }
}
