//! `Handle::set_color_scheme`: a session forces the app's appearance through its own lane,
//! the window's environment and readers follow it as they follow a system switch, and the
//! next session starts following the system again.
use super::{
    session_support::{Stage, first_batch},
    *,
};
use crate::application::environment::{NativeLocale, capture};
use crate::locale::Captured;
use gpui::WindowAppearance;
use tansy_core::ColorScheme;

/// The appearance every reader resolves with now.
fn effective(stage: &mut Stage) -> WindowAppearance {
    stage.cx.update(|_, cx| crate::appearance::effective(cx))
}

/// The scheme the running session's environment last published.
fn published(stage: &mut Stage) -> Option<ColorScheme> {
    stage.read(|surface| {
        surface
            .environment
            .as_ref()
            .expect("an open window samples")
            .state
            .published
            .color_scheme
    })
}

/// The revision the running session's environment last published.
fn revision(stage: &mut Stage) -> u64 {
    stage.read(|surface| {
        surface
            .environment
            .as_ref()
            .expect("an open window samples")
            .state
            .published
            .revision
    })
}

#[test]
fn a_forced_scheme_is_effective_at_once_and_published_after_the_sample_interval() -> TestResult {
    let mut stage = Stage::open()?;
    stage.handle().submit(first_batch())?;
    stage.park();
    assert_eq!(effective(&mut stage), WindowAppearance::Light);
    assert_eq!(published(&mut stage), Some(ColorScheme::Light));
    stage.handle().set_color_scheme(Some(ColorScheme::Dark));
    stage.park();
    assert_eq!(effective(&mut stage), WindowAppearance::Dark);
    // The usual 100 ms interval since the startup sample holds the publication back.
    assert_eq!(published(&mut stage), Some(ColorScheme::Light));
    stage.advance(100);
    assert_eq!(published(&mut stage), Some(ColorScheme::Dark));
    assert_eq!(
        stage.calls_of(1).last().map(String::as_str),
        Some("environment 640")
    );
    stage.handle().set_color_scheme(None);
    stage.advance(100);
    assert_eq!(effective(&mut stage), WindowAppearance::Light);
    assert_eq!(published(&mut stage), Some(ColorScheme::Light));
    Ok(())
}

#[test]
fn requests_coalesce_to_the_newest_and_a_repeat_publishes_nothing() -> TestResult {
    let mut stage = Stage::open()?;
    stage.handle().submit(first_batch())?;
    stage.park();
    let handle = stage.handle();
    handle.set_color_scheme(Some(ColorScheme::Dark));
    handle.set_color_scheme(None);
    handle.set_color_scheme(Some(ColorScheme::Light));
    stage.advance(100);
    assert_eq!(effective(&mut stage), WindowAppearance::Light);
    let before = revision(&mut stage);
    handle.set_color_scheme(Some(ColorScheme::Dark));
    stage.advance(100);
    let forced = revision(&mut stage);
    assert_eq!(forced, before + 1);
    handle.set_color_scheme(Some(ColorScheme::Dark));
    stage.advance(100);
    assert_eq!(revision(&mut stage), forced);
    Ok(())
}

#[test]
fn the_next_session_starts_following_the_system() -> TestResult {
    let mut stage = Stage::open()?;
    stage.handle().submit(first_batch())?;
    stage.park();
    let replaced = stage.handle();
    replaced.set_color_scheme(Some(ColorScheme::Dark));
    stage.park();
    assert_eq!(effective(&mut stage), WindowAppearance::Dark);
    assert_eq!(stage.replace(), 2);
    assert_eq!(effective(&mut stage), WindowAppearance::Light);
    let started = stage
        .shared
        .started
        .borrow()
        .last()
        .map(|started| started.environment.color_scheme);
    assert_eq!(started, Some(Some(ColorScheme::Light)));
    // The replaced session's handle forces nothing any more.
    replaced.set_color_scheme(Some(ColorScheme::Dark));
    stage.park();
    assert_eq!(effective(&mut stage), WindowAppearance::Light);
    // The new session forces its own, before its first commit too.
    stage.handle().set_color_scheme(Some(ColorScheme::Dark));
    stage.park();
    assert_eq!(effective(&mut stage), WindowAppearance::Dark);
    stage.handle().submit(first_batch())?;
    stage.park();
    stage.advance(100);
    assert_eq!(published(&mut stage), Some(ColorScheme::Dark));
    Ok(())
}

#[test]
fn a_refused_replacement_keeps_the_forced_scheme() -> TestResult {
    let mut stage = Stage::open()?;
    stage.handle().submit(first_batch())?;
    stage.park();
    stage.handle().set_color_scheme(Some(ColorScheme::Dark));
    stage.park();
    stage.cx.update(|window, _| window.set_scale_factor(0.0));
    stage.replace();
    assert_eq!(stage.running(), 1);
    assert_eq!(stage.shared.refused.borrow().len(), 1);
    assert_eq!(effective(&mut stage), WindowAppearance::Dark);
    Ok(())
}

#[test]
fn a_session_started_while_dark_is_forced_samples_dark_first() -> TestResult {
    let mut app = TestAppContext::single();
    app.update(|cx| crate::appearance::force(cx, Some(WindowAppearance::Dark)));
    let (view, cx) = app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    let (initial, expected) = cx.update(|window, cx| {
        view.update(cx, |surface, cx| {
            let expected = capture(
                id(0),
                window,
                WindowAppearance::Dark,
                crate::Titlebar::Standard,
                &std::sync::Arc::new(tansy_core::Locale::en_us()),
            );
            let initial = surface.install_environment(
                window,
                cx,
                Rc::new(|_| {}),
                Rc::new(|_| {}),
                crate::Titlebar::Standard,
                NativeLocale::fixed(Captured::en_us()),
            );
            (initial, expected)
        })
    });
    let initial = initial?;
    assert_eq!(initial.color_scheme, Some(ColorScheme::Dark));
    assert_eq!(initial, expected);
    Ok(())
}
