//! Protocol v52: the View-only `focus_entry` position, its decoding, change reporting,
//! kind checks and rollback.
#![cfg(feature = "serde")]
// Test assertions and fixture construction intentionally fail at invalid values.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]
use serde_json::{Value, json};
use tansy_core::{
    ApplyError, Batch, ChangeSet, Kind, NodeId, Op, PROTOCOL_VERSION, Props, PropsPatch, Reason,
    Tree, ViewDeclarations,
};

fn id(value: u64) -> NodeId {
    NodeId::new(value).unwrap()
}

fn batch(ops: Value) -> Batch {
    let mut object = serde_json::Map::new();
    object.insert("version".into(), json!(PROTOCOL_VERSION));
    object.insert("ops".into(), ops);
    serde_json::from_value(Value::Object(object)).unwrap()
}

fn apply(tree: &mut Tree, ops: Value) -> Result<ChangeSet, ApplyError> {
    tree.apply(batch(ops))
}

fn entry_of(tree: &Tree) -> Option<u32> {
    match tree.get(id(65536)).unwrap().kind() {
        tansy_core::NodeKind::Element(Kind::View(props)) => props.focus_entry,
        other => unreachable!("not a view: {other:?}"),
    }
}

/// A seven-column grid group with entry position 2 and one child.
fn mounted() -> Tree {
    let mut tree = Tree::new();
    tree.add_root(id(0)).unwrap();
    apply(
        &mut tree,
        json!([
            {"op": "create", "id": 65536, "kind": {"view": {"focus_group": {"columns": 7}, "focus_entry": 2}}},
            {"op": "create", "id": 65537, "kind": {"view": {}}},
            {"op": "append", "parent": 0, "child": 65536},
            {"op": "append", "parent": 65536, "child": 65537}
        ]),
    )
    .unwrap();
    tree
}

/// Exactly one live change, on the group, with the focus-group bit and no other flag.
fn only_group_flag(changes: &ChangeSet) -> bool {
    let [change] = changes.live.as_slice() else {
        return false;
    };
    let others = [
        change.created,
        change.style,
        change.layout_style,
        change.hover_style,
        change.focus_style,
        change.pressed_style,
        change.press,
        change.focusable,
        change.hidden,
        change.scroll,
        change.list,
        change.list_rows,
        change.input,
        change.image,
        change.indicator,
        change.slider,
        change.accessibility,
        change.tooltip,
        change.text,
        change.parent,
        change.children,
        change.input_reply.is_some(),
        change.slider_reply.is_some(),
        change.layer(),
        change.drop_style(),
        change.selected_style(),
        change.split(),
        change.selection(),
    ];
    change.id == id(65536) && change.focus_group() && !others.contains(&true)
}

#[test]
fn keep_reset_set_report_only_the_group_flag_and_equal_values_report_nothing() {
    let mut tree = mounted();
    assert_eq!(entry_of(&tree), Some(2));
    let set = |value: Value| json!([{"op": "patch", "id": 65536, "props": {"focus_entry": value}}]);
    // A real change reports the shared focus-group bit and nothing else: no layout,
    // style, paint or accessibility flag.
    let changes = apply(&mut tree, set(json!({"set": 9}))).unwrap();
    assert!(only_group_flag(&changes), "{:?}", changes.live);
    assert_eq!(entry_of(&tree), Some(9));
    // Equal sets, keep and a net-zero batch report nothing.
    for ops in [
        set(json!({"set": 9})),
        set(json!("keep")),
        json!([
            {"op": "patch", "id": 65536, "props": {"focus_entry": {"set": 0}}},
            {"op": "patch", "id": 65536, "props": {"focus_entry": {"set": 9}}}
        ]),
    ] {
        assert!(apply(&mut tree, ops).unwrap().live.is_empty());
        assert_eq!(entry_of(&tree), Some(9));
    }
    let changes = apply(&mut tree, set(json!({"set": u32::MAX}))).unwrap();
    assert!(only_group_flag(&changes));
    let changes = apply(&mut tree, set(json!("reset"))).unwrap();
    assert!(only_group_flag(&changes));
    assert_eq!(entry_of(&tree), None);
    assert!(
        apply(&mut tree, set(json!("reset")))
            .unwrap()
            .live
            .is_empty()
    );
}

