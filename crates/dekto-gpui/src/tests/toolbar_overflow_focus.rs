//! Toolbar overflow focus and the » menu's close rule (tb-3). When the native pass
//! conceals the focused item, or the item holding the focus target, focus moves to the
//! bar's » with the same focus-visible state, one blur/focus pair, before popovers are
//! revalidated; when the » conceals while focused, focus moves to the bar's last
//! focusable item. Held presses on a node that conceals fire nothing. Left and Right
//! reach the » as the group's last cell and pass over concealed items. Every popover
//! anchored to a bar's » gets one `request_close` per change of that bar's hidden set,
//! including the » concealing. Bars are built with [`super::toolbar_overflow`]'s harness
//! in GPUI's scale-1 test window: five 50-point items and a 38-point button hide the
//! last item below 282 points and the last two below 270.
use super::toolbar_overflow::{
    CHILD, Child, Window, anchored, bar, bar_of, bar_style, child_props, crowded, declaring,
    grouped, rigid,
};
use super::{fixtures::*, *};
use dekto_core::{
    Color, FocusGroupActivation, Overlay, Patch, PropsPatch, Toolbar, ToolbarPriority, ViewPatch,
};
use gpui::{Keystroke, TestAppContext};

/// The background a focus style paints while focus is visible.
const RING: Color = Color {
    r: 200,
    g: 0,
    b: 0,
    a: 255,
};

/// `props` with a focus style that paints `RING` and adds `overlay` to the style.
fn ringed(mut props: Props, mut overlay: Style) -> Props {
    overlay.background = Some(RING.into());
    props.focus_style = Overlay::new(overlay);
    props
}

/// `crowded`'s bar with a focus style on every item and the button; the button's focus
/// style also adds `button` to its style.
fn ringed_five(button: Style) -> Vec<Op> {
    let mut children: Vec<Props> = (0..5)
        .map(|_| ringed(child_props(Child::Item(50.0)), Style::default()))
        .collect();
    children.push(ringed(child_props(Child::Button(38.0)), button));
    grouped(bar_of(bar_style(), children), FocusGroupActivation::Manual)
}

/// Whether `node` paints its focus style, which shows only while focus is visible.
fn ring_on(window: &mut Window, node: u64) -> bool {
    window.fill(node).is_some()
}

fn pair(blurred: u64, focused: u64) -> Vec<String> {
    vec![format!("blur:{blurred}"), format!("focus:{focused}")]
}

#[test]
fn a_concealed_focused_item_hands_visible_focus_to_the_button_and_back_to_the_last_item()
-> TestResult {
    let mut app = TestAppContext::single();
    let mut window = Window::new(&mut app, 300.0, ringed_five(Style::default()))?;
    window.click((25.0, 15.0));
    window.key("end");
    assert_eq!(window.focus_target(), Some(id(CHILD + 4)));
    assert!(ring_on(&mut window, CHILD + 4));
    window.focus_and_closes();
    window.resize(281.0);
    assert_eq!(window.hidden(), [4]);
    assert_eq!(window.focus_and_closes(), pair(CHILD + 4, CHILD + 5));
    assert_eq!(window.focus_target(), Some(id(CHILD + 5)));
    assert!(ring_on(&mut window, CHILD + 5));
    // Narrower, the button stays shown and keeps focus.
    window.resize(269.0);
    assert_eq!(window.hidden(), [3, 4]);
    assert_eq!(window.focus_and_closes(), Vec::<String>::new());
    // Everything fits: the button conceals and the last item takes focus.
    window.resize(282.0);
    assert_eq!(window.hidden(), [5]);
    assert_eq!(window.focus_and_closes(), pair(CHILD + 5, CHILD + 4));
    assert_eq!(window.focus_target(), Some(id(CHILD + 4)));
    assert!(ring_on(&mut window, CHILD + 4));
    Ok(())
}

#[test]
fn a_pointer_focused_item_hands_focus_on_without_showing_it() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = Window::new(&mut app, 300.0, ringed_five(Style::default()))?;
    window.click((257.0, 15.0));
    assert_eq!(window.focus_target(), Some(id(CHILD + 4)));
    window.focus_and_closes();
    window.resize(281.0);
    assert_eq!(window.focus_and_closes(), pair(CHILD + 4, CHILD + 5));
    assert!(!ring_on(&mut window, CHILD + 5));
    window.resize(282.0);
    assert_eq!(window.focus_and_closes(), pair(CHILD + 5, CHILD + 4));
    assert!(!ring_on(&mut window, CHILD + 4));
    Ok(())
}

