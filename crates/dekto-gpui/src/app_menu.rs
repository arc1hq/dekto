//! The native default menu bar and bounded mapping of validated JS declarations.
//!
//! Shortcuts are label-only: every binding carries a context predicate that no Dekto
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

pub(crate) mod develop;

gpui::actions!(
    dekto,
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

/// The context identifier every menu binding requires. No Dekto element declares it,
/// so no binding ever matches at key time.
pub(crate) const LABEL_CONTEXT: &str = "dekto_menu_label";

/// A menu shortcut that failed to load. Defaults and the validated declaration grammar
/// are exhaustively tested, so this indicates a broken internal contract.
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

/// The platform calls the default menu and the status menus make. Production uses
/// [`Native`]; tests substitute counters, because GPUI's test platform does not implement
/// these effects.
pub(crate) trait PlatformEffects {
    /// The person asked to quit from a menu: the app is asked first if it wants to be
    /// (QUIT-2). A quit that goes on asks the platform to terminate the app, which on
    /// macOS ends in `applicationWillTerminate:`, which runs Dekto's `on_app_quit`
    /// teardown.
    fn quit(&self, cx: &mut App);

    /// Makes the app the frontmost one, even while another app is active, as a status
    /// menu's `open` and `activates` choices ask (TRAY-1).
    fn activate(&self, cx: &mut App);

    /// Hides the app.
    fn hide(&self, cx: &mut App);

    /// Hides every other app.
    fn hide_others(&self, cx: &mut App);

    /// Shows every hidden app.
    fn show_all(&self, cx: &mut App);

    /// Minimizes the selected window.
    fn minimize(&self, window: &Window);

    /// Applies the retained title and edited indicator without involving JS.
    fn window_declaration(&self, window: &mut Window, title: &str, edited: bool) {
        window.set_window_title(title);
        window.set_window_edited(edited);
    }

    /// Toggles the selected window's zoom.
    fn zoom(&self, window: &Window);

    /// Hides the main window of a menu-bar-only app without closing it: its session
    /// keeps running in it, and [`PlatformEffects::show_main`] shows it again (TRAY-1).
    fn hide_main(&self, window: &Window) {
        // `orderOut:` takes the window off screen and keeps it, unlike a close. A window
        // with no AppKit view (GPUI's test window) has nothing to hide.
        #[cfg(target_os = "macos")]
        if let Some(native) = crate::appkit::native_window(window) {
            native.window.orderOut(None);
        }
        #[cfg(not(target_os = "macos"))]
        let _ = window;
    }

    /// Shows the main window, hidden or not, in front and key, as the status menu's
    /// `open` role and re-opening a menu-bar-only app ask (TRAY-1). The app is activated
    /// first, separately.
    fn show_main(&self, window: &Window) {
        window.activate_window();
    }

    /// Whether the app is the one in front, whose windows take the keyboard.
    fn in_front(&self) -> bool {
        #[cfg(target_os = "macos")]
        let in_front = application().is_some_and(|application| application.isActive());
        #[cfg(not(target_os = "macos"))]
        let in_front = false;
        in_front
    }

    /// Whether `window` is on screen, if only behind another: not one that is hidden,
    /// closed or in the Dock.
    fn on_screen(&self, window: &Window) -> bool {
        #[cfg(target_os = "macos")]
        let on_screen =
            crate::appkit::native_window(window).is_some_and(|native| native.window.isVisible());
        #[cfg(not(target_os = "macos"))]
        let on_screen = {
            let _ = window;
            true
        };
        on_screen
    }

    /// Gives the front to the app behind this one, for a menu-bar-only app with no window
    /// on screen (TRAY-1). Until [`PlatformEffects::unhide`] or an activation, the app is
    /// hidden, so a window it opens stays off screen.
    fn give_front(&self, cx: &mut App) {
        // What the app menu's Hide does: macOS then activates the next app. Of the other
        // candidates, `NSApplication.h` says that `yieldActivationToApplication:` activates
        // nothing, and does not say what `deactivate` does.
        cx.hide();
    }

    /// Whether the app is hidden, whoever hid it: the person with Cmd-H, Hide Others or the
    /// Dock, or [`PlatformEffects::give_front`].
    fn hidden(&self) -> bool {
        #[cfg(target_os = "macos")]
        let hidden = application().is_some_and(|application| application.isHidden());
        #[cfg(not(target_os = "macos"))]
        let hidden = false;
        hidden
    }

    /// Brings a hidden app's windows back on screen without activating the app.
    fn unhide(&self) {
        #[cfg(target_os = "macos")]
        if let Some(application) = application() {
            application.unhideWithoutActivation();
        }
    }
}

/// The running application; `None` off the main thread, where no effect is asked for.
#[cfg(target_os = "macos")]
fn application() -> Option<objc2::rc::Retained<objc2_app_kit::NSApplication>> {
    objc2::MainThreadMarker::new().map(objc2_app_kit::NSApplication::sharedApplication)
}

/// The real platform calls. Quit goes through the process's quit driver.
pub(crate) struct Native {
    pub(crate) quits: crate::quit_driver::QuitDriver,
}

impl PlatformEffects for Native {
    fn quit(&self, cx: &mut App) {
        self.quits.request(cx);
    }

    fn activate(&self, cx: &mut App) {
        cx.activate(true);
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

/// The app-level platform calls the installed app menu makes, which the status menus
/// and the main window's menu-bar-app paths share; `None` in a harness that installed no
/// app menu.
pub(crate) fn effects(cx: &App) -> Option<Rc<dyn PlatformEffects>> {
    cx.try_global::<WindowMenu>()
        .map(|menu| menu.effects.clone())
}

/// Window menu configuration shared by the Surface listeners.
pub(crate) struct WindowMenu {
    pub(crate) app_name: String,
    pub(crate) effects: Rc<dyn PlatformEffects>,
}

impl gpui::Global for WindowMenu {}

/// The sole native window's current event destination, installed with each surface.
pub(crate) struct CommandTarget {
    /// The surface of the session that declares the menu bar and receives selections.
    pub(crate) session: gpui::EntityId,
    pub(crate) root: dekto_core::NodeId,
    pub(crate) event: crate::application::EventCallback,
}

impl gpui::Global for CommandTarget {}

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

/// Installs the default menu bar, its label-only shortcuts and the app-level listeners. The
/// bar has the `Develop` menu if [`develop::install`] was given one before.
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
    mut shortcuts: Vec<Shortcut>,
) -> Result<(), MenuError> {
    shortcuts.extend(develop::shortcut(std::iter::empty(), cx));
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
    cx.on_action(move |_: &Hide, cx| {
        crate::main_window::take_gave_front(cx);
        hide.hide(cx);
    });
    let hide_others = effects.clone();
    cx.on_action(move |_: &HideOthers, cx| hide_others.hide_others(cx));
    cx.on_action(move |_: &ShowAll, cx| effects.show_all(cx));
    cx.on_action(|action: &MenuCommand, cx| post_selection(action.item, action.session, cx));
    cx.on_action(|action: &MenuUnboundCommand, cx| {
        post_selection(action.item, action.session, cx);
    });
    // The macOS backend reads key equivalents from the keymap while building the bar.
    cx.bind_keys(bindings);
    cx.set_menus(menus(app_name).into_iter().chain(develop::menu(cx)));
    Ok(())
}

fn post_selection(item: dekto_core::MenuItemToken, session: Option<gpui::EntityId>, cx: &App) {
    // The startup bar precedes the window and its event destination. An item of a
    // replaced session's bar can still arrive (the user had its menu open), and its
    // token may name another item of the running session.
    if let Some(target) = cx.try_global::<CommandTarget>()
        && session == Some(target.session)
    {
        (target.event)(dekto_core::Event {
            node: target.root,
            kind: dekto_core::EventKind::MenuSelect { item },
        });
    }
}

/// Counts each platform call instead of making it; Quit also goes through `quits`, if it
/// has one.
#[cfg(any(test, feature = "test-support"))]
pub(crate) struct Recorded {
    counts: std::cell::Cell<crate::headless::MenuEffects>,
    quits: Option<crate::quit_driver::QuitDriver>,
    pub(crate) minimizes: std::cell::Cell<usize>,
    pub(crate) zooms: std::cell::Cell<usize>,
    pub(crate) window_declarations: std::cell::RefCell<Vec<dekto_core::WindowDeclaration>>,
    /// Every hide and show of the main window and every time the app gave the front back
    /// and returned, in order.
    pub(crate) main_window: std::cell::RefCell<Vec<crate::headless::MainWindowCall>>,
    /// Whether the app is in front: at first, after an activation, and until it gives the
    /// front back or a test clears it, as another app coming to the front does.
    pub(crate) in_front: std::cell::Cell<bool>,
    /// Whether the app is hidden: after a hide and after it gave the front back, until it
    /// is unhidden or shows its main window. A test sets it as another app's Hide Others
    /// does.
    pub(crate) hidden: std::cell::Cell<bool>,
    /// The main window while it is hidden; no effect takes another window off screen.
    main_hidden: std::cell::Cell<Option<gpui::WindowId>>,
}

#[cfg(any(test, feature = "test-support"))]
impl Default for Recorded {
    fn default() -> Self {
        Self {
            counts: std::cell::Cell::default(),
            quits: None,
            minimizes: std::cell::Cell::default(),
            zooms: std::cell::Cell::default(),
            window_declarations: std::cell::RefCell::default(),
            main_window: std::cell::RefCell::default(),
            in_front: std::cell::Cell::new(true),
            hidden: std::cell::Cell::default(),
            main_hidden: std::cell::Cell::default(),
        }
    }
}

#[cfg(any(test, feature = "test-support"))]
impl Recorded {
    /// A recorder whose Quit goes on through `quits`, as [`Native`]'s does.
    pub(crate) fn quitting(quits: crate::quit_driver::QuitDriver) -> Self {
        Self {
            quits: Some(quits),
            ..Self::default()
        }
    }

    /// The calls made so far.
    pub(crate) fn counts(&self) -> crate::headless::MenuEffects {
        self.counts.get()
    }

    fn call(&self, call: crate::headless::MainWindowCall) {
        self.main_window.borrow_mut().push(call);
    }

    fn record(&self, change: impl FnOnce(&mut crate::headless::MenuEffects)) {
        let mut counts = self.counts.get();
        change(&mut counts);
        self.counts.set(counts);
    }
}

#[cfg(any(test, feature = "test-support"))]
impl PlatformEffects for Recorded {
    fn window_declaration(&self, _: &mut Window, title: &str, edited: bool) {
        self.window_declarations
            .borrow_mut()
            .push(dekto_core::WindowDeclaration {
                title: title.into(),
                edited,
            });
    }

    fn quit(&self, cx: &mut App) {
        self.record(|counts| counts.quit += 1);
        if let Some(quits) = &self.quits {
            quits.request(cx);
        }
    }

    fn activate(&self, _: &mut App) {
        self.record(|counts| counts.activate += 1);
        self.in_front.set(true);
    }

    fn hide(&self, _: &mut App) {
        self.record(|counts| counts.hide += 1);
        self.hidden.set(true);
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

    fn hide_main(&self, window: &Window) {
        self.call(crate::headless::MainWindowCall::Hide);
        self.main_hidden
            .set(Some(window.window_handle().window_id()));
    }

    /// Records the show, then shows the test window as production does, so a test sees
    /// it become active.
    fn show_main(&self, window: &Window) {
        self.call(crate::headless::MainWindowCall::Show);
        self.main_hidden.set(None);
        self.hidden.set(false);
        window.activate_window();
    }

    fn in_front(&self) -> bool {
        self.in_front.get()
    }

    fn on_screen(&self, window: &Window) -> bool {
        !self.hidden.get() && self.main_hidden.get() != Some(window.window_handle().window_id())
    }

    fn give_front(&self, _: &mut App) {
        self.call(crate::headless::MainWindowCall::GiveFront);
        self.in_front.set(false);
        self.hidden.set(true);
    }

    fn hidden(&self) -> bool {
        self.hidden.get()
    }

    fn unhide(&self) {
        self.call(crate::headless::MainWindowCall::Unhide);
        self.hidden.set(false);
    }
}

/// A validated custom selection; its listener deliberately also accepts stale tokens of
/// the running session, whose JS filters them.
#[derive(Clone, Debug, Action)]
#[action(namespace = dekto, no_json)]
pub(crate) struct MenuCommand {
    pub(crate) item: dekto_core::MenuItemToken,
    /// The declaring session's surface; GPUI keeps every past menu item's action.
    pub(crate) session: Option<gpui::EntityId>,
}

/// No listener may be registered for this type: `AppKit` ignores the disabled flag.
#[derive(Clone, Debug, Action)]
#[action(namespace = dekto, no_json)]
pub(crate) struct MenuDisabled {
    pub(crate) item: dekto_core::MenuItemToken,
}

/// An enabled command without a shortcut; its type never enters the keymap.
#[derive(Clone, Debug, PartialEq, Action)]
#[action(namespace = dekto, no_json)]
pub(crate) struct MenuUnboundCommand {
    pub(crate) item: dekto_core::MenuItemToken,
    /// The declaring session's surface; GPUI keeps every past menu item's action.
    pub(crate) session: Option<gpui::EntityId>,
}

/// A disabled command without a shortcut; it has neither bindings nor listeners.
#[derive(Clone, Debug, PartialEq, Action)]
#[action(namespace = dekto, no_json)]
pub(crate) struct MenuUnboundDisabled {
    pub(crate) item: dekto_core::MenuItemToken,
}

#[cfg(test)]
thread_local! {
    // Thread-local counting isolates concurrent tests without timing or locks.
    pub(crate) static PAYLOAD_COMPARISONS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

impl PartialEq for MenuCommand {
    fn eq(&self, other: &Self) -> bool {
        test_count!(PAYLOAD_COMPARISONS);
        self.item == other.item && self.session == other.session
    }
}

impl PartialEq for MenuDisabled {
    fn eq(&self, other: &Self) -> bool {
        test_count!(PAYLOAD_COMPARISONS);
        self.item == other.item
    }
}

/// Converts only the closed, core-validated shortcut grammar to GPUI syntax.
pub(crate) fn shortcut_keys(shortcut: &dekto_core::MenuShortcut) -> String {
    use dekto_core::MenuModifier;
    let mut keys = String::new();
    for modifier in &shortcut.mods {
        keys.push_str(match modifier {
            MenuModifier::Cmd => "cmd-",
            MenuModifier::Ctrl => "ctrl-",
            MenuModifier::Alt => "alt-",
            MenuModifier::Shift => "shift-",
        });
    }
    keys.push_str(&shortcut.key);
    keys
}

fn role_item(role: dekto_core::MenuRole, app_name: &str) -> MenuItem {
    use dekto_core::MenuRole;
    match role {
        MenuRole::About => MenuItem::action(format!("About {app_name}"), About),
        MenuRole::Hide => MenuItem::action(format!("Hide {app_name}"), Hide),
        MenuRole::HideOthers => MenuItem::action("Hide Others", HideOthers),
        MenuRole::ShowAll => MenuItem::action("Show All", ShowAll),
        MenuRole::Quit => MenuItem::action(format!("Quit {app_name}"), Quit),
        MenuRole::Undo => MenuItem::os_action("Undo", Undo, OsAction::Undo),
        MenuRole::Redo => MenuItem::os_action("Redo", Redo, OsAction::Redo),
        MenuRole::Cut => MenuItem::os_action("Cut", Cut, OsAction::Cut),
        MenuRole::Copy => MenuItem::os_action("Copy", Copy, OsAction::Copy),
        MenuRole::Paste => MenuItem::os_action("Paste", Paste, OsAction::Paste),
        MenuRole::SelectAll => MenuItem::os_action("Select All", SelectAll, OsAction::SelectAll),
        MenuRole::Minimize => MenuItem::action("Minimize", Minimize),
        MenuRole::Zoom => MenuItem::action("Zoom", Zoom),
        MenuRole::Close => MenuItem::action("Close Window", CloseWindow),
        MenuRole::Services => MenuItem::os_submenu("Services", gpui::SystemMenuType::Services),
    }
}

fn map_items(
    items: &[dekto_core::MenuItem],
    app_name: &str,
    session: Option<gpui::EntityId>,
    shortcuts: &mut Vec<(String, Box<dyn Action>)>,
) -> Vec<MenuItem> {
    items
        .iter()
        .map(|entry| match entry {
            dekto_core::MenuItem::Command {
                item,
                label,
                shortcut,
                checked,
                disabled,
            } => {
                let action: Box<dyn Action> = if shortcut.is_none() {
                    if *disabled {
                        Box::new(MenuUnboundDisabled { item: *item })
                    } else {
                        Box::new(MenuUnboundCommand {
                            item: *item,
                            session,
                        })
                    }
                } else if *disabled {
                    Box::new(MenuDisabled { item: *item })
                } else {
                    Box::new(MenuCommand {
                        item: *item,
                        session,
                    })
                };
                if let Some(shortcut) = shortcut {
                    shortcuts.push((shortcut_keys(shortcut), action.boxed_clone()));
                }
                MenuItem::Action {
                    name: label.clone().into(),
                    action,
                    os_action: None,
                    checked: *checked,
                    disabled: *disabled,
                }
            }
            dekto_core::MenuItem::Role { role } => role_item(*role, app_name),
            dekto_core::MenuItem::Separator { .. } => MenuItem::separator(),
            dekto_core::MenuItem::Submenu { label, items } => MenuItem::submenu(
                Menu::new(label.clone()).items(map_items(items, app_name, session, shortcuts)),
            ),
        })
        .collect()
}

/// Builds a complete replacement and all bindings before mutating the native bar.
pub(crate) fn declared_menus(
    declaration: Option<&dekto_core::MenuBar>,
    app_name: &str,
    cx: &App,
) -> Result<(Vec<Menu>, Vec<KeyBinding>), crate::RenderDiagnostic> {
    // A declaration belongs to the surface that is the event destination now.
    let session = cx
        .try_global::<CommandTarget>()
        .map(|target| target.session);
    let mut shortcuts = Vec::new();
    let mut defaults = menus(app_name).into_iter();
    // These are fixed positions in our own three-menu default, never JS indices.
    let Some(mut app) = defaults.next() else {
        unreachable!("default app menu exists")
    };
    let Some(edit) = defaults.next() else {
        unreachable!("default Edit menu exists")
    };
    let Some(window) = defaults.next() else {
        unreachable!("default Window menu exists")
    };
    let mut mapped = if let Some(declaration) = declaration {
        app.items.splice(
            1..1,
            map_items(&declaration.app_items, app_name, session, &mut shortcuts),
        );
        let has_edit = declaration.menus.iter().any(|menu| {
            matches!(
                menu,
                dekto_core::Menu::Standard {
                    standard: dekto_core::StandardMenu::Edit
                }
            )
        });
        let has_window = declaration.menus.iter().any(|menu| {
            matches!(
                menu,
                dekto_core::Menu::Standard {
                    standard: dekto_core::StandardMenu::Window
                }
            )
        });
        let mut result = vec![app];
        if !has_edit {
            result.push(edit);
        }
        for menu in &declaration.menus {
            result.push(match menu {
                dekto_core::Menu::Standard {
                    standard: dekto_core::StandardMenu::Edit,
                } => menus(app_name)
                    .into_iter()
                    .nth(1)
                    .unwrap_or_else(|| unreachable!("default Edit menu exists")),
                dekto_core::Menu::Standard {
                    standard: dekto_core::StandardMenu::Window,
                } => menus(app_name)
                    .into_iter()
                    .nth(2)
                    .unwrap_or_else(|| unreachable!("default Window menu exists")),
                dekto_core::Menu::Custom { label, items } => Menu::new(label.clone())
                    .items(map_items(items, app_name, session, &mut shortcuts)),
            });
        }
        if !has_window {
            result.push(window);
        }
        result
    } else {
        vec![app, edit, window]
    };
    mapped.extend(develop::menu(cx));
    let mut fixed = default_shortcuts();
    fixed.extend(develop::shortcut(
        shortcuts.iter().map(|(keys, _)| keys.as_str()),
        cx,
    ));
    let mut loaded = bindings(fixed, cx).map_err(|_| crate::RenderDiagnostic::MenuShortcut)?;
    let predicate = KeyBindingContextPredicate::parse(LABEL_CONTEXT)
        .map_err(|_| crate::RenderDiagnostic::MenuShortcut)?;
    let predicate = Rc::new(predicate);
    for (keys, action) in shortcuts {
        loaded.push(
            KeyBinding::load(&keys, action, Some(predicate.clone()), false, None, cx)
                .map_err(|_| crate::RenderDiagnostic::MenuShortcut)?,
        );
    }
    Ok((mapped, loaded))
}

/// Counts the boxed actions retained by GPUI's macOS menu implementation.
pub(crate) fn action_count(menus: &[Menu]) -> usize {
    menus
        .iter()
        .map(|menu| {
            menu.items
                .iter()
                .map(|item| match item {
                    MenuItem::Action { .. } => 1,
                    MenuItem::Submenu(menu) => action_count(std::slice::from_ref(menu)),
                    MenuItem::Separator | MenuItem::SystemMenu(_) => 0,
                })
                .sum::<usize>()
        })
        .sum()
}

/// The native menu budget, which passes from each session's surface to the next: GPUI
/// keeps every menu action until the process exits.
pub(crate) struct RebuildBudget {
    pub(crate) last: Option<std::time::Instant>,
    pub(crate) rebuilt: usize,
    /// Whether this session found the budget spent, reported it and rebuilds no more.
    pub(crate) exhausted: bool,
    /// Whether the installed bar is a session's declaration rather than the default.
    pub(crate) declared: bool,
}

impl RebuildBudget {
    pub(crate) const INTERVAL: std::time::Duration = std::time::Duration::from_millis(250);
    pub(crate) const CAP: usize = 2_000_000;

    /// The budget of a process whose startup bar was installed now, which it is charged for.
    pub(crate) fn started(cx: &App) -> Self {
        Self {
            last: Some(cx.background_executor().now()),
            rebuilt: action_count(&menus(""))
                + develop::menu(cx).map_or(0, |menu| action_count(&[menu])),
            exhausted: false,
            declared: false,
        }
    }

    /// Replaces the native bar and the keymap, charging the actions GPUI keeps.
    /// `declared` tells a session's bar from the default one.
    pub(crate) fn install(
        &mut self,
        menus: Vec<Menu>,
        bindings: Vec<KeyBinding>,
        declared: bool,
        cx: &mut App,
    ) {
        cx.clear_key_bindings();
        cx.bind_keys(bindings);
        self.rebuilt += action_count(&menus);
        cx.set_menus(menus);
        self.last = Some(cx.background_executor().now());
        self.declared = declared;
    }

    /// Actions the budget still allows.
    pub(crate) fn remaining(&self) -> usize {
        Self::CAP.saturating_sub(self.rebuilt)
    }

    pub(crate) fn deadline(&self) -> Option<std::time::Instant> {
        self.last.map(|last| last + Self::INTERVAL)
    }
}
