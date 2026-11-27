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
    publication.attach(&mut host, &[]);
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

/// GPUI's subtree builder as the pinned source behaves (crates/gpui/src/window/a11y.rs):
/// an id hashes the host's id, then the key (:335), and a pushed child joins the
/// update and is appended to the host's children (:447), as an element's node is (:429).
struct GpuiHost {
    id: accesskit::NodeId,
    host: Node,
    nodes: Vec<(accesskit::NodeId, Node)>,
}

impl GpuiHost {
    /// The surface div's node with the bounds GPUI gives it (crates/gpui/src/element.rs:440),
    /// once its element children pushed `elements` onto it.
    fn new(elements: Vec<(accesskit::NodeId, Node)>) -> Self {
        let mut host = Node::new(Role::Group);
        host.set_bounds(accesskit::Rect {
            x0: 0.0,
            y0: 0.0,
            x1: 800.0,
            y1: 600.0,
        });
        for (element, _) in &elements {
            host.push_child(*element);
        }
        Self {
            id: accesskit::NodeId(1),
            host,
            nodes: elements,
        }
    }

    /// The window's update once `emit` ran: GPUI's root, the host and every pushed node.
    fn update(self) -> accesskit::TreeUpdate {
        let mut root = Node::new(Role::Window);
        root.set_children(vec![self.id]);
        let mut nodes = self.nodes;
        nodes.extend([(accesskit::NodeId(0), root), (self.id, self.host)]);
        accesskit::TreeUpdate {
            tree_id: accesskit::TreeId::ROOT,
            nodes,
            tree: Some(accesskit::Tree::new(accesskit::NodeId(0))),
            focus: self.id,
        }
    }
}

impl HostBuilder for GpuiHost {
    fn synthetic_node_id(&self, key: impl std::hash::Hash) -> accesskit::NodeId {
        use std::hash::{Hash, Hasher};
        let mut hasher = std::hash::DefaultHasher::default();
        self.id.0.hash(&mut hasher);
        key.hash(&mut hasher);
        accesskit::NodeId(hasher.finish())
    }

    fn push_child(&mut self, id: accesskit::NodeId, node: Node) -> bool {
        if self.nodes.iter().any(|(pushed, _)| *pushed == id) {
            return false;
        }
        self.host.push_child(id);
        self.nodes.push((id, node));
        true
    }

    fn parent_node(&mut self) -> &mut Node {
        &mut self.host
    }
}

/// A snapshot of one button, the retained tree's only root.
fn one_button() -> Snapshot {
    let mut snapshot = Snapshot::default();
    snapshot.append(
        id(65_536),
        Node::new(Role::Button),
        actions::Actions::default(),
        None,
    );
    snapshot
}

/// One surface frame: `snapshot` and `notice` emitted under a host GPUI gave
/// `elements` first.
fn host_frame(
    snapshot: Snapshot,
    elements: Vec<(accesskit::NodeId, Node)>,
    notice: Option<Node>,
) -> accesskit::TreeUpdate {
    let shared = SharedSnapshot(Rc::new(RefCell::new(Shared {
        snapshot: Some(FrameSnapshot::Fresh(snapshot)),
        targets: Vec::new(),
    })));
    let mut host = GpuiHost::new(elements);
    shared.emit(&mut host, notice);
    host.update()
}

/// The host's children in the consumer, by tree-local id.
fn host_children(consumer: &accesskit_consumer::Tree) -> Vec<accesskit::NodeId> {
    consumer
        .state()
        .node_by_tree_local_id(accesskit::NodeId(1), accesskit::TreeId::ROOT)
        .expect("the host is published")
        .children()
        .map(|child| child.locate().0)
        .collect()
}

#[test]
fn a_node_a_gpui_element_gave_the_host_keeps_its_parent_after_the_tree_is_published() {
    let model = GpuiHost::new(Vec::new());
    let button = model.synthetic_node_id(actions::ActionTarget::from(id(65_536)));
    // A GPUI element with an id and a role under the host, as the stop notice's div was.
    let element = accesskit::NodeId(2);
    let mut alert = Node::new(Role::Alert);
    alert.set_label("Stopped");
    let mut consumer =
        accesskit_consumer::Tree::new(host_frame(one_button(), Vec::new(), None), true);
    consumer.update_and_process_changes(
        host_frame(one_button(), vec![(element, alert)], None),
        &mut Changes::default(),
    );
    assert_eq!(host_children(&consumer), [button, element]);
    let published = consumer
        .state()
        .node_by_tree_local_id(element, accesskit::TreeId::ROOT)
        .expect("the element's node is published");
    assert_eq!(published.role(), Role::Alert);
    assert_eq!(published.label().as_deref(), Some("Stopped"));
}

#[test]
fn the_stop_notice_is_an_assertive_alert_after_the_tree_announced_once() {
    use crate::stopped::{STOPPED_TEXT, announcement};
    let model = GpuiHost::new(Vec::new());
    let button = model.synthetic_node_id(actions::ActionTarget::from(id(65_536)));
    let notice = model.synthetic_node_id(NOTICE_KEY);
    let mut consumer =
        accesskit_consumer::Tree::new(host_frame(one_button(), Vec::new(), None), true);
    assert_eq!(host_children(&consumer), [button]);
    let mut stopped = super::semantics_tests::LiveAnnouncements::default();
    consumer.update_and_process_changes(
        host_frame(one_button(), Vec::new(), Some(announcement())),
        &mut stopped,
    );
    assert_eq!(stopped.0, [STOPPED_TEXT]);
    assert_eq!(host_children(&consumer), [button, notice]);
    let published = consumer
        .state()
        .node_by_tree_local_id(notice, accesskit::TreeId::ROOT)
        .expect("the notice is published");
    assert_eq!(published.role(), Role::Alert);
    assert_eq!(published.label().as_deref(), Some(STOPPED_TEXT));
    assert_eq!(published.live(), accesskit::Live::Assertive);
    assert_eq!(
        published.bounding_box(),
        Some(accesskit::Rect {
            x0: 0.0,
            y0: 0.0,
            x1: 800.0,
            y1: 600.0,
        })
    );
    assert_eq!(
        accesskit_consumer::common_filter(&published),
        accesskit_consumer::FilterResult::Include
    );
    // Every later frame republishes it under the same id, so it is not announced again.
    let mut later = super::semantics_tests::LiveAnnouncements::default();
    consumer.update_and_process_changes(
        host_frame(one_button(), Vec::new(), Some(announcement())),
        &mut later,
    );
    assert!(later.0.is_empty(), "{:?}", later.0);
    assert_eq!(host_children(&consumer), [button, notice]);
}
