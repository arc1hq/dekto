//! Bounded root declarations; no state is stored on individual nodes.
use crate::NodeId;
use std::collections::HashSet;

#[cfg(feature = "serde")]
mod wire;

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

wire_enum! {
    /// Closed menu declaration validation failures. `Display` writes the wire spelling.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum MenuBarError {
        /// Too many menus or items.
        Count = "count",
        /// Submenus exceed four levels.
        Depth = "depth",
        /// A label is empty, oversized or contains controls.
        Label = "label",
        /// Combined labels exceed 64 KiB.
        LabelBudget = "label_budget",
        /// A shortcut is outside the closed grammar.
        Shortcut = "shortcut",
        /// More than 128 custom shortcuts were declared.
        ShortcutCount = "shortcut_count",
        /// A shortcut collides with another item or native binding.
        DuplicateShortcut = "duplicate_shortcut",
        /// An item token occurs twice.
        DuplicateItem = "duplicate_item",
    }
}

impl std::fmt::Display for MenuBarError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(crate::WireEnum::as_wire(*self))
    }
}

impl std::error::Error for MenuBarError {}

wire_enum! {
    /// Native menu roles have fixed labels, shortcuts and behavior.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum MenuRole {
        /// Native About action.
        About = "about",
        /// Native Hide action.
        Hide = "hide",
        /// Native `HideOthers` action.
        HideOthers = "hideOthers",
        /// Native `ShowAll` action.
        ShowAll = "showAll",
        /// Native Quit action.
        Quit = "quit",
        /// Native Undo action.
        Undo = "undo",
        /// Native Redo action.
        Redo = "redo",
        /// Native Cut action.
        Cut = "cut",
        /// Native Copy action.
        Copy = "copy",
        /// Native Paste action.
        Paste = "paste",
        /// Native `SelectAll` action.
        SelectAll = "selectAll",
        /// Native Minimize action.
        Minimize = "minimize",
        /// Native Zoom action.
        Zoom = "zoom",
        /// Native Close action.
        Close = "close",
        /// Native Services action.
        Services = "services",
    }
}

wire_enum! {
    /// Standard menus can be positioned within a custom bar.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum StandardMenu {
        /// Native editing commands.
        Edit = "edit",
        /// Native window commands.
        Window = "window",
    }
}

