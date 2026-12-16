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
//! item does, after which macOS puts the next app in front. Whatever brings a window up
//! next undoes it first ([`return_from_back`]).
//!
//! In any app, one that the person hid stays hidden when it opens a window. `AppKit` does
//! not see to that: putting any window of a hidden app on screen unhides the whole app. So
//! a window opened meanwhile stays off screen ([`hold`]) and comes up when the app does
//! (`follow_unhide`, which only macOS has).

use crate::quit_driver::QuitDriver;
use gpui::{AnyWindowHandle, App, Window, WindowOptions};
use std::cell::{Cell, RefCell};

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
    /// The windows opened while the person had the app hidden, in open order, until the app
    /// comes back ([`hold`]). One that closed meanwhile may still be among them.
    held: RefCell<Vec<AnyWindowHandle>>,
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
        held: RefCell::default(),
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
/// next; while another app is in front, whose front is not this app's to give; while the
/// app is hidden, which for a moment after the person's Hide it is although still in front;
/// or once `main` is closed, because the app is quitting. Call it with no window update held.
fn leave_front(main: AnyWindowHandle, cx: &mut App) {
    let Some(effects) = crate::app_menu::effects(cx) else {
        return;
    };
    let windows = cx.windows();
    if !effects.in_front() || effects.hidden() || !windows.contains(&main) {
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

/// Whether the person has the app hidden, so a window it opens now must not be put on
/// screen: call [`return_from_back`] first, which ends Dekto's own hiding, and [`hold`] the
/// window then. Never in a harness that installed no app menu or main window.
pub(crate) fn hidden_by_person(cx: &App) -> bool {
    cx.has_global::<MainWindow>()
        && crate::app_menu::effects(cx).is_some_and(|effects| effects.hidden())
}

/// Keeps `window`, which was opened off screen because [`hidden_by_person`], until the app
/// comes back, which shows it. At most the app's open windows are kept.
pub(crate) fn hold(window: AnyWindowHandle, cx: &App) {
    let Some(main) = cx.try_global::<MainWindow>() else {
        unreachable!("only an app with a main window is hidden by the person")
    };
    let open = cx.windows();
    let mut held = main.held.borrow_mut();
    held.retain(|window| open.contains(window));
    held.push(window);
}

/// Shows the windows [`hold`] kept, in open order, so the last one is in front and key as
/// if the app had not been hidden.
fn show_held(cx: &mut App) {
    let Some(main) = cx.try_global::<MainWindow>() else {
        return;
    };
    for window in main.held.take() {
        // A window closed while the app was hidden has nothing to show.
        let _ = window.update(cx, |_, window, _| window.activate_window());
    }
}

/// The name of the notification `AppKit` posts once a hidden app has come back, however it
/// did: Dekto's own calls, an activation, Show All, or a window put on screen. It is the
/// value of `NSApplicationDidUnhideNotification`, spelled out because reading that symbol
/// would be `unsafe`.
#[cfg(target_os = "macos")]
pub(crate) fn did_unhide() -> &'static objc2_foundation::NSString {
    objc2_foundation::ns_string!("NSApplicationDidUnhideNotification")
}

/// Acts each time the app comes back from being hidden, whatever brought it back: the
/// person, macOS or Dekto. `center` is where `AppKit` posts that, the default center in the
/// app. Call once, after [`install`].
#[cfg(target_os = "macos")]
pub(crate) fn follow_unhide(
    center: objc2::rc::Retained<objc2_foundation::NSNotificationCenter>,
    cx: &App,
) {
    // One pending message is enough: what it starts reads the app's state afresh.
    let (posts, unhides) = async_channel::bounded(1);
    let observer = crate::non_blinking::observe_name(center, did_unhide(), posts);
    cx.spawn(async move |cx| {
        // Registered as long as the task runs, which is until the process ends.
        let _observer = observer;
        while unhides.recv().await.is_ok() {
            cx.update(unhidden);
        }
    })
    .detach();
}

/// The app came back: [`leave_front`]'s hiding is over even if Dekto did not end it, so a
/// hide after this one is the person's, and the windows held meanwhile come on screen.
/// Nothing if it was hidden again before this ran.
#[cfg(target_os = "macos")]
fn unhidden(cx: &mut App) {
    if crate::app_menu::effects(cx).is_none_or(|effects| effects.hidden()) {
        return;
    }
    take_gave_front(cx);
    show_held(cx);
}

/// Makes the app the one in front, as a status menu's `open` and its commands that
/// `activate` ask, with the windows it opens next on screen: the person asked for it, so
/// this ends their own Hide too. Nothing in a harness that installed no app menu.
pub(crate) fn activate(cx: &mut App) {
    take_gave_front(cx);
    let Some(effects) = crate::app_menu::effects(cx) else {
        return;
    };
    if effects.hidden() {
        effects.unhide();
    }
    effects.activate(cx);
    // Now and not from `unhidden`, so that the window the caller shows next is in front.
    show_held(cx);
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
