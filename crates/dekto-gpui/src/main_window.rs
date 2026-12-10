//! The main window's part in a menu-bar-only app (TRAY-1 Stage B), and the reveal the
//! status menu's `open` role makes in any app.
//!
//! A menu-bar-only app ([`crate::Options::menu_bar_app`]) keeps its main window and only
//! hides it: every path that assumes one main window (the exit, alerts, the held frame,
//! the stop notice, the command target) keeps working on a hidden one. On macOS the
//! process then starts with the Accessory activation policy, so it has no Dock icon; the
//! main window opens hidden without activating the app; its close button and Close
//! Window hide it instead of closing it, so it is closed only by a quit; and the `open`
//! role and re-opening the app (Finder, Spotlight, Launchpad) show it. The status bar
//! adds the fallback item and the appended Quit ([`crate::status_item`]).
//!
//! Hiding and showing are platform calls through [`crate::app_menu::PlatformEffects`], which tests record.
//! The hide is deferred out of the platform callback or action that asks for it, so
//! `AppKit` never orders the window out while GPUI holds its lease.

use gpui::{AnyWindowHandle, App, Window, WindowOptions};

/// Present as a GPUI global exactly when the process runs as a menu-bar-only app.
pub(crate) struct MenuBarApp {
    /// The process's main window, which hides instead of closing.
    main: AnyWindowHandle,
    /// The name the fallback item and the appended Quit show.
    app_name: String,
}

impl gpui::Global for MenuBarApp {}

impl MenuBarApp {
    /// The app's name when the process runs as a menu-bar-only app; `None` otherwise.
    pub(crate) fn app_name(cx: &App) -> Option<String> {
        cx.try_global::<Self>().map(|app| app.app_name.clone())
    }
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

/// Makes the process a menu-bar-only app whose main window is `main`, named `app_name`:
/// the window's close button hides it from now on. Call before the status bar is
/// installed, which reads the mode.
pub(crate) fn install(main: AnyWindowHandle, app_name: String, cx: &mut App) {
    cx.set_global(MenuBarApp { main, app_name });
    // A main window that is already gone has no close button to answer; the app is
    // quitting then.
    let _ = main.update(cx, |_, window, cx| {
        window.on_window_should_close(cx, move |_, cx| {
            hide(main, cx);
            false
        });
    });
}

/// Closes `window` as its Close Window item asks, once its session agreed: removes it,
/// unless it is the main window of a menu-bar-only app, which hides.
pub(crate) fn close(window: &mut Window, cx: &mut App) {
    match cx.try_global::<MenuBarApp>() {
        Some(app) if app.main == window.window_handle() => hide(app.main, cx),
        _ => window.remove_window(),
    }
}

/// Hides `main` after the current update, through the app menu's platform effects.
fn hide(main: AnyWindowHandle, cx: &mut App) {
    let Some(effects) = crate::app_menu::effects(cx) else {
        return;
    };
    cx.defer(move |cx| {
        // A window closed in between has nothing to hide.
        let _ = main.update(cx, |_, window, _| effects.hide_main(window));
    });
}

/// Activates the app and brings `main` to the front and key, shown again if it was
/// hidden: what the status menu's `open` role does in any app.
pub(crate) fn reveal(main: AnyWindowHandle, cx: &mut App) {
    let effects = crate::app_menu::effects(cx);
    if let Some(effects) = &effects {
        effects.activate(cx);
    }
    // A closed main window has nothing to show; the app is quitting then.
    let _ = main.update(cx, |_, window, _| match &effects {
        Some(effects) => effects.show_main(window),
        None => window.activate_window(),
    });
}

/// Shows the main window of a menu-bar-only app when the person opens the running app
/// again; the platform asks only while no window is visible. Nothing in any other app.
pub(crate) fn reopen(cx: &mut App) {
    if let Some(main) = cx.try_global::<MenuBarApp>().map(|app| app.main) {
        reveal(main, cx);
    }
}
