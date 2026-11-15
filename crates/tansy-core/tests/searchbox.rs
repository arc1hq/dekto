//! Searchbox decode, patch kind safety and atomic rollback.
#![cfg(feature = "serde")]
use serde_json::json;
use tansy_core::{Batch, NodeId, Tree};

#[test]
fn searchbox_kind_and_patch_rollback() -> Result<(), Box<dyn std::error::Error>> {
    let mut tree = Tree::new();
    tree.add_root(NodeId::new(0)?)?;
    tree.apply(serde_json::from_value::<Batch>(
        json!({"version": tansy_core::PROTOCOL_VERSION, "ops": [
            {"op": "create", "id": 65536, "kind": {"view": {}}},
            {"op": "create", "id": 65537, "kind": {"text_input": {}}}
        ]}),
    )?)?;
    let before = tree.clone();
    let error = tree
        .apply(serde_json::from_value::<Batch>(
            json!({"version": tansy_core::PROTOCOL_VERSION, "ops": [
                {"op": "patch", "id": 65536, "props": {"hidden": {"set": true}}},
                {"op": "patch", "id": 65536, "props": {"accessibility": {"set": {"role": "searchbox"}}}}
            ]}),
        )?)
        .err()
        .ok_or("expected kind rejection")?;
    assert_eq!(
        serde_json::to_value(error)?.get("reason"),
        Some(&json!({"code": "kind", "id": 65536}))
    );
    assert_eq!(tree, before);
    tree.apply(serde_json::from_value::<Batch>(
        json!({"version": tansy_core::PROTOCOL_VERSION, "ops": [
            {"op": "patch", "id": 65537, "props": {"accessibility": {"set": {"role": "searchbox"}}}}
        ]}),
    )?)?;
    for kind in [
        json!({"view": {}}),
        json!({"text": {}}),
        json!({"slider": {}}),
        json!({"activity_indicator": {}}),
        json!({"image": {"source": {"request": 1, "value": {"bundle": "icon.png"}}}}),
    ] {
        let mut kind = kind;
        let props = kind
            .as_object_mut()
            .and_then(|object| object.values_mut().next())
            .ok_or("missing props")?;
        props["accessibility"] = json!({"role": "searchbox"});
        assert!(
            serde_json::from_value::<Batch>(
                json!({"version": tansy_core::PROTOCOL_VERSION, "ops": [{"op": "create", "id": 65538, "kind": kind}]})
            )
            .is_err()
        );
    }
    Ok(())
}