wire_enum! {
    /// Shortcut modifiers in canonical cmd, ctrl, alt, shift order.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
    pub enum MenuModifier {
        /// Command.
        Cmd = "cmd",
        /// Control.
        Ctrl = "ctrl",
        /// Option/Alt.
        Alt = "alt",
        /// Shift.
        Shift = "shift",
    }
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
    #[cfg_attr(feature = "serde", serde(deserialize_with = "wire::items"))]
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

/// Largest UTF-8 byte length of a root's window title.
pub const MAX_WINDOW_TITLE_BYTES: usize = 1024;

/// Largest UTF-8 byte length of one menu, command or submenu label; labels are
/// also non-empty.
pub const MAX_MENU_LABEL_BYTES: usize = 256;

/// Largest combined UTF-8 byte length of every label in one menu bar.
pub const MAX_TOTAL_MENU_LABEL_BYTES: usize = 65_536;

/// Largest number of top-level menus, standard and custom, in one menu bar.
pub const MAX_MENUS: usize = 16;

/// Largest number of item entries in one menu bar, counted over app items and every
/// menu and submenu at every level.
pub const MAX_MENU_ITEMS: usize = 1000;

/// Deepest item nesting, in levels: app items and a menu's items are level 1, and a
/// submenu's items are one level deeper than the submenu.
pub const MAX_MENU_DEPTH: usize = 4;

/// Largest number of custom command shortcuts in one menu bar.
pub const MAX_MENU_SHORTCUTS: usize = 128;

pub(crate) fn valid_title(title: &str) -> bool {
    title.len() <= MAX_WINDOW_TITLE_BYTES && !title.chars().any(char::is_control)
}

/// A menu label's own rule, shared by menu bars and status menus: 1..=256 UTF-8 bytes
/// with no controls.
pub(crate) fn valid_menu_label(label: &str) -> bool {
    !label.is_empty() && label.len() <= MAX_MENU_LABEL_BYTES && !label.chars().any(char::is_control)
}

fn label_bytes(label: &str, bytes: &mut usize) -> Result<(), MenuBarError> {
    if !valid_menu_label(label) {
        return Err(MenuBarError::Label);
    }
    *bytes += label.len();
    if *bytes > MAX_TOTAL_MENU_LABEL_BYTES {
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
        if self.menus.len() > MAX_MENUS {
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
        let mut shortcut_count = 0usize;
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
            if depth > MAX_MENU_DEPTH {
                return Err(MenuBarError::Depth);
            }
            count += items.len();
            if count > MAX_MENU_ITEMS {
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
                            if shortcut_count > MAX_MENU_SHORTCUTS {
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

/// The per-root record: menu, status item and title declarations, and the spec of each
/// root `open_window` opened (MW-1). A root has a spec exactly while it is a JS-opened
/// window. A root holds status items only while it declares at least one (TRAY-1).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct RootDeclarations {
    menus: crate::node_hash::NodeMap<Box<MenuBar>>,
    statuses: crate::node_hash::NodeMap<Box<crate::StatusItems>>,
    windows: crate::node_hash::NodeMap<Box<WindowDeclaration>>,
    opened: crate::node_hash::NodeMap<crate::WindowSpec>,
}

impl RootDeclarations {
    /// The spec of a window `open_window` opened, or `None` for a native root or any
    /// other identity.
    pub(crate) fn spec(&self, root: NodeId) -> Option<crate::WindowSpec> {
        self.opened.get(&root).copied()
    }
    pub(crate) fn open(&mut self, root: NodeId, spec: crate::WindowSpec) {
        let replaced = self.opened.insert(root, spec);
        debug_assert!(replaced.is_none(), "a window root opens once");
    }
    /// Drops every record of a closing window root and returns its spec and title so
    /// rollback can restore them. Menus and status items are never declared on a
    /// JS-opened root.
    pub(crate) fn close(&mut self, root: NodeId) -> ClosedRoot {
        debug_assert!(!self.menus.contains_key(&root));
        debug_assert!(!self.statuses.contains_key(&root));
        let spec = self
            .opened
            .remove(&root)
            .unwrap_or_else(|| unreachable!("only an opened window root closes"));
        ClosedRoot {
            spec,
            title: self.windows.remove(&root),
        }
    }
    /// Undoes [`RootDeclarations::close`].
    pub(crate) fn reopen(&mut self, root: NodeId, closed: ClosedRoot) {
        self.open(root, closed.spec);
        self.replace_window(root, closed.title);
    }
    /// Undoes [`RootDeclarations::open`].
    pub(crate) fn forget(&mut self, root: NodeId) {
        let removed = self.opened.remove(&root);
        debug_assert!(removed.is_some(), "only an opened window root is forgotten");
    }
    pub(crate) fn menu(&self, root: NodeId) -> Option<&MenuBar> {
        self.menus.get(&root).map(Box::as_ref)
    }
    pub(crate) fn status_items(&self, root: NodeId) -> Option<&crate::StatusItems> {
        self.statuses.get(&root).map(Box::as_ref)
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
    /// Replaces a root's status items; `None` (an empty declaration) stores no entry.
    pub(crate) fn replace_status_items(
        &mut self,
        root: NodeId,
        items: Option<Box<crate::StatusItems>>,
    ) -> Option<Box<crate::StatusItems>> {
        debug_assert!(
            items.as_ref().is_none_or(|items| !items.items.is_empty()),
            "an empty declaration is stored as no entry"
        );
        match items {
            Some(items) => self.statuses.insert(root, items),
            None => self.statuses.remove(&root),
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

/// What closing a window root removed from [`RootDeclarations`].
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct ClosedRoot {
    spec: crate::WindowSpec,
    title: Option<Box<WindowDeclaration>>,
}
