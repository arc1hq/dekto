//! `Handle::set_color_scheme`: a session forces the app's appearance through its own lane,
//! the window's environment and readers follow it as they follow a system switch, and the
//! next session starts following the system again, while the frame it waits behind keeps the
//! look it was drawn in (hue-15).
use super::{
    session_support::{Stage, first_batch},
    *,
};
use crate::appearance::Forced;
use crate::application::environment::{NativeLocale, capture};
use crate::locale::Captured;
use crate::selection_colors::{SelectionColors, TestReader};
use dekto_core::ColorScheme;
use gpui::WindowAppearance;
use std::cell::{Cell, RefCell};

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

/// Counts the turns in which the platform was told another appearance.
type Told = Rc<Cell<u32>>;

/// A stage whose shown session has committed and forces `scheme`, with a count from then on.
fn forcing(scheme: Option<ColorScheme>) -> Result<(Stage, Told), Box<dyn Error>> {
    let mut stage = Stage::open()?;
    stage.handle().submit(first_batch())?;
    stage.handle().set_color_scheme(scheme);
    stage.park();
    let told = Told::default();
    let count = told.clone();
    stage.cx.update(|_, cx| {
        cx.observe_global::<Forced>(move |_| count.set(count.get() + 1))
            .detach();
    });
    Ok((stage, told))
}

/// The scheme the running session was told it starts in.
fn started(stage: &Stage) -> Option<ColorScheme> {
    let started = stage.shared.started.borrow();
    started.last().expect("a session").environment.color_scheme
}

#[test]
fn the_held_frame_keeps_its_look_and_the_next_session_starts_following_the_system() -> TestResult {
    let (mut stage, _) = forcing(Some(ColorScheme::Dark))?;
    let replaced = stage.handle();
    assert_eq!(effective(&mut stage), WindowAppearance::Dark);
    assert_eq!(stage.replace(), 2);
    assert_eq!(started(&stage), Some(ColorScheme::Light));
    // The replaced session's handle forces nothing any more.
    replaced.set_color_scheme(None);
    stage.advance(1_000);
    assert!(stage.held().is_some());
    assert_eq!(effective(&mut stage), WindowAppearance::Dark);
    stage.handle().submit(first_batch())?;
    stage.park();
    assert!(stage.held().is_none());
    assert_eq!(effective(&mut stage), WindowAppearance::Light);
    replaced.set_color_scheme(Some(ColorScheme::Dark));
    stage.advance(1_000);
    assert_eq!(effective(&mut stage), WindowAppearance::Light);
    assert_eq!(published(&mut stage), Some(ColorScheme::Light));
    Ok(())
}

/// A commit is not the only thing that shows a session.
#[test]
fn whatever_shows_the_next_session_ends_the_look_with_the_frame() -> TestResult {
    type Show = fn(&mut Stage) -> TestResult;
    let shows: [(&str, Show); 5] = [
        ("a commit", |stage| {
            Ok(stage.handle().submit(first_batch())?)
        }),
        ("an alert", |stage| {
            Ok(stage
                .handle()
                .alert_blocking(super::session_states::alert())?)
        }),
        ("a stop", |stage| Ok(stage.handle().show_stopped()?)),
        ("the end of its engine", |stage| {
            stage.handle().close_submissions();
            Ok(())
        }),
        ("the bound", |stage| {
            stage.show();
            Ok(())
        }),
    ];
    for (name, show) in shows {
        let (mut stage, told) = forcing(Some(ColorScheme::Dark))?;
        stage.replace();
        // The look each surface resolves its colours in from here on.
        let resolved = Rc::new(RefCell::new(Vec::new()));
        let record = resolved.clone();
        stage.cx.update(|_, cx| {
            cx.set_global(TestReader(Rc::new(move |_, appearance| {
                record.borrow_mut().push(appearance);
                SelectionColors::FALLBACK.with_appearance(appearance)
            })));
        });
        assert_eq!(effective(&mut stage), WindowAppearance::Dark, "{name}");
        told.set(0);
        show(&mut stage)?;
        stage.park();
        assert!(stage.held().is_none(), "{name}");
        assert_eq!(effective(&mut stage), WindowAppearance::Light, "{name}");
        assert_eq!(told.get(), 1, "{name}");
        // Never drawn in the look of the session before.
        let resolved = resolved.borrow();
        assert!(!resolved.is_empty(), "{name}");
        assert!(
            resolved.iter().all(|look| *look == WindowAppearance::Light),
            "{name}: {resolved:?}"
        );
    }
    Ok(())
}

