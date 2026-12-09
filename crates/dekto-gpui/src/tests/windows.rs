//! Opening and closing platform windows (mw-6a): a commit that opens a window opens it
//! after the commit's update, at its declared size and cascaded from the key window,
//! with the commit's content in its first frame; a commit that closes one removes it and
//! drops its surface; a window the platform closes by itself is forgotten; only the main
//! window's close quits; the command loop yields after a commit that opened a window;
//! and a replacing session's first commit opens its windows after the main window drew.
use super::fixtures::{append, sized, view};
use super::support::{TestWindow, bounds};
use super::{batch, id, quits};
use dekto_core::{Op, Props, WindowExtent, WindowSpec, WindowTitlebar};
use gpui::{TestAppContext, point, px, size};
use std::rc::Rc;

/// The window root the tests open beside the main window's root `0`.
pub(super) const SECOND: u64 = 1;
/// A 60 x 30 box under [`SECOND`].
pub(super) const SECOND_BOX: u64 = 65_537;

/// A window spec of every wire default and a 480 x 360 point content size.
pub(super) fn spec() -> WindowSpec {
    WindowSpec::new(
        WindowExtent::new(480.0).unwrap(),
        WindowExtent::new(360.0).unwrap(),
    )
}

/// Opens window `root` with [`spec`].
fn open(root: u64) -> Op {
    Op::OpenWindow {
        root: id(root),
        window: spec(),
    }
}

/// Window [`SECOND`] opened with [`SECOND_BOX`] in it.
pub(super) fn second_window() -> Vec<Op> {
    vec![
        open(SECOND),
        view(
            SECOND_BOX,
            Props {
                style: sized(60.0, 30.0).into(),
                ..Props::default()
            },
        ),
        append(SECOND, SECOND_BOX),
    ]
}

/// Empties window [`SECOND`] of [`SECOND_BOX`] and closes it.
pub(super) fn close_second() -> Vec<Op> {
    vec![
        Op::Remove {
            parent: id(SECOND),
            child: id(SECOND_BOX),
        },
        Op::Destroy { id: id(SECOND_BOX) },
        Op::CloseWindow { root: id(SECOND) },
    ]
}

pub(super) fn windows(app: &mut TestAppContext) -> usize {
    app.windows().len()
}

/// The roots of the windows the session of `main` has open beside it.
pub(super) fn registered(main: &mut TestWindow) -> Vec<u64> {
    main.read_with(|surface, cx| {
        let core = surface.core.read(cx);
        core.windows
            .iter()
            .map(|window| window.root.get())
            .collect()
    })
}

#[gpui::test]
fn a_commit_that_opens_a_window_shows_its_content_in_the_window_s_first_frame(
    app: &mut TestAppContext,
) {
    let mut main = TestWindow::open(app);
    assert_eq!(windows(app), 1);

    main.commit(second_window()).unwrap();
    assert_eq!(windows(app), 2);
    assert_eq!(registered(&mut main), [SECOND]);
    let mut beside = main.beside(SECOND);
    // Opening drew the window once, with the content: no later frame was needed.
    assert_eq!(beside.read(|surface| surface.renderer.frames()), 1);
    assert_eq!(
        beside.painted(SECOND_BOX),
        Some(bounds(0.0, 0.0, 60.0, 30.0))
    );
    assert_eq!(main.painted(SECOND_BOX), None);
}

#[gpui::test]
fn a_window_opens_at_its_declared_size_cascaded_from_the_key_window(app: &mut TestAppContext) {
    let mut main = TestWindow::open(app);
    let origin = main.cx.update(|window, _| window.bounds().origin);

    main.commit(second_window()).unwrap();
    let mut beside = main.beside(SECOND);
    let opened = beside.cx.update(|window, _| window.bounds());
    assert_eq!(opened.size, size(px(480.0), px(360.0)));
    assert_eq!(opened.origin, origin + point(px(22.0), px(22.0)));
}

/// A window cascades from the key window, not always from the main one: one opened
/// while the window beside is key sits right of and below that window.
#[gpui::test]
fn a_window_opened_while_another_window_is_key_cascades_from_that_window(app: &mut TestAppContext) {
    let mut main = TestWindow::open(app);
    main.commit(second_window()).unwrap();
    let mut beside = main.beside(SECOND);
    beside.activate();
    let key = beside.cx.update(|window, _| window.bounds().origin);

    main.commit(vec![open(SECOND + 1)]).unwrap();
    let mut third = main.beside(SECOND + 1);
    let opened = third.cx.update(|window, _| window.bounds().origin);
    assert_eq!(opened, key + point(px(22.0), px(22.0)));
}

/// A window a commit opens and closes again never reaches the platform: the core reports
/// no change for it, and its share of the commit only replies through the main window.
#[gpui::test]
fn a_window_opened_and_closed_in_one_commit_never_opens(app: &mut TestAppContext) {
    let mut main = TestWindow::open(app);
    let mut ops = second_window();
    ops.extend(close_second());
    main.commit(ops).unwrap();
    main.cx.run_until_parked();
    assert_eq!(windows(app), 1);
    assert!(registered(&mut main).is_empty());

    // Its root is spent; the next window opens as usual.
    main.commit(vec![open(SECOND + 1)]).unwrap();
    assert_eq!(windows(app), 2);
    assert_eq!(registered(&mut main), [SECOND + 1]);
}

