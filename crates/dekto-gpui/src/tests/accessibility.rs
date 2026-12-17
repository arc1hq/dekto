//! Assistive-technology actions through the production listener path: the renderer
//! re-validates the target inside the surface lease and the surface delivers the
//! queued events after it. Headless GPUI never activates its adapter, so these tests
//! call the listener body that paint registers while the adapter is active.
use super::{fixtures::*, *};
use crate::retained::a11y::AccessibilityAction::{self, Blur, Click, Focus, ScrollIntoView};
use dekto_core::{
    Accessibility, Focusable, ItemExtent, ListAxis, ListConfig, Overscan, Patch, PropsPatch,
    Scroll, TextInputProps,
};
use gpui::accesskit::{Action, Role};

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
        focusable: true.into(),
        style: (sized(100.0, 40.0)).into(),
        ..Props::default()
    }
}

fn input_node(node: u64, press: bool, focusable: bool) -> Op {
    let mut props = TextInputProps::default();
    props.props.press = press;
    props.props.focusable = focusable.into();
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
                    row_metadata: dekto_core::ListMetadata::default(),
                    reorder: false,
                    selection: None,
                    windowed: false,
                    axis: ListAxis::Vertical,
                    extent: dekto_core::ListExtent::Fixed(ItemExtent::new(extent)?),
                    overscan: Some(Overscan::new(0.0)?),
                    stick_to_end: false,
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
    click_focuses_its_target(Focusable::Yes)
}

/// HUE-1: a pointer press leaves the focus alone here, and an assistive one does not.
#[test]
fn click_focuses_a_keyboard_only_target_before_its_press() -> TestResult {
    click_focuses_its_target(Focusable::Keyboard)
}