/// As after each reload of an app that chooses its look before it renders.
#[test]
fn a_session_that_forces_the_same_look_again_never_leaves_it() -> TestResult {
    let (mut stage, told) = forcing(Some(ColorScheme::Dark))?;
    stage.replace();
    assert_eq!(started(&stage), Some(ColorScheme::Light));
    told.set(0);
    stage.handle().set_color_scheme(Some(ColorScheme::Dark));
    stage.park();
    assert!(stage.held().is_some());
    stage.handle().submit(first_batch())?;
    stage.park();
    assert!(stage.held().is_none());
    assert_eq!(effective(&mut stage), WindowAppearance::Dark);
    assert_eq!(told.get(), 0, "the platform was told of another look");
    // It hears its own look as it did: with the next sample.
    stage.advance(100);
    assert_eq!(published(&mut stage), Some(ColorScheme::Dark));
    Ok(())
}

#[test]
fn a_look_asked_for_before_the_session_is_shown_comes_with_it() -> TestResult {
    let (mut stage, told) = forcing(None)?;
    stage.replace();
    stage.handle().set_color_scheme(Some(ColorScheme::Dark));
    stage.park();
    // The frame of the session before stands, and it never forced that.
    assert_eq!(effective(&mut stage), WindowAppearance::Light);
    stage.handle().submit(first_batch())?;
    stage.park();
    assert_eq!(effective(&mut stage), WindowAppearance::Dark);
    assert_eq!(told.get(), 1);
    Ok(())
}

#[test]
fn a_session_dropped_before_it_is_shown_changes_no_look() -> TestResult {
    let (mut stage, told) = forcing(Some(ColorScheme::Dark))?;
    stage.replace();
    stage.handle().set_color_scheme(Some(ColorScheme::Light));
    stage.park();
    stage.replace();
    assert!(stage.held().is_some());
    assert_eq!(started(&stage), Some(ColorScheme::Light));
    assert_eq!(effective(&mut stage), WindowAppearance::Dark);
    told.set(0);
    stage.handle().set_color_scheme(Some(ColorScheme::Dark));
    stage.handle().submit(first_batch())?;
    stage.park();
    assert_eq!(
        (effective(&mut stage), told.get()),
        (WindowAppearance::Dark, 0)
    );
    Ok(())
}

#[test]
fn sessions_that_force_nothing_never_tell_the_platform() -> TestResult {
    let (mut stage, told) = forcing(None)?;
    for _ in 0..3 {
        stage.replace();
        stage.handle().submit(first_batch())?;
        stage.park();
    }
    assert_eq!(stage.running(), 4);
    assert_eq!(told.get(), 0);
    Ok(())
}

/// The notice of an app that stops replaces nothing: page, notice and title bar stay in the
/// look the app chose.
#[test]
fn a_stopped_app_keeps_the_look_it_forced() -> TestResult {
    let (mut stage, told) = forcing(Some(ColorScheme::Dark))?;
    stage.handle().show_stopped()?;
    stage.advance(1_000);
    assert!(stage.read_with(|surface, cx| surface.core.read(cx).stopped));
    assert_eq!(
        (effective(&mut stage), told.get()),
        (WindowAppearance::Dark, 0)
    );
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
                &std::sync::Arc::new(dekto_core::Locale::en_us()),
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
