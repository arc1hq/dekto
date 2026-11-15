//! The Picker wire of protocol v25: the `combobox` role, the `value` object of the
//! accessibility declaration (decoding, canonical storage, text budgets, rollback and
//! change flags) and the popover's `initial_focus`.
#![cfg(feature = "serde")]
// Tests intentionally panic when construction or application unexpectedly fails.
#![allow(clippy::unwrap_used, clippy::panic)]

use serde_json::{Value, json};
use tansy_core::*;

fn id(value: u64) -> NodeId {
    NodeId::new(value).unwrap()
}

fn batch(ops: Vec<Op>) -> Batch {
    Batch {
        version: PROTOCOL_VERSION,
        ops,
    }
}

fn text(value: &str) -> Option<AccessibilityText> {
    AccessibilityText::new(value.to_owned()).unwrap()
}

/// A combobox-shaped declaration: `label` and the value text, each absent when empty.
fn chosen(label: &str, value: &str) -> Accessibility {
    Accessibility {
        role: Some(AccessibilityRole::ComboBox),
        label: text(label),
        value: text(value).map(AccessibilityValue::text),
        ..Accessibility::default()
    }
}

/// A declaration of only a value text, absent when empty.
fn valued(value: &str) -> Accessibility {
    Accessibility {
        value: text(value).map(AccessibilityValue::text),
        ..Accessibility::default()
    }
}

fn view(node: u64, declaration: Option<Accessibility>) -> Op {
    Op::Create {
        id: id(node),
        kind: Kind::View(Props {
            accessibility: declaration.map(Box::new),
            ..Props::default()
        }),
    }
}

fn set(node: u64, declaration: Accessibility) -> Op {
    Op::Patch {
        id: id(node),
        props: PropsPatch {
            accessibility: Some(Box::new(Patch::Set(declaration))),
            ..PropsPatch::default()
        },
    }
}

fn reset(node: u64) -> Op {
    Op::Patch {
        id: id(node),
        props: PropsPatch {
            accessibility: Some(Box::new(Patch::Reset)),
            ..PropsPatch::default()
        },
    }
}

fn append(node: u64) -> Op {
    Op::Append {
        parent: id(0),
        child: id(node),
    }
}

fn props_of(tree: &Tree, node: u64) -> &Props {
    let NodeKind::Element(kind) = tree.get(id(node)).unwrap().kind() else {
        panic!("root has no props")
    };
    match kind {
        Kind::View(props) | Kind::Text(props) => props,
        Kind::TextInput(input) => &input.props,
        Kind::Image(image) => &image.props,
        Kind::Stepper(stepper) => &stepper.props,
        Kind::Slider(slider) => &slider.props,
        Kind::ActivityIndicator(indicator) => &indicator.props,
        Kind::Raw(_) => panic!("raw has no props"),
    }
}

fn declaration(tree: &Tree, node: u64) -> Option<Accessibility> {
    props_of(tree, node).accessibility.as_deref().cloned()
}

fn decode(value: Value) -> Result<Accessibility, serde_json::Error> {
    serde_json::from_value(value)
}

/// A View, a paragraph, an inline span inside it, a `TextInput` and an Image, all
/// attached under root 0, with ids 65536 to 65540.
fn every_kind() -> Tree {
    let mut tree = Tree::new();
    tree.add_root(id(0)).unwrap();
    let image = Kind::Image(Box::new(ImageProps {
        props: Props::default(),
        source: ImageRequest {
            request: ImageRequestId::new(1).unwrap(),
            value: ImageSource::Bundle("a.png".into()),
        }
        .into(),
        resize_mode: ResizeMode::Contain,
        load_start: false,
        load: false,
        error: false,
    }));
    tree.apply(batch(vec![
        view(65536, None),
        Op::Create {
            id: id(65537),
            kind: Kind::Text(Props::default()),
        },
        Op::Create {
            id: id(65538),
            kind: Kind::Text(Props::default()),
        },
        Op::Create {
            id: id(65539),
            kind: Kind::TextInput(Box::default()),
        },
        Op::Create {
            id: id(65540),
            kind: image,
        },
        Op::Append {
            parent: id(65537),
            child: id(65538),
        },
        append(65536),
        append(65537),
        append(65539),
        append(65540),
    ]))
    .unwrap();
    tree
}

