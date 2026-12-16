//! Protocol v59: the chevron's optional `inactive_color`, stored as declared, a paint-only
//! change like `color`, and written by serialization only when present.
use crate::support::{id, wire::apply};
use dekto_core::{ChangeSet, Chevron, Color, Kind, NodeChange, NodeKind, Tree};
use serde_json::json;

fn chevron_of(tree: &Tree, node: u64) -> Option<Chevron> {
    match tree.get(id(node)).unwrap().kind() {
        NodeKind::Element(Kind::View(props)) => props.chevron,
        other => unreachable!("not a View: {other:?}"),
    }
}

fn change_of(changes: &ChangeSet, node: u64) -> NodeChange {
    *changes
        .live
        .iter()
        .find(|change| change.id == id(node))
        .unwrap()
}

const INK: [u8; 4] = [111, 111, 111, 255];

const INACTIVE: [u8; 4] = [181, 181, 181, 255];

fn color([r, g, b, a]: [u8; 4]) -> Color {
    Color { r, g, b, a }
}

/// A View (65536) declaring the » mark without an inactive ink, attached to root 0.
fn mounted() -> Tree {
    let mut tree = Tree::new();
    tree.add_root(id(0)).unwrap();
    apply(
        &mut tree,
        json!([
            {"op": "create", "id": 65536, "kind": {"view": {"chevron": {"direction": "double_right", "color": INK}}}},
            {"op": "append", "parent": 0, "child": 65536}
        ]),
    )
    .unwrap();
    tree
}

#[test]
fn a_new_inactive_ink_is_a_paint_only_style_change() {
    let mut tree = mounted();
    assert_eq!(chevron_of(&tree, 65536).unwrap().inactive_color, None);
    let set = json!([{"op": "patch", "id": 65536, "props": {"chevron": {"set": {"direction": "double_right", "color": INK, "inactive_color": INACTIVE}}}}]);
    let changes = apply(&mut tree, set.clone()).unwrap();
    assert_eq!(
        chevron_of(&tree, 65536).unwrap().inactive_color,
        Some(color(INACTIVE).into())
    );
    let change = change_of(&changes, 65536);
    assert!(change.style, "{change:?}");
    // The mark, and so the View's intrinsic size, is unchanged.
    assert!(!change.layout_style, "{change:?}");
    // The same declaration again reports nothing.
    let changes = apply(&mut tree, set).unwrap();
    assert!(
        changes
            .live
            .iter()
            .all(|change| change.id != id(65536) || !change.style)
    );
    // A set without it clears it, again paint only.
    let changes = apply(
        &mut tree,
        json!([{"op": "patch", "id": 65536, "props": {"chevron": {"set": {"direction": "double_right", "color": INK}}}}]),
    )
    .unwrap();
    assert_eq!(chevron_of(&tree, 65536).unwrap().inactive_color, None);
    let change = change_of(&changes, 65536);
    assert!(change.style && !change.layout_style, "{change:?}");
}

#[test]
fn serialization_writes_the_inactive_ink_only_when_declared() {
    let mark = Chevron {
        direction: dekto_core::ChevronDirection::Down,
        color: color(INK).into(),
        inactive_color: None,
    };
    assert_eq!(
        serde_json::to_value(mark).unwrap(),
        json!({"direction": "down", "color": INK})
    );
    let dimming = Chevron {
        inactive_color: Some(color(INACTIVE).into()),
        ..mark
    };
    let written = serde_json::to_value(dimming).unwrap();
    assert_eq!(
        written,
        json!({"direction": "down", "color": INK, "inactive_color": INACTIVE})
    );
    assert_eq!(serde_json::from_value::<Chevron>(written).unwrap(), dimming);
    // Present means a colour: `null` is not "absent".
    assert!(
        serde_json::from_value::<Chevron>(json!({"color": INK, "inactive_color": null})).is_err()
    );
}
