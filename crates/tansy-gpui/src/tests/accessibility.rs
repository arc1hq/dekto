//! Assistive-technology actions through the production listener path: the renderer
//! re-validates the target inside the surface lease and the surface delivers the
//! queued events after it. Headless GPUI never activates its adapter, so these tests
//! call the listener body that paint registers while the adapter is active.
use super::{fixtures::*, *};
use crate::retained::a11y::AccessibilityAction::{self, Blur, Click, Focus, ScrollIntoView};
use gpui::accesskit::{Action, Role};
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
    let (entity, cx) = app.add_active_window_view(move |window, cx| {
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
        style: (sized(100.0, 40.0)).into(),
        ..Props::default()
    }
}

fn input_node(node: u64, press: bool, focusable: bool) -> Op {
    let mut props = TextInputProps::default();
    props.props.press = press;
    props.props.focusable = focusable;
    *props.props.style = sized(100.0, 30.0);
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
                style: (sized(200.0, 100.0)).into(),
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
                    outline: false,
                    row_metadata: tansy_core::ListMetadata::default(),
                    reorder: false,
                    selection: None,
                    windowed: false,
                    axis: ListAxis::Vertical,
                    extent: tansy_core::ListExtent::Fixed(ItemExtent::new(extent)?),
                    overscan: Some(Overscan::new(0.0)?),
                })),
                style: (sized(200.0, 100.0)).into(),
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
fn click_posts_exactly_one_ordered_press_and_keeps_focus_on_a_non_focusable_target() -> TestResult {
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
    // A pressable node that cannot take focus keeps focus where it was.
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
    assert_eq!(
        taken(&events),
        vec![
            (id(100_003), EventKind::Blur),
            (id(ROW_CHILD), EventKind::Focus),
            (id(ROW_CHILD), EventKind::Press),
        ]
    );
    Ok(())
}

#[test]
fn click_focuses_a_focusable_target_as_a_pointer_press_would_before_its_press() -> TestResult {
    let mut app = TestAppContext::single();
    let (entity, cx, events) = mounted(
        &mut app,
        vec![
            view(100_000, focusable_pressable()),
            append(0, 100_000),
            view(100_001, focusable_pressable()),
            append(0, 100_001),
        ],
    )?;
    act(cx, &entity, 100_000, Focus);
    assert!(cx.update(|_, cx| entity.read(cx).renderer.focus_ring_on(id(100_000))));
    taken(&events);
    act(cx, &entity, 100_001, Click);
    // One blur/focus pair, queued before the press so JS sees focus move first.
    assert_eq!(
        taken(&events),
        vec![
            (id(100_000), EventKind::Blur),
            (id(100_001), EventKind::Focus),
            (id(100_001), EventKind::Press),
        ]
    );
    assert_eq!(focus_target(cx, &entity), Some(id(100_001)));
    // Pointer focus is not focus-visible.
    assert!(!cx.update(|_, cx| entity.read(cx).renderer.focus_ring_on(id(100_001))));
    // Clicking the focus target again changes no focus.
    act(cx, &entity, 100_001, Click);
    assert_eq!(taken(&events), vec![(id(100_001), EventKind::Press)]);
    // As a pointer press on a keyboard-focused node does, Click ends focus-visible.
    act(cx, &entity, 100_000, Focus);
    taken(&events);
    act(cx, &entity, 100_000, Click);
    assert_eq!(taken(&events), vec![(id(100_000), EventKind::Press)]);
    assert!(!cx.update(|_, cx| entity.read(cx).renderer.focus_ring_on(id(100_000))));
    Ok(())
}

/// The MENU-S10 defect: with focus on trigger A, an assistive press on trigger B
/// opens B's menu, and choosing an item and closing must return focus to B, not A.
#[test]
fn click_opening_a_menu_makes_its_trigger_the_return_focus_target() -> TestResult {
    use tansy_core::{
        Layer, PopoverAlign, PopoverAnchor, PopoverInitialFocus, PopoverLayer, PopoverNavigation,
        PopoverSide,
    };
    const A: u64 = 100_000;
    const B: u64 = 100_001;
    const MENU: u64 = 100_002;
    const SMALL: u64 = 100_003;
    const MEDIUM: u64 = 100_004;
    let mut app = TestAppContext::single();
    let (entity, cx, events) = mounted(
        &mut app,
        vec![
            view(A, focusable_pressable()),
            append(0, A),
            view(B, focusable_pressable()),
            append(0, B),
        ],
    )?;
    key(cx, "tab");
    assert_eq!(focus_target(cx, &entity), Some(id(A)));
    taken(&events);
    act(cx, &entity, B, Click);
    let recorded = taken(&events);
    assert_eq!(recorded.last(), Some(&(id(B), EventKind::Press)));
    // What a Picker's JS commits on press: a menu popover anchored to the trigger.
    let menu = Props {
        view: Layer::Popover(PopoverLayer {
            anchor: PopoverAnchor::Node(id(B)),
            side: PopoverSide::Bottom,
            align: PopoverAlign::Start,
            offset: NonNegative::ZERO,
            match_width: false,
            navigation: PopoverNavigation::Menu,
            initial_focus: PopoverInitialFocus::First,
        })
        .into(),
        style: sized(100.0, 80.0).into(),
        ..Props::default()
    };
    commit(
        cx,
        &entity,
        vec![
            view(MENU, menu),
            append(0, MENU),
            view(SMALL, focusable_pressable()),
            append(MENU, SMALL),
            view(MEDIUM, focusable_pressable()),
            append(MENU, MEDIUM),
        ],
    )?;
    // The background trigger is out of scope while its menu is open.
    act(cx, &entity, A, Click);
    taken(&events);
    act(cx, &entity, SMALL, Click);
    assert_eq!(taken(&events).last(), Some(&(id(SMALL), EventKind::Press)));
    // The item's press handler closes the menu.
    commit(
        cx,
        &entity,
        vec![
            Op::Remove {
                parent: id(0),
                child: id(MENU),
            },
            Op::Destroy { id: id(MENU) },
        ],
    )?;
    assert_eq!(focus_target(cx, &entity), Some(id(B)));
    assert!(taken(&events).contains(&(id(B), EventKind::Focus)));
    Ok(())
}

