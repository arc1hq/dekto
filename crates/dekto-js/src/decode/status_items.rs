//! The `status_items` op (TRAY-1): the app's menu-bar status items and their menus.
//!
//! The decoder checks every rule of `StatusItems::validate` as it meets the value, in
//! that function's order: the item count, then each item's icon, title, tooltip, label
//! and content, then its menu depth-first in document order (a list's depth and the
//! running entry count before its entries, a command's label before its token, a
//! submenu's label before its entries). So the first rule a bundle breaks is the one
//! it is told about, the same reason apply would give. Every count and depth is checked
//! before the list is read, and every string is bounded before it is copied.
use super::{
    At, Atom, DecodeError, Decoder, Field, Keys, Persistent, Presence, Reason, boolean, fail, id,
    integer, text, true_only, variant,
};
use dekto_core::{
    MAX_MENU_DEPTH, MAX_MENU_LABEL_BYTES, MAX_STATUS_ICON_PATH_BYTES, MAX_STATUS_ITEMS,
    MAX_STATUS_MENU_ITEMS, MAX_STATUS_SYMBOL_BYTES, MAX_STATUS_TEXT_BYTES, MAX_STATUS_TITLE_BYTES,
    MAX_TOTAL_STATUS_LABEL_BYTES, MenuItemToken, Op, StatusIcon, StatusItem, StatusItems,
    StatusItemsError, StatusMenuItem, StatusRole,
};
use rquickjs::{Object, Value};
use std::collections::HashSet;

/// The running totals of one declaration's menus, over every item and level.
#[derive(Default)]
struct MenuTotals {
    entries: usize,
    label_bytes: usize,
    tokens: HashSet<MenuItemToken>,
}

impl Decoder<'_> {
    pub(super) fn status_items(&self, object: Object<'_>) -> Result<Op, DecodeError> {
        scan_list! { status_items_op { op, root, items } }

        let object = self.exact_object(object, &status_items_op::keys(self.keys))?;
        let root = object.required(status_items_op::field::root, id)?;
        let items = object.required(status_items_op::field::items, |value| {
            let (array, length) = self
                .array(value, MAX_STATUS_ITEMS)
                .map_err(|error| bounded(error, StatusItemsError::Count))?;
            let mut totals = MenuTotals::default();
            let mut items = Vec::with_capacity(length);
            for index in 0..length {
                let value = self.element(&array, index)?;
                items.push(self.status_item(value, &mut totals).index(index)?);
            }
            Ok(StatusItems { items })
        })?;
        Ok(Op::StatusItems {
            root,
            items: Box::new(items),
        })
    }

    fn status_item(
        &self,
        value: Value<'_>,
        totals: &mut MenuTotals,
    ) -> Result<StatusItem, DecodeError> {
        scan_list! { status_item { icon, title, tooltip, label, menu } }

        let object = self.scanned(value, &status_item::keys(self.keys))?;
        let icon = object.optional(status_item::field::icon, |value| self.status_icon(value))?;
        let title = object.optional(status_item::field::title, |value| {
            status_text(value, MAX_STATUS_TITLE_BYTES, StatusItemsError::Text)
        })?;
        let tooltip = object.optional(status_item::field::tooltip, |value| {
            status_text(value, MAX_STATUS_TEXT_BYTES, StatusItemsError::Text)
        })?;
        let label = object.optional(status_item::field::label, |value| {
            status_text(value, MAX_STATUS_TEXT_BYTES, StatusItemsError::Text)
        })?;
        if icon.is_none() && title.is_none() {
            return Err(fail(Reason::StatusItems(StatusItemsError::Content)));
        }
        let menu = object
            .optional(status_item::field::menu, |value| {
                self.status_menu(value, 1, totals)
            })?
            .unwrap_or_default();
        Ok(StatusItem {
            icon,
            title,
            tooltip,
            label,
            menu,
        })
    }

    /// `{"symbol":S}`, `{"bundle":P}` or `{"bundle":P,"template":B}`; `template` is
    /// true when absent.
    fn status_icon(&self, value: Value<'_>) -> Result<StatusIcon, DecodeError> {
        scan_list! { status_icon { symbol, bundle, template } }

        let object = self.scanned(value, &status_icon::keys(self.keys))?;
        let present = object.present;
        if present == status_icon::symbol {
            Ok(StatusIcon::Symbol {
                symbol: object.required(status_icon::field::symbol, symbol)?,
            })
        } else if present.has(status_icon::bundle) && present.lacks(status_icon::symbol) {
            Ok(StatusIcon::Bundle {
                bundle: object.required(status_icon::field::bundle, |value| {
                    status_text(value, MAX_STATUS_ICON_PATH_BYTES, StatusItemsError::Path)
                })?,
                template: object
                    .optional(status_icon::field::template, boolean)?
                    .unwrap_or(true),
            })
        } else {
            Err(fail(Reason::VariantCount))
        }
    }

    /// A menu list at `depth`, where an item's own menu is level 1; a submenu checks
    /// the depth before it reads its `items`. The list's share of the declaration's
    /// entries is checked before any entry is read.
    fn status_menu(
        &self,
        value: Value<'_>,
        depth: usize,
        totals: &mut MenuTotals,
    ) -> Result<Vec<StatusMenuItem>, DecodeError> {
        debug_assert!(depth <= MAX_MENU_DEPTH, "a submenu checks its depth first");
        let (array, length) = self
            .array(value, MAX_STATUS_MENU_ITEMS.saturating_sub(totals.entries))
            .map_err(|error| bounded(error, StatusItemsError::Count))?;
        totals.entries += length;
        let mut entries = Vec::with_capacity(length);
        for index in 0..length {
            let value = self.element(&array, index)?;
            entries.push(self.status_entry(value, depth, totals).index(index)?);
        }
        Ok(entries)
    }

    fn status_entry(
        &self,
        value: Value<'_>,
        depth: usize,
        totals: &mut MenuTotals,
    ) -> Result<StatusMenuItem, DecodeError> {
        scan_list! {
            status_entry { item, label, checked, disabled, activates, role, separator, items }
        }

        // A command carries its token and label and may carry only the optional
        // command keys besides.
        const COMMAND_REQUIRED: Presence = status_entry::item.union(status_entry::label);
        const COMMAND: Presence = COMMAND_REQUIRED
            .union(status_entry::checked)
            .union(status_entry::disabled)
            .union(status_entry::activates);
        let object = self.scanned(value, &status_entry::keys(self.keys))?;
        let present = object.present;
        if present == status_entry::role {
            Ok(StatusMenuItem::Role {
                role: object.required(status_entry::field::role, variant::<StatusRole, 8>)?,
            })
        } else if present == status_entry::separator {
            object.required(status_entry::field::separator, true_only)?;
            Ok(StatusMenuItem::Separator {
                separator: dekto_core::MenuSeparator,
            })
        } else if present == status_entry::label.union(status_entry::items) {
            let label = object.required(status_entry::field::label, |value| {
                menu_label(value, totals)
            })?;
            if depth == MAX_MENU_DEPTH {
                return Err(fail(Reason::StatusItems(StatusItemsError::Depth)))
                    .field(status_entry::field::items.name);
            }
            let items = object.required(status_entry::field::items, |value| {
                self.status_menu(value, depth + 1, totals)
            })?;
            Ok(StatusMenuItem::Submenu { label, items })
        } else if present.has_all(COMMAND_REQUIRED) && present.only(COMMAND) {
            let item = object.required(status_entry::field::item, |value| {
                MenuItemToken::new(integer(value)?).map_err(|error| fail(error.into()))
            })?;
            let label = object.required(status_entry::field::label, |value| {
                menu_label(value, totals)
            })?;
            if !totals.tokens.insert(item) {
                return Err(fail(Reason::StatusItems(StatusItemsError::DuplicateItem)))
                    .field(status_entry::field::item.name);
            }
            let flag = |field: Field| {
                object
                    .optional(field, boolean)
                    .map(Option::unwrap_or_default)
            };
            Ok(StatusMenuItem::Command {
                item,
                label,
                checked: flag(status_entry::field::checked)?,
                disabled: flag(status_entry::field::disabled)?,
                activates: flag(status_entry::field::activates)?,
            })
        } else {
            Err(fail(Reason::VariantCount))
        }
    }
}

