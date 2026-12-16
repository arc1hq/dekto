//! The multi-window harness (mw-4): a second surface on one session, activation of a
//! chosen window and input to a chosen window, through `TestWindow` and `Headless`; a
//! commit opens the window as production does (mw-6a). Then the router (mw-5) through
//! the real commit path: a window's commits reach the window that draws it, never the
//! main window's renderer, and nodes moved between windows. The last tests pin what GPUI's test platform does with several windows,
//! which the on-screen checks plan around.
use super::super::fixtures::{append, hide, modal, patch, sized, view};
use super::super::{apply, id};
use super::TestWindow;
use dekto_core::{Event, EventKind, NodeId, Op, Props, WindowExtent, WindowSpec};
use gpui::{AnyWindowHandle, TestAppContext};
use std::{cell::RefCell, rc::Rc};

/// The window root the tests open beside the main window's root `0`.
const SECOND: u64 = 1;
/// A pressable 100 x 40 box under the main root.
const MAIN_BUTTON: u64 = 65_536;
/// A pressable 60 x 30 box under [`SECOND`], over the same window points.
const SECOND_BUTTON: u64 = 65_537;

/// A pressable, focusable box of `width` by `height`.
fn button(width: f64, height: f64) -> Props {
    Props {
        press: true,
        focusable: true.into(),
        style: sized(width, height).into(),
        ..Props::default()
    }
}

/// [`MAIN_BUTTON`] under root `0`, committed through the main window.
fn main_button() -> Vec<Op> {
    vec![
        view(MAIN_BUTTON, button(100.0, 40.0)),
        append(0, MAIN_BUTTON),
    ]
}

/// Window [`SECOND`] opened with [`SECOND_BUTTON`] in it. Both buttons start at the
/// window origin, so a point inside both says by its event which window took the input.
fn second_window() -> Vec<Op> {
    let extent = |points| WindowExtent::new(points).unwrap();
    vec![
        Op::OpenWindow {
            root: id(SECOND),
            window: WindowSpec::new(extent(480.0), extent(360.0)),
        },
        view(SECOND_BUTTON, button(60.0, 30.0)),
        append(SECOND, SECOND_BUTTON),
    ]
}

/// The nodes `events` pressed, in order; focus moves that a press brings are left out.
fn presses(events: Vec<Event>) -> Vec<NodeId> {
    events
        .into_iter()
        .filter(|event| event.kind == EventKind::Press)
        .map(|event| event.node)
        .collect()
}

/// The main window with [`main_button`] and [`second_window`] committed and the window
/// beside it on root [`SECOND`], before any input.
fn opened(app: &mut TestAppContext) -> (TestWindow, TestWindow) {
    let mut main = TestWindow::open(app);
    main.commit(main_button()).unwrap();
    main.commit(second_window()).unwrap();
    let beside = main.beside(SECOND);
    main.take_events();
    (main, beside)
}

fn is_active(window: &mut TestWindow) -> bool {
    window.cx.update(|window, _| window.is_window_active())
}

fn handle(window: &mut TestWindow) -> AnyWindowHandle {
    window.cx.update(|window, _| window.window_handle())
}

#[gpui::test]
fn a_window_beside_shares_the_session_and_draws_its_own_root(app: &mut TestAppContext) {
    let (mut main, mut beside) = opened(app);

    let session = |window: &mut TestWindow| window.read(|surface| surface.core.entity_id());
    assert_eq!(session(&mut beside), session(&mut main));
    assert_eq!(beside.read(|surface| surface.root), id(SECOND));
    assert_eq!(
        beside.painted(SECOND_BUTTON),
        Some(super::bounds(0.0, 0.0, 60.0, 30.0))
    );
    assert_eq!(beside.painted(MAIN_BUTTON), None);
    assert_eq!(
        main.painted(MAIN_BUTTON),
        Some(super::bounds(0.0, 0.0, 100.0, 40.0))
    );
    assert_eq!(main.painted(SECOND_BUTTON), None);
}

#[gpui::test]
fn opening_a_window_beside_keeps_the_session_command_target(app: &mut TestAppContext) {
    let (mut main, _beside) = opened(app);

    let target = main.cx.update(|_, cx| {
        cx.try_global::<crate::app_menu::CommandTarget>()
            .map(|target| target.session)
    });
    assert_eq!(target, Some(main.entity.entity_id()));
}

#[gpui::test]
fn input_reaches_only_the_window_it_is_sent_to(app: &mut TestAppContext) {
    let (mut main, mut beside) = opened(app);

    // The window beside is not key: input reaches it all the same.
    beside.click((10.0, 10.0));
    assert_eq!(presses(main.take_events()), [id(SECOND_BUTTON)]);
    assert!(main.pressed().is_empty());

    main.click((10.0, 10.0));
    assert_eq!(presses(main.take_events()), [id(MAIN_BUTTON)]);

    beside.hover((10.0, 10.0));
    assert_eq!(beside.hovered(), vec![id(SECOND), id(SECOND_BUTTON)]);
    assert_eq!(main.hovered(), vec![id(0), id(MAIN_BUTTON)]);

    // Keys too: the test platform sends a key to the window it is sent to, key or not.
    let main_focus = main.focus_target();
    beside.key("tab");
    assert_eq!(beside.focus_target(), Some(id(SECOND_BUTTON)));
    assert_eq!(main.focus_target(), main_focus);
}

