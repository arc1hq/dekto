//! View drag declarations preserve compact storage and transactional change reporting.
#![cfg(feature = "serde")]
// Fixture construction and assertions fail explicitly when invalid.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]
use serde_json::{Value, json};
use tansy_core::*;

fn id(value: u64) -> NodeId {
    NodeId::new(value).unwrap()
}

fn batch(ops: Value) -> Batch {
    let mut object = serde_json::Map::new();
    object.insert("version".into(), json!(PROTOCOL_VERSION));
    object.insert("ops".into(), ops);
    serde_json::from_value(Value::Object(object)).unwrap()
}

#[test]
fn window_drag_patches_report_press_and_preserve_atomicity() {
    let mut tree = Tree::new();
    tree.add_root(id(0)).unwrap();
    tree.apply(batch(json!([
        {"op":"create","id":65536,"kind":{"view":{"window_drag":true}}},
        {"op":"append","parent":0,"child":65536},
        {"op":"create","id":65537,"kind":{"text":{}}},
        {"op":"create","id":65538,"kind":{"raw":"raw"}}
    ])))
    .unwrap();
    let update = |value| batch(json!([{"op":"patch","id":65536,"props":{"window_drag":value}}]));
    for value in [json!("keep"), json!({"set":true})] {
        assert!(tree.apply(update(value)).unwrap().live.is_empty());
    }
    let changed = tree.apply(update(json!("reset"))).unwrap();
    assert!(
        changed
            .live
            .iter()
            .any(|change| change.id == id(65536) && change.press && !change.style)
    );
    let changed = tree.apply(update(json!({"set":true}))).unwrap();
    assert!(
        changed
            .live
            .iter()
            .any(|change| change.id == id(65536) && change.press)
    );
    let changed = tree
        .apply(batch(json!([
            {"op":"patch","id":65536,"props":{"window_drag":"reset"}},
            {"op":"patch","id":65536,"props":{"window_drag":{"set":true}}}
        ])))
        .unwrap();
    assert!(changed.live.is_empty());
    for target in [0, 65537, 65538] {
        for value in [json!("reset"), json!({"set":true})] {
            let before = tree.clone();
            assert_eq!(
                tree.apply(batch(json!([
                    {"op":"patch","id":65536,"props":{"window_drag":"reset"}},
                    {"op":"patch","id":target,"props":{"window_drag":value}}
                ]))),
                Err(ApplyError::Op {
                    op: 1,
                    reason: Reason::Kind { id: id(target) }
                })
            );
            assert_eq!(tree, before);
        }
    }
    let NodeKind::Element(Kind::View(props)) = tree.get(id(65536)).unwrap().kind() else {
        unreachable!()
    };
    assert!(props.window_drag());
    assert_eq!(size_of::<Props>(), 64);
}

#[test]
fn titlebar_numeric_bounds_reject_nonfinite_values() {
    let mut snapshot: EnvironmentSnapshot = serde_json::from_value(json!({
        "root":0,"revision":0,"color_scheme":null,
        "window":{"width":800,"height":600,"scale":1,"font_scale":1},
        "titlebar":{"style":"standard","height":0,"leading":0},
        "locale": tansy_core::Locale::en_us()
    }))
    .unwrap();
    for invalid in [f64::NAN, f64::INFINITY, -1.0, MAX_MAGNITUDE + 1.0] {
        snapshot.titlebar = Titlebar {
            height: invalid,
            ..Titlebar::default()
        };
        assert_eq!(snapshot.validate(&[id(0)]), Err(EnvironmentError::Titlebar));
        snapshot.titlebar = Titlebar {
            leading: invalid,
            ..Titlebar::default()
        };
        assert_eq!(snapshot.validate(&[id(0)]), Err(EnvironmentError::Titlebar));
    }
}

#[test]
fn all_non_view_kinds_reject_window_drag_patches() {
    for kind in [
        json!({"text":{}}),
        json!({"text_input":{}}),
        json!({"image":{"source":{"request":1,"value":{"bundle":"image.png"}}}}),
        json!({"slider":{}}),
        json!({"stepper":{}}),
        json!({"activity_indicator":{}}),
    ] {
        let mut tree = Tree::new();
        tree.apply(batch(json!([{"op":"create","id":65536,"kind":kind}])))
            .unwrap();
        assert!(
            tree.apply(batch(
                json!([{"op":"patch","id":65536,"props":{"window_drag":"keep"}}])
            ))
            .unwrap()
            .live
            .is_empty()
        );
        for value in [json!("reset"), json!({"set":true})] {
            let before = tree.clone();
            assert_eq!(
                tree.apply(batch(
                    json!([{"op":"patch","id":65536,"props":{"window_drag":value}}])
                )),
                Err(ApplyError::Op {
                    op: 0,
                    reason: Reason::Kind { id: id(65536) }
                })
            );
            assert_eq!(tree, before);
        }
    }
}

#[test]
fn typed_non_view_create_rejects_window_drag() {
    let props = Props {
        view: ViewDeclarations {
            window_drag: true,
            ..ViewDeclarations::default()
        }
        .into(),
        ..Props::default()
    };
    let mut tree = Tree::new();
    assert_eq!(
        tree.apply(Batch {
            version: PROTOCOL_VERSION,
            ops: vec![Op::Create {
                id: id(65536),
                kind: Kind::Text(props)
            }]
        }),
        Err(ApplyError::Op {
            op: 0,
            reason: Reason::Kind { id: id(65536) }
        })
    );
}
