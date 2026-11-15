//! Text-only selection declarations, atomic validation and compact storage.
#![cfg(feature = "serde")]
// Test assertions and fixture construction intentionally fail at invalid values.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]
use serde_json::{Value, json};
use tansy_core::{
    ApplyError, Batch, ChangeSet, Kind, NodeChange, NodeId, Op, PROTOCOL_VERSION, Patch, Props,
    PropsPatch, Reason, Tree,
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

/// Applies a failing batch and checks the reported op error and a complete rollback.
fn rejects(tree: &mut Tree, ops: Value, op: usize, reason: Reason) {
    let before = tree.clone();
    assert_eq!(apply(tree, ops), Err(ApplyError::Op { op, reason }));
    assert_eq!(*tree, before);
}

fn props_of(tree: &Tree, node: u64) -> Props {
    match tree.get(id(node)).unwrap().kind() {
        tansy_core::NodeKind::Element(Kind::View(props) | Kind::Text(props)) => props.clone(),
        other => unreachable!("not a View or Text: {other:?}"),
    }
}

#[test]
fn the_prop_decodes_on_text_and_is_omitted_when_false() {
    for shape in ["text"] {
        let kind: Kind =
            serde_json::from_value(json!({shape: {"selectable": true, "press": false}})).unwrap();
        let props = match &kind {
            Kind::View(props) | Kind::Text(props) => props,
            other => unreachable!("{other:?}"),
        };
        assert!(props.selectable, "{shape}");
        assert!(!props.press, "{shape}");
        assert_eq!(
            serde_json::to_value(&kind).unwrap()[shape]["selectable"],
            json!(true),
            "{shape}"
        );
        let default: Kind = serde_json::from_value(json!({shape: {"selectable": false}})).unwrap();
        assert!(
            serde_json::to_value(&default).unwrap()[shape]
                .get("selectable")
                .is_none(),
            "{shape}"
        );
        for value in [json!(null), json!(1), json!("true"), json!({}), json!([])] {
            assert!(
                serde_json::from_value::<Kind>(json!({shape: {"selectable": value}})).is_err(),
                "{shape}: {value}"
            );
        }
    }
}

#[test]
fn the_prop_fails_decode_on_every_non_text_kind() {
    for kind in [
        json!({"view": {"selectable": false}}),
        json!({"text_input": {"selectable": false}}),
        json!({"image": {"source": {"request": 1, "value": {"bundle": "a.png"}}, "selectable": true}}),
        json!({"activity_indicator": {"selectable": true}}),
        json!({"slider": {"selectable": true}}),
    ] {
        assert!(
            serde_json::from_value::<Kind>(kind.clone()).is_err(),
            "{kind}"
        );
    }
}

/// Every non-Text kind with props, each carrying selection interest built in Rust.
fn interested_non_text() -> Vec<Kind> {
    [
        json!({"view": {}}),
        json!({"text_input": {}}),
        json!({"image": {"source": {"request": 1, "value": {"bundle": "a.png"}}}}),
        json!({"activity_indicator": {}}),
        json!({"slider": {}}),
    ]
    .into_iter()
    .map(|wire| {
        let mut kind: Kind = serde_json::from_value(wire).unwrap();
        let props = match &mut kind {
            Kind::View(props) => props,
            Kind::TextInput(input) => &mut input.props,
            Kind::Image(image) => &mut image.props,
            Kind::ActivityIndicator(indicator) => &mut indicator.props,
            Kind::Stepper(stepper) => &mut stepper.props,
            Kind::Slider(slider) => &mut slider.props,
            Kind::Text(_) | Kind::Raw(_) => unreachable!("only leaf kinds"),
        };
        props.selectable = true;
        kind
    })
    .collect()
}

#[test]
fn a_rust_built_non_text_with_interest_fails_create_with_kind_and_rolls_back() {
    let mut tree = Tree::new();
    tree.add_root(id(0)).unwrap();
    for kind in interested_non_text() {
        let before = tree.clone();
        let result = tree.apply(Batch {
            version: PROTOCOL_VERSION,
            ops: vec![
                Op::Create {
                    id: id(65536),
                    kind: Kind::View(Props::default()),
                },
                Op::Create {
                    id: id(65537),
                    kind: kind.clone(),
                },
            ],
        });
        assert_eq!(
            result,
            Err(ApplyError::Op {
                op: 1,
                reason: Reason::Kind { id: id(65537) },
            }),
            "{kind:?}"
        );
        assert_eq!(tree, before);
    }
}

#[test]
fn a_patch_on_any_other_kind_fails_with_kind_and_keep_is_accepted() {
    let mut tree = Tree::new();
    tree.add_root(id(0)).unwrap();
    let kinds = [
        json!({"view": {}}),
        json!({"text_input": {}}),
        json!({"image": {"source": {"request": 1, "value": {"bundle": "a.png"}}}}),
        json!({"activity_indicator": {}}),
        json!({"slider": {}}),
        json!({"raw": "x"}),
    ];
    for (offset, kind) in (0..).zip(kinds) {
        let node = 65536 + offset;
        apply(
            &mut tree,
            json!([{"op": "create", "id": node, "kind": kind}]),
        )
        .unwrap();
        // An accepted first op that the rollback must undo.
        let first = if kind.get("raw").is_some() {
            json!({"op": "text", "id": node, "text": "y"})
        } else {
            json!({"op": "patch", "id": node, "props": {"hidden": {"set": true}}})
        };
        for value in [json!({"set": true}), json!({"set": false}), json!("reset")] {
            rejects(
                &mut tree,
                json!([first, {"op": "patch", "id": node, "props": {"selectable": value}}]),
                1,
                Reason::Kind { id: id(node) },
            );
        }
        if kind.get("raw").is_none() {
            apply(
                &mut tree,
                json!([{"op": "patch", "id": node, "props": {"selectable": "keep"}}]),
            )
            .unwrap();
        }
    }
    rejects(
        &mut tree,
        json!([{"op": "patch", "id": 0, "props": {"selectable": {"set": true}}}]),
        0,
        Reason::Kind { id: id(0) },
    );
}

#[test]
fn patch_decode_is_exact() {
    for value in [
        json!(null),
        json!(true),
        json!("set"),
        json!("Keep"),
        json!({}),
        json!({"set": null}),
        json!({"set": 1}),
        json!({"set": true, "extra": 1}),
        json!([]),
    ] {
        assert!(
            serde_json::from_value::<PropsPatch>(json!({"selectable": value})).is_err(),
            "{value}"
        );
    }
    let patch: PropsPatch = serde_json::from_value(json!({"selectable": {"set": true}})).unwrap();
    assert_eq!(patch.selectable, Patch::Set(true));
    assert_eq!(patch.press, Patch::Keep);
}

#[test]
fn keep_reset_and_set_patch_the_prop_and_flag_only_real_changes() {
    for shape in ["text"] {
        let mut tree = Tree::new();
        tree.add_root(id(0)).unwrap();
        apply(
            &mut tree,
            json!([
                {"op": "create", "id": 65536, "kind": {shape: {}}},
                {"op": "append", "parent": 0, "child": 65536},
            ]),
        )
        .unwrap();
        for (value, changed, expected) in [
            (json!("reset"), false, false),
            (json!({"set": false}), false, false),
            (json!({"set": true}), true, true),
            (json!("keep"), false, true),
            (json!({"set": true}), false, true),
            (json!("reset"), true, false),
            (json!({"set": true}), true, true),
            (json!({"set": false}), true, false),
        ] {
            let report = apply(
                &mut tree,
                json!([{"op": "patch", "id": 65536, "props": {"selectable": value}}]),
            )
            .unwrap();
            assert_eq!(
                report.live.iter().any(|change| change.press),
                changed,
                "{shape}: {value}"
            );
            // Only selection interest moves; style and accessibility remain unchanged.
            assert!(
                report.live.iter().all(|change| !change.style
                    && !change.hidden
                    && !change.focusable
                    && !change.accessibility
                    && !change.layer()),
                "{shape}: {value}"
            );
            assert_eq!(report.live.is_empty(), !changed, "{shape}: {value}");
            let props = props_of(&tree, 65536);
            assert_eq!(props.selectable, expected, "{shape}: {value}");
            assert!(!props.press, "{shape}: {value}");
        }
        // Setting and reverting in one batch is no net change.
        let report = apply(
            &mut tree,
            json!([
                {"op": "patch", "id": 65536, "props": {"selectable": {"set": true}}},
                {"op": "patch", "id": 65536, "props": {"selectable": "reset"}},
            ]),
        )
        .unwrap();
        assert!(report.live.iter().all(|change| !change.press), "{shape}");
    }
}

#[test]
fn inline_spans_carry_the_prop() {
    let mut tree = Tree::new();
    tree.add_root(id(0)).unwrap();
    apply(
        &mut tree,
        json!([
            {"op": "create", "id": 65536, "kind": {"text": {}}},
            {"op": "create", "id": 65537, "kind": {"text": {"selectable": true}}},
            {"op": "create", "id": 65538, "kind": {"raw": "span"}},
            {"op": "append", "parent": 65537, "child": 65538},
            {"op": "append", "parent": 65536, "child": 65537},
            {"op": "append", "parent": 0, "child": 65536},
        ]),
    )
    .unwrap();
    assert!(props_of(&tree, 65537).selectable);
    let report = apply(
        &mut tree,
        json!([{"op": "patch", "id": 65537, "props": {"selectable": "reset"}}]),
    )
    .unwrap();
    assert!(
        report
            .live
            .iter()
            .any(|change| change.id == id(65537) && change.press)
    );
    assert!(!props_of(&tree, 65537).selectable);
}

#[test]
fn storage_caps_remain_unchanged() {
    assert_eq!(size_of::<Props>(), 64);
    assert_eq!(size_of::<PropsPatch>(), 120);
    assert_eq!(size_of::<Op>(), 128);
    assert_eq!(size_of::<NodeChange>(), 32);
    println!(
        "SEL-S1 Props {} PropsPatch {} Op {} NodeChange {}",
        size_of::<Props>(),
        size_of::<PropsPatch>(),
        size_of::<Op>(),
        size_of::<NodeChange>()
    );
}

#[test]
fn text_and_patch_round_trip() {
    let kind: Kind = serde_json::from_value(json!({"text":{"selectable":true}})).unwrap();
    assert_eq!(
        serde_json::from_value::<Kind>(serde_json::to_value(&kind).unwrap()).unwrap(),
        kind
    );
    for update in [
        Patch::Keep,
        Patch::Reset,
        Patch::Set(true),
        Patch::Set(false),
    ] {
        let patch = PropsPatch {
            selectable: update,
            ..PropsPatch::default()
        };
        assert_eq!(
            serde_json::from_value::<PropsPatch>(serde_json::to_value(&patch).unwrap()).unwrap(),
            patch
        );
    }
}
