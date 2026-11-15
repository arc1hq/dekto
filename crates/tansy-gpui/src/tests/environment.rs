#![allow(clippy::unwrap_used)]
// Test assertions unwrap only values whose presence is the behavior under test.

use super::*;
use crate::application::environment::{State, capture};
use std::time::{Duration, Instant};
use tansy_core::{ColorScheme, EnvironmentError, EnvironmentSnapshot, WindowDimensions};

// These values are copied without arithmetic; bit equality also detects accidental conversion.
fn assert_number(actual: f64, expected: f64) {
    assert_eq!(actual.to_bits(), expected.to_bits());
}

fn sample(width: f64) -> EnvironmentSnapshot {
    EnvironmentSnapshot {
        root: id(0),
        revision: 0,
        color_scheme: Some(ColorScheme::Dark),
        titlebar: tansy_core::Titlebar::default(),
        window: WindowDimensions {
            width,
            height: 480.0,
            scale: 2.0,
            font_scale: 1.0,
        },
    }
}

#[test]
fn leading_trailing_and_shared_interval() -> TestResult {
    let now = Instant::now();
    let mut state = State::new(sample(640.0), now)?;
    assert_eq!(state.sample(sample(700.0)), None);
    assert_eq!(state.publish(now + Duration::from_millis(99))?, None);
    assert_eq!(
        state
            .publish(now + Duration::from_millis(100))?
            .unwrap()
            .revision,
        1,
    );
    let mut appearance = sample(700.0);
    appearance.color_scheme = Some(ColorScheme::Light);
    state.sample(appearance.clone());
    assert_eq!(state.publish(now + Duration::from_millis(199))?, None);
    assert_eq!(
        state
            .publish(now + Duration::from_millis(200))?
            .unwrap()
            .color_scheme,
        appearance.color_scheme,
    );
    state.sample(sample(800.0));
    let leading = state.publish(now + Duration::from_millis(400))?.unwrap();
    assert_number(leading.window.width, 800.0);
    assert_eq!(leading.revision, 3);
    Ok(())
}

#[test]
fn thousand_changes_never_move_deadline_or_starve() -> TestResult {
    let now = Instant::now();
    let mut state = State::new(sample(640.0), now)?;
    let mut revisions = Vec::new();
    for index in 1_u32..=1000 {
        state.sample(sample(f64::from(index)));
        assert_eq!(
            state.deadline,
            Some(now + Duration::from_millis((u64::from(index - 1) / 100 + 1) * 100))
        );
        if let Some(snapshot) = state.publish(now + Duration::from_millis(u64::from(index)))? {
            revisions.push(snapshot.revision);
            assert_number(snapshot.window.width, f64::from(index));
        }
    }
    assert_eq!(revisions, (1..=10).collect::<Vec<_>>());
    assert_eq!(state.deadline, None);
    Ok(())
}

#[test]
fn returning_to_published_tuple_cancels_pending_and_move_is_free() -> TestResult {
    let now = Instant::now();
    let mut state = State::new(sample(640.0), now)?;
    state.sample(sample(800.0));
    state.sample(sample(640.0));
    assert_eq!(state.deadline, None);
    assert_eq!(state.publish(now + Duration::from_secs(1))?, None);
    // Position is deliberately absent from the normalized tuple.
    state.sample(sample(640.0));
    assert_eq!(state.deadline, None);
    let mut scale = sample(640.0);
    scale.window.scale = 1.0;
    state.sample(scale);
    assert_number(
        state
            .publish(now + Duration::from_secs(1))?
            .unwrap()
            .window
            .scale,
        1.0,
    );
    Ok(())
}

