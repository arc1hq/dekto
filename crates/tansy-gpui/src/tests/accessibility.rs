//! Assistive-technology actions through the production listener path: the renderer
//! re-validates the target inside the surface lease and the surface delivers the
//! queued events after it. Headless GPUI never activates its adapter, so these tests
//! call the listener body that paint registers while the adapter is active.
use super::{fixtures::*, *};
use crate::retained::a11y::AccessibilityAction::{self, Blur, Click, Focus, ScrollIntoView};
use gpui::accesskit::Action;
use tansy_core::{
    Accessibility, ItemExtent, ListAxis, ListConfig, Overscan, Patch, PropsPatch, Scroll,
    TextInputProps,
};

const SCROLLER: u64 = 70_000;
const SCROLLED: u64 = 70_001;
const LIST: u64 = 80_000;
const ROW: u64 = 80_001;
const ROWS: u64 = 200;
/// A row's pressable, focusable child: `ROW_CHILD + index`.
const ROW_CHILD: u64 = 90_001;

type Events = Rc<RefCell<Vec<Event>>>;

fn mounted(
    app: &mut TestAppContext,
    ops: Vec<Op>,
) -> Result<(gpui::Entity<Surface>, &mut gpui::VisualTestContext, Events), Box<dyn Error>> {
    let events: Events = Rc::new(RefCell::new(Vec::new()));
    let recorded = events.clone();
    let (entity, cx) = app.add_window_view(move |window, cx| {
        surface(
            Rc::new(move |event| recorded.borrow_mut().push(event)),
            window,
            cx,
        )
    });
    commit(cx, &entity, ops)?;
    Ok((entity, cx, events))
}

/// Runs the listener paint registers for `action` on `node`; the test harness then
/// draws the frame that applies any reveal.
fn act(
    cx: &mut gpui::VisualTestContext,
    entity: &gpui::Entity<Surface>,
    node: u64,
    action: AccessibilityAction,
) {
    let surface = entity.downgrade();
    cx.update(|window, cx| {
        crate::application::accessibility_action(&surface, id(node), action, window, cx);
    });
}

fn taken(events: &Events) -> Vec<(NodeId, EventKind)> {
    events
        .borrow_mut()
        .drain(..)
        .map(|event| (event.node, event.kind))
        .collect()
}

fn focus_target(
    cx: &mut gpui::VisualTestContext,
    entity: &gpui::Entity<Surface>,
) -> Option<NodeId> {
    cx.update(|_, cx| entity.read(cx).renderer.focus_target())
}

fn offset_y(cx: &mut gpui::VisualTestContext, entity: &gpui::Entity<Surface>, node: u64) -> f64 {
    cx.update(|_, cx| {
        entity
            .read(cx)
            .renderer
            .logical_scroll_offset(id(node))
            .map_or(f64::NAN, |offset| offset.y)
    })
}

fn focusable_pressable() -> Props {
    Props {
        press: true,
        focusable: true,
        style: sized(100.0, 40.0),
        ..Props::default()
    }
}

fn input_node(node: u64, press: bool, focusable: bool) -> Op {
    let mut props = TextInputProps::default();
    props.props.press = press;
    props.props.focusable = focusable;
    props.props.style = sized(100.0, 30.0);
    Op::Create {
        id: id(node),
        kind: Kind::TextInput(Box::new(props)),
    }
}

/// One key press and release through GPUI's dispatch to the host's key listeners.
fn key(cx: &mut gpui::VisualTestContext, name: &str) {
    let keystroke = gpui::Keystroke {
        key: name.to_owned(),
        ..Default::default()
    };
    cx.simulate_event(gpui::KeyDownEvent {
        keystroke: keystroke.clone(),
        is_held: false,
        prefer_character_input: false,
    });
    cx.simulate_event(gpui::KeyUpEvent { keystroke });
}

