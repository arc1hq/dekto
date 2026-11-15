//! The View-only `layer` prop: strict decoding, root-only attachment and the change flag.
#![cfg(feature = "serde")]
// Test assertions and fixture construction intentionally fail at invalid values.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]
use serde_json::{Value, json};
use tansy_core::{
    ApplyError, Batch, ChangeSet, Kind, Layer, LayerAnimation, ModalLayer, NodeId, Op,
    PROTOCOL_VERSION, Patch, Props, PropsPatch, Reason, Tree,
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

fn modal(animation: LayerAnimation, open: bool) -> Layer {
    Layer::Modal(ModalLayer { animation, open })
}

fn layer_of(tree: &Tree, node: u64) -> Option<Layer> {
    match tree.get(id(node)).unwrap().kind() {
        tansy_core::NodeKind::Element(Kind::View(props)) => props.layer.as_deref().copied(),
        other => unreachable!("not a view: {other:?}"),
    }
}

/// Applies a failing batch and checks the reported op error and a complete rollback.
fn rejects(tree: &mut Tree, ops: Value, op: usize, reason: Reason) {
    let before = tree.clone();
    assert_eq!(apply(tree, ops), Err(ApplyError::Op { op, reason }));
    assert_eq!(*tree, before);
}

#[test]
fn decode_is_exact_and_defaults_round_trip() {
    for layer in [
        json!(null),
        json!({}),
        json!([]),
        json!("modal"),
        json!({"popover": {}}),
        json!({"modal": {}, "popover": {}}),
        json!({"modal": null}),
        json!({"modal": []}),
        json!({"modal": ["fade", true]}),
        json!({"modal": {"animation": "spin"}}),
        json!({"modal": {"animation": null}}),
        json!({"modal": {"open": "yes"}}),
        json!({"modal": {"open": null}}),
        json!({"modal": {"extra": true}}),
    ] {
        assert!(
            serde_json::from_value::<Layer>(layer.clone()).is_err(),
            "{layer}"
        );
        assert!(
            serde_json::from_value::<Props>(json!({"layer": layer})).is_err(),
            "{layer}"
        );
        assert!(
            serde_json::from_value::<PropsPatch>(json!({"layer": {"set": layer}})).is_err(),
            "{layer}"
        );
    }
    let defaults: Layer = serde_json::from_value(json!({"modal": {}})).unwrap();
    assert_eq!(defaults, modal(LayerAnimation::None, true));
    assert_eq!(
        serde_json::to_value(defaults).unwrap(),
        json!({"modal": {"animation": "none", "open": true}})
    );
    for (animation, value) in [
        ("none", LayerAnimation::None),
        ("fade", LayerAnimation::Fade),
        ("slide", LayerAnimation::Slide),
    ] {
        let wire = json!({"modal": {"animation": animation, "open": false}});
        let layer: Layer = serde_json::from_value(wire.clone()).unwrap();
        assert_eq!(layer, modal(value, false));
        assert_eq!(serde_json::to_value(layer).unwrap(), wire);
    }
    // Absent, keep and a patch round trip; only set and reset allocate.
    let keep: PropsPatch = serde_json::from_value(json!({"layer": "keep"})).unwrap();
    assert_eq!(keep.layer, None);
    let reset: PropsPatch = serde_json::from_value(json!({"layer": "reset"})).unwrap();
    assert_eq!(reset.layer.as_deref(), Some(&Patch::Reset));
    let set: PropsPatch = serde_json::from_value(json!({"layer": {"set": {"modal": {}}}})).unwrap();
    assert_eq!(
        set.layer.as_deref(),
        Some(&Patch::Set(modal(LayerAnimation::None, true)))
    );
    let encoded = serde_json::to_value(&set).unwrap();
    assert_eq!(serde_json::from_value::<PropsPatch>(encoded).unwrap(), set);
}

#[test]
fn text_has_no_layer_field_and_cannot_serialize_one() {
    assert!(serde_json::from_value::<Kind>(json!({"text": {"layer": {"modal": {}}}})).is_err());
    let text = Kind::Text(Props {
        view: modal(LayerAnimation::None, true).into(),
        ..Props::default()
    });
    assert!(serde_json::to_value(text).is_err());
}

/// Every kind with props except View, each carrying a layer.
fn layered_non_views() -> Vec<Kind> {
    [
        json!({"text": {}}),
        json!({"text_input": {}}),
        json!({"image": {"source": {"request": 1, "value": {"bundle": "a.png"}}}}),
        json!({"activity_indicator": {}}),
        json!({"slider": {}}),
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
        props.layer = Some(Box::new(modal(LayerAnimation::Fade, true)));
        kind
    })
    .collect()
}

