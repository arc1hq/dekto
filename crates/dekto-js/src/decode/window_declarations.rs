//! The window-level declarations: a root's window title and edited state, and its
//! menu bar.
use super::{
    At, Atom, DecodeError, Decoder, Field, Keys, Persistent, Presence, Reason, boolean, fail, id,
    integer, text, true_only, variant,
};
use dekto_core::Op;
use rquickjs::{Object, Value};

impl Decoder<'_> {
    pub(super) fn window(&self, object: Object<'_>) -> Result<Op, DecodeError> {
        scan_list! { window_op { op, root, title, edited } }

        let object = self.exact_object(object, &window_op::keys(self.keys))?;
        Ok(Op::Window {
            root: object.required(window_op::field::root, id)?,
            title: object.required(window_op::field::title, |title| {
                if title.is_null() {
                    Ok(None)
                } else {
                    text(title, dekto_core::MAX_WINDOW_TITLE_BYTES).map(Some)
                }
            })?,
            edited: object.required(window_op::field::edited, boolean)?,
        })
    }

    pub(super) fn menu_bar(&self, object: Object<'_>) -> Result<Op, DecodeError> {
        scan_list! { menu_bar_op { op, root, menu } }

        let object = self.exact_object(object, &menu_bar_op::keys(self.keys))?;
        let root = object.required(menu_bar_op::field::root, id)?;
        let menu = object.required(menu_bar_op::field::menu, |menu| {
            if menu.is_null() {
                Ok(None)
            } else {
                self.menus(menu).map(|menu| Some(Box::new(menu)))
            }
        })?;
        Ok(Op::MenuBar { root, menu })
    }

    fn menus(&self, value: Value<'_>) -> Result<dekto_core::MenuBar, DecodeError> {
        scan_list! { menu_bar_body { app_items, menus } }

        let menu = self.exact(value, &menu_bar_body::keys(self.keys))?;
        let mut count = 0;
        let mut label_bytes = 0;
        let app_items = menu.required(menu_bar_body::field::app_items, |value| {
            self.menu_items(value, 1, &mut count, &mut label_bytes)
        })?;
        let menus = menu.required(menu_bar_body::field::menus, |value| {
            let (menus, length) = self.array(value, dekto_core::MAX_MENUS)?;
            let mut decoded = Vec::with_capacity(length);
            for index in 0..length {
                decoded.push(self.element(&menus, index).and_then(|value| {
                    self.menu(value, &mut count, &mut label_bytes).index(index)
                })?);
            }
            Ok(decoded)
        })?;
        let menu = dekto_core::MenuBar { app_items, menus };
        menu.validate().map_err(|error| fail(Reason::Menu(error)))?;
        Ok(menu)
    }

    fn menu(
        &self,
        value: Value<'_>,
        count: &mut usize,
        label_bytes: &mut usize,
    ) -> Result<dekto_core::Menu, DecodeError> {
        scan_list! { menu_bar { standard, label, items } }

        let object = self.scanned(value, &menu_bar::keys(self.keys))?;
        let present = object.present;
        if present == menu_bar::standard {
            Ok(dekto_core::Menu::Standard {
                standard: object.required(
                    menu_bar::field::standard,
                    variant::<dekto_core::StandardMenu, 16>,
                )?,
            })
        } else if present == menu_bar::label.union(menu_bar::items) {
            Ok(dekto_core::Menu::Custom {
                label: object.required(menu_bar::field::label, |value| {
                    menu_label(value, label_bytes)
                })?,
                items: object.required(menu_bar::field::items, |value| {
                    self.menu_items(value, 1, count, label_bytes)
                })?,
            })
        } else {
            Err(fail(Reason::VariantCount))
        }
    }

    fn menu_items(
        &self,
        value: Value<'_>,
        depth: usize,
        count: &mut usize,
        label_bytes: &mut usize,
    ) -> Result<Vec<dekto_core::MenuItem>, DecodeError> {
        use dekto_core::{MAX_MENU_DEPTH, MAX_MENU_ITEMS, MenuBarError};

        if depth > MAX_MENU_DEPTH {
            return Err(fail(Reason::Menu(MenuBarError::Depth)));
        }
        let (array, length) = self.array(value, MAX_MENU_ITEMS.saturating_sub(*count))?;
        *count += length;
        let mut items = Vec::with_capacity(length);
        for index in 0..length {
            let value = self.element(&array, index)?;
            items.push(
                self.menu_item(value, depth, count, label_bytes)
                    .index(index)?,
            );
        }
        Ok(items)
    }

    fn menu_item(
        &self,
        value: Value<'_>,
        depth: usize,
        count: &mut usize,
        label_bytes: &mut usize,
    ) -> Result<dekto_core::MenuItem, DecodeError> {
        use dekto_core::MenuItem;

        scan_list! {
            menu_items {
                item,
                label,
                shortcut,
                checked,
                disabled,
                role,
                separator,
                items,
            }
        }

        // A command carries its token and label and may carry only the optional
        // command keys besides.
        const COMMAND_REQUIRED: Presence = menu_items::item.union(menu_items::label);
        const COMMAND: Presence = COMMAND_REQUIRED
            .union(menu_items::shortcut)
            .union(menu_items::checked)
            .union(menu_items::disabled);
        let object = self.scanned(value, &menu_items::keys(self.keys))?;
        let present = object.present;
        if present == menu_items::role {
            Ok(MenuItem::Role {
                role: object
                    .required(menu_items::field::role, variant::<dekto_core::MenuRole, 16>)?,
            })
        } else if present == menu_items::separator {
            object.required(menu_items::field::separator, true_only)?;
            Ok(MenuItem::Separator {
                separator: dekto_core::MenuSeparator,
            })
        } else if present == menu_items::label.union(menu_items::items) {
            Ok(MenuItem::Submenu {
                label: object.required(menu_items::field::label, |value| {
                    menu_label(value, label_bytes)
                })?,
                items: object.required(menu_items::field::items, |value| {
                    self.menu_items(value, depth + 1, count, label_bytes)
                })?,
            })
        } else if present.has_all(COMMAND_REQUIRED) && present.only(COMMAND) {
            Ok(MenuItem::Command {
                item: object.required(menu_items::field::item, menu_item_token)?,
                label: object.required(menu_items::field::label, |value| {
                    menu_label(value, label_bytes)
                })?,
                shortcut: object.optional(menu_items::field::shortcut, |value| {
                    self.menu_shortcut(value)
                })?,
                checked: object
                    .optional(menu_items::field::checked, boolean)?
                    .unwrap_or(false),
                disabled: object
                    .optional(menu_items::field::disabled, boolean)?
                    .unwrap_or(false),
            })
        } else {
            Err(fail(Reason::VariantCount))
        }
    }

    fn menu_shortcut(&self, value: Value<'_>) -> Result<dekto_core::MenuShortcut, DecodeError> {
        scan_list! { menu_shortcut { key, mods } }

        let object = self.exact(value, &menu_shortcut::keys(self.keys))?;
        let key = object.required(menu_shortcut::field::key, |value| text(value, 16))?;
        let mods = object.required(menu_shortcut::field::mods, |value| {
            let (array, length) = self.array(value, 4)?;
            let mut mods = Vec::with_capacity(length);
            for index in 0..length {
                mods.push(self.element(&array, index).and_then(|value| {
                    variant::<dekto_core::MenuModifier, 8>(value).index(index)
                })?);
            }
            Ok(mods)
        })?;
        Ok(dekto_core::MenuShortcut { key, mods })
    }
}

fn menu_item_token(value: Value<'_>) -> Result<dekto_core::MenuItemToken, DecodeError> {
    dekto_core::MenuItemToken::new(integer(value)?).map_err(|error| fail(error.into()))
}

fn menu_label(value: Value<'_>, bytes: &mut usize) -> Result<String, DecodeError> {
    let label = text(value, 256usize.min(65_536usize.saturating_sub(*bytes)))?;
    *bytes += label.len();
    Ok(label)
}