#[test]
fn a_failed_batch_restores_the_entry() {
    let mut tree = mounted();
    let before = tree.clone();
    let result = apply(
        &mut tree,
        json!([
            {"op": "patch", "id": 65536, "props": {"focus_entry": {"set": 5}}},
            {"op": "patch", "id": 65536, "props": {"focus_entry": "reset"}},
            {"op": "patch", "id": 65537, "props": {"focus_entry": {"set": 1}}},
            {"op": "destroy", "id": 70000}
        ]),
    );
    assert!(result.is_err());
    assert_eq!(tree, before);
    assert_eq!(entry_of(&tree), Some(2));
}

#[test]
fn out_of_range_and_wrong_typed_positions_fail_decode() {
    for value in [
        json!(-1),
        json!(4_294_967_296_u64),
        json!(7.5),
        json!("7"),
        Value::Null,
        json!(true),
        json!([1]),
        json!({}),
    ] {
        let create =
            json!([{"op": "create", "id": 65536, "kind": {"view": {"focus_entry": value}}}]);
        let mut object = serde_json::Map::new();
        object.insert("version".into(), json!(PROTOCOL_VERSION));
        object.insert("ops".into(), create);
        assert!(serde_json::from_value::<Batch>(Value::Object(object)).is_err());
        assert!(
            serde_json::from_value::<PropsPatch>(json!({"focus_entry": {"set": value}})).is_err()
        );
    }
    // Patches take keep, reset or set, never a bare value.
    for value in [json!(3), json!("remove"), Value::Null] {
        assert!(serde_json::from_value::<PropsPatch>(json!({"focus_entry": value})).is_err());
    }
    // Text's wire shape has no such key.
    assert!(serde_json::from_value::<Kind>(json!({"text": {"focus_entry": 0}})).is_err());
    // It serializes as written and round-trips.
    let kind: Kind =
        serde_json::from_value(json!({"view": {"focus_entry": 4_294_967_295_u64}})).unwrap();
    assert_eq!(
        serde_json::from_value::<Kind>(json!(kind)).unwrap(),
        kind,
        "{}",
        json!(kind)
    );
}

#[test]
fn other_kinds_reject_the_entry_on_create_and_patch() {
    let mut tree = Tree::new();
    tree.add_root(id(0)).unwrap();
    let before = tree.clone();
    let text = Props {
        view: ViewDeclarations {
            focus_entry: Some(0),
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
                kind: Kind::Text(text),
            }],
        }),
        Err(ApplyError::Op {
            op: 0,
            reason: Reason::Kind { id: id(65536) },
        })
    );
    assert_eq!(tree, before);
    for kind in [
        json!({"text": {}}),
        json!({"text_input": {}}),
        json!({"image": {"source": {"request": 1, "value": {"bundle": "a.png"}}}}),
        json!({"activity_indicator": {}}),
        json!({"slider": {}}),
        json!({"raw": "x"}),
    ] {
        let mut isolated = tree.clone();
        apply(
            &mut isolated,
            json!([{"op": "create", "id": 65536, "kind": kind}]),
        )
        .unwrap();
        for target in [0, 65536] {
            for update in [json!("reset"), json!({"set": 0})] {
                let before = isolated.clone();
                assert_eq!(
                    apply(
                        &mut isolated,
                        json!([{"op": "patch", "id": target, "props": {"focus_entry": update}}])
                    ),
                    Err(ApplyError::Op {
                        op: 0,
                        reason: Reason::Kind { id: id(target) }
                    })
                );
                assert_eq!(isolated, before);
            }
        }
    }
    // A View without a group stores it inertly.
    apply(
        &mut tree,
        json!([{"op": "create", "id": 65536, "kind": {"view": {"focus_entry": 1}}}]),
    )
    .unwrap();
    assert_eq!(entry_of(&tree), Some(1));
}
