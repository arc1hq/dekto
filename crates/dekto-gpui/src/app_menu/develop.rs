//! The `Develop` menu of `dekto dev` (HOT-1): one item, `Reload`, after the app's own menus.
//!
//! It is the process's and not the bundle's: only [`crate::Options::develop_menu`] puts it in
//! the bar, and every bar then has it, the default one and each a session declares. Its
//! listener is app-level, as Quit's is, so it needs no window, no focus and no JS, and no
//! sheet withdraws it.
use super::Shortcut;
use gpui::{App, Menu, MenuItem};
use std::sync::Arc;

gpui::actions!(
    dekto,
    [
        /// Asks the process to load the app again.
        Reload,
    ]
);

/// The shortcut of `Reload`, in the form [`super::shortcut_keys`] gives a declared one.
pub(crate) const RELOAD_KEYS: &str = "cmd-r";

/// What `Reload` in the `Develop` menu does.
///
/// The process calls it on the main thread, once for each time the item is chosen, by mouse
/// or by Cmd-R, outside every render, layout and paint: also while the app's JS is blocked,
/// after it failed or stopped, while a sheet is up and with no window. It must return without
/// waiting on the JS thread.
#[derive(Clone)]
pub struct DevelopMenu(Arc<dyn Fn() + Send + Sync>);

impl DevelopMenu {
    /// A menu whose `Reload` calls `reload`.
    pub fn new(reload: impl Fn() + Send + Sync + 'static) -> Self {
        Self(Arc::new(reload))
    }
}

impl std::fmt::Debug for DevelopMenu {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("DevelopMenu")
    }
}

/// Present while every bar has the menu.
struct Installed;

impl gpui::Global for Installed {}

/// Puts `menu`, if there is one, in every bar installed from now on. Called once, before the
/// default bar is installed.
pub(crate) fn install(menu: Option<DevelopMenu>, cx: &mut App) {
    debug_assert!(
        cx.try_global::<super::WindowMenu>().is_none(),
        "the default bar is installed after the menu it has"
    );
    let Some(DevelopMenu(reload)) = menu else {
        return;
    };
    cx.on_action(move |_: &Reload, _| reload());
    cx.set_global(Installed);
}

/// The menu to add after the app's own; `None` in a process without it.
pub(crate) fn menu(cx: &App) -> Option<Menu> {
    cx.has_global::<Installed>()
        .then(|| Menu::new("Develop").items([MenuItem::action("Reload", Reload)]))
}

/// The shortcut of the menu's item; `None` in a process without the menu, and in a bar whose
/// declaration has `declared` shortcuts with the same keys. `AppKit` would choose between two
/// items with one key equivalent by a rule of its own, so the app's wins by being the only one.
pub(crate) fn shortcut<'keys>(
    mut declared: impl Iterator<Item = &'keys str>,
    cx: &App,
) -> Option<Shortcut> {
    (cx.has_global::<Installed>() && !declared.any(|keys| keys == RELOAD_KEYS))
        .then(|| Shortcut::new(RELOAD_KEYS, Reload))
}
