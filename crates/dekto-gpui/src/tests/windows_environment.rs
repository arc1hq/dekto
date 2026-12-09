//! Each window's environment and the key window (mw-7): a window a commit opens beside
//! the main window publishes its first sample under its own root as it opens, then
//! follows its own window with its own revisions; its delivery ends with its window and
//! with the session's; it shares the main window's locale and appearance; and
//! `window_key` follows key status between the session's windows.
use super::support::TestWindow;
use super::{batch, id};
use crate::application::environment::NativeLocale;
use crate::locale::Captured;
use dekto_core::{
    ColorScheme, EnvironmentSnapshot, Event, EventKind, Op, TitlebarHeight, TitlebarStyle,
    WindowExtent, WindowSpec, WindowTitlebar,
};
use gpui::{TestAppContext, px, size};
use std::{cell::RefCell, rc::Rc, sync::Arc, time::Duration};

/// The window root the tests open beside the main window's root `0`.
const BESIDE: u64 = 1;

/// Every snapshot the session's environment callback received, in order.
type Samples = Rc<RefCell<Vec<EnvironmentSnapshot>>>;

/// Opens window `root` with a 400 x 300 point content size and `titlebar`.
fn opening(root: u64, titlebar: WindowTitlebar) -> Op {
    let mut window = WindowSpec::new(
        WindowExtent::new(400.0).unwrap(),
        WindowExtent::new(300.0).unwrap(),
    );
    window.titlebar = titlebar;
    Op::OpenWindow {
        root: id(root),
        window,
    }
}

/// Opens the main window with its environment followed as a session's launch follows it,
/// recording every snapshot published after the initial one.
fn main_window(app: &mut TestAppContext) -> (TestWindow, Samples) {
    let mut main = TestWindow::open(app);
    let samples = Samples::default();
    let sink = samples.clone();
    let entity = main.entity.clone();
    main.cx
        .update(|window, cx| {
            entity.update(cx, |surface, cx| {
                surface.install_environment(
                    window,
                    cx,
                    Rc::new(move |snapshot| sink.borrow_mut().push(snapshot)),
                    Rc::new(|error| panic!("valid native sample: {error}")),
                    crate::Titlebar::Standard,
                    NativeLocale::fixed(Captured::en_us()),
                )
            })
        })
        .unwrap();
    (main, samples)
}

/// The root and revision of each snapshot published since the last call.
fn published(samples: &Samples) -> Vec<(u64, u64)> {
    samples
        .take()
        .iter()
        .map(|snapshot| (snapshot.root.get(), snapshot.revision))
        .collect()
}

/// Lets the environment interval run out, so a trailing sample publishes.
fn interval(window: &mut TestWindow) {
    window
        .cx
        .background_executor
        .advance_clock(Duration::from_millis(100));
    window.cx.run_until_parked();
}

/// The `window_key` events posted since the last call, by root.
fn keyed(window: &TestWindow) -> Vec<u64> {
    window
        .take_events()
        .iter()
        .filter(|event| event.kind == EventKind::WindowKey)
        .map(|event| event.node.get())
        .collect()
}

#[gpui::test]
fn a_window_publishes_its_first_sample_under_its_root_once_its_open_applied(
    app: &mut TestAppContext,
) {
    let (mut main, samples) = main_window(app);
    let entity = main.entity.clone();
    let ops = vec![opening(BESIDE, WindowTitlebar::Standard)];
    main.cx
        .update(|_, cx| entity.update(cx, |surface, cx| surface.apply(batch(ops), cx)))
        .unwrap();
    // The commit's update applied the open; the platform window is not open yet.
    assert!(published(&samples).is_empty());

    main.cx.cx.update(|cx| crate::windows::settle(&entity, cx));
    let first = samples.borrow().clone();
    assert_eq!(published(&samples), [(BESIDE, 0)]);
    assert_eq!(first[0].window.width.to_bits(), 400.0_f64.to_bits());
    assert_eq!(first[0].window.height.to_bits(), 300.0_f64.to_bits());
    assert_eq!(first[0].titlebar, dekto_core::Titlebar::default());
}