#[test]
fn the_combobox_role_is_lowercase_and_closed() {
    assert_eq!(
        decode(json!({"role": "combobox"})).unwrap().role,
        Some(AccessibilityRole::ComboBox)
    );
    assert_eq!(
        serde_json::to_value(chosen("", "")).unwrap(),
        json!({"role": "combobox"})
    );
    for rejected in [
        "comboBox",
        "ComboBox",
        "combo_box",
        "combo",
        "select",
        "listbox",
    ] {
        assert!(decode(json!({"role": rejected})).is_err(), "{rejected}");
    }
}

#[test]
fn values_decode_round_trip_and_fail_where_labels_fail() {
    for wire in [
        json!({"value": {"text": "Medium"}}),
        json!({"role": "combobox", "label": "Size", "value": {"text": "Medium"}}),
        json!({"value": {"text": "a".repeat(MAX_ACCESSIBILITY_TEXT_BYTES)}}),
        json!({"value": {"text": "😀".repeat(MAX_ACCESSIBILITY_TEXT_BYTES / 4)}}),
    ] {
        let decoded = decode(wire.clone()).unwrap();
        assert_eq!(
            decoded
                .value
                .as_ref()
                .and_then(|value| value.as_text().map(AccessibilityText::as_str)),
            wire.pointer("/value/text").and_then(Value::as_str)
        );
        assert!(!decoded.is_empty());
        assert_eq!(serde_json::to_value(&decoded).unwrap(), wire);
    }
    // Serde output omits an absent value, so older declarations keep their shape.
    assert_eq!(
        serde_json::to_value(chosen("Size", "")).unwrap(),
        json!({"role": "combobox", "label": "Size"})
    );
    // An empty object and an empty text equal absence, alone and beside other fields.
    for empty in [json!({}), json!({"text": ""})] {
        assert!(
            decode(json!({"value": empty})).unwrap().is_empty(),
            "{empty}"
        );
        assert_eq!(
            decode(json!({"role": "combobox", "label": "Size", "value": empty})).unwrap(),
            chosen("Size", "")
        );
    }
    let created: Batch = serde_json::from_value(json!({
        "version": PROTOCOL_VERSION,
        "ops": [{"op": "create", "id": 65536, "kind": {"view": {"accessibility": {"value": {"text": ""}}}}}],
    }))
    .unwrap();
    let [
        Op::Create {
            kind: Kind::View(props),
            ..
        },
    ] = created.ops.as_slice()
    else {
        panic!("{created:?}")
    };
    assert_eq!(props.accessibility, None);
    for rejected in [
        Value::Null,
        json!("Medium"),
        json!(1),
        json!(true),
        json!([]),
        json!([{"text": "Medium"}]),
        json!({"text": null}),
        json!({"text": 1}),
        json!({"text": true}),
        json!({"text": ["Medium"]}),
        json!({"text": {"text": "Medium"}}),
        json!({"text": "a".repeat(MAX_ACCESSIBILITY_TEXT_BYTES + 1)}),
        json!({"text": format!("{}a", "😀".repeat(MAX_ACCESSIBILITY_TEXT_BYTES / 4))}),
        json!({"text": "Medium", "now": 1}),
        json!({"Text": "Medium"}),
    ] {
        assert!(decode(json!({"value": rejected})).is_err(), "{rejected:?}");
    }
    assert!(decode(json!({"Value": {"text": "x"}})).is_err());
}

#[test]
fn a_value_only_declaration_is_stored_on_every_kind() {
    let mut tree = every_kind();
    for node in 65536..=65540 {
        let value = valued("On");
        assert!(!value.is_empty());
        tree.apply(batch(vec![set(node, value.clone())])).unwrap();
        assert_eq!(declaration(&tree, node), Some(value), "{node}");
    }
    assert_eq!(tree.text_bytes(), 10);
    // A Set of only an empty value equals reset.
    tree.apply(batch(vec![set(65536, valued(""))])).unwrap();
    assert_eq!(declaration(&tree, 65536), None);
    assert_eq!(tree.text_bytes(), 8);
}

