//! Split divider accessibility (SV-5): one `Splitter` per divider between its panes
//! in the split's children, its value and range in points, and Increment, Decrement
//! and `SetValue` moving it as a drag would without collapsing a pane.
use super::{AccessibilityAction, SharedSnapshot, actions::ActionTarget};
use crate::application::Surface;
use crate::tests::OpenActive;
use gpui::{
    Bounds, Entity, TestAppContext, VisualTestContext,
    accesskit::{self, Action, Orientation, Role},
};
use std::{cell::RefCell, error::Error, rc::Rc};
use tansy_core::{
    Accessibility, Batch, Direction, Event, EventKind, Kind, Length, NodeId, NonNegative, Op,
    Patch, Props, PropsPatch, Split, SplitPane, SplitPaneRequest, Style, Tree, ViewDeclarations,
};

type TestResult = Result<(), Box<dyn Error>>;

const SPLIT: u64 = 65_536;

const FIRST: u64 = 65_537;

const SECOND: u64 = 65_538;

const THIRD: u64 = 65_539;

const OPEN: f64 = f64::INFINITY;

fn id(value: u64) -> NodeId {
    NodeId::new(value).unwrap_or_else(|error| unreachable!("test identity: {error}"))
}

fn number(value: f64) -> NonNegative {
    NonNegative::new(value).unwrap_or_else(|error| unreachable!("fixture size: {error}"))
}

fn points(value: f64) -> Length {
    Length::Points(number(value))
}

/// A labelled split, so it publishes a group, 601 × 100 or 100 × 601 points with a
/// one-point divider.
fn split(direction: Direction) -> Props {
    ruled(direction, tansy_core::DividerDrag::Adjacent)
}

/// `split` with an explicit drag rule.
fn ruled(direction: Direction, drag: tansy_core::DividerDrag) -> Props {
    let (width, height) = match direction {
        Direction::Row => (601.0, 100.0),
        Direction::Column => (100.0, 601.0),
    };
    Props {
        view: ViewDeclarations {
            split: Some(Split {
                direction,
                split_change: true,
                drag,
                ..Split::default()
            }),
            ..ViewDeclarations::default()
        }
        .into(),
        accessibility: Some(Box::new(Accessibility {
            label: tansy_core::AccessibilityText::new("Editor".into())
                .unwrap_or_else(|error| unreachable!("fixture label: {error}")),
            ..Accessibility::default()
        })),
        style: Style {
            width: Some(points(width)),
            height: Some(points(height)),
            ..Style::default()
        }
        .into(),
        ..Props::default()
    }
}

/// A focusable pane, so it publishes a group, of `size` points within `min..=max`.
fn pane(size: f64, min: f64, max: f64, collapsible: bool) -> Props {
    Props {
        view: ViewDeclarations {
            split_pane: Some(SplitPane {
                min: number(min),
                max: max.is_finite().then(|| number(max)),
                collapsible,
                default_size: Some(number(size)),
                ..SplitPane::default()
            }),
            ..ViewDeclarations::default()
        }
        .into(),
        focusable: true,
        ..Props::default()
    }
}

/// 200 + 1 + 150 + 1 + 249: dividers at 200 and 351.
fn three(direction: Direction) -> Vec<Op> {
    mount(
        split(direction),
        vec![
            pane(200.0, 0.0, OPEN, false),
            pane(150.0, 0.0, OPEN, false),
            pane(249.0, 0.0, OPEN, false),
        ],
    )
}

fn mount(container: Props, panes: Vec<Props>) -> Vec<Op> {
    let mut ops = vec![
        Op::Create {
            id: id(SPLIT),
            kind: Kind::View(container),
        },
        Op::Append {
            parent: id(0),
            child: id(SPLIT),
        },
    ];
    for (offset, props) in (0_u64..).zip(panes) {
        ops.push(Op::Create {
            id: id(FIRST + offset),
            kind: Kind::View(props),
        });
        ops.push(Op::Append {
            parent: id(SPLIT),
            child: id(FIRST + offset),
        });
    }
    ops
}

fn hide(node: u64, hidden: bool) -> Op {
    Op::Patch {
        id: id(node),
        props: PropsPatch {
            hidden: Patch::Set(hidden),
            ..PropsPatch::default()
        },
    }
}

type Events = Rc<RefCell<Vec<Event>>>;

struct Window {
    entity: Entity<Surface>,
    cx: VisualTestContext,
    events: Events,
}

