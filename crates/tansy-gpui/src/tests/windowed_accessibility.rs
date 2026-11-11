//! Windowed semantic rows use the logical index, including unmounted placeholders.
use super::{fixtures::*, *};
use crate::retained::a11y::{AccessibilityAction, ActionTarget};
use gpui::accesskit::{self, Action, Role};
use tansy_core::{
    ItemExtent, ListAxis, ListConfig, ListExtent, ListRowsRequest, ListRun, ListSplice,
};

const LIST: u64 = 65_536;
const FIRST: u64 = 70_000;

fn declaration(count: u32, revision: u64, start: u32, mounted: u32, splices: &[ListSplice]) -> Op {
    Op::ListRows(Box::new(
        ListRowsRequest::new(
            id(LIST),
            revision,
            count,
            if mounted == 0 {
                Box::default()
            } else {
                vec![ListRun {
                    start,
                    count: mounted,
                }]
                .into()
            },
            splices.into(),
        )
        .unwrap_or_else(|error| unreachable!("test declaration: {error}")),
    ))
}

fn fixture(start: u32, mounted: u32) -> Result<Vec<Op>, Box<dyn Error>> {
    let mut ops = vec![
        view(
            LIST,
            Props {
                list: Some(Box::new(ListConfig {
                    windowed: true,
                    axis: ListAxis::Vertical,
                    extent: ListExtent::Fixed(ItemExtent::new(20.0)?),
                    overscan: None,
                })),
                style: Style {
                    shrink: Some(NonNegative::new(0.0)?),
                    ..sized(200.0, 100.0)
                }
                .into(),
                ..Props::default()
            },
        ),
        append(0, LIST),
    ];
    for row in 0..mounted {
        ops.extend([
            view(
                FIRST + u64::from(row),
                Props {
                    focusable: true,
                    press: true,
                    ..Props::default()
                },
            ),
            append(LIST, FIRST + u64::from(row)),
        ]);
    }
    ops.push(declaration(
        1_000_000,
        1,
        start,
        mounted,
        &[ListSplice {
            at: 0,
            remove: 0,
            insert: 1_000_000,
        }],
    ));
    Ok(ops)
}

fn snapshot(
    cx: &mut gpui::VisualTestContext,
    entity: &gpui::Entity<Surface>,
) -> accesskit::TreeUpdate {
    cx.update(|window, cx| {
        let surface = entity.read(cx);
        surface.renderer.accessibility_update(
            &surface.tree,
            Bounds::default(),
            window.scale_factor(),
        )
    })
}

fn scroll(cx: &mut gpui::VisualTestContext, distance: f32) {
    cx.simulate_event(gpui::ScrollEvent {
        position: point(px(50.0), px(50.0)),
        delta: gpui::ScrollDelta::Pixels(point(px(0.0), px(-distance))),
        ..Default::default()
    });
}

fn act(
    cx: &mut gpui::VisualTestContext,
    entity: &gpui::Entity<Surface>,
    target: ActionTarget,
    action: AccessibilityAction,
) {
    let weak = entity.downgrade();
    cx.update(|window, cx| {
        crate::application::accessibility_action(&weak, target, action, window, cx);
    });
}