#[test]
fn invalid_episodes_keep_last_good_and_revision_exhaustion_reports_once() -> TestResult {
    let now = Instant::now();
    let mut invalid = sample(f64::NAN);
    assert!(matches!(
        State::new(invalid.clone(), now),
        Err(EnvironmentError::Window)
    ));
    let mut state = State::new(sample(640.0), now)?;
    state.sample(sample(700.0));
    assert_eq!(
        state.sample(invalid.clone()),
        Some(EnvironmentError::Window)
    );
    assert_eq!(state.sample(invalid.clone()), None);
    assert_number(
        state
            .publish(now + Duration::from_millis(100))?
            .unwrap()
            .window
            .width,
        700.0,
    );
    state.sample(sample(700.0));
    assert_eq!(
        state.sample(invalid.clone()),
        Some(EnvironmentError::Window)
    );
    invalid = sample(900.0);
    invalid.root = id(1);
    assert_eq!(state.sample(invalid), None);
    assert_number(state.published.window.width, 700.0);
    let mut last = sample(640.0);
    last.revision = tansy_core::MAX_ID;
    let mut state = State::new(last.clone(), now)?;
    state.sample(sample(700.0));
    assert_eq!(
        state.publish(now + Duration::from_millis(100)),
        Err(EnvironmentError::Revision)
    );
    for _ in 0..10 {
        state.sample(sample(800.0));
        assert_eq!(state.publish(now + Duration::from_secs(1))?, None);
    }
    assert_eq!(state.published, last);
    Ok(())
}

#[test]
fn actual_initial_capture_and_observers_trailing_and_close() -> TestResult {
    let mut app = TestAppContext::single();
    let (view, cx) = app.add_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    let latest = Rc::new(RefCell::new(None));
    let updates = Rc::new(std::cell::Cell::new(0));
    let retained = latest.clone();
    let counted = updates.clone();
    let initial = cx.update(|window, cx| {
        view.update(cx, |surface, cx| {
            let expected = capture(id(0), window, crate::Titlebar::Standard);
            let initial = surface.install_environment(
                window,
                cx,
                Rc::new(move |snapshot| {
                    *retained.borrow_mut() = Some(snapshot);
                    counted.set(counted.get() + 1);
                }),
                Rc::new(|_| unreachable!("valid native sample")),
                crate::Titlebar::Standard,
            )?;
            assert_eq!(initial, expected);
            assert_eq!(initial.revision, 0);
            assert_number(
                initial.window.width,
                f64::from(f32::from(window.viewport_size().width)),
            );
            assert_number(
                initial.window.height,
                f64::from(f32::from(window.viewport_size().height)),
            );
            assert_number(initial.window.scale, 2.0);
            assert_number(initial.window.font_scale, 1.0);
            assert_eq!(initial.titlebar, tansy_core::Titlebar::default());
            assert_eq!(
                initial.color_scheme,
                Some(match window.appearance() {
                    gpui::WindowAppearance::Light | gpui::WindowAppearance::VibrantLight =>
                        ColorScheme::Light,
                    gpui::WindowAppearance::Dark | gpui::WindowAppearance::VibrantDark =>
                        ColorScheme::Dark,
                })
            );
            Ok::<_, EnvironmentError>(initial)
        })
    })?;
    // Native scale-only change goes through GPUI's actual resize callback.
    cx.simulate_scale_factor_change(1.0);
    assert_eq!(updates.get(), 0);
    cx.background_executor
        .advance_clock(Duration::from_millis(100));
    cx.run_until_parked();
    // Only device scale changes; logical content dimensions remain unchanged.
    let after_scale = latest.borrow().clone().unwrap();
    assert_number(after_scale.window.width, initial.window.width);
    assert_ne!(
        after_scale.window.scale.to_bits(),
        initial.window.scale.to_bits()
    );
    assert_eq!(after_scale.revision, 1);
    cx.update(gpui::Window::bounds_changed);
    cx.background_executor
        .advance_clock(Duration::from_millis(100));
    cx.run_until_parked();
    assert_eq!(updates.get(), 1);
    // The callback's latest slot retains a pre-attachment update with no JS consumer.
    assert_eq!(latest.borrow().as_ref(), Some(&after_scale));
    cx.simulate_resize(size(px(800.0), px(600.0)));
    cx.run_until_parked();
    assert_eq!(updates.get(), 2); // Leading publish after the idle interval.
    assert_eq!(latest.borrow().as_ref().unwrap().revision, 2);
    assert_number(latest.borrow().as_ref().unwrap().window.width, 800.0);
    cx.simulate_resize(size(px(900.0), px(700.0)));
    cx.run_until_parked();
    assert_eq!(updates.get(), 2);
    cx.update(|_, cx| {
        assert!(
            view.read(cx)
                .environment
                .as_ref()
                .unwrap()
                .state
                .deadline
                .is_some()
        );
    });
    cx.update(|window, _| window.remove_window());
    app.run_until_parked();
    app.update(|cx| assert!(view.read(cx).environment.is_none()));
    app.background_executor
        .advance_clock(Duration::from_secs(1));
    app.run_until_parked();
    assert_eq!(updates.get(), 2);
    Ok(())
}

