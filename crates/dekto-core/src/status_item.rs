//! Status items: the icons an app puts in the macOS menu bar's status area, declared as one
//! root-scoped replacement list with native menus (TRAY-1). Core validates and retains the
//! list; it knows nothing of how a platform shows it.
use crate::{MAX_MENU_DEPTH, MenuItemToken, MenuSeparator};
use std::collections::HashSet;

#[cfg(feature = "serde")]
mod wire;

#[cfg(test)]
mod tests;

/// Largest number of status items in one declaration.
pub const MAX_STATUS_ITEMS: usize = 4;

/// Largest number of menu entries in one declaration, counted over every item's menu at
/// every level, separators, roles and submenus included.
pub const MAX_STATUS_MENU_ITEMS: usize = 256;

/// Largest combined UTF-8 byte length of every command and submenu label in one
/// declaration. Titles, tooltips and accessibility labels do not count.
pub const MAX_TOTAL_STATUS_LABEL_BYTES: usize = 32_768;

/// Largest UTF-8 byte length of an item's `title`; a title is also non-empty and has no
/// controls.
pub const MAX_STATUS_TITLE_BYTES: usize = 64;

/// Largest UTF-8 byte length of an item's `tooltip` or accessibility `label`; each is also
/// non-empty and has no controls.
pub const MAX_STATUS_TEXT_BYTES: usize = 256;

/// Largest byte length of an SF Symbols name. A name is non-empty ASCII lowercase letters,
/// digits and dots, with no leading, trailing or doubled dot.
pub const MAX_STATUS_SYMBOL_BYTES: usize = 64;

/// Largest UTF-8 byte length of a bundle icon path; a path is also non-empty and has no
/// controls. Containment within the app's assets is the asset loader's check, not core's.
pub const MAX_STATUS_ICON_PATH_BYTES: usize = 1024;

wire_enum! {
    /// Closed status item declaration failures; [`StatusItems::validate`] states the order
    /// it checks them in. `Display` writes the wire spelling.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum StatusItemsError {
        /// Too many items or menu entries.
        Count = "count",
        /// Submenus exceed four levels.
        Depth = "depth",
        /// A command or submenu label is empty, oversized or contains controls.
        Label = "label",
        /// Combined menu labels exceed 32 KiB.
        LabelBudget = "label_budget",
        /// A title, tooltip or accessibility label is empty, oversized or contains controls.
        Text = "text",
        /// An SF Symbols name is outside the closed grammar.
        Symbol = "symbol",
        /// A bundle icon path is empty, oversized or contains controls.
        Path = "path",
        /// An item has neither an icon nor a title, so nothing would show it.
        Content = "content",
        /// A menu item token occurs twice in the declaration.
        DuplicateItem = "duplicate_item",
    }
}

impl std::fmt::Display for StatusItemsError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(crate::WireEnum::as_wire(*self))
    }
}

impl std::error::Error for StatusItemsError {}

wire_enum! {
    /// Native status menu roles, labelled and performed natively; neither posts to JS.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum StatusRole {
        /// "Open _App_": activate the app and show its main window.
        Open = "open",
        /// "Quit _App_": quit the app.
        Quit = "quit",
    }
}

/// An item's icon: an SF Symbols name or a PNG in the app's assets.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
#[cfg_attr(feature = "serde", serde(untagged))]
pub enum StatusIcon {
    /// A system symbol, drawn as a template.
    Symbol {
        /// The symbol's name, within the closed grammar of [`MAX_STATUS_SYMBOL_BYTES`].
        symbol: String,
    },
    /// A PNG from the app's assets.
    Bundle {
        /// Path relative to the app's assets root.
        bundle: String,
        /// Draw in the menu bar's own ink (the default) rather than the PNG's colours.
        #[cfg_attr(feature = "serde", serde(skip_serializing_if = "wire::is_true"))]
        template: bool,
    },
}

/// An entry in a status item's menu.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
#[cfg_attr(feature = "serde", serde(untagged))]
pub enum StatusMenuItem {
    /// A command whose choice posts `menu_select` with its token.
    Command {
        /// Handler token from the session-wide menu token space the menu bar also uses.
        item: MenuItemToken,
        /// Display label.
        label: String,
        /// Native checkmark.
        #[cfg_attr(feature = "serde", serde(skip_serializing_if = "std::ops::Not::not"))]
        checked: bool,
        /// Disables selection.
        #[cfg_attr(feature = "serde", serde(skip_serializing_if = "std::ops::Not::not"))]
        disabled: bool,
        /// Bring the app to the front before the selection is posted.
        #[cfg_attr(feature = "serde", serde(skip_serializing_if = "std::ops::Not::not"))]
        activates: bool,
    },
    /// A native role with a fixed label.
    Role {
        /// Fixed native action.
        role: StatusRole,
    },
    /// Separator, always true on the wire.
    Separator {
        /// Must be true.
        separator: MenuSeparator,
    },
    /// Named nested menu.
    Submenu {
        /// Display label.
        label: String,
        /// Nested entries.
        items: Vec<StatusMenuItem>,
    },
}

