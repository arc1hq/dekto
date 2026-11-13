//! Bounded root declarations; no state is stored on individual nodes.
use crate::NodeId;
use std::collections::HashSet;

/// A session-unique menu handler token, distinct from node identities.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(try_from = "u64", into = "u64"))]
pub struct MenuItemToken(u64);

impl MenuItemToken {
    /// Constructs a token exactly representable by a JS number.
    ///
    /// # Errors
    /// Returns an identity-range error above the safe-integer maximum.
    pub fn new(value: u64) -> Result<Self, crate::ValueError> {
        NodeId::new(value).map(|id| Self(id.get()))
    }

    /// Returns the safe-integer wire value.
    #[must_use]
    pub const fn get(self) -> u64 {
        self.0
    }
}

impl TryFrom<u64> for MenuItemToken {
    type Error = crate::ValueError;

    fn try_from(value: u64) -> Result<Self, Self::Error> {
        Self::new(value)
    }
}

impl From<MenuItemToken> for u64 {
    fn from(token: MenuItemToken) -> Self {
        token.get()
    }
}

/// Closed menu declaration validation failures.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "snake_case"))]
pub enum MenuBarError {
    /// Too many menus or items.
    #[error("count")]
    Count,
    /// Submenus exceed four levels.
    #[error("depth")]
    Depth,
    /// A label is empty, oversized or contains controls.
    #[error("label")]
    Label,
    /// Combined labels exceed 64 KiB.
    #[error("label_budget")]
    LabelBudget,
    /// A shortcut is outside the closed grammar.
    #[error("shortcut")]
    Shortcut,
    /// More than 128 custom shortcuts were declared.
    #[error("shortcut_count")]
    ShortcutCount,
    /// A shortcut collides with another item or native binding.
    #[error("duplicate_shortcut")]
    DuplicateShortcut,
    /// An item token occurs twice.
    #[error("duplicate_item")]
    DuplicateItem,
}

/// Native menu roles have fixed labels, shortcuts and behavior.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "camelCase"))]
pub enum MenuRole {
    /// Native About action.
    About,
    /// Native Hide action.
    Hide,
    /// Native `HideOthers` action.
    HideOthers,
    /// Native `ShowAll` action.
    ShowAll,
    /// Native Quit action.
    Quit,
    /// Native Undo action.
    Undo,
    /// Native Redo action.
    Redo,
    /// Native Cut action.
    Cut,
    /// Native Copy action.
    Copy,
    /// Native Paste action.
    Paste,
    /// Native `SelectAll` action.
    SelectAll,
    /// Native Minimize action.
    Minimize,
    /// Native Zoom action.
    Zoom,
    /// Native Close action.
    Close,
    /// Native Services action.
    Services,
}

/// Standard menus can be positioned within a custom bar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "snake_case"))]
pub enum StandardMenu {
    /// Native editing commands.
    Edit,
    /// Native window commands.
    Window,
}

/// Shortcut modifiers in canonical cmd, ctrl, alt, shift order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "snake_case"))]
pub enum MenuModifier {
    /// Command.
    Cmd,
    /// Control.
    Ctrl,
    /// Option/Alt.
    Alt,
    /// Shift.
    Shift,
}

/// A shortcut validated before native binding construction.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(deny_unknown_fields))]
pub struct MenuShortcut {
    /// One closed-set key name.
    pub key: String,
    /// Sorted, unique modifiers.
    pub mods: Vec<MenuModifier>,
}

/// The literal true marker of a separator; false cannot be constructed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MenuSeparator;

#[cfg(feature = "serde")]
impl serde::Serialize for MenuSeparator {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_bool(true)
    }
}

/// An entry in a native menu.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
#[cfg_attr(feature = "serde", serde(untagged))]
pub enum MenuItem {
    /// Custom command with a session-unique JS token.
    Command {
        /// Handler token; safe integer like node identities.
        item: MenuItemToken,
        /// Display label.
        label: String,
        /// Optional key binding.
        #[cfg_attr(feature = "serde", serde(skip_serializing_if = "Option::is_none"))]
        shortcut: Option<MenuShortcut>,
        /// Native checkmark.
        #[cfg_attr(feature = "serde", serde(skip_serializing_if = "std::ops::Not::not"))]
        checked: bool,
        /// Disables selection.
        #[cfg_attr(feature = "serde", serde(skip_serializing_if = "std::ops::Not::not"))]
        disabled: bool,
    },
    /// Native role with no overrides.
    Role {
        /// Fixed native action.
        role: MenuRole,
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
        items: Vec<MenuItem>,
    },
}

/// One top-level menu or standard-menu placeholder.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
#[cfg_attr(feature = "serde", serde(untagged))]
pub enum Menu {
    /// Native standard menu.
    Standard {
        /// Which standard menu to position.
        standard: StandardMenu,
    },
    /// Custom top-level menu.
    Custom {
        /// Display label.
        label: String,
        /// Menu entries.
        items: Vec<MenuItem>,
    },
}

/// Complete replacement of a root's native menu bar.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(deny_unknown_fields))]
pub struct MenuBar {
    /// Entries inserted after About in the application menu.
    #[cfg_attr(feature = "serde", serde(deserialize_with = "decode::items"))]
    pub app_items: Vec<MenuItem>,
    /// At most sixteen top-level menu declarations.
    pub menus: Vec<Menu>,
}

