//! `focus` ops carried out by the renderer (CTL-1): which targets take focus, what a
//! sequence of requests comes to, and what one focus change by program does to the focus
//! ring, scroll positions, accessibility and other windows. `layers` covers requests in
//! the commit that opens or closes a layer, and `hostile` random commits.
use super::support::TestWindow;
use super::toolbar_overflow::{CHILD, crowded};
use super::windows::{SECOND, spec};
use super::{fixtures::*, *};
use dekto_core::{
    Layer, NonNegative, Patch, PopoverAlign, PopoverAnchor, PopoverInitialFocus, PopoverLayer,
    PopoverNavigation, PopoverSide, PropsPatch, Scroll, StepperProps, TextInputProps,
};

mod hostile;
mod layers;

const A: u64 = 65_600;
const B: u64 = 65_601;
const C: u64 = 65_602;
/// A single-line text field.
const FIELD: u64 = 65_603;
/// The parent of [`X`], created before it.
const Y: u64 = 65_610;
const X: u64 = 65_611;

const NONE: [&str; 0] = [];

/// A focusable 80 x 30 text field.
fn field(node: u64) -> Op {
    Op::Create {
        id: id(node),
        kind: Kind::TextInput(Box::new(TextInputProps {
            props: Props {
                focusable: true.into(),
                ..styled(sized(80.0, 30.0))
            },
            ..TextInputProps::default()
        })),
    }
}

/// A focusable Stepper [`X`].
fn stepper(disabled: bool) -> Op {
    Op::Create {
        id: id(X),
        kind: Kind::Stepper(Box::new(StepperProps {
            props: Props {
                focusable: true.into(),
                ..styled(sized(80.0, 30.0))
            },
            disabled,
            ..StepperProps::default()
        })),
    }
}

/// Controls A, B and C and a text field, one below the other, nothing focused.
fn controls() -> Vec<Op> {
    let mut ops = Vec::new();
    for node in [A, B, C] {
        ops.extend([view(node, control()), append(0, node)]);
    }
    ops.extend([field(FIELD), append(0, FIELD)]);
    ops
}

/// [`controls`] with `focused` focused by a request, its events dropped.
fn focused_on(app: &mut TestAppContext, focused: u64) -> TestWindow {
    let mut window = TestWindow::new(app, controls()).unwrap();
    window.commit(vec![focus(focused, true)]).unwrap();
    assert_eq!(window.focus_target(), Some(id(focused)));
    window.take_events();
    window
}

/// A popover layer anchored to `anchor`.
fn popover(anchor: u64, navigation: PopoverNavigation) -> Props {
    Props {
        view: Layer::Popover(PopoverLayer {
            anchor: PopoverAnchor::Node(id(anchor)),
            side: PopoverSide::Bottom,
            align: PopoverAlign::Start,
            offset: NonNegative::ZERO,
            match_width: false,
            navigation,
            initial_focus: PopoverInitialFocus::First,
        })
        .into(),
        ..styled(sized(100.0, 80.0))
    }
}

fn open_modal(node: u64, open: bool) -> Op {
    patch(
        node,
        PropsPatch {
            view: Patch::Set(Layer::Modal(dekto_core::ModalLayer {
                open,
                ..dekto_core::ModalLayer::default()
            }))
            .into(),
            ..PropsPatch::default()
        },
    )
}

#[gpui::test]
fn a_request_gives_and_takes_focus_with_one_event_each(app: &mut TestAppContext) {
    let mut window = TestWindow::new(app, controls()).unwrap();
    window.commit(vec![focus(A, true)]).unwrap();
    assert_eq!(window.focus_target(), Some(id(A)));
    assert_eq!(window.focus_and_closes(), ["focus:65600"]);

    window.commit(vec![focus(B, true)]).unwrap();
    assert_eq!(window.focus_target(), Some(id(B)));
    assert_eq!(window.focus_and_closes(), ["blur:65600", "focus:65601"]);

    // Blurring an element without focus, and focusing the one that has it.
    window.commit(vec![focus(A, false)]).unwrap();
    window.commit(vec![focus(B, true)]).unwrap();
    assert_eq!(window.focus_target(), Some(id(B)));
    assert_eq!(window.focus_and_closes(), NONE);

    window.commit(vec![focus(B, false)]).unwrap();
    assert_eq!(window.focus_target(), None);
    assert_eq!(window.focus_and_closes(), ["blur:65601"]);
}