impl Window {
    fn new(app: &mut TestAppContext, ops: Vec<Op>) -> Result<Self, Box<dyn Error>> {
        let events: Events = Rc::default();
        let sink = Rc::clone(&events);
        let (entity, cx) = app.add_active_window_view(|window, cx| {
            window.set_scale_factor(1.0);
            let mut tree = Tree::default();
            tree.add_root(id(0))
                .unwrap_or_else(|error| unreachable!("test root: {error}"));
            Surface::new(
                tree,
                id(0),
                crate::Options::default().background,
                Rc::new(move |event| sink.borrow_mut().push(event)),
                window,
                cx,
            )
        });
        let mut window = Self {
            entity,
            cx: cx.clone(),
            events,
        };
        window.commit(ops)?;
        Ok(window)
    }

    fn commit(&mut self, ops: Vec<Op>) -> TestResult {
        let entity = self.entity.clone();
        self.cx.update(|_, cx| {
            entity.update(cx, |surface, cx| {
                surface.apply(
                    Batch {
                        version: tansy_core::PROTOCOL_VERSION,
                        ops,
                    },
                    cx,
                )
            })
        })?;
        self.cx.run_until_parked();
        Ok(())
    }

    /// Performs `action` on divider `index` through the production listener path,
    /// which draws the frame it requests.
    fn act(&mut self, index: u16, action: AccessibilityAction) {
        let weak = self.entity.downgrade();
        self.cx.update(|window, cx| {
            crate::application::accessibility_action(
                &weak,
                ActionTarget::divider(id(SPLIT), index),
                action,
                window,
                cx,
            );
        });
        self.cx.run_until_parked();
    }

    fn consumer(&mut self) -> accesskit_consumer::Tree {
        let entity = self.entity.clone();
        let update = self.cx.update(|window, cx| {
            let surface = entity.read(cx);
            surface.renderer.accessibility_update(
                &surface.tree,
                Bounds::default(),
                window.scale_factor(),
            )
        });
        accesskit_consumer::Tree::new(update, false)
    }

    /// Pane `node`'s native size and collapse.
    fn pane(&mut self, node: u64) -> Option<(f64, bool)> {
        let entity = self.entity.clone();
        self.cx.update(|_, cx| {
            let state = entity.read(cx).tree.pane_state(id(node))?;
            Some((state.size?.get(), state.collapsed))
        })
    }

    /// The (pane, size) lists and `active` flags of every `split_change` delivered
    /// since the last call; other events are dropped.
    fn snapshots(&mut self) -> Vec<(Vec<(u64, f64)>, bool)> {
        self.events
            .take()
            .into_iter()
            .filter_map(|event| match event.kind {
                EventKind::SplitChange(change) => Some((
                    change
                        .panes()
                        .iter()
                        .map(|pane| (pane.node.get(), pane.size.get()))
                        .collect(),
                    change.active(),
                )),
                _ => None,
            })
            .collect()
    }
}

fn node(consumer: &accesskit_consumer::Tree, node: u64) -> accesskit_consumer::Node<'_> {
    consumer
        .state()
        .node_by_tree_local_id(accesskit::NodeId(node), accesskit::TreeId::ROOT)
        .unwrap_or_else(|| unreachable!("node {node} is published"))
}

/// The platform id divider `index` of the split has in a test snapshot.
fn divider(index: u16) -> u64 {
    ActionTarget::divider(id(SPLIT), index).get()
}

/// The split's published children by platform id.
fn children(consumer: &accesskit_consumer::Tree) -> Vec<u64> {
    node(consumer, SPLIT)
        .children()
        .map(|child| child.locate().0.0)
        .collect()
}

/// A divider's role, orientation, value, minimum, maximum and whether it advertises
/// all three adjustment actions and no Click or Focus.
fn splitter(
    consumer: &accesskit_consumer::Tree,
    index: u16,
) -> (
    Role,
    Option<Orientation>,
    Option<f64>,
    Option<f64>,
    Option<f64>,
    bool,
) {
    let divider = node(consumer, divider(index));
    let data = divider.data();
    (
        divider.role(),
        data.orientation(),
        data.numeric_value(),
        data.min_numeric_value(),
        data.max_numeric_value(),
        [Action::Increment, Action::Decrement, Action::SetValue]
            .into_iter()
            .all(|action| data.supports_action(action))
            && !data.supports_action(Action::Click)
            && !data.supports_action(Action::Focus),
    )
}

