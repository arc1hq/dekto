use super::*;
use crate::application::environment::{NativeLocale, State, capture};
use crate::locale::Captured;
use dekto_core::{ColorScheme, EnvironmentError, EnvironmentSnapshot, WindowDimensions};
use std::time::{Duration, Instant};

// These values are copied without arithmetic; bit equality also detects accidental conversion.
fn assert_number(actual: f64, expected: f64) {
    assert_eq!(actual.to_bits(), expected.to_bits());
}

fn en_us() -> std::sync::Arc<dekto_core::Locale> {
    std::sync::Arc::new(dekto_core::Locale::en_us())
}

fn sample(width: f64) -> EnvironmentSnapshot {
    EnvironmentSnapshot {
        root: id(0),
        revision: 0,
        color_scheme: Some(ColorScheme::Dark),
        titlebar: dekto_core::Titlebar::default(),
        locale: std::sync::Arc::new(dekto_core::Locale::en_us()),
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
    last.revision = dekto_core::MAX_ID;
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
    let (view, cx) = app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    let latest = Rc::new(RefCell::new(None));
    let updates = Rc::new(std::cell::Cell::new(0));
    let retained = latest.clone();
    let counted = updates.clone();
    let initial = cx.update(|window, cx| {
        view.update(cx, |surface, cx| {
            let expected = capture(
                id(0),
                window,
                crate::appearance::effective(cx),
                crate::Titlebar::Standard,
                &en_us(),
            );
            let initial = surface.install_environment(
                window,
                cx,
                Rc::new(move |snapshot| {
                    *retained.borrow_mut() = Some(snapshot);
                    counted.set(counted.get() + 1);
                }),
                Rc::new(|_| unreachable!("valid native sample")),
                crate::Titlebar::Standard,
                NativeLocale::fixed(Captured::en_us()),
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
            assert_eq!(initial.titlebar, dekto_core::Titlebar::default());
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
    let (view, cx) = app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    cx.update(|window, cx| {
        view.update(cx, |surface, cx| {
            window.set_scale_factor(f32::NAN);
            assert_eq!(
                surface.install_environment(
                    window,
                    cx,
                    Rc::new(|_| {}),
                    Rc::new(|_| {}),
                    crate::Titlebar::Standard,
                    NativeLocale::fixed(Captured::en_us()),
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
                NativeLocale::fixed(Captured::en_us()),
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
    let (view, cx) = app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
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
                NativeLocale::fixed(Captured::en_us()),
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
    assert_eq!(chrome.title.as_deref(), Some("Dekto"));
    for height in [28.0, 52.0, 96.0] {
        options.titlebar = Titlebar::Transparent { height };
        options.validate_size()?;
        let transparent = window_options(&options, bounds);
        let chrome = transparent.titlebar.unwrap();
        assert!(chrome.appears_transparent);
        assert!(transparent.app_owns_titlebar_drag);
        assert_eq!(chrome.title.as_deref(), Some("Dekto"));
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
fn a_minimum_size_reaches_the_window_and_an_unset_axis_asks_for_none() {
    use crate::application::window_options;
    let bounds = gpui::Bounds::default();
    let mut options = Options::default();
    assert_eq!(window_options(&options, bounds).window_min_size, None);
    for (min_width, min_height, expected) in [
        (Some(300.0), None, gpui::size(px(300.0), px(0.0))),
        (None, Some(240.5), gpui::size(px(0.0), px(240.5))),
        (Some(300.0), Some(240.5), gpui::size(px(300.0), px(240.5))),
    ] {
        options.min_width = min_width;
        options.min_height = min_height;
        assert_eq!(
            window_options(&options, bounds).window_min_size,
            Some(expected),
            "{min_width:?} {min_height:?}"
        );
    }
}

#[test]
fn a_minimum_size_must_be_positive_points_within_the_initial_size() -> TestResult {
    use crate::{MinimumSizeError, WindowAxis};
    let defaults = Options::default();
    assert_eq!(
        defaults.width.to_bits(),
        crate::DEFAULT_WINDOW_WIDTH.to_bits()
    );
    assert_eq!(
        defaults.height.to_bits(),
        crate::DEFAULT_WINDOW_HEIGHT.to_bits()
    );
    assert_eq!((defaults.min_width, defaults.min_height), (None, None));
    let at_size = Options {
        min_width: Some(640.0),
        min_height: Some(480.0),
        ..Options::default()
    };
    at_size.validate_size()?;
    for (options, error) in [
        (
            Options {
                min_width: Some(640.5),
                ..Options::default()
            },
            MinimumSizeError::AboveInitial {
                axis: WindowAxis::Width,
                minimum: 640.5,
                initial: 640.0,
            },
        ),
        (
            Options {
                height: 200.0,
                min_width: Some(1.0),
                min_height: Some(201.0),
                ..Options::default()
            },
            MinimumSizeError::AboveInitial {
                axis: WindowAxis::Height,
                minimum: 201.0,
                initial: 200.0,
            },
        ),
        (
            Options {
                min_width: Some(0.0),
                ..Options::default()
            },
            MinimumSizeError::Invalid(WindowAxis::Width),
        ),
    ] {
        assert_eq!(options.validate_minimum(), Err(error));
        assert!(
            matches!(options.validate_size(), Err(RunError::MinimumSize(found)) if found == error),
            "{error}"
        );
    }
    for minimum in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, -1.0, 0.0] {
        let options = Options {
            min_height: Some(minimum),
            ..Options::default()
        };
        assert_eq!(
            options.validate_minimum(),
            Err(MinimumSizeError::Invalid(WindowAxis::Height))
        );
    }
    assert_eq!(
        MinimumSizeError::AboveInitial {
            axis: WindowAxis::Width,
            minimum: 640.5,
            initial: 640.0,
        }
        .to_string(),
        "the minimum width (640.5 points) is larger than the initial width (640 points); the window would open smaller than its own minimum"
    );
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
    assert_eq!(metrics.style, dekto_core::TitlebarStyle::Transparent);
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
        dekto_core::Titlebar::default()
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
    initial.titlebar = dekto_core::Titlebar {
        style: dekto_core::TitlebarStyle::Transparent,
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
    let (view, cx) = app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    let delivered = Rc::new(RefCell::new(Vec::new()));
    let retained = delivered.clone();
    cx.update(|window, cx| {
        view.update(cx, |surface, cx| {
            let mode = crate::Titlebar::Transparent { height: 40.0 };
            let expected = capture(
                id(0),
                window,
                crate::appearance::effective(cx),
                mode,
                &en_us(),
            );
            let initial = surface.install_environment(
                window,
                cx,
                Rc::new(move |snapshot| retained.borrow_mut().push(snapshot)),
                Rc::new(|_| unreachable!("valid native sample")),
                mode,
                NativeLocale::fixed(Captured::en_us()),
            )?;
            assert_eq!(initial, expected);
            assert_eq!(
                initial.titlebar.style,
                dekto_core::TitlebarStyle::Transparent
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
        dekto_core::TitlebarStyle::Transparent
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

fn strings(values: &[&str]) -> Vec<String> {
    values.iter().map(|value| (*value).to_owned()).collect()
}

/// Foundation's `en_US` output, as strings.
fn raw_en_us() -> crate::locale::Raw {
    let locale = dekto_core::Locale::en_us();
    let owned = |values: &[Box<str>]| values.iter().map(ToString::to_string).collect();
    crate::locale::Raw {
        identifier: "en_US@rg=bdzzzz".into(),
        date_pattern: "M/d/y".into(),
        long_date_pattern: "EEEE, MMMM d, y".into(),
        first_weekday: 1,
        digits: owned(&locale.digits),
        months: owned(&locale.months),
        months_standalone: owned(&locale.months_standalone),
        months_standalone_abbreviated: owned(&locale.months_standalone_abbreviated),
        weekdays: owned(&locale.weekdays),
        weekdays_very_short: owned(&locale.weekdays_very_short),
        weekdays_standalone_short: owned(&locale.weekdays_standalone_short),
    }
}

#[test]
fn admitted_capture_keeps_valid_platform_strings() {
    use crate::locale::admit;
    let captured = admit(raw_en_us());
    assert_eq!(captured.fallback, None);
    assert_eq!(*captured.locale, dekto_core::Locale::en_us());
    // ar_EG: right-to-left marks in the pattern, Arabic-Indic digits, Saturday first.
    let mut arabic = raw_en_us();
    arabic.identifier = "ar_EG".into();
    arabic.date_pattern = "d\u{200f}/M\u{200f}/y".into();
    arabic.first_weekday = 7;
    arabic.digits = strings(&["٠", "١", "٢", "٣", "٤", "٥", "٦", "٧", "٨", "٩"]);
    arabic.weekdays_very_short = strings(&["ح", "ن", "ث", "ر", "خ", "ج", "س"]);
    let captured = admit(arabic);
    assert_eq!(captured.fallback, None);
    assert_eq!(&*captured.locale.tag, "ar-EG");
    assert_eq!(&*captured.locale.date_pattern, "d\u{200f}/M\u{200f}/y");
    assert_eq!(captured.locale.first_weekday, 7);
    assert_eq!(&*captured.locale.digits[9], "٩");
    // fa_IR: Extended Arabic-Indic digits.
    let mut persian = raw_en_us();
    persian.identifier = "fa_IR@calendar=persian".into();
    persian.date_pattern = "y/M/d".into();
    persian.digits = strings(&["۰", "۱", "۲", "۳", "۴", "۵", "۶", "۷", "۸", "۹"]);
    let captured = admit(persian);
    assert_eq!(captured.fallback, None);
    assert_eq!(&*captured.locale.tag, "fa-IR");
    assert_eq!(&*captured.locale.digits[0], "۰");
}

#[test]
fn admitted_capture_falls_back_per_field_and_names_every_field() {
    use crate::locale::{FALLBACK_DATE_PATTERN, FALLBACK_LONG_DATE_PATTERN, Fallback, admit};
    use dekto_core::{LocaleError, NameList, PatternError, PatternKind};
    let mut raw = raw_en_us();
    // An era field, as a non-Gregorian calendar's pattern can carry.
    raw.date_pattern = "G y-MM-dd".into();
    raw.long_date_pattern = "EEEE, d MMMM y G".into();
    *raw.months.get_mut(3).unwrap() = "a".repeat(129);
    raw.weekdays.pop();
    raw.first_weekday = 0;
    raw.identifier = "@".into();
    let captured = admit(raw);
    let locale = &captured.locale;
    assert_eq!(locale.validate(), Ok(()));
    assert_eq!(&*locale.tag, "en-US");
    assert_eq!(&*locale.date_pattern, FALLBACK_DATE_PATTERN);
    assert_eq!(&*locale.long_date_pattern, FALLBACK_LONG_DATE_PATTERN);
    assert_eq!(locale.first_weekday, 1);
    assert_eq!(locale.months, dekto_core::Locale::en_us().months);
    assert_eq!(locale.weekdays, dekto_core::Locale::en_us().weekdays);
    assert_eq!(
        captured.fallback,
        Some(Fallback {
            errors: vec![
                LocaleError::Tag,
                LocaleError::Pattern {
                    kind: PatternKind::Date,
                    error: PatternError::UnknownField,
                },
                LocaleError::Pattern {
                    kind: PatternKind::LongDate,
                    error: PatternError::UnknownField,
                },
                LocaleError::FirstWeekday,
                LocaleError::Names(NameList::Months),
                LocaleError::Names(NameList::Weekdays),
            ],
        })
    );
    // Each list that would break the 8 KiB limit falls back; earlier ones stay.
    let mut raw = raw_en_us();
    let quotes = "\"".repeat(128);
    for names in [
        &mut raw.months,
        &mut raw.months_standalone,
        &mut raw.months_standalone_abbreviated,
        &mut raw.weekdays,
        &mut raw.weekdays_very_short,
        &mut raw.weekdays_standalone_short,
    ] {
        names.fill(quotes.clone());
    }
    let captured = admit(raw);
    assert_eq!(
        captured.fallback.map(|fallback| fallback.errors),
        Some(vec![
            LocaleError::Size,
            LocaleError::Size,
            LocaleError::Size,
            LocaleError::Size
        ])
    );
    assert_eq!(&*captured.locale.months[0], quotes.as_str());
    assert_eq!(&*captured.locale.months_standalone[11], quotes.as_str());
    assert_eq!(
        captured.locale.weekdays,
        dekto_core::Locale::en_us().weekdays
    );
    assert_eq!(
        captured.locale.weekdays_very_short,
        dekto_core::Locale::en_us().weekdays_very_short
    );
    // A count mismatch and a digit outside its bound.
    let mut raw = raw_en_us();
    raw.digits.push("10".into());
    raw.months_standalone.truncate(11);
    raw.months_standalone_abbreviated.push("Und".into());
    *raw.weekdays_standalone_short.get_mut(5).unwrap() = String::new();
    let captured = admit(raw);
    assert_eq!(
        captured.fallback.map(|fallback| fallback.errors),
        Some(vec![
            LocaleError::Digits,
            LocaleError::Names(NameList::MonthsStandalone),
            LocaleError::Names(NameList::MonthsStandaloneAbbreviated),
            LocaleError::Names(NameList::WeekdaysStandaloneShort),
        ])
    );
    assert_eq!(
        captured.locale.weekdays_standalone_short,
        dekto_core::Locale::en_us().weekdays_standalone_short
    );
    let mut raw = raw_en_us();
    *raw.digits.get_mut(4).unwrap() = "123456789".into();
    raw.first_weekday = 300;
    let errors = admit(raw).fallback.map(|fallback| fallback.errors);
    assert_eq!(
        errors,
        Some(vec![LocaleError::FirstWeekday, LocaleError::Digits])
    );
}

#[test]
fn identifiers_map_to_bcp47_and_gain_a_gregorian_calendar() {
    use crate::locale::{bcp47, gregorian};
    for (identifier, tag) in [
        ("en_US", "en-US"),
        ("en_US@rg=bdzzzz", "en-US"),
        ("zh_Hans_CN", "zh-Hans-CN"),
        ("th_TH@calendar=buddhist;numbers=thai", "th-TH"),
    ] {
        assert_eq!(bcp47(identifier), tag);
    }
    for (identifier, expected) in [
        ("en_US", "en_US@calendar=gregorian"),
        ("en_US@rg=bdzzzz", "en_US@rg=bdzzzz;calendar=gregorian"),
        (
            "th_TH@calendar=buddhist;numbers=thai",
            "th_TH@numbers=thai;calendar=gregorian",
        ),
        ("fa_IR@Calendar=persian", "fa_IR@calendar=gregorian"),
    ] {
        assert_eq!(gregorian(identifier), expected);
    }
}

#[test]
fn locale_change_publishes_at_once_and_time_zone_republishes_unchanged() -> TestResult {
    let now = Instant::now();
    let mut state = State::new(sample(640.0), now)?;
    let mut german = dekto_core::Locale::en_us();
    german.tag = "de-DE".into();
    german.first_weekday = 2;
    let german = std::sync::Arc::new(german);
    assert_eq!(state.replace_locale(german.clone(), now), None);
    // No 100 ms interval: the change publishes at the same instant.
    let published = state.publish(now)?.unwrap();
    assert_eq!(published.revision, 1);
    assert_eq!(published.locale, german);
    // A later bounds sample carries the new locale and is throttled as before.
    let mut wider = sample(700.0);
    wider.locale = state.locale().clone();
    state.sample(wider);
    assert_eq!(state.publish(now + Duration::from_millis(99))?, None);
    // A time-zone change recaptures an equal locale and still republishes,
    // carrying the pending bounds sample with it.
    assert_eq!(
        state.replace_locale(
            std::sync::Arc::new((*german).clone()),
            now + Duration::from_millis(50)
        ),
        None
    );
    let republished = state.publish(now + Duration::from_millis(50))?.unwrap();
    assert_eq!(republished.revision, 2);
    assert_number(republished.window.width, 700.0);
    assert_eq!(republished.locale, german);
    assert_eq!(state.deadline, None);
    // An invalid locale keeps the last good one.
    let invalid = std::sync::Arc::new(dekto_core::Locale {
        first_weekday: 0,
        ..dekto_core::Locale::en_us()
    });
    assert_eq!(
        state.replace_locale(invalid, now),
        Some(EnvironmentError::Locale(
            dekto_core::LocaleError::FirstWeekday
        ))
    );
    assert_eq!(state.locale(), &german);
    // Exhaustion is reported once; later forced publications are dropped.
    let mut last = sample(640.0);
    last.revision = dekto_core::MAX_ID;
    let mut state = State::new(last.clone(), now)?;
    assert_eq!(state.replace_locale(german.clone(), now), None);
    assert_eq!(state.publish(now), Err(EnvironmentError::Revision));
    assert_eq!(state.replace_locale(german, now), None);
    assert_eq!(state.deadline, None);
    assert_eq!(state.publish(now)?, None);
    assert_eq!(state.published, last);
    Ok(())
}

#[test]
fn locale_change_handler_publishes_new_revision_and_reports_fallback_once() -> TestResult {
    let mut app = TestAppContext::single();
    let (view, cx) = app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    let delivered = Rc::new(RefCell::new(Vec::new()));
    let diagnostics = Rc::new(RefCell::new(Vec::new()));
    let retained = delivered.clone();
    let reported = diagnostics.clone();
    cx.update(|window, cx| {
        view.update(cx, |surface, cx| {
            surface.install_environment(
                window,
                cx,
                Rc::new(move |snapshot| retained.borrow_mut().push(snapshot)),
                Rc::new(move |error| reported.borrow_mut().push(error)),
                crate::Titlebar::Standard,
                NativeLocale::fixed(Captured::en_us()),
            )
        })
    })?;
    let mut raw = raw_en_us();
    raw.identifier = "de_DE".into();
    raw.date_pattern = "d.M.y".into();
    raw.first_weekday = 2;
    raw.long_date_pattern = "EEEE, d. MMMM y G".into();
    let german = crate::locale::admit(raw);
    // The handler runs on the main thread; no clock advance is needed.
    cx.update(|_, cx| view.update(cx, |surface, cx| surface.locale_changed(german.clone(), cx)));
    {
        let delivered = delivered.borrow();
        assert_eq!(delivered.len(), 1);
        let snapshot = delivered.first().unwrap();
        assert_eq!(snapshot.revision, 1);
        assert_eq!(&*snapshot.locale.tag, "de-DE");
        assert_eq!(&*snapshot.locale.date_pattern, "d.M.y");
        assert_eq!(
            &*snapshot.locale.long_date_pattern,
            crate::locale::FALLBACK_LONG_DATE_PATTERN
        );
    }
    assert_eq!(
        *diagnostics.borrow(),
        [EnvironmentError::Locale(dekto_core::LocaleError::Pattern {
            kind: dekto_core::PatternKind::LongDate,
            error: dekto_core::PatternError::UnknownField,
        })]
    );
    // A time-zone change recaptures the same data: a new revision, no repeat
    // of the unchanged fallback.
    cx.update(|_, cx| view.update(cx, |surface, cx| surface.locale_changed(german, cx)));
    assert_eq!(delivered.borrow().len(), 2);
    assert_eq!(delivered.borrow().last().unwrap().revision, 2);
    assert_eq!(diagnostics.borrow().len(), 1);
    // Bounds samples after the change carry the new locale.
    cx.simulate_resize(size(px(800.0), px(600.0)));
    cx.background_executor
        .advance_clock(Duration::from_millis(100));
    cx.run_until_parked();
    let delivered = delivered.borrow();
    let resized = delivered.last().unwrap();
    assert_eq!(resized.revision, 3);
    assert_eq!(&*resized.locale.tag, "de-DE");
    Ok(())
}

#[test]
fn initial_capture_fallback_is_reported_through_the_environment_diagnostic() -> TestResult {
    let mut app = TestAppContext::single();
    let (view, cx) = app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    let diagnostics = Rc::new(RefCell::new(Vec::new()));
    let reported = diagnostics.clone();
    let mut raw = raw_en_us();
    *raw.weekdays_very_short.get_mut(2).unwrap() = "T\u{1}".into();
    let initial = cx.update(|window, cx| {
        view.update(cx, |surface, cx| {
            surface.install_environment(
                window,
                cx,
                Rc::new(|_| {}),
                Rc::new(move |error| reported.borrow_mut().push(error)),
                crate::Titlebar::Standard,
                NativeLocale::fixed(crate::locale::admit(raw)),
            )
        })
    })?;
    assert_eq!(
        initial.locale.weekdays_very_short,
        dekto_core::Locale::en_us().weekdays_very_short
    );
    assert_eq!(
        *diagnostics.borrow(),
        [EnvironmentError::Locale(dekto_core::LocaleError::Names(
            dekto_core::NameList::WeekdaysVeryShort
        ))]
    );
    Ok(())
}

/// Reads fixed locales (never the user's) through the real Foundation layer.
#[test]
#[cfg(target_os = "macos")]
fn fixed_locales_capture_through_foundation() {
    use objc2_foundation::{NSLocale, NSString};
    let capture = |identifier: &str| {
        let raw = crate::locale::read(&NSLocale::localeWithLocaleIdentifier(&NSString::from_str(
            identifier,
        )));
        let captured = crate::locale::admit(raw.clone());
        assert_eq!(captured.fallback, None, "{identifier}: {raw:?}");
        captured.locale
    };
    let english = capture("en_US");
    assert_eq!(&*english.tag, "en-US");
    // What NSDatePicker's calendar shows for en: "Nov 2026" and "Su Mo … Sa".
    assert_eq!(&*english.months_standalone_abbreviated[10], "Nov");
    assert_eq!(
        english.weekdays_standalone_short.join(" "),
        "Su Mo Tu We Th Fr Sa"
    );
    assert_eq!(&*english.date_pattern, "M/d/y");
    assert_eq!(&*english.long_date_pattern, "EEEE, MMMM d, y");
    assert_eq!(english.first_weekday, 1);
    assert_eq!(*english, dekto_core::Locale::en_us());
    let german = capture("de_DE");
    assert_eq!(&*german.tag, "de-DE");
    assert_eq!(&*german.date_pattern, "d.M.y");
    assert_eq!(german.first_weekday, 2);
    assert_eq!(&*german.months[2], "März");
    assert_eq!(&*german.months_standalone_abbreviated[2], "Mär");
    // Sunday first in Foundation order, whatever the first weekday.
    assert_eq!(&*german.weekdays_standalone_short[0], "So.");
    assert_eq!(&*german.digits.join(""), "0123456789");
    let arabic = capture("ar_EG");
    assert_eq!(&*arabic.tag, "ar-EG");
    assert_eq!(&*arabic.date_pattern, "d\u{200f}/M\u{200f}/y");
    assert_eq!(arabic.first_weekday, 7);
    assert_eq!(&*arabic.digits.join(""), "٠١٢٣٤٥٦٧٨٩");
    // Calendars other than Gregorian still capture Gregorian patterns and names.
    for identifier in [
        "fa_IR",
        "th_TH",
        "ja_JP@calendar=japanese",
        "zh_CN",
        "ko_KR",
        "fi_FI",
    ] {
        let locale = capture(identifier);
        println!(
            "{identifier}: {} | {} | {} | {}",
            locale.date_pattern,
            locale.long_date_pattern,
            locale.digits.join(""),
            locale.months[0]
        );
    }
    assert_eq!(&*capture("fa_IR").digits.join(""), "۰۱۲۳۴۵۶۷۸۹");
}

#[test]
fn activation_reading_publishes_only_when_locale_or_time_zone_changed() -> TestResult {
    let mut app = TestAppContext::single();
    let (view, cx) = app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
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
                NativeLocale::fixed(Captured::en_us()),
            )
        })
    })?;
    let sample = |captured: Captured, zone: &str, cx: &mut gpui::VisualTestContext| {
        cx.update(|_, cx| {
            view.update(cx, |surface, cx| {
                surface.locale_sample(captured, zone.to_owned(), cx);
            });
        });
    };
    // An equal reading, as every activation without a settings change gives.
    sample(Captured::en_us(), "", cx);
    assert!(delivered.borrow().is_empty());
    sample(Captured::en_us(), "Asia/Dhaka", cx);
    assert_eq!(delivered.borrow().len(), 1);
    assert_eq!(
        *delivered.borrow().last().unwrap().locale,
        dekto_core::Locale::en_us()
    );
    sample(Captured::en_us(), "Asia/Dhaka", cx);
    assert_eq!(delivered.borrow().len(), 1);
    let mut raw = raw_en_us();
    raw.identifier = "de_DE".into();
    sample(crate::locale::admit(raw), "Asia/Dhaka", cx);
    assert_eq!(delivered.borrow().len(), 2);
    assert_eq!(delivered.borrow().last().unwrap().revision, 2);
    assert_eq!(&*delivered.borrow().last().unwrap().locale.tag, "de-DE");
    Ok(())
}

/// The shipped path, with the user's own locale: whatever it is, the reading validates
/// and the system zone has a name.
#[test]
#[cfg(target_os = "macos")]
fn current_user_locale_and_time_zone_read_through_foundation() {
    let start = Instant::now();
    let captured = crate::locale::current();
    let zone = crate::locale::system_time_zone();
    let cold = start.elapsed();
    let start = Instant::now();
    let again = crate::locale::current();
    println!(
        "current(): cold {cold:?}, warm {:?}, zone {zone}",
        start.elapsed()
    );
    assert_eq!(again, captured);
    assert_eq!(captured.locale.validate(), Ok(()));
    assert!(!zone.is_empty());
}