/// A 100-point vertical `ScrollView` holding ten 40-point children; child 9 is neither
/// focusable nor pressable.
fn scroller() -> Result<Vec<Op>, Box<dyn Error>> {
    let mut ops = vec![
        view(
            SCROLLER,
            Props {
                scroll: Scroll::Vertical,
                style: sized(200.0, 100.0),
                ..Props::default()
            },
        ),
        append(0, SCROLLER),
    ];
    for index in 0..10 {
        let mut props = if index == 9 {
            styled(sized(100.0, 40.0))
        } else {
            focusable_pressable()
        };
        // Scroll-container children shrink to fit unless told not to.
        props.style.shrink = Some(NonNegative::new(0.0)?);
        ops.extend([
            view(SCROLLED + index, props),
            append(SCROLLER, SCROLLED + index),
        ]);
    }
    Ok(ops)
}

/// A 100-point list of 20-point rows, no overscan; each row holds one pressable,
/// focusable child.
fn list(extent: f64) -> Result<Vec<Op>, Box<dyn Error>> {
    let mut ops = vec![
        view(
            LIST,
            Props {
                list: Some(Box::new(ListConfig {
                    axis: ListAxis::Vertical,
                    item_extent: ItemExtent::new(extent)?,
                    overscan: Some(Overscan::new(0.0)?),
                })),
                style: sized(200.0, 100.0),
                ..Props::default()
            },
        ),
        append(0, LIST),
    ];
    // Identities are created in increasing order: every row before any child.
    for index in 0..ROWS {
        ops.extend([
            view(ROW + index, Props::default()),
            append(LIST, ROW + index),
        ]);
    }
    for index in 0..ROWS {
        ops.extend([
            view(ROW_CHILD + index, focusable_pressable()),
            append(ROW + index, ROW_CHILD + index),
        ]);
    }
    Ok(ops)
}

#[test]
fn click_posts_exactly_one_ordered_press_and_focuses_only_text_inputs() -> TestResult {
    let mut app = TestAppContext::single();
    let mut ops = list(20.0)?;
    ops.extend([
        view(100_000, focusable_pressable()),
        append(0, 100_000),
        view(100_001, pressable(sized(100.0, 40.0))),
        append(0, 100_001),
        input_node(100_002, true, true),
        append(0, 100_002),
        input_node(100_003, false, true),
        append(0, 100_003),
    ]);
    let (entity, cx, events) = mounted(&mut app, ops)?;
    act(cx, &entity, 100_000, Focus);
    assert_eq!(taken(&events), vec![(id(100_000), EventKind::Focus)]);
    // Enter's press and a Click's press share one ordered queue.
    key(cx, "enter");
    act(cx, &entity, 100_001, Click);
    let recorded = taken(&events);
    assert!(matches!(
        recorded.as_slice(),
        [
            (a, EventKind::KeyDown { .. }),
            (b, EventKind::Press),
            (c, EventKind::KeyUp { .. }),
            (d, EventKind::Press),
        ] if *a == id(100_000) && *b == id(100_000) && *c == id(100_000) && *d == id(100_001)
    ));
    // A pressable node keeps focus where it was, as Enter does.
    assert_eq!(focus_target(cx, &entity), Some(id(100_000)));
    act(cx, &entity, 100_002, Click);
    assert_eq!(
        taken(&events),
        vec![
            (id(100_000), EventKind::Blur),
            (id(100_002), EventKind::Focus),
            (id(100_002), EventKind::Press),
        ]
    );
    assert!(cx.update(|_, cx| entity.read(cx).renderer.focus_ring_on(id(100_002))));
    act(cx, &entity, 100_003, Click);
    assert_eq!(
        taken(&events),
        vec![
            (id(100_002), EventKind::Blur),
            (id(100_003), EventKind::Focus)
        ]
    );
    // A node inside a realized list row is an ordinary target.
    act(cx, &entity, ROW_CHILD, Click);
    assert_eq!(taken(&events), vec![(id(ROW_CHILD), EventKind::Press)]);
    Ok(())
}

