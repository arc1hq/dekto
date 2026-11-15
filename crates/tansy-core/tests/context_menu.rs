//! The View-and-Text `context_menu` prop, the `context_menu` event and the two
//! menu-item roles (protocol v24).
#![cfg(feature = "serde")]
// Test assertions and fixture construction intentionally fail at invalid values.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]
use serde_json::{Value, json};
use tansy_core::{
    AccessibilityRole, ApplyError, Batch, ChangeSet, Delivery, Event, EventKind, Finite, Kind,
    MAX_MAGNITUDE, NodeId, Op, PROTOCOL_VERSION, Patch, Priority, Props, PropsPatch, Reason, Tree,
    WindowPoint,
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

fn point(x: f64, y: f64) -> WindowPoint {
    WindowPoint {
        x: Finite::new(x).unwrap(),
        y: Finite::new(y).unwrap(),
    }
}

fn event_wire(x: &Value, y: &Value) -> Value {
    json!({"node": 65536, "kind": "context_menu", "x": x, "y": y, "priority": "discrete"})
}

#[test]
fn the_prop_decodes_on_view_and_text_and_is_omitted_when_false() {
    for shape in ["view", "text"] {
        let kind: Kind =
            serde_json::from_value(json!({shape: {"context_menu": true, "press": false}})).unwrap();
        let props = match &kind {
            Kind::View(props) | Kind::Text(props) => props,
            other => unreachable!("{other:?}"),
        };
        assert!(props.context_menu, "{shape}");
        assert!(!props.press, "{shape}");
        assert_eq!(
            serde_json::to_value(&kind).unwrap()[shape]["context_menu"],
            json!(true),
            "{shape}"
        );
        let default: Kind = serde_json::from_value(json!({shape: {}})).unwrap();
        assert!(
            serde_json::to_value(&default).unwrap()[shape]
                .get("context_menu")
                .is_none(),
            "{shape}"
        );
        for value in [json!(null), json!(1), json!("true"), json!({}), json!([])] {
            assert!(
                serde_json::from_value::<Kind>(json!({shape: {"context_menu": value}})).is_err(),
                "{shape}: {value}"
            );
        }
    }
}

#[test]
fn the_prop_fails_decode_on_every_leaf_kind() {
    for kind in [
        json!({"text_input": {"context_menu": false}}),
        json!({"image": {"source": {"request": 1, "value": {"bundle": "a.png"}}, "context_menu": true}}),
        json!({"activity_indicator": {"context_menu": true}}),
        json!({"slider": {"context_menu": true}}),
    ] {
        assert!(
            serde_json::from_value::<Kind>(kind.clone()).is_err(),
            "{kind}"
        );
    }
}

/// Every leaf kind with props, each carrying context-menu interest built in Rust.
fn interested_leaves() -> Vec<Kind> {
    [
        json!({"text_input": {}}),
        json!({"image": {"source": {"request": 1, "value": {"bundle": "a.png"}}}}),
        json!({"activity_indicator": {}}),
        json!({"slider": {}}),
    ]
    .into_iter()
    .map(|wire| {
        let mut kind: Kind = serde_json::from_value(wire).unwrap();
        let props = match &mut kind {
            Kind::TextInput(input) => &mut input.props,
            Kind::Image(image) => &mut image.props,
            Kind::ActivityIndicator(indicator) => &mut indicator.props,
            Kind::Stepper(stepper) => &mut stepper.props,
            Kind::Slider(slider) => &mut slider.props,
            Kind::View(_) | Kind::Text(_) | Kind::Raw(_) => unreachable!("only leaf kinds"),
        };
        props.context_menu = true;
        kind
    })
    .collect()
}

#[test]
fn a_rust_built_leaf_with_interest_fails_create_with_kind_and_rolls_back() {
    let mut tree = Tree::new();
    tree.add_root(id(0)).unwrap();
    for kind in interested_leaves() {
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
                json!([first, {"op": "patch", "id": node, "props": {"context_menu": value}}]),
                1,
                Reason::Kind { id: id(node) },
            );
        }
        if kind.get("raw").is_none() {
            apply(
                &mut tree,
                json!([{"op": "patch", "id": node, "props": {"context_menu": "keep"}}]),
            )
            .unwrap();
        }
    }
    rejects(
        &mut tree,
        json!([{"op": "patch", "id": 0, "props": {"context_menu": {"set": true}}}]),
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
            serde_json::from_value::<PropsPatch>(json!({"context_menu": value})).is_err(),
            "{value}"
        );
    }
    let patch: PropsPatch = serde_json::from_value(json!({"context_menu": {"set": true}})).unwrap();
    assert_eq!(patch.context_menu, Patch::Set(true));
    assert_eq!(patch.press, Patch::Keep);
}

