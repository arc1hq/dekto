//! The native default app menu bar installed for every app (stage 0, no JS API).
//!
//! Shortcuts are label-only: every binding carries a context predicate that no Tansy
//! element ever declares, so GPUI never matches one at key time and key routing stays
//! exactly as before (JS `key_down`, then the focused `TextInput`). The macOS backend
//! still shows each binding as its item's key equivalent, because it falls back to an
//! action's first binding when none matches its default context. A key nobody
//! consumed then reaches the menu bar, where `AppKit` validates the item and dispatches
//! its action.
//!
//! Items whose action has no listener are unavailable, so the native menu shows them
//! disabled. The Surface registers each Edit item's listener only while the item
//! applies to the focused `TextInput`, with window items and About gated by sheet state.

use gpui::{Action, App, KeyBinding, KeyBindingContextPredicate, Menu, MenuItem, OsAction, Window};
use std::rc::Rc;

gpui::actions!(
    tansy,
    [
        /// Quits the app through the platform's normal termination path.
        Quit,
        /// Shows the native About sheet.
        About,
        /// Hides the app.
        Hide,
        /// Hides every other app.
        HideOthers,
        /// Shows every hidden app.
        ShowAll,
        /// Undoes the focused text input's last edit.
        Undo,
        /// Redoes the focused text input's last undone edit.
        Redo,
        /// Cuts the focused text input's selection.
        Cut,
        /// Copies the focused text input's selection.
        Copy,
        /// Pastes into the focused text input.
        Paste,
        /// Selects all of the focused text input's text.
        SelectAll,
        /// Minimizes the window.
        Minimize,
        /// Zooms the window.
        Zoom,
        /// Closes the window.
        CloseWindow,
    ]
);

/// The context identifier every menu binding requires. No Tansy element declares it,
/// so no binding ever matches at key time.
pub(crate) const LABEL_CONTEXT: &str = "tansy_menu_label";

/// A menu shortcut that failed to load. Every default shortcut is a compile-time
/// constant that a test loads, so this is reachable only through a broken build.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum MenuError {
    /// The label-only context predicate did not parse.
    #[error("menu shortcut context {context:?} did not parse: {reason}")]
    Context {
        /// The predicate source.
        context: &'static str,
        /// GPUI's description of the parse failure.
        reason: String,
    },
    /// A shortcut's keystrokes did not parse.
    #[error("menu shortcut {keys:?} for {action} has an invalid keystroke {keystroke:?}")]
    Shortcut {
        /// The action the shortcut is for.
        action: &'static str,
        /// The shortcut source.
        keys: &'static str,
        /// The keystroke GPUI rejected.
        keystroke: String,
    },
}

/// The platform calls the default menu makes. Production uses [`Native`]; tests
/// substitute counters, because GPUI's test platform does not implement these effects.
pub(crate) trait PlatformEffects {
    /// Asks the platform to terminate the app. On macOS this ends in
    /// `applicationWillTerminate:`, which runs Tansy's `on_app_quit` teardown.
    fn quit(&self, cx: &mut App);

    /// Hides the app.
    fn hide(&self, cx: &mut App);

    /// Hides every other app.
    fn hide_others(&self, cx: &mut App);

    /// Shows every hidden app.
    fn show_all(&self, cx: &mut App);

    /// Minimizes the selected window.
    fn minimize(&self, window: &Window);

    /// Toggles the selected window's zoom.
    fn zoom(&self, window: &Window);
}

/// The real platform calls. Quit goes through the runner's exit, which ends an
/// attached alert sheet first.
pub(crate) struct Native {
    pub(crate) exit: crate::application::Exit,
}

impl PlatformEffects for Native {
    fn quit(&self, cx: &mut App) {
        self.exit.quit(cx);
    }

    fn hide(&self, cx: &mut App) {
        cx.hide();
    }

    fn hide_others(&self, cx: &mut App) {
        cx.hide_other_apps();
    }

    fn show_all(&self, cx: &mut App) {
        cx.unhide_other_apps();
    }

    fn minimize(&self, window: &Window) {
        window.minimize_window();
    }

    fn zoom(&self, window: &Window) {
        window.zoom_window();
    }
}

/// Window menu configuration shared by the Surface listeners.
pub(crate) struct WindowMenu {
    pub(crate) app_name: String,
    pub(crate) effects: Rc<dyn PlatformEffects>,
}

impl gpui::Global for WindowMenu {}

/// One shortcut before loading: its keystrokes and the action it labels.
pub(crate) struct Shortcut {
    pub(crate) keys: &'static str,
    pub(crate) action: Box<dyn Action>,
}

impl Shortcut {
    fn new(keys: &'static str, action: impl Action) -> Self {
        Self {
            keys,
            action: Box::new(action),
        }
    }
}

/// Every default shortcut, in menu order.
pub(crate) fn default_shortcuts() -> Vec<Shortcut> {
    vec![
        Shortcut::new("cmd-h", Hide),
        Shortcut::new("alt-cmd-h", HideOthers),
        Shortcut::new("cmd-q", Quit),
        Shortcut::new("cmd-z", Undo),
        Shortcut::new("cmd-shift-z", Redo),
        Shortcut::new("cmd-x", Cut),
        Shortcut::new("cmd-c", Copy),
        Shortcut::new("cmd-v", Paste),
        Shortcut::new("cmd-a", SelectAll),
        Shortcut::new("cmd-m", Minimize),
        Shortcut::new("cmd-w", CloseWindow),
    ]
}

