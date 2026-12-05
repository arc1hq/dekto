use super::*;

pub(super) use crate::support::{batch, id};

/// Asserts `result` failed with exactly `expected`. Debug text is compared, so a
/// rejected NaN equals the NaN the table expects.
pub(super) fn assert_rejected<T: std::fmt::Debug>(
    result: Result<T, ValueError>,
    expected: &ValueError,
) {
    let error = result.unwrap_err();
    assert_eq!(format!("{error:?}"), format!("{expected:?}"));
}

/// The message decoding `wire` as `T` fails with.
pub(super) fn decode_error<T: serde::de::DeserializeOwned + std::fmt::Debug>(
    wire: Value,
) -> String {
    serde_json::from_value::<T>(wire).unwrap_err().to_string()
}

/// How a unit enum's decode error starts when `wire` is not one of its spellings: an
/// unknown variant naming a string, a type error for anything else.
pub(super) fn spelling_error(wire: &Value) -> String {
    match wire {
        Value::String(text) => format!("unknown variant `{text}`"),
        _ => "invalid type: ".to_owned(),
    }
}

/// Asserts decoding `wire` as the unit enum `T` fails because it is not a spelling.
pub(super) fn assert_not_a_spelling<T: serde::de::DeserializeOwned + std::fmt::Debug>(
    wire: &Value,
) {
    let expected = spelling_error(wire);
    let message = decode_error::<T>(wire.clone());
    assert!(message.starts_with(&expected), "{wire}: {message}");
}

pub(super) fn snapshot(tree: &Tree) -> Value {
    let mut nodes: Vec<_> = tree.nodes().collect();
    nodes.sort_by_key(|node| node.id());
    json!(
        nodes
            .into_iter()
            .map(|node| {
                let kind = match node.kind() {
                    NodeKind::Root => Value::Null,
                    NodeKind::Element(kind) => json!(kind),
                };
                json!({
                    "id": node.id(),
                    "kind": kind,
                    "parent": node.parent().map(NodeRef::id),
                    "children": node.children().map(NodeRef::id).collect::<Vec<_>>(),
                })
            })
            .collect::<Vec<_>>()
    )
}

/// Label and hint bytes a node's accessibility declaration retains.
fn declared(props: &Props) -> usize {
    props
        .accessibility
        .as_deref()
        .map_or(0, Accessibility::text_bytes)
}

pub(super) fn invariants(tree: &Tree) {
    let bytes: usize = tree
        .nodes()
        .map(|node| match node.kind() {
            NodeKind::Element(Kind::Raw(value)) => value.len(),
            NodeKind::Element(Kind::TextInput(input)) => {
                tree.edit_state(node.id()).unwrap().text().len()
                    + input.placeholder.len()
                    + declared(&input.props)
            }
            NodeKind::Element(Kind::View(props) | Kind::Text(props)) => declared(props),
            NodeKind::Element(Kind::Image(image)) => declared(&image.props),
            NodeKind::Element(Kind::Stepper(stepper)) => declared(&stepper.props),
            NodeKind::Element(Kind::Slider(slider)) => declared(&slider.props),
            NodeKind::Element(Kind::ActivityIndicator(indicator)) => declared(&indicator.props),
            NodeKind::Root => 0,
        })
        .sum();
    assert_eq!(bytes, tree.text_bytes());
    let mut owners = BTreeMap::new();
    for node in tree.nodes() {
        let id = node.id();
        let mut seen = BTreeSet::new();
        let mut cursor = Some(node);
        while let Some(node) = cursor {
            assert!(seen.insert(node.id()));
            cursor = node.parent();
        }
        let mut children = BTreeSet::new();
        for child in node.children() {
            assert!(children.insert(child.id()));
            assert_eq!(owners.insert(child.id(), id), None);
            assert_eq!(child.parent().map(NodeRef::id), Some(id));
        }
        assert_eq!(
            node.children().map(NodeRef::id).collect::<Vec<_>>(),
            node.children()
                .rev()
                .map(NodeRef::id)
                .collect::<Vec<_>>()
                .into_iter()
                .rev()
                .collect::<Vec<_>>()
        );
        let children: Vec<_> = node.children().map(NodeRef::id).collect();
        let forward: Vec<_> =
            std::iter::successors(node.children().next(), |child| child.next_sibling())
                .map(NodeRef::id)
                .collect();
        let reverse: Vec<_> = std::iter::successors(node.children().next_back(), |child| {
            child.previous_sibling()
        })
        .map(NodeRef::id)
        .collect();
        assert_eq!(forward, children);
        assert_eq!(reverse, children.into_iter().rev().collect::<Vec<_>>());
    }
    for node in tree.nodes() {
        assert_eq!(
            owners.get(&node.id()).copied(),
            node.parent().map(NodeRef::id)
        );
        if node.parent().is_none() {
            assert!(node.next_sibling().is_none());
            assert!(node.previous_sibling().is_none());
        }
    }
    let walked: BTreeSet<_> = tree
        .roots()
        .flat_map(NodeRef::walk)
        .map(NodeRef::id)
        .collect();
    let mut stack: Vec<_> = tree.roots().collect();
    let mut reachable = BTreeSet::new();
    while let Some(node) = stack.pop() {
        assert!(reachable.insert(node.id()));
        stack.extend(node.children());
        let mut ancestor = node;
        while let Some(parent) = ancestor.parent() {
            ancestor = parent;
        }
        assert_eq!(ancestor.kind(), &NodeKind::Root);
    }
    assert_eq!(reachable, walked);
}
