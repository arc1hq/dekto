//! List selection accessibility (LS-6): the `ListBox` role, `selected` on every
//! published item row, `multiselectable`, the selecting Click, the cursor row as the
//! focused list's active descendant, and the snapshot rebuild a selection change costs.
use super::{AccessibilityAction, SharedSnapshot, actions::ActionTarget};
use crate::application::Surface;
use crate::tests::OpenActive;
use gpui::{
    Bounds, Entity, TestAppContext, VisualTestContext,
    accesskit::{self, Action, Role},
};
use std::{cell::RefCell, error::Error, rc::Rc};
use tansy_core::{
    Accessibility, AccessibilityRole, Batch, Event, EventKind, ItemExtent, Kind, Length, ListAxis,
    ListConfig, ListExtent, ListMetadata, ListRowKind, ListRowMetadata, ListRowsRequest, ListRun,
    ListSelectionRequest, ListSplice, NodeId, NonNegative, Op, Props, SelectionConfig,
    SelectionHighlight, SelectionMode, SelectionRange, Style, Tree,
};

type TestResult = Result<(), Box<dyn Error>>;

const LIST: u64 = 65_536;
const OTHER: u64 = 65_537;
const FIRST: u64 = 70_000;

fn id(value: u64) -> NodeId {
    NodeId::new(value).unwrap_or_else(|error| unreachable!("test identity: {error}"))
}

fn points(value: f64) -> Length {
    Length::Points(NonNegative::new(value).unwrap_or_else(|error| unreachable!("{error}")))
}

fn selectable(mode: SelectionMode) -> SelectionConfig {
    SelectionConfig {
        mode,
        allow_empty: true,
        highlight: SelectionHighlight::Native,
    }
}

/// One list under test: 20-point rows in a 100-point viewport, so rows 0..5 are in
/// view and row 5 is the published neighbour.
#[derive(Clone)]
struct Fixture {
    selection: Option<SelectionConfig>,
    windowed: bool,
    /// Logical rows; a non-windowed list mounts all of them.
    count: u32,
    /// Rows a windowed list mounts, from row 0.
    mounted: u32,
    focusable: bool,
    role: Option<AccessibilityRole>,
    headers: Vec<u32>,
    /// Rows declare `press`.
    pressable: bool,
}

impl Fixture {
    fn new(selection: Option<SelectionConfig>, windowed: bool, count: u32) -> Self {
        Self {
            selection,
            windowed,
            count,
            mounted: if windowed { count.min(3) } else { count },
            focusable: true,
            role: None,
            headers: Vec::new(),
            pressable: false,
        }
    }

    fn config(&self) -> Result<ListConfig, Box<dyn Error>> {
        Ok(ListConfig {
            outline: false,
            axis: ListAxis::Vertical,
            reorder: false,
            selection: self.selection,
            windowed: self.windowed,
            extent: ListExtent::Fixed(ItemExtent::new(20.0)?),
            overscan: Some(tansy_core::Overscan::new(0.0)?),
            row_metadata: ListMetadata::new(
                &self
                    .headers
                    .iter()
                    .map(|&row| ListRowMetadata::new(row, ListRowKind::Header, false))
                    .collect::<Result<Vec<_>, _>>()?,
            )?,
        })
    }