fn click_focuses_its_target(focusable: Focusable) -> TestResult {
    let pressable = || Props {
        focusable,
        ..focusable_pressable()
    };
    let mut app = TestAppContext::single();
    let (entity, cx, events) = mounted(
        &mut app,
        vec![
            view(100_000, pressable()),
            append(0, 100_000),
            view(100_001, pressable()),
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
    click_returns_focus_to_its_trigger(Focusable::Yes)
}

/// Picker's trigger is keyboard-only (HUE-1), and `VoiceOver`'s press on it must still
/// return there.
#[test]
fn click_opening_a_menu_returns_focus_to_a_keyboard_only_trigger() -> TestResult {
    click_returns_focus_to_its_trigger(Focusable::Keyboard)
}

fn click_returns_focus_to_its_trigger(focusable: Focusable) -> TestResult {
    use dekto_core::{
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
            view(
                B,
                Props {
                    focusable,
                    ..focusable_pressable()
                },
            ),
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
    use dekto_core::{Layer, ModalLayer};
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
fn blur_clears_dekto_focus_and_keeps_gpui_focus_on_the_host() -> TestResult {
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
            entity.update(cx, |surface, cx| {
                surface.lease(cx, |renderer, core, _| {
                    let tree = &mut core.tree;
                    !renderer.accessibility_action(tree, id(node), action)
                })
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
        label: dekto_core::AccessibilityText::new("Group".into())?,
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
                focusable: true.into(),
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
                    overflow: Some(dekto_core::Overflow::Hidden),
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
                .accessibility_node(surface.tree(cx), id(node), Bounds::default(), 1.0)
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
/// unfocused while the window is not key, and GPUI can leave it unfocused
/// (`docs/gpui/workarounds.md` §13).
fn consumer_with_host_focus(
    cx: &mut gpui::VisualTestContext,
    entity: &gpui::Entity<Surface>,
    host_focused: bool,
) -> accesskit_consumer::Tree {
    let update = cx.update(|window, cx| {
        let surface = entity.read(cx);
        surface.renderer.accessibility_update(
            surface.tree(cx),
            Bounds::default(),
            window.scale_factor(),
        )
    });
    accesskit_consumer::Tree::new(update, host_focused)
}

fn ak(consumer: &accesskit_consumer::Tree, node: u64) -> accesskit_consumer::Node<'_> {
    consumer
        .state()
        .node_by_tree_local_id(gpui::accesskit::NodeId(node), gpui::accesskit::TreeId::ROOT)
        .unwrap_or_else(|| unreachable!("node {node} is published"))
}

#[test]
fn searchbox_publishes_search_input_with_normal_editing_semantics() -> TestResult {
    let mut app = TestAppContext::single();
    for declared in [None, Some(dekto_core::AccessibilityRole::SearchBox)] {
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
        // An editable field: Click, Focus and the whole-text SetValue.
        let mut expected = field.data().clone();
        expected.clear_actions();
        expected.add_action(Action::Click);
        expected.add_action(Action::Focus);
        expected.add_action(Action::SetValue);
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
    assert!(cx.update(|_, cx| entity.read(cx).renderer.focus_state().visible));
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

/// The view a reorderable `List` says its moves with (`packages/dekto/src/list.ts`): out of
/// the flow, so it takes no size and no gap. What `AccessKit`'s macOS adapter asks before it
/// announces a value holds for it: the platform filter keeps the node, which is live.
#[test]
fn an_announcement_out_of_the_flow_is_published_and_moves_nothing() -> TestResult {
    const ROW: u64 = 73_100;
    const BEFORE: u64 = 73_101;
    const ANNOUNCEMENT: u64 = 73_102;
    const AFTER: u64 = 73_103;
    let says = |text: &str| -> Result<Accessibility, Box<dyn Error>> {
        Ok(Accessibility {
            live: Some(dekto_core::AccessibilityLive::Polite),
            value: dekto_core::AccessibilityText::new(text.into())?
                .map(dekto_core::AccessibilityValue::text),
            ..Accessibility::default()
        })
    };
    let sized_view = |node| {
        view(
            node,
            Props {
                style: sized(20.0, 20.0).into(),
                ..Props::default()
            },
        )
    };
    let mut app = TestAppContext::single();
    let mut window = support::TestWindow::new(
        &mut app,
        vec![
            view(
                ROW,
                Props {
                    style: Style {
                        direction: Some(dekto_core::Direction::Row),
                        gap: Some(number(12.0)),
                        ..Style::default()
                    }
                    .into(),
                    ..Props::default()
                },
            ),
            sized_view(BEFORE),
            view(
                ANNOUNCEMENT,
                Props {
                    accessibility: Some(Box::new(says("")?)),
                    style: Style {
                        position: Some(dekto_core::Position::Absolute),
                        ..Style::default()
                    }
                    .into(),
                    ..Props::default()
                },
            ),
            sized_view(AFTER),
            append(0, ROW),
            append(ROW, BEFORE),
            append(ROW, ANNOUNCEMENT),
            append(ROW, AFTER),
        ],
    )?;
    let after = support::bounds(32.0, 0.0, 20.0, 20.0);
    assert_eq!(window.bounds(AFTER)?, after);
    let announced = |window: &mut support::TestWindow| {
        let tree = accesskit_consumer::Tree::new(window.accessibility(), true);
        let region = support::node(&tree, ANNOUNCEMENT);
        assert_eq!(region.live(), gpui::accesskit::Live::Polite);
        assert_eq!(
            accesskit_consumer::common_filter(&region),
            accesskit_consumer::FilterResult::Include
        );
        region.value()
    };
    assert_eq!(announced(&mut window), None);
    window.commit(vec![patch(
        ANNOUNCEMENT,
        PropsPatch {
            accessibility: Some(Box::new(Patch::Set(says("Moved to position 2 of 3")?))),
            ..PropsPatch::default()
        },
    )])?;
    assert_eq!(
        announced(&mut window).as_deref(),
        Some("Moved to position 2 of 3")
    );
    assert_eq!(window.bounds(AFTER)?, after);
    Ok(())
}

mod lists;

mod sliders;