#[::core::prelude::v1::test]
fn dividers_publish_as_splitters_between_their_panes() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = Window::new(&mut app, three(Direction::Row))?;
    let consumer = window.consumer();
    assert_eq!(
        children(&consumer),
        [FIRST, divider(0), SECOND, divider(1), THIRD]
    );
    // Divider 0 can move until either neighbour is empty; divider 1 starts after
    // the first pane and its divider.
    assert_eq!(
        splitter(&consumer, 0),
        (
            Role::Splitter,
            Some(Orientation::Vertical),
            Some(200.0),
            Some(0.0),
            Some(350.0),
            true
        )
    );
    assert_eq!(
        splitter(&consumer, 1),
        (
            Role::Splitter,
            Some(Orientation::Vertical),
            Some(351.0),
            Some(201.0),
            Some(600.0),
            true
        )
    );
    // The bounds are the 7-point pointer band centred on the drawn divider.
    let bounds = node(&consumer, divider(0)).data().bounds();
    assert_eq!(
        bounds,
        Some(accesskit::Rect {
            x0: 197.0,
            y0: 0.0,
            x1: 204.0,
            y1: 100.0
        })
    );
    // Hidden and collapsed panes publish nothing and leave no divider or grip behind.
    window.commit(vec![
        hide(SECOND, true),
        Op::SetSplitPane(SplitPaneRequest::new(id(FIRST), None, Some(true))?),
    ])?;
    assert_eq!(children(&window.consumer()), [THIRD]);
    window.commit(vec![hide(SECOND, false)])?;
    assert_eq!(children(&window.consumer()), [SECOND, divider(0), THIRD]);
    // A column split's dividers lie across it.
    let mut app = TestAppContext::single();
    let mut window = Window::new(&mut app, three(Direction::Column))?;
    let consumer = window.consumer();
    assert_eq!(
        splitter(&consumer, 1).1,
        Some(Orientation::Horizontal),
        "a column split's divider is horizontal"
    );
    assert_eq!(splitter(&consumer, 1).2, Some(351.0));
    Ok(())
}

#[::core::prelude::v1::test]
fn adjustments_move_clamp_and_never_collapse_then_post_one_inactive_snapshot() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = Window::new(
        &mut app,
        mount(
            split(Direction::Row),
            vec![
                pane(200.0, 60.0, OPEN, true),
                pane(400.0, 100.0, OPEN, true),
            ],
        ),
    )?;
    assert!(
        window.snapshots().is_empty(),
        "the first resolution posts nothing"
    );
    window.act(0, AccessibilityAction::Increment);
    assert_eq!(window.pane(FIRST), Some((210.0, false)));
    assert_eq!(window.pane(SECOND), Some((390.0, false)));
    assert_eq!(
        window.snapshots(),
        [(vec![(FIRST, 210.0), (SECOND, 390.0)], false)]
    );
    assert_eq!(splitter(&window.consumer(), 0).2, Some(210.0));
    window.act(0, AccessibilityAction::Decrement);
    window.act(0, AccessibilityAction::Decrement);
    assert_eq!(window.pane(FIRST), Some((190.0, false)));
    // SetValue clamps to the trailing pane's minimum and to the leading pane's,
    // and never collapses either collapsible pane however far it asks.
    window.act(0, AccessibilityAction::SetValue(10_000.0));
    assert_eq!(window.pane(FIRST), Some((500.0, false)));
    assert_eq!(window.pane(SECOND), Some((100.0, false)));
    window.act(0, AccessibilityAction::SetValue(-10_000.0));
    assert_eq!(window.pane(FIRST), Some((60.0, false)));
    assert_eq!(window.pane(SECOND), Some((540.0, false)));
    window.act(0, AccessibilityAction::Decrement);
    assert_eq!(window.pane(FIRST), Some((60.0, false)));
    assert_eq!(
        window.snapshots(),
        [
            (vec![(FIRST, 200.0), (SECOND, 400.0)], false),
            (vec![(FIRST, 190.0), (SECOND, 410.0)], false),
            (vec![(FIRST, 500.0), (SECOND, 100.0)], false),
            (vec![(FIRST, 60.0), (SECOND, 540.0)], false),
        ],
        "one snapshot per change; a move at the limit changes and posts nothing"
    );
    // A non-finite target, Click and Focus do nothing.
    window.act(0, AccessibilityAction::SetValue(f64::NAN));
    window.act(0, AccessibilityAction::Click);
    window.act(0, AccessibilityAction::Focus);
    assert_eq!(window.pane(FIRST), Some((60.0, false)));
    assert!(window.snapshots().is_empty());
    Ok(())
}

#[::core::prelude::v1::test]
fn stale_dividers_are_no_ops() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = Window::new(&mut app, three(Direction::Row))?;
    let sizes = |window: &mut Window| [FIRST, SECOND, THIRD].map(|pane| window.pane(pane));
    let initial = sizes(&mut window);
    // An index beyond the dividers.
    window.act(2, AccessibilityAction::Increment);
    assert_eq!(sizes(&mut window), initial);
    assert!(window.snapshots().is_empty());
    // A divider that went away with a hidden pane.
    window.commit(vec![hide(THIRD, true)])?;
    assert_eq!(window.snapshots().len(), 1, "the pane list changed");
    let shown = sizes(&mut window);
    window.act(1, AccessibilityAction::Increment);
    assert_eq!(sizes(&mut window), shown);
    assert!(window.snapshots().is_empty());
    // A hidden split.
    window.commit(vec![hide(SPLIT, true)])?;
    window.act(0, AccessibilityAction::Increment);
    assert_eq!(sizes(&mut window), shown);
    assert!(window.snapshots().is_empty());
    // A destroyed split.
    window.commit(vec![
        Op::Remove {
            parent: id(0),
            child: id(SPLIT),
        },
        Op::Destroy { id: id(SPLIT) },
    ])?;
    window.act(0, AccessibilityAction::Increment);
    assert!(window.snapshots().is_empty());
    Ok(())
}