#[::core::prelude::v1::test]
fn windowed_accessibility_counts_logical_rows_and_ranks_after_collapse_and_prepend() -> TestResult {
    let mut app = TestAppContext::single();
    let (entity, cx) = app.add_window_view(|window, cx| {
        window.set_scale_factor(1.0);
        surface(Rc::new(|_| {}), window, cx)
    });
    let mut ops = fixture(500_000, 10)?;
    for row in [0, 2] {
        ops.push(Op::Patch {
            id: id(FIRST + row),
            props: tansy_core::PropsPatch {
                hidden: tansy_core::Patch::Set(true),
                ..Default::default()
            },
        });
    }
    commit(cx, &entity, ops)?;
    scroll(cx, 10_000_000.0);
    let update = snapshot(cx, &entity);
    let consumer = accesskit_consumer::Tree::new(update.clone(), true);
    let list = consumer
        .state()
        .node_by_tree_local_id(accesskit::NodeId(LIST), accesskit::TreeId::ROOT)
        .ok_or("list missing")?;
    assert_eq!(list.data().size_of_set(), Some(999_998));
    let row = consumer
        .state()
        .node_by_tree_local_id(accesskit::NodeId(FIRST + 3), accesskit::TreeId::ROOT)
        .ok_or("row missing")?;
    assert_eq!(row.data().position_in_set(), Some(500_002));
    commit(
        cx,
        &entity,
        vec![declaration(
            1_000_005,
            2,
            500_005,
            10,
            &[ListSplice {
                at: 0,
                remove: 0,
                insert: 5,
            }],
        )],
    )?;
    let update = snapshot(cx, &entity);
    let row = update
        .nodes
        .iter()
        .find(|(id, _)| id.0 == FIRST + 3)
        .ok_or("row after splice")?;
    assert_eq!(row.1.position_in_set(), Some(500_007));
    assert_eq!(
        update
            .nodes
            .iter()
            .find(|(id, _)| id.0 == LIST)
            .ok_or("list after splice")?
            .1
            .size_of_set(),
        Some(1_000_003)
    );
    Ok(())
}

#[::core::prelude::v1::test]
fn windowed_accessibility_publishes_busy_childless_placeholders_and_neighbours() -> TestResult {
    let mut app = TestAppContext::single();
    let (entity, cx) = app.add_window_view(|window, cx| {
        window.set_scale_factor(1.0);
        surface(Rc::new(|_| {}), window, cx)
    });
    commit(cx, &entity, fixture(500_000, 1)?)?;
    let update = snapshot(cx, &entity);
    let list = &update
        .nodes
        .iter()
        .find(|(id, _)| id.0 == LIST)
        .ok_or("list")?
        .1;
    assert_eq!(list.children().len(), 6);
    let consumer = accesskit_consumer::Tree::new(update.clone(), true);
    for (index, child) in list.children().iter().enumerate() {
        let row = consumer
            .state()
            .node_by_tree_local_id(*child, accesskit::TreeId::ROOT)
            .ok_or("placeholder")?;
        assert_eq!(row.role(), Role::ListItem);
        assert!(row.data().is_busy());
        assert_eq!(row.data().position_in_set(), Some(index + 1));
        assert!(row.data().children().is_empty());
        assert!(row.data().label().is_none());
        assert!(row.data().supports_action(Action::ScrollIntoView));
        assert!(!row.data().supports_action(Action::Focus));
        assert!(!row.data().supports_action(Action::Click));
        assert_eq!(
            row.data().bounds().ok_or("bounds")?.y0.to_bits(),
            (f64::from(u32::try_from(index)?) * 20.0).to_bits()
        );
    }
    scroll(cx, 20.0);
    let next = snapshot(cx, &entity);
    let leading = next
        .nodes
        .iter()
        .find(|(_, node)| node.position_in_set() == Some(1))
        .ok_or("leading neighbour")?;
    assert_eq!(leading.0, *list.children().first().ok_or("first child")?);
    assert_eq!(
        next.nodes
            .iter()
            .find(|(id, _)| id.0 == LIST)
            .ok_or("list")?
            .1
            .children()
            .len(),
        7
    );
    Ok(())
}

