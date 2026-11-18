use super::*;
use tansy_core::{Batch, Kind, Op, PROTOCOL_VERSION, Props};

pub(super) fn id(value: u64) -> NodeId {
    NodeId::new(value).expect("test identity")
}

pub(super) fn tree(ops: Vec<Op>) -> Tree {
    let mut tree = Tree::default();
    tree.add_root(id(0)).expect("test root");
    tree.apply(Batch {
        version: PROTOCOL_VERSION,
        ops,
    })
    .expect("test batch");
    tree
}

pub(super) fn create(value: u64, kind: Kind, parent: u64) -> Vec<Op> {
    vec![
        Op::Create {
            id: id(value),
            kind,
        },
        Op::Append {
            parent: id(parent),
            child: id(value),
        },
    ]
}

pub(super) fn update(snapshot: Snapshot) -> accesskit::TreeUpdate {
    let publication = snapshot.publish(|id| accesskit::NodeId(id.get()));
    let mut host = Node::new(Role::Group);
    host.set_active_descendant(accesskit::NodeId(u64::MAX));
    // Model GPUI's intermediate flat parent list before the final overwrite.
    host.set_children(
        publication
            .nodes
            .iter()
            .map(|(id, _)| *id)
            .collect::<Vec<_>>(),
    );
    publication.attach(&mut host);
    let mut root = Node::new(Role::Window);
    root.set_children(vec![accesskit::NodeId(1)]);
    let mut nodes = publication.nodes;
    nodes.extend([(accesskit::NodeId(0), root), (accesskit::NodeId(1), host)]);
    accesskit::TreeUpdate {
        tree_id: accesskit::TreeId::ROOT,
        nodes,
        tree: Some(accesskit::Tree::new(accesskit::NodeId(0))),
        focus: accesskit::NodeId(1),
    }
}

// Bounds come from the shared paint geometry like every other node (see the
// geometry tests below); this checks only what is specific to inputs.
#[test]
fn multiline_inputs_publish_textarea_for_implicit_and_declared_textbox_roles()
-> Result<(), Box<dyn std::error::Error>> {
    for declared in [None, Some(AccessibilityRole::TextBox)] {
        let mut props = tansy_core::TextInputProps {
            multiline: Some(tansy_core::Multiline::new(
                tansy_core::InputEnter::Newline,
                1,
                None,
            )?),
            ..tansy_core::TextInputProps::default()
        };
        props.props.accessibility = Some(Box::new(Accessibility {
            role: declared,
            ..Accessibility::default()
        }));
        let tree = tree(create(65_536, Kind::TextInput(Box::new(props)), 0));
        let renderer = Renderer::new(&tree, id(0));
        let published = update(Snapshot::build(&tree, &renderer, Bounds::default(), 1.0));
        let node = published
            .nodes
            .iter()
            .find(|(node, _)| *node == accesskit::NodeId(65_536))
            .ok_or("input")?;
        assert_eq!(node.1.role(), Role::MultilineTextInput);
    }
    Ok(())
}

#[test]
fn text_input_publishes_its_live_value_not_its_placeholder() {
    let props = tansy_core::TextInputProps {
        default_value: "draft".into(),
        placeholder: "never the value".into(),
        ..tansy_core::TextInputProps::default()
    };
    let tree = tree(create(65_536, Kind::TextInput(Box::new(props)), 0));
    let renderer = Renderer::new(&tree, id(0));
    let published = update(Snapshot::build(&tree, &renderer, Bounds::default(), 1.0));
    let node = published
        .nodes
        .iter()
        .find(|(node, _)| *node == accesskit::NodeId(65_536))
        .map_or_else(
            || unreachable!("published test input"),
            |(_, node)| node.clone(),
        );
    assert_eq!(node.role(), Role::TextInput);
    assert_eq!(node.value(), Some("draft"));
    assert_eq!(node.placeholder(), Some("never the value"));
}

