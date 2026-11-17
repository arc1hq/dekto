//! View-only focus-group storage, validation, invalidation and rollback.
#![cfg(feature = "serde")]
// Test assertions and fixture construction intentionally fail at invalid values.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]
use serde_json::{Value, json};
use tansy_core::{
    ApplyError, Batch, ChangeSet, FocusGroup, FocusGroupActivation, FocusGroupOrientation, Kind,
    NodeChange, NodeId, Op, PROTOCOL_VERSION, Patch, Props, PropsPatch, Reason, Tree,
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

fn group_of(tree: &Tree) -> Option<FocusGroup> {
    match tree.get(id(65536)).unwrap().kind() {
        tansy_core::NodeKind::Element(Kind::View(props)) => props.focus_group,
        other => unreachable!("not a view: {other:?}"),
    }
}

#[test]
fn all_configurations_round_trip_and_stay_compact() {
    for orientation in [
        FocusGroupOrientation::Both,
        FocusGroupOrientation::Horizontal,
        FocusGroupOrientation::Vertical,
    ] {
        for wrap in [true, false] {
            for activation in [
                FocusGroupActivation::Manual,
                FocusGroupActivation::Automatic,
            ] {
                let group = FocusGroup::new(orientation, wrap, activation);
                assert_eq!(group.orientation(), orientation);
                assert_eq!(group.wrap(), wrap);
                assert_eq!(group.activation(), activation);
                assert_eq!(
                    serde_json::from_value::<FocusGroup>(json!(group)).unwrap(),
                    group
                );
                let patch = PropsPatch {
                    view: tansy_core::ViewPatch {
                        focus_group: Patch::Set(group),
                        ..tansy_core::ViewPatch::default()
                    }
                    .into(),
                    ..PropsPatch::default()
                };
                assert_eq!(
                    serde_json::from_value::<PropsPatch>(json!(patch)).unwrap(),
                    patch
                );
            }
        }
    }
    // v47 grew the declaration to two bytes for `columns`; Props kept its size.
    assert_eq!(size_of::<Option<FocusGroup>>(), 2);
    assert_eq!(size_of::<Patch<FocusGroup>>(), 2);
    assert_eq!(size_of::<Props>(), 64);
    assert_eq!(size_of::<PropsPatch>(), 120);
    assert_eq!(size_of::<Op>(), 128);
    assert_eq!(size_of::<NodeChange>(), 32);
    assert_eq!(
        serde_json::from_value::<FocusGroup>(json!({})).unwrap(),
        FocusGroup::default()
    );
    println!("DP-7 FocusGroup/Option/Patch 2/2/2; Props 64; PropsPatch 120; Op 128; NodeChange 32");
}

#[test]
fn keep_reset_set_and_rollback() {
    let mut tree = Tree::new();
    tree.add_root(id(0)).unwrap();
    apply(
        &mut tree,
        json!([
            {"op": "create", "id": 65536, "kind": {"view": {}}},
            {"op": "append", "parent": 0, "child": 65536}
        ]),
    )
    .unwrap();
    for (value, changed, expected) in [
        (json!("reset"), false, None),
        (json!({"set": {}}), true, Some(FocusGroup::default())),
        (json!("keep"), false, Some(FocusGroup::default())),
        (
            json!({"set": {"orientation": "both", "wrap": true, "activation": "manual"}}),
            false,
            Some(FocusGroup::default()),
        ),
        (json!("reset"), true, None),
        (json!({"set": {}}), true, Some(FocusGroup::default())),
    ] {
        let report = apply(
            &mut tree,
            json!([{"op": "patch", "id": 65536, "props": {"focus_group": value}}]),
        )
        .unwrap();
        assert_eq!(
            report.live.iter().any(|change| change.focus_group()),
            changed
        );
        assert_eq!(report.live.is_empty(), !changed);
        assert!(report.live.iter().all(|change| !change.style
            && !change.layout_style
            && !change.hidden
            && !change.focusable
            && !change.accessibility));
        assert_eq!(group_of(&tree), expected);
    }
    let before = tree.clone();
    assert!(
        apply(
            &mut tree,
            json!([
                {"op": "patch", "id": 65536, "props": {"focus_group": {"set": {"wrap": false}}}},
                {"op": "patch", "id": 0, "props": {"focus_group": "reset"}}
            ])
        )
        .is_err()
    );
    assert_eq!(tree, before);
    let report = apply(
        &mut tree,
        json!([
            {"op": "patch", "id": 65536, "props": {"focus_group": "reset"}},
            {"op": "patch", "id": 65536, "props": {"focus_group": {"set": {}}}}
        ]),
    )
    .unwrap();
    assert!(report.live.is_empty());
}

/// Every kind with props except View, each carrying a `focus_group`.
fn grouped_non_views() -> Vec<Kind> {
    [
        json!({"text":  {}}),
        json!({"text_input":  {}}),
        json!({"image":  {"source":  {"request":  1, "value":  {"bundle":  "a.png"}}}}),
        json!({"activity_indicator":  {}}),
        json!({"slider":  {}}),
    ]
    .into_iter()
    .map(|wire| {
        let mut kind: Kind = serde_json::from_value(wire).unwrap();
        let props = match &mut kind {
            Kind::Text(props) => props,
            Kind::TextInput(input) => &mut input.props,
            Kind::Image(image) => &mut image.props,
            Kind::ActivityIndicator(indicator) => &mut indicator.props,
            Kind::Stepper(stepper) => &mut stepper.props,
            Kind::Slider(slider) => &mut slider.props,
            Kind::View(_) | Kind::Raw(_) => unreachable!("only non-View kinds with props"),
        };
        props.focus_group = Some(FocusGroup::default());
        kind
    })
    .collect()
}

#[test]
fn a_focus_group_on_any_other_kind_fails_create_with_kind_and_rolls_back() {
    let mut tree = Tree::new();
    tree.add_root(id(0)).unwrap();
    for kind in grouped_non_views() {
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
fn non_view_patches_reject_set_and_reset() {
    let mut tree = Tree::new();
    tree.add_root(id(0)).unwrap();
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
            for update in [json!("reset"), json!({"set": {}})] {
                let before = isolated.clone();
                assert_eq!(
                    apply(
                        &mut isolated,
                        json!([{"op": "patch", "id": target, "props": {"focus_group": update}}])
                    ),
                    Err(ApplyError::Op {
                        op: 0,
                        reason: Reason::Kind { id: id(target) }
                    })
                );
                assert_eq!(isolated, before);
            }
        }
        if kind.get("raw").is_none() {
            apply(
                &mut isolated,
                json!([{"op": "patch", "id": 65536, "props": {"focus_group": "keep"}}]),
            )
            .unwrap();
        }
    }
}

#[test]
fn groups_may_be_nested_under_ordinary_views() {
    let mut tree = Tree::new();
    tree.add_root(id(0)).unwrap();
    apply(
        &mut tree,
        json!([
            {"op":  "create", "id":  65536, "kind":  {"view":  {"focus_group":  {}}}},
            {"op":  "create", "id":  65537, "kind":  {"view":  {"focus_group":  {}}}},
            {"op":  "append", "parent":  0, "child":  65536},
            {"op":  "append", "parent":  65536, "child":  65537},
            {"op":  "patch", "id":  65537, "props":  {"focus_group":  {"set":  {"wrap":  false}}}}
        ]),
    )
    .unwrap();
    assert_eq!(
        tree.get(id(65537)).unwrap().parent().unwrap().id(),
        id(65536)
    );
}

#[test]
fn packed_declaration_flags_are_independent_and_can_coexist() {
    let mut tree = Tree::new();
    tree.add_root(id(0)).unwrap();
    apply(
        &mut tree,
        json!([
            {"op": "create", "id": 65536, "kind": {"view": {}}},
            {"op": "append", "parent": 0, "child": 65536}
        ]),
    )
    .unwrap();
    for (props, layer_changed, group_changed) in [
        (json!({"layer": {"set": {"modal": {}}}}), true, false),
        (json!({"focus_group": {"set": {}}}), false, true),
        (
            json!({"layer": "reset", "focus_group": "reset"}),
            true,
            true,
        ),
        (
            json!({"layer": "reset", "focus_group": "reset"}),
            false,
            false,
        ),
    ] {
        let changes = apply(
            &mut tree,
            json!([{"op": "patch", "id": 65536, "props": props}]),
        )
        .unwrap();
        assert_eq!(
            changes.live.iter().any(|change| change.layer()),
            layer_changed
        );
        assert_eq!(
            changes.live.iter().any(|change| change.focus_group()),
            group_changed
        );
    }
}
