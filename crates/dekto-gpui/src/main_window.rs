//! What closing the main window does, its part in a menu-bar-only app (TRAY-1 Stage B),
//! and the reveal the status menu's `open` role and the quit driver make in any app.
//!
//! Closing the main window quits the app, so its close button and Close Window ask the quit
//! driver first ([`crate::quit_driver`], QUIT-2): the window closes at once when there is
//! nothing to ask, and otherwise stays until the driver quits.
//!
//! A menu-bar-only app ([`crate::Options::menu_bar_app`]) keeps its main window and only
//! hides it: every path that assumes one main window (the exit, alerts, the held frame,
//! the stop notice, the command target) keeps working on a hidden one. On macOS the
//! process then starts with the Accessory activation policy, so it has no Dock icon; the
//! main window opens hidden without activating the app; its close button and Close
//! Window hide it instead of closing it and never ask, so it is closed only by a quit; and
//! the `open` role, re-opening the app (Finder, Spotlight, Launchpad) and a sheet about to
//! begin on it ([`reveal_for_sheet`]) show it. The status bar adds the fallback item and the
//! appended Quit ([`crate::status_item`]).
//!
//! Hiding and showing are platform calls through [`crate::app_menu::PlatformEffects`],
//! which tests record. The hide is deferred out of the platform callback or action that
//! asks for it, so `AppKit` never orders the window out while GPUI holds its lease.
//!
//! A menu-bar-only app that is in front with none of its windows on screen would keep the
//! keyboard for nothing, so it gives the front back ([`leave_front`]): when its main window
//! hides, or the last window beside it closes. It calls `-[NSApplication hide:]`, as its Hide
//! item does, after which macOS puts the next app in front. That also keeps windows the app
//! opens later off screen. So whatever brings a window up next undoes it first
//! ([`return_from_back`]).

use crate::quit_driver::QuitDriver;
use gpui::{AnyWindowHandle, App, Window, WindowOptions};
use std::cell::Cell;

/// The process's main window and what its close button and Close Window do, a GPUI
/// global from [`install`] on.
struct MainWindow {
    window: AnyWindowHandle,
    /// Decides a close of the window, which quits the app.
    quits: QuitDriver,
    /// In a menu-bar-only app, whose window hides instead of closing, the name the
    /// fallback item and the appended Quit show.
    menu_bar_app: Option<String>,
    /// [`leave_front`] hid the app and nothing has undone it. Never set by the person's
    /// own Hide, which only the person undoes.
    gave_front: Cell<bool>,
}

impl gpui::Global for MainWindow {}

/// The app's name when the process runs as a menu-bar-only app; `None` otherwise.
pub(crate) fn menu_bar_app(cx: &App) -> Option<String> {
    cx.try_global::<MainWindow>()
        .and_then(|main| main.menu_bar_app.clone())
}

/// How the process launches: what `run_process` decides from [`crate::Options`] before
/// the run loop and the main window exist.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum LaunchMode {
    /// A normal app: a Dock icon, and the main window shown and key at launch.
    Windowed,
    /// A menu-bar-only app.
    MenuBarOnly,
}

impl LaunchMode {
    /// The mode `options` ask for on this platform. Only macOS has menu-bar-only apps;
    /// elsewhere status items show nothing, so a hidden window could never be opened and
    /// the app launches windowed.
    pub(crate) fn of(options: &crate::Options) -> Self {
        if cfg!(target_os = "macos") && options.menu_bar_app {
            Self::MenuBarOnly
        } else {
            Self::Windowed
        }
    }

    /// Whether the app starts with the Accessory activation policy, before the run loop:
    /// no Dock icon and no visible app menu.
    #[cfg_attr(
        not(any(test, target_os = "macos")),
        expect(dead_code, reason = "only macOS has an activation policy")
    )]
    pub(crate) fn accessory(self) -> bool {
        self == Self::MenuBarOnly
    }

    /// Whether launch activates the app before the main window opens. A menu-bar-only
    /// app's hidden window takes nothing from the app in front, so a login item steals
    /// no focus.
    pub(crate) fn activates(self) -> bool {
        self == Self::Windowed
    }

    /// The launch window's options: a menu-bar-only app's opens hidden and does not take
    /// focus; a windowed app's are `options` unchanged.
    pub(crate) fn window_options(self, options: WindowOptions) -> WindowOptions {
        match self {
            Self::Windowed => options,
            Self::MenuBarOnly => WindowOptions {
                show: false,
                focus: false,
                ..options
            },
        }
    }
}

/// Makes `window` the process's main window: `quits` decides from now on whether its close
/// button and Close Window close it. With `menu_bar_app`, the app's name, the process is a
/// menu-bar-only app and they hide it instead, and the app gives the front back when its
/// last window leaves the screen. Call once, before the status bar is installed, which
/// reads the mode.
pub(crate) fn install(
    window: AnyWindowHandle,
    menu_bar_app: Option<String>,
    quits: QuitDriver,
    cx: &mut App,
) {
    if menu_bar_app.is_some() {
        // Deferred, so a commit that closes one window and opens another is seen whole.
        cx.on_window_closed(move |cx, _| cx.defer(move |cx| leave_front(window, cx)))
            .detach();
    }
    cx.set_global(MainWindow {
        window,
        quits,
        menu_bar_app,
        gave_front: Cell::new(false),
    });
    // A main window that is already gone has no close button to answer; the app is
    // quitting then.
    let _ = window.update(cx, |_, window, cx| {
        window.on_window_should_close(cx, |_, cx| may_close(cx));
    });
}