#[gpui::test]
fn each_window_counts_its_own_revisions(app: &mut TestAppContext) {
    let (mut main, samples) = main_window(app);
    main.commit(vec![opening(BESIDE, WindowTitlebar::Standard)])
        .unwrap();
    let mut beside = main.beside(BESIDE);
    assert_eq!(published(&samples), [(BESIDE, 0)]);

    beside.cx.simulate_resize(size(px(500.0), px(300.0)));
    interval(&mut beside);
    assert_eq!(published(&samples), [(BESIDE, 1)]);

    main.cx.simulate_resize(size(px(700.0), px(500.0)));
    interval(&mut main);
    assert_eq!(published(&samples), [(0, 1)]);

    beside.cx.simulate_resize(size(px(600.0), px(300.0)));
    interval(&mut beside);
    let resized = samples.borrow().clone();
    assert_eq!(published(&samples), [(BESIDE, 2)]);
    assert_eq!(resized[0].window.width.to_bits(), 600.0_f64.to_bits());
}

#[gpui::test]
fn a_transparent_titlebar_window_samples_its_own_titlebar(app: &mut TestAppContext) {
    let (mut main, samples) = main_window(app);
    let transparent = WindowTitlebar::Transparent {
        height: TitlebarHeight::new(52.0).unwrap(),
    };
    main.commit(vec![opening(BESIDE, transparent)]).unwrap();
    let first = samples.take();
    assert_eq!(first.len(), 1);
    assert_eq!(first[0].titlebar.style, TitlebarStyle::Transparent);
    assert_eq!(first[0].titlebar.height.to_bits(), 52.0_f64.to_bits());
}

#[gpui::test]
fn a_window_s_delivery_ends_with_its_window(app: &mut TestAppContext) {
    let (mut main, samples) = main_window(app);
    main.commit(vec![opening(BESIDE, WindowTitlebar::Standard)])
        .unwrap();
    let beside = main.beside(BESIDE);
    published(&samples);
    // A trailing sample is due when the window closes.
    beside.cx.simulate_resize(size(px(500.0), px(300.0)));
    beside.cx.run_until_parked();
    drop(beside);

    main.commit(vec![Op::CloseWindow { root: id(BESIDE) }])
        .unwrap();
    interval(&mut main);
    assert!(published(&samples).is_empty());
}

#[gpui::test]
fn a_window_s_delivery_ends_with_its_session_s(app: &mut TestAppContext) {
    let (mut main, samples) = main_window(app);
    main.commit(vec![opening(BESIDE, WindowTitlebar::Standard)])
        .unwrap();
    let mut beside = main.beside(BESIDE);
    published(&samples);

    // A rejected batch fails the session, which ends the main window's delivery.
    assert!(main.commit(vec![Op::Destroy { id: id(99_999) }]).is_err());
    beside.cx.simulate_resize(size(px(500.0), px(300.0)));
    interval(&mut beside);
    assert!(published(&samples).is_empty());
    assert!(beside.read(|surface| surface.environment.is_none()));
}

#[gpui::test]
fn a_locale_change_publishes_in_every_window(app: &mut TestAppContext) {
    let (mut main, samples) = main_window(app);
    main.commit(vec![opening(BESIDE, WindowTitlebar::Standard)])
        .unwrap();
    published(&samples);

    let mut locale = dekto_core::Locale::en_us();
    locale.first_weekday = 2;
    let locale = Arc::new(locale);
    let captured = Captured {
        locale: locale.clone(),
        fallback: None,
    };
    let entity = main.entity.clone();
    main.cx
        .update(|_, cx| entity.update(cx, |surface, cx| surface.locale_changed(captured, cx)));
    main.cx.run_until_parked();
    let changed = samples.borrow().clone();
    assert_eq!(published(&samples), [(0, 1), (BESIDE, 1)]);
    assert!(changed.iter().all(|snapshot| snapshot.locale == locale));
}

/// A window opens with the locale its main window publishes now, not a fresh capture.
#[gpui::test]
fn a_window_opens_with_the_main_window_s_locale(app: &mut TestAppContext) {
    let (mut main, samples) = main_window(app);
    let mut locale = dekto_core::Locale::en_us();
    locale.first_weekday = 2;
    let locale = Arc::new(locale);
    let captured = Captured {
        locale: locale.clone(),
        fallback: None,
    };
    let entity = main.entity.clone();
    main.cx
        .update(|_, cx| entity.update(cx, |surface, cx| surface.locale_changed(captured, cx)));
    main.cx.run_until_parked();
    published(&samples);

    main.commit(vec![opening(BESIDE, WindowTitlebar::Standard)])
        .unwrap();
    let first = samples.take();
    assert_eq!(first.len(), 1);
    assert_eq!(first[0].locale, locale);
}