/// Loads `shortcuts` as label-only bindings, through GPUI's fallible constructors
/// only (`KeyBinding::new` unwraps).
///
/// # Errors
/// Returns the first predicate or keystroke that does not parse.
pub(crate) fn bindings(shortcuts: Vec<Shortcut>, cx: &App) -> Result<Vec<KeyBinding>, MenuError> {
    let predicate =
        KeyBindingContextPredicate::parse(LABEL_CONTEXT).map_err(|error| MenuError::Context {
            context: LABEL_CONTEXT,
            reason: error.to_string(),
        })?;
    let predicate = Rc::new(predicate);
    shortcuts
        .into_iter()
        .map(|shortcut| {
            let action = shortcut.action.name();
            KeyBinding::load(
                shortcut.keys,
                shortcut.action,
                Some(predicate.clone()),
                false,
                None,
                cx,
            )
            .map_err(|error| MenuError::Shortcut {
                action,
                keys: shortcut.keys,
                keystroke: error.keystroke,
            })
        })
        .collect()
}

/// The default menu bar. `app_name` labels the app menu's Hide and Quit items; the
/// menu's own bold title is chosen by `AppKit`, not by this name.
pub(crate) fn menus(app_name: &str) -> Vec<Menu> {
    vec![
        Menu::new(app_name.to_owned()).items([
            MenuItem::action(format!("About {app_name}"), About),
            MenuItem::separator(),
            MenuItem::os_submenu("Services", gpui::SystemMenuType::Services),
            MenuItem::separator(),
            MenuItem::action(format!("Hide {app_name}"), Hide),
            MenuItem::action("Hide Others", HideOthers),
            MenuItem::action("Show All", ShowAll),
            MenuItem::separator(),
            MenuItem::action(format!("Quit {app_name}"), Quit),
        ]),
        Menu::new("Edit").items([
            MenuItem::os_action("Undo", Undo, OsAction::Undo),
            MenuItem::os_action("Redo", Redo, OsAction::Redo),
            MenuItem::separator(),
            MenuItem::os_action("Cut", Cut, OsAction::Cut),
            MenuItem::os_action("Copy", Copy, OsAction::Copy),
            MenuItem::os_action("Paste", Paste, OsAction::Paste),
            MenuItem::os_action("Select All", SelectAll, OsAction::SelectAll),
        ]),
        // AppKit makes the menu named exactly "Window" the app's window list.
        Menu::new("Window").items([
            MenuItem::action("Minimize", Minimize),
            MenuItem::action("Zoom", Zoom),
            MenuItem::separator(),
            MenuItem::action("Close Window", CloseWindow),
        ]),
    ]
}

/// Installs the default menu bar, its label-only shortcuts and the app-level listeners.
///
/// # Errors
/// Returns a [`MenuError`] before changing anything if a default shortcut does not load.
pub(crate) fn install(
    cx: &mut App,
    app_name: &str,
    effects: Rc<dyn PlatformEffects>,
) -> Result<(), MenuError> {
    install_shortcuts(cx, app_name, effects, default_shortcuts())
}

/// [`install`] with an explicit shortcut table, so a test can prove a bad one fails
/// before any side effect.
pub(crate) fn install_shortcuts(
    cx: &mut App,
    app_name: &str,
    effects: Rc<dyn PlatformEffects>,
    shortcuts: Vec<Shortcut>,
) -> Result<(), MenuError> {
    let bindings = bindings(shortcuts, cx)?;
    cx.set_global(WindowMenu {
        app_name: app_name.to_owned(),
        effects: effects.clone(),
    });
    // App-level listeners: available with no window, no focus and an alert sheet up,
    // and they never wait on JS.
    let quit = effects.clone();
    cx.on_action(move |_: &Quit, cx| quit.quit(cx));
    let hide = effects.clone();
    cx.on_action(move |_: &Hide, cx| hide.hide(cx));
    let hide_others = effects.clone();
    cx.on_action(move |_: &HideOthers, cx| hide_others.hide_others(cx));
    cx.on_action(move |_: &ShowAll, cx| effects.show_all(cx));
    // The macOS backend reads key equivalents from the keymap while building the bar.
    cx.bind_keys(bindings);
    cx.set_menus(menus(app_name));
    Ok(())
}

/// Counts each platform call instead of making it.
#[cfg(any(test, feature = "test-support"))]
#[derive(Default)]
pub(crate) struct Recorded {
    counts: std::cell::Cell<crate::headless::MenuEffects>,
    pub(crate) minimizes: std::cell::Cell<usize>,
    pub(crate) zooms: std::cell::Cell<usize>,
}

#[cfg(any(test, feature = "test-support"))]
impl Recorded {
    /// The calls made so far.
    pub(crate) fn counts(&self) -> crate::headless::MenuEffects {
        self.counts.get()
    }

    fn record(&self, change: impl FnOnce(&mut crate::headless::MenuEffects)) {
        let mut counts = self.counts.get();
        change(&mut counts);
        self.counts.set(counts);
    }
}

#[cfg(any(test, feature = "test-support"))]
impl PlatformEffects for Recorded {
    fn quit(&self, _: &mut App) {
        self.record(|counts| counts.quit += 1);
    }

    fn hide(&self, _: &mut App) {
        self.record(|counts| counts.hide += 1);
    }

    fn hide_others(&self, _: &mut App) {
        self.record(|counts| counts.hide_others += 1);
    }

    fn show_all(&self, _: &mut App) {
        self.record(|counts| counts.show_all += 1);
    }

    fn minimize(&self, _: &Window) {
        self.minimizes.set(self.minimizes.get() + 1);
    }

    fn zoom(&self, _: &Window) {
        self.zooms.set(self.zooms.get() + 1);
    }
}
