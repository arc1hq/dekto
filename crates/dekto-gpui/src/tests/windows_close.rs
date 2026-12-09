//! Closing a window beside the main one by hand (mw-6b): its close button (the platform's
//! should-close question) and Close Window ask the app to close it with `request_close`
//! on its root while the session runs JS, and do nothing for a window that opened not
//! closable, whose close button is off; once the session failed or stopped, they close it
//! natively. The stop notice is drawn on every window, and a window the platform cannot
//! open is reported and its app asked to close it.
//!
//! The test platform's close only asks the should-close handler and returns its answer
//! (`VisualTestContext::simulate_close`), and an app-level action reaches the key window
//! (mw-4). The real close button, Cmd-W's route through `AppKit` and which window `AppKit`
//! keys after a close are on-screen checks.
use super::id;
use super::support::TestWindow;
use super::windows::{SECOND, close_second, registered, second_window, spec, windows};
use crate::RenderDiagnostic;
use crate::app_menu::{self, CloseWindow, Recorded};
use dekto_core::{EventKind, NodeId, Op, WindowSpec};
use gpui::{App, TestAppContext, WindowId, WindowOptions};
use std::{cell::RefCell, rc::Rc};

/// Window [`SECOND`] opened with `spec` and nothing in it.
fn open_with(spec: WindowSpec) -> Vec<Op> {
    vec![Op::OpenWindow {
        root: id(SECOND),
        window: spec,
    }]
}

/// The roots the session was asked to close, in order, from the events taken now.
fn close_requests(window: &TestWindow) -> Vec<NodeId> {
    window
        .take_events()
        .into_iter()
        .filter(|event| event.kind == EventKind::RequestClose)
        .map(|event| event.node)
        .collect()
}

/// The app's menu installed, so every window registers its Window menu items.
fn with_menu(app: &mut TestAppContext) {
    app.update(|cx| app_menu::install(cx, "Notes", Rc::new(Recorded::default())))
        .unwrap();
}

/// Sends Close Window as its menu item does, to the key window, and settles.
fn close_window(app: &mut TestAppContext) {
    app.update(|cx| cx.dispatch_action(&CloseWindow));
    app.run_until_parked();
}

/// Records every close-button state the session's windows apply, by window, from the
/// windows opened after this on.
fn record_close_buttons(main: &mut TestWindow) -> Rc<RefCell<Vec<(WindowId, bool)>>> {
    let applied: Rc<RefCell<Vec<(WindowId, bool)>>> = Rc::default();
    let recorded = applied.clone();
    main.handler(move |surface, _, _| {
        surface.close_button_effect = Rc::new(move |window, enabled| {
            recorded
                .borrow_mut()
                .push((window.window_handle().window_id(), enabled));
        });
    });
    applied
}

fn window_id(window: &mut TestWindow) -> WindowId {
    window
        .cx
        .update(|window, _| window.window_handle().window_id())
}

fn stop(main: &mut TestWindow) {
    main.handler(|surface, _, cx| surface.show_stopped(cx));
    main.cx.run_until_parked();
}

#[gpui::test]
fn the_close_button_of_a_window_beside_asks_the_app_and_keeps_the_window(app: &mut TestAppContext) {
    let mut main = TestWindow::open(app);
    main.commit(second_window()).unwrap();
    let mut beside = main.beside(SECOND);
    main.cx.run_until_parked();
    main.take_events();

    assert!(!beside.cx.simulate_close(), "the window stays open");
    main.cx.run_until_parked();
    assert_eq!(close_requests(&main), [id(SECOND)]);
    assert_eq!(windows(app), 2);
    assert_eq!(registered(&mut main), [SECOND]);

    // The app closes it by a commit, as its handler unmounts the window.
    main.commit(close_second()).unwrap();
    main.cx.run_until_parked();
    assert_eq!(windows(app), 1);
}

#[gpui::test]
fn close_window_in_a_window_beside_asks_the_app_and_keeps_the_window(app: &mut TestAppContext) {
    with_menu(app);
    let mut main = TestWindow::open(app);
    main.commit(second_window()).unwrap();
    let mut beside = main.beside(SECOND);
    beside.activate();
    main.take_events();

    close_window(app);
    assert_eq!(close_requests(&main), [id(SECOND)]);
    assert_eq!(windows(app), 2);
}