#[gpui::test]
fn a_target_that_cannot_take_focus_is_ignored_without_a_word(app: &mut TestAppContext) {
    let hidden = || Props {
        hidden: true,
        ..control()
    };
    let passive = || popover(A, PopoverNavigation::None);
    let cases: Vec<(&str, Vec<Op>)> = vec![
        ("hidden", vec![view(X, hidden()), append(0, X)]),
        (
            "under a hidden ancestor",
            vec![
                view(Y, hidden()),
                append(0, Y),
                view(X, control()),
                append(Y, X),
            ],
        ),
        (
            "not focusable",
            vec![view(X, pressable(sized(80.0, 30.0))), append(0, X)],
        ),
        ("a disabled Stepper", vec![stepper(true), append(0, X)]),
        (
            "inline Text",
            vec![
                text(Y, Props::default()),
                append(0, Y),
                text(X, control()),
                append(Y, X),
            ],
        ),
        ("detached", vec![view(X, control())]),
        (
            "a passive popover itself",
            vec![
                view(
                    X,
                    Props {
                        focusable: true.into(),
                        ..passive()
                    },
                ),
                append(0, X),
            ],
        ),
        (
            "inside a passive popover",
            vec![
                view(Y, passive()),
                append(0, Y),
                view(X, control()),
                append(Y, X),
            ],
        ),
        (
            "inside a closed modal",
            vec![
                view(Y, modal(false)),
                append(0, Y),
                view(X, control()),
                append(Y, X),
            ],
        ),
        (
            "inside a closed sheet",
            vec![
                view(Y, sheet(false)),
                append(0, Y),
                view(X, control()),
                append(Y, X),
            ],
        ),
    ];
    for (name, ops) in cases {
        let mut window = focused_on(app, A);
        window.commit(ops.clone()).unwrap();
        window.commit(vec![focus(X, true)]).unwrap();
        assert_eq!(window.focus_target(), Some(id(A)), "{name}");
        assert_eq!(window.focus_and_closes(), NONE, "{name}");

        // Created and asked for in one commit.
        let mut window = focused_on(app, A);
        let ops = ops.into_iter().chain([focus(X, true)]).collect();
        window.commit(ops).unwrap();
        assert_eq!(window.focus_target(), Some(id(A)), "{name}, at once");
        assert_eq!(window.focus_and_closes(), NONE, "{name}, at once");
    }
}

#[gpui::test]
fn the_focusable_forms_of_the_refused_targets_take_focus(app: &mut TestAppContext) {
    let cases: Vec<(&str, Vec<Op>)> = vec![
        ("a View", vec![view(X, control()), append(0, X)]),
        ("an enabled Stepper", vec![stepper(false), append(0, X)]),
        ("block Text", vec![text(X, control()), append(0, X)]),
        ("a text field", vec![field(X), append(0, X)]),
    ];
    for (name, ops) in cases {
        let mut window = focused_on(app, A);
        window.commit(ops).unwrap();
        window.commit(vec![focus(X, true)]).unwrap();
        assert_eq!(window.focus_target(), Some(id(X)), "{name}");
        assert_eq!(
            window.focus_and_closes(),
            ["blur:65600", "focus:65611"],
            "{name}"
        );
    }
}

