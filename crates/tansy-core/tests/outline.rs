//! Outline wire storage and ordered delivery; O-W2 owns tree-dependent validation.
#![cfg(feature = "serde")]
use serde_json::{Value, json};
use tansy_core::{
    Batch, Delivery, Event, Kind, NodeId, NodeKind, PROTOCOL_VERSION, Priority, Props, PropsPatch,
    Reason, Tree,
};

fn batch(ops: Value) -> Result<Batch, serde_json::Error> {
    serde_json::from_value(Value::Object(serde_json::Map::from_iter([
        (String::from("version"), json!(PROTOCOL_VERSION)),
        (String::from("ops"), ops),
    ])))
}

#[test]
fn declaration_storage_patches_and_rollback() -> Result<(), Box<dyn std::error::Error>> {
    let mut tree = Tree::new();
    let node = NodeId::new(65536)?;
    let first = json!({"level": 1, "expandable": true, "expanded": false});
    tree.apply(batch(json!([{
        "op": "create",
        "id": node,
        "kind": {"view": {
            "outline_row": first,
            "list": {"axis": "vertical", "item_extent": 20, "outline": true}
        }}
    }]))?)?;
    let retained = |tree: &Tree| -> Option<tansy_core::OutlineRow> {
        match tree.get(node)?.kind() {
            NodeKind::Element(Kind::View(props)) => props.outline_row,
            _ => None,
        }
    };
    assert_eq!(retained(&tree).map(tansy_core::OutlineRow::level), Some(1));
    let before = tree.clone();
    let patch = json!({
        "op": "patch",
        "id": node,
        "props": {"outline_row": {"set": {
            "level": 4096, "expandable": true, "expanded": true
        }}}
    });
    assert!(
        tree.apply(batch(json!([patch, {"op": "destroy", "id": 70000}]))?)
            .is_err()
    );
    assert_eq!(tree, before);
    tree.apply(batch(json!([patch]))?)?;
    assert_eq!(
        retained(&tree).map(tansy_core::OutlineRow::level),
        Some(4096)
    );
    assert_eq!(
        retained(&tree).map(tansy_core::OutlineRow::expanded),
        Some(true)
    );
    let before = retained(&tree);
    tree.apply(batch(
        json!([{"op": "patch", "id": node, "props": {"outline_row": "keep"}}]),
    )?)?;
    assert_eq!(retained(&tree), before);
    let Some(NodeKind::Element(Kind::View(props))) = tree.get(node).map(tansy_core::NodeRef::kind)
    else {
        return Err("missing View".into());
    };
    assert!(props.list.as_ref().is_some_and(|list| list.outline));
    let serialized = serde_json::to_value(props)?;
    let decoded: Props = serde_json::from_value(serialized)?;
    assert_eq!(*props, decoded);
    tree.apply(batch(
        json!([{"op": "patch", "id": node, "props": {"outline_row": "reset"}}]),
    )?)?;
    assert_eq!(retained(&tree), None);
    Ok(())
}

#[test]
fn disclosure_is_ordered_discrete_and_fixed_size() -> Result<(), Box<dyn std::error::Error>> {
    let event: Event = serde_json::from_value(json!({
        "node": 65536,
        "kind": "disclosure",
        "rows_revision": 0,
        "index": 0,
        "action": "right",
        "recursive": false,
        "input": "keyboard",
        "priority": "discrete"
    }))?;
    assert_eq!(event.kind.priority(), Priority::Discrete);
    assert_eq!(event.kind.delivery(), Delivery::Ordered);
    assert_eq!(event.kind.payload_bytes(), 0);
    let reason = Reason::OutlineRow { id: event.node };
    assert_eq!(
        serde_json::to_value(&reason)?,
        json!({"code": "outline_row", "id": 65536})
    );
    assert_eq!(
        serde_json::from_value::<Reason>(serde_json::to_value(&reason)?)?,
        reason
    );
    assert_eq!(size_of::<Props>(), 64);
    assert_eq!(size_of::<PropsPatch>(), 120);
    println!(
        "Props={} PropsPatch={}",
        size_of::<Props>(),
        size_of::<PropsPatch>()
    );
    Ok(())
}

#[test]
fn non_view_patch_rejects_reset_and_set_but_accepts_keep() -> Result<(), Box<dyn std::error::Error>>
{
    for kind in [
        json!({"text": {}}),
        json!({"text_input": {}}),
        json!({"image": {"source": {"request": 1, "value": {"bundle": "a.png"}}}}),
        json!({"activity_indicator": {}}),
        json!({"slider": {}}),
    ] {
        let mut tree = Tree::new();
        tree.apply(batch(json!([{"op": "create", "id": 65536, "kind": kind}]))?)?;
        tree.apply(batch(
            json!([{"op": "patch", "id": 65536, "props": {"outline_row": "keep"}}]),
        )?)?;
        for patch in [
            json!("reset"),
            json!({"set": {"level": 1, "expandable": false, "expanded": false}}),
        ] {
            let before = tree.clone();
            let result = tree.apply(batch(
                json!([{"op": "patch", "id": 65536, "props": {"outline_row": patch}}]),
            )?);
            assert!(matches!(
                result,
                Err(tansy_core::ApplyError::Op {
                    reason: Reason::Kind { .. },
                    ..
                })
            ));
            assert_eq!(tree, before);
        }
    }
    let mut tree = Tree::new();
    tree.add_root(NodeId::new(0)?)?;
    let result = tree.apply(batch(
        json!([{"op": "patch", "id": 0, "props": {"outline_row": "reset"}}]),
    )?);
    assert!(matches!(
        result,
        Err(tansy_core::ApplyError::Op {
            reason: Reason::Kind { .. },
            ..
        })
    ));
    Ok(())
}
