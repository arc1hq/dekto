//! Menu navigation: the topmost menu's arrow and Home/End destinations, type-ahead,
//! the checked item a menu opens on, and pointer motion sharing the highlight.
use super::keys::plain;
use super::{Walk, can_focus, declares_checked, descendant_of, is_editing_control, next, previous};
use crate::retained::Renderer;
use dekto_core::{Modifiers, NodeId, Tree};

impl Renderer {
    /// Only the topmost menu can move the native highlight.
    pub(in crate::retained) fn menu_scope(&self) -> Option<NodeId> {
        self.layers.topmost_blocking.filter(|id| {
            self.layers.popovers.get(id).is_some_and(|state| {
                state.declaration.navigation == dekto_core::PopoverNavigation::Menu
            })
        })
    }

    /// Up/Down in the topmost menu, and Home/End unless `target`, the focus target when
    /// the key went down, is an editing control: moves the highlight and consumes the
    /// key even when no item can take it.
    pub(super) fn menu_arrow_key(
        &mut self,
        tree: &Tree,
        name: &str,
        target: Option<NodeId>,
    ) -> bool {
        if let Some(menu) = self.menu_scope()
            && (matches!(name, "up" | "down")
                || (matches!(name, "home" | "end")
                    && !target
                        .and_then(|id| tree.get(id))
                        .is_some_and(is_editing_control)))
        {
            if let Some(destination) = self.menu_destination(tree, menu, name) {
                self.change_focus(tree, Some(destination), true);
                self.focus.reveal = Some(destination);
            }
            return true;
        }
        false
    }

    pub(super) fn menu_destination(&self, tree: &Tree, menu: NodeId, key: &str) -> Option<NodeId> {
        let root = crate::retained::live(tree, menu);
        let reverse = matches!(key, "up" | "end");
        // `validate_focus` keeps focus inside the topmost blocking layer. The filter
        // still matters: a start outside the menu would never be met again and the
        // loop below would not end when the menu has nothing focusable.
        let mut cursor = if matches!(key, "home" | "end") {
            root
        } else {
            let current = self.focus.target.and_then(|id| tree.get(id));
            debug_assert!(current.is_none_or(|node| descendant_of(node, menu)));
            current
                .filter(|node| descendant_of(*node, menu))
                .unwrap_or(root)
        };
        let start = cursor.id();
        loop {
            cursor = if reverse {
                previous(cursor, root, Walk::Nodes)
            } else {
                next(cursor, root, Walk::Nodes)
            };
            if cursor.id() != menu && can_focus(cursor) {
                return Some(cursor.id());
            }
            if cursor.id() == start {
                return None;
            }
        }
    }

    /// Consumes printable menu keys before Space can start activation.
    pub(super) fn menu_type_ahead(
        &mut self,
        tree: &Tree,
        name: &str,
        modifiers: Modifiers,
    ) -> bool {
        if self
            .focus
            .target
            .and_then(|id| tree.get(id))
            .is_some_and(is_editing_control)
            || !plain(modifiers)
        {
            return false;
        }
        let Some(menu) = self.menu_scope() else {
            return false;
        };
        let mut characters = name.chars();
        let character = if name == "space" {
            ' '
        } else if let Some(character) = characters
            .next()
            .filter(|character| !character.is_control())
        {
            if characters.next().is_some() {
                return false;
            }
            character
        } else {
            return false;
        };
        let Some(executor) = &self.focus.executor else {
            return false;
        };
        let now = executor.now();
        let Some(state) = self.layers.popovers.get_mut(&menu) else {
            return false;
        };
        state.type_ahead.expire(now);
        if character == ' ' && state.type_ahead.prefix.is_empty() {
            return false;
        }
        // A repeated single-character search cycles rather than building "ss".
        if state.type_ahead.prefix.chars().eq(character.to_lowercase()) {
            state.type_ahead.prefix.clear();
        }
        state.type_ahead.append(character, now);
        let prefix = &state.type_ahead.prefix;
        if state.type_ahead.overflow {
            return true;
        }
        let root = crate::retained::live(tree, menu);
        let start = self
            .focus
            .target
            .and_then(|id| tree.get(id))
            .filter(|node| descendant_of(*node, menu))
            .unwrap_or(root);
        let mut cursor = start;
        let mut search = crate::retained::a11y::PrefixSearch::new();
        if prefix.chars().count() > 1
            && start.id() != menu
            && can_focus(start)
            && crate::retained::a11y::navigation_name_matches(tree, start, prefix, &mut search)
        {
            // Keeping the item is still a keyboard selection, so focus becomes visible.
            let destination = Some(start.id());
            self.change_focus(tree, destination, true);
            self.focus.reveal = destination;
            return true;
        }
        loop {
            cursor = next(cursor, root, Walk::Nodes);
            if cursor.id() != menu
                && can_focus(cursor)
                && crate::retained::a11y::navigation_name_matches(tree, cursor, prefix, &mut search)
            {
                let destination = Some(cursor.id());
                self.change_focus(tree, destination, true);
                self.focus.reveal = destination;
                return true;
            }
            if cursor.id() == start.id() {
                return true;
            }
        }
    }

    /// The item an `initial_focus: "checked"` menu opens on: the first descendant of
    /// the layer, in pre-order, that can take focus and declares `checked: true`.
    /// `menu` is the topmost blocking layer, so it is shown and `next` skipping
    /// hidden subtrees makes every visited node shown. The walk stops at the first
    /// match and allocates nothing. The layer itself is not an item, as for arrows.
    pub(super) fn checked_item(&self, tree: &Tree, menu: NodeId) -> Option<NodeId> {
        let root = crate::retained::live(tree, menu);
        let Some(state) = self.layers.popovers.get(&menu) else {
            unreachable!("`menu_scope` names a registered popover");
        };
        if state.declaration.initial_focus != dekto_core::PopoverInitialFocus::Checked {
            return None;
        }
        let mut cursor = next(root, root, Walk::Nodes);
        while cursor.id() != menu {
            if can_focus(cursor) && declares_checked(cursor) {
                debug_assert!(self.eligible(tree, cursor.id()));
                return Some(cursor.id());
            }
            cursor = next(cursor, root, Walk::Nodes);
        }
        None
    }

    /// Real pointer motion shares the menu's single focus highlight with keys.
    pub(in crate::retained) fn menu_pointer_focus(
        &mut self,
        tree: &Tree,
        position: gpui::Point<gpui::Pixels>,
        hit: Option<NodeId>,
    ) -> bool {
        let Some(menu) = self.menu_scope() else {
            return false;
        };
        if !self
            .painted_bounds(menu)
            .is_some_and(|bounds| bounds.contains(&position))
        {
            return false;
        }
        let Some(hit) = hit
            .and_then(|id| tree.get(id))
            .filter(|node| descendant_of(*node, menu))
        else {
            return false;
        };
        let mut cursor = Some(hit);
        let mut target = Some(menu).filter(|id| self.eligible(tree, *id));
        while let Some(node) = cursor {
            if !descendant_of(node, menu) {
                break;
            }
            if self.eligible(tree, node.id()) {
                target = Some(node.id());
                break;
            }
            cursor = node.parent();
        }
        let changed = self.focus.target != target || !self.focus.visible;
        self.change_focus(tree, target, true);
        changed
    }
}