#[gpui::test]
fn a_window_opened_not_closable_has_its_close_button_off_and_ignores_every_close(
    app: &mut TestAppContext,
) {
    with_menu(app);
    let mut main = TestWindow::open(app);
    let buttons = record_close_buttons(&mut main);
    main.commit(open_with(WindowSpec {
        closable: false,
        ..spec()
    }))
    .unwrap();
    let mut beside = main.beside(SECOND);
    let beside_id = window_id(&mut beside);
    assert_eq!(*buttons.borrow(), [(beside_id, false)]);
    beside.activate();
    main.take_events();

    assert!(!beside.cx.simulate_close());
    close_window(app);
    assert_eq!(close_requests(&main), []);
    assert_eq!(windows(app), 2);
}

#[gpui::test]
fn once_the_session_stopped_a_window_beside_closes_natively(app: &mut TestAppContext) {
    with_menu(app);
    let mut main = TestWindow::open(app);
    let buttons = record_close_buttons(&mut main);
    main.commit(open_with(WindowSpec {
        closable: false,
        ..spec()
    }))
    .unwrap();
    let mut beside = main.beside(SECOND);
    let beside_id = window_id(&mut beside);
    main.take_events();

    stop(&mut main);
    // No JS will answer, so even a window that opened not closable can be closed now.
    assert_eq!(buttons.borrow().last(), Some(&(beside_id, true)));
    assert!(beside.cx.simulate_close());
    beside.activate();
    close_window(app);
    assert_eq!(windows(app), 1);
    assert_eq!(close_requests(&main), []);
}

/// A failed session (a rejected batch) runs no more JS either, before any stop notice.
#[gpui::test]
fn once_the_session_failed_a_window_beside_closes_natively(app: &mut TestAppContext) {
    let mut main = TestWindow::open(app);
    main.commit(second_window()).unwrap();
    let mut beside = main.beside(SECOND);
    main.take_events();

    main.commit(vec![Op::Destroy { id: id(70_000) }])
        .unwrap_err();
    assert!(beside.cx.simulate_close());
    main.cx.run_until_parked();
    assert_eq!(close_requests(&main), []);
}

#[gpui::test]
fn the_stop_notice_is_drawn_on_every_window_of_the_session(app: &mut TestAppContext) {
    let mut main = TestWindow::open(app);
    main.commit(second_window()).unwrap();
    let mut beside = main.beside(SECOND);
    let frames = beside.read(|surface| surface.renderer.frames());
    assert_eq!(beside.cx.debug_bounds(crate::stopped::NOTICE), None);

    stop(&mut main);
    // Told to redraw, the window beside drew one frame, with the notice.
    assert_eq!(beside.read(|surface| surface.renderer.frames()), frames + 1);
    assert!(beside.cx.debug_bounds(crate::stopped::NOTICE).is_some());
}

/// Stands in for a platform that cannot open a window.
fn refuse(_: WindowOptions, _: crate::windows::Build<'_>, _: &mut App) -> bool {
    false
}

#[gpui::test]
fn a_window_the_platform_cannot_open_is_reported_and_its_app_asked_to_close_it(
    app: &mut TestAppContext,
) {
    let mut main = TestWindow::open(app);
    let diagnostics: Rc<RefCell<Vec<RenderDiagnostic>>> = Rc::default();
    let recorded = diagnostics.clone();
    let core = main.read(|surface| surface.core.clone());
    main.cx.update(|_, cx| {
        core.update(cx, |core, _| {
            core.windows.opener = refuse;
            core.diagnostic = Rc::new(move |diagnostic| recorded.borrow_mut().push(diagnostic));
        });
    });

    main.commit(second_window()).unwrap();
    main.cx.run_until_parked();
    assert_eq!(windows(app), 1);
    assert!(registered(&mut main).is_empty());
    assert_eq!(
        *diagnostics.borrow(),
        [RenderDiagnostic::WindowOpen { root: id(SECOND) }]
    );
    assert_eq!(close_requests(&main), [id(SECOND)]);

    // The session goes on: the app's close applies, and the next window opens.
    main.commit(close_second()).unwrap();
    main.cx.update(|_, cx| {
        core.update(cx, |core, _| {
            core.windows.opener = crate::windows::SessionWindows::default().opener;
        });
    });
    main.commit(vec![Op::OpenWindow {
        root: id(SECOND + 1),
        window: spec(),
    }])
    .unwrap();
    assert_eq!(windows(app), 2);
    assert_eq!(diagnostics.borrow().len(), 1);
}

/// The diagnostic names the root and says what happens next.
#[test]
fn the_window_open_diagnostic_names_its_root() {
    assert_eq!(
        RenderDiagnostic::WindowOpen { root: id(SECOND) }.to_string(),
        "window 1 could not open; asking the app to close it"
    );
}