/// HUE-1: the items and the button of Dekto's own toolbar take no focus from a click. One
/// the keyboard focused hands its focus on all the same.
#[test]
fn keyboard_only_items_and_button_take_no_click_focus_and_still_hand_focus_on() -> TestResult {
    let keyboard = |child| Props {
        focusable: dekto_core::Focusable::Keyboard,
        ..child_props(child)
    };
    let mut children: Vec<Props> = (0..5).map(|_| keyboard(Child::Item(50.0))).collect();
    children.push(keyboard(Child::Button(38.0)));
    let ops = grouped(bar_of(bar_style(), children), FocusGroupActivation::Manual);
    let mut app = TestAppContext::single();
    let mut window = Window::new(&mut app, 300.0, ops)?;
    window.click((257.0, 15.0));
    assert_eq!(window.focus_target(), None);
    window.key("tab");
    window.key("end");
    assert_eq!(window.focus_target(), Some(id(CHILD + 4)));
    window.focus_and_closes();
    window.resize(281.0);
    assert_eq!(window.focus_and_closes(), pair(CHILD + 4, CHILD + 5));
    window.resize(282.0);
    assert_eq!(window.focus_and_closes(), pair(CHILD + 5, CHILD + 4));
    Ok(())
}

/// The focusable 20-point square inside the last item.
const INNER: u64 = 70_100;

#[test]
fn focus_inside_a_concealed_item_moves_to_the_button_and_returns_to_the_last_focusable_item()
-> TestResult {
    let mut app = TestAppContext::single();
    let mut children: Vec<Props> = (0..4).map(|_| child_props(Child::Item(50.0))).collect();
    // The last item takes no focus itself; the square inside it does.
    children.push(Props {
        focusable: false.into(),
        press: false,
        ..child_props(Child::Item(50.0))
    });
    children.push(child_props(Child::Button(38.0)));
    let mut ops = grouped(bar_of(bar_style(), children), FocusGroupActivation::Manual);
    ops.extend([
        view(
            INNER,
            Props {
                focusable: true.into(),
                style: sized(20.0, 20.0).into(),
                ..Props::default()
            },
        ),
        append(CHILD + 4, INNER),
    ]);
    let mut window = Window::new(&mut app, 300.0, ops)?;
    window.click((240.0, 10.0));
    assert_eq!(window.focus_target(), Some(id(INNER)));
    window.focus_and_closes();
    window.resize(281.0);
    assert_eq!(window.hidden(), [4]);
    assert_eq!(window.focus_and_closes(), pair(INNER, CHILD + 5));
    // The last item cannot take focus, so the one before it does.
    window.resize(282.0);
    assert_eq!(window.focus_and_closes(), pair(CHILD + 5, CHILD + 3));
    Ok(())
}

#[test]
fn a_handoff_from_the_layout_pass_only_queues_and_asks_a_frame_for_a_resizing_focus_style()
-> TestResult {
    let mut app = TestAppContext::single();
    // Focused, the button is 44 points wide: 4 × 58 + 44 = 276 still fits 281.
    let mut window = Window::new(&mut app, 300.0, ringed_five(sized(44.0, 30.0)))?;
    window.click((25.0, 15.0));
    window.key("end");
    window.focus_and_closes();
    let computes = window.counters().toolbar_computes;
    let frames = window.frames();
    window.resize(281.0);
    // One frame and one extra compute: the handoff re-entered no layout, and its
    // events were queued for JS without waiting.
    assert_eq!(window.frames() - frames, 1);
    assert_eq!(window.counters().toolbar_computes - computes, 1);
    assert_eq!(window.focus_and_closes(), pair(CHILD + 4, CHILD + 5));
    // The focus style's colour paints at once; its width waits for the next layout.
    assert!(ring_on(&mut window, CHILD + 5));
    assert_eq!(window.bounds(CHILD + 5)?.size.width, px(38.0));
    assert_eq!(window.step(16), 1);
    assert_eq!(window.bounds(CHILD + 5)?.size.width, px(44.0));
    assert_eq!(window.hidden(), [4]);
    assert_eq!(window.step(16), 0);
    Ok(())
}

