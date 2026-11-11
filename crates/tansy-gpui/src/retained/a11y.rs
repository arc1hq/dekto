//! Synthetic semantics and physical window geometry built only for an active
//! platform adapter. All input here is Rust-owned state.
use super::{Renderer, layout::Origin, nodes::Content, props};
use gpui::{
    A11ySubtreeBuilder, Bounds, Pixels,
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
    pub(crate) fn build(
        &self,
        tree: &Tree,
        renderer: &mut Renderer,
        bounds: Bounds<Pixels>,
        scale: f32,
    ) {
        renderer.counters.a11y_builds += 1;
        *self.0.borrow_mut() = Some(Snapshot::build(tree, renderer, bounds, scale));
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

#[cfg(test)]
impl Renderer {
    /// Physical snapshot bounds for checking the shared paint geometry in native tests.
    pub(crate) fn accessibility_bounds(
        &self,
        tree: &Tree,
        node: NodeId,
        viewport: Bounds<Pixels>,
        scale: f32,
    ) -> Option<accesskit::Rect> {
        Snapshot::build(tree, self, viewport, scale)
            .entries
            .into_iter()
            .find(|entry| entry.id == node)
            .and_then(|entry| entry.node.bounds())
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

    fn build(tree: &Tree, renderer: &Renderer, bounds: Bounds<Pixels>, scale: f32) -> Self {
        let mut snapshot = Self::default();
        let origin = Origin {
            x: f32::from(bounds.origin.x) * scale,
            y: f32::from(bounds.origin.y) * scale,
        };
        let mut pending = vec![(renderer.root, None, origin)];
        while let Some((slot, parent, origin)) = pending.pop() {
            let state = renderer.nodes.get(slot);
            if state.hidden {
                continue;
            }
            let node = tree
                .get(state.id)
                .unwrap_or_else(|| unreachable!("retained nodes name live core nodes"));
            let placement = renderer.placement(slot);
            let (absolute, bounds) = origin.place(placement, scale);
            let child_origin = state.scroll.as_deref().map_or(absolute, |scroll| {
                if matches!(scroll, super::scroll::ScrollState::List { .. }) {
                    absolute
                } else {
                    absolute.scrolled(scroll.drawing_offset(), scale)
                }
            });
            let properties = props(node);
            let semantic = match &state.content {
                Content::Paragraph(paragraph) => {
                    let mut node = Node::new(Role::Label);
                    node.set_value(paragraph.content());
                    Some(node)
                }
                Content::View | Content::Image(_)
                    if properties.is_some_and(|props| props.press) =>
                {
                    Some(Node::new(Role::Button))
                }
                Content::View | Content::Image(_)
                    if properties.is_some_and(|props| props.focusable) =>
                {
                    Some(Node::new(Role::Group))
                }
                Content::Input(_) => {
                    let mut node = Node::new(Role::TextInput);
                    let edit = tree
                        .edit_state(state.id)
                        .unwrap_or_else(|| unreachable!("a TextInput owns edit state"));
                    node.set_value(edit.text());
                    Some(node)
                }
                // common_filter skips GenericContainer parents, so even a purely
                // structural clip needs a Group to retain its clipping boundary.
                Content::View | Content::Image(_) if state.clips => Some(Node::new(Role::Group)),
                Content::Root | Content::View | Content::Image(_) => None,
            };
            let parent = if let Some(mut node) = semantic {
                node.set_bounds(physical_bounds(bounds, scale));
                if state.clips {
                    node.set_clips_children();
                }
                let index = snapshot.append(state.id, node, parent);
                if renderer.focus.target == Some(state.id) {
                    snapshot.focus = Some(index);
                }
                Some(index)
            } else {
                parent
            };
            // Unlike core child lists, these links contain only realised rows.
            pending.extend(
                state
                    .children
                    .iter()
                    .rev()
                    .map(|&child| (child, parent, child_origin)),
            );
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

// GPUI synthetic nodes pass through unchanged. Bounds do not translate children;
// keep every node in physical window space and leave transforms unset.
fn physical_bounds(bounds: Bounds<Pixels>, scale: f32) -> accesskit::Rect {
    accesskit::Rect {
        x0: f64::from(f32::from(bounds.left()) * scale),
        y0: f64::from(f32::from(bounds.top()) * scale),
        x1: f64::from(f32::from(bounds.right()) * scale),
        y1: f64::from(f32::from(bounds.bottom()) * scale),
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

    pub(super) fn id(value: u64) -> NodeId {
        NodeId::new(value).unwrap_or_else(|error| unreachable!("test identity: {error}"))
    }

    pub(super) fn tree(ops: Vec<Op>) -> Tree {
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

    // Bounds come from the shared paint geometry like every other node (see the
    // geometry tests below); this checks only what is specific to inputs.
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
            let snapshot =
                Snapshot::build(&surface.tree, &surface.renderer, Bounds::default(), 2.0);
            assert_eq!(
                snapshot
                    .entries
                    .iter()
                    .filter(|entry| entry.id != list)
                    .map(|entry| entry.id)
                    .collect::<Vec<_>>(),
                realised
            );
            let _consumer = accesskit_consumer::Tree::new(tests_update(snapshot), true);
        });
        Ok(())
    }

    fn geometry_tree() -> Result<Tree, Box<dyn std::error::Error>> {
        use tansy_core::Scroll;
        let points = |value| NonNegative::new(value).map(Length::Points);
        let view = |height, scroll, press| -> Result<Kind, Box<dyn std::error::Error>> {
            Ok(Kind::View(Props {
                scroll,
                press,
                style: Style {
                    width: Some(points(180.0)?),
                    height: Some(points(height)?),
                    shrink: Some(NonNegative::new(0.0)?),
                    ..Style::default()
                },
                ..Props::default()
            }))
        };
        let Kind::View(mut outer_props) = view(100.0, Scroll::Vertical, false)? else {
            unreachable!("view fixture")
        };
        outer_props.style.width = Some(points(200.0)?);
        let mut ops = tests::create(65_536, Kind::View(outer_props), 0);
        // An unlabelled nested scroller must still be published as a clipping parent.
        ops.extend(tests::create(
            65_537,
            view(60.0, Scroll::Vertical, false)?,
            65_536,
        ));
        for index in 0..12 {
            ops.extend(tests::create(
                65_540 + index,
                view(20.0, Scroll::None, true)?,
                65_537,
            ));
        }
        let Kind::View(mut list_props) = view(60.0, Scroll::None, false)? else {
            unreachable!("view fixture")
        };
        list_props.list = Some(Box::new(ListConfig {
            axis: ListAxis::Vertical,
            item_extent: ItemExtent::new(20.0)?,
            overscan: Some(Overscan::new(80.0)?),
        }));
        ops.extend(tests::create(65_552, Kind::View(list_props), 65_536));
        for index in 0..20 {
            ops.extend(tests::create(
                65_560 + index,
                view(20.0, Scroll::None, true)?,
                65_552,
            ));
        }
        ops.extend(tests::create(
            65_580,
            view(200.0, Scroll::None, false)?,
            65_536,
        ));
        Ok(tests::tree(ops))
    }

    struct GeometryState {
        tree: Tree,
        renderer: Renderer,
        snapshot: Option<Snapshot>,
    }

    struct GeometryView(Rc<RefCell<GeometryState>>);

    impl gpui::Render for GeometryView {
        fn render(
            &mut self,
            _: &mut gpui::Window,
            _: &mut gpui::Context<Self>,
        ) -> impl gpui::IntoElement {
            use gpui::Styled;
            let prepaint = self.0.clone();
            let paint = self.0.clone();
            gpui::canvas(
                move |bounds, window, _| {
                    // Nonzero fractional origin catches host-relative coordinates
                    // and verifies that absolute edges use the paint snapping rule.
                    let bounds = Bounds {
                        origin: bounds.origin + gpui::point(gpui::px(13.25), gpui::px(9.75)),
                        size: bounds.size,
                    };
                    let mut state = prepaint.borrow_mut();
                    let GeometryState {
                        tree,
                        renderer,
                        snapshot,
                    } = &mut *state;
                    renderer.layout(tree, bounds, window);
                    *snapshot = Some(Snapshot::build(
                        tree,
                        renderer,
                        bounds,
                        window.scale_factor(),
                    ));
                    bounds
                },
                move |_, bounds, window, cx| {
                    let mut state = paint.borrow_mut();
                    let GeometryState {
                        tree,
                        renderer,
                        snapshot,
                    } = &mut *state;
                    renderer.paint(
                        tree,
                        crate::style::color(Options::default().background),
                        bounds,
                        window,
                        cx,
                    );
                    assert_painted_geometry(
                        snapshot
                            .as_ref()
                            .unwrap_or_else(|| unreachable!("prepaint snapshot")),
                        renderer,
                        window.scale_factor(),
                    );
                },
            )
            .size_full()
        }
    }

    fn assert_painted_geometry(snapshot: &Snapshot, renderer: &Renderer, scale: f32) {
        let mut compared = 0;
        for entry in &snapshot.entries {
            assert!(entry.node.transform().is_none());
            if let Some(painted) = renderer.painted_bounds(entry.id) {
                let expected = accesskit::Rect {
                    x0: f64::from(f32::from(painted.left()) * scale),
                    y0: f64::from(f32::from(painted.top()) * scale),
                    x1: f64::from(f32::from(painted.right()) * scale),
                    y1: f64::from(f32::from(painted.bottom()) * scale),
                };
                assert_eq!(entry.node.bounds(), Some(expected), "node {:?}", entry.id);
                compared += 1;
            }
        }
        assert!(compared >= 5);
    }

    fn geometry_scroll(
        state: &Rc<RefCell<GeometryState>>,
        cx: &mut gpui::VisualTestContext,
        entity: &gpui::Entity<GeometryView>,
        target: u64,
        amount: f32,
        outer: bool,
    ) {
        let mut state = state.borrow_mut();
        let bounds = state
            .renderer
            .painted_bounds(tests::id(target))
            .unwrap_or_else(|| unreachable!("painted target"));
        let position = if outer {
            bounds.origin + gpui::point(gpui::px(190.0), gpui::px(95.0))
        } else {
            bounds.center()
        };
        assert!(
            state
                .renderer
                .scroll(position, gpui::point(gpui::px(0.0), gpui::px(-amount)))
        );
        drop(state);
        cx.update(|_, cx| entity.update(cx, |_, cx| cx.notify()));
    }

    fn geometry_at_scale(scale: f32) -> Result<(), Box<dyn std::error::Error>> {
        use accesskit_consumer::{FilterResult, common_filter};
        let tree = geometry_tree()?;
        let root = NodeId::new(0)?;
        let state = Rc::new(RefCell::new(GeometryState {
            renderer: Renderer::new(&tree, root),
            tree,
            snapshot: None,
        }));
        let mut app = TestAppContext::single();
        let (entity, cx) = app.add_window_view(|_, _| GeometryView(state.clone()));
        cx.simulate_scale_factor_change(scale);
        let initial = state
            .borrow()
            .snapshot
            .as_ref()
            .unwrap_or_else(|| unreachable!("frame snapshot"))
            .entries
            .iter()
            .find(|entry| entry.id.get() == 65_540)
            .unwrap_or_else(|| unreachable!("first row"))
            .node
            .bounds();
        geometry_scroll(&state, cx, &entity, 65_540, 80.0, false);
        geometry_scroll(&state, cx, &entity, 65_552, 40.0, false);
        geometry_scroll(&state, cx, &entity, 65_536, 20.0, true);
        cx.update(|window, _| {
            assert_eq!(window.scale_factor().to_bits(), scale.to_bits());
            let second = state
                .borrow_mut()
                .snapshot
                .take()
                .unwrap_or_else(|| unreachable!("frame snapshot"));
            let moved = second
                .entries
                .iter()
                .find(|entry| entry.id.get() == 65_540)
                .unwrap_or_else(|| unreachable!("first row"));
            assert_ne!(moved.node.bounds(), initial);
            // At scale 2, the half-pixel tie crosses zero; snap the final
            // absolute edge, rather than translating an already snapped edge.
            assert_eq!(
                moved.node.bounds().map(|bounds| bounds.y0.to_bits()),
                Some((-90.0 * f64::from(scale)).to_bits())
            );
            let consumer = accesskit_consumer::Tree::new(tests_update(second), true);
            let lookup = |id| {
                consumer
                    .state()
                    .node_by_tree_local_id(accesskit::NodeId(id), accesskit::TreeId::ROOT)
                    .unwrap_or_else(|| unreachable!("published geometry node"))
            };
            for id in [65_536, 65_537, 65_552] {
                assert!(lookup(id).clips_children());
            }
            assert_eq!(common_filter(&lookup(65_540)), FilterResult::ExcludeSubtree);
            assert_eq!(common_filter(&lookup(65_544)), FilterResult::Include);
            // Row 2 was placed by the List override at y=40, then scrolled by
            // 40 inside a List at y=60, itself moved by the outer scroll of 20.
            assert_eq!(
                lookup(65_562)
                    .bounding_box()
                    .unwrap_or_else(|| unreachable!("published geometry node"))
                    .y0
                    .to_bits(),
                ((if scale.to_bits() == 1.0_f32.to_bits() {
                    10.0
                } else {
                    19.0
                }) + 40.0 * f64::from(scale))
                .to_bits()
            );
        });
        Ok(())
    }

    #[test]
    fn prepaint_bounds_match_paint_and_clipping_after_nested_scroll_at_scale_one()
    -> Result<(), Box<dyn std::error::Error>> {
        geometry_at_scale(1.0)
    }

    #[test]
    fn prepaint_bounds_match_paint_and_clipping_after_nested_scroll_at_scale_two()
    -> Result<(), Box<dyn std::error::Error>> {
        geometry_at_scale(2.0)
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