/// Retained window title and edited indicator.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(deny_unknown_fields))]
pub struct WindowDeclaration {
    /// UTF-8 title, at most 1024 bytes, without controls.
    pub title: String,
    /// Native unsaved-work indicator.
    pub edited: bool,
}

pub(crate) fn valid_title(title: &str) -> bool {
    title.len() <= 1024 && !title.chars().any(char::is_control)
}

fn label_bytes(label: &str, bytes: &mut usize) -> Result<(), MenuBarError> {
    if label.is_empty() || label.len() > 256 || label.chars().any(char::is_control) {
        return Err(MenuBarError::Label);
    }
    *bytes += label.len();
    if *bytes > 65_536 {
        return Err(MenuBarError::LabelBudget);
    }
    Ok(())
}

impl MenuShortcut {
    /// Checks the closed key grammar and canonical modifiers.
    #[must_use]
    pub fn is_valid(&self) -> bool {
        let printable = self.key.len() == 1
            && self.key.bytes().all(|key| {
                key.is_ascii_lowercase() || key.is_ascii_digit() || b"-=[]\\;',./`".contains(&key)
            });
        let function = self
            .key
            .strip_prefix('f')
            .and_then(|number| number.parse::<u8>().ok())
            .is_some_and(|number| (1..=20).contains(&number) && self.key == format!("f{number}"));
        let named = matches!(
            self.key.as_str(),
            "up" | "down"
                | "left"
                | "right"
                | "home"
                | "end"
                | "pageup"
                | "pagedown"
                | "escape"
                | "space"
                | "backspace"
                | "delete"
        );
        (printable || function || named)
            && self
                .mods
                .windows(2)
                .all(|pair| matches!(pair, [left, right] if left < right))
            && (!(printable || self.key == "space")
                || self.mods.contains(&MenuModifier::Cmd)
                || self.mods.contains(&MenuModifier::Ctrl))
    }
}

impl MenuBar {
    /// Validates every bound with an iterative, linear walk, including Rust-built input.
    ///
    /// # Errors
    /// Returns the first declaration constraint that fails.
    pub fn validate(&self) -> Result<(), MenuBarError> {
        if self.menus.len() > 16 {
            return Err(MenuBarError::Count);
        }
        let mut bytes = 0;
        let mut pending = vec![(self.app_items.as_slice(), 1usize)];
        for menu in &self.menus {
            if let Menu::Custom { label, items } = menu {
                label_bytes(label, &mut bytes)?;
                pending.push((items.as_slice(), 1));
            }
        }
        let mut count = 0usize;
        let mut shortcut_count = 0;
        let mut tokens = HashSet::new();
        let mut shortcuts = HashSet::new();
        for key in ["q", "h", "m", "w", "z", "x", "c", "v", "a"] {
            shortcuts.insert(MenuShortcut {
                key: key.into(),
                mods: vec![MenuModifier::Cmd],
            });
        }
        shortcuts.insert(MenuShortcut {
            key: "h".into(),
            mods: vec![MenuModifier::Cmd, MenuModifier::Alt],
        });
        shortcuts.insert(MenuShortcut {
            key: "z".into(),
            mods: vec![MenuModifier::Cmd, MenuModifier::Shift],
        });
        while let Some((items, depth)) = pending.pop() {
            if depth > 4 {
                return Err(MenuBarError::Depth);
            }
            count += items.len();
            if count > 1000 {
                return Err(MenuBarError::Count);
            }
            for item in items {
                match item {
                    MenuItem::Command {
                        item,
                        label,
                        shortcut,
                        ..
                    } => {
                        label_bytes(label, &mut bytes)?;
                        if !tokens.insert(*item) {
                            return Err(MenuBarError::DuplicateItem);
                        }
                        if let Some(shortcut) = shortcut {
                            shortcut_count += 1;
                            if shortcut_count > 128 {
                                return Err(MenuBarError::ShortcutCount);
                            }
                            if !shortcut.is_valid() {
                                return Err(MenuBarError::Shortcut);
                            }
                            if !shortcuts.insert(shortcut.clone()) {
                                return Err(MenuBarError::DuplicateShortcut);
                            }
                        }
                    }
                    MenuItem::Submenu { label, items } => {
                        label_bytes(label, &mut bytes)?;
                        pending.push((items, depth + 1));
                    }
                    MenuItem::Separator { .. } | MenuItem::Role { .. } => {}
                }
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct RootDeclarations {
    menus: std::collections::HashMap<NodeId, Box<MenuBar>>,
    windows: std::collections::HashMap<NodeId, Box<WindowDeclaration>>,
}

impl RootDeclarations {
    pub(crate) fn menu(&self, root: NodeId) -> Option<&MenuBar> {
        self.menus.get(&root).map(Box::as_ref)
    }
    pub(crate) fn window(&self, root: NodeId) -> Option<&WindowDeclaration> {
        self.windows.get(&root).map(Box::as_ref)
    }
    pub(crate) fn replace_menu(
        &mut self,
        root: NodeId,
        menu: Option<Box<MenuBar>>,
    ) -> Option<Box<MenuBar>> {
        match menu {
            Some(menu) => self.menus.insert(root, menu),
            None => self.menus.remove(&root),
        }
    }
    pub(crate) fn replace_window(
        &mut self,
        root: NodeId,
        window: Option<Box<WindowDeclaration>>,
    ) -> Option<Box<WindowDeclaration>> {
        match window {
            Some(window) => self.windows.insert(root, window),
            None => self.windows.remove(&root),
        }
    }
}

#[cfg(feature = "serde")]
mod decode;
