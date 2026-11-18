//! Protocol v53: the `inactive_style` overlay on View, Text, `TextInput` and Image, its
//! change reporting through the shared drop-style bit, kind checks and rollback.
#![cfg(feature = "serde")]
// Test assertions and fixture construction intentionally fail at invalid values.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]
use serde_json::{Value, json};
use tansy_core::{
    ApplyError, Batch, ChangeSet, Kind, NodeChange, NodeId, NodeKind, Op, Overlay,
    PROTOCOL_VERSION, Props, PropsPatch, Reason, Tree,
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

fn props_of(tree: &Tree, node: u64) -> &Props {
    match tree.get(id(node)).unwrap().kind() {
        NodeKind::Element(Kind::View(props) | Kind::Text(props)) => props,
        NodeKind::Element(Kind::TextInput(input)) => &input.props,
        NodeKind::Element(Kind::Image(image)) => &image.props,
        NodeKind::Element(Kind::ActivityIndicator(indicator)) => &indicator.props,
        other => unreachable!("no props: {other:?}"),
    }
}

fn change_of(changes: &ChangeSet, node: u64) -> NodeChange {
    *changes
        .live
        .iter()
        .find(|change| change.id == id(node))
        .unwrap()
}

/// A View (65536) holding a Text (65537), an Image (65538), a `TextInput` (65539) and an
/// `ActivityIndicator` (65540), all attached to root 0. Only the View declares the
/// overlay.
fn mounted() -> Tree {
    let mut tree = Tree::new();
    tree.add_root(id(0)).unwrap();
    apply(
        &mut tree,
        json!([
            {"op": "create", "id": 65536, "kind": {"view": {"inactive_style": {"opacity": 0.4}}}},
            {"op": "create", "id": 65537, "kind": {"text": {}}},
            {"op": "create", "id": 65538, "kind": {"image": {"source": {"request": 1, "value": {"bundle": "a.png"}}}}},
            {"op": "create", "id": 65539, "kind": {"text_input": {}}},
            {"op": "create", "id": 65540, "kind": {"activity_indicator": {}}},
            {"op": "append", "parent": 0, "child": 65536},
            {"op": "append", "parent": 65536, "child": 65537},
            {"op": "append", "parent": 0, "child": 65538},
            {"op": "append", "parent": 0, "child": 65539},
            {"op": "append", "parent": 0, "child": 65540}
        ]),
    )
    .unwrap();
    tree
}

#[test]
fn records_keep_their_sizes() {
    // The overlay lives in the shared rare-declaration storage and the change shares
    // the drop-style bit, so no hot record grows.
    assert_eq!(size_of::<Props>(), 64);
    assert_eq!(size_of::<PropsPatch>(), 120);
    assert_eq!(size_of::<NodeChange>(), 32);
}

#[test]
fn creation_reports_the_bit_only_for_a_declared_overlay() {
    let mut tree = Tree::new();
    tree.add_root(id(0)).unwrap();
    let changes = apply(
        &mut tree,
        json!([
            {"op": "create", "id": 65536, "kind": {"view": {"inactive_style": {"opacity": 0.4}}}},
            {"op": "create", "id": 65537, "kind": {"text": {"inactive_style": {"color": [178, 178, 178, 255]}}}},
            {"op": "create", "id": 65538, "kind": {"view": {}}},
            {"op": "create", "id": 65539, "kind": {"view": {"inactive_style": {}}}}
        ]),
    )
    .unwrap();
    assert!(change_of(&changes, 65536).inactive_style());
    assert!(change_of(&changes, 65537).inactive_style());
    // No overlay, or an empty one (the same value), reports nothing.
    assert!(!change_of(&changes, 65538).inactive_style());
    assert!(!change_of(&changes, 65539).inactive_style());
    // The two names read one bit.
    for change in &changes.live {
        assert_eq!(change.inactive_style(), change.drop_style());
        assert!(!change.layout_style, "creation reports no style edit");
    }
}

#[test]
fn patches_report_the_bit_and_classify_layout_and_equal_values_report_nothing() {
    let mut tree = mounted();
    let set = |node: u64, value: Value| json!([{"op": "patch", "id": node, "props": {"inactive_style": value}}]);
    // Paint-only: the shared bit and no layout flag, on all four kinds.
    for node in [65536, 65537, 65538, 65539] {
        let changes = apply(&mut tree, set(node, json!({"set": {"opacity": 0.5}}))).unwrap();
        let change = change_of(&changes, node);
        assert!(
            change.inactive_style() && !change.layout_style,
            "{change:?}"
        );
        assert!(!change.style && !change.hover_style && !change.focus_style);
        let opacity = props_of(&tree, node)
            .inactive_style
            .style()
            .unwrap()
            .opacity;
        assert_eq!(opacity.map(tansy_core::Opacity::get), Some(0.5));
    }
    // A layout field in the overlay is a layout change, whether or not it applies.
    let changes = apply(
        &mut tree,
        set(65536, json!({"set": {"width": {"points": 20}}})),
    )
    .unwrap();
    assert!(change_of(&changes, 65536).layout_style);
    // Equal sets, keep and a net-zero batch report nothing.
    for ops in [
        set(65536, json!({"set": {"width": {"points": 20}}})),
        set(65536, json!("keep")),
        json!([
            {"op": "patch", "id": 65536, "props": {"inactive_style": "reset"}},
            {"op": "patch", "id": 65536, "props": {"inactive_style": {"set": {"width": {"points": 20}}}}}
        ]),
    ] {
        assert!(apply(&mut tree, ops).unwrap().live.is_empty());
    }
    // Reset, and an empty set, both clear it; the second reports nothing.
    let changes = apply(&mut tree, set(65536, json!("reset"))).unwrap();
    assert!(change_of(&changes, 65536).inactive_style());
    assert_eq!(props_of(&tree, 65536).inactive_style, Overlay::default());
    assert!(
        apply(&mut tree, set(65536, json!({"set": {}})))
            .unwrap()
            .live
            .is_empty()
    );
}

#[test]
fn control_kinds_reject_the_overlay_and_the_batch_rolls_back_whole() {
    let mut tree = mounted();
    let before = tree.clone();
    let result = apply(
        &mut tree,
        json!([
            {"op": "patch", "id": 65536, "props": {"inactive_style": {"set": {"opacity": 0.9}}}},
            {"op": "patch", "id": 65537, "props": {"inactive_style": {"set": {"opacity": 0.9}}}},
            {"op": "patch", "id": 65540, "props": {"inactive_style": {"set": {"opacity": 0.4}}}}
        ]),
    );
    assert_eq!(
        result,
        Err(ApplyError::Op {
            op: 2,
            reason: Reason::Kind { id: id(65540) },
        })
    );
    // Both earlier patches, through the shared copy-on-write storage, are undone.
    assert_eq!(tree, before);
    assert!(props_of(&tree, 65537).inactive_style.is_empty());
    // A reset is no less a kind error on a control.
    assert_eq!(
        apply(
            &mut tree,
            json!([{"op": "patch", "id": 65540, "props": {"inactive_style": "reset"}}]),
        ),
        Err(ApplyError::Op {
            op: 0,
            reason: Reason::Kind { id: id(65540) },
        })
    );
    assert_eq!(tree, before);
}

#[test]
fn rust_built_control_creates_are_kind_errors() {
    // Decoders have no such field on controls; a batch built in Rust is checked too.
    let mut indicator = tansy_core::ActivityIndicatorProps::default();
    indicator.props.inactive_style = Overlay::new(tansy_core::Style {
        opacity: serde_json::from_value(json!(0.4)).unwrap(),
        ..tansy_core::Style::default()
    });
    let mut tree = Tree::new();
    tree.add_root(id(0)).unwrap();
    assert_eq!(
        tree.apply(Batch {
            version: PROTOCOL_VERSION,
            ops: vec![Op::Create {
                id: id(65536),
                kind: Kind::ActivityIndicator(Box::new(indicator)),
            }],
        }),
        Err(ApplyError::Op {
            op: 0,
            reason: Reason::Kind { id: id(65536) },
        })
    );
}