/// Whether the main window, which the person asked to close, closes now. If not, it has
/// been hidden or the quit driver decides later. Called inside the window's update.
fn may_close(cx: &mut App) -> bool {
    let Some(main) = cx.try_global::<MainWindow>() else {
        unreachable!("a main window that asks was installed")
    };
    if main.menu_bar_app.is_some() {
        hide(main.window, cx);
        return false;
    }
    main.quits.close_requested(cx)
}

/// Closes `window` as its Close Window item asks, once its session agreed: removes it,
/// unless it is the main window, which does what its close button does.
pub(crate) fn close(window: &mut Window, cx: &mut App) {
    let main = cx
        .try_global::<MainWindow>()
        .is_some_and(|main| main.window == window.window_handle());
    if !main || may_close(cx) {
        window.remove_window();
    }
}

/// Hides `main` after the current update, through the app menu's platform effects, and
/// gives the front back if no other window of the app is on screen.
fn hide(main: AnyWindowHandle, cx: &mut App) {
    let Some(effects) = crate::app_menu::effects(cx) else {
        return;
    };
    cx.defer(move |cx| {
        // A window closed in between has nothing to hide.
        let _ = main.update(cx, |_, window, _| effects.hide_main(window));
        leave_front(main, cx);
    });
}

/// Gives the front back to the app behind a menu-bar-only app that is in front with none of
/// its windows on screen. Nothing while it has a window on screen, which takes the keyboard
/// next; while another app is in front, whose front is not this app's to give; or once
/// `main` is closed, because the app is quitting. Call it with no window update held.
fn leave_front(main: AnyWindowHandle, cx: &mut App) {
    let Some(effects) = crate::app_menu::effects(cx) else {
        return;
    };
    let windows = cx.windows();
    if !effects.in_front() || !windows.contains(&main) {
        return;
    }
    let on_screen = windows.into_iter().any(|window| {
        window
            .update(cx, |_, window, _| effects.on_screen(window))
            .unwrap_or(false)
    });
    if on_screen {
        return;
    }
    cx.global::<MainWindow>().gave_front.set(true);
    effects.give_front(cx);
}

/// Undoes what [`leave_front`] did, if it did and nothing has undone it since, so that the
/// next window to open or show comes on screen. It does not activate the app. An app the
/// person hid stays hidden.
pub(crate) fn return_from_back(cx: &App) {
    if take_gave_front(cx)
        && let Some(effects) = crate::app_menu::effects(cx)
    {
        effects.unhide();
    }
}

/// Forgets that [`leave_front`] hid the app, and returns whether it had. The person's own
/// Hide calls it: from then on the app is hidden because they asked.
pub(crate) fn take_gave_front(cx: &App) -> bool {
    cx.try_global::<MainWindow>()
        .is_some_and(|main| main.gave_front.take())
}

/// Makes the app the one in front, as a status menu's `open` and its commands that
/// `activate` ask, with the windows it opens next on screen. Nothing in a harness that
/// installed no app menu.
pub(crate) fn activate(cx: &mut App) {
    return_from_back(cx);
    if let Some(effects) = crate::app_menu::effects(cx) {
        effects.activate(cx);
    }
}

/// Activates the app and brings `main` to the front and key, shown again if it was
/// hidden: what the status menu's `open` role does in any app.
pub(crate) fn reveal(main: AnyWindowHandle, cx: &mut App) {
    activate(cx);
    let effects = crate::app_menu::effects(cx);
    // A closed main window has nothing to show; the app is quitting then.
    let _ = main.update(cx, |_, window, _| match &effects {
        Some(effects) => effects.show_main(window),
        None => window.activate_window(),
    });
}

/// Makes sure the person sees the sheet that is about to begin on a menu-bar-only app's
/// `main` window, an alert, About or a file panel: if the window is not on screen, shows it
/// and activates the app, as [`reveal`] does. Otherwise the app would wait for an answer to
/// a sheet nobody can see, without even a Dock icon to show for it. A window on screen, if
/// only behind another app's, stays as it is. Nothing in any other app. Call it with no
/// window update held.
pub(crate) fn reveal_for_sheet(main: AnyWindowHandle, cx: &mut App) {
    if menu_bar_app(cx).is_none() {
        return;
    }
    let Some(effects) = crate::app_menu::effects(cx) else {
        return;
    };
    // A closed window gets no sheet either, which the caller finds out next.
    let hidden = main
        .update(cx, |_, window, _| !effects.on_screen(window))
        .unwrap_or(false);
    if hidden {
        reveal(main, cx);
    }
}

/// Shows the main window of a menu-bar-only app when the person opens the running app
/// again; the platform asks only while no window is visible. Nothing in any other app.
pub(crate) fn reopen(cx: &mut App) {
    if let Some(main) = cx.try_global::<MainWindow>()
        && main.menu_bar_app.is_some()
    {
        reveal(main.window, cx);
    }
}