/// Puts `reason` in place of a list or string over its bound, so the bound reports the
/// rule apply would name; every other failure is kept.
fn bounded(mut error: DecodeError, reason: StatusItemsError) -> DecodeError {
    if matches!(error.reason, Reason::Budget(_)) {
        error.reason = Reason::StatusItems(reason);
    }
    error
}

/// A string of 1..=`limit` UTF-8 bytes without controls, as core's status text rule
/// reads; anything else fails with `reason`.
fn status_text(
    value: Value<'_>,
    limit: usize,
    reason: StatusItemsError,
) -> Result<String, DecodeError> {
    let text = text(value, limit).map_err(|error| bounded(error, reason))?;
    if text.is_empty() || text.chars().any(char::is_control) {
        return Err(fail(Reason::StatusItems(reason)));
    }
    Ok(text)
}

/// An SF Symbols name: 1..=64 bytes of `a`-`z`, `0`-`9` and `.`, with no leading,
/// trailing or doubled dot.
fn symbol(value: Value<'_>) -> Result<String, DecodeError> {
    let symbol = text(value, MAX_STATUS_SYMBOL_BYTES)
        .map_err(|error| bounded(error, StatusItemsError::Symbol))?;
    let grammatical = symbol.split('.').all(|part| {
        !part.is_empty()
            && part
                .bytes()
                .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit())
    });
    if !grammatical {
        return Err(fail(Reason::StatusItems(StatusItemsError::Symbol)));
    }
    Ok(symbol)
}

/// A command or submenu label, then its share of the declaration's label bytes.
fn menu_label(value: Value<'_>, totals: &mut MenuTotals) -> Result<String, DecodeError> {
    let label = status_text(value, MAX_MENU_LABEL_BYTES, StatusItemsError::Label)?;
    totals.label_bytes += label.len();
    if totals.label_bytes > MAX_TOTAL_STATUS_LABEL_BYTES {
        return Err(fail(Reason::StatusItems(StatusItemsError::LabelBudget)));
    }
    Ok(label)
}
