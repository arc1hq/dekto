// These tests decode the serde wire format. The feature gate is an inner attribute so the
// `mod` line stays a bare `#[cfg(test)]`, which is what clippy treats as test code.
#![cfg(feature = "serde")]

use super::*;
use crate::{Batch, ListConfig, Op, PROTOCOL_VERSION, Patch, PropsPatch, Tree};
use serde_json::json;

#[test]
fn compact_validated_shared_metadata() {
    assert!(size_of::<ListRowMetadata>() <= 16);
    let entry = ListRowMetadata::new(0, ListRowKind::Header, true).unwrap();
    let table = ListMetadata::new(&[entry]).unwrap();
    let shared = table.clone();
    assert!(std::sync::Arc::ptr_eq(&table.0, &shared.0));
    for entries in [
        vec![entry, entry],
        vec![entry; MAX_LIST_METADATA_ENTRIES + 1],
    ] {
        assert_eq!(
            ListMetadata::new(&entries).unwrap_err(),
            ValueError::ListMetadata
        );
    }
    let oversized = (0..=MAX_LIST_METADATA_ENTRIES)
        .map(|index| json!({"index": index, "kind": "header"}))
        .collect::<Vec<_>>();
    assert_eq!(
        serde_json::from_value::<ListMetadata>(json!(oversized))
            .unwrap_err()
            .to_string(),
        "list array cap"
    );
    println!("ListRowMetadata={}", size_of::<ListRowMetadata>());
    for (index, kind, sticky) in [
        (MAX_LIST_COUNT, ListRowKind::Header, false),
        (0, ListRowKind::Item, false),
        (0, ListRowKind::Decoration, true),
    ] {
        assert_eq!(
            ListRowMetadata::new(index, kind, sticky),
            Err(ValueError::ListMetadata)
        );
    }
    let config: ListConfig =
        serde_json::from_value(json!({"axis":"vertical","item_extent":20,"row_metadata":[]}))
            .unwrap();
    assert!(
        serde_json::to_value(config)
            .unwrap()
            .get("row_metadata")
            .is_none()
    );
}

#[test]
fn replacement_reset_and_rollback_restore_shared_table() {
    let mut tree = Tree::new();
    let original: Batch = serde_json::from_value(json!({"version":PROTOCOL_VERSION,"ops":[{"op":"create","id":65536,"kind":{"view":{"list":{"axis":"vertical","item_extent":20,"row_metadata":[{"index":0,"kind":"header"}]}}}}]})).unwrap();
    let mut original = original;
    original.ops.extend([
        Op::Create {
            id: NodeId::new(65537).unwrap(),
            kind: crate::Kind::View(crate::Props::default()),
        },
        Op::Create {
            id: NodeId::new(65538).unwrap(),
            kind: crate::Kind::View(crate::Props::default()),
        },
        Op::Append {
            parent: NodeId::new(65536).unwrap(),
            child: NodeId::new(65537).unwrap(),
        },
        Op::Append {
            parent: NodeId::new(65536).unwrap(),
            child: NodeId::new(65538).unwrap(),
        },
    ]);
    tree.apply(original).unwrap();
    let before = tree.clone();
    let replacement = json!({"op":"patch","id":65536,"props":{"list":{"set":{"axis":"vertical","item_extent":20,"row_metadata":[{"index":1,"kind":"item","sticky":true}]}}}});
    let failing = serde_json::from_value(
        json!({"version":PROTOCOL_VERSION,"ops":[replacement,{"op":"destroy","id":70000}]}),
    )
    .unwrap();
    assert_eq!(
        tree.apply(failing),
        Err(crate::ApplyError::Op {
            op: 1,
            reason: Reason::Missing {
                id: NodeId::new(70000).unwrap()
            }
        })
    );
    assert_eq!(tree, before);
    tree.apply(
        serde_json::from_value(json!({"version":PROTOCOL_VERSION,"ops":[replacement]})).unwrap(),
    )
    .unwrap();
    assert_ne!(tree, before);
    tree.apply(serde_json::from_value(json!({"version":PROTOCOL_VERSION,"ops":[{"op":"patch","id":65536,"props":{"list":{"set":{"axis":"vertical","item_extent":20}}}}]})).unwrap()).unwrap();
    let config = ListConfig {
        outline: false,
        axis: crate::ListAxis::Vertical,
        reorder: false,
        selection: None,
        windowed: false,
        extent: crate::ListExtent::Fixed(crate::ItemExtent::new(20.0).unwrap()),
        overscan: None,
        row_metadata: ListMetadata::new(
            &(0..65_536)
                .map(|index| ListRowMetadata::new(index, ListRowKind::Header, false).unwrap())
                .collect::<Vec<_>>(),
        )
        .unwrap(),
        stick_to_end: false,
    };
    let batch = Batch {
        version: PROTOCOL_VERSION,
        ops: (0..5)
            .map(|_| Op::Patch {
                id: NodeId::new(65536).unwrap(),
                props: PropsPatch {
                    list: Some(Box::new(Patch::Set(config.clone()))),
                    ..PropsPatch::default()
                },
            })
            .collect(),
    };
    // Decoding reports `ValueError::ListMetadata` here, not the resource limit that
    // applying reports below, so only the rejection is pinned.
    assert!(serde_json::from_value::<Batch>(serde_json::to_value(&batch).unwrap()).is_err());
    let before = tree.clone();
    let error = tree.apply(batch).unwrap_err();
    assert!(matches!(
        error,
        crate::ApplyError::Batch {
            reason: Reason::Limit {
                resource: crate::Resource::BatchListMetadataEntries,
                ..
            }
        }
    ));
    assert_eq!(tree, before);
}