    fn ops(&self) -> Result<Vec<Op>, Box<dyn Error>> {
        let mut ops = vec![
            Op::Create {
                id: id(LIST),
                kind: Kind::View(Props {
                    focusable: self.focusable,
                    style: Style {
                        width: Some(points(100.0)),
                        height: Some(points(100.0)),
                        ..Style::default()
                    }
                    .into(),
                    list: Some(Box::new(self.config()?)),
                    accessibility: self.role.map(|role| {
                        Box::new(Accessibility {
                            role: Some(role),
                            ..Accessibility::default()
                        })
                    }),
                    ..Props::default()
                }),
            },
            Op::Append {
                parent: id(0),
                child: id(LIST),
            },
            Op::Create {
                id: id(OTHER),
                kind: Kind::View(Props {
                    focusable: true,
                    ..Props::default()
                }),
            },
            Op::Append {
                parent: id(0),
                child: id(OTHER),
            },
        ];
        for row in 0..self.mounted {
            ops.extend([
                Op::Create {
                    id: id(FIRST + u64::from(row)),
                    kind: Kind::View(Props {
                        press: self.pressable,
                        ..Props::default()
                    }),
                },
                Op::Append {
                    parent: id(LIST),
                    child: id(FIRST + u64::from(row)),
                },
            ]);
        }
        if self.windowed || self.selection.is_some() {
            ops.push(Op::ListRows(Box::new(ListRowsRequest::new(
                id(LIST),
                1,
                self.count,
                vec![ListRun {
                    start: 0,
                    count: self.mounted,
                }]
                .into(),
                vec![ListSplice {
                    at: 0,
                    remove: 0,
                    insert: self.count,
                }]
                .into(),
            )?)));
        }
        Ok(ops)
    }
}

type Events = Rc<RefCell<Vec<Event>>>;

fn with_list(
    fixture: &Fixture,
    test: impl FnOnce(&mut VisualTestContext, &Entity<Surface>, &Events) -> TestResult,
) -> TestResult {
    let events: Events = Rc::default();
    let sink = Rc::clone(&events);
    let mut app = TestAppContext::single();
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
    commit(cx, &entity, fixture.ops()?)?;
    test(cx, &entity, &events)
}