#[::core::prelude::v1::test]
fn a_value_change_refreshes_the_cached_snapshot_in_place() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = Window::new(&mut app, three(Direction::Row))?;
    let shared = SharedSnapshot::default();
    let entity = window.entity.clone();
    let build = |cx: &mut VisualTestContext| {
        cx.update(|_, cx| {
            entity.update(cx, |surface, _| {
                shared.build(&surface.tree, &mut surface.renderer, Bounds::default(), 1.0);
                surface.renderer.counters().a11y_builds
            })
        })
    };
    let cached = |cx: &mut VisualTestContext| {
        cx.update(|_, cx| {
            entity
                .read(cx)
                .renderer
                .cached_accessibility_node(ActionTarget::divider(id(SPLIT), 0))
                .and_then(|node| node.numeric_value())
        })
    };
    let before = build(&mut window.cx);
    let quiet = build(&mut window.cx);
    assert_eq!(quiet, before + 1, "the first quiet frame caches");
    assert_eq!(cached(&mut window.cx), Some(200.0));
    // The renderer's action path without the frame it would request: the stored
    // sizes move, the layout has not run yet.
    let moved = window.cx.update(|_, cx| {
        entity.update(cx, |surface, _| {
            let Surface { tree, renderer, .. } = surface;
            renderer.accessibility_action(
                tree,
                ActionTarget::divider(id(SPLIT), 0),
                AccessibilityAction::Increment,
            )
        })
    });
    assert!(moved);
    assert_eq!(
        build(&mut window.cx),
        quiet,
        "no rebuild for a value change"
    );
    assert_eq!(cached(&mut window.cx), Some(210.0));
    Ok(())
}

#[test]
fn redraw_divider_ax_actions_draw_without_input() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = Window::new(&mut app, three(Direction::Row))?;
    for (action, width) in [
        (AccessibilityAction::Increment, 210.0),
        (AccessibilityAction::Decrement, 200.0),
    ] {
        let before = window
            .cx
            .update(|_, cx| window.entity.read(cx).renderer.frames());
        window.act(0, action);
        window.cx.update(|_, cx| {
            let surface = window.entity.read(cx);
            assert_eq!(surface.renderer.frames(), before + 1);
            assert_eq!(
                surface
                    .renderer
                    .painted_bounds(id(FIRST))
                    .map(|bounds| f32::from(bounds.size.width)),
                Some(width)
            );
        });
    }
    Ok(())
}

#[::core::prelude::v1::test]
fn last_drag_adjustments_trade_with_the_last_pane() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = Window::new(
        &mut app,
        mount(
            ruled(Direction::Row, tansy_core::DividerDrag::Last),
            vec![
                pane(200.0, 50.0, OPEN, true),
                pane(150.0, 0.0, OPEN, false),
                pane(249.0, 100.0, OPEN, true),
            ],
        ),
    )?;
    let consumer = window.consumer();
    // Divider 0 trades the first pane with the last: 50 up to 200 + 249 - 100.
    let (_, _, value, min, max, _) = splitter(&consumer, 0);
    assert_eq!((value, min, max), (Some(200.0), Some(50.0), Some(349.0)));
    // Divider 1 sits before the last pane, so its range is the adjacent one.
    assert_eq!(splitter(&consumer, 1).3, Some(201.0));
    assert_eq!(splitter(&consumer, 1).4, Some(500.0));
    window.act(0, AccessibilityAction::Increment);
    assert_eq!(window.pane(FIRST), Some((210.0, false)));
    assert_eq!(window.pane(SECOND), Some((150.0, false)));
    assert_eq!(window.pane(THIRD), Some((239.0, false)));
    window.act(0, AccessibilityAction::SetValue(10_000.0));
    assert_eq!(window.pane(FIRST), Some((349.0, false)));
    assert_eq!(window.pane(SECOND), Some((150.0, false)));
    assert_eq!(window.pane(THIRD), Some((100.0, false)));
    window.act(0, AccessibilityAction::SetValue(-10_000.0));
    assert_eq!(window.pane(FIRST), Some((50.0, false)));
    assert_eq!(window.pane(THIRD), Some((399.0, false)));
    assert_eq!(
        window.snapshots().last(),
        Some(&(vec![(FIRST, 50.0), (SECOND, 150.0), (THIRD, 399.0)], false))
    );
    Ok(())
}
