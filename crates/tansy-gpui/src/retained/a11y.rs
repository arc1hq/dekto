//! Synthetic semantics built only for an active platform adapter. Geometry and
//! action routing belong to later stages; all input here is Rust-owned state.
use super::{Renderer, nodes::Content, props};
use gpui::{
    A11ySubtreeBuilder,
    accesskit::{self, Node, Role},
};
#[cfg(debug_assertions)]
use std::collections::HashSet;
use std::{cell::RefCell, rc::Rc};
use tansy_core::{NodeId, Tree};

/// A frame-local handoff: the host drains what its child built in prepaint.
/// Constructed only while accessibility is active, so inactive frames allocate nothing.
#[derive(Clone, Default)]
pub(crate) struct SharedSnapshot(Rc<RefCell<Option<Snapshot>>>);

impl SharedSnapshot {
    pub(crate) fn build(&self, tree: &Tree, renderer: &mut Renderer) {
        renderer.counters.a11y_builds += 1;
        *self.0.borrow_mut() = Some(Snapshot::build(tree, renderer));
    }

    pub(crate) fn emit(&self, builder: &mut A11ySubtreeBuilder<'_>) {
        if let Some(snapshot) = self.0.borrow_mut().take() {
            let mut publication = snapshot.publish(|id| builder.synthetic_node_id(id.get()));
            for (id, node) in publication.nodes.drain(..) {
                let pushed = builder.push_child(id, node);
                debug_assert!(pushed, "synthetic identities are unique within the host");
            }
            // push_child appends every node to the host. Overwrite that flat list
            // after all pushes, or descendants would have two parents.
            publication.attach(builder.parent_node());
        }
    }
}

#[derive(Clone, Copy)]
struct Index(usize);

struct Entry {
    id: NodeId,
    node: Node,
    children: Vec<Index>,
}

/// Entries can only be appended under an earlier entry (or the host). Each append
/// creates exactly one incoming edge, so cycles, orphans and multiple parents cannot
/// be expressed. Indices never escape the private builder.
#[derive(Default)]
struct Snapshot {
    entries: Vec<Entry>,
    roots: Vec<Index>,
    focus: Option<Index>,
    // Debug-only: backs the uniqueness assertion without a per-node insert in release.
    #[cfg(debug_assertions)]
    identities: HashSet<NodeId>,
}

impl Snapshot {
    fn append(&mut self, id: NodeId, node: Node, parent: Option<Index>) -> Index {
        #[cfg(debug_assertions)]
        {
            let fresh = self.identities.insert(id);
            debug_assert!(fresh, "retained traversal visits each identity once");
        }
        let index = Index(self.entries.len());
        self.entries.push(Entry {
            id,
            node,
            children: Vec::new(),
        });
        if let Some(parent) = parent {
            debug_assert!(parent.0 < index.0, "parents precede children");
            self.entry_mut(parent).children.push(index);
        } else {
            self.roots.push(index);
        }
        index
    }

    // Index is issued by append and only references an already inserted entry.
    #[allow(clippy::indexing_slicing)]
    fn entry_mut(&mut self, index: Index) -> &mut Entry {
        debug_assert!(index.0 < self.entries.len());
        &mut self.entries[index.0]
    }

    fn build(tree: &Tree, renderer: &Renderer) -> Self {
        let mut snapshot = Self::default();
        let mut pending = vec![(renderer.root, None)];
        while let Some((slot, parent)) = pending.pop() {
            let state = renderer.nodes.get(slot);
            if state.hidden {
                continue;
            }
            let node = tree
                .get(state.id)
                .unwrap_or_else(|| unreachable!("retained nodes name live core nodes"));
            let properties = props(node);
            let semantic = match &state.content {
                Content::Paragraph(paragraph) => {
                    let mut node = Node::new(Role::Label);
                    node.set_value(paragraph.content());
                    Some(node)
                }
                Content::View if properties.is_some_and(|props| props.press) => {
                    Some(Node::new(Role::Button))
                }
                Content::View if properties.is_some_and(|props| props.focusable) => {
                    Some(Node::new(Role::Group))
                }
                Content::Root | Content::View => None,
            };
            let parent = if let Some(node) = semantic {
                let index = snapshot.append(state.id, node, parent);
                if renderer.focus.target == Some(state.id) {
                    snapshot.focus = Some(index);
                }
                Some(index)
            } else {
                parent
            };
            // Unlike core child lists, these links contain only realised rows.
            pending.extend(state.children.iter().rev().map(|&child| (child, parent)));
        }
        snapshot
    }