#[test]
fn a_layer_on_any_other_kind_fails_create_with_kind_and_rolls_back() {
    let mut tree = Tree::new();
    tree.add_root(id(0)).unwrap();
    for kind in layered_non_views() {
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
fn a_layer_patch_on_any_other_kind_fails_with_kind() {
    let mut tree = Tree::new();
    tree.add_root(id(0)).unwrap();
    let kinds = [
        json!({"text": {}}),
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
        for value in [json!({"set": {"modal": {}}}), json!("reset")] {
            rejects(
                &mut tree,
                json!([first, {"op": "patch", "id": node, "props": {"layer": value}}]),
                1,
                Reason::Kind { id: id(node) },
            );
        }
        if kind.get("raw").is_none() {
            // Explicit keep names no View-only change, so it is accepted everywhere.
            apply(
                &mut tree,
                json!([{"op": "patch", "id": node, "props": {"layer": "keep"}}]),
            )
            .unwrap();
        }
    }
    rejects(
        &mut tree,
        json!([{"op": "patch", "id": 0, "props": {"layer": "reset"}}]),
        0,
        Reason::Kind { id: id(0) },
    );
}

#[test]
fn layer_views_attach_only_under_roots() {
    let mut tree = Tree::new();
    tree.add_root(id(0)).unwrap();
    // Detached creation is legal, with or without children.
    apply(
        &mut tree,
        json!([
            {"op": "create", "id": 65536, "kind": {"view": {"layer": {"modal": {}}}}},
            {"op": "create", "id": 65537, "kind": {"view": {}}},
            {"op": "create", "id": 65538, "kind": {"view": {}}},
            {"op": "append", "parent": 65536, "child": 65538},
        ]),
    )
    .unwrap();
    for ops in [
        json!([
            {"op": "patch", "id": 65537, "props": {"hidden": {"set": true}}},
            {"op": "append", "parent": 65537, "child": 65536},
        ]),
        json!([
            {"op": "patch", "id": 65537, "props": {"hidden": {"set": true}}},
            {"op": "append", "parent": 65538, "child": 65536},
        ]),
    ] {
        let parent = ops[1]["parent"].as_u64().unwrap();
        rejects(
            &mut tree,
            ops,
            1,
            Reason::ChildKind {
                parent: id(parent),
                child: id(65536),
            },
        );
    }
    apply(
        &mut tree,
        json!([
            {"op": "append", "parent": 0, "child": 65537},
            {"op": "insert", "parent": 0, "child": 65536, "before": 65537},
        ]),
    )
    .unwrap();
    let root: Vec<_> = tree
        .get(id(0))
        .unwrap()
        .children()
        .map(tansy_core::NodeRef::id)
        .collect();
    assert_eq!(root, [id(65536), id(65537)]);
    // A layer View under a root may not move under its sibling either.
    rejects(
        &mut tree,
        json!([
            {"op": "remove", "parent": 0, "child": 65536},
            {"op": "insert", "parent": 65537, "child": 65536, "before": 65536},
        ]),
        1,
        Reason::ChildKind {
            parent: id(65537),
            child: id(65536),
        },
    );
}

#[test]
fn setting_a_layer_under_a_non_root_reports_the_current_parent() {
    let mut tree = Tree::new();
    tree.add_root(id(0)).unwrap();
    apply(
        &mut tree,
        json!([
            {"op": "create", "id": 65536, "kind": {"view": {}}},
            {"op": "create", "id": 65537, "kind": {"view": {}}},
            {"op": "create", "id": 65538, "kind": {"view": {}}},
            {"op": "append", "parent": 0, "child": 65536},
            {"op": "append", "parent": 65536, "child": 65537},
            {"op": "append", "parent": 65537, "child": 65538},
        ]),
    )
    .unwrap();
    for (node, parent) in [(65537, 65536), (65538, 65537)] {
        rejects(
            &mut tree,
            json!([
                {"op": "patch", "id": 65536, "props": {"hidden": {"set": true}}},
                {"op": "patch", "id": node, "props": {"layer": {"set": {"modal": {}}}}},
            ]),
            1,
            Reason::ChildKind {
                parent: id(parent),
                child: id(node),
            },
        );
    }
    // Under a root, and detached, the same patch is legal; reset is legal anywhere.
    apply(
        &mut tree,
        json!([
            {"op": "patch", "id": 65536, "props": {"layer": {"set": {"modal": {}}}}},
            {"op": "patch", "id": 65538, "props": {"layer": "reset"}},
            {"op": "remove", "parent": 65537, "child": 65538},
            {"op": "patch", "id": 65538, "props": {"layer": {"set": {"modal": {}}}}},
        ]),
    )
    .unwrap();
    assert_eq!(
        layer_of(&tree, 65536),
        Some(modal(LayerAnimation::None, true))
    );
    assert_eq!(
        layer_of(&tree, 65538),
        Some(modal(LayerAnimation::None, true))
    );
}

#[test]
fn the_change_flag_is_set_only_on_a_real_change() {
    let mut tree = Tree::new();
    tree.add_root(id(0)).unwrap();
    let created = apply(
        &mut tree,
        json!([
            {"op": "create", "id": 65536, "kind": {"view": {}}},
            {"op": "append", "parent": 0, "child": 65536},
        ]),
    )
    .unwrap();
    assert!(created.live.iter().all(|change| !change.layer()));
    for (value, changed, expected) in [
        (json!("reset"), false, None),
        (
            json!({"set": {"modal": {}}}),
            true,
            Some(modal(LayerAnimation::None, true)),
        ),
        (
            json!("keep"),
            false,
            Some(modal(LayerAnimation::None, true)),
        ),
        (
            json!({"set": {"modal": {"animation": "none", "open": true}}}),
            false,
            Some(modal(LayerAnimation::None, true)),
        ),
        (
            json!({"set": {"modal": {"open": false}}}),
            true,
            Some(modal(LayerAnimation::None, false)),
        ),
        (
            json!({"set": {"modal": {"open": false, "animation": "slide"}}}),
            true,
            Some(modal(LayerAnimation::Slide, false)),
        ),
        (json!("reset"), true, None),
        (json!("reset"), false, None),
    ] {
        let report = apply(
            &mut tree,
            json!([{"op": "patch", "id": 65536, "props": {"layer": value}}]),
        )
        .unwrap();
        assert_eq!(
            report.live.iter().any(|change| change.layer()),
            changed,
            "{value}"
        );
        // A layer edit touches no other flag.
        assert_eq!(report.live.is_empty(), !changed, "{value}");
        assert_eq!(layer_of(&tree, 65536), expected, "{value}");
    }
    // Setting and reverting in one batch is no net change.
    let report = apply(
        &mut tree,
        json!([
            {"op": "patch", "id": 65536, "props": {"layer": {"set": {"modal": {}}}}},
            {"op": "patch", "id": 65536, "props": {"layer": "reset"}},
        ]),
    )
    .unwrap();
    assert!(report.live.iter().all(|change| !change.layer()));
}

#[test]
fn popover_defaults_round_trip_and_each_field_marks_only_real_changes() {
    let declaration = json!({"popover": {"anchor": {"node": 9_007_199_254_740_991_u64}}});
    let defaults = json!({"popover": {
        "anchor": {"node": 9_007_199_254_740_991_u64},
        "side": "bottom",
        "align": "start",
        "offset": 0.0,
        "match_width": false,
        "navigation": "tab"
    }});
    let layer: Layer = serde_json::from_value(declaration.clone()).unwrap();
    assert_eq!(serde_json::to_value(layer).unwrap(), defaults);
    let mut tree = Tree::new();
    tree.add_root(id(0)).unwrap();
    apply(
        &mut tree,
        json!([
            {"op": "create", "id": 65536, "kind": {"view": {"layer": declaration}}},
            {"op": "append", "parent": 0, "child": 65536}
        ]),
    )
    .unwrap();
    let mut previous = defaults;
    for (field, value) in [
        ("anchor", json!({"point": [-1.5, 2.25]})),
        ("side", json!("right")),
        ("align", json!("end")),
        ("offset", json!(2.5)),
        ("match_width", json!(true)),
        ("navigation", json!("menu")),
    ] {
        let mut next = previous.clone();
        next["popover"][field] = value;
        for (value, changed) in [(&previous, false), (&next, true), (&next, false)] {
            let changes = apply(
                &mut tree,
                json!([{"op": "patch", "id": 65536, "props": {"layer": {"set": value}}}]),
            )
            .unwrap();
            assert_eq!(
                changes.live.iter().any(|change| change.layer()),
                changed,
                "{value}"
            );
            let stored = layer_of(&tree, 65536).unwrap();
            assert_eq!(serde_json::to_value(stored).unwrap(), *value);
        }
        previous = next;
    }
}

#[test]
fn popover_placement_errors_roll_back_attach_and_patch_batches() {
    let mut tree = Tree::new();
    tree.add_root(id(0)).unwrap();
    let declaration = json!({"popover": {"anchor": {"node": 65538}}});
    apply(
        &mut tree,
        json!([
            {"op": "create", "id": 65536, "kind": {"view": {}}},
            {"op": "create", "id": 65537, "kind": {"view": {}}},
            {"op": "append", "parent": 65536, "child": 65537},
            {"op": "create", "id": 65538, "kind": {"view": {"layer": declaration}}}
        ]),
    )
    .unwrap();
    for failing in [
        json!({"op": "patch", "id": 65537, "props": {"layer": {"set": declaration}}}),
        json!({"op": "append", "parent": 65536, "child": 65538}),
        json!({"op": "insert", "parent": 65536, "child": 65538, "before": 65537}),
    ] {
        let child = failing
            .get("child")
            .or_else(|| failing.get("id"))
            .unwrap()
            .as_u64()
            .unwrap();
        rejects(
            &mut tree,
            json!([
                {"op": "patch", "id": 65536, "props": {"hidden": {"set": true}}}, failing
            ]),
            1,
            Reason::ChildKind {
                parent: id(65536),
                child: id(child),
            },
        );
    }
    assert!(
        serde_json::from_value::<Kind>(
            json!({"text": {"layer": {"popover": {"anchor": {"node": 0}}}}})
        )
        .is_err()
    );
}

#[test]
fn popover_numeric_construction_rejects_nonfinite_values() {
    for number in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        assert!(tansy_core::Finite::new(number).is_err());
        assert!(tansy_core::NonNegative::new(number).is_err());
    }
}

#[test]
fn popover_keeps_inline_storage_sizes_unchanged() {
    assert_eq!(size_of::<Props>(), 64);
    assert_eq!(size_of::<PropsPatch>(), 120);
    assert_eq!(size_of::<Op>(), 128);
    println!(
        "Props={} PropsPatch={} Op={}",
        size_of::<Props>(),
        size_of::<PropsPatch>(),
        size_of::<Op>()
    );
}

#[test]
fn sheet_defaults_and_variant_changes_are_retained_exactly() {
    use tansy_core::SheetLayer;

    let declaration = json!({"sheet":  {}});
    let decoded: Layer = serde_json::from_value(declaration).unwrap();
    assert_eq!(decoded, Layer::Sheet(SheetLayer::default()));
    assert_eq!(json!(decoded), json!({"sheet":  {"open":  true}}));
    let mut tree = Tree::new();
    tree.add_root(id(0)).unwrap();
    apply(
        &mut tree,
        json!([
            {"op": "create", "id": 65536, "kind": {"view": {"layer": {"modal": {}}}}},
            {"op": "append", "parent": 0, "child": 65536}
        ]),
    )
    .unwrap();
    for (declaration, changed, open) in [
        (json!({"sheet":  {}}), true, true),
        (json!({"sheet":  {"open":  true}}), false, true),
        (json!({"sheet":  {"open":  false}}), true, false),
        (json!({"sheet":  {"open":  false}}), false, false),
    ] {
        let changes = apply(
            &mut tree,
            json!([
                {"op": "patch", "id": 65536, "props": {"layer": {"set": declaration}}}
            ]),
        )
        .unwrap();
        assert_eq!(changes.live.is_empty(), !changed);
        assert_eq!(changes.live.iter().any(|change| change.layer()), changed);
        assert_eq!(
            layer_of(&tree, 65536),
            Some(Layer::Sheet(SheetLayer { open }))
        );
    }
    rejects(
        &mut tree,
        json!([
            {"op": "patch", "id": 65536, "props": {"layer": {"set": {"sheet": {}}}}},
            {"op": "patch", "id": 0, "props": {"layer": {"set": {"sheet": {}}}}}
        ]),
        1,
        Reason::Kind { id: id(0) },
    );
}

#[test]
fn rust_built_sheet_on_non_views_fails_kind_and_rolls_back() {
    for mut kind in layered_non_views() {
        let props = match &mut kind {
            Kind::Text(props) => props,
            Kind::TextInput(input) => &mut input.props,
            Kind::Image(image) => &mut image.props,
            Kind::ActivityIndicator(indicator) => &mut indicator.props,
            Kind::Stepper(stepper) => &mut stepper.props,
            Kind::Slider(slider) => &mut slider.props,
            Kind::View(_) | Kind::Raw(_) => unreachable!("only non-View kinds with props"),
        };
        props.layer = Some(Box::new(Layer::Sheet(tansy_core::SheetLayer::default())));
        let mut tree = Tree::new();
        tree.add_root(id(0)).unwrap();
        let before = tree.clone();
        assert_eq!(
            tree.apply(Batch {
                version: PROTOCOL_VERSION,
                ops: vec![
                    Op::Create {
                        id: id(65536),
                        kind: Kind::View(Props::default()),
                    },
                    Op::Create {
                        id: id(65537),
                        kind,
                    },
                ],
            }),
            Err(ApplyError::Op {
                op: 1,
                reason: Reason::Kind { id: id(65537) },
            })
        );
        assert_eq!(tree, before);
    }
}