#[test]
fn builder_flattens_containers_omits_hidden_and_uses_cached_paragraph_text() {
    let mut ops = create(65_536, Kind::View(Props::default()), 0);
    ops.extend(create(
        65_537,
        Kind::View(Props {
            press: true,
            focusable: true,
            ..Props::default()
        }),
        65_536,
    ));
    ops.extend(create(65_538, Kind::Text(Props::default()), 65_537));
    ops.extend(create(65_539, Kind::Raw("Save ".into()), 65_538));
    ops.extend(create(
        65_540,
        Kind::Text(Props {
            focusable: true,
            ..Props::default()
        }),
        65_538,
    ));
    ops.extend(create(65_541, Kind::Raw("file".into()), 65_540));
    ops.extend(create(
        65_542,
        Kind::View(Props {
            hidden: true,
            ..Props::default()
        }),
        0,
    ));
    ops.extend(create(
        65_543,
        Kind::View(Props {
            focusable: true,
            ..Props::default()
        }),
        65_542,
    ));
    ops.extend(create(
        65_544,
        Kind::View(Props {
            focusable: true,
            ..Props::default()
        }),
        0,
    ));
    let tree = tree(ops);
    let mut renderer = Renderer::new(&tree, id(0));
    renderer.focus.target = Some(id(65_537));
    let first = update(Snapshot::build(&tree, &renderer, Bounds::default(), 1.0));
    let second = update(Snapshot::build(&tree, &renderer, Bounds::default(), 1.0));
    assert_eq!(
        first.nodes, second.nodes,
        "stable identities and semantic data"
    );
    let consumer = accesskit_consumer::Tree::new(first, true);
    let state = consumer.state();
    assert_eq!(
        state.focus().and_then(|node| state.locate_node(node.id())),
        Some((accesskit::NodeId(65_537), accesskit::TreeId::ROOT))
    );
    assert_eq!(
        state
            .node_by_tree_local_id(accesskit::NodeId(65_538), accesskit::TreeId::ROOT)
            .expect("published test node")
            .value()
            .as_deref(),
        Some("Save file")
    );
    assert_eq!(
        state
            .node_by_tree_local_id(accesskit::NodeId(65_537), accesskit::TreeId::ROOT)
            .expect("published test node")
            .role(),
        Role::Button
    );
    assert_eq!(
        state
            .node_by_tree_local_id(accesskit::NodeId(65_544), accesskit::TreeId::ROOT)
            .expect("published test node")
            .role(),
        Role::Group
    );
    assert_eq!(
        state
            .node_by_tree_local_id(accesskit::NodeId(65_538), accesskit::TreeId::ROOT)
            .expect("published test node")
            .role(),
        Role::Label
    );
    for omitted in [65_536, 65_539, 65_540, 65_541, 65_542, 65_543] {
        assert!(
            state
                .node_by_tree_local_id(accesskit::NodeId(omitted), accesskit::TreeId::ROOT)
                .is_none()
        );
    }
}

#[derive(Default)]
pub(super) struct Changes {
    updated: usize,
    removed: usize,
}

impl accesskit_consumer::TreeChangeHandler for Changes {
    fn node_added(&mut self, _: &accesskit_consumer::Node<'_>) {}

    fn node_updated(&mut self, _: &accesskit_consumer::Node<'_>, _: &accesskit_consumer::Node<'_>) {
        self.updated += 1;
    }

    fn focus_moved(
        &mut self,
        _: Option<&accesskit_consumer::Node<'_>>,
        _: Option<&accesskit_consumer::Node<'_>>,
    ) {
    }

    fn node_removed(&mut self, _: &accesskit_consumer::Node<'_>) {
        self.removed += 1;
    }
}

#[test]
fn successive_frames_replace_the_host_children_and_focus_without_orphans() {
    let mut snapshot = Snapshot::default();
    let parent = snapshot.append(
        id(65_536),
        Node::new(Role::Button),
        actions::Actions::default(),
        None,
    );
    let child = snapshot.append(
        id(65_537),
        Node::new(Role::Label),
        actions::Actions::default(),
        Some(parent),
    );
    snapshot.focus = Some(child);
    let mut consumer = accesskit_consumer::Tree::new(update(snapshot), true);
    let mut changes = Changes::default();
    consumer.update_and_process_changes(update(Snapshot::default()), &mut changes);
    assert_eq!(changes.removed, 2);
    assert_eq!(
        consumer
            .state()
            .focus()
            .and_then(|node| consumer.state().locate_node(node.id())),
        Some((accesskit::NodeId(1), accesskit::TreeId::ROOT))
    );
    let mut unchanged = Changes::default();
    consumer.update_and_process_changes(update(Snapshot::default()), &mut unchanged);
    assert_eq!(unchanged.updated, 0);
    assert_eq!(unchanged.removed, 0);
}

#[test]
fn wide_and_deep_snapshots_load_in_consumer_with_one_parent_per_node() {
    let mut snapshot = Snapshot::default();
    let parent = snapshot.append(
        id(65_536),
        Node::new(Role::Group),
        actions::Actions::default(),
        None,
    );
    for offset in 1..=20_000 {
        snapshot.append(
            id(65_536 + offset),
            Node::new(Role::Button),
            actions::Actions::default(),
            Some(parent),
        );
    }
    let mut cursor = parent;
    for offset in 20_001..=25_000 {
        cursor = snapshot.append(
            id(65_536 + offset),
            Node::new(Role::Group),
            actions::Actions::default(),
            Some(cursor),
        );
    }
    snapshot.focus = Some(cursor);
    let consumer = accesskit_consumer::Tree::new(update(snapshot), true);
    assert_eq!(
        consumer
            .state()
            .focus()
            .and_then(|node| consumer.state().locate_node(node.id())),
        Some((accesskit::NodeId(90_536), accesskit::TreeId::ROOT))
    );
}

#[test]
fn unpublished_focus_falls_back_to_host_and_empty_snapshot_clears_children() {
    let tree = tree(Vec::new());
    let mut renderer = Renderer::new(&tree, id(0));
    renderer.focus.target = Some(id(65_536));
    let consumer = accesskit_consumer::Tree::new(
        update(Snapshot::build(&tree, &renderer, Bounds::default(), 1.0)),
        true,
    );
    assert_eq!(
        consumer
            .state()
            .focus()
            .and_then(|node| consumer.state().locate_node(node.id())),
        Some((accesskit::NodeId(1), accesskit::TreeId::ROOT))
    );
    assert_eq!(
        consumer
            .state()
            .node_by_tree_local_id(accesskit::NodeId(1), accesskit::TreeId::ROOT)
            .expect("published test node")
            .children()
            .count(),
        0
    );
}
