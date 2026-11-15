//! Text line limits retain full source data and preserve atomic patch semantics.
#![cfg(feature = "serde")]
// Test construction and assertions fail explicitly on invalid fixtures.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]
use serde_json::json;
use tansy_core::*;

fn id(value: u64) -> NodeId {
    NodeId::new(value).unwrap()
}

fn batch(ops: serde_json::Value) -> Batch {
    let mut object = serde_json::Map::new();
    object.insert("version".into(), json!(PROTOCOL_VERSION));
    object.insert("ops".into(), ops);
    serde_json::from_value(serde_json::Value::Object(object)).unwrap()
}

#[test]
fn line_patches_set_reset_report_layout_and_reject_other_kinds_atomically() {
    let mut tree = Tree::new();
    tree.add_root(id(0)).unwrap();
    tree.apply(batch(json!([
        {"op":"create","id":65536,"kind":{"text":{"number_of_lines":1}}},
        {"op":"create","id":65537,"kind":{"text":{"number_of_lines":2,"ellipsize_mode":"head"}}},
        {"op":"append","parent":65536,"child":65537},
        {"op":"append","parent":0,"child":65536},
        {"op":"create","id":65538,"kind":{"view":{}}}
    ])))
    .unwrap();
    let update =
        |field: &str, value| batch(json!([{"op":"patch","id":65536,"props":{field:value}}]));
    let changed = tree
        .apply(update("number_of_lines", json!({"set":3})))
        .unwrap();
    assert!(
        changed
            .live
            .iter()
            .any(|change| change.id == id(65536) && change.style && change.layout_style)
    );
    assert!(
        tree.apply(update("number_of_lines", json!({"set":3})))
            .unwrap()
            .live
            .is_empty()
    );
    tree.apply(update("ellipsize_mode", json!({"set":"middle"})))
        .unwrap();
    let kind = tree.get(id(65536)).unwrap().kind();
    assert_eq!(
        serde_json::to_value(match kind {
            NodeKind::Element(kind) => kind,
            NodeKind::Root => unreachable!(),
        })
        .unwrap()["text"]["ellipsize_mode"],
        "middle"
    );
    tree.apply(update("number_of_lines", json!("reset")))
        .unwrap();
    tree.apply(update("ellipsize_mode", json!("reset")))
        .unwrap();
    let kind = serde_json::to_value(match tree.get(id(65536)).unwrap().kind() {
        NodeKind::Element(kind) => kind,
        NodeKind::Root => unreachable!(),
    })
    .unwrap();
    assert!(kind["text"].get("number_of_lines").is_none());
    assert!(kind["text"].get("ellipsize_mode").is_none());
    for field in ["number_of_lines", "ellipsize_mode"] {
        let before = tree.clone();
        assert_eq!(
            tree.apply(batch(json!([
                {"op":"patch","id":65536,"props":{"number_of_lines":{"set":5}}},
                {"op":"patch","id":65538,"props":{field:"reset"}}
            ]))),
            Err(ApplyError::Op {
                op: 1,
                reason: Reason::Kind { id: id(65538) }
            })
        );
        assert_eq!(tree, before);
    }
}

#[test]
fn typed_text_declarations_reject_non_text_and_common_sizes_do_not_grow() {
    let mut tree = Tree::new();
    let props = Props {
        view: ViewDeclarations {
            number_of_lines: std::num::NonZeroU16::new(1),
            ..ViewDeclarations::default()
        }
        .into(),
        ..Props::default()
    };
    assert_eq!(
        tree.apply(Batch {
            version: PROTOCOL_VERSION,
            ops: vec![Op::Create {
                id: id(65536),
                kind: Kind::View(props)
            }]
        }),
        Err(ApplyError::Op {
            op: 0,
            reason: Reason::Kind { id: id(65536) }
        })
    );
    assert_eq!(size_of::<Props>(), 64);
    assert_eq!(size_of::<PropsPatch>(), 120);
    assert_eq!(size_of::<Op>(), 128);
    assert_eq!(size_of::<NodeChange>(), 32);
}