/// A key down of `name` alone, held until [`key_up`].
fn key_down(window: &mut Window, name: &str) {
    window.cx.simulate_event(gpui::KeyDownEvent {
        keystroke: Keystroke {
            modifiers: gpui::Modifiers::default(),
            key: name.to_owned(),
            key_char: None,
        },
        is_held: false,
        prefer_character_input: false,
    });
}

fn key_up(window: &mut Window, name: &str) {
    window.cx.simulate_event(gpui::KeyUpEvent {
        keystroke: Keystroke {
            modifiers: gpui::Modifiers::default(),
            key: name.to_owned(),
            key_char: None,
        },
    });
}

/// Presses, overflow activations and key-ups since the last take, as `kind:node`.
fn completions(window: &Window) -> Vec<String> {
    window
        .take_events()
        .into_iter()
        .filter_map(|event| {
            let kind = match event.kind {
                EventKind::Press => "press",
                EventKind::ToolbarOverflow(_) => "overflow",
                EventKind::KeyUp { .. } => "key_up",
                _ => return None,
            };
            Some(format!("{kind}:{}", event.node.get()))
        })
        .collect()
}

#[test]
fn a_held_space_on_an_item_that_conceals_fires_nothing_at_release() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = Window::new(&mut app, 300.0, crowded())?;
    window.click((25.0, 15.0));
    window.key("end");
    assert_eq!(window.focus_target(), Some(id(CHILD + 4)));
    key_down(&mut window, "space");
    window.take_events();
    window.resize(281.0);
    assert_eq!(window.focus_target(), Some(id(CHILD + 5)));
    key_up(&mut window, "space");
    assert_eq!(completions(&window), Vec::<String>::new());
    Ok(())
}

#[test]
fn a_held_pointer_press_on_an_item_that_conceals_is_dropped_at_release() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = Window::new(&mut app, 300.0, crowded())?;
    window.press((257.0, 15.0));
    assert!(window.pressed().contains(&id(CHILD + 4)));
    window.take_events();
    window.resize(281.0);
    assert_eq!(window.hidden(), [4]);
    // The button now lies under the pointer (232 to 270); neither it nor the
    // concealed item completes the press.
    window.release((257.0, 15.0));
    assert_eq!(completions(&window), Vec::<String>::new());
    Ok(())
}

#[test]
fn left_and_right_reach_the_button_as_the_last_cell_and_pass_over_concealed_items() -> TestResult {
    let mut app = TestAppContext::single();
    // The high item outlives the standard ones, so the middle one leaves first: 220
    // points hide item 2 (4 × 58 − 8 = 224 without the button, 212 with it).
    let ops = grouped(
        bar(&[
            Child::Item(50.0),
            Child::Item(50.0),
            Child::Item(50.0),
            Child::High(50.0),
            Child::Button(38.0),
        ]),
        FocusGroupActivation::Manual,
    );
    let mut window = Window::new(&mut app, 300.0, ops)?;
    window.resize(220.0);
    assert_eq!(window.hidden(), [2]);
    window.click((25.0, 15.0));
    let mut visited = Vec::new();
    for key in [
        "right", "right", "right", "right", "left", "left", "home", "end",
    ] {
        window.key(key);
        visited.push(window.focus_target().map(NodeId::get));
    }
    let cell = |index: u64| Some(CHILD + index);
    assert_eq!(
        visited,
        [
            cell(1),
            cell(3),
            cell(4),
            cell(4),
            cell(3),
            cell(1),
            cell(0),
            cell(4)
        ]
    );
    Ok(())
}

/// A popover anchored to the bar's » (`CHILD + 5`).
const MENU: u64 = 70_000;

/// A popover anchored to the first item, which stays shown.
const OTHER: u64 = 70_001;

/// Close requests since the last take, by popover.
fn closes(window: &mut Window) -> Vec<u64> {
    window
        .take_events()
        .into_iter()
        .filter(|event| event.kind == EventKind::RequestClose)
        .map(|event| event.node.get())
        .collect()
}