#[test]
fn invalid_native_initial_fails_and_fatal_apply_revokes_pending_work() -> TestResult {
    let mut app = TestAppContext::single();
    let (view, cx) = app.add_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    cx.update(|window, cx| {
        view.update(cx, |surface, cx| {
            window.set_scale_factor(f32::NAN);
            assert_eq!(
                surface.install_environment(
                    window,
                    cx,
                    Rc::new(|_| {}),
                    Rc::new(|_| {}),
                    crate::Titlebar::Standard
                ),
                Err(EnvironmentError::Window)
            );
            assert!(surface.environment.is_none());
            window.set_scale_factor(1.0);
            surface.install_environment(
                window,
                cx,
                Rc::new(|_| unreachable!("pending publication must be canceled")),
                Rc::new(|_| unreachable!("valid native sample")),
                crate::Titlebar::Standard,
            )
        })
    })?;
    cx.simulate_resize(size(px(900.0), px(600.0)));
    cx.run_until_parked();
    assert!(commit(cx, &view, vec![Op::Destroy { id: id(99999) }]).is_err());
    cx.update(|_, cx| assert!(view.read(cx).environment.is_none()));
    cx.background_executor.advance_clock(Duration::from_secs(1));
    cx.run_until_parked();
    Ok(())
}

#[test]
fn another_windows_close_keeps_delivery_and_its_own_close_ends_it() -> TestResult {
    let mut app = TestAppContext::single();
    let (view, cx) = app.add_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    let mut cx = cx.clone();
    let delivered = Rc::new(RefCell::new(Vec::new()));
    let retained = delivered.clone();
    cx.update(|window, cx| {
        view.update(cx, |surface, cx| {
            surface.install_environment(
                window,
                cx,
                Rc::new(move |snapshot| retained.borrow_mut().push(snapshot)),
                Rc::new(|_| unreachable!("valid native sample")),
                crate::Titlebar::Standard,
            )
        })
    })?;
    // GPUI notifies every window-closed observer of every window's close.
    let mut other = app.add_empty_window().clone();
    other.update(|window, _| window.remove_window());
    app.run_until_parked();
    assert_eq!(app.windows().len(), 1);
    app.update(|cx| assert!(view.read(cx).environment.is_some()));
    cx.simulate_resize(size(px(800.0), px(600.0)));
    cx.background_executor
        .advance_clock(Duration::from_millis(100));
    cx.run_until_parked();
    {
        let delivered = delivered.borrow();
        assert_eq!(delivered.len(), 1);
        let Some(snapshot) = delivered.first() else {
            unreachable!("one snapshot was delivered");
        };
        assert_eq!(snapshot.revision, 1);
        assert_number(snapshot.window.width, 800.0);
    }
    // A change pending when this window closes is never delivered.
    cx.simulate_resize(size(px(900.0), px(700.0)));
    cx.run_until_parked();
    cx.update(|window, _| window.remove_window());
    app.run_until_parked();
    app.update(|cx| assert!(view.read(cx).environment.is_none()));
    app.background_executor
        .advance_clock(Duration::from_secs(1));
    app.run_until_parked();
    assert_eq!(delivered.borrow().len(), 1);
    Ok(())
}

