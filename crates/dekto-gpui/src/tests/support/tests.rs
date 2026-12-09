//! The multi-window harness (mw-4): a second surface on one session, activation of a
//! chosen window and input to a chosen window, through `TestWindow` and `Headless`.
//! The last tests pin what GPUI's test platform does with several windows, which the
//! on-screen checks plan around.
use super::super::fixtures::{append, sized, view};
use super::super::{apply, batch, id};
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
        focusable: true,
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
/// No renderer takes these at this stage, so they go to the session's tree alone.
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

/// The main window with [`main_button`] committed and [`second_window`] in the tree and the window beside it on root
/// [`SECOND`], before any input.
fn opened(app: &mut TestAppContext) -> (TestWindow, TestWindow) {
    let mut main = TestWindow::open(app);
    main.commit(main_button()).unwrap();
    main.update(|_, tree| {
        tree.apply(batch(second_window())).unwrap();
    });
    let beside = main.open_beside(SECOND);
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
    native.apply_to_tree(second_window()).unwrap();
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
    native.apply_to_tree(second_window()).unwrap();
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
    native.apply_to_tree(second_window()).unwrap();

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

/// Pins the test platform's close paths: `VisualTestContext::simulate_close` only asks
/// the should-close handler (none is installed, so it answers false and nothing
/// closes), and removing a window fires `on_window_closed` for that window alone while
/// the platform still names it the active window.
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

    app.update(|cx| cx.dispatch_action(&CloseWindow));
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
    native.apply_to_tree(second_window()).unwrap();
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
