use super::*;
use crate::tests::OpenActive;
use crate::{Options, application::Surface};
use dekto_core::{
    Batch, ItemExtent, Kind, Length, ListAxis, ListConfig, NonNegative, Op, Overscan,
    PROTOCOL_VERSION, Props, Style,
};
use gpui::TestAppContext;

fn frame_list_config() -> Result<Box<ListConfig>, dekto_core::ValueError> {
    Ok(Box::new(ListConfig {
        outline: false,
        row_metadata: dekto_core::ListMetadata::default(),
        reorder: false,
        selection: None,
        windowed: false,
        axis: ListAxis::Vertical,
        extent: dekto_core::ListExtent::Fixed(ItemExtent::new(20.0)?),
        overscan: Some(Overscan::new(0.0)?),
        stick_to_end: false,
    }))
}

#[test]
fn inactive_frames_build_nothing_and_active_builder_visits_only_rows_in_view()
-> Result<(), Box<dyn std::error::Error>> {
    let root = NodeId::new(0)?;
    let list = NodeId::new(65_536)?;
    let mut tree = Tree::default();
    tree.add_root(root)?;
    let mut app = TestAppContext::single();
    let (entity, cx) = app.add_active_window_view(move |window, cx| {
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
                list: Some(frame_list_config()?),
                style: Style {
                    width: Some(Length::Points(NonNegative::new(200.0)?)),
                    height: Some(Length::Points(NonNegative::new(100.0)?)),
                    ..Style::default()
                }
                .into(),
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
                    accessibility: Some(Box::new(row_declaration(offset)?)),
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
    // An accessibility-only commit is no reason to build either.
    relabel_first_row(cx, &entity)?;
    cx.update(|_, cx| entity.update(cx, |_, cx| cx.notify()));
    let neighbour = NodeId::new(65_542)?; // Estimated, after the five rows in view.
    cx.update(|_, cx| {
        let surface = entity.read(cx);
        assert!(surface.renderer.frames() > 0);
        assert_eq!(surface.renderer.counters().a11y_builds, 0);
        assert_eq!(surface.renderer.counters().a11y_listeners, 0);
        let realised = surface.renderer.list_window(list);
        assert_eq!(realised.len(), 5);
        let snapshot = Snapshot::build(surface.tree(cx), &surface.renderer, Bounds::default(), 2.0);
        let first = snapshot
            .entries
            .iter()
            .find(|entry| entry.id.get() == 65_537)
            .expect("first row is realised");
        assert_eq!(first.node.label(), Some("Row 1"));
        assert_eq!(first.node.description(), Some("Opens it"));
        assert_eq!(
            snapshot
                .entries
                .iter()
                .filter(|entry| entry.id != list)
                .map(|entry| entry.id)
                .collect::<Vec<_>>(),
            realised.into_iter().chain([neighbour]).collect::<Vec<_>>()
        );
        let _consumer = accesskit_consumer::Tree::new(tests_update(snapshot), true);
    });
    Ok(())
}

fn relabel_first_row(
    cx: &mut gpui::VisualTestContext,
    entity: &gpui::Entity<Surface>,
) -> Result<(), Box<dyn std::error::Error>> {
    let patch = Op::Patch {
        id: NodeId::new(65_537)?,
        props: dekto_core::PropsPatch {
            accessibility: Some(Box::new(dekto_core::Patch::Set(row_declaration(1)?))),
            ..dekto_core::PropsPatch::default()
        },
    };
    cx.update(|_, cx| {
        entity.update(cx, |surface, cx| {
            surface.apply(
                Batch {
                    version: PROTOCOL_VERSION,
                    ops: vec![patch],
                },
                cx,
            )
        })
    })?;
    Ok(())
}

fn row_declaration(offset: u64) -> Result<dekto_core::Accessibility, Box<dyn std::error::Error>> {
    Ok(dekto_core::Accessibility {
        label: dekto_core::AccessibilityText::new(format!("Row {offset}"))?,
        hint: dekto_core::AccessibilityText::new("Opens it".into())?,
        ..dekto_core::Accessibility::default()
    })
}

fn geometry_tree() -> Result<Tree, Box<dyn std::error::Error>> {
    use dekto_core::Scroll;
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
            }
            .into(),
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
        outline: false,
        row_metadata: dekto_core::ListMetadata::default(),
        reorder: false,
        selection: None,
        windowed: false,
        axis: ListAxis::Vertical,
        extent: dekto_core::ListExtent::Fixed(ItemExtent::new(20.0)?),
        overscan: Some(Overscan::new(80.0)?),
        stick_to_end: false,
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
                    renderer.window_fill(Options::default().background),
                    bounds,
                    window,
                    cx,
                );
                assert_painted_geometry(
                    snapshot.as_ref().expect("prepaint snapshot"),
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
        .expect("painted target");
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
    let (entity, cx) = app.add_active_window_view(|_, _| GeometryView(state.clone()));
    cx.simulate_scale_factor_change(scale);
    let initial = state
        .borrow()
        .snapshot
        .as_ref()
        .expect("frame snapshot")
        .entries
        .iter()
        .find(|entry| entry.id.get() == 65_540)
        .expect("first row")
        .node
        .bounds();
    geometry_scroll(&state, cx, &entity, 65_540, 80.0, false);
    geometry_scroll(&state, cx, &entity, 65_552, 40.0, false);
    geometry_scroll(&state, cx, &entity, 65_536, 20.0, true);
    cx.update(|window, _| {
        assert_eq!(window.scale_factor().to_bits(), scale.to_bits());
        let second = state.borrow_mut().snapshot.take().expect("frame snapshot");
        let moved = second
            .entries
            .iter()
            .find(|entry| entry.id.get() == 65_540)
            .expect("first row");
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
                .expect("published geometry node")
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
                .expect("published geometry node")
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
    publication.attach(&mut root, &[]);
    let mut nodes = publication.nodes;
    nodes.push((accesskit::NodeId(0), root));
    accesskit::TreeUpdate {
        tree_id: accesskit::TreeId::ROOT,
        nodes,
        tree: Some(accesskit::Tree::new(accesskit::NodeId(0))),
        focus: accesskit::NodeId(0),
    }
}
