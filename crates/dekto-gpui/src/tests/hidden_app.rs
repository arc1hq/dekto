//! An app the person hid stays hidden when it opens a window, and the window comes up when
//! the app comes back. `AppKit` unhides an app for any window it puts on screen, which the
//! test platform does not do, so these hold what the platform is asked: that the window
//! opens without being shown, and when it is shown after all.
#![cfg(target_os = "macos")]
use super::TestResult;
use super::session_support::Stage;
use super::windows::{SECOND, close_second, second_window, spec, windows};
use crate::app_menu::{Hide, PlatformEffects};
use crate::headless::MainWindowCall::{self, GiveFront, Hide as HideMain, Show, Unhide};
use crate::windows::Build;
use dekto_core::Op;
use gpui::{AnyWindowHandle, App, WindowOptions};
use objc2::rc::Retained;
use objc2_foundation::NSNotificationCenter;
use std::cell::RefCell;

const THIRD: u64 = 2;

thread_local! {
    /// Whether the platform was asked to show each window this test opened.
    static SHOWN: RefCell<Vec<bool>> = const { RefCell::new(Vec::new()) };
}

/// The platform's opener, which also records whether it is asked to show the window.
fn recording(options: WindowOptions, build: Build<'_>, cx: &mut App) -> bool {
    SHOWN.with_borrow_mut(|shown| shown.push(options.show));
    cx.open_window(options, build).is_ok()
}

/// [`SHOWN`] since this was last asked.
fn shown() -> Vec<bool> {
    SHOWN.take()
}

/// An app that follows being unhidden on a notification centre of its own.
struct Hidden {
    stage: Stage,
    center: Retained<NSNotificationCenter>,
}

impl Hidden {
    fn of(mut stage: Stage) -> Self {
        SHOWN.take();
        let core = stage.read_with(|surface, _| surface.core.clone());
        let center = NSNotificationCenter::new();
        let posted = center.clone();
        stage.cx.cx.update(|cx| {
            core.update(cx, |core, _| core.windows.opener = recording);
            crate::main_window::follow_unhide(posted, cx);
        });
        stage.park();
        Self { stage, center }
    }

    fn menu_bar_app() -> Result<Self, Box<dyn std::error::Error>> {
        Ok(Self::of(Stage::menu_bar_app()?))
    }

    /// The person's Cmd-H.
    fn hide(&mut self) {
        self.stage.cx.cx.update(|cx| cx.dispatch_action(&Hide));
        assert!(self.stage.menu.hidden());
    }

    /// Hides or unhides the app from outside, as another app's Hide Others, the Dock and
    /// Cmd-Tab do: no action of Dekto's runs.
    fn set_hidden(&mut self, hidden: bool) {
        self.stage.menu.hidden.set(hidden);
        if !hidden {
            self.post_unhidden();
        }
    }

    /// Posts what `AppKit` posts once the app has come back.
    fn post_unhidden(&mut self) {
        crate::non_blinking::tests::post(&self.center, crate::main_window::did_unhide());
        self.stage.park();
    }

    fn calls(&self) -> Vec<MainWindowCall> {
        self.stage.menu.main_window.take()
    }

    /// The window in front and key.
    fn key(&mut self) -> Option<AnyWindowHandle> {
        self.stage.cx.cx.update(|cx| cx.active_window())
    }

    fn window(&mut self, root: u64) -> AnyWindowHandle {
        let window = self.stage.read_with(|surface, cx| {
            let core = surface.core.read(cx);
            core.windows.window(super::id(root))
        });
        window.expect("the window is open").into()
    }
}

fn open(root: u64) -> Vec<Op> {
    vec![Op::OpenWindow {
        root: super::id(root),
        window: spec(),
    }]
}

#[test]
fn a_window_opened_in_an_app_the_person_hid_waits_until_the_app_comes_back() -> TestResult {
    // In every app, not only a menu-bar-only one.
    for stage in [Stage::open()?, Stage::menu_bar_app()?] {
        let mut app = Hidden::of(stage);
        let main = app.key();
        app.hide();
        app.stage.commit(second_window());
        app.stage.commit(open(THIRD));
        assert_eq!(shown(), [false, false]);
        assert_eq!(app.calls(), []);
        assert_eq!(app.key(), main);

        app.set_hidden(false);
        // The last one opened is in front, as if the app had not been hidden.
        let third = app.window(THIRD);
        assert_eq!(app.key(), Some(third));
        assert_eq!(app.stage.menu.counts().activate, 0);

        // Once: the next time the app comes back its windows stay as they are.
        let second = app.window(SECOND);
        second.update(&mut app.stage.cx.cx, |_, window, _| {
            window.activate_window();
        })?;
        app.hide();
        app.set_hidden(false);
        assert_eq!(app.key(), Some(second));
    }
    Ok(())
}