#[test]
fn titlebar_options_validate_and_build_before_open() -> TestResult {
    use crate::{Titlebar, application::window_options};
    let mut options = Options::default();
    let bounds = gpui::Bounds::default();
    let standard = window_options(&options, bounds);
    let chrome = standard.titlebar.unwrap();
    assert!(!chrome.appears_transparent);
    assert!(!standard.app_owns_titlebar_drag);
    assert_eq!(chrome.traffic_light_position, None);
    assert_eq!(chrome.title.as_deref(), Some("Tansy"));
    for height in [28.0, 52.0, 96.0] {
        options.titlebar = Titlebar::Transparent { height };
        options.validate_size()?;
        let transparent = window_options(&options, bounds);
        let chrome = transparent.titlebar.unwrap();
        assert!(chrome.appears_transparent);
        assert!(transparent.app_owns_titlebar_drag);
        assert_eq!(chrome.title.as_deref(), Some("Tansy"));
        assert_eq!(
            chrome.traffic_light_position,
            Some(gpui::point(px(19.0), px((height - 14.0) / 2.0)))
        );
    }
    for height in [
        f32::NAN,
        f32::INFINITY,
        f32::NEG_INFINITY,
        27.99,
        96.01,
        0.0,
    ] {
        options.titlebar = Titlebar::Transparent { height };
        assert!(matches!(options.validate_size(), Err(RunError::Titlebar)));
    }
    Ok(())
}

#[test]
fn titlebar_live_frames_rounding_fullscreen_missing_and_y() {
    use crate::application::environment::{ButtonFrame, titlebar_metrics, traffic_light_y};
    let frames = Some([
        ButtonFrame {
            x: 19.0,
            width: 14.0,
        },
        ButtonFrame {
            x: 42.0,
            width: 14.0,
        },
        ButtonFrame {
            x: 65.0,
            width: 14.0,
        },
    ]);
    let mode = crate::Titlebar::Transparent { height: 52.0 };
    let metrics = titlebar_metrics(mode, false, frames);
    assert_eq!(metrics.style, tansy_core::TitlebarStyle::Transparent);
    assert_number(metrics.height, 52.0);
    assert_number(metrics.leading, 88.0);
    let moved = Some([
        ButtonFrame {
            x: 1.0,
            width: 14.0,
        },
        ButtonFrame {
            x: 24.0,
            width: 14.0,
        },
        ButtonFrame {
            x: 47.5,
            width: 14.0,
        },
    ]);
    assert_number(titlebar_metrics(mode, false, moved).leading, 70.0);
    assert_number(titlebar_metrics(mode, true, frames).leading, 0.0);
    assert_number(titlebar_metrics(mode, false, None).leading, 0.0);
    assert_number(titlebar_metrics(mode, true, frames).height, 52.0);
    assert_eq!(
        titlebar_metrics(crate::Titlebar::Standard, false, frames),
        tansy_core::Titlebar::default()
    );
    for (height, button_height, expected) in [
        (52.0, 14.0, 19.0),
        (28.0, 14.0, 7.0),
        (96.0, 16.0, 40.0),
        (40.0, 12.0, 14.0),
    ] {
        assert_number(f64::from(traffic_light_y(height, button_height)), expected);
    }
}