#[test]
fn a_menu_on_the_button_closes_once_per_change_of_the_hidden_set() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = Window::new(&mut app, 300.0, crowded())?;
    window.resize(281.0);
    assert_eq!(window.hidden(), [4]);
    let mut popovers = anchored(MENU, CHILD + 5);
    popovers.extend(anchored(OTHER, CHILD));
    window.commit(popovers)?;
    assert!(window.painted(MENU).is_some());
    closes(&mut window);
    // Same hidden set: nothing.
    window.resize(280.0);
    assert_eq!(closes(&mut window), Vec::<u64>::new());
    for width in [269.0, 211.0] {
        window.resize(width);
        assert_eq!(closes(&mut window), [MENU], "at {width} points");
        window.resize(width - 1.0);
        assert_eq!(
            closes(&mut window),
            Vec::<u64>::new(),
            "at {width} − 1 points"
        );
    }
    assert_eq!(window.hidden(), [2, 3, 4]);
    assert!(window.painted(MENU).is_some());
    // From three hidden to none: the set changes and the button conceals, which is
    // still one close.
    window.resize(282.0);
    assert_eq!(window.hidden(), [5]);
    assert_eq!(closes(&mut window), [MENU]);
    assert_eq!(window.painted(MENU), None);
    // Shown again before JS closed it, the menu re-arms with a stale set: one close.
    window.resize(281.0);
    assert_eq!(closes(&mut window), [MENU]);
    assert!(window.painted(OTHER).is_some());
    Ok(())
}

#[test]
fn a_menu_on_the_button_closes_when_a_commit_changes_which_items_hide() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = Window::new(&mut app, 300.0, crowded())?;
    window.resize(281.0);
    assert_eq!(window.hidden(), [4]);
    window.commit(anchored(MENU, CHILD + 5))?;
    closes(&mut window);
    // A commit elsewhere decides the same set: nothing.
    window.commit(vec![
        view(70_200, styled(sized(10.0, 10.0))),
        append(0, 70_200),
    ])?;
    assert_eq!(closes(&mut window), Vec::<u64>::new());
    // The first item becomes low priority: still one hidden, but now it.
    window.commit(vec![Op::Patch {
        id: id(CHILD),
        props: PropsPatch {
            view: ViewPatch {
                toolbar: Patch::Set(Toolbar::Item {
                    priority: ToolbarPriority::Low,
                }),
                ..ViewPatch::default()
            }
            .into(),
            ..PropsPatch::default()
        },
    }])?;
    assert_eq!(window.hidden(), [0]);
    assert_eq!(closes(&mut window), [MENU]);
    Ok(())
}

#[test]
fn a_menu_on_another_bars_button_is_untouched() -> TestResult {
    let mut app = TestAppContext::single();
    // A second, 200-point bar under the first: its item, its button and a 150-point
    // view need 208 points, so it always hides the item and shows its button.
    let mut ops = crowded();
    let item = Some(Toolbar::Item {
        priority: ToolbarPriority::Standard,
    });
    ops.extend([
        view(
            80_000,
            declaring(
                Some(Toolbar::Bar),
                Style {
                    width: Some(points(200.0)),
                    ..bar_style()
                },
            ),
        ),
        view(80_001, declaring(item, rigid(50.0))),
        append(80_000, 80_001),
        view(80_002, declaring(None, rigid(150.0))),
        append(80_000, 80_002),
        view(80_003, declaring(Some(Toolbar::Overflow), rigid(38.0))),
        append(80_000, 80_003),
        append(0, 80_000),
    ]);
    let mut window = Window::new(&mut app, 300.0, ops)?;
    // Node IDs only grow, so this menu comes after the second bar's nodes.
    let menu = 90_000;
    window.commit(anchored(menu, 80_003))?;
    assert!(window.painted(menu).is_some());
    closes(&mut window);
    for width in [281.0, 269.0, 300.0] {
        window.resize(width);
        assert_eq!(closes(&mut window), Vec::<u64>::new(), "at {width} points");
    }
    assert!(window.painted(menu).is_some());
    Ok(())
}