#[test]
fn values_are_retained_text_until_replaced_reset_or_destroyed() {
    let mut tree = Tree::new();
    tree.add_root(id(0)).unwrap();
    tree.apply(batch(vec![
        view(65536, Some(chosen("Size", "Medium"))),
        append(65536),
    ]))
    .unwrap();
    assert_eq!(tree.text_bytes(), 10);
    tree.apply(batch(vec![set(65536, chosen("Size", "XL"))]))
        .unwrap();
    assert_eq!(tree.text_bytes(), 6);
    tree.apply(batch(vec![set(65536, chosen("Size", ""))]))
        .unwrap();
    assert_eq!(tree.text_bytes(), 4);
    tree.apply(batch(vec![reset(65536)])).unwrap();
    assert_eq!(tree.text_bytes(), 0);
    tree.apply(batch(vec![set(65536, valued("x"))])).unwrap();
    assert_eq!(tree.text_bytes(), 1);
    tree.apply(batch(vec![
        Op::Remove {
            parent: id(0),
            child: id(65536),
        },
        Op::Destroy { id: id(65536) },
    ]))
    .unwrap();
    assert_eq!(tree.text_bytes(), 0);
}

#[test]
fn a_failed_batch_restores_the_old_value_and_budget() {
    let mut tree = Tree::new();
    tree.add_root(id(0)).unwrap();
    tree.apply(batch(vec![view(65536, Some(chosen("", "old")))]))
        .unwrap();
    let before = tree.clone();
    let error = tree.apply(batch(vec![
        set(65536, chosen("", &"n".repeat(MAX_ACCESSIBILITY_TEXT_BYTES))),
        view(65537, Some(valued("created"))),
        // Patching a root fails after both earlier ops changed text accounting.
        reset(0),
    ]));
    assert_eq!(
        error,
        Err(ApplyError::Op {
            op: 2,
            reason: Reason::Kind { id: id(0) }
        })
    );
    assert_eq!(tree, before);
    assert_eq!(tree.text_bytes(), 3);
    assert_eq!(declaration(&tree, 65536), Some(chosen("", "old")));
}

#[test]
fn the_retained_total_counts_values() {
    let mut tree = Tree::new();
    // Fill the retained budget to within three bytes using raw strings.
    let mut ops = Vec::new();
    let mut left = MAX_TOTAL_TEXT_BYTES - 3;
    let mut next = 65536;
    while left > 0 {
        let size = left.min(MAX_TEXT_BYTES);
        left -= size;
        ops.push(Op::Create {
            id: id(next),
            kind: Kind::Raw("r".repeat(size)),
        });
        next += 1;
    }
    tree.apply(batch(ops)).unwrap();
    tree.apply(batch(vec![view(next, Some(valued("abc")))]))
        .unwrap();
    assert_eq!(tree.text_bytes(), MAX_TOTAL_TEXT_BYTES);
    let before = tree.clone();
    for op in [set(next, valued("abcd")), view(next + 1, Some(valued("x")))] {
        assert_eq!(
            tree.apply(batch(vec![op])),
            Err(ApplyError::Op {
                op: 0,
                reason: Reason::Limit {
                    resource: Resource::TotalTextBytes,
                    limit: MAX_TOTAL_TEXT_BYTES,
                    value: MAX_TOTAL_TEXT_BYTES + 1,
                }
            })
        );
        assert_eq!(tree, before);
    }
}

#[test]
fn a_batch_over_the_text_budget_because_of_values_fails_atomically() {
    let longest = "v".repeat(MAX_ACCESSIBILITY_TEXT_BYTES);
    // Creates and one unchanged Set replacement fill the batch budget exactly; the
    // excess byte is a label beside the replacement's value.
    let creates = MAX_BATCH_TEXT_BYTES / MAX_ACCESSIBILITY_TEXT_BYTES - 1;
    let ids = || (0..creates).map(|index| id(65536 + u64::try_from(index).unwrap()));
    for excess in [0, 1] {
        let mut tree = Tree::new();
        tree.add_root(id(0)).unwrap();
        let before = tree.clone();
        let mut ops: Vec<Op> = ids()
            .map(|node| Op::Create {
                id: node,
                kind: Kind::View(Props {
                    accessibility: Some(Box::new(valued(&longest))),
                    ..Props::default()
                }),
            })
            .collect();
        let replacement = Accessibility {
            label: text(&"l".repeat(excess)),
            ..valued(&longest)
        };
        ops.push(set(65536, replacement));
        let result = tree.apply(batch(ops));
        if excess == 0 {
            assert!(result.is_ok(), "{result:?}");
            assert_eq!(tree.text_bytes(), creates * MAX_ACCESSIBILITY_TEXT_BYTES);
            tree.apply(batch(ids().map(|node| Op::Destroy { id: node }).collect()))
                .unwrap();
            assert_eq!(tree.text_bytes(), 0);
        } else {
            assert_eq!(
                result,
                Err(ApplyError::Batch {
                    reason: Reason::Limit {
                        resource: Resource::BatchTextBytes,
                        limit: MAX_BATCH_TEXT_BYTES,
                        value: MAX_BATCH_TEXT_BYTES + 1,
                    }
                })
            );
            assert_eq!(tree, before);
            assert_eq!(tree.text_bytes(), 0);
        }
    }
}