#[test]
fn focus_moves_like_tab_and_reveals_in_a_scroll_view_and_an_unrealized_list_row() -> TestResult {
    let mut app = TestAppContext::single();
    let mut ops = scroller()?;
    ops.extend(list(20.0)?);
    let (entity, cx, events) = mounted(&mut app, ops)?;
    // Tab's transition from the first child to the second, for comparison.
    key(cx, "tab");
    key(cx, "tab");
    assert_eq!(focus_target(cx, &entity), Some(id(SCROLLED + 1)));
    let tabbed: Vec<_> = taken(&events)
        .into_iter()
        .filter(|(_, kind)| matches!(kind, EventKind::Focus | EventKind::Blur))
        .collect();
    assert_eq!(
        tabbed,
        [
            (id(SCROLLED), EventKind::Focus),
            (id(SCROLLED), EventKind::Blur),
            (id(SCROLLED + 1), EventKind::Focus)
        ]
    );
    assert!((offset_y(cx, &entity, SCROLLER)).abs() < 1e-9);

    act(cx, &entity, SCROLLED + 8, Focus);
    assert_eq!(
        taken(&events),
        vec![
            (id(SCROLLED + 1), EventKind::Blur),
            (id(SCROLLED + 8), EventKind::Focus)
        ]
    );
    assert!(cx.update(|_, cx| entity.read(cx).renderer.focus_ring_on(id(SCROLLED + 8))));
    // Child 8 spans 320..360 in a 100-point viewport: aligned to the viewport end.
    assert!((offset_y(cx, &entity, SCROLLER) - 260.0).abs() < 1e-9);
    act(cx, &entity, SCROLLED, Focus);
    assert!(offset_y(cx, &entity, SCROLLER).abs() < 1e-9);
    taken(&events);

    // Row 150 is far outside the window: index arithmetic scrolls it to the viewport
    // end and the window follows in the same frame.
    act(cx, &entity, ROW_CHILD + 150, Focus);
    assert_eq!(
        taken(&events),
        vec![
            (id(SCROLLED), EventKind::Blur),
            (id(ROW_CHILD + 150), EventKind::Focus)
        ]
    );
    assert!((offset_y(cx, &entity, LIST) - 2_920.0).abs() < 1e-9);
    assert!(
        cx.update(|_, cx| entity.read(cx).renderer.list_window(id(LIST)))
            .contains(&id(ROW + 150))
    );
    assert!(painted(cx, &entity, id(ROW_CHILD + 150)).is_some());
    // Focusing the focus target again changes nothing and emits nothing.
    act(cx, &entity, ROW_CHILD + 150, Focus);
    assert!(taken(&events).is_empty());
    Ok(())
}

#[test]
fn scroll_into_view_reveals_without_moving_focus() -> TestResult {
    let mut app = TestAppContext::single();
    let mut ops = scroller()?;
    ops.extend(list(20.0)?);
    let (entity, cx, events) = mounted(&mut app, ops)?;
    act(cx, &entity, SCROLLED, Focus);
    taken(&events);
    // Neither focusable nor pressable: any shown node can be revealed.
    act(cx, &entity, SCROLLED + 9, ScrollIntoView);
    assert!((offset_y(cx, &entity, SCROLLER) - 300.0).abs() < 1e-9);
    act(cx, &entity, ROW + 150, ScrollIntoView);
    assert!((offset_y(cx, &entity, LIST) - 2_920.0).abs() < 1e-9);
    assert!(painted(cx, &entity, id(ROW + 150)).is_some());
    assert!(taken(&events).is_empty());
    assert_eq!(focus_target(cx, &entity), Some(id(SCROLLED)));
    assert!(cx.update(|_, cx| entity.read(cx).renderer.focus_ring_on(id(SCROLLED))));
    Ok(())
}

