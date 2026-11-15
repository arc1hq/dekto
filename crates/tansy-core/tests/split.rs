//! Split View declarations (protocol v35): storage budgets, invalidation flags,
//! rollback, `set_split_pane` check order and the `split_change` event tables.
#![cfg(feature = "serde")]
// Test assertions and fixture construction intentionally fail at invalid values.
#![allow(clippy::unwrap_used)]
use serde_json::{Value, json};
use tansy_core::{
    ApplyError, Batch, ChangeSet, Channel, Delivery, EventKind, Kind, NodeChange, NodeId,
    NonNegative, Op, PROTOCOL_VERSION, Priority, Props, PropsPatch, Reason, Split, SplitChange,
    SplitPane, SplitPaneSnapshot, Tree,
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

fn change(changes: &ChangeSet, node: u64) -> Option<NodeChange> {
    changes
        .live
        .iter()
        .find(|change| change.id == id(node))
        .copied()
}

/// A split container 65536 with panes 65537 (declared) and 65538 (undeclared).
fn split_tree() -> Tree {
    let mut tree = Tree::new();
    apply(
        &mut tree,
        json!([
            {"op":"create","id":65536,"kind":{"view":{"split":{"thickness":2}}}},
            {"op":"create","id":65537,"kind":{"view":{"split_pane":{"min":100,"max":300,"default_size":200}}}},
            {"op":"create","id":65538,"kind":{"view":{}}},
            {"op":"append","parent":65536,"child":65537},
            {"op":"append","parent":65536,"child":65538},
        ]),
    )
    .unwrap();
    tree
}

#[test]
fn declarations_live_out_of_line() {
    // Split declarations sit in the shared rare-declaration storage, so neither the
    // common props record nor the patch record grows.
    assert_eq!(size_of::<Props>(), 64);
    assert_eq!(size_of::<PropsPatch>(), 120);
    assert_eq!(size_of::<NodeChange>(), 32);
    assert!(size_of::<Op>() <= 128);
    assert!(size_of::<EventKind>() <= 80);
}

#[test]
fn equal_sets_and_default_only_changes_flag_nothing() {
    let mut tree = split_tree();
    let changes = apply(
        &mut tree,
        json!([
            {"op":"patch","id":65536,"props":{"split":{"set":{"thickness":2,"direction":"row","drag":"adjacent","divider_inset":0}}}},
            {"op":"patch","id":65537,"props":{"split_pane":{"set":{"min":100,"max":300,"default_size":999,"default_collapsed":true}}}},
            {"op":"patch","id":65538,"props":{"split":"keep","split_pane":"keep"}},
        ]),
    )
    .unwrap();
    assert!(
        changes.live.iter().all(|change| !change.split()),
        "{changes:?}"
    );
    assert!(changes.live.is_empty(), "{changes:?}");
    // A change undone within the batch is net nothing.
    let changes = apply(
        &mut tree,
        json!([
            {"op":"patch","id":65536,"props":{"split":"reset"}},
            {"op":"patch","id":65536,"props":{"split":{"set":{"thickness":2}}}},
        ]),
    )
    .unwrap();
    assert!(change(&changes, 65536).is_none_or(|change| !change.split()));
}

#[test]
fn real_changes_flag_split_only() {
    let mut tree = split_tree();
    for (node, props) in [
        (65536, json!({"split":{"set":{"thickness":3}}})),
        (
            65536,
            json!({"split":{"set":{"split_change":true,"thickness":3}}}),
        ),
        (
            65536,
            json!({"split":{"set":{"split_change":true,"thickness":3,"drag":"last"}}}),
        ),
        (
            65536,
            json!({"split":{"set":{"split_change":true,"thickness":3,"drag":"last","divider_inset":6}}}),
        ),
        (
            65536,
            json!({"split":{"set":{"split_change":true,"thickness":3,"drag":"last","divider_inset":6.5}}}),
        ),
        (
            65536,
            json!({"split":{"set":{"split_change":true,"thickness":3,"divider_inset":6.5}}}),
        ),
        (65537, json!({"split_pane":{"set":{"min":120,"max":300}}})),
        (65537, json!({"split_pane":{"set":{"min":120}}})),
        (65538, json!({"split_pane":{"set":{}}})),
        (65538, json!({"split_pane":"reset"})),
        (65536, json!({"split":"reset"})),
    ] {
        let changes = apply(&mut tree, json!([{"op":"patch","id":node,"props":props}])).unwrap();
        let flagged = change(&changes, node).unwrap();
        assert!(flagged.split(), "{props}");
        // The split bit is shared by no other declaration, and implies no style edit.
        assert!(!flagged.layer() && !flagged.focus_group() && !flagged.drop_style());
        assert!(!flagged.style && !flagged.layout_style && !flagged.list && !flagged.scroll);
    }
}

#[test]
fn set_over_existing_pane_keeps_initial_defaults() {
    let mut tree = split_tree();
    apply(
        &mut tree,
        json!([{"op":"patch","id":65537,"props":{"split_pane":{"set":{"default_size":5,"default_collapsed":true}}}}]),
    )
    .unwrap();
    let tansy_core::NodeKind::Element(Kind::View(props)) = tree.get(id(65537)).unwrap().kind()
    else {
        unreachable!("pane is a View")
    };
    let pane = props.split_pane.unwrap();
    assert_eq!(pane.min, NonNegative::ZERO);
    assert_eq!(pane.max, None);
    assert_eq!(pane.default_size, Some(NonNegative::new(200.0).unwrap()));
    assert!(!pane.default_collapsed);
}

#[test]
fn failures_roll_back_every_earlier_declaration() {
    let mut tree = split_tree();
    let before = tree.clone();
    for (ops, reason) in [
        (
            json!([
                {"op":"patch","id":65536,"props":{"split":{"set":{"thickness":9}}}},
                {"op":"patch","id":65538,"props":{"split_pane":{"set":{"min":10}}}},
                {"op":"patch","id":65537,"props":{"split_pane":{"set":{"min":10,"max":9}}}},
            ]),
            Reason::SplitRange { id: id(65537) },
        ),
        (
            json!([
                {"op":"patch","id":65537,"props":{"split_pane":"reset"}},
                {"op":"patch","id":65536,"props":{"scroll":{"set":"vertical"}}},
            ]),
            Reason::Conflict { id: id(65536) },
        ),
        (
            json!([
                {"op":"set_split_pane","id":65537,"size":1},
                {"op":"patch","id":65536,"props":{"split":"reset"}},
                {"op":"set_split_pane","id":65537,"collapsed":true},
            ]),
            Reason::SplitRequest { id: id(65537) },
        ),
    ] {
        let Err(ApplyError::Op { reason: actual, .. }) = apply(&mut tree, ops) else {
            unreachable!("batch must fail")
        };
        assert_eq!(actual, reason);
        assert_eq!(tree, before);
    }
    // The per-batch request set is cleared on failure, so the same pane may be
    // commanded again in the next batch.
    apply(
        &mut tree,
        json!([{"op":"set_split_pane","id":65537,"size":1}]),
    )
    .unwrap();
    apply(
        &mut tree,
        json!([{"op":"set_split_pane","id":65537,"size":2}]),
    )
    .unwrap();
}

#[test]
fn request_check_order_is_missing_then_kind_then_duplicate() {
    let mut tree = split_tree();
    let reason = |tree: &mut Tree, ops| match apply(tree, ops) {
        Err(ApplyError::Op { reason, .. }) => reason,
        other => unreachable!("{other:?}"),
    };
    assert_eq!(
        reason(
            &mut tree,
            json!([{"op":"set_split_pane","id":70000,"size":1}])
        ),
        Reason::Missing { id: id(70000) }
    );
    // The undeclared pane fails `kind` even on its second request.
    assert_eq!(
        reason(
            &mut tree,
            json!([
                {"op":"set_split_pane","id":65538,"size":1},
                {"op":"set_split_pane","id":65538,"size":1},
            ])
        ),
        Reason::Kind { id: id(65538) }
    );
    assert_eq!(
        reason(
            &mut tree,
            json!([
                {"op":"set_split_pane","id":65537,"size":1},
                {"op":"set_split_pane","id":65537,"size":1},
            ])
        ),
        Reason::SplitRequest { id: id(65537) }
    );
    // An accepted request changes native state without changing declarations.
    let before = tree.clone();
    let changes = apply(
        &mut tree,
        json!([{"op":"set_split_pane","id":65537,"size":1,"collapsed":true}]),
    )
    .unwrap();
    assert!(changes.live.is_empty());
    assert_eq!(changes.split_requests, [id(65537)]);
    assert_eq!(snapshot(&tree), snapshot(&before));
}

#[test]
fn rust_built_split_on_other_kinds_is_a_kind_error() {
    let split = Props {
        view: tansy_core::ViewDeclarations {
            split: Some(Split::default()),
            ..tansy_core::ViewDeclarations::default()
        }
        .into(),
        ..Props::default()
    };
    let pane = Props {
        view: tansy_core::ViewDeclarations {
            split_pane: Some(SplitPane::default()),
            ..tansy_core::ViewDeclarations::default()
        }
        .into(),
        ..Props::default()
    };
    for kind in [
        Kind::Text(split.clone()),
        Kind::Text(pane.clone()),
        Kind::TextInput(Box::new(tansy_core::TextInputProps {
            props: pane,
            ..tansy_core::TextInputProps::default()
        })),
        Kind::ActivityIndicator(Box::new(tansy_core::ActivityIndicatorProps {
            props: split,
            ..tansy_core::ActivityIndicatorProps::default()
        })),
    ] {
        let mut tree = Tree::new();
        let result = tree.apply(Batch {
            version: PROTOCOL_VERSION,
            ops: vec![Op::Create {
                id: id(65536),
                kind,
            }],
        });
        assert!(
            matches!(
                result,
                Err(ApplyError::Op {
                    reason: Reason::Kind { .. },
                    ..
                })
            ),
            "{result:?}"
        );
    }
}

#[test]
fn split_change_is_continuous_latest_on_its_own_channel() {
    let pane = SplitPaneSnapshot {
        node: id(65537),
        size: NonNegative::new(240.0).unwrap(),
        collapsed: false,
    };
    let kind = EventKind::SplitChange(Box::new(
        SplitChange::new(vec![pane; 3].into(), true).unwrap(),
    ));
    assert_eq!(kind.priority(), Priority::Continuous);
    assert_eq!(kind.delivery(), Delivery::Latest(Channel::Split));
    assert_eq!(kind.payload_bytes(), 3 * size_of::<SplitPaneSnapshot>());
}

/// Every node's identity and content, without the revision a successful batch advances.
fn snapshot(tree: &Tree) -> Vec<String> {
    let mut nodes: Vec<_> = tree
        .nodes()
        .map(|node| format!("{:?} {:?}", node.id(), node.kind()))
        .collect();
    nodes.sort();
    nodes
}
