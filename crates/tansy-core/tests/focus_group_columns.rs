//! Grid focus groups (protocol v47): `columns` construction, wire round trip, patch
//! change reporting and rollback.
#![cfg(feature = "serde")]
// Test assertions and fixture construction intentionally fail at invalid values.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]
use serde_json::{Value, json};
use tansy_core::{
    ApplyError, Batch, ChangeSet, FocusGroup, FocusGroupActivation, FocusGroupError,
    FocusGroupOrientation, Kind, MAX_FOCUS_GROUP_COLUMNS, NodeId, PROTOCOL_VERSION, Props,
    PropsPatch, Tree,
};

fn id(value: u64) -> NodeId {
    NodeId::new(value).unwrap()
}

fn apply(tree: &mut Tree, ops: Value) -> Result<ChangeSet, ApplyError> {
    let mut object = serde_json::Map::new();
    object.insert("version".into(), json!(PROTOCOL_VERSION));
    object.insert("ops".into(), ops);
    tree.apply(serde_json::from_value::<Batch>(Value::Object(object)).unwrap())
}

fn group_of(tree: &Tree) -> Option<FocusGroup> {
    match tree.get(id(65536)).unwrap().kind() {
        tansy_core::NodeKind::Element(Kind::View(props)) => props.focus_group,
        other => unreachable!("not a view: {other:?}"),
    }
}

fn grid(columns: u16) -> FocusGroup {
    FocusGroup::default().with_columns(columns).unwrap()
}

#[test]
fn every_column_count_and_option_round_trips_in_two_bytes() {
    for wrap in [true, false] {
        for activation in [
            FocusGroupActivation::Manual,
            FocusGroupActivation::Automatic,
        ] {
            let base = FocusGroup::new(FocusGroupOrientation::Both, wrap, activation);
            assert_eq!(base.columns(), None);
            for columns in 1..=MAX_FOCUS_GROUP_COLUMNS {
                let group = base.with_columns(columns).unwrap();
                assert_eq!(
                    group.columns().map(std::num::NonZeroU16::get),
                    Some(columns)
                );
                assert_eq!(group.orientation(), FocusGroupOrientation::Both);
                assert_eq!(group.wrap(), wrap);
                assert_eq!(group.activation(), activation);
                assert_ne!(group, base);
                let wire = json!(group);
                assert_eq!(wire["columns"], json!(columns));
                assert_eq!(serde_json::from_value::<FocusGroup>(wire).unwrap(), group);
            }
        }
    }
    // Absent columns are not serialized, so v46 declarations keep their wire shape.
    assert_eq!(
        json!(FocusGroup::default()),
        json!({"orientation": "both", "wrap": true, "activation": "manual"})
    );
    assert_ne!(grid(7), grid(6));
    assert_ne!(grid(7), grid(263));
    assert_eq!(size_of::<FocusGroup>(), 2);
    assert_eq!(size_of::<Option<FocusGroup>>(), 2);
    assert_eq!(size_of::<tansy_core::Patch<FocusGroup>>(), 2);
    assert_eq!(size_of::<Props>(), 64);
    assert_eq!(size_of::<PropsPatch>(), 120);
    assert_eq!(size_of::<tansy_core::Op>(), 128);
}

#[test]
fn columns_are_range_checked_and_need_orientation_both() {
    for columns in [0, MAX_FOCUS_GROUP_COLUMNS + 1, u16::MAX] {
        assert_eq!(
            FocusGroup::default().with_columns(columns),
            Err(FocusGroupError::ColumnsRange)
        );
    }
    for orientation in [
        FocusGroupOrientation::Horizontal,
        FocusGroupOrientation::Vertical,
    ] {
        let group = FocusGroup::new(orientation, true, FocusGroupActivation::Manual);
        assert_eq!(
            group.with_columns(7),
            Err(FocusGroupError::ColumnsOrientation)
        );
        assert!(
            serde_json::from_value::<FocusGroup>(json!({
                "orientation": json!(orientation),
                "columns": 7
            }))
            .is_err()
        );
    }
    // Replacing a grid's columns keeps wrap and activation.
    let automatic = FocusGroup::new(
        FocusGroupOrientation::Both,
        false,
        FocusGroupActivation::Automatic,
    );
    let regrid = automatic
        .with_columns(1024)
        .unwrap()
        .with_columns(3)
        .unwrap();
    assert_eq!(regrid, automatic.with_columns(3).unwrap());
}

#[test]
fn patches_flag_real_column_changes_only_and_roll_back() {
    let mut tree = Tree::new();
    tree.add_root(id(0)).unwrap();
    apply(
        &mut tree,
        json!([
            {"op": "create", "id": 65536, "kind": {"view": {"focus_group": {}}}},
            {"op": "append", "parent": 0, "child": 65536}
        ]),
    )
    .unwrap();
    for (value, changed, expected) in [
        (json!({"set": {"columns": 7}}), true, Some(grid(7))),
        (
            json!({"set": {"orientation": "both", "columns": 7}}),
            false,
            Some(grid(7)),
        ),
        (json!("keep"), false, Some(grid(7))),
        (json!({"set": {"columns": 6}}), true, Some(grid(6))),
        (json!({"set": {}}), true, Some(FocusGroup::default())),
        (json!({"set": {"columns": 1}}), true, Some(grid(1))),
        (json!("reset"), true, None),
    ] {
        let report = apply(
            &mut tree,
            json!([{"op": "patch", "id": 65536, "props": {"focus_group": value}}]),
        )
        .unwrap();
        assert_eq!(
            report.live.iter().any(|change| change.focus_group()),
            changed,
            "{value}"
        );
        assert_eq!(report.live.is_empty(), !changed, "{value}");
        assert!(report.live.iter().all(|change| !change.style
            && !change.layout_style
            && !change.hidden
            && !change.focusable
            && !change.accessibility));
        assert_eq!(group_of(&tree), expected, "{value}");
    }
    apply(
        &mut tree,
        json!([{"op": "patch", "id": 65536, "props": {"focus_group": {"set": {"columns": 7}}}}]),
    )
    .unwrap();
    let before = tree.clone();
    assert!(
        apply(
            &mut tree,
            json!([
                {"op": "patch", "id": 65536, "props": {"focus_group": {"set": {"columns": 8}}}},
                {"op": "patch", "id": 0, "props": {"focus_group": "reset"}}
            ])
        )
        .is_err()
    );
    assert_eq!(tree, before);
    assert_eq!(group_of(&tree), Some(grid(7)));
    // A net-zero pair of column changes in one batch reports nothing.
    let report = apply(
        &mut tree,
        json!([
            {"op": "patch", "id": 65536, "props": {"focus_group": {"set": {"columns": 8}}}},
            {"op": "patch", "id": 65536, "props": {"focus_group": {"set": {"columns": 7}}}}
        ]),
    )
    .unwrap();
    assert!(report.live.is_empty());
}