#[gpui::test]
fn activation_moves_between_the_windows_of_one_session(app: &mut TestAppContext) {
    let (mut main, mut beside) = opened(app);
    // GPUI's opener leaves the new window inactive and the main window key.
    assert!(is_active(&mut main));
    assert!(!is_active(&mut beside));

    let log: Rc<RefCell<Vec<(&'static str, bool)>>> = Rc::default();
    for (name, window) in [("main", &mut main), ("beside", &mut beside)] {
        let entity = window.entity.clone();
        let log = log.clone();
        window.cx.update(|window, cx| {
            entity.update(cx, |_, cx| {
                cx.observe_window_activation(window, move |_, window, _| {
                    log.borrow_mut().push((name, window.is_window_active()));
                })
                .detach();
            });
        });
    }

    beside.activate();
    assert!(is_active(&mut beside));
    assert!(!is_active(&mut main));
    let key = handle(&mut beside);
    assert_eq!(main.cx.update(|_, cx| cx.active_window()), Some(key));

    main.activate();
    assert!(is_active(&mut main));
    assert!(!is_active(&mut beside));
    // The window losing key hears it first, in the same settle as the one gaining it.
    assert_eq!(
        *log.borrow(),
        [
            ("main", false),
            ("beside", true),
            ("beside", false),
            ("main", true)
        ]
    );
}

#[test]
fn headless_opens_selects_and_activates_a_window_of_its_session() {
    let mut native = crate::headless::Headless::new().unwrap();
    apply(&mut native, main_button()).unwrap();
    apply(&mut native, second_window()).unwrap();
    native.open_window(id(SECOND)).unwrap();

    // The main window stays selected and key until the test says otherwise.
    assert!(native.painted_bounds(id(SECOND_BUTTON)).is_none());
    assert!(native.read_window(gpui::Window::is_window_active));

    native.select_window(id(SECOND)).unwrap();
    let painted = native.painted_bounds(id(SECOND_BUTTON)).unwrap();
    assert_eq!((painted.width, painted.height), (60.0, 30.0));
    assert!(!native.read_window(gpui::Window::is_window_active));
    assert!(native.click_node(id(SECOND_BUTTON)));
    assert_eq!(presses(native.take_events()), [id(SECOND_BUTTON)]);

    native.activate();
    assert!(native.read_window(gpui::Window::is_window_active));
    native.select_window(id(0)).unwrap();
    assert!(!native.read_window(gpui::Window::is_window_active));
    assert!(native.click_node(id(MAIN_BUTTON)));
    assert_eq!(presses(native.take_events()), [id(MAIN_BUTTON)]);
}

#[test]
fn headless_commits_through_the_main_window_whichever_is_selected() {
    let mut native = crate::headless::Headless::new().unwrap();
    apply(&mut native, main_button()).unwrap();
    apply(&mut native, second_window()).unwrap();
    native.open_window(id(SECOND)).unwrap();
    native.select_window(id(SECOND)).unwrap();

    let other = MAIN_BUTTON + 2;
    apply(
        &mut native,
        vec![view(other, button(20.0, 20.0)), append(0, other)],
    )
    .unwrap();
    native.select_window(id(0)).unwrap();
    native.render_pass();
    let painted = native.painted_bounds(id(other)).unwrap();
    assert_eq!((painted.y, painted.height), (40.0, 20.0));
}

#[test]
fn headless_refuses_windows_it_cannot_open_or_select() {
    use crate::headless::WindowError;
    let mut native = crate::headless::Headless::new().unwrap();
    apply(&mut native, main_button()).unwrap();
    assert_eq!(
        native.open_window(id(SECOND)),
        Err(WindowError::NotWindowRoot(id(SECOND)))
    );
    apply(&mut native, second_window()).unwrap();

    assert_eq!(
        native.open_window(id(0)),
        Err(WindowError::AlreadyOpen(id(0)))
    );
    assert_eq!(
        native.open_window(id(MAIN_BUTTON)),
        Err(WindowError::NotWindowRoot(id(MAIN_BUTTON)))
    );
    assert_eq!(
        native.open_window(id(2)),
        Err(WindowError::NotWindowRoot(id(2)))
    );
    assert_eq!(
        native.select_window(id(SECOND)),
        Err(WindowError::Unknown(id(SECOND)))
    );
    native.open_window(id(SECOND)).unwrap();
    assert_eq!(
        native.open_window(id(SECOND)),
        Err(WindowError::AlreadyOpen(id(SECOND)))
    );
    assert_eq!(native.select_window(id(SECOND)), Ok(()));
}

/// A node of each kind whose commit-time state a renderer keeps, all under window
/// [`SECOND`]: an Image, a controlled `TextInput`, a controlled Slider, a split with two
/// panes, a 20-row scroll list and an open modal layer holding a focusable control.
/// Identities start at `65_600`.
fn window_kinds() -> Vec<Op> {
    use dekto_core::{Direction, ImageProps, ImageRequest, ImageRequestId, ImageSource};
    use dekto_core::{Kind, SliderProps, Split, TextInputProps, ViewDeclarations};
    let create = |node, kind| Op::Create { id: id(node), kind };
    let mut input = TextInputProps {
        value: Some("typed".into()),
        change_text: true,
        ..TextInputProps::default()
    };
    *input.props.style = sized(120.0, 24.0);
    let slider = SliderProps {
        value: Some(30.0),
        max: 100.0,
        step: 10.0,
        value_change: true,
        ..SliderProps::default()
    };
    let split = Props {
        view: ViewDeclarations {
            split: Some(Split {
                direction: Direction::Row,
                ..Split::default()
            }),
            ..ViewDeclarations::default()
        }
        .into(),
        style: sized(200.0, 60.0).into(),
        ..Props::default()
    };
    let mut ops = vec![
        create(
            65_600,
            Kind::Image(Box::new(ImageProps {
                props: Props {
                    style: sized(20.0, 20.0).into(),
                    ..Props::default()
                },
                source: std::sync::Arc::new(ImageRequest {
                    request: ImageRequestId::new(1).unwrap(),
                    value: ImageSource::Bundle("unused.png".into()),
                }),
                resize_mode: dekto_core::ResizeMode::default(),
                load_start: false,
                load: false,
                error: false,
            })),
        ),
        create(65_601, Kind::TextInput(Box::new(input))),
        create(65_602, Kind::Slider(Box::new(slider))),
        view(65_603, split),
        view(65_604, Props::default()),
        view(65_605, Props::default()),
        append(65_603, 65_604),
        append(65_603, 65_605),
    ];
    for node in [65_600, 65_601, 65_602, 65_603] {
        ops.push(append(SECOND, node));
    }
    let list = crate::shapes::scroll_list(20, id(SECOND), 200).unwrap();
    ops.extend(list.batches.into_iter().flat_map(|batch| batch.ops));
    ops.extend([
        view(65_900, modal(true)),
        view(65_901, button(40.0, 20.0)),
        append(65_900, 65_901),
        append(SECOND, 65_900),
    ]);
    ops
}

/// The controlled requests that make core reply for the `TextInput` and Slider of
/// [`window_kinds`] in the commit that carries them.
fn window_requests() -> Vec<Op> {
    use dekto_core::{InputStateRequest, SliderValueRequest};
    vec![
        Op::SetInputState(InputStateRequest::new(id(65_601), 0, Some("set".into()), None).unwrap()),
        Op::SetSliderValue(Box::new(
            SliderValueRequest::new(id(65_602), 0, 50.0).unwrap(),
        )),
    ]
}

/// What a commit that a window's renderer takes must never do: reach the main
/// window's renderer. The router keeps a window's root and content away from it, so a
/// window opened, filled, patched, emptied and closed by real commits leaves the main
/// window drawing as before (invariant 6).
#[test]
fn commits_that_open_fill_patch_and_close_a_window_leave_the_main_window_alone() {
    let mut native = crate::headless::Headless::new().unwrap();
    apply(&mut native, main_button()).unwrap();
    let mut opening = second_window();
    opening.extend(window_kinds());
    apply(&mut native, opening).unwrap();
    native.render_pass();
    native.take_events();

    // A patch, a hide, controlled requests and a move under the window root.
    let mut ops = window_requests();
    ops.extend([
        patch(
            SECOND_BUTTON,
            dekto_core::PropsPatch {
                focusable: dekto_core::Patch::Set(false.into()),
                ..dekto_core::PropsPatch::default()
            },
        ),
        hide(65_603, true),
        Op::Remove {
            parent: id(SECOND),
            child: id(65_602),
        },
        append(65_603, 65_602),
    ]);
    apply(&mut native, ops).unwrap();
    // The replies reach JS, from the window that draws the nodes.
    let replied: Vec<NodeId> = native
        .take_events()
        .into_iter()
        .map(|event| event.node)
        .collect();
    assert!(replied.contains(&id(65_601)) && replied.contains(&id(65_602)));

    let mut closing = Vec::new();
    for node in [SECOND_BUTTON, 65_600, 65_601, 65_603, 65_900] {
        closing.push(Op::Remove {
            parent: id(SECOND),
            child: id(node),
        });
        closing.push(Op::Destroy { id: id(node) });
    }
    let list = crate::shapes::scroll_list(20, id(SECOND), 200).unwrap();
    closing.extend([
        Op::Remove {
            parent: id(SECOND),
            child: list.viewport,
        },
        Op::Destroy { id: list.viewport },
        Op::CloseWindow { root: id(SECOND) },
    ]);
    apply(&mut native, closing).unwrap();
    native.render_pass();

    let painted = native.painted_bounds(id(MAIN_BUTTON)).unwrap();
    assert_eq!((painted.width, painted.height), (100.0, 40.0));
    assert!(native.painted_bounds(id(SECOND_BUTTON)).is_none());
    assert!(native.click_node(id(MAIN_BUTTON)));
    assert_eq!(presses(native.take_events()), [id(MAIN_BUTTON)]);
    let work = native.router_work();
    assert_eq!(work.splits, 3);
    assert_eq!(work.moved, 0);

    // The window's content was destroyed with it, so nothing is held: the next commit
    // takes the fast path.
    apply(
        &mut native,
        vec![view(66_000, button(10.0, 10.0)), append(0, 66_000)],
    )
    .unwrap();
    assert_eq!(native.router_work(), work);
}

#[test]
fn a_commit_after_open_reaches_the_window_that_draws_it() {
    let mut native = crate::headless::Headless::new().unwrap();
    apply(&mut native, main_button()).unwrap();
    apply(&mut native, second_window()).unwrap();
    native.open_window(id(SECOND)).unwrap();

    let other = SECOND_BUTTON + 10;
    apply(
        &mut native,
        vec![
            view(other, button(20.0, 20.0)),
            append(SECOND, other),
            hide(SECOND_BUTTON, true),
        ],
    )
    .unwrap();
    native.select_window(id(SECOND)).unwrap();
    native.render_pass();
    let painted = native.painted_bounds(id(other)).unwrap();
    assert_eq!((painted.y, painted.height), (0.0, 20.0));
    assert!(native.painted_bounds(id(SECOND_BUTTON)).is_none());
    assert!(native.click_node(id(other)));
    assert_eq!(presses(native.take_events()), [id(other)]);

    native.select_window(id(0)).unwrap();
    native.render_pass();
    assert!(native.painted_bounds(id(other)).is_none());
    let painted = native.painted_bounds(id(MAIN_BUTTON)).unwrap();
    assert_eq!((painted.y, painted.height), (0.0, 40.0));
}

#[test]
fn a_window_with_a_surface_takes_every_kind_and_its_close() {
    let mut native = crate::headless::Headless::new().unwrap();
    apply(&mut native, main_button()).unwrap();
    apply(&mut native, second_window()).unwrap();
    native.open_window(id(SECOND)).unwrap();
    apply(&mut native, window_kinds()).unwrap();
    apply(&mut native, window_requests()).unwrap();
    native.select_window(id(SECOND)).unwrap();
    native.render_pass();
    assert!(native.painted_bounds(id(65_901)).is_some());
    assert!(native.painted_bounds(id(65_602)).is_some());

    let list = crate::shapes::scroll_list(20, id(SECOND), 200).unwrap();
    let mut closing = Vec::new();
    for node in [SECOND_BUTTON, 65_600, 65_601, 65_602, 65_603, 65_900] {
        closing.push(Op::Remove {
            parent: id(SECOND),
            child: id(node),
        });
        closing.push(Op::Destroy { id: id(node) });
    }
    closing.extend([
        Op::Remove {
            parent: id(SECOND),
            child: list.viewport,
        },
        Op::Destroy { id: list.viewport },
    ]);
    apply(&mut native, closing).unwrap();
    native.render_pass();
    assert!(native.painted_bounds(id(65_901)).is_none());
    assert!(native.painted_bounds(id(SECOND_BUTTON)).is_none());
    native.select_window(id(0)).unwrap();
    native.render_pass();
    assert!(native.painted_bounds(id(MAIN_BUTTON)).is_some());
}

/// A window opened with content of every kind takes the opening commit's share once,
/// in its build: the content is drawn and the controlled replies reach JS once each.
#[gpui::test]
fn the_opening_commit_s_share_is_applied_once_by_the_new_window(app: &mut TestAppContext) {
    let mut main = TestWindow::open(app);
    main.commit(main_button()).unwrap();
    main.take_events();
    let mut opening = second_window();
    opening.extend(window_kinds());
    opening.extend(window_requests());
    main.commit(opening).unwrap();
    let replies = |node: u64, events: &[Event]| {
        events
            .iter()
            .filter(|event| event.node == id(node) && event.kind != EventKind::Focus)
            .count()
    };
    let events = main.take_events();
    assert_eq!(replies(65_601, &events), 1);
    assert_eq!(replies(65_602, &events), 1);
    let mut beside = main.beside(SECOND);
    assert!(beside.painted(65_602).is_some());
    assert!(beside.painted(65_901).is_some());
}

/// A node that declares `inactive_style`, moved into the window beside, joins that
/// window's inactive-style index and leaves the main window's, so each window restyles
/// it only while it is the one that draws it.
#[gpui::test]
fn an_inactive_style_moves_with_its_node_to_the_window_beside(app: &mut TestAppContext) {
    use dekto_core::{Color, Overlay, Style};
    let (mut main, mut beside) = opened(app);
    let dimmed = 65_560;
    let mut props = button(40.0, 20.0);
    props.inactive_style = Overlay::new(Style {
        background: Some(Color::from([120, 120, 120, 255]).into()),
        ..Style::default()
    });
    main.commit(vec![view(dimmed, props), append(0, dimmed)])
        .unwrap();
    let declared =
        |window: &mut TestWindow| window.read(|surface| surface.renderer.inactive_styled());
    let (main_before, beside_before) = (declared(&mut main), declared(&mut beside));

    main.commit(moved(dimmed, 0, SECOND)).unwrap();
    assert_eq!(declared(&mut main), main_before - 1);
    assert_eq!(declared(&mut beside), beside_before + 1);
}

/// A default button moved, inside its parent, into the window beside answers Enter there
/// and no longer in the main window (HUE-1).
#[gpui::test]
fn a_default_button_moves_with_its_parent_to_the_window_beside(app: &mut TestAppContext) {
    let (mut main, mut beside) = opened(app);
    let (parent, default) = (65_560, 65_561);
    let mut props = button(40.0, 20.0);
    props.default_action = true;
    main.commit(vec![
        view(parent, Props::default()),
        append(0, parent),
        view(default, props),
        append(parent, default),
    ])
    .unwrap();
    let mut answers = |from: u64, to: u64| {
        if from != to {
            main.commit(moved(parent, from, to)).unwrap();
        }
        [&mut main, &mut beside].map(|window| {
            let declared = window.read(|surface| surface.renderer.default_actions());
            window.take_events();
            window.key("enter");
            (declared, presses(window.take_events()))
        })
    };
    let here = || (1, vec![id(default)]);
    let gone = || (0, vec![]);
    assert_eq!(answers(0, 0), [here(), gone()]);
    assert_eq!(answers(0, SECOND), [gone(), here()]);
    assert_eq!(answers(SECOND, 0), [here(), gone()]);
}

/// A commit that detaches the focused node of the window beside reports its blur to JS
/// as the commit ends, as the main window reports its own, not at the window's next
/// input.
#[gpui::test]
fn a_commit_that_detaches_the_focused_node_beside_reports_its_blur(app: &mut TestAppContext) {
    let (mut main, mut beside) = opened(app);
    beside.key("tab");
    assert_eq!(beside.focus_target(), Some(id(SECOND_BUTTON)));
    main.take_events();

    main.commit(vec![Op::Remove {
        parent: id(SECOND),
        child: id(SECOND_BUTTON),
    }])
    .unwrap();
    let blurred: Vec<NodeId> = main
        .take_events()
        .into_iter()
        .filter(|event| event.kind == EventKind::Blur)
        .map(|event| event.node)
        .collect();
    assert_eq!(blurred, [id(SECOND_BUTTON)]);
}

/// A window whose surface is gone (its platform window closed) reaches no renderer, yet
/// an image destroyed in it still has its request retired from the session's images.
#[gpui::test]
fn an_image_destroyed_in_a_window_with_no_surface_is_retired(app: &mut TestAppContext) {
    let (mut main, mut beside) = opened(app);
    main.commit(window_kinds()).unwrap();
    beside.cx.update(|window, _| window.remove_window());
    drop(beside);
    let bookkeeping = |main: &mut TestWindow| {
        main.read_with(|surface, cx| surface.core.read(cx).images.bookkeeping)
    };
    let before = bookkeeping(&mut main);
    let surfaces = main.read_with(|surface, cx| {
        let windows = &surface.core.read(cx).windows;
        windows
            .iter()
            .filter(|window| window.surface.upgrade().is_some())
            .count()
    });
    assert_eq!(surfaces, 0);

    main.commit(vec![
        Op::Remove {
            parent: id(SECOND),
            child: id(65_600),
        },
        Op::Destroy { id: id(65_600) },
    ])
    .unwrap();
    assert!(bookkeeping(&mut main) > before);
}

/// A Stepper hold in the window beside ends on a configuration patch the main window
/// commits for it, even an equal one that changes nothing in core, as a hold in the main
/// window does.
#[gpui::test]
fn a_configuration_patch_ends_a_stepper_hold_in_the_window_beside(app: &mut TestAppContext) {
    use dekto_core::{Kind, Patch, PropsPatch, SliderPatch, StepperProps};
    let (mut main, mut beside) = opened(app);
    let stepper = 65_550;
    let mut props = StepperProps::default();
    *props.props.style = sized(20.0, 26.0);
    main.commit(vec![
        Op::Remove {
            parent: id(SECOND),
            child: id(SECOND_BUTTON),
        },
        Op::Create {
            id: id(stepper),
            kind: Kind::Stepper(Box::new(props)),
        },
        append(SECOND, stepper),
    ])
    .unwrap();
    // A window beside opens inactive, and an inactive window holds no press.
    beside.activate();
    let armed = |window: &mut TestWindow| {
        window.read(|surface| surface.renderer.stepper_deadline().is_some())
    };
    beside.press((10.0, 5.0));
    assert!(armed(&mut beside));
    main.commit(vec![Op::Patch {
        id: id(stepper),
        props: PropsPatch {
            slider: Some(Box::new(SliderPatch {
                step: Patch::Set(1.0),
                ..Default::default()
            })),
            ..Default::default()
        },
    }])
    .unwrap();
    assert!(!armed(&mut beside));
}

/// Moves `node`, attached under `from`, to the end of `to`'s children.
fn moved(node: u64, from: u64, to: u64) -> Vec<Op> {
    vec![
        Op::Remove {
            parent: id(from),
            child: id(node),
        },
        append(to, node),
    ]
}

/// A subtree moved between windows (legal on the wire, never emitted by React) leaves
/// its old window as if destroyed there, ending its focus, press and hover, and draws in
/// the window it moved to; moving it back and destroying it panics nowhere.
#[gpui::test]
fn a_focused_pressed_subtree_moves_between_windows_and_back(app: &mut TestAppContext) {
    let (mut main, mut beside) = opened(app);
    let inner = MAIN_BUTTON + 20;
    main.commit(vec![
        view(inner, button(30.0, 20.0)),
        append(MAIN_BUTTON, inner),
    ])
    .unwrap();
    main.key("tab");
    assert_eq!(main.focus_target(), Some(id(MAIN_BUTTON)));
    main.press((5.0, 5.0));
    assert!(!main.pressed().is_empty());

    main.commit(moved(MAIN_BUTTON, 0, SECOND)).unwrap();
    main.redraw();
    beside.redraw();
    assert_eq!(main.focus_target(), None);
    assert!(main.pressed().is_empty());
    assert_eq!(main.painted(MAIN_BUTTON), None);
    assert_eq!(
        beside.painted(MAIN_BUTTON),
        Some(super::bounds(0.0, 30.0, 100.0, 40.0))
    );
    assert!(beside.painted(inner).is_some());
    main.release((5.0, 5.0));
    beside.click((50.0, 35.0));
    assert!(presses(main.take_events()).contains(&id(MAIN_BUTTON)));
    beside.key("tab");
    beside.key("tab");
    assert!(beside.focus_target().is_some());

    main.commit(moved(MAIN_BUTTON, SECOND, 0)).unwrap();
    main.redraw();
    beside.redraw();
    assert_eq!(beside.painted(MAIN_BUTTON), None);
    assert_ne!(beside.focus_target(), Some(id(inner)));
    assert_eq!(
        main.painted(MAIN_BUTTON),
        Some(super::bounds(0.0, 0.0, 100.0, 40.0))
    );
    main.click((5.0, 5.0));
    assert!(presses(main.take_events()).contains(&id(inner)));

    main.commit(vec![
        Op::Remove {
            parent: id(0),
            child: id(MAIN_BUTTON),
        },
        Op::Destroy {
            id: id(MAIN_BUTTON),
        },
    ])
    .unwrap();
    main.redraw();
    beside.redraw();
    assert_eq!(main.painted(inner), None);
    assert_eq!(
        beside.painted(SECOND_BUTTON),
        Some(super::bounds(0.0, 0.0, 60.0, 30.0))
    );
}

/// Every kind of [`window_kinds`] moved from the window to the main window and back,
/// with an open modal among them: nothing panics, and each window draws what it holds.
#[gpui::test]
fn every_kind_moves_between_windows_without_a_panic(app: &mut TestAppContext) {
    let (mut main, mut beside) = opened(app);
    main.commit(window_kinds()).unwrap();
    main.commit(window_requests()).unwrap();
    beside.redraw();
    beside.key("tab");
    let list = crate::shapes::scroll_list(20, id(SECOND), 200).unwrap();
    let viewport = list.viewport.get();
    let nodes = [65_600, 65_601, 65_602, 65_603, viewport, 65_900];

    for (from, to) in [(SECOND, 0), (0, SECOND), (SECOND, 0)] {
        let mut ops = Vec::new();
        for node in nodes {
            ops.extend(moved(node, from, to));
        }
        main.commit(ops).unwrap();
        main.redraw();
        beside.redraw();
        let (holder, other) = if to == 0 {
            (&mut main, &mut beside)
        } else {
            (&mut beside, &mut main)
        };
        assert!(holder.painted(65_901).is_some());
        assert!(other.painted(65_901).is_none());
        assert!(other.painted(65_602).is_none());
        holder.key("tab");
        other.key("tab");
    }

    let mut ops = Vec::new();
    for node in nodes {
        ops.push(Op::Remove {
            parent: id(0),
            child: id(node),
        });
        ops.push(Op::Destroy { id: id(node) });
    }
    main.commit(ops).unwrap();
    main.redraw();
    beside.redraw();
    assert!(main.painted(65_901).is_none());
    assert_eq!(
        main.painted(MAIN_BUTTON),
        Some(super::bounds(0.0, 0.0, 100.0, 40.0))
    );
}

/// Moves whose new place gives the moved node no state of its own, or none yet: a row
/// into another window's native list (the list decides what it realises), an inline
/// span into another window's paragraph, and a View under a parent the same commit
/// creates. Each draws or stays undrawn as it would had it been created there.
#[gpui::test]
fn moves_into_a_list_a_paragraph_and_a_new_parent_of_another_window(app: &mut TestAppContext) {
    use dekto_core::Kind;
    let (mut main, mut beside) = opened(app);
    let list = crate::shapes::list(5, id(SECOND), 300).unwrap();
    for batch in list.batches {
        main.commit(batch.ops).unwrap();
    }
    let text = |node, props| Op::Create {
        id: id(node),
        kind: Kind::Text(props),
    };
    let raw = |node, content: &str| Op::Create {
        id: id(node),
        kind: Kind::Raw(content.into()),
    };
    // A paragraph with a span under the main root; a paragraph under the window root.
    main.commit(vec![
        text(66_100, Props::default()),
        text(66_101, Props::default()),
        raw(66_102, "moved"),
        append(66_101, 66_102),
        append(66_100, 66_101),
        append(0, 66_100),
        text(66_103, Props::default()),
        raw(66_104, "stays "),
        append(66_103, 66_104),
        append(SECOND, 66_103),
        view(66_105, button(30.0, 20.0)),
        view(66_106, button(10.0, 10.0)),
        append(66_105, 66_106),
        append(0, 66_105),
    ])
    .unwrap();
    main.redraw();
    beside.redraw();

    let mut ops = moved(66_101, 66_100, 66_103);
    ops.extend(moved(MAIN_BUTTON, 0, list.viewport.get()));
    ops.extend([
        view(66_107, button(50.0, 50.0)),
        append(SECOND, 66_107),
        Op::Remove {
            parent: id(0),
            child: id(66_105),
        },
        append(66_107, 66_105),
    ]);
    main.commit(ops).unwrap();
    main.redraw();
    beside.redraw();
    assert!(beside.painted(66_103).is_some());
    assert!(beside.painted(66_105).is_some());
    assert!(beside.painted(66_106).is_some());
    assert_eq!(main.painted(66_105), None);
    assert_eq!(main.painted(MAIN_BUTTON), None);
    beside.click((5.0, 5.0));
    beside.key("tab");

    // And all back to the main root, then destroyed.
    let mut ops = moved(66_101, 66_103, 66_100);
    ops.extend(moved(MAIN_BUTTON, list.viewport.get(), 0));
    ops.extend(moved(66_107, SECOND, 0));
    main.commit(ops).unwrap();
    main.redraw();
    beside.redraw();
    assert!(main.painted(66_106).is_some());
    assert_eq!(beside.painted(66_106), None);

    // The native list itself, to the main root and back: each window that takes it
    // indexes it and draws its rows.
    let first = *list.rows.first().unwrap();
    for (from, to) in [(SECOND, 0), (0, SECOND)] {
        main.commit(moved(list.viewport.get(), from, to)).unwrap();
        main.redraw();
        beside.redraw();
        let (holder, other) = if to == 0 {
            (&mut main, &mut beside)
        } else {
            (&mut beside, &mut main)
        };
        assert!(holder.painted(first.get()).is_some());
        assert_eq!(other.painted(first.get()), None);
    }
    let mut ops = Vec::new();
    for node in [66_100, 66_107, MAIN_BUTTON] {
        ops.push(Op::Remove {
            parent: id(0),
            child: id(node),
        });
        ops.push(Op::Destroy { id: id(node) });
    }
    main.commit(ops).unwrap();
    main.redraw();
    beside.redraw();
    assert_eq!(main.painted(66_106), None);
}

/// The same moves against a window no surface draws (its platform window closed by
/// itself): the main window releases what it sends there and adopts what comes back,
/// detached content outlives the window's close, and destroying it afterwards panics
/// nowhere.
#[test]
fn moves_to_and_from_a_window_with_no_surface_keep_the_main_window_whole() {
    let mut native = crate::headless::Headless::new().unwrap();
    apply(&mut native, main_button()).unwrap();
    let mut opening = second_window();
    opening.extend(window_kinds());
    apply(&mut native, opening).unwrap();
    native.open_window(id(SECOND)).unwrap();
    native.remove_platform_window(id(SECOND)).unwrap();
    native.render_pass();
    let list = crate::shapes::scroll_list(20, id(SECOND), 200).unwrap();
    let nodes = [65_600, 65_601, 65_602, 65_603, list.viewport.get(), 65_900];

    for (from, to) in [(SECOND, 0), (0, SECOND), (SECOND, 0)] {
        let mut ops = Vec::new();
        for node in nodes {
            ops.extend(moved(node, from, to));
        }
        apply(&mut native, ops).unwrap();
        native.render_pass();
        assert_eq!(native.painted_bounds(id(65_901)).is_some(), to == 0);
        assert_eq!(native.painted_bounds(id(65_602)).is_some(), to == 0);
    }
    assert_eq!(native.router_work().moved, 3 * 70);

    // Detached in the window, then the window closes: the content outlives it, and
    // both re-attaching some under the main root and destroying the rest panic nowhere.
    let mut ops = Vec::new();
    for node in nodes {
        ops.extend(moved(node, 0, SECOND));
        ops.push(Op::Remove {
            parent: id(SECOND),
            child: id(node),
        });
    }
    ops.extend([
        Op::Remove {
            parent: id(SECOND),
            child: id(SECOND_BUTTON),
        },
        Op::Destroy {
            id: id(SECOND_BUTTON),
        },
        Op::CloseWindow { root: id(SECOND) },
    ]);
    apply(&mut native, ops).unwrap();
    apply(&mut native, vec![append(0, 65_900), append(0, 65_602)]).unwrap();
    native.render_pass();
    assert!(native.painted_bounds(id(65_901)).is_some());
    let mut ops = Vec::new();
    for node in [65_600, 65_601, 65_603, list.viewport.get()] {
        ops.push(Op::Destroy { id: id(node) });
    }
    for node in [65_602, 65_900] {
        ops.push(Op::Remove {
            parent: id(0),
            child: id(node),
        });
        ops.push(Op::Destroy { id: id(node) });
    }
    apply(&mut native, ops).unwrap();
    native.render_pass();
    assert!(native.painted_bounds(id(65_901)).is_none());
    assert!(native.painted_bounds(id(MAIN_BUTTON)).is_some());
}

/// Pins the test platform's close paths: `VisualTestContext::simulate_close` only asks
/// the should-close handler (the window beside answers false: it asks its app instead,
/// mw-6b) and nothing closes, and removing a window fires `on_window_closed` for that
/// window alone while the platform still names it the active window.
#[gpui::test]
fn the_test_platform_closes_one_window_of_several(app: &mut TestAppContext) {
    let (mut main, mut beside) = opened(app);
    beside.activate();
    let beside_handle = handle(&mut beside);
    let closed: Rc<RefCell<Vec<gpui::WindowId>>> = Rc::default();
    let recorded = closed.clone();
    app.update(|cx| {
        cx.on_window_closed(move |_, window| recorded.borrow_mut().push(window))
            .detach();
    });

    assert!(!beside.cx.simulate_close());
    assert_eq!(app.windows().len(), 2);

    beside.cx.update(|window, _| window.remove_window());
    beside.cx.run_until_parked();
    assert_eq!(*closed.borrow(), [beside_handle.window_id()]);
    assert_eq!(app.windows(), vec![handle(&mut main)]);
    assert_eq!(app.update(|cx| cx.active_window()), Some(beside_handle));
    // Closing the key window makes no other window key.
    assert!(!is_active(&mut main));
    main.redraw();
    assert!(main.painted(MAIN_BUTTON).is_some());
}

/// Pins how the test platform routes an app-level action (a menu item's, as
/// `App::dispatch_action` sends it): to `App::active_window`, the key window. Once that
/// window is removed the platform still names it, so the next app-level action reaches
/// no window and is dropped.
#[gpui::test]
fn app_actions_go_to_the_key_window_until_it_closes(app: &mut TestAppContext) {
    use crate::app_menu::{self, CloseWindow, Recorded};
    app.update(|cx| app_menu::install(cx, "Notes", Rc::new(Recorded::default())))
        .unwrap();
    let (mut main, mut beside) = opened(app);
    main.redraw();
    beside.redraw();
    beside.activate();
    main.take_events();

    // Close Window reached the key window beside the main one, which asks its app
    // (mw-6b); the platform then closes it.
    app.update(|cx| cx.dispatch_action(&CloseWindow));
    app.run_until_parked();
    let asked: Vec<NodeId> = main
        .take_events()
        .into_iter()
        .filter(|event| event.kind == EventKind::RequestClose)
        .map(|event| event.node)
        .collect();
    assert_eq!(asked, [id(SECOND)]);
    beside.cx.update(|window, _| window.remove_window());
    app.run_until_parked();
    assert_eq!(app.windows(), vec![handle(&mut main)]);

    app.update(|cx| cx.dispatch_action(&CloseWindow));
    app.run_until_parked();
    assert_eq!(app.windows(), vec![handle(&mut main)]);

    main.activate();
    app.update(|cx| cx.dispatch_action(&CloseWindow));
    app.run_until_parked();
    assert!(app.windows().is_empty());
}

#[test]
fn headless_shows_the_stop_notice_through_the_main_window() {
    let mut native = crate::headless::Headless::new().unwrap();
    apply(&mut native, main_button()).unwrap();
    apply(&mut native, second_window()).unwrap();
    native.open_window(id(SECOND)).unwrap();
    let before = native.frames();

    native.select_window(id(SECOND)).unwrap();
    native.handle().show_stopped().unwrap();
    native.apply_pending().unwrap();
    native.select_window(id(0)).unwrap();
    // The main window was told to redraw with the notice and drew one frame for it.
    assert_eq!(native.frames(), before + 1);
    assert!(native.stop_notice().is_some());
}