#[gpui::test]
fn a_forced_appearance_publishes_in_every_window(app: &mut TestAppContext) {
    let (mut main, samples) = main_window(app);
    main.commit(vec![opening(BESIDE, WindowTitlebar::Standard)])
        .unwrap();
    let first = samples.take();
    let forced = match first[0].color_scheme {
        Some(ColorScheme::Dark) => ColorScheme::Light,
        _ => ColorScheme::Dark,
    };

    let handle = main
        .cx
        .update(|window, _| window.window_handle().downcast().unwrap());
    main.cx
        .cx
        .update(|cx| crate::appearance::apply(handle, Some(forced), cx));
    interval(&mut main);
    let schemes: Vec<_> = samples
        .take()
        .iter()
        .map(|snapshot| (snapshot.root.get(), snapshot.color_scheme))
        .collect();
    assert_eq!(schemes, [(0, Some(forced)), (BESIDE, Some(forced))]);
}

/// `window_key` names the window key status moved to, only when it moved between two
/// of the session's windows: never for a window that was key already, so not when the
/// app comes back from another app. A window counts as key from its open, as JS counts
/// it, so the main window becoming key again is announced even though the window beside
/// never became key (the test platform opens windows inactive, as a background app's).
#[gpui::test]
fn window_key_follows_key_status_between_the_session_s_windows(app: &mut TestAppContext) {
    let mut main = TestWindow::open(app);
    main.commit(vec![opening(BESIDE, WindowTitlebar::Standard)])
        .unwrap();
    let mut beside = main.beside(BESIDE);
    main.cx.deactivate_window();
    main.activate();
    assert_eq!(keyed(&main), [0]);
    main.cx.deactivate_window();
    main.activate();
    assert!(keyed(&main).is_empty());

    beside.activate();
    assert_eq!(keyed(&main), [BESIDE]);
    beside.activate();
    beside.cx.deactivate_window();
    beside.activate();
    assert!(keyed(&main).is_empty());

    main.activate();
    assert_eq!(keyed(&main), [0]);
}

/// When the key window closes, the window that becomes key next is announced, the main
/// window included.
#[gpui::test]
fn window_key_announces_the_window_key_after_the_key_window_closes(app: &mut TestAppContext) {
    let mut main = TestWindow::open(app);
    main.commit(vec![opening(BESIDE, WindowTitlebar::Standard)])
        .unwrap();
    let mut beside = main.beside(BESIDE);
    // Key from its open, so its becoming key is no news.
    beside.activate();
    assert!(keyed(&main).is_empty());
    drop(beside);

    main.commit(vec![Op::CloseWindow { root: id(BESIDE) }])
        .unwrap();
    main.activate();
    assert_eq!(keyed(&main), [0]);
}

#[gpui::test]
fn a_failed_session_announces_no_key_window(app: &mut TestAppContext) {
    let mut main = TestWindow::open(app);
    main.commit(vec![opening(BESIDE, WindowTitlebar::Standard)])
        .unwrap();
    let mut beside = main.beside(BESIDE);
    assert!(main.commit(vec![Op::Destroy { id: id(99_999) }]).is_err());

    beside.activate();
    let events: Vec<Event> = main.take_events();
    assert!(
        events
            .iter()
            .all(|event| event.kind != EventKind::WindowKey),
        "{events:?}"
    );
}

/// A replacing session's first commit opens its windows after the main window took the
/// new session's delivery (§3.4a), so a window it opens publishes to the new session.
#[test]
fn a_window_a_replacing_session_opens_publishes_to_that_session() {
    let mut stage = super::session_support::Stage::open().unwrap();
    stage.commit(super::session_support::first_batch().ops);
    let next = stage.replace();
    stage.commit(vec![opening(BESIDE, WindowTitlebar::Standard)]);
    let opened = |session| {
        stage
            .calls_of(session)
            .into_iter()
            .filter(|call| call == "environment 400")
            .count()
    };
    assert_eq!(opened(1), 0);
    assert_eq!(opened(next), 1);
}