#[::core::prelude::v1::test]
fn windowed_accessibility_placeholder_reveal_requests_rows_but_focus_and_click_do_nothing()
-> TestResult {
    let mut app = TestAppContext::single();
    let events = Rc::new(RefCell::new(Vec::new()));
    let recorded = Rc::clone(&events);
    let (entity, cx) = app.add_window_view(|window, cx| {
        surface(
            Rc::new(move |event| recorded.borrow_mut().push(event)),
            window,
            cx,
        )
    });
    commit(cx, &entity, fixture(500_000, 1)?)?;
    events.borrow_mut().clear();
    let target = ActionTarget::Placeholder {
        list: id(LIST),
        row: 5,
    };
    for action in [AccessibilityAction::Focus, AccessibilityAction::Click] {
        act(cx, &entity, target, action);
    }
    assert!(events.borrow().is_empty());
    assert_eq!(
        cx.update(|_, cx| entity.read(cx).renderer.focus_target()),
        None
    );
    act(cx, &entity, target, AccessibilityAction::ScrollIntoView);
    assert_eq!(
        cx.update(|_, cx| entity
            .read(cx)
            .renderer
            .logical_scroll_offset(id(LIST))
            .unwrap_or_else(|| unreachable!("list scroll state"))
            .y
            .to_bits()),
        20.0_f64.to_bits()
    );
    // A larger reveal crosses LC-6's coarse request threshold.
    act(
        cx,
        &entity,
        ActionTarget::Placeholder {
            list: id(LIST),
            row: 100,
        },
        AccessibilityAction::ScrollIntoView,
    );
    assert!(events.borrow().iter().any(|event| matches!(&event.kind, EventKind::ListRange(range) if range.start() <= 100 && range.end() > 100)));
    let before = cx.update(|_, cx| {
        entity
            .read(cx)
            .renderer
            .logical_scroll_offset(id(LIST))
            .unwrap_or_else(|| unreachable!("list scroll state"))
            .y
            .to_bits()
    });
    for row in [500_000, 1_000_000] {
        act(
            cx,
            &entity,
            ActionTarget::Placeholder {
                list: id(LIST),
                row,
            },
            AccessibilityAction::ScrollIntoView,
        );
    }
    assert_eq!(
        cx.update(|_, cx| entity
            .read(cx)
            .renderer
            .logical_scroll_offset(id(LIST))
            .unwrap_or_else(|| unreachable!("list scroll state"))
            .y
            .to_bits()),
        before
    );
    Ok(())
}

#[::core::prelude::v1::test]
fn windowed_accessibility_far_focused_mounted_row_survives_placeholder_viewport() -> TestResult {
    let mut app = TestAppContext::single();
    let (entity, cx) = app.add_window_view(|window, cx| {
        window.set_scale_factor(1.0);
        surface(Rc::new(|_| {}), window, cx)
    });
    commit(cx, &entity, fixture(500_000, 1)?)?;
    act(
        cx,
        &entity,
        ActionTarget::Node(id(FIRST)),
        AccessibilityAction::Focus,
    );
    scroll(cx, -20_000_000.0);
    let update = snapshot(cx, &entity);
    let consumer = accesskit_consumer::Tree::new(update, true);
    let row = consumer
        .state()
        .node_by_tree_local_id(accesskit::NodeId(FIRST), accesskit::TreeId::ROOT)
        .ok_or("focused row")?;
    assert_eq!(row.data().position_in_set(), Some(500_001));
    assert_eq!(
        consumer.state().focus().ok_or("consumer focus")?.locate().0,
        accesskit::NodeId(FIRST)
    );
    Ok(())
}

fn cache_frame(cx: &mut gpui::VisualTestContext, entity: &gpui::Entity<Surface>) -> u64 {
    cx.update(|_, cx| {
        entity.update(cx, |surface, _| {
            let before = surface.renderer.counters().a11y_builds;
            crate::retained::a11y::SharedSnapshot::default().build(
                &surface.tree,
                &mut surface.renderer,
                Bounds::default(),
                1.0,
            );
            surface.renderer.counters().a11y_builds - before
        })
    })
}