#[test]
fn click_inside_an_open_modal_focuses_its_target_and_background_click_stays_inert() -> TestResult {
    use tansy_core::{Layer, ModalLayer};
    const PAGE: u64 = 100_000;
    const MODAL: u64 = 100_001;
    const FIRST: u64 = 100_002;
    const SECOND: u64 = 100_003;
    let mut app = TestAppContext::single();
    let (entity, cx, events) = mounted(
        &mut app,
        vec![
            view(PAGE, focusable_pressable()),
            append(0, PAGE),
            view(
                MODAL,
                Props {
                    view: Layer::Modal(ModalLayer {
                        open: true,
                        ..ModalLayer::default()
                    })
                    .into(),
                    ..Props::default()
                },
            ),
            append(0, MODAL),
            view(FIRST, focusable_pressable()),
            append(MODAL, FIRST),
            view(SECOND, focusable_pressable()),
            append(MODAL, SECOND),
        ],
    )?;
    assert_eq!(focus_target(cx, &entity), Some(id(FIRST)));
    taken(&events);
    act(cx, &entity, PAGE, Click);
    assert!(taken(&events).is_empty());
    assert_eq!(focus_target(cx, &entity), Some(id(FIRST)));
    act(cx, &entity, SECOND, Click);
    assert_eq!(
        taken(&events),
        vec![
            (id(FIRST), EventKind::Blur),
            (id(SECOND), EventKind::Focus),
            (id(SECOND), EventKind::Press),
        ]
    );
    assert_eq!(focus_target(cx, &entity), Some(id(SECOND)));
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
fn rows_beyond_the_old_content_cap_can_be_revealed_and_activated() -> TestResult {
    let mut app = TestAppContext::single();
    let (entity, cx, events) = mounted(&mut app, list(16_777_216.0)?)?;
    act(cx, &entity, ROW_CHILD + 1, ScrollIntoView);
    assert!(offset_y(cx, &entity, LIST) >= 16_777_216.0);
    act(cx, &entity, ROW_CHILD + 1, Click);
    assert_eq!(
        taken(&events),
        vec![
            (id(ROW_CHILD + 1), EventKind::Focus),
            (id(ROW_CHILD + 1), EventKind::Press),
        ]
    );
    act(cx, &entity, ROW_CHILD, Click);
    assert_eq!(
        taken(&events),
        vec![
            (id(ROW_CHILD + 1), EventKind::Blur),
            (id(ROW_CHILD), EventKind::Focus),
            (id(ROW_CHILD), EventKind::Press),
        ]
    );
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
                style: (sized(200.0, 100.0)).into(),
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
                }
                .into(),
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

// List semantics: the snapshot a list publishes, loaded into the consumer AccessKit
// runs. Every list below is 200 by 100 points with 20-point rows unless it says
// otherwise, so five rows fill the viewport.

const TEXT_LIST: u64 = 200_000;
const TEXT_ROW: u64 = 200_001;
/// Row `index`'s paragraph is `TEXT_PARAGRAPH + index`, reading "Item {index}".
const TEXT_PARAGRAPH: u64 = 300_000;
const TEXT_RAW: u64 = 400_000;

fn list_config(extent: f64, overscan: Option<f64>) -> Result<ListConfig, Box<dyn Error>> {
    Ok(ListConfig {
        outline: false,
        row_metadata: tansy_core::ListMetadata::default(),
        reorder: false,
        selection: None,
        windowed: false,
        axis: ListAxis::Vertical,
        extent: tansy_core::ListExtent::Fixed(ItemExtent::new(extent)?),
        overscan: overscan.map(Overscan::new).transpose()?,
    })
}

/// `rows` rows under list `list`, row `index` being `first_row + index` holding one
/// paragraph that reads "Item {index}"; `row_props` gives each row its props.
fn text_rows(
    list: u64,
    first_row: u64,
    paragraphs: u64,
    raw_texts: u64,
    count: u64,
    row_props: impl Fn(u64) -> Props,
) -> Vec<Op> {
    // Identities are created in increasing order: every row, paragraph, then raw.
    let mut ops = Vec::new();
    for index in 0..count {
        ops.extend([
            view(first_row + index, row_props(index)),
            append(list, first_row + index),
        ]);
    }
    for index in 0..count {
        ops.extend([
            text(paragraphs + index, Props::default()),
            append(first_row + index, paragraphs + index),
        ]);
    }
    for index in 0..count {
        ops.extend([
            raw(raw_texts + index, &format!("Item {index}")),
            append(paragraphs + index, raw_texts + index),
        ]);
    }
    ops
}

fn text_list(
    rows: u64,
    overscan: Option<f64>,
    row_props: impl Fn(u64) -> Props,
) -> Result<Vec<Op>, Box<dyn Error>> {
    let mut ops = vec![
        view(
            TEXT_LIST,
            Props {
                list: Some(Box::new(list_config(20.0, overscan)?)),
                style: (sized(200.0, 100.0)).into(),
                ..Props::default()
            },
        ),
        append(0, TEXT_LIST),
    ];
    ops.extend(text_rows(
        TEXT_LIST,
        TEXT_ROW,
        TEXT_PARAGRAPH,
        TEXT_RAW,
        rows,
        row_props,
    ));
    Ok(ops)
}

fn declaring(declaration: Accessibility) -> Props {
    Props {
        accessibility: Some(Box::new(declaration)),
        ..Props::default()
    }
}

/// The surface's current snapshot as the consumer loads it, at origin 0 and the
/// window's scale.
fn consumer(
    cx: &mut gpui::VisualTestContext,
    entity: &gpui::Entity<Surface>,
) -> accesskit_consumer::Tree {
    consumer_with_host_focus(cx, entity, true)
}

/// As `consumer`, with the adapter's view focus state given: macOS reports the view
/// unfocused while the window is not key, and GPUI can leave it unfocused (docs/gpui.md
/// workaround 13).
fn consumer_with_host_focus(
    cx: &mut gpui::VisualTestContext,
    entity: &gpui::Entity<Surface>,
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

/// Whether `node` is in the hierarchy a platform adapter exposes: reachable from the
/// root through children that survive the common filter, as `accesskit_macos` walks
/// `AXChildren`.
fn reachable_through_filter(consumer: &accesskit_consumer::Tree, node: u64) -> bool {
    let mut pending = vec![consumer.state().root()];
    while let Some(current) = pending.pop() {
        if current.locate().0.0 == node {
            return true;
        }
        pending.extend(current.filtered_children(accesskit_consumer::common_filter));
    }
    false
}

/// Both host focus states: the focused node and the row holding it stay in the
/// adapter's hierarchy, wherever the row is.
fn assert_focus_survives_the_filter(
    cx: &mut gpui::VisualTestContext,
    entity: &gpui::Entity<Surface>,
    nodes: &[u64],
) {
    for host_focused in [true, false] {
        let tree = consumer_with_host_focus(cx, entity, host_focused);
        for &node in nodes {
            assert!(
                reachable_through_filter(&tree, node),
                "{node} is filtered out (host focused: {host_focused})"
            );
        }
    }
}

fn ak(consumer: &accesskit_consumer::Tree, node: u64) -> accesskit_consumer::Node<'_> {
    consumer
        .state()
        .node_by_tree_local_id(gpui::accesskit::NodeId(node), gpui::accesskit::TreeId::ROOT)
        .unwrap_or_else(|| unreachable!("node {node} is published"))
}

fn is_published(consumer: &accesskit_consumer::Tree, node: u64) -> bool {
    consumer
        .state()
        .node_by_tree_local_id(gpui::accesskit::NodeId(node), gpui::accesskit::TreeId::ROOT)
        .is_some()
}

fn child_ids(consumer: &accesskit_consumer::Tree, node: u64) -> Vec<u64> {
    ak(consumer, node)
        .children()
        .map(|child| child.locate().0.0)
        .collect()
}

/// What `VoiceOver` counts: the children that survive the consumer's common filter.
fn filtered_child_ids(consumer: &accesskit_consumer::Tree, node: u64) -> Vec<u64> {
    ak(consumer, node)
        .filtered_children(accesskit_consumer::common_filter)
        .map(|child| child.locate().0.0)
        .collect()
}

fn position(consumer: &accesskit_consumer::Tree, node: u64) -> Option<usize> {
    ak(consumer, node).position_in_set()
}

fn rows(first: u64, range: std::ops::RangeInclusive<u64>) -> Vec<u64> {
    range.map(|index| first + index).collect()
}

#[test]
fn lists_and_rows_publish_roles_set_size_and_visible_positions() -> TestResult {
    use tansy_core::AccessibilityRole;
    let mut app = TestAppContext::single();
    let third = tansy_core::AccessibilityText::new("Third".into())?;
    let ops = text_list(200, Some(0.0), |index| match index {
        1 => declaring(Accessibility {
            role: Some(AccessibilityRole::Button),
            ..Accessibility::default()
        }),
        3 => declaring(Accessibility {
            label: third.clone(),
            ..Accessibility::default()
        }),
        5 => declaring(Accessibility {
            role: Some(AccessibilityRole::Link),
            ..Accessibility::default()
        }),
        _ => Props::default(),
    })?;
    let (entity, cx, _) = mounted(&mut app, ops)?;
    let tree = consumer(cx, &entity);
    let list = ak(&tree, TEXT_LIST);
    assert_eq!(list.role(), Role::List);
    assert_eq!(list.size_of_set(), Some(200));
    // Five rows in view and the estimated neighbour after them; nothing before row 0.
    assert_eq!(child_ids(&tree, TEXT_LIST), rows(TEXT_ROW, 0..=5));
    for index in 0..=5 {
        assert_eq!(
            position(&tree, TEXT_ROW + index),
            Some(usize::try_from(index)? + 1)
        );
    }
    assert_eq!(ak(&tree, TEXT_ROW).role(), Role::ListItem);
    // A declared row role wins, realized or estimated.
    assert_eq!(ak(&tree, TEXT_ROW + 1).role(), Role::Button);
    assert_eq!(ak(&tree, TEXT_ROW + 5).role(), Role::Link);
    assert_eq!(ak(&tree, TEXT_ROW + 5).data().label(), Some("Item 5"));
    assert!(child_ids(&tree, TEXT_ROW + 5).is_empty());

    // In one commit: hide row 1, accessibility-hide row 2, insert a row before row 0,
    // remove row 4 and move row 3 after row 6.
    let hidden_declaration = Accessibility {
        hidden: true,
        ..Accessibility::default()
    };
    commit(
        cx,
        &entity,
        vec![
            patch(
                TEXT_ROW + 1,
                PropsPatch {
                    hidden: Patch::Set(true),
                    ..PropsPatch::default()
                },
            ),
            patch(
                TEXT_ROW + 2,
                PropsPatch {
                    accessibility: Some(Box::new(Patch::Set(hidden_declaration))),
                    ..PropsPatch::default()
                },
            ),
            view(500_000, Props::default()),
            text(500_001, Props::default()),
            raw(500_002, "New"),
            append(500_000, 500_001),
            append(500_001, 500_002),
            Op::Insert {
                parent: id(TEXT_LIST),
                child: id(500_000),
                before: id(TEXT_ROW),
            },
            Op::Remove {
                parent: id(TEXT_LIST),
                child: id(TEXT_ROW + 4),
            },
            Op::Remove {
                parent: id(TEXT_LIST),
                child: id(TEXT_ROW + 3),
            },
            Op::Insert {
                parent: id(TEXT_LIST),
                child: id(TEXT_ROW + 3),
                before: id(TEXT_ROW + 7),
            },
        ],
    )?;
    let tree = consumer(cx, &entity);
    // Order: New, 0, (1 hidden), 2, 5, 6, 3, 7. Display-hidden and removed rows do not
    // count; the accessibility-hidden row is not published but keeps its place.
    assert_eq!(ak(&tree, TEXT_LIST).size_of_set(), Some(199));
    assert_eq!(
        child_ids(&tree, TEXT_LIST),
        [500_000, TEXT_ROW, TEXT_ROW + 5, TEXT_ROW + 6, TEXT_ROW + 3]
    );
    let positions: Vec<_> = child_ids(&tree, TEXT_LIST)
        .into_iter()
        .map(|row| position(&tree, row))
        .collect();
    assert_eq!(positions, [Some(1), Some(2), Some(4), Some(5), Some(6)]);
    // The moved row is now the estimated neighbour, named by its declared label.
    assert_eq!(ak(&tree, TEXT_ROW + 3).data().label(), Some("Third"));
    assert!(child_ids(&tree, TEXT_ROW + 3).is_empty());
    assert!(!is_published(&tree, TEXT_ROW + 1));
    assert!(!is_published(&tree, TEXT_ROW + 2));
    Ok(())
}

/// Lists A (no overscan) and B (40 points of overscan), both scrolled so rows 20 to
/// 24 are in view. Rows have cross-axis margins, which their boxes must keep.
fn twin_lists() -> Result<Vec<Op>, Box<dyn Error>> {
    let margined = |_| Props {
        style: Style {
            margin: Some(tansy_core::Edges {
                top: tansy_core::Finite::new(0.0).unwrap_or_else(|_| unreachable!("finite")),
                right: tansy_core::Finite::new(7.0).unwrap_or_else(|_| unreachable!("finite")),
                bottom: tansy_core::Finite::new(0.0).unwrap_or_else(|_| unreachable!("finite")),
                left: tansy_core::Finite::new(5.0).unwrap_or_else(|_| unreachable!("finite")),
            }),
            ..Style::default()
        }
        .into(),
        ..Props::default()
    };
    let mut ops = text_list(100, Some(0.0), margined)?;
    ops.extend([
        view(
            600_000,
            Props {
                list: Some(Box::new(list_config(20.0, Some(40.0))?)),
                style: (sized(200.0, 100.0)).into(),
                ..Props::default()
            },
        ),
        append(0, 600_000),
    ]);
    ops.extend(text_rows(600_000, 600_001, 700_000, 800_000, 100, margined));
    Ok(ops)
}

#[test]
fn neighbours_have_index_bounds_text_labels_and_survive_the_consumer_filter() -> TestResult {
    use accesskit_consumer::{FilterResult, common_filter};
    let mut app = TestAppContext::single();
    let (entity, cx, _) = mounted(&mut app, twin_lists()?)?;
    act(cx, &entity, TEXT_ROW + 24, ScrollIntoView);
    act(cx, &entity, 600_001 + 24, ScrollIntoView);
    assert!((offset_y(cx, &entity, TEXT_LIST) - 400.0).abs() < 1e-9);
    assert!((offset_y(cx, &entity, 600_000) - 400.0).abs() < 1e-9);
    let tree = consumer(cx, &entity);
    // Overscan rows are not published: both lists show the same seven rows.
    assert_eq!(child_ids(&tree, TEXT_LIST), rows(TEXT_ROW, 19..=25));
    assert_eq!(child_ids(&tree, 600_000), rows(600_001, 19..=25));
    // VoiceOver counts what the filter keeps: every row in view and both neighbours.
    assert_eq!(
        filtered_child_ids(&tree, TEXT_LIST),
        rows(TEXT_ROW, 19..=25)
    );
    assert_eq!(filtered_child_ids(&tree, 600_000), rows(600_001, 19..=25));
    let relative = |list: u64, row: u64| {
        let list = ak(&tree, list)
            .bounding_box()
            .unwrap_or_else(|| unreachable!("lists have bounds"));
        let row = ak(&tree, row)
            .bounding_box()
            .unwrap_or_else(|| unreachable!("rows have bounds"));
        (
            row.x0 - list.x0,
            row.y0 - list.y0,
            row.x1 - list.x0,
            row.y1 - list.y0,
        )
    };
    for index in [19, 25] {
        let estimated = TEXT_ROW + index;
        assert!(
            child_ids(&tree, estimated).is_empty(),
            "A's row {index} is estimated"
        );
        assert_eq!(
            child_ids(&tree, 600_001 + index),
            [700_000 + index],
            "B's row {index} is laid out"
        );
        // Index arithmetic puts the estimate exactly where layout puts the row.
        assert_eq!(
            relative(TEXT_LIST, estimated),
            relative(600_000, 600_001 + index)
        );
        let node = ak(&tree, estimated);
        assert_eq!(node.data().label(), Some(format!("Item {index}").as_str()));
        assert!(node.data().supports_action(Action::ScrollIntoView));
        assert!(!node.data().supports_action(Action::Click));
        assert!(!node.data().supports_action(Action::Focus));
        assert_eq!(common_filter(&node), FilterResult::Include);
    }
    let scale = f64::from(cx.update(|window, _| window.scale_factor()));
    let physical =
        |x0: f64, y0: f64, x1: f64, y1: f64| (x0 * scale, y0 * scale, x1 * scale, y1 * scale);
    assert_eq!(
        relative(TEXT_LIST, TEXT_ROW + 19),
        physical(5.0, -20.0, 193.0, 0.0)
    );
    assert_eq!(
        relative(TEXT_LIST, TEXT_ROW + 25),
        physical(5.0, 100.0, 193.0, 120.0)
    );

    // ScrollIntoView on the trailing neighbour reveals it by index arithmetic, and the
    // next snapshot publishes the new window.
    act(cx, &entity, TEXT_ROW + 25, ScrollIntoView);
    assert!((offset_y(cx, &entity, TEXT_LIST) - 420.0).abs() < 1e-9);
    let tree = consumer(cx, &entity);
    assert_eq!(child_ids(&tree, TEXT_LIST), rows(TEXT_ROW, 20..=26));
    assert_eq!(child_ids(&tree, TEXT_ROW + 25), [TEXT_PARAGRAPH + 25]);
    assert!(child_ids(&tree, TEXT_ROW + 26).is_empty());
    assert_eq!(position(&tree, TEXT_ROW + 26), Some(27));
    // The leading one too.
    act(cx, &entity, TEXT_ROW + 20, ScrollIntoView);
    assert!((offset_y(cx, &entity, TEXT_LIST) - 400.0).abs() < 1e-9);
    Ok(())
}

#[test]
fn an_off_window_focused_row_is_published_and_is_the_consumer_focus() -> TestResult {
    use accesskit_consumer::{FilterResult, common_filter};
    let mut app = TestAppContext::single();
    let (entity, cx, _) = mounted(&mut app, list(20.0)?)?;
    // Focus a row's child, then scroll back to the top without moving focus.
    act(cx, &entity, ROW_CHILD + 150, Focus);
    act(cx, &entity, ROW, ScrollIntoView);
    assert_eq!(focus_target(cx, &entity), Some(id(ROW_CHILD + 150)));
    assert!(offset_y(cx, &entity, LIST).abs() < 1e-9);
    let tree = consumer(cx, &entity);
    let mut expected = rows(ROW, 0..=5);
    expected.push(ROW + 150);
    assert_eq!(child_ids(&tree, LIST), expected);
    assert_eq!(position(&tree, ROW + 150), Some(151));
    // The row has no layout; the focused node is published under it, at its box.
    assert_eq!(child_ids(&tree, ROW + 150), [ROW_CHILD + 150]);
    let focused = tree
        .state()
        .focus()
        .unwrap_or_else(|| unreachable!("the consumer has a focus"));
    assert_eq!(focused.locate().0.0, ROW_CHILD + 150);
    assert_eq!(focused.role(), Role::Button);
    assert_eq!(focused.bounding_box(), ak(&tree, ROW + 150).bounding_box());
    for action in [Action::Click, Action::Focus, Action::ScrollIntoView] {
        assert!(focused.data().supports_action(action));
    }
    assert_eq!(common_filter(&focused), FilterResult::Include);
    // The row's box is outside the clipping list and so is its preceding sibling, the
    // after-window neighbour: only an unclipped list keeps the row and the focus in it.
    assert_focus_survives_the_filter(cx, &entity, &[ROW + 150, ROW_CHILD + 150]);
    assert!(!ak(&tree, LIST).clips_children());
    // Focus leaving the list restores the clip.
    act(cx, &entity, ROW_CHILD + 150, Blur);
    assert!(ak(&consumer(cx, &entity), LIST).clips_children());
    act(cx, &entity, ROW_CHILD + 150, Focus);
    act(cx, &entity, ROW, ScrollIntoView);

    // A focused row itself, after the window and then before it.
    commit(
        cx,
        &entity,
        vec![patch(
            ROW + 100,
            PropsPatch {
                focusable: Patch::Set(true),
                ..PropsPatch::default()
            },
        )],
    )?;
    act(cx, &entity, ROW + 100, Focus);
    act(cx, &entity, ROW, ScrollIntoView);
    let tree = consumer(cx, &entity);
    let mut expected = rows(ROW, 0..=5);
    expected.push(ROW + 100);
    assert_eq!(child_ids(&tree, LIST), expected);
    assert!(child_ids(&tree, ROW + 100).is_empty());
    assert_eq!(
        tree.state().focus().map(|node| node.locate().0.0),
        Some(ROW + 100)
    );
    assert_focus_survives_the_filter(cx, &entity, &[ROW + 100]);
    act(cx, &entity, ROW + 199, ScrollIntoView);
    let tree = consumer(cx, &entity);
    let mut expected = vec![ROW + 100];
    expected.extend(rows(ROW, 194..=199));
    assert_eq!(child_ids(&tree, LIST), expected);
    assert_eq!(
        tree.state().focus().map(|node| node.locate().0.0),
        Some(ROW + 100)
    );
    assert_focus_survives_the_filter(cx, &entity, &[ROW + 100]);

    // A list declared `none` keeps its bare Group, so focus never re-parents its rows;
    // only the clip is waived.
    commit(
        cx,
        &entity,
        vec![patch(
            LIST,
            PropsPatch {
                accessibility: Some(Box::new(Patch::Set(Accessibility {
                    role: Some(tansy_core::AccessibilityRole::None),
                    ..Accessibility::default()
                }))),
                ..PropsPatch::default()
            },
        )],
    )?;
    let tree = consumer(cx, &entity);
    assert_eq!(ak(&tree, LIST).role(), Role::Group);
    assert!(!ak(&tree, LIST).clips_children());
    assert_eq!(child_ids(&tree, LIST), expected);
    assert_focus_survives_the_filter(cx, &entity, &[ROW + 100]);
    act(cx, &entity, ROW + 100, Blur);
    let tree = consumer(cx, &entity);
    assert_eq!(ak(&tree, LIST).role(), Role::Group);
    assert!(ak(&tree, LIST).clips_children());
    Ok(())
}

#[test]
fn twenty_thousand_rows_publish_only_the_rows_in_view() -> TestResult {
    let mut app = TestAppContext::single();
    // Default overscan: one viewport each side is laid out but never published.
    // Batches are limited in ops; pairs of create and append never straddle a chunk.
    let ops = text_list(20_000, None, |_| Props::default())?;
    let mut chunks = ops.chunks(50_000);
    let (entity, cx, _) = mounted(&mut app, chunks.next().unwrap_or_default().to_vec())?;
    for chunk in chunks {
        commit(cx, &entity, chunk.to_vec())?;
    }
    let published = |cx: &mut gpui::VisualTestContext| {
        cx.update(|_, cx| {
            let surface = entity.read(cx);
            let update =
                surface
                    .renderer
                    .accessibility_update(&surface.tree, Bounds::default(), 1.0);
            // Less the Window root and the host.
            update.nodes.len() - 2
        })
    };
    let realized = |cx: &mut gpui::VisualTestContext| {
        cx.update(|_, cx| entity.read(cx).renderer.list_window(id(TEXT_LIST)).len())
    };
    // The list, five rows in view and one neighbour, each row with its paragraph.
    assert_eq!(published(cx), 1 + 6 * 2);
    assert_eq!(realized(cx), 10);
    act(cx, &entity, TEXT_ROW + 10_000, ScrollIntoView);
    assert_eq!(published(cx), 1 + 7 * 2);
    assert!(realized(cx) > 7);
    let tree = consumer(cx, &entity);
    assert_eq!(child_ids(&tree, TEXT_LIST), rows(TEXT_ROW, 9_995..=10_001));
    assert_eq!(position(&tree, TEXT_ROW + 10_001), Some(10_002));
    assert_eq!(ak(&tree, TEXT_LIST).size_of_set(), Some(20_000));
    Ok(())
}

#[test]
fn rows_beyond_the_old_content_cap_are_published_and_focused() -> TestResult {
    let mut app = TestAppContext::single();
    let (entity, cx, _) = mounted(&mut app, list(16_777_216.0)?)?;
    let tree = consumer(cx, &entity);
    assert_eq!(child_ids(&tree, LIST), [ROW, ROW + 1]);
    assert_eq!(ak(&tree, LIST).size_of_set(), Some(200));
    key(cx, "tab");
    key(cx, "tab");
    assert_eq!(focus_target(cx, &entity), Some(id(ROW_CHILD + 1)));
    let tree = consumer(cx, &entity);
    assert_eq!(child_ids(&tree, LIST), [ROW, ROW + 1, ROW + 2]);
    assert!(is_published(&tree, ROW + 1));
    assert!(is_published(&tree, ROW_CHILD + 1));
    assert_eq!(
        tree.state().focus().map(|node| node.locate().0.0),
        Some(ROW_CHILD + 1)
    );
    Ok(())
}

#[test]
fn nested_lists_keep_independent_positions_and_set_sizes() -> TestResult {
    const OUTER: u64 = 900_000;
    const OUTER_ROW: u64 = 900_001;
    const INNER: u64 = 910_000;
    /// Inner row `column` of outer row `row` is `INNER_ROW + row * 100 + column`.
    const INNER_ROW: u64 = 920_000;
    let mut app = TestAppContext::single();
    let mut ops = vec![
        view(
            OUTER,
            Props {
                list: Some(Box::new(list_config(50.0, Some(0.0))?)),
                style: (sized(200.0, 100.0)).into(),
                ..Props::default()
            },
        ),
        append(0, OUTER),
    ];
    for row in 0..10 {
        ops.extend([
            view(OUTER_ROW + row, Props::default()),
            append(OUTER, OUTER_ROW + row),
        ]);
    }
    for row in 0..10 {
        let mut config = list_config(40.0, Some(0.0))?;
        config.axis = ListAxis::Horizontal;
        ops.extend([
            view(
                INNER + row,
                Props {
                    list: Some(Box::new(config)),
                    style: (sized(200.0, 50.0)).into(),
                    ..Props::default()
                },
            ),
            append(OUTER_ROW + row, INNER + row),
        ]);
    }
    for row in 0..10 {
        for column in 0..30 {
            let inner = INNER_ROW + row * 100 + column;
            ops.extend([view(inner, Props::default()), append(INNER + row, inner)]);
        }
    }
    let (entity, cx, _) = mounted(&mut app, ops)?;
    let check = |cx: &mut gpui::VisualTestContext, first_row_start: u64| {
        let tree = consumer(cx, &entity);
        assert_eq!(child_ids(&tree, OUTER), rows(OUTER_ROW, 0..=2));
        assert_eq!(ak(&tree, OUTER).size_of_set(), Some(10));
        for row in 0..=2 {
            assert_eq!(
                position(&tree, OUTER_ROW + row),
                usize::try_from(row + 1).ok()
            );
        }
        // Outer row 2 is an estimated neighbour: its inner list is not published.
        assert!(!is_published(&tree, INNER + 2));
        for (row, start) in [(0, first_row_start), (1, 0)] {
            let inner = INNER + row;
            let first = INNER_ROW + row * 100;
            assert_eq!(ak(&tree, inner).role(), Role::List);
            assert_eq!(
                ak(&tree, inner).size_of_set(),
                Some(30 - usize::try_from(start).unwrap_or(0))
            );
            assert_eq!(child_ids(&tree, inner), rows(first, start..=start + 5));
            for (offset, column) in (start..=start + 5).enumerate() {
                assert_eq!(position(&tree, first + column), Some(offset + 1));
            }
        }
    };
    check(cx, 0);
    // Hiding the first inner row of outer row 0 renumbers only that inner list.
    commit(
        cx,
        &entity,
        vec![patch(
            INNER_ROW,
            PropsPatch {
                hidden: Patch::Set(true),
                ..PropsPatch::default()
            },
        )],
    )?;
    check(cx, 1);
    Ok(())
}

#[test]
fn off_screen_scroll_subtrees_keep_focus_through_the_platform_filter() -> TestResult {
    const TARGET: u64 = 71_000;
    const OUTSIDE: u64 = 72_000;
    let mut app = TestAppContext::single();
    let mut ops = scroller()?;
    ops.extend([
        view(TARGET, focusable_pressable()),
        append(SCROLLED + 8, TARGET),
        view(OUTSIDE, focusable_pressable()),
        append(0, OUTSIDE),
    ]);
    let (entity, cx, _) = mounted(&mut app, ops)?;
    assert!(ak(&consumer(cx, &entity), SCROLLER).clips_children());
    act(cx, &entity, TARGET, Focus);
    act(cx, &entity, SCROLLED, ScrollIntoView);
    assert_eq!(focus_target(cx, &entity), Some(id(TARGET)));
    assert!(offset_y(cx, &entity, SCROLLER).abs() < 1e-9);
    let tree = consumer(cx, &entity);
    assert!(
        ak(&tree, TARGET)
            .bounding_box()
            .unwrap_or_else(|| unreachable!("target bounds"))
            .y0
            > ak(&tree, SCROLLER)
                .bounding_box()
                .unwrap_or_else(|| unreachable!("scroll bounds"))
                .y1
    );
    assert_focus_survives_the_filter(cx, &entity, &[SCROLLED + 8, TARGET]);
    assert!(!ak(&tree, SCROLLER).clips_children());
    commit(
        cx,
        &entity,
        vec![patch(
            SCROLLER,
            PropsPatch {
                accessibility: Some(Box::new(Patch::Set(Accessibility {
                    role: Some(tansy_core::AccessibilityRole::None),
                    ..Accessibility::default()
                }))),
                ..PropsPatch::default()
            },
        )],
    )?;
    let tree = consumer(cx, &entity);
    assert_eq!(ak(&tree, SCROLLER).role(), Role::Group);
    assert!(!ak(&tree, SCROLLER).clips_children());
    assert_focus_survives_the_filter(cx, &entity, &[SCROLLED + 8, TARGET]);
    act(cx, &entity, OUTSIDE, Focus);
    assert!(ak(&consumer(cx, &entity), SCROLLER).clips_children());
    act(cx, &entity, TARGET, Focus);
    assert!(!ak(&consumer(cx, &entity), SCROLLER).clips_children());
    // Accessibility-hidden focus is not published, so it must not waive a clip.
    commit(
        cx,
        &entity,
        vec![patch(
            TARGET,
            PropsPatch {
                accessibility: Some(Box::new(Patch::Set(Accessibility {
                    hidden: true,
                    ..Accessibility::default()
                }))),
                ..PropsPatch::default()
            },
        )],
    )?;
    assert!(!is_published(&consumer(cx, &entity), TARGET));
    assert!(ak(&consumer(cx, &entity), SCROLLER).clips_children());
    act(cx, &entity, OUTSIDE, Focus);
    assert!(ak(&consumer(cx, &entity), SCROLLER).clips_children());
    Ok(())
}

#[test]
fn input_read_only_semantics_follow_editable_patches_for_both_field_kinds() -> TestResult {
    const INPUT: u64 = 73_000;
    let mut app = TestAppContext::single();
    for multiline in [false, true] {
        for initially_editable in [false, true] {
            let input = TextInputProps {
                default_value: "draft".into(),
                editable: initially_editable,
                multiline: multiline
                    .then(|| tansy_core::Multiline::new(tansy_core::InputEnter::Newline, 1, None))
                    .transpose()?,
                ..TextInputProps::default()
            };
            let (entity, cx, _) = mounted(
                &mut app,
                vec![
                    Op::Create {
                        id: id(INPUT),
                        kind: Kind::TextInput(Box::new(input)),
                    },
                    append(0, INPUT),
                ],
            )?;
            for editable in [initially_editable, !initially_editable, initially_editable] {
                commit(
                    cx,
                    &entity,
                    vec![patch(
                        INPUT,
                        PropsPatch {
                            input: Some(Box::new(tansy_core::TextInputPatch {
                                editable: Patch::Set(editable),
                                ..tansy_core::TextInputPatch::default()
                            })),
                            ..PropsPatch::default()
                        },
                    )],
                )?;
                let tree = consumer(cx, &entity);
                let field = ak(&tree, INPUT);
                assert_eq!(
                    field.role(),
                    if multiline {
                        Role::MultilineTextInput
                    } else {
                        Role::TextInput
                    }
                );
                assert_eq!(field.data().is_read_only(), !editable);
                assert_eq!(field.is_read_only(), !editable);
                assert_eq!(field.value().as_deref(), Some("draft"));
                // Exactly the advertised non-editing actions: no SetValue or
                // ReplaceSelectedText can bypass the macOS read-only predicate.
                let mut expected = field.data().clone();
                expected.clear_actions();
                expected.add_action(Action::Click);
                expected.add_action(Action::Focus);
                assert_eq!(field.data(), &expected);
            }
        }
    }
    Ok(())
}

#[test]
fn input_placeholders_are_separate_from_values_and_update_and_reset() -> TestResult {
    const INPUT: u64 = 73_000;
    let mut app = TestAppContext::single();
    let input = TextInputProps {
        default_value: "draft".into(),
        placeholder: "Enter name".into(),
        ..TextInputProps::default()
    };
    let (entity, cx, _) = mounted(
        &mut app,
        vec![
            Op::Create {
                id: id(INPUT),
                kind: Kind::TextInput(Box::new(input)),
            },
            append(0, INPUT),
        ],
    )?;
    for (placeholder, expected) in [
        (Patch::Keep, Some("Enter name")),
        (Patch::Set("Search".into()), Some("Search")),
        (Patch::Reset, None),
    ] {
        commit(
            cx,
            &entity,
            vec![patch(
                INPUT,
                PropsPatch {
                    input: Some(Box::new(tansy_core::TextInputPatch {
                        placeholder,
                        ..tansy_core::TextInputPatch::default()
                    })),
                    ..PropsPatch::default()
                },
            )],
        )?;
        let tree = consumer(cx, &entity);
        let field = ak(&tree, INPUT);
        assert_eq!(field.placeholder(), expected);
        assert_eq!(field.value().as_deref(), Some("draft"));
        assert_eq!(field.data().label(), None);
    }
    Ok(())
}

#[test]
fn an_unrealized_focused_input_keeps_its_placeholder() -> TestResult {
    let mut app = TestAppContext::single();
    let mut ops = list(20.0)?;
    let target = ROW_CHILD + 150;
    for op in &mut ops {
        if let Op::Create { id: node, kind } = op
            && *node == id(target)
        {
            *kind = Kind::TextInput(Box::new(TextInputProps {
                props: focusable_pressable(),
                default_value: "draft".into(),
                placeholder: "Off-screen field".into(),
                editable: false,
                ..TextInputProps::default()
            }));
        }
    }
    let (entity, cx, _) = mounted(&mut app, ops)?;
    act(cx, &entity, target, Focus);
    act(cx, &entity, ROW, ScrollIntoView);
    let tree = consumer(cx, &entity);
    assert_eq!(child_ids(&tree, ROW + 150), [target]);
    let input = ak(&tree, target);
    assert_eq!(input.placeholder(), Some("Off-screen field"));
    assert!(input.is_read_only());
    assert_eq!(input.value().as_deref(), Some("draft"));
    assert_focus_survives_the_filter(cx, &entity, &[ROW + 150, target]);
    Ok(())
}

// Slider semantics and the adjust actions: Increment, Decrement and SetValue.

const STEPPED: u64 = 500_000;
const CONTINUOUS: u64 = 500_001;
const DISABLED: u64 = 500_002;

/// A 200 × 20 slider over `min..=max` in steps of `step` at `value`, subscribed to
/// value changes and slides.
fn slider(node: u64, min: f64, max: f64, step: f64, value: f64) -> Op {
    let mut props = tansy_core::SliderProps {
        min,
        max,
        step,
        default_value: Some(value),
        value_change: true,
        slide: true,
        ..tansy_core::SliderProps::default()
    };
    *props.props.style = sized(200.0, 20.0);
    // Space and Enter never press a slider, so neither does Click.
    props.props.press = true;
    Op::Create {
        id: id(node),
        kind: Kind::Slider(Box::new(props)),
    }
}

fn sliders() -> Vec<Op> {
    let mut disabled = slider(DISABLED, 0.0, 10.0, 1.0, 4.0);
    if let Op::Create {
        kind: Kind::Slider(props),
        ..
    } = &mut disabled
    {
        props.disabled = true;
    }
    vec![
        slider(STEPPED, 0.0, 100.0, 10.0, 30.0),
        append(0, STEPPED),
        slider(CONTINUOUS, -50.0, 50.0, 0.0, 0.0),
        append(0, CONTINUOUS),
        disabled,
        append(0, DISABLED),
    ]
}

fn slider_value(
    cx: &mut gpui::VisualTestContext,
    entity: &gpui::Entity<Surface>,
    node: u64,
) -> f64 {
    cx.update(|_, cx| {
        entity
            .read(cx)
            .tree
            .slider_state(id(node))
            .map_or(f64::NAN, tansy_core::SliderState::value)
    })
}

/// The value changes posted since the last call as (node, value, revision), failing on
/// any other event or a `sync` one.
fn value_changes(events: &Events) -> Vec<(u64, f64, u64)> {
    taken(events)
        .into_iter()
        .map(|(node, kind)| match kind {
            EventKind::ValueChange(change) if !change.sync() => {
                (node.get(), change.value(), change.revision())
            }
            other => unreachable!("only native value changes are posted, got {other:?}"),
        })
        .collect()
}

#[test]
fn sliders_publish_their_role_range_step_jump_orientation_and_live_value() -> TestResult {
    let mut app = TestAppContext::single();
    let (entity, cx, _) = mounted(&mut app, sliders())?;
    let published = |cx: &mut gpui::VisualTestContext, node: u64| {
        cx.update(|_, cx| {
            let surface = entity.read(cx);
            surface
                .renderer
                .accessibility_node(&surface.tree, id(node), Bounds::default(), 1.0)
                .unwrap_or_else(|| unreachable!("slider {node} is published"))
        })
    };
    let adjusts = |node: &gpui::accesskit::Node| {
        [Action::Increment, Action::Decrement, Action::SetValue]
            .map(|action| node.supports_action(action))
    };
    let stepped = published(cx, STEPPED);
    assert_eq!(stepped.role(), Role::Slider);
    assert_eq!(stepped.numeric_value(), Some(30.0));
    assert_eq!(stepped.min_numeric_value(), Some(0.0));
    assert_eq!(stepped.max_numeric_value(), Some(100.0));
    assert_eq!(stepped.numeric_value_step(), Some(10.0));
    assert_eq!(stepped.numeric_value_jump(), Some(10.0));
    assert_eq!(
        stepped.orientation(),
        Some(gpui::accesskit::Orientation::Horizontal)
    );
    assert!(!stepped.is_disabled());
    assert_eq!(adjusts(&stepped), [true; 3]);
    assert!(stepped.supports_action(Action::Focus));
    assert!(
        !stepped.supports_action(Action::Click),
        "a slider is not pressed"
    );
    // Continuous: no step grid; the jump is a tenth of the range.
    let continuous = published(cx, CONTINUOUS);
    assert_eq!(continuous.role(), Role::Slider);
    assert_eq!(continuous.numeric_value(), Some(0.0));
    assert_eq!(continuous.min_numeric_value(), Some(-50.0));
    assert_eq!(continuous.numeric_value_step(), None);
    assert_eq!(continuous.numeric_value_jump(), Some(10.0));
    // Disabled from the native prop: still focusable here, but not adjustable.
    let disabled = published(cx, DISABLED);
    assert!(disabled.is_disabled());
    assert_eq!(adjusts(&disabled), [false; 3]);
    assert!(disabled.supports_action(Action::Focus));
    // The value the consumer reads is the live value.
    let consumer = consumer(cx, &entity);
    assert_eq!(ak(&consumer, STEPPED).numeric_value(), Some(30.0));
    assert_eq!(ak(&consumer, STEPPED).role(), Role::Slider);
    Ok(())
}

#[test]
fn set_value_requires_numeric_data_and_other_requests_ignore_theirs() {
    use gpui::accesskit::ActionData;
    let request = AccessibilityAction::request;
    assert_eq!(
        request(Action::SetValue, Some(&ActionData::NumericValue(5.0))),
        Some(AccessibilityAction::SetValue(5.0))
    );
    assert_eq!(request(Action::SetValue, None), None);
    assert_eq!(
        request(Action::SetValue, Some(&ActionData::Value("5".into()))),
        None
    );
    assert_eq!(
        request(Action::Increment, None),
        Some(AccessibilityAction::Increment)
    );
    assert_eq!(
        request(Action::Decrement, Some(&ActionData::NumericValue(1.0))),
        Some(AccessibilityAction::Decrement)
    );
    assert_eq!(request(Action::Click, None), Some(Click));
    assert_eq!(request(Action::Focus, None), Some(Focus));
    assert_eq!(request(Action::Blur, None), Some(Blur));
    assert_eq!(request(Action::ScrollIntoView, None), Some(ScrollIntoView));
    // Outline rows take Expand and Collapse (O-A1); unhandled actions stay `None`.
    assert_eq!(
        request(Action::Expand, None),
        Some(AccessibilityAction::Expand)
    );
    assert_eq!(request(Action::ShowTooltip, None), None);
}

#[test]
fn increment_decrement_and_set_value_adjust_and_post_only_value_changes() -> TestResult {
    let mut app = TestAppContext::single();
    let (entity, cx, events) = mounted(&mut app, sliders())?;
    act(cx, &entity, STEPPED, AccessibilityAction::Increment);
    act(cx, &entity, STEPPED, AccessibilityAction::Decrement);
    act(cx, &entity, STEPPED, AccessibilityAction::Decrement);
    // Snapped to the step grid, then clamped into the range.
    act(cx, &entity, STEPPED, AccessibilityAction::SetValue(47.0));
    act(cx, &entity, STEPPED, AccessibilityAction::SetValue(1e300));
    act(cx, &entity, STEPPED, AccessibilityAction::SetValue(-1e300));
    assert_eq!(
        value_changes(&events),
        [
            (STEPPED, 40.0, 1),
            (STEPPED, 30.0, 2),
            (STEPPED, 20.0, 3),
            (STEPPED, 50.0, 4),
            (STEPPED, 100.0, 5),
            (STEPPED, 0.0, 6)
        ]
    );
    // At a bound, an unchanged value, or a number that is not finite: nothing.
    for action in [
        AccessibilityAction::Decrement,
        AccessibilityAction::SetValue(0.0),
        AccessibilityAction::SetValue(4.0),
        AccessibilityAction::SetValue(f64::NAN),
        AccessibilityAction::SetValue(f64::INFINITY),
    ] {
        let acted = cx.update(|_, cx| {
            entity.update(cx, |surface, _| {
                let Surface { tree, renderer, .. } = surface;
                renderer.accessibility_action(tree, id(STEPPED), action)
            })
        });
        assert!(!acted, "{action:?}");
    }
    assert!(taken(&events).is_empty());
    assert!(slider_value(cx, &entity, STEPPED).abs() < f64::EPSILON);
    // A continuous slider steps by a hundredth of its range.
    act(cx, &entity, CONTINUOUS, AccessibilityAction::Increment);
    act(
        cx,
        &entity,
        CONTINUOUS,
        AccessibilityAction::SetValue(-12.25),
    );
    assert_eq!(
        value_changes(&events),
        [(CONTINUOUS, 1.0, 1), (CONTINUOUS, -12.25, 2)]
    );
    // Adjusting does not move Tansy focus.
    assert_eq!(focus_target(cx, &entity), None);
    Ok(())
}

#[test]
fn adjust_actions_are_inert_on_disabled_stale_hidden_and_other_targets() -> TestResult {
    let mut app = TestAppContext::single();
    let mut ops = sliders();
    let hidden_from_assistive = Accessibility {
        hidden: true,
        ..Accessibility::default()
    };
    ops.extend([
        view(600_000, focusable_pressable()),
        append(0, 600_000),
        slider(600_001, 0.0, 10.0, 1.0, 5.0),
        append(0, 600_001),
        slider(600_002, 0.0, 10.0, 1.0, 5.0),
        append(0, 600_002),
        slider(600_003, 0.0, 10.0, 1.0, 5.0),
        append(0, 600_003),
        view(600_004, declaring(hidden_from_assistive)),
        append(0, 600_004),
        slider(600_005, 0.0, 10.0, 1.0, 5.0),
        append(600_004, 600_005),
    ]);
    let (entity, cx, events) = mounted(&mut app, ops)?;
    // Destroyed, display-hidden, detached; 600_005 is under an accessibility-hidden view.
    commit(
        cx,
        &entity,
        vec![
            Op::Remove {
                parent: id(0),
                child: id(600_001),
            },
            Op::Destroy { id: id(600_001) },
            patch(
                600_002,
                PropsPatch {
                    hidden: Patch::Set(true),
                    ..PropsPatch::default()
                },
            ),
            Op::Remove {
                parent: id(0),
                child: id(600_003),
            },
        ],
    )?;
    for node in [DISABLED, 600_000, 600_001, 600_002, 600_003, 600_005] {
        for action in [
            AccessibilityAction::Increment,
            AccessibilityAction::Decrement,
            AccessibilityAction::SetValue(7.0),
        ] {
            let acted = cx.update(|_, cx| {
                entity.update(cx, |surface, _| {
                    let Surface { tree, renderer, .. } = surface;
                    renderer.accessibility_action(tree, id(node), action)
                })
            });
            assert!(!acted, "{node}: {action:?} acted");
            act(cx, &entity, node, action);
            assert!(taken(&events).is_empty(), "{node}: {action:?} posted");
        }
    }
    assert!((slider_value(cx, &entity, DISABLED) - 4.0).abs() < f64::EPSILON);
    for node in [600_002, 600_003, 600_005] {
        assert!(
            (slider_value(cx, &entity, node) - 5.0).abs() < f64::EPSILON,
            "{node}"
        );
    }
    Ok(())
}

#[test]
fn searchbox_publishes_search_input_with_normal_editing_semantics() -> TestResult {
    let mut app = TestAppContext::single();
    for declared in [None, Some(tansy_core::AccessibilityRole::SearchBox)] {
        let mut input = TextInputProps {
            default_value: "query".into(),
            ..TextInputProps::default()
        };
        input.props.accessibility = declared.map(|role| {
            Box::new(Accessibility {
                role: Some(role),
                ..Accessibility::default()
            })
        });
        let (entity, cx, _) = mounted(
            &mut app,
            vec![
                Op::Create {
                    id: id(73_000),
                    kind: Kind::TextInput(Box::new(input)),
                },
                append(0, 73_000),
            ],
        )?;
        let tree = consumer(cx, &entity);
        let field = ak(&tree, 73_000);
        assert_eq!(
            field.role(),
            if declared.is_some() {
                Role::SearchInput
            } else {
                Role::TextInput
            }
        );
        assert_eq!(field.value().as_deref(), Some("query"));
        let mut expected = field.data().clone();
        expected.clear_actions();
        expected.add_action(Action::Click);
        expected.add_action(Action::Focus);
        assert_eq!(field.data(), &expected);
        assert!(!field.is_read_only());
    }
    Ok(())
}

#[test]
fn search_cancel_is_skipped_by_tab_and_preserves_field_focus_on_pointer_press() -> TestResult {
    let mut app = TestAppContext::single();
    let (entity, cx, events) = mounted(
        &mut app,
        vec![
            input_node(73_000, false, true),
            append(0, 73_000),
            view(
                73_001,
                Props {
                    press: true,
                    style: sized(20.0, 20.0).into(),
                    ..Props::default()
                },
            ),
            append(0, 73_001),
        ],
    )?;
    key(cx, "tab");
    assert_eq!(focus_target(cx, &entity), Some(id(73_000)));
    taken(&events);
    // The root stacks its children: input is 30 points tall, then cancel.
    cx.simulate_click(point(px(10.0), px(40.0)), gpui::Modifiers::default());
    assert_eq!(focus_target(cx, &entity), Some(id(73_000)));
    assert_eq!(taken(&events), vec![(id(73_001), EventKind::Press)]);
    assert_eq!(
        consumer(cx, &entity)
            .state()
            .focus()
            .map(|node| node.locate().0.0),
        Some(73_000)
    );
    assert!(cx.update(|_, cx| entity.read(cx).renderer.focus_state().1));
    cx.simulate_input("x");
    assert_eq!(
        ak(&consumer(cx, &entity), 73_000).value().as_deref(),
        Some("x")
    );
    key(cx, "tab");
    assert_eq!(focus_target(cx, &entity), Some(id(73_000)));
    Ok(())
}

#[test]
fn redraw_ax_focus_and_blur_draw_without_input() -> TestResult {
    let mut app = TestAppContext::single();
    let (entity, cx, _) = mounted(
        &mut app,
        vec![
            fixtures::view(65536, focusable_pressable()),
            fixtures::append(0, 65536),
        ],
    )?;
    for action in [AccessibilityAction::Focus, AccessibilityAction::Blur] {
        let before = cx.update(|_, cx| entity.read(cx).renderer.frames());
        act(cx, &entity, 65536, action);
        assert_eq!(
            cx.update(|_, cx| entity.read(cx).renderer.frames()),
            before + 1
        );
    }
    Ok(())
}