#[test]
fn blur_clears_tansy_focus_and_keeps_gpui_focus_on_the_host() -> TestResult {
    let mut app = TestAppContext::single();
    let ops = vec![
        view(100_000, focusable_pressable()),
        append(0, 100_000),
        view(100_001, focusable_pressable()),
        append(0, 100_001),
    ];
    let (entity, cx, events) = mounted(&mut app, ops)?;
    let host_focused = |cx: &mut gpui::VisualTestContext| {
        cx.update(|window, cx| entity.read(cx).focus_handle.is_focused(window))
    };
    // Blur with nothing focused does nothing.
    act(cx, &entity, 100_000, Blur);
    act(cx, &entity, 0, Blur);
    assert!(taken(&events).is_empty());
    act(cx, &entity, 100_000, Focus);
    // Blur addressed to a node that is not the focus target leaves focus alone.
    act(cx, &entity, 100_001, Blur);
    assert_eq!(taken(&events), vec![(id(100_000), EventKind::Focus)]);
    act(cx, &entity, 100_000, Blur);
    assert_eq!(taken(&events), vec![(id(100_000), EventKind::Blur)]);
    assert_eq!(focus_target(cx, &entity), None);
    assert!(host_focused(cx));
    // The host's own request (the surface root) clears whatever is focused.
    act(cx, &entity, 100_001, Focus);
    act(cx, &entity, 0, Blur);
    assert_eq!(
        taken(&events),
        vec![
            (id(100_001), EventKind::Focus),
            (id(100_001), EventKind::Blur)
        ]
    );
    assert!(host_focused(cx));
    // Keys still reach the surface: Tab focuses the first node.
    key(cx, "tab");
    assert_eq!(focus_target(cx, &entity), Some(id(100_000)));
    // A Focus request restores GPUI focus to the host if something took it.
    cx.update(gpui::Window::blur);
    assert!(!host_focused(cx));
    act(cx, &entity, 100_001, Focus);
    assert!(host_focused(cx));
    Ok(())
}

/// Every action on `node` is a no-op: no event, no focus or offset change, no panic.
fn assert_inert(
    cx: &mut gpui::VisualTestContext,
    entity: &gpui::Entity<Surface>,
    events: &Events,
    node: u64,
    case: &str,
) {
    let focus = focus_target(cx, entity);
    let scroller = offset_y(cx, entity, SCROLLER);
    let list = offset_y(cx, entity, LIST);
    for action in [Click, Focus, ScrollIntoView, Blur] {
        let inert = cx.update(|_, cx| {
            entity.update(cx, |surface, _| {
                let Surface { tree, renderer, .. } = surface;
                !renderer.accessibility_action(tree, id(node), action)
            })
        });
        assert!(inert, "{case}: {action:?} acted");
        act(cx, entity, node, action);
        assert!(taken(events).is_empty(), "{case}: {action:?} posted events");
        assert_eq!(
            focus_target(cx, entity),
            focus,
            "{case}: {action:?} moved focus"
        );
        assert_eq!(
            offset_y(cx, entity, SCROLLER).to_bits(),
            scroller.to_bits(),
            "{case}"
        );
        assert_eq!(
            offset_y(cx, entity, LIST).to_bits(),
            list.to_bits(),
            "{case}"
        );
    }
}

fn patch(node: u64, props: PropsPatch) -> Op {
    Op::Patch {
        id: id(node),
        props,
    }
}

#[test]
fn stale_and_ineligible_targets_are_inert() -> TestResult {
    let mut app = TestAppContext::single();
    let mut ops = scroller()?;
    let hidden_from_assistive = Accessibility {
        hidden: true,
        ..Accessibility::default()
    };
    ops.extend([
        view(100_000, focusable_pressable()),
        append(0, 100_000),
        // Destroyed, display-hidden, under a hidden ancestor, detached.
        view(100_001, focusable_pressable()),
        append(0, 100_001),
        view(100_002, focusable_pressable()),
        append(0, 100_002),
        view(100_003, Props::default()),
        append(0, 100_003),
        view(100_004, focusable_pressable()),
        append(100_003, 100_004),
        view(100_005, focusable_pressable()),
        append(0, 100_005),
        // Under an accessibility-hidden ancestor.
        view(
            100_006,
            Props {
                accessibility: Some(Box::new(hidden_from_assistive)),
                ..Props::default()
            },
        ),
        append(0, 100_006),
        input_node(100_007, true, true),
        append(100_006, 100_007),
        // Inline text: no derived state.
        text(100_008, focusable_pressable()),
        append(0, 100_008),
        text(100_009, focusable_pressable()),
        append(100_008, 100_009),
        // Neither pressable nor focusable.
        view(100_010, styled(sized(10.0, 10.0))),
        append(SCROLLED, 100_010),
    ]);
    let (entity, cx, events) = mounted(&mut app, ops)?;
    act(cx, &entity, 100_000, Focus);
    taken(&events);
    commit(
        cx,
        &entity,
        vec![
            Op::Remove {
                parent: id(0),
                child: id(100_001),
            },
            Op::Destroy { id: id(100_001) },
            patch(
                100_002,
                PropsPatch {
                    hidden: Patch::Set(true),
                    ..PropsPatch::default()
                },
            ),
            patch(
                100_003,
                PropsPatch {
                    hidden: Patch::Set(true),
                    ..PropsPatch::default()
                },
            ),
            Op::Remove {
                parent: id(0),
                child: id(100_005),
            },
        ],
    )?;
    for (node, case) in [
        (100_001, "destroyed"),
        (100_002, "hidden"),
        (100_004, "hidden ancestor"),
        (100_005, "detached"),
        (100_006, "accessibility-hidden"),
        (100_007, "accessibility-hidden ancestor"),
        (100_009, "inline span"),
        (99_999, "never created"),
    ] {
        assert_inert(cx, &entity, &events, node, case);
    }
    // The surface root is not a target either; Blur on it clears focus (host request),
    // so check the others only.
    for action in [Click, Focus, ScrollIntoView] {
        act(cx, &entity, 0, action);
    }
    assert!(taken(&events).is_empty());
    // Each action's own requirement.
    act(cx, &entity, 100_010, Click);
    act(cx, &entity, 100_010, Focus);
    act(cx, &entity, SCROLLED + 9, Focus);
    assert!(taken(&events).is_empty());
    assert_eq!(focus_target(cx, &entity), Some(id(100_000)));
    Ok(())
}