#[gpui::test]
fn eligibility_is_judged_after_the_whole_batch(app: &mut TestAppContext) {
    let mut window = focused_on(app, A);
    window.commit(vec![hide(B, true)]).unwrap();
    // Asked for before the op that shows it.
    window.commit(vec![focus(B, true), hide(B, false)]).unwrap();
    assert_eq!(window.focus_target(), Some(id(B)));
    assert_eq!(window.focus_and_closes(), ["blur:65600", "focus:65601"]);

    let focusable = |focusable: bool| {
        patch(
            C,
            PropsPatch {
                focusable: Patch::Set(focusable.into()),
                ..PropsPatch::default()
            },
        )
    };
    window.commit(vec![focusable(false)]).unwrap();
    window
        .commit(vec![focus(C, true), focusable(true)])
        .unwrap();
    assert_eq!(window.focus_target(), Some(id(C)));
    window.take_events();

    // And the reverse: asked for before the op that hides it.
    window.commit(vec![focus(A, true), hide(A, true)]).unwrap();
    assert_eq!(window.focus_target(), Some(id(C)));
    // The same batch removes the focused element and focuses another: one pair.
    window.commit(vec![hide(C, true), focus(B, true)]).unwrap();
    assert_eq!(window.focus_target(), Some(id(B)));
    assert_eq!(window.focus_and_closes(), ["blur:65602", "focus:65601"]);
}

#[gpui::test]
fn a_target_the_batch_destroys_is_ignored_and_a_destroyed_focus_hands_on(app: &mut TestAppContext) {
    let destroy = |node| [remove(0, node), Op::Destroy { id: id(node) }];
    let mut window = focused_on(app, A);
    let ops = [focus(B, true)].into_iter().chain(destroy(B)).collect();
    window.commit(ops).unwrap();
    assert_eq!(window.focus_target(), Some(id(A)));
    assert_eq!(window.focus_and_closes(), NONE);

    // A destroyed element gets no blur; its successor gets its focus.
    let ops = destroy(A).into_iter().chain([focus(C, true)]).collect();
    window.commit(ops).unwrap();
    assert_eq!(window.focus_target(), Some(id(C)));
    assert_eq!(window.focus_and_closes(), ["focus:65602"]);
}

#[test]
fn a_toolbar_item_concealed_by_overflow_is_ignored() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = super::toolbar_overflow::Window::new(&mut app, 200.0, crowded())?;
    let hidden = *window.hidden().first().ok_or("an item overflows")?;
    window.commit(vec![focus(CHILD, true)])?;
    window.take_events();
    window.commit(vec![focus(CHILD + hidden, true)])?;
    assert_eq!(window.focus_target(), Some(id(CHILD)));
    assert_eq!(window.focus_and_closes(), NONE);
    Ok(())
}