/// Applies `ops` and returns the one reported change for `node`, or `None` if the
/// commit reported nothing. Every reported change must be accessibility-only.
fn change_of(tree: &mut Tree, node: u64, ops: Vec<Op>) -> Option<NodeChange> {
    let changes = tree.apply(batch(ops)).unwrap();
    match changes.live.as_slice() {
        [] => None,
        [change] => {
            assert_eq!(change.id, id(node));
            // The value is not hover state, so it never sets the tooltip flag.
            assert!(change.accessibility && !change.tooltip, "{change:?}");
            assert!(
                !(change.style
                    || change.layout_style
                    || change.hover_style
                    || change.focus_style
                    || change.pressed_style
                    || change.press
                    || change.focusable
                    || change.hidden
                    || change.scroll
                    || change.list
                    || change.input
                    || change.image
                    || change.text
                    || change.layer()
                    || change.parent
                    || change.children
                    || change.created),
                "{change:?}"
            );
            Some(*change)
        }
        more => panic!("{node}: {more:?}"),
    }
}

#[test]
fn only_a_real_value_change_sets_the_accessibility_flag() {
    let mut tree = every_kind();
    for node in 65536..=65540 {
        let mut changed = |ops| change_of(&mut tree, node, ops).is_some();
        assert!(changed(vec![set(node, chosen("Size", "S"))]));
        assert!(changed(vec![set(node, chosen("Size", "M"))]));
        // An identical replacement, built fresh, reports nothing.
        assert!(!changed(vec![set(node, chosen("Size", "M"))]));
        // The flag is net over the batch: a detour that returns reports nothing.
        assert!(!changed(vec![
            set(node, chosen("Size", "L")),
            reset(node),
            set(node, chosen("Size", "M")),
        ]));
        // Removing the value is a change; then an empty value equals the absent one.
        assert!(changed(vec![set(node, chosen("Size", ""))]));
        let empty_object: Accessibility = decode(json!({
            "role": "combobox", "label": "Size", "value": {}
        }))
        .unwrap();
        assert!(!changed(vec![set(node, empty_object)]));
        assert!(changed(vec![reset(node)]));
        assert!(!changed(vec![set(node, valued(""))]));
    }
}

fn popover(fields: &Value) -> Result<Layer, serde_json::Error> {
    let mut popover = json!({"anchor": {"node": 65536}});
    if let (Some(target), Some(extra)) = (popover.as_object_mut(), fields.as_object()) {
        target.extend(extra.clone());
    }
    serde_json::from_value(json!({ "popover": popover }))
}

fn initial_focus(layer: &Layer) -> PopoverInitialFocus {
    let Layer::Popover(popover) = layer else {
        panic!("{layer:?}")
    };
    popover.initial_focus
}