    fn publish(self, mut map: impl FnMut(NodeId) -> accesskit::NodeId) -> Publication {
        let ids: Vec<_> = self.entries.iter().map(|entry| map(entry.id)).collect();
        // The index space is created exclusively by append, in lockstep with ids.
        #[allow(clippy::indexing_slicing)]
        let resolve = |index: Index| ids[index.0];
        let roots = self.roots.into_iter().map(resolve).collect();
        let focus = self.focus.map(resolve);
        let nodes = self
            .entries
            .into_iter()
            .zip(&ids)
            .map(|(mut entry, &id)| {
                entry
                    .node
                    .set_children(entry.children.into_iter().map(resolve).collect::<Vec<_>>());
                (id, entry.node)
            })
            .collect();
        Publication {
            nodes,
            roots,
            focus,
        }
    }
}

struct Publication {
    nodes: Vec<(accesskit::NodeId, Node)>,
    roots: Vec<accesskit::NodeId>,
    focus: Option<accesskit::NodeId>,
}

impl Publication {
    fn attach(&self, host: &mut Node) {
        host.set_children(self.roots.clone());
        if let Some(focus) = self.focus {
            host.set_active_descendant(focus);
        } else {
            host.clear_active_descendant();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tansy_core::{Batch, Kind, Op, PROTOCOL_VERSION, Props};

    fn id(value: u64) -> NodeId {
        NodeId::new(value).unwrap_or_else(|error| unreachable!("test identity: {error}"))
    }

    fn tree(ops: Vec<Op>) -> Tree {
        let mut tree = Tree::default();
        tree.add_root(id(0))
            .unwrap_or_else(|error| unreachable!("test root: {error}"));
        tree.apply(Batch {
            version: PROTOCOL_VERSION,
            ops,
        })
        .unwrap_or_else(|error| unreachable!("test batch: {error}"));
        tree
    }

    fn create(value: u64, kind: Kind, parent: u64) -> Vec<Op> {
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

    fn update(snapshot: Snapshot) -> accesskit::TreeUpdate {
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
        let first = update(Snapshot::build(&tree, &renderer));
        let second = update(Snapshot::build(&tree, &renderer));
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
                .unwrap_or_else(|| unreachable!("published test node"))
                .value()
                .as_deref(),
            Some("Save file")
        );
        assert_eq!(
            state
                .node_by_tree_local_id(accesskit::NodeId(65_537), accesskit::TreeId::ROOT)
                .unwrap_or_else(|| unreachable!("published test node"))
                .role(),
            Role::Button
        );
        assert_eq!(
            state
                .node_by_tree_local_id(accesskit::NodeId(65_544), accesskit::TreeId::ROOT)
                .unwrap_or_else(|| unreachable!("published test node"))
                .role(),
            Role::Group
        );
        assert_eq!(
            state
                .node_by_tree_local_id(accesskit::NodeId(65_538), accesskit::TreeId::ROOT)
                .unwrap_or_else(|| unreachable!("published test node"))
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
    struct Changes {
        updated: usize,
        removed: usize,
    }

    impl accesskit_consumer::TreeChangeHandler for Changes {
        fn node_added(&mut self, _: &accesskit_consumer::Node<'_>) {}

        fn node_updated(
            &mut self,
            _: &accesskit_consumer::Node<'_>,
            _: &accesskit_consumer::Node<'_>,
        ) {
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
        let parent = snapshot.append(id(65_536), Node::new(Role::Button), None);
        let child = snapshot.append(id(65_537), Node::new(Role::Label), Some(parent));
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
        let parent = snapshot.append(id(65_536), Node::new(Role::Group), None);
        for offset in 1..=20_000 {
            snapshot.append(id(65_536 + offset), Node::new(Role::Button), Some(parent));
        }
        let mut cursor = parent;
        for offset in 20_001..=25_000 {
            cursor = snapshot.append(id(65_536 + offset), Node::new(Role::Group), Some(cursor));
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
        let consumer =
            accesskit_consumer::Tree::new(update(Snapshot::build(&tree, &renderer)), true);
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
                .unwrap_or_else(|| unreachable!("published test node"))
                .children()
                .count(),
            0
        );
    }
}

#[cfg(test)]
mod frame_tests {
    use super::*;
    use crate::{Options, application::Surface};
    use gpui::TestAppContext;
    use tansy_core::{
        Batch, ItemExtent, Kind, Length, ListAxis, ListConfig, NonNegative, Op, Overscan,
        PROTOCOL_VERSION, Props, Style,
    };

    #[test]
    fn inactive_frames_build_nothing_and_active_builder_visits_only_realised_rows()
    -> Result<(), Box<dyn std::error::Error>> {
        let root = NodeId::new(0)?;
        let list = NodeId::new(65_536)?;
        let mut tree = Tree::default();
        tree.add_root(root)?;
        let mut app = TestAppContext::single();
        let (entity, cx) = app.add_window_view(move |window, cx| {
            Surface::new(
                tree,
                root,
                Options::default().background,
                Rc::new(|_| {}),
                window,
                cx,
            )
        });
        let mut ops = vec![
            Op::Create {
                id: list,
                kind: Kind::View(Props {
                    list: Some(Box::new(ListConfig {
                        axis: ListAxis::Vertical,
                        item_extent: ItemExtent::new(20.0)?,
                        overscan: Some(Overscan::new(0.0)?),
                    })),
                    style: Style {
                        width: Some(Length::Points(NonNegative::new(200.0)?)),
                        height: Some(Length::Points(NonNegative::new(100.0)?)),
                        ..Style::default()
                    },
                    ..Props::default()
                }),
            },
            Op::Append {
                parent: root,
                child: list,
            },
        ];
        for offset in 0..20_000 {
            let row = NodeId::new(65_537 + offset)?;
            ops.extend([
                Op::Create {
                    id: row,
                    kind: Kind::View(Props {
                        press: true,
                        ..Props::default()
                    }),
                },
                Op::Append {
                    parent: list,
                    child: row,
                },
            ]);
        }
        cx.update(|window, cx| {
            assert!(!window.is_a11y_active());
            entity.update(cx, |surface, cx| {
                surface.apply(
                    Batch {
                        version: PROTOCOL_VERSION,
                        ops,
                    },
                    cx,
                )
            })
        })?;
        for _ in 0..3 {
            cx.update(|_, cx| entity.update(cx, |_, cx| cx.notify()));
        }
        cx.update(|_, cx| {
            let surface = entity.read(cx);
            assert!(surface.renderer.frames() > 0);
            assert_eq!(surface.renderer.counters().a11y_builds, 0);
            let realised = surface.renderer.list_window(list);
            assert_eq!(realised.len(), 5);
            let snapshot = Snapshot::build(&surface.tree, &surface.renderer);
            assert_eq!(
                snapshot
                    .entries
                    .iter()
                    .map(|entry| entry.id)
                    .collect::<Vec<_>>(),
                realised
            );
            let _consumer = accesskit_consumer::Tree::new(tests_update(snapshot), true);
        });
        Ok(())
    }

    fn tests_update(snapshot: Snapshot) -> accesskit::TreeUpdate {
        let publication = snapshot.publish(|id| accesskit::NodeId(id.get()));
        let mut root = Node::new(Role::Window);
        publication.attach(&mut root);
        let mut nodes = publication.nodes;
        nodes.push((accesskit::NodeId(0), root));
        accesskit::TreeUpdate {
            tree_id: accesskit::TreeId::ROOT,
            nodes,
            tree: Some(accesskit::Tree::new(accesskit::NodeId(0))),
            focus: accesskit::NodeId(0),
        }
    }
}