/// Requests as (element, `focused`), then the focus they end with and the events they post.
type Sequence = (&'static [(u64, bool)], Option<u64>, &'static [&'static str]);

#[gpui::test]
fn requests_act_in_order_and_move_focus_once(app: &mut TestAppContext) {
    const A_TO_B: &[&str] = &["blur:65600", "focus:65601"];
    const ON: bool = true;
    const OFF: bool = false;
    // Every case starts with focus on A.
    let cases: [Sequence; 12] = [
        (&[(A, ON), (B, ON), (B, OFF)], None, &["blur:65600"]),
        (&[(A, ON), (B, ON), (A, OFF)], Some(B), A_TO_B),
        (&[(A, ON), (A, OFF), (A, ON)], Some(A), &[]),
        (&[(A, OFF), (A, ON)], Some(A), &[]),
        (&[(A, OFF), (B, ON)], Some(B), A_TO_B),
        (&[(B, ON), (A, OFF)], Some(B), A_TO_B),
        (&[(B, ON), (A, ON)], Some(A), &[]),
        (&[(B, ON), (B, OFF)], None, &["blur:65600"]),
        (&[(B, OFF)], Some(A), &[]),
        (
            &[(B, ON), (C, ON), (B, ON), (C, ON), (B, ON)],
            Some(B),
            A_TO_B,
        ),
        // X cannot take focus, so the request before it stands, and so does its blur.
        (&[(B, ON), (X, ON)], Some(B), A_TO_B),
        (&[(B, ON), (B, OFF), (X, ON)], None, &["blur:65600"]),
    ];
    for (requests, target, events) in cases {
        let mut window = focused_on(app, A);
        window
            .commit(vec![
                view(
                    X,
                    Props {
                        hidden: true,
                        ..control()
                    },
                ),
                append(0, X),
            ])
            .unwrap();
        let ops = requests
            .iter()
            .map(|&(node, focused)| focus(node, focused))
            .collect();
        window.commit(ops).unwrap();
        assert_eq!(window.focus_target(), target.map(id), "{requests:?}");
        assert_eq!(window.focus_and_closes(), events, "{requests:?}");
    }
}

/// `MAX_OPS` requests, the last of them for the elements that refuse: the fold judges
/// each element at most once and moves focus once.
#[gpui::test]
fn a_batch_full_of_requests_judges_each_element_once_and_moves_focus_once(
    app: &mut TestAppContext,
) {
    const COUNT: usize = 1_000;
    const FIRST: u64 = 70_000;
    let nodes: Vec<u64> = (FIRST..).take(COUNT).collect();
    let mut window = focused_on(app, A);
    let mut ops = Vec::new();
    for &node in &nodes {
        ops.extend([view(node, styled(sized(1.0, 1.0))), append(0, node)]);
    }
    window.commit(ops).unwrap();

    let refused = nodes.iter().cycle().map(|&node| focus(node, true));
    let ops: Vec<Op> = [focus(C, true), focus(B, true)]
        .into_iter()
        .chain(refused)
        .take(dekto_core::MAX_OPS)
        .collect();
    let before = window.read(|surface| surface.renderer.focus_visits());
    window.commit(ops).unwrap();
    let judged = window.read(|surface| surface.renderer.focus_visits()) - before;
    assert_eq!(judged, u64::try_from(COUNT).unwrap() + 1);
    assert_eq!(window.focus_target(), Some(id(B)));
    assert_eq!(window.focus_and_closes(), ["blur:65600", "focus:65601"]);

    // Every element can take focus: the last request alone decides.
    let ops = [A, B, C].into_iter().cycle().take(dekto_core::MAX_OPS);
    let before = window.read(|surface| surface.renderer.focus_visits());
    window
        .commit(ops.map(|node| focus(node, true)).collect())
        .unwrap();
    let judged = window.read(|surface| surface.renderer.focus_visits()) - before;
    assert_eq!(judged, 1);
    assert_eq!(window.focus_target(), Some(id(A)));
    assert_eq!(window.focus_and_closes(), ["blur:65601", "focus:65600"]);
}

#[gpui::test]
fn a_focus_by_program_keeps_the_look_of_the_focus_it_replaces(app: &mut TestAppContext) {
    let ring = |window: &mut TestWindow, node| {
        window.read(|surface| surface.renderer.focus_ring_on(id(node)))
    };
    // After a click: no ring on a button, the field's ring on a text field.
    let mut window = TestWindow::new(app, controls()).unwrap();
    window.click((20.0, 15.0));
    assert_eq!(window.focus_target(), Some(id(A)));
    window.commit(vec![focus(B, true)]).unwrap();
    assert!(!ring(&mut window, B));
    window.commit(vec![focus(FIELD, true)]).unwrap();
    assert!(ring(&mut window, FIELD));
    window.commit(vec![focus(C, true)]).unwrap();
    assert!(
        !ring(&mut window, C),
        "the field's own ring does not spread"
    );

    // After Tab: the ring moves with the focus.
    let mut window = TestWindow::new(app, controls()).unwrap();
    window.key("tab");
    assert!(ring(&mut window, A));
    window.commit(vec![focus(B, true)]).unwrap();
    assert!(ring(&mut window, B));
    // Asking for the focused element again leaves its look alone.
    window.commit(vec![focus(B, true)]).unwrap();
    assert!(ring(&mut window, B));

    // With nothing focused, the last input decides.
    window.commit(vec![focus(B, false)]).unwrap();
    window.commit(vec![focus(C, true)]).unwrap();
    assert!(ring(&mut window, C), "the keyboard was last");
    window.click((20.0, 15.0));
    window.commit(vec![focus(A, false)]).unwrap();
    window.commit(vec![focus(C, true)]).unwrap();
    assert!(!ring(&mut window, C), "the pointer was last");
}

/// A 200-point view that scrolls vertically, holding `children` in a column.
fn scroller(node: u64, height: f64, children: &[u64]) -> Vec<Op> {
    let mut ops = vec![view(
        node,
        Props {
            scroll: Scroll::Vertical,
            ..styled(Style {
                shrink: Some(NonNegative::ZERO),
                ..sized(200.0, height)
            })
        },
    )];
    ops.extend(children.iter().map(|&child| append(node, child)));
    ops
}

#[gpui::test]
fn a_focused_target_scrolls_into_view_in_every_scroll_ancestor(app: &mut TestAppContext) {
    const ABOVE: u64 = 65_620;
    const SPACE: u64 = 65_621;
    const INNER: u64 = 65_622;
    const OUTER: u64 = 65_623;
    let rigid = |height| {
        styled(Style {
            shrink: Some(NonNegative::ZERO),
            ..sized(80.0, height)
        })
    };
    let target = Props {
        focusable: true.into(),
        ..rigid(30.0)
    };
    let mut ops = controls();
    ops.extend([
        view(X, target),
        view(ABOVE, rigid(500.0)),
        view(SPACE, rigid(400.0)),
    ]);
    ops.extend(scroller(INNER, 100.0, &[ABOVE, X]));
    ops.extend(scroller(OUTER, 120.0, &[SPACE, INNER]));
    ops.push(append(0, OUTER));
    let mut window = TestWindow::new(app, ops).unwrap();
    let offsets = |window: &mut TestWindow| {
        [OUTER, INNER].map(|node| {
            window
                .read(|surface| surface.renderer.scroll_offset(id(node)))
                .map_or(0.0, |offset| f32::from(offset.y))
        })
    };

    // A refused request, a blur and a request elsewhere scroll nothing.
    window.commit(vec![hide(X, true), focus(X, true)]).unwrap();
    window
        .commit(vec![hide(X, false), focus(X, false)])
        .unwrap();
    window.commit(vec![focus(A, true)]).unwrap();
    for offset in offsets(&mut window) {
        assert!(offset.abs() < f32::EPSILON);
    }

    let revealed = |window: &mut TestWindow| {
        let [outer, inner] = offsets(window);
        assert!((inner - 430.0).abs() < f32::EPSILON, "inner {inner}");
        assert!((outer - 380.0).abs() < f32::EPSILON, "outer {outer}");
    };
    window.commit(vec![focus(X, true)]).unwrap();
    revealed(&mut window);

    // The focused element, scrolled away by hand, comes back when asked for again.
    let over = window.bounds(INNER).unwrap().center();
    window.wheel(over, 1_000.0);
    assert!(offsets(&mut window).iter().all(|offset| *offset < 380.0));
    window.take_events();
    window.commit(vec![focus(X, true)]).unwrap();
    revealed(&mut window);
    assert_eq!(window.focus_and_closes(), NONE);
}

#[gpui::test]
fn a_commit_of_requests_alone_republishes_the_accessibility_focus(app: &mut TestAppContext) {
    /// The host group above the published nodes, which names the focused one.
    const HOST: gpui::accesskit::NodeId = gpui::accesskit::NodeId(1);
    let mut ops = controls();
    ops.extend([field(X), append(0, X)]);
    let mut window = TestWindow::new(app, ops).unwrap();
    let published = |window: &mut TestWindow| {
        let nodes = window.accessibility().nodes;
        let host = nodes.into_iter().find(|(node, _)| *node == HOST);
        host.and_then(|(_, host)| host.active_descendant())
            .map(|node| node.0)
    };
    for (request, expected) in [
        (focus(FIELD, true), Some(FIELD)),
        (focus(X, true), Some(X)),
        (focus(X, false), None),
    ] {
        let (_, before) = window.cached_node(X);
        assert_eq!(window.cached_node(X).1, before, "nothing changed");
        window.commit(vec![request]).unwrap();
        assert_eq!(published(&mut window), expected);
        assert!(window.cached_node(X).1 > before, "the snapshot is replaced");
    }
}

/// A pointer press on a passive popover keeps focus where it is; a blur the app asks for
/// meanwhile still happens.
#[gpui::test]
fn a_blur_by_program_wins_over_a_press_held_on_a_passive_popover(app: &mut TestAppContext) {
    let mut window = TestWindow::new(app, controls()).unwrap();
    window.click((20.0, 15.0));
    window
        .commit(vec![
            view(X, popover(A, PopoverNavigation::None)),
            append(0, X),
        ])
        .unwrap();
    window.draw();
    let inside = window.bounds(X).unwrap().center();
    window.press(inside);
    assert_eq!(window.focus_target(), Some(id(A)));
    window.commit(vec![focus(A, false)]).unwrap();
    assert_eq!(window.focus_target(), None);
}

fn open_second() -> Op {
    Op::OpenWindow {
        root: id(SECOND),
        window: spec(),
    }
}

fn is_active(window: &mut TestWindow) -> bool {
    window.cx.update(|window, _| window.is_window_active())
}

#[gpui::test]
fn each_window_keeps_its_own_focus_and_none_is_raised(app: &mut TestAppContext) {
    const BESIDE: u64 = 65_630;
    let mut main = focused_on(app, A);
    main.commit(vec![
        open_second(),
        view(BESIDE, control()),
        append(SECOND, BESIDE),
    ])
    .unwrap();
    let mut beside = main.beside(SECOND);
    assert_eq!(beside.focus_target(), None);

    // Both windows change in one commit, whatever the order of the requests.
    main.commit(vec![focus(BESIDE, true), focus(B, true), focus(A, false)])
        .unwrap();
    assert_eq!(main.focus_target(), Some(id(B)));
    assert_eq!(beside.focus_target(), Some(id(BESIDE)));
    assert_eq!(
        main.focus_and_closes(),
        ["blur:65600", "focus:65601", "focus:65630"],
        "the main window's events come first"
    );

    // A request for the other window alone, and a blur there, leave this one alone.
    main.commit(vec![focus(BESIDE, false)]).unwrap();
    assert_eq!(main.focus_target(), Some(id(B)));
    assert_eq!(beside.focus_target(), None);
    assert_eq!(main.focus_and_closes(), ["blur:65630"]);
    assert!(is_active(&mut main));
    assert!(!is_active(&mut beside));
}

#[gpui::test]
fn a_window_without_key_status_takes_focus_and_waits_to_show_it(app: &mut TestAppContext) {
    let ring =
        |window: &mut TestWindow| window.read(|surface| surface.renderer.focus_ring_on(id(FIELD)));
    let mut window = TestWindow::open_inactive(app);
    window.commit(controls()).unwrap();
    window.commit(vec![focus(FIELD, true)]).unwrap();
    assert_eq!(window.focus_target(), Some(id(FIELD)));
    assert_eq!(window.focus_and_closes(), ["focus:65603"]);
    assert!(!ring(&mut window));
    assert!(
        !is_active(&mut window),
        "a request never makes a window key"
    );
    window.activate();
    assert!(ring(&mut window));
    assert_eq!(window.focus_and_closes(), NONE);
}

/// `autoFocus` inside a `<Window>`: the op is in the commit that opens the window.
#[gpui::test]
fn a_window_opens_with_the_requested_focus(app: &mut TestAppContext) {
    const FIRST: u64 = 65_630;
    const SECOND_FIELD: u64 = 65_631;
    let mut main = focused_on(app, A);
    main.commit(vec![
        open_second(),
        view(FIRST, control()),
        append(SECOND, FIRST),
        field(SECOND_FIELD),
        focus(SECOND_FIELD, true),
        append(SECOND, SECOND_FIELD),
    ])
    .unwrap();
    main.cx.run_until_parked();
    let mut beside = main.beside(SECOND);
    assert_eq!(beside.focus_target(), Some(id(SECOND_FIELD)));
    assert_eq!(main.focus_target(), Some(id(A)));
    assert_eq!(main.focus_and_closes(), ["focus:65631"]);
    assert!(is_active(&mut main));
}