#[test]
fn a_window_opened_in_an_app_on_screen_is_shown_at_once() -> TestResult {
    let mut app = Hidden::menu_bar_app()?;
    app.stage.commit(second_window());
    assert_eq!(shown(), [true]);
    Ok(())
}

#[test]
fn a_held_window_that_closes_meanwhile_is_not_waited_for() -> TestResult {
    let mut app = Hidden::menu_bar_app()?;
    app.hide();
    app.stage.commit(second_window());
    app.stage.commit(close_second());
    app.stage.commit(open(THIRD));
    assert_eq!(windows(&mut app.stage.cx.cx), 2);
    app.set_hidden(false);
    let third = app.window(THIRD);
    assert_eq!(app.key(), Some(third));
    Ok(())
}

/// The order of steps that showed the fault on screen: the last window beside the hidden
/// main one closes, Open, Cmd-H, a window that activates nothing.
#[test]
fn an_app_that_gave_the_front_back_before_the_person_hid_it_stays_hidden() -> TestResult {
    let mut app = Hidden::menu_bar_app()?;
    app.stage.commit(second_window());
    assert!(!app.stage.cx.simulate_close());
    app.stage.park();
    app.stage.commit(close_second());
    app.stage.cx.cx.update(crate::main_window::reopen);
    app.post_unhidden();
    assert_eq!(app.calls(), [HideMain, GiveFront, Unhide, Show]);
    shown();

    app.hide();
    app.stage.commit(open(THIRD));
    assert_eq!(shown(), [false]);
    assert_eq!(app.calls(), []);

    // Open ends the person's Hide, and the main window it shows is in front of the held one.
    let main = app.stage.process.window.into();
    app.stage.cx.cx.update(crate::main_window::reopen);
    app.post_unhidden();
    assert_eq!(app.calls(), [Unhide, Show]);
    assert_eq!(app.key(), Some(main));
    Ok(())
}

#[test]
fn a_command_that_activates_shows_its_window_in_an_app_the_person_hid() -> TestResult {
    let mut app = Hidden::menu_bar_app()?;
    app.hide();
    app.stage.cx.cx.update(crate::main_window::activate);
    assert_eq!(app.calls(), [Unhide]);
    app.stage.commit(second_window());
    assert_eq!(shown(), [true]);
    Ok(())
}

/// Hide Others in another app and the Dock's Hide run no action of Dekto's.
#[test]
fn an_app_hidden_from_outside_after_it_came_back_stays_hidden() -> TestResult {
    let mut app = Hidden::menu_bar_app()?;
    assert!(!app.stage.cx.simulate_close());
    app.stage.park();
    assert_eq!(app.calls(), [HideMain, GiveFront]);
    // macOS brings it back by itself, for example for a click on its notification.
    app.set_hidden(false);
    app.set_hidden(true);
    app.stage.commit(second_window());
    assert_eq!(app.calls(), []);
    assert_eq!(shown(), [false]);
    Ok(())
}

/// For a moment after Cmd-H `AppKit` still says that the app is in front.
#[test]
fn a_window_that_closes_just_after_the_person_s_hide_gives_no_front() -> TestResult {
    let mut app = Hidden::menu_bar_app()?;
    app.stage.commit(second_window());
    assert!(!app.stage.cx.simulate_close());
    app.stage.park();
    app.hide();
    assert!(app.stage.menu.in_front());
    app.stage.commit(close_second());
    assert_eq!(app.calls(), [HideMain]);
    Ok(())
}

/// The app was hidden again before the message that it came back was handled.
#[test]
fn a_stale_message_shows_nothing() -> TestResult {
    let mut app = Hidden::menu_bar_app()?;
    let main = app.key();
    app.hide();
    app.stage.commit(second_window());
    app.post_unhidden();
    assert_eq!(app.key(), main);
    app.set_hidden(false);
    let second = app.window(SECOND);
    assert_eq!(app.key(), Some(second));
    Ok(())
}