#[test]
fn rows_beyond_the_content_cap_are_inert() -> TestResult {
    let mut app = TestAppContext::single();
    // Every row is 2^24 points, so only row 0 starts inside the content cap.
    let (entity, cx, events) = mounted(&mut app, list(16_777_216.0)?)?;
    assert_inert(cx, &entity, &events, ROW_CHILD + 1, "beyond the cap");
    assert_inert(cx, &entity, &events, ROW + 1, "row beyond the cap");
    act(cx, &entity, ROW_CHILD, Click);
    assert_eq!(taken(&events), vec![(id(ROW_CHILD), EventKind::Press)]);
    Ok(())
}

#[test]
fn a_reveal_whose_target_a_commit_retires_before_layout_is_dropped() -> TestResult {
    let retire = [
        vec![
            Op::Remove {
                parent: id(SCROLLER),
                child: id(SCROLLED + 8),
            },
            Op::Destroy {
                id: id(SCROLLED + 8),
            },
        ],
        vec![patch(
            SCROLLED + 8,
            PropsPatch {
                hidden: Patch::Set(true),
                ..PropsPatch::default()
            },
        )],
        vec![Op::Remove {
            parent: id(SCROLLER),
            child: id(SCROLLED + 8),
        }],
    ];
    for (case, ops) in retire.into_iter().enumerate() {
        let mut app = TestAppContext::single();
        let (entity, cx, events) = mounted(&mut app, scroller()?)?;
        let surface = entity.downgrade();
        // One update: the request and the commit land before the next frame.
        cx.update(|window, cx| {
            crate::application::accessibility_action(
                &surface,
                id(SCROLLED + 8),
                ScrollIntoView,
                window,
                cx,
            );
            entity.update(cx, |surface, cx| surface.apply(batch(ops), cx))
        })?;
        assert!(offset_y(cx, &entity, SCROLLER).abs() < 1e-9, "case {case}");
        assert!(taken(&events).is_empty());
    }
    // A Text that becomes inline loses its derived state the same way.
    let mut app = TestAppContext::single();
    let ops = vec![
        view(
            SCROLLER,
            Props {
                scroll: Scroll::Vertical,
                style: sized(200.0, 100.0),
                ..Props::default()
            },
        ),
        append(0, SCROLLER),
        view(SCROLLED, styled(sized(100.0, 400.0))),
        append(SCROLLER, SCROLLED),
        text(SCROLLED + 1, Props::default()),
        append(SCROLLER, SCROLLED + 1),
        text(SCROLLED + 2, Props::default()),
        append(SCROLLER, SCROLLED + 2),
    ];
    let (entity, cx, _) = mounted(&mut app, ops)?;
    let surface = entity.downgrade();
    cx.update(|window, cx| {
        crate::application::accessibility_action(
            &surface,
            id(SCROLLED + 2),
            ScrollIntoView,
            window,
            cx,
        );
        entity.update(cx, |surface, cx| {
            surface.apply(
                batch(vec![
                    Op::Remove {
                        parent: id(SCROLLER),
                        child: id(SCROLLED + 2),
                    },
                    append(SCROLLED + 1, SCROLLED + 2),
                ]),
                cx,
            )
        })
    })?;
    assert!(offset_y(cx, &entity, SCROLLER).abs() < 1e-9);
    Ok(())
}