#[::core::prelude::v1::test]
fn windowed_accessibility_quiet_placeholder_frames_reuse_the_snapshot() -> TestResult {
    let mut app = TestAppContext::single();
    let (entity, cx) = app.add_window_view(|window, cx| {
        window.set_scale_factor(1.0);
        surface(Rc::new(|_| {}), window, cx)
    });
    commit(cx, &entity, fixture(500_000, 1)?)?;
    assert_eq!(cache_frame(cx, &entity), 1);
    assert_eq!(cache_frame(cx, &entity), 1);
    assert_eq!(cache_frame(cx, &entity), 0);
    assert_eq!(cache_frame(cx, &entity), 0);
    scroll(cx, 20.0);
    assert_eq!(cache_frame(cx, &entity), 1);
    assert_eq!(cache_frame(cx, &entity), 1);
    assert_eq!(cache_frame(cx, &entity), 0);
    Ok(())
}

#[::core::prelude::v1::test]
fn windowed_accessibility_stale_or_hidden_placeholder_requests_are_noops() -> TestResult {
    let mut app = TestAppContext::single();
    let (entity, cx) = app.add_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    commit(cx, &entity, fixture(500_000, 1)?)?;
    let target = ActionTarget::Placeholder {
        list: id(LIST),
        row: 100,
    };
    // The published placeholder is now a mounted row, so its old action cannot act.
    commit(cx, &entity, vec![declaration(1_000_000, 1, 100, 1, &[])])?;
    let request = |cx: &mut gpui::VisualTestContext, target| {
        cx.update(|_, cx| {
            entity.update(cx, |surface, _| {
                surface.renderer.accessibility_action(
                    &mut surface.tree,
                    target,
                    AccessibilityAction::ScrollIntoView,
                )
            })
        })
    };
    assert!(!request(cx, target));
    assert!(!request(
        cx,
        ActionTarget::Placeholder {
            list: id(LIST),
            row: 1_000_000
        }
    ));
    assert!(!request(
        cx,
        ActionTarget::Placeholder {
            list: id(LIST + 1),
            row: 1
        }
    ));
    commit(
        cx,
        &entity,
        vec![Op::Patch {
            id: id(LIST),
            props: tansy_core::PropsPatch {
                hidden: tansy_core::Patch::Set(true),
                ..Default::default()
            },
        }],
    )?;
    assert!(!request(
        cx,
        ActionTarget::Placeholder {
            list: id(LIST),
            row: 200
        }
    ));
    Ok(())
}

#[::core::prelude::v1::test]
fn windowed_accessibility_placeholder_reveal_also_reveals_outer_scrollers() -> TestResult {
    const OUTER: u64 = 100_000;
    const SPACER: u64 = 100_001;
    let mut app = TestAppContext::single();
    let (entity, cx) = app.add_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    let mut ops = fixture(500_000, 1)?;
    ops.extend([
        view(
            OUTER,
            Props {
                scroll: tansy_core::Scroll::Vertical,
                style: sized(200.0, 100.0).into(),
                ..Props::default()
            },
        ),
        append(0, OUTER),
        view(
            SPACER,
            Props {
                style: Style {
                    shrink: Some(NonNegative::new(0.0)?),
                    ..sized(200.0, 200.0)
                }
                .into(),
                ..Props::default()
            },
        ),
        append(OUTER, SPACER),
        Op::Remove {
            parent: id(0),
            child: id(LIST),
        },
        append(OUTER, LIST),
    ]);
    commit(cx, &entity, ops)?;
    act(
        cx,
        &entity,
        ActionTarget::Placeholder {
            list: id(LIST),
            row: 100,
        },
        AccessibilityAction::ScrollIntoView,
    );
    let outer_offset = cx
        .update(|_, cx| entity.read(cx).renderer.logical_scroll_offset(id(OUTER)))
        .ok_or("outer offset")?;
    assert!(outer_offset.y > 0.0);
    assert_eq!(
        cx.update(|_, cx| entity.read(cx).renderer.focus_target()),
        None
    );
    Ok(())
}