#[test]
fn initial_focus_round_trips_and_defaults_to_first() {
    assert_eq!(PopoverInitialFocus::default(), PopoverInitialFocus::First);
    for (fields, expected) in [
        (json!({}), PopoverInitialFocus::First),
        (
            json!({"initial_focus": "first"}),
            PopoverInitialFocus::First,
        ),
        (
            json!({"navigation": "menu", "initial_focus": "checked"}),
            PopoverInitialFocus::Checked,
        ),
        // Stored without effect on tab navigation: no cross-field rule.
        (
            json!({"navigation": "tab", "initial_focus": "checked"}),
            PopoverInitialFocus::Checked,
        ),
    ] {
        let layer = popover(&fields).unwrap();
        assert_eq!(initial_focus(&layer), expected, "{fields}");
        let encoded = serde_json::to_value(layer).unwrap();
        // Serde omits the default, so pre-v25 snapshots keep their shape.
        assert_eq!(
            encoded.pointer("/popover/initial_focus"),
            (expected == PopoverInitialFocus::Checked)
                .then(|| json!("checked"))
                .as_ref(),
        );
        assert_eq!(serde_json::from_value::<Layer>(encoded).unwrap(), layer);
    }
    for rejected in [
        Value::Null,
        json!(""),
        json!("Checked"),
        json!("FIRST"),
        json!("selected"),
        json!(0),
        json!(true),
        json!(["checked"]),
        json!({}),
    ] {
        assert!(
            popover(&json!({ "initial_focus": rejected })).is_err(),
            "{rejected}"
        );
    }
    assert!(popover(&json!({"initialFocus": "checked"})).is_err());
    assert!(
        serde_json::from_value::<Layer>(json!({"modal": {"initial_focus": "checked"}})).is_err()
    );
}

fn set_layer(node: u64, layer: Layer) -> Op {
    Op::Patch {
        id: id(node),
        props: PropsPatch {
            view: Patch::Set(layer).into(),
            ..PropsPatch::default()
        },
    }
}

#[test]
fn only_a_real_initial_focus_change_sets_the_layer_flag() {
    let menu =
        |focus: &str| popover(&json!({"navigation": "menu", "initial_focus": focus})).unwrap();
    let mut tree = Tree::new();
    tree.add_root(id(0)).unwrap();
    tree.apply(batch(vec![
        view(65536, None),
        Op::Create {
            id: id(65537),
            kind: Kind::View(Props {
                view: menu("first").into(),
                ..Props::default()
            }),
        },
        append(65536),
        append(65537),
    ]))
    .unwrap();
    let mut layer_change = |layer| {
        let changes = tree.apply(batch(vec![set_layer(65537, layer)])).unwrap();
        match changes.live.as_slice() {
            [] => false,
            [change] => {
                assert_eq!(change.id, id(65537));
                change.layer()
            }
            more => panic!("{more:?}"),
        }
    };
    assert!(layer_change(menu("checked")));
    assert!(!layer_change(menu("checked")));
    assert!(layer_change(menu("first")));
    // An absent field is the default, so it equals an explicit "first".
    assert!(!layer_change(
        popover(&json!({"navigation": "menu"})).unwrap()
    ));
    let Some(Layer::Popover(stored)) = props_of(&tree, 65537).layer.as_deref() else {
        panic!("the popover is retained")
    };
    assert_eq!(stored.initial_focus, PopoverInitialFocus::First);
}

#[test]
fn boxed_values_keep_declaration_and_node_records_compact() {
    use std::mem::size_of;
    println!(
        "Option<Box<AccessibilityValue>>={} AccessibilityValue={} Accessibility={} PopoverLayer={} Layer={} Props={} \
         PropsPatch={} Op={} NodeChange={}",
        size_of::<Option<Box<AccessibilityValue>>>(),
        size_of::<AccessibilityValue>(),
        size_of::<Accessibility>(),
        size_of::<PopoverLayer>(),
        size_of::<Layer>(),
        size_of::<Props>(),
        size_of::<PropsPatch>(),
        size_of::<Op>(),
        size_of::<NodeChange>(),
    );
    assert_eq!(size_of::<Option<Box<AccessibilityValue>>>(), 8);
    assert_eq!(size_of::<Accessibility>(), 64);
    // Both declarations are boxed, so neither grows the per-node records.
    assert!(size_of::<Props>() <= 64);
    assert!(size_of::<PropsPatch>() <= 120);
    assert!(size_of::<Op>() <= 128);
    assert_eq!(size_of::<NodeChange>(), 32);
}

