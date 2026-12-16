//! View focus-ring declarations: what a change reports, and which kinds refuse one.
use crate::support::{id, wire::batch};
use dekto_core::*;
use serde_json::{Value, json};

fn update(target: u32, value: &Value) -> Batch {
    batch(json!([{"op":"patch","id":target,"props":{"focus_ring":value}}]))
}

#[test]
fn focus_ring_changes_report_the_press_flag_and_no_style() {
    let mut tree = Tree::new();
    tree.add_root(id(0)).unwrap();
    tree.apply(batch(json!([
        {"op":"create","id":65536,"kind":{"view":{"focus_ring":true}}},
        {"op":"append","parent":0,"child":65536}
    ])))
    .unwrap();
    let declared = |tree: &Tree| match tree.get(id(65536)).unwrap().kind() {
        NodeKind::Element(Kind::View(props)) => props.focus_ring(),
        _ => unreachable!("the test made a View"),
    };
    assert!(declared(&tree));
    for (value, expected) in [(json!("reset"), false), (json!({"set":true}), true)] {
        let changed = tree.apply(update(65536, &value)).unwrap();
        let [change] = changed.live.as_slice() else {
            panic!("one node changed: {:?}", changed.live);
        };
        assert!(change.press && !change.style, "{value}: {change:?}");
        assert_eq!(declared(&tree), expected);
        assert!(tree.apply(update(65536, &value)).unwrap().live.is_empty());
    }
    let net_zero = tree
        .apply(batch(json!([
            {"op":"patch","id":65536,"props":{"focus_ring":"reset"}},
            {"op":"patch","id":65536,"props":{"focus_ring":{"set":true}}}
        ])))
        .unwrap();
    assert!(net_zero.live.is_empty());
}

#[test]
fn only_a_view_takes_a_focus_ring_patch() {
    for kind in [
        json!({"text":{}}),
        json!({"text_input":{}}),
        json!({"image":{"source":{"request":1,"value":{"bundle":"image.png"}}}}),
        json!({"slider":{}}),
        json!({"stepper":{}}),
        json!({"activity_indicator":{}}),
        json!({"raw":"raw"}),
    ] {
        let mut tree = Tree::new();
        tree.apply(batch(json!([{"op":"create","id":65536,"kind":kind}])))
            .unwrap();
        for value in [json!("reset"), json!({"set":true})] {
            let before = tree.clone();
            assert_eq!(
                tree.apply(update(65536, &value)),
                Err(ApplyError::Op {
                    op: 0,
                    reason: Reason::Kind { id: id(65536) }
                }),
                "{kind} {value}"
            );
            assert_eq!(tree, before);
        }
    }
}

#[test]
fn a_rust_built_text_with_a_focus_ring_fails_create() {
    let props = Props {
        view: ViewDeclarations {
            focus_ring: true,
            ..ViewDeclarations::default()
        }
        .into(),
        ..Props::default()
    };
    assert_eq!(
        Tree::new().apply(Batch {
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