fn commit(cx: &mut VisualTestContext, entity: &Entity<Surface>, ops: Vec<Op>) -> TestResult {
    cx.update(|_, cx| {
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
    Ok(())
}

/// The controlled request JS sends: `ranges` as (start, count), anchor and cursor.
fn select(revision: u64, ranges: &[(u32, u32)], cursor: Option<u32>) -> Result<Op, Box<dyn Error>> {
    Ok(Op::SetListSelection(Box::new(ListSelectionRequest::new(
        id(LIST),
        revision,
        ranges
            .iter()
            .map(|&(start, count)| SelectionRange { start, count })
            .collect(),
        cursor,
        cursor,
    )?)))
}

fn act(
    cx: &mut VisualTestContext,
    entity: &Entity<Surface>,
    target: ActionTarget,
    action: AccessibilityAction,
) {
    let weak = entity.downgrade();
    cx.update(|window, cx| {
        crate::application::accessibility_action(&weak, target, action, window, cx);
    });
}

fn consumer(
    cx: &mut VisualTestContext,
    entity: &Entity<Surface>,
    host_focused: bool,
) -> accesskit_consumer::Tree {
    let update = cx.update(|window, cx| {
        let surface = entity.read(cx);
        surface.renderer.accessibility_update(
            &surface.tree,
            Bounds::default(),
            window.scale_factor(),
        )
    });
    accesskit_consumer::Tree::new(update, host_focused)
}

fn node(consumer: &accesskit_consumer::Tree, node: u64) -> accesskit_consumer::Node<'_> {
    consumer
        .state()
        .node_by_tree_local_id(accesskit::NodeId(node), accesskit::TreeId::ROOT)
        .unwrap_or_else(|| unreachable!("node {node} is published"))
}

/// The platform id a published placeholder for logical `row` has in a test snapshot.
fn placeholder(row: u32) -> u64 {
    ActionTarget::placeholder(id(LIST), row).get()
}

/// What each published row of the list says: platform id, role, `selected` and
/// whether it advertises Click, in published order.
fn rows(consumer: &accesskit_consumer::Tree) -> Vec<(u64, Role, Option<bool>, bool)> {
    node(consumer, LIST)
        .children()
        .map(|row| {
            (
                row.locate().0.0,
                row.role(),
                row.is_selected(),
                row.data().supports_action(Action::Click),
            )
        })
        .collect()
}

fn selection_state(
    cx: &mut VisualTestContext,
    entity: &Entity<Surface>,
) -> (Vec<SelectionRange>, Option<u32>, Option<u32>) {
    cx.update(|_, cx| {
        let selection = entity
            .read(cx)
            .tree
            .list_selection(id(LIST))
            .unwrap_or_else(|| unreachable!("a selectable list"));
        (
            selection.ranges().to_vec(),
            selection.anchor(),
            selection.cursor(),
        )
    })
}

fn focus_target(cx: &mut VisualTestContext, entity: &Entity<Surface>) -> Option<NodeId> {
    cx.update(|_, cx| entity.read(cx).renderer.focus_target())
}

/// The id the consumer reports as focused (the host's active descendant).
fn consumer_focus(consumer: &accesskit_consumer::Tree) -> Option<u64> {
    consumer.state().focus().map(|node| node.locate().0.0)
}

#[::core::prelude::v1::test]
fn selectable_lists_publish_listbox_unless_a_role_is_declared() -> TestResult {
    let cases = [
        (
            Some(selectable(SelectionMode::Single)),
            None,
            Role::ListBox,
            false,
        ),
        (
            Some(selectable(SelectionMode::Multiple)),
            None,
            Role::ListBox,
            true,
        ),
        (None, None, Role::List, false),
        // A declared role wins; the selection mode still decides `multiselectable`.
        (
            Some(selectable(SelectionMode::Multiple)),
            Some(AccessibilityRole::List),
            Role::List,
            true,
        ),
        (
            Some(selectable(SelectionMode::Single)),
            Some(AccessibilityRole::Menu),
            Role::Menu,
            false,
        ),
    ];
    for (config, role, published, multiselectable) in cases {
        for windowed in [false, true] {
            let mut fixture = Fixture::new(config, windowed, 8);
            fixture.role = role;
            with_list(&fixture, |cx, entity, _| {
                let consumer = consumer(cx, entity, true);
                let list = node(&consumer, LIST);
                assert_eq!(list.role(), published, "{role:?} windowed {windowed}");
                assert_eq!(list.is_multiselectable(), multiselectable);
                Ok(())
            })?;
        }
    }
    Ok(())
}

#[::core::prelude::v1::test]
fn every_published_item_row_publishes_selected_including_placeholders() -> TestResult {
    // A windowed list mounting rows 0..3 of 1,000: rows 3..6 publish as placeholders.
    let mut fixture = Fixture::new(Some(selectable(SelectionMode::Multiple)), true, 1_000);
    fixture.headers = vec![1];
    with_list(&fixture, |cx, entity, _| {
        commit(cx, entity, vec![select(0, &[(0, 2), (4, 1)], Some(4))?])?;
        let consumer = consumer(cx, entity, true);
        let header = (FIRST + 1, Role::Heading, None, false);
        assert_eq!(
            rows(&consumer),
            [
                (FIRST, Role::ListItem, Some(true), true),
                // A header inside a selected range is never selected or selectable.
                header,
                (FIRST + 2, Role::ListItem, Some(false), true),
                (placeholder(3), Role::ListItem, Some(false), true),
                (placeholder(4), Role::ListItem, Some(true), true),
                (placeholder(5), Role::ListItem, Some(false), true),
            ]
        );
        // The macOS adapter answers AXSelectedRows from exactly these nodes.
        let list = node(&consumer, LIST);
        let selected: Vec<_> = list
            .items(accesskit_consumer::common_filter)
            .filter(|item| item.is_selected() == Some(true))
            .map(|item| item.locate().0.0)
            .collect();
        assert_eq!(selected, [FIRST, placeholder(4)]);
        Ok(())
    })?;
    // A list without selection publishes no selection state and no selecting Click.
    with_list(&Fixture::new(None, true, 1_000), |cx, entity, _| {
        let consumer = consumer(cx, entity, true);
        assert!(
            rows(&consumer)
                .iter()
                .all(|&(_, _, selected, click)| selected.is_none() && !click)
        );
        Ok(())
    })
}

#[::core::prelude::v1::test]
fn estimated_rows_outside_the_layout_window_publish_selected() -> TestResult {
    // A non-windowed list realizes only its laid-out window; the neighbour row beyond
    // it publishes from core state alone and must carry the same selection state.
    let fixture = Fixture::new(Some(selectable(SelectionMode::Single)), false, 40);
    with_list(&fixture, |cx, entity, _| {
        commit(cx, entity, vec![select(0, &[(5, 1)], Some(5))?])?;
        let consumer = consumer(cx, entity, true);
        let published = rows(&consumer);
        assert_eq!(published.len(), 6);
        for (row, &(platform, role, selected, click)) in published.iter().enumerate() {
            assert_eq!(platform, FIRST + row as u64);
            assert_eq!(role, Role::ListItem);
            assert_eq!(selected, Some(row == 5), "row {row}");
            assert!(click);
        }
        Ok(())
    })
}

#[::core::prelude::v1::test]
fn size_of_set_and_position_in_set_do_not_change_with_selection() -> TestResult {
    let mut published = Vec::new();
    for config in [None, Some(selectable(SelectionMode::Multiple))] {
        let mut fixture = Fixture::new(config, true, 1_000);
        fixture.headers = vec![1];
        with_list(&fixture, |cx, entity, _| {
            let consumer = consumer(cx, entity, true);
            let list = node(&consumer, LIST);
            published.push((
                list.size_of_set(),
                list.children()
                    .map(|row| row.position_in_set())
                    .collect::<Vec<_>>(),
            ));
            Ok(())
        })?;
    }
    assert_eq!(
        published.first().map(|(size, _)| *size),
        Some(Some(999)),
        "the header is not an item"
    );
    assert_eq!(published.first(), published.last());
    Ok(())
}

#[::core::prelude::v1::test]
fn click_on_an_item_row_selects_it_as_a_plain_click() -> TestResult {
    let fixture = Fixture::new(Some(selectable(SelectionMode::Multiple)), false, 8);
    with_list(&fixture, |cx, entity, events| {
        commit(cx, entity, vec![select(0, &[(0, 3)], Some(2))?])?;
        events.borrow_mut().clear();
        act(
            cx,
            entity,
            ActionTarget::Node(id(FIRST + 4)),
            AccessibilityAction::Click,
        );
        assert_eq!(
            selection_state(cx, entity),
            (
                vec![SelectionRange { start: 4, count: 1 }],
                Some(4),
                Some(4)
            )
        );
        // The row is not focusable, so focus moves to the list, as a pointer press
        // on the row moves it, and only then is the selection posted.
        assert_eq!(focus_target(cx, entity), Some(id(LIST)));
        let posted: Vec<_> = events
            .borrow()
            .iter()
            .map(|event| match &event.kind {
                EventKind::Focus => ("focus", event.node, None),
                EventKind::SelectionChange(change) => (
                    "selection_change",
                    event.node,
                    Some((change.revision, change.rows_revision, change.sync)),
                ),
                _ => ("other", event.node, None),
            })
            .collect();
        assert_eq!(
            posted,
            [
                ("focus", id(LIST), None),
                ("selection_change", id(LIST), Some((2, 1, false))),
            ]
        );
        // The same Click again changes nothing and posts nothing.
        events.borrow_mut().clear();
        act(
            cx,
            entity,
            ActionTarget::Node(id(FIRST + 4)),
            AccessibilityAction::Click,
        );
        assert!(events.borrow().is_empty());
        Ok(())
    })
}

#[::core::prelude::v1::test]
fn click_on_a_pressable_row_selects_it_before_its_press() -> TestResult {
    let mut fixture = Fixture::new(Some(selectable(SelectionMode::Single)), false, 8);
    fixture.pressable = true;
    with_list(&fixture, |cx, entity, events| {
        // The mount's own selection snapshot (a new selection epoch) is not part of it.
        events.borrow_mut().clear();
        act(
            cx,
            entity,
            ActionTarget::Node(id(FIRST + 2)),
            AccessibilityAction::Click,
        );
        let posted: Vec<_> = events
            .borrow()
            .iter()
            .map(|event| match event.kind {
                EventKind::Focus => "focus",
                EventKind::SelectionChange(_) => "selection_change",
                EventKind::Press => "press",
                _ => "other",
            })
            .collect();
        assert_eq!(posted, ["focus", "selection_change", "press"]);
        assert_eq!(selection_state(cx, entity).2, Some(2));
        Ok(())
    })
}

#[::core::prelude::v1::test]
fn click_selects_placeholders_but_never_headers_or_rows_of_other_lists() -> TestResult {
    let mut fixture = Fixture::new(Some(selectable(SelectionMode::Single)), true, 1_000);
    fixture.headers = vec![1, 4];
    fixture.focusable = false;
    with_list(&fixture, |cx, entity, events| {
        cx.update(|_, cx| {
            entity.update(cx, |surface, _| {
                surface
                    .renderer
                    .change_focus(&surface.tree, Some(id(OTHER)), true);
            });
        });
        act(
            cx,
            entity,
            ActionTarget::placeholder(id(LIST), 3),
            AccessibilityAction::Click,
        );
        assert_eq!(
            selection_state(cx, entity),
            (
                vec![SelectionRange { start: 3, count: 1 }],
                Some(3),
                Some(3)
            )
        );
        // Nothing up to the list can take focus, so focus stays where it was.
        assert_eq!(focus_target(cx, entity), Some(id(OTHER)));
        // Headers, mounted or not, are never selected.
        events.borrow_mut().clear();
        act(
            cx,
            entity,
            ActionTarget::Node(id(FIRST + 1)),
            AccessibilityAction::Click,
        );
        act(
            cx,
            entity,
            ActionTarget::placeholder(id(LIST), 4),
            AccessibilityAction::Click,
        );
        // A logical row beyond the row space is refused.
        act(
            cx,
            entity,
            ActionTarget::placeholder(id(LIST), 1_000),
            AccessibilityAction::Click,
        );
        assert!(events.borrow().is_empty());
        assert_eq!(selection_state(cx, entity).2, Some(3));
        Ok(())
    })?;
    with_list(&Fixture::new(None, false, 8), |cx, entity, events| {
        act(
            cx,
            entity,
            ActionTarget::Node(id(FIRST + 2)),
            AccessibilityAction::Click,
        );
        assert!(events.borrow().is_empty());
        assert_eq!(focus_target(cx, entity), None);
        Ok(())
    })
}

#[::core::prelude::v1::test]
fn active_descendant_follows_the_cursor_only_while_the_list_is_the_focus_target() -> TestResult {
    let fixture = Fixture::new(Some(selectable(SelectionMode::Multiple)), false, 40);
    with_list(&fixture, |cx, entity, _| {
        act(
            cx,
            entity,
            ActionTarget::Node(id(LIST)),
            AccessibilityAction::Focus,
        );
        // No cursor: the list itself is the focus.
        assert_eq!(consumer_focus(&consumer(cx, entity, true)), Some(LIST));
        commit(cx, entity, vec![select(0, &[(2, 1)], Some(2))?])?;
        let tree = consumer(cx, entity, true);
        assert_eq!(consumer_focus(&tree), Some(FIRST + 2));
        assert!(node(&tree, FIRST + 2).is_focused());
        assert!(!node(&tree, LIST).is_focused());
        // The cursor moves without the selection: the focus follows the cursor.
        commit(cx, entity, vec![select(1, &[(2, 1)], Some(3))?])?;
        assert_eq!(consumer_focus(&consumer(cx, entity, true)), Some(FIRST + 3));
        // An off-window cursor row is still published, reachable through the clip
        // filter, and focused, as a row holding focus is.
        commit(cx, entity, vec![select(2, &[(30, 1)], Some(30))?])?;
        for host_focused in [true, false] {
            let tree = consumer(cx, entity, host_focused);
            let mut reachable = false;
            let mut pending = vec![tree.state().root()];
            while let Some(current) = pending.pop() {
                reachable |= current.locate().0.0 == FIRST + 30;
                pending.extend(current.filtered_children(accesskit_consumer::common_filter));
            }
            assert!(reachable, "host focused: {host_focused}");
            if host_focused {
                assert_eq!(consumer_focus(&tree), Some(FIRST + 30));
            }
        }
        // Focus elsewhere: the cursor row is no longer the focus.
        act(
            cx,
            entity,
            ActionTarget::Node(id(OTHER)),
            AccessibilityAction::Focus,
        );
        let tree = consumer(cx, entity, true);
        assert_eq!(consumer_focus(&tree), Some(OTHER));
        assert!(!node(&tree, FIRST + 3).is_focused());
        Ok(())
    })?;
    // A windowed list's unmounted cursor row in the window is the focus as a placeholder.
    let fixture = Fixture::new(Some(selectable(SelectionMode::Single)), true, 1_000);
    with_list(&fixture, |cx, entity, _| {
        act(
            cx,
            entity,
            ActionTarget::Node(id(LIST)),
            AccessibilityAction::Focus,
        );
        commit(cx, entity, vec![select(0, &[(4, 1)], Some(4))?])?;
        assert_eq!(
            consumer_focus(&consumer(cx, entity, true)),
            Some(placeholder(4))
        );
        // An unmounted cursor row outside the window is not published: the list keeps
        // the focus rather than naming a node the tree does not hold.
        commit(cx, entity, vec![select(1, &[(500, 1)], Some(500))?])?;
        assert_eq!(consumer_focus(&consumer(cx, entity, true)), Some(LIST));
        Ok(())
    })
}

#[::core::prelude::v1::test]
fn a_selection_change_rebuilds_the_snapshot_once_and_quiet_frames_reuse_it() -> TestResult {
    let fixture = Fixture::new(Some(selectable(SelectionMode::Single)), false, 8);
    with_list(&fixture, |cx, entity, _| {
        let shared = SharedSnapshot::default();
        let build = |cx: &mut VisualTestContext| {
            cx.update(|_, cx| {
                entity.update(cx, |surface, _| {
                    shared.build(&surface.tree, &mut surface.renderer, Bounds::default(), 1.0);
                    surface.renderer.counters().a11y_builds
                })
            })
        };
        let selected = |cx: &mut VisualTestContext, row: u64| {
            cx.update(|_, cx| {
                let surface = entity.read(cx);
                surface
                    .renderer
                    .accessibility_node(&surface.tree, id(FIRST + row), Bounds::default(), 1.0)
                    .and_then(|node| node.is_selected())
            })
        };
        // As for any change: the changed frame builds a fresh snapshot, the first
        // quiet frame after it builds the cached one, and later quiet frames reuse it.
        let settle = |cx: &mut VisualTestContext, before: u64| {
            assert_eq!(build(cx), before + 1, "the changed frame rebuilds");
            assert_eq!(build(cx), before + 2, "the first quiet frame caches");
            assert_eq!(build(cx), before + 2, "quiet frames reuse the cache");
            before + 2
        };
        // Focus the list first, so the Click below changes the selection alone and
        // no focus key change can be what rebuilds the snapshot.
        act(
            cx,
            entity,
            ActionTarget::Node(id(LIST)),
            AccessibilityAction::Focus,
        );
        let initial = cx.update(|_, cx| entity.read(cx).renderer.counters().a11y_builds);
        let quiet = settle(cx, initial);
        // A commit whose only change is the selection (NodeChange::selection).
        commit(cx, entity, vec![select(0, &[(1, 1)], Some(1))?])?;
        let quiet = settle(cx, quiet);
        assert_eq!(selected(cx, 1), Some(true));
        // A native selection, which moves neither the tree revision nor the layout.
        act(
            cx,
            entity,
            ActionTarget::Node(id(FIRST + 3)),
            AccessibilityAction::Click,
        );
        settle(cx, quiet);
        assert_eq!(focus_target(cx, entity), Some(id(LIST)));
        assert_eq!(
            (selected(cx, 1), selected(cx, 3)),
            (Some(false), Some(true))
        );
        Ok(())
    })
}
