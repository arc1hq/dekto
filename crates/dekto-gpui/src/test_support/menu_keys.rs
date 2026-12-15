//! What a person does with the installed menu bar, which GPUI's test platform only keeps:
//! the items, and the shortcuts the macOS backend would show beside them.
use gpui::{Action, App, OperatingSystem, OwnedMenu, OwnedMenuItem};

/// An item of the bar that has an action.
struct Item {
    label: String,
    action: Box<dyn Action>,
}

fn items(menus: &[OwnedMenu]) -> Vec<Item> {
    menus
        .iter()
        .flat_map(|menu| &menu.items)
        .flat_map(|item| match item {
            OwnedMenuItem::Action { name, action, .. } => vec![Item {
                label: name.clone(),
                action: action.boxed_clone(),
            }],
            OwnedMenuItem::Submenu(menu) => items(std::slice::from_ref(menu)),
            OwnedMenuItem::Separator | OwnedMenuItem::SystemMenu(_) => Vec::new(),
        })
        .collect()
}

fn installed(cx: &App) -> Vec<Item> {
    items(&cx.get_menus().unwrap_or_default())
}

/// The items that show `keys`: those whose action has it as its first binding, as the macOS
/// backend reads them from the keymap.
fn showing(keys: &str, cx: &App) -> Vec<Item> {
    let keymap = cx.key_bindings();
    let keymap = keymap.borrow();
    let mut items = installed(cx);
    items.retain(|item| {
        keymap
            .bindings_for_action(item.action.as_ref())
            .next()
            .is_some_and(|binding| {
                matches!(
                    binding.keystrokes(),
                    [keystroke] if keystroke.unparse(OperatingSystem::Mac) == keys
                )
            })
    });
    items
}

/// The labels of the items that show `keys`, in the order of the bar.
pub(crate) fn labels(keys: &str, cx: &App) -> Vec<String> {
    showing(keys, cx)
        .into_iter()
        .map(|item| item.label)
        .collect()
}

/// Runs the item's action if the item is enabled, which macOS asks at that moment.
fn run(item: &Item, cx: &mut App) -> bool {
    let enabled = cx.is_action_available(item.action.as_ref());
    if enabled {
        cx.dispatch_action(item.action.as_ref());
    }
    enabled
}

/// Presses `keys` in the active window, if there is one; if it does not take them, chooses
/// the first item that shows them. Returns the labels of all that do, none if `keys` is not
/// a keystroke.
pub(crate) fn press(keys: &'static str, cx: &mut App) -> Vec<String> {
    let Ok(keystroke) = gpui::Keystroke::parse(keys) else {
        return Vec::new();
    };
    let taken = cx.active_window().is_some_and(|window| {
        window
            .update(cx, |_, window, cx| window.dispatch_keystroke(keystroke, cx))
            .unwrap_or(false)
    });
    if !taken && let Some(item) = showing(keys, cx).first() {
        run(item, cx);
    }
    labels(keys, cx)
}

/// Chooses the first item labelled `label`; false if there is none or it is disabled.
pub(crate) fn choose(label: &str, cx: &mut App) -> bool {
    installed(cx)
        .iter()
        .find(|item| item.label == label)
        .is_some_and(|item| run(item, cx))
}