#[test]
fn titlebar_revision_only_on_change_and_invalid_episode_preserves_latest() -> TestResult {
    let now = Instant::now();
    let mut initial = sample(640.0);
    initial.titlebar = tansy_core::Titlebar {
        style: tansy_core::TitlebarStyle::Transparent,
        height: 52.0,
        leading: 88.0,
    };
    let mut state = State::new(initial.clone(), now)?;
    assert_eq!(state.sample(initial.clone()), None);
    assert_eq!(state.publish(now + Duration::from_millis(100))?, None);
    let mut changed = initial.clone();
    changed.titlebar.leading = 90.0;
    state.sample(changed.clone());
    let mut invalid = changed.clone();
    invalid.titlebar.leading = f64::NAN;
    assert_eq!(
        state.sample(invalid.clone()),
        Some(EnvironmentError::Titlebar)
    );
    assert_eq!(state.sample(invalid.clone()), None);
    let published = state.publish(now + Duration::from_millis(100))?.unwrap();
    assert_eq!(published.revision, 1);
    assert_number(published.titlebar.leading, 90.0);
    state.sample(changed.clone());
    assert_eq!(state.publish(now + Duration::from_millis(200))?, None);
    assert_eq!(
        state.sample(invalid.clone()),
        Some(EnvironmentError::Titlebar)
    );
    assert_eq!(state.sample(invalid), None);
    changed.titlebar.leading = 0.0;
    state.sample(changed);
    let fullscreen = state.publish(now + Duration::from_millis(200))?.unwrap();
    assert_eq!(fullscreen.revision, 2);
    assert_number(fullscreen.titlebar.height, 52.0);
    assert_number(fullscreen.titlebar.leading, 0.0);
    Ok(())
}

#[test]
fn transparent_capture_and_bounds_observer_keep_launch_height() -> TestResult {
    let mut app = TestAppContext::single();
    let (view, cx) = app.add_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    let delivered = Rc::new(RefCell::new(Vec::new()));
    let retained = delivered.clone();
    cx.update(|window, cx| {
        view.update(cx, |surface, cx| {
            let mode = crate::Titlebar::Transparent { height: 40.0 };
            let expected = capture(id(0), window, mode);
            let initial = surface.install_environment(
                window,
                cx,
                Rc::new(move |snapshot| retained.borrow_mut().push(snapshot)),
                Rc::new(|_| unreachable!("valid native sample")),
                mode,
            )?;
            assert_eq!(initial, expected);
            assert_eq!(
                initial.titlebar.style,
                tansy_core::TitlebarStyle::Transparent
            );
            assert_number(initial.titlebar.height, 40.0);
            // GPUI test windows have no AppKit controls.
            assert_number(initial.titlebar.leading, 0.0);
            Ok::<_, EnvironmentError>(())
        })
    })?;
    cx.simulate_resize(size(px(800.0), px(600.0)));
    cx.background_executor
        .advance_clock(Duration::from_millis(100));
    cx.run_until_parked();
    let delivered = delivered.borrow();
    assert_eq!(delivered.len(), 1);
    let snapshot = delivered.first().unwrap();
    assert_eq!(snapshot.revision, 1);
    assert_eq!(
        snapshot.titlebar.style,
        tansy_core::TitlebarStyle::Transparent
    );
    assert_number(snapshot.titlebar.height, 40.0);
    Ok(())
}

#[test]
fn malformed_live_button_frames_are_invalid_samples() {
    use crate::application::environment::{ButtonFrame, titlebar_metrics};
    let mode = crate::Titlebar::Transparent { height: 52.0 };
    for invalid in [f64::NAN, f64::INFINITY, -1.0] {
        for button in 0..3 {
            let mut frames = [ButtonFrame {
                x: 19.0,
                width: 14.0,
            }; 3];
            frames.get_mut(button).unwrap().x = invalid;
            let mut snapshot = sample(640.0);
            snapshot.titlebar = titlebar_metrics(mode, false, Some(frames));
            assert_eq!(
                snapshot.validate(&[snapshot.root]),
                Err(EnvironmentError::Titlebar)
            );
            frames.get_mut(button).unwrap().x = 19.0;
            frames.get_mut(button).unwrap().width = invalid;
            snapshot.titlebar = titlebar_metrics(mode, false, Some(frames));
            assert_eq!(
                snapshot.validate(&[snapshot.root]),
                Err(EnvironmentError::Titlebar)
            );
        }
    }
}