#[test]
fn numeric_values_validate_roundtrip_and_canonicalize() {
    for (now, min, max) in [
        (0.0, 0.0, 0.0),
        (0.4, 0.0, 1.0),
        (-2.5, -9_007_199_254_740_991.0, 9_007_199_254_740_991.0),
    ] {
        for text in [None, Some("Summary")] {
            let mut value = json!({"now":now,"min":min,"max":max});
            if let Some(text) = text {
                value
                    .as_object_mut()
                    .unwrap()
                    .insert("text".into(), json!(text));
            }
            let wire = json!({"role":"progressbar","value":value});
            let decoded = decode(wire.clone()).unwrap();
            assert_eq!(decoded.role, Some(AccessibilityRole::ProgressBar));
            assert_eq!(serde_json::to_value(&decoded).unwrap(), wire);
            assert_eq!(decoded.value.as_ref().unwrap().now(), Some(now));
        }
    }
    let zero = AccessibilityValue::new(None, Some(-0.0), Some(-0.0), Some(-0.0))
        .unwrap()
        .unwrap();
    assert!(!zero.now().unwrap().is_sign_negative());
    assert!(!zero.min().unwrap().is_sign_negative());
    assert!(!zero.max().unwrap().is_sign_negative());
    for invalid in [
        json!({"now":0}),
        json!({"min":0}),
        json!({"max":1}),
        json!({"now":0,"min":0}),
        json!({"now":0,"max":1}),
        json!({"min":0,"max":1}),
        json!({"now":2,"min":0,"max":1}),
        json!({"now":0,"min":1,"max":2}),
        json!({"now":0,"min":0,"max":9_007_199_254_740_992.0}),
        json!({"now":null,"min":0,"max":1}),
        json!({"now":"0","min":0,"max":1}),
        json!({"now":false,"min":0,"max":1}),
        json!({"now":[],"min":0,"max":1}),
        json!({"now":0,"min":0,"max":1,"extra":0}),
    ] {
        assert!(decode(json!({"value":invalid})).is_err(), "{invalid}");
    }
    for invalid in [
        f64::NAN,
        f64::INFINITY,
        f64::NEG_INFINITY,
        9_007_199_254_740_992.0,
        -9_007_199_254_740_992.0,
    ] {
        assert_eq!(
            AccessibilityValue::new(None, Some(invalid), Some(0.0), Some(1.0)),
            Err(AccessibilityValueError::Number)
        );
    }
    assert_eq!(
        AccessibilityValue::new(None, Some(0.0), None, None),
        Err(AccessibilityValueError::PartialRange)
    );
    assert_eq!(
        AccessibilityValue::new(None, Some(2.0), Some(0.0), Some(1.0)),
        Err(AccessibilityValueError::Order)
    );
}

#[test]
fn numeric_patches_reset_and_rollback_restore_text_and_range() {
    let mut tree = every_kind();
    let initial =
        decode(json!({"role":"progressbar","value":{"text":"Half","now":0.5,"min":0,"max":1}}))
            .unwrap();
    tree.apply(batch(vec![set(65536, initial.clone())]))
        .unwrap();
    assert_eq!(tree.text_bytes(), 4);
    let unchanged = tree
        .apply(batch(vec![set(65536, initial.clone())]))
        .unwrap();
    assert!(unchanged.live.is_empty());
    let replacement =
        decode(json!({"role":"progressbar","value":{"text":"Complete","now":1,"min":0,"max":1}}))
            .unwrap();
    assert!(
        tree.apply(batch(vec![
            set(65536, replacement),
            Op::Destroy { id: id(99999) }
        ]))
        .is_err()
    );
    assert_eq!(tree.text_bytes(), 4);
    assert_eq!(declaration(&tree, 65536), Some(initial.clone()));
    tree.apply(batch(vec![set(65536, valued("Medium"))]))
        .unwrap();
    assert_eq!(
        declaration(&tree, 65536).unwrap().value.unwrap().now(),
        None
    );
    assert_eq!(tree.text_bytes(), 6);
    tree.apply(batch(vec![reset(65536)])).unwrap();
    assert_eq!(tree.text_bytes(), 0);
    assert!(declaration(&tree, 65536).is_none());
    tree.apply(batch(vec![view(65541, Some(initial))])).unwrap();
    assert_eq!(tree.text_bytes(), 4);
    tree.apply(batch(vec![Op::Destroy { id: id(65541) }]))
        .unwrap();
    assert_eq!(tree.text_bytes(), 0);
}