#[test]
fn a_frame_that_conceals_and_restores_the_same_set_closes_no_menu() -> TestResult {
    let mut app = TestAppContext::single();
    // A title of at least a quarter of the bar, four items and the button. At 300
    // points the last item hides and M is learned with a 75-point title. At 308 the
    // stale M (83) says everything fits (307); the verify pass finds the row
    // overflowing (77 + 232 = 309), learns M again and hides the item again: the set
    // changed twice in one frame and ends where it began.
    let title = Props {
        style: Style {
            min_width: Some(Length::Percent(NonNegative::new(25.0)?)),
            height: Some(points(30.0)),
            ..Style::default()
        }
        .into(),
        ..Props::default()
    };
    let item = || child_props(Child::Item(50.0));
    let ops = bar_of(
        bar_style(),
        vec![
            title,
            item(),
            item(),
            item(),
            item(),
            child_props(Child::Button(38.0)),
        ],
    );
    let mut window = Window::new(&mut app, 300.0, ops)?;
    assert_eq!(window.hidden(), [4]);
    window.commit(anchored(MENU, CHILD + 5))?;
    closes(&mut window);
    let computes = window.counters().toolbar_computes;
    window.resize(308.0);
    assert_eq!(window.counters().toolbar_computes - computes, 2);
    assert_eq!(window.hidden(), [4]);
    assert_eq!(closes(&mut window), Vec::<u64>::new());
    assert!(window.painted(MENU).is_some());
    Ok(())
}

#[test]
fn a_button_that_cannot_take_focus_leaves_the_concealed_focus_cleared() -> TestResult {
    let mut app = TestAppContext::single();
    let mut children: Vec<Props> = (0..5).map(|_| child_props(Child::Item(50.0))).collect();
    children.push(Props {
        focusable: false.into(),
        ..child_props(Child::Button(38.0))
    });
    let ops = grouped(bar_of(bar_style(), children), FocusGroupActivation::Manual);
    let mut window = Window::new(&mut app, 300.0, ops)?;
    window.click((257.0, 15.0));
    window.focus_and_closes();
    window.resize(281.0);
    assert_eq!(window.hidden(), [4]);
    assert_eq!(window.focus_and_closes(), [format!("blur:{}", CHILD + 4)]);
    assert_eq!(window.focus_target(), None);
    Ok(())
}

/// The focusable row of the menu `menu` mounts.
const ROW: u64 = 70_101;

/// A 50 × 20 menu popover (it takes focus and blocks) below the » of `crowded`, holding
/// one focusable, pressable row, at the root.
fn menu() -> Vec<Op> {
    let layer = Props {
        view: dekto_core::Layer::Popover(dekto_core::PopoverLayer {
            anchor: dekto_core::PopoverAnchor::Node(id(CHILD + 5)),
            side: dekto_core::PopoverSide::Bottom,
            align: dekto_core::PopoverAlign::Start,
            offset: NonNegative::ZERO,
            match_width: false,
            navigation: dekto_core::PopoverNavigation::Menu,
            initial_focus: dekto_core::PopoverInitialFocus::First,
        })
        .into(),
        focusable: true.into(),
        style: sized(50.0, 20.0).into(),
        ..Props::default()
    };
    vec![
        view(MENU, layer),
        view(
            ROW,
            Props {
                focusable: true.into(),
                press: true,
                style: sized(50.0, 20.0).into(),
                ..Props::default()
            },
        ),
        append(MENU, ROW),
        append(0, MENU),
    ]
}

#[test]
fn an_open_menu_on_a_button_that_conceals_closes_once_and_returns_focus_to_the_last_item()
-> TestResult {
    let mut app = TestAppContext::single();
    let mut window = Window::new(&mut app, 300.0, crowded())?;
    window.resize(281.0);
    assert_eq!(window.hidden(), [4]);
    // The keyboard reaches the button and opens its menu: the row takes focus and the
    // button is where closing the menu returns it.
    window.click((25.0, 15.0));
    window.key("end");
    assert_eq!(window.focus_target(), Some(id(CHILD + 5)));
    window.commit(menu())?;
    assert_eq!(window.focus_target(), Some(id(ROW)));
    window.focus_and_closes();
    // A new hidden set closes the menu once; focus stays in it until JS closes it.
    window.resize(269.0);
    assert_eq!(window.focus_and_closes(), ["close:70000"]);
    assert_eq!(window.focus_target(), Some(id(ROW)));
    // Everything fits: the button conceals under the open menu. Revalidation closes the
    // menu once, and focus returns past the concealed button to the last item.
    window.resize(282.0);
    assert_eq!(window.hidden(), [5]);
    assert_eq!(
        window.focus_and_closes(),
        [
            "close:70000".to_owned(),
            format!("blur:{ROW}"),
            format!("focus:{}", CHILD + 4)
        ]
    );
    assert_eq!(window.focus_target(), Some(id(CHILD + 4)));
    Ok(())
}