#[test]
fn keep_reset_and_set_patch_the_prop_and_flag_only_real_changes() {
    for shape in ["view", "text"] {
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
                json!([{"op": "patch", "id": 65536, "props": {"context_menu": value}}]),
            )
            .unwrap();
            assert_eq!(
                report.live.iter().any(|change| change.press),
                changed,
                "{shape}: {value}"
            );
            // Only the interest flag moves: a context-menu edit touches nothing else.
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
            assert_eq!(props.context_menu, expected, "{shape}: {value}");
            assert!(!props.press, "{shape}: {value}");
        }
        // Setting and reverting in one batch is no net change.
        let report = apply(
            &mut tree,
            json!([
                {"op": "patch", "id": 65536, "props": {"context_menu": {"set": true}}},
                {"op": "patch", "id": 65536, "props": {"context_menu": "reset"}},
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
            {"op": "create", "id": 65537, "kind": {"text": {"context_menu": true}}},
            {"op": "create", "id": 65538, "kind": {"raw": "span"}},
            {"op": "append", "parent": 65537, "child": 65538},
            {"op": "append", "parent": 65536, "child": 65537},
            {"op": "append", "parent": 0, "child": 65536},
        ]),
    )
    .unwrap();
    assert!(props_of(&tree, 65537).context_menu);
    let report = apply(
        &mut tree,
        json!([{"op": "patch", "id": 65537, "props": {"context_menu": "reset"}}]),
    )
    .unwrap();
    assert!(
        report
            .live
            .iter()
            .any(|change| change.id == id(65537) && change.press)
    );
    assert!(!props_of(&tree, 65537).context_menu);
}

#[test]
fn the_event_is_ordered_discrete_and_round_trips() {
    let kind = EventKind::ContextMenu(point(120.5, 44.0));
    assert_eq!(kind.priority(), Priority::Discrete);
    assert_eq!(kind.delivery(), Delivery::Ordered);
    assert_eq!(kind.payload_bytes(), 0);
    let event = Event {
        node: id(65536),
        kind,
    };
    let wire = serde_json::to_value(&event).unwrap();
    assert_eq!(
        wire,
        json!({"node": 65536, "kind": "context_menu", "x": 120.5, "y": 44.0, "priority": "discrete"})
    );
    assert_eq!(serde_json::from_value::<Event>(wire).unwrap(), event);
    // Integral JSON numbers decode to the same coordinates.
    assert_eq!(
        serde_json::from_value::<Event>(event_wire(&json!(120.5), &json!(44))).unwrap(),
        event
    );
    for bound in [MAX_MAGNITUDE, -MAX_MAGNITUDE, 0.0, -0.0] {
        let decoded = serde_json::from_value::<Event>(event_wire(&json!(bound), &json!(bound)));
        assert_eq!(
            decoded.unwrap().kind,
            EventKind::ContextMenu(point(bound, bound)),
            "{bound}"
        );
    }
}

#[test]
fn the_event_rejects_missing_extra_null_unbounded_and_mistyped_coordinates() {
    let over = MAX_MAGNITUDE + 1.0;
    let valid = json!(1.5);
    let mut cases = Vec::new();
    for bad in [
        json!(null),
        json!(over),
        json!(-over),
        json!(1e300),
        json!("1"),
        json!(true),
        json!([1]),
        json!({}),
        // `json!` has no NaN; serde_json turns it into null, which must fail too.
        json!(f64::NAN),
    ] {
        cases.push(event_wire(&bad, &valid));
        cases.push(event_wire(&valid, &bad));
    }
    cases.extend([
        json!({"node": 65536, "kind": "context_menu", "y": 1.5, "priority": "discrete"}),
        json!({"node": 65536, "kind": "context_menu", "x": 1.5, "priority": "discrete"}),
        json!({"node": 65536, "kind": "context_menu", "priority": "discrete"}),
        json!({"node": 65536, "kind": "context_menu", "x": 1.5, "y": 1.5}),
        json!({"node": 65536, "kind": "context_menu", "x": 1.5, "y": 1.5, "z": 0, "priority": "discrete"}),
        json!({"node": 65536, "kind": "context_menu", "x": 1.5, "y": 1.5, "button": "secondary", "priority": "discrete"}),
        json!({"node": 65536, "kind": "context_menu", "x": 1.5, "y": 1.5, "priority": "default"}),
        json!({"node": 65536, "kind": "context_menu", "x": 1.5, "y": 1.5, "priority": "continuous"}),
        json!({"node": 65536, "kind": "context_menu", "x": 1.5, "y": 1.5, "priority": null}),
        json!({"node": 65536, "kind": "contextmenu", "x": 1.5, "y": 1.5, "priority": "discrete"}),
        json!({"node": 65536, "kind": "context_menu", "point": [1.5, 1.5], "priority": "discrete"}),
    ]);
    for wire in cases {
        assert!(
            serde_json::from_value::<Event>(wire.clone()).is_err(),
            "{wire}"
        );
    }
    for value in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, over, -over] {
        assert!(Finite::new(value).is_err(), "{value}");
    }
}

#[test]
fn menu_item_roles_decode_by_exact_name_with_checked_state() {
    for (name, role) in [
        ("menuitemcheckbox", AccessibilityRole::MenuItemCheckBox),
        ("menuitemradio", AccessibilityRole::MenuItemRadio),
    ] {
        assert_eq!(
            serde_json::from_value::<AccessibilityRole>(json!(name)).unwrap(),
            role
        );
        assert_eq!(serde_json::to_value(role).unwrap(), json!(name));
        let kind: Kind = serde_json::from_value(json!({"view": {
            "accessibility": {"role": name, "state": {"checked": true}}
        }}))
        .unwrap();
        let Kind::View(props) = kind else {
            unreachable!("decoded a view");
        };
        let declaration = props.accessibility.unwrap();
        assert_eq!(declaration.role, Some(role));
        assert_eq!(declaration.state.checked, Some(tansy_core::Checked::True));
    }
    for name in [
        "menuItemCheckbox",
        "MenuItemRadio",
        "menuitem_checkbox",
        "menuitem-radio",
        "menuitemcheck",
    ] {
        assert!(
            serde_json::from_value::<AccessibilityRole>(json!(name)).is_err(),
            "{name}"
        );
    }
}

#[test]
fn inline_storage_sizes_are_unchanged() {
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