/// One status item. Absent text is `None`; an empty `menu` means the item has no menu.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub struct StatusItem {
    /// The icon, shown before the title.
    #[cfg_attr(feature = "serde", serde(skip_serializing_if = "Option::is_none"))]
    pub icon: Option<StatusIcon>,
    /// Short text beside the icon, or alone.
    #[cfg_attr(feature = "serde", serde(skip_serializing_if = "Option::is_none"))]
    pub title: Option<String>,
    /// Hover text.
    #[cfg_attr(feature = "serde", serde(skip_serializing_if = "Option::is_none"))]
    pub tooltip: Option<String>,
    /// What the screen reader reads.
    #[cfg_attr(feature = "serde", serde(skip_serializing_if = "Option::is_none"))]
    pub label: Option<String>,
    /// The menu a click opens; level 1 of [`MAX_MENU_DEPTH`].
    #[cfg_attr(feature = "serde", serde(skip_serializing_if = "Vec::is_empty"))]
    pub menu: Vec<StatusMenuItem>,
}

/// Complete replacement of the app's status items, in declaration order. Empty declares
/// none.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct StatusItems {
    /// At most [`MAX_STATUS_ITEMS`] items.
    pub items: Vec<StatusItem>,
}

fn valid_text(text: &str, limit: usize) -> bool {
    !text.is_empty() && text.len() <= limit && !text.chars().any(char::is_control)
}

fn valid_symbol(symbol: &str) -> bool {
    !symbol.is_empty()
        && symbol.len() <= MAX_STATUS_SYMBOL_BYTES
        && symbol.split('.').all(|part| {
            !part.is_empty()
                && part
                    .bytes()
                    .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit())
        })
}

fn check_text(text: Option<&str>, limit: usize) -> Result<(), StatusItemsError> {
    match text {
        Some(text) if !valid_text(text, limit) => Err(StatusItemsError::Text),
        _ => Ok(()),
    }
}

impl StatusItem {
    /// Checks the item's own fields, in order: icon, title, tooltip, label, content.
    fn validate_chrome(&self) -> Result<(), StatusItemsError> {
        match &self.icon {
            Some(StatusIcon::Symbol { symbol }) if !valid_symbol(symbol) => {
                return Err(StatusItemsError::Symbol);
            }
            Some(StatusIcon::Bundle { bundle, .. })
                if !valid_text(bundle, MAX_STATUS_ICON_PATH_BYTES) =>
            {
                return Err(StatusItemsError::Path);
            }
            _ => {}
        }
        check_text(self.title.as_deref(), MAX_STATUS_TITLE_BYTES)?;
        check_text(self.tooltip.as_deref(), MAX_STATUS_TEXT_BYTES)?;
        check_text(self.label.as_deref(), MAX_STATUS_TEXT_BYTES)?;
        if self.icon.is_none() && self.title.is_none() {
            return Err(StatusItemsError::Content);
        }
        Ok(())
    }
}

/// The running totals of one declaration's menu walk.
#[derive(Default)]
struct MenuBudget {
    entries: usize,
    label_bytes: usize,
    tokens: HashSet<MenuItemToken>,
}

impl MenuBudget {
    /// Counts a list of `length` entries at `depth` before any of them is read.
    fn enter(&mut self, length: usize, depth: usize) -> Result<(), StatusItemsError> {
        if depth > MAX_MENU_DEPTH {
            return Err(StatusItemsError::Depth);
        }
        self.entries += length;
        if self.entries > MAX_STATUS_MENU_ITEMS {
            return Err(StatusItemsError::Count);
        }
        Ok(())
    }

    fn label(&mut self, label: &str) -> Result<(), StatusItemsError> {
        if !crate::menu_bar::valid_menu_label(label) {
            return Err(StatusItemsError::Label);
        }
        self.label_bytes += label.len();
        if self.label_bytes > MAX_TOTAL_STATUS_LABEL_BYTES {
            return Err(StatusItemsError::LabelBudget);
        }
        Ok(())
    }

    /// Walks `menu` depth-first in document order without recursion. Each entry is
    /// visited once, so the walk is linear in the entries.
    fn walk(&mut self, menu: &[StatusMenuItem]) -> Result<(), StatusItemsError> {
        self.enter(menu.len(), 1)?;
        let mut pending = vec![(menu.iter(), 1usize)];
        while let Some((mut entries, depth)) = pending.pop() {
            let Some(entry) = entries.next() else {
                continue;
            };
            pending.push((entries, depth));
            match entry {
                StatusMenuItem::Command { item, label, .. } => {
                    self.label(label)?;
                    if !self.tokens.insert(*item) {
                        return Err(StatusItemsError::DuplicateItem);
                    }
                }
                StatusMenuItem::Submenu { label, items } => {
                    self.label(label)?;
                    self.enter(items.len(), depth + 1)?;
                    pending.push((items.iter(), depth + 1));
                }
                StatusMenuItem::Role { .. } | StatusMenuItem::Separator { .. } => {}
            }
        }
        Ok(())
    }
}

impl StatusItems {
    /// Validates every bound with an iterative walk linear in the items and menu entries,
    /// including Rust-built input. The order is fixed: the item count, then each item in
    /// order (its icon, title, tooltip, label and content, then its menu depth-first in
    /// document order: a list's depth and the running entry count before its entries, a
    /// command's label before its token, a submenu's label before its entries).
    ///
    /// # Errors
    /// Returns the first declaration constraint that fails, in that order.
    pub fn validate(&self) -> Result<(), StatusItemsError> {
        if self.items.len() > MAX_STATUS_ITEMS {
            return Err(StatusItemsError::Count);
        }
        let mut budget = MenuBudget::default();
        for item in &self.items {
            item.validate_chrome()?;
            budget.walk(&item.menu)?;
        }
        Ok(())
    }
}