#[gpui::test]
fn a_window_is_titled_by_its_declaration_else_by_the_app(app: &mut TestAppContext) {
    use crate::app_menu::{self, Recorded};
    let effects = Rc::new(Recorded::default());
    app.update(|cx| app_menu::install(cx, "Notes", effects.clone()))
        .unwrap();
    let mut main = TestWindow::open(app).parking();
    let titles = || -> Vec<String> {
        effects
            .window_declarations
            .borrow_mut()
            .drain(..)
            .map(|declaration| declaration.title)
            .collect()
    };
    titles();

    main.commit(second_window()).unwrap();
    assert_eq!(titles(), ["Notes"]);

    // A later declaration retitles the window; the main window keeps its own title.
    let title = |title: Option<&str>| Op::Window {
        root: id(SECOND),
        title: title.map(Into::into),
        edited: false,
    };
    main.commit(vec![title(Some("Settings"))]).unwrap();
    assert!(titles().ends_with(&["Settings".to_owned()]));
    main.commit(vec![title(None)]).unwrap();
    assert!(titles().ends_with(&["Notes".to_owned()]));
}

#[gpui::test]
fn a_commit_that_closes_a_window_removes_it_and_drops_its_surface(app: &mut TestAppContext) {
    let mut main = TestWindow::open(app);
    main.commit(second_window()).unwrap();
    let beside = main.beside(SECOND);
    let surface = beside.entity.downgrade();
    drop(beside);

    main.commit(close_second()).unwrap();
    main.cx.run_until_parked();
    assert_eq!(windows(app), 1);
    assert!(registered(&mut main).is_empty());
    assert!(surface.upgrade().is_none());
}

#[gpui::test]
fn a_window_the_platform_closes_by_itself_is_forgotten_by_its_session(app: &mut TestAppContext) {
    let mut main = TestWindow::open(app);
    main.commit(second_window()).unwrap();
    let mut beside = main.beside(SECOND);

    beside.cx.update(|window, _| window.remove_window());
    drop(beside);
    // The surface is released at the end of the next update, and forgotten after it.
    app.update(|_| {});
    app.run_until_parked();
    assert_eq!(windows(app), 1);
    assert!(registered(&mut main).is_empty());

    // The session keeps the root open with no window to draw it; its close still applies.
    main.commit(close_second()).unwrap();
    assert_eq!(windows(app), 1);
}

#[gpui::test]
fn closing_a_window_beside_never_quits_and_closing_the_main_window_does(app: &mut TestAppContext) {
    let mut main = TestWindow::open(app);
    let (exit, log) = quits();
    let (_, receiver) = async_channel::bounded(1);
    let handle = main
        .cx
        .update(|window, _| window.window_handle().window_id());
    app.update(|cx| {
        crate::application::close_on_window_exit(
            cx,
            handle,
            crate::session::Submissions::of(receiver),
            exit,
        );
    });
    main.commit(second_window()).unwrap();
    let mut beside = main.beside(SECOND);

    beside.cx.update(|window, _| window.remove_window());
    app.run_until_parked();
    assert!(log.borrow().is_empty());

    main.cx.update(|window, _| window.remove_window());
    app.run_until_parked();
    assert_eq!(*log.borrow(), ["quit"]);
}

/// One main-thread turn opens at most one commit's windows: the command loop yields
/// after each commit that opened one, so other work runs between them.
#[gpui::test]
fn the_command_loop_yields_after_each_commit_that_opens_a_window(cx: &mut TestAppContext) {
    use super::OpenActive;
    let opens = u64::try_from(dekto_core::MAX_WINDOWS - 1).unwrap();
    let window = cx.add_active_window(|window, cx| super::surface(Rc::new(|_| {}), window, cx));
    let (sender, receiver) = async_channel::bounded(crate::session::QUEUED_COMMANDS);
    for root in 1..=opens {
        sender
            .try_send(crate::Command::Commit(batch(vec![open(root)])))
            .unwrap();
    }
    let (wake, woken) = async_channel::bounded::<()>(1);
    let commits = Rc::new(std::cell::Cell::new(0_u64));
    let counted = commits.clone();
    let ran_after = Rc::new(std::cell::Cell::new(None));
    let ran = ran_after.clone();
    let seen = commits.clone();
    cx.update(|cx| {
        let alerts = crate::prompt::Controller::install(
            cx,
            window,
            id(0),
            crate::prompt::native(),
            Rc::new(|_, _| unreachable!("no alert is submitted")),
        );
        cx.spawn(async move |_| {
            woken.recv().await.unwrap();
            ran.set(Some(seen.get()));
        })
        .detach();
        super::support::receive_commands(
            cx,
            window,
            crate::session::Submissions::of(receiver),
            alerts,
            Box::new(|error| panic!("{error}")),
            Some(Box::new(move |_| {
                counted.set(counted.get() + 1);
                if counted.get() == 1 {
                    wake.try_send(()).unwrap();
                }
            })),
        )
        .detach();
    });
    cx.run_until_parked();
    assert_eq!(commits.get(), opens);
    assert_eq!(cx.windows().len(), dekto_core::MAX_WINDOWS);
    let ran_after = ran_after.get().expect("the other work ran");
    assert!(
        ran_after < opens,
        "ran after {ran_after} of {opens} commits"
    );
}