/// One node per advertising rule, beside the `ScrollView` and list fixtures.
fn advertising() -> Result<Vec<Op>, Box<dyn Error>> {
    let labelled = Accessibility {
        label: tansy_core::AccessibilityText::new("Group".into())?,
        ..Accessibility::default()
    };
    let mut ops = scroller()?;
    ops.extend(list(20.0)?);
    ops.extend([
        view(100_000, pressable(sized(10.0, 10.0))),
        append(0, 100_000),
        view(
            100_001,
            Props {
                focusable: true,
                ..Props::default()
            },
        ),
        append(0, 100_001),
        view(100_002, focusable_pressable()),
        append(0, 100_002),
        input_node(100_003, false, true),
        append(0, 100_003),
        input_node(100_004, false, false),
        append(0, 100_004),
        text(100_005, pressable(Style::default())),
        append(0, 100_005),
        raw(100_006, "Go"),
        append(100_005, 100_006),
        view(
            100_007,
            Props {
                accessibility: Some(Box::new(labelled.clone())),
                ..Props::default()
            },
        ),
        append(0, 100_007),
        // Clipping without scrolling reveals nothing.
        view(
            100_008,
            Props {
                style: Style {
                    overflow: Some(tansy_core::Overflow::Hidden),
                    ..sized(50.0, 50.0)
                },
                ..Props::default()
            },
        ),
        append(0, 100_008),
        view(100_009, pressable(sized(10.0, 10.0))),
        append(100_008, 100_009),
        // A labelled Group inside the ScrollView, and a button inside it.
        view(
            100_010,
            Props {
                accessibility: Some(Box::new(labelled)),
                ..Props::default()
            },
        ),
        append(SCROLLED + 9, 100_010),
        view(100_011, pressable(sized(10.0, 10.0))),
        append(100_010, 100_011),
    ]);
    Ok(ops)
}

#[test]
fn advertised_actions_follow_press_text_input_focus_and_scroll_ancestry() -> TestResult {
    let mut app = TestAppContext::single();
    let (entity, cx, _) = mounted(&mut app, advertising()?)?;
    let advertised = |cx: &mut gpui::VisualTestContext, node: u64| {
        cx.update(|_, cx| {
            let surface = entity.read(cx);
            let published = surface
                .renderer
                .accessibility_node(&surface.tree, id(node), Bounds::default(), 1.0)
                .unwrap_or_else(|| unreachable!("node {node} is published"));
            [
                Action::Click,
                Action::Focus,
                Action::ScrollIntoView,
                Action::Blur,
            ]
            .map(|action| published.supports_action(action))
        })
    };
    let cases = [
        (100_000, [true, false, false, false], "pressable"),
        (100_001, [false, true, false, false], "focusable"),
        (
            100_002,
            [true, true, false, false],
            "pressable and focusable",
        ),
        (100_003, [true, true, false, false], "text input"),
        (
            100_004,
            [true, false, false, false],
            "unfocusable text input",
        ),
        (100_005, [true, false, false, false], "pressable paragraph"),
        (100_007, [false, false, false, false], "labelled group"),
        (100_008, [false, false, false, false], "clip"),
        (
            100_009,
            [true, false, false, false],
            "inside a clip that does not scroll",
        ),
        (
            SCROLLER,
            [false, false, false, false],
            "the scroll container itself",
        ),
        (SCROLLED, [true, true, true, false], "scroll view child"),
        (
            100_010,
            [false, false, true, false],
            "group in a scroll view",
        ),
        (
            100_011,
            [true, false, true, false],
            "nested in a scroll view",
        ),
        (ROW_CHILD, [true, true, true, false], "inside a list row"),
    ];
    for (node, expected, case) in cases {
        assert_eq!(advertised(cx, node), expected, "{case}");
    }
    Ok(())
}