#[test]
fn a_window_s_options_carry_its_spec() {
    let at = bounds(10.0, 20.0, 480.0, 360.0);
    let mut spec = spec();
    let options = crate::windows::window_options(&spec, "Settings".into(), at);
    assert_eq!(
        options.window_bounds,
        Some(gpui::WindowBounds::Windowed(at))
    );
    assert!(options.is_resizable);
    assert_eq!(options.window_min_size, None);
    let titlebar = options.titlebar.unwrap();
    assert_eq!(titlebar.title.as_deref(), Some("Settings"));
    assert!(!titlebar.appears_transparent);

    spec.resizable = false;
    spec.min_width = Some(WindowExtent::new(300.0).unwrap());
    spec.titlebar = WindowTitlebar::Transparent {
        height: dekto_core::TitlebarHeight::new(52.0).unwrap(),
    };
    let options = crate::windows::window_options(&spec, "Settings".into(), at);
    assert!(!options.is_resizable);
    assert_eq!(options.window_min_size, Some(size(px(300.0), px(0.0))));
    assert!(options.titlebar.unwrap().appears_transparent);
    assert!(options.app_owns_titlebar_drag);
}

#[test]
fn a_window_cascades_from_the_key_window_or_is_centred_without_one() {
    let content = size(px(480.0), px(360.0));
    assert_eq!(
        crate::windows::cascade(Some(point(px(100.0), px(50.0))), content),
        Some(bounds(122.0, 72.0, 480.0, 360.0))
    );
    assert_eq!(crate::windows::cascade(None, content), None);
}

/// A renderer derives and indexes only its own root's subtree: the main window's never
/// indexes a list in a window beside it.
#[test]
fn a_renderer_indexes_only_the_lists_under_its_own_root() {
    let mut tree = dekto_core::Tree::default();
    tree.add_root(id(0)).unwrap();
    tree.apply(batch(vec![open(SECOND)])).unwrap();
    let list = crate::shapes::list(20, id(SECOND), 200).unwrap();
    for list_batch in list.batches {
        tree.apply(list_batch).unwrap();
    }
    let main = crate::retained::Renderer::new(&tree, id(0));
    assert!(!main.has_list_index(list.viewport));
    let window = crate::retained::Renderer::new(&tree, id(SECOND));
    assert!(window.has_list_index(list.viewport));
}

/// A replacing session's first commit is shown by the held session's own path, inside
/// the main window's update; the windows it opens open after that update, on the new
/// session (§3.4a).
#[test]
fn a_replacing_session_s_first_commit_opens_its_windows_after_the_main_window_drew() {
    let mut stage = super::session_support::Stage::open().unwrap();
    stage.commit(super::session_support::first_batch().ops);
    stage.replace();
    assert!(stage.held().is_some());

    stage.commit(second_window());
    assert!(stage.held().is_none());
    assert_eq!(stage.cx.cx.windows().len(), 2);
    let main = stage.surface();
    let (session, opened) = stage.cx.update(|_, cx| {
        let core = &main.read(cx).core;
        let opened = core.read(cx).windows.surface(id(SECOND)).unwrap();
        (core.entity_id(), opened.read(cx).core.entity_id())
    });
    assert_eq!(opened, session);
    assert!(stage.read(|surface| surface.renderer.frames()) > 0);
}

/// A Stepper held in a window that a commit closes is let go without reading a node the
/// commit destroyed: the closed window's renderer never saw that commit.
#[gpui::test]
fn a_commit_that_closes_a_window_mid_stepper_hold_lets_the_hold_go(app: &mut TestAppContext) {
    let mut props = dekto_core::StepperProps {
        value_change: true,
        ..Default::default()
    };
    *props.props.style = sized(20.0, 26.0);
    let mut main = TestWindow::open(app);
    main.commit(vec![
        open(SECOND),
        Op::Create {
            id: id(SECOND_BOX),
            kind: dekto_core::Kind::Stepper(Box::new(props)),
        },
        append(SECOND, SECOND_BOX),
    ])
    .unwrap();
    let mut beside = main.beside(SECOND);
    beside.activate();
    beside.press((10.0, 5.0));
    assert!(beside.read(|surface| surface.renderer.stepper_deadline().is_some()));
    let surface = beside.entity.downgrade();
    drop(beside);

    main.commit(close_second()).unwrap();
    main.cx.run_until_parked();
    assert_eq!(windows(app), 1);
    assert!(surface.upgrade().is_none());
}
