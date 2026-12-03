//! Serde mirror of the `menu_bar` wire shapes, compiled only with the `serde` feature: the
//! Rust test DSL and the oracle the production decoder is diffed against. Streaming item
//! decoding checks depth before reading nested entries.
use super::{MAX_MENU_DEPTH, MAX_MENU_ITEMS, MenuItem, MenuRole, MenuSeparator, MenuShortcut};
use crate::MenuItemToken;
use serde::de::{DeserializeSeed, Error, MapAccess, SeqAccess, Visitor};
use serde::{Deserialize, Deserializer};
use std::fmt;

struct ItemSeed(usize);

impl<'de> DeserializeSeed<'de> for ItemSeed {
    type Value = MenuItem;

    fn deserialize<D: Deserializer<'de>>(self, decoder: D) -> Result<MenuItem, D::Error> {
        decoder.deserialize_map(self)
    }
}

impl<'de> Visitor<'de> for ItemSeed {
    type Value = MenuItem;

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("an exact menu item")
    }

    fn visit_map<M: MapAccess<'de>>(self, mut map: M) -> Result<MenuItem, M::Error> {
        let mut item = None;
        let mut label = None;
        let mut shortcut = None;
        let mut checked = None;
        let mut disabled = None;
        let mut role = None;
        let mut separator = None;
        let mut items = None;
        while let Some(key) = map.next_key::<String>()? {
            macro_rules! field {
                ($slot:ident, $type:ty) => {{
                    if $slot.is_some() {
                        return Err(M::Error::custom("duplicate field"));
                    }
                    $slot = Some(map.next_value::<$type>()?);
                }};
            }
            match key.as_str() {
                "item" => field!(item, MenuItemToken),
                "label" => field!(label, String),
                "shortcut" => field!(shortcut, crate::protocol::wire::MapOnly<MenuShortcut>),
                "checked" => field!(checked, bool),
                "disabled" => field!(disabled, bool),
                "role" => field!(role, MenuRole),
                "separator" => field!(separator, bool),
                "items" => {
                    if items.is_some() {
                        return Err(M::Error::custom("duplicate field"));
                    }
                    if self.0 >= MAX_MENU_DEPTH {
                        return Err(M::Error::custom("menu depth"));
                    }
                    items = Some(map.next_value_seed(ItemsSeed(self.0 + 1))?);
                }
                _ => return Err(M::Error::custom("unknown menu field")),
            }
        }
        let command_fields = shortcut.is_some() || checked.is_some() || disabled.is_some();
        match (item, label, role, separator, items) {
            (Some(item), Some(label), None, None, None) => Ok(MenuItem::Command {
                item,
                label,
                shortcut: shortcut.map(|crate::protocol::wire::MapOnly(shortcut)| shortcut),
                checked: checked.unwrap_or(false),
                disabled: disabled.unwrap_or(false),
            }),
            (None, None, Some(role), None, None) if !command_fields => Ok(MenuItem::Role { role }),
            (None, None, None, Some(true), None) if !command_fields => Ok(MenuItem::Separator {
                separator: super::MenuSeparator,
            }),
            (None, Some(label), None, None, Some(items)) if !command_fields => {
                Ok(MenuItem::Submenu { label, items })
            }
            _ => Err(M::Error::custom("invalid menu shape")),
        }
    }
}

struct ItemsSeed(usize);

impl<'de> DeserializeSeed<'de> for ItemsSeed {
    type Value = Vec<MenuItem>;

    fn deserialize<D: Deserializer<'de>>(self, decoder: D) -> Result<Self::Value, D::Error> {
        decoder.deserialize_seq(self)
    }
}

impl<'de> Visitor<'de> for ItemsSeed {
    type Value = Vec<MenuItem>;

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("bounded menu entries")
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut sequence: A) -> Result<Self::Value, A::Error> {
        let mut items = Vec::new();
        while let Some(item) = sequence.next_element_seed(ItemSeed(self.0))? {
            if items.len() == MAX_MENU_ITEMS {
                return Err(A::Error::custom("menu count"));
            }
            items.push(item);
        }
        Ok(items)
    }
}

impl<'de> Deserialize<'de> for MenuItem {
    fn deserialize<D: Deserializer<'de>>(decoder: D) -> Result<Self, D::Error> {
        ItemSeed(1).deserialize(decoder)
    }
}

pub(super) fn items<'de, D: Deserializer<'de>>(decoder: D) -> Result<Vec<MenuItem>, D::Error> {
    ItemsSeed(1).deserialize(decoder)
}

impl<'de> Deserialize<'de> for super::Menu {
    fn deserialize<D: Deserializer<'de>>(decoder: D) -> Result<Self, D::Error> {
        struct MenuVisitor;

        impl<'de> Visitor<'de> for MenuVisitor {
            type Value = super::Menu;

            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str("an exact top-level menu")
            }

            fn visit_map<M: MapAccess<'de>>(self, mut map: M) -> Result<Self::Value, M::Error> {
                let mut label = None;
                let mut standard = None;
                let mut items = None;
                while let Some(key) = map.next_key::<String>()? {
                    match key.as_str() {
                        "label" if label.is_none() => label = Some(map.next_value::<String>()?),
                        "standard" if standard.is_none() => {
                            standard = Some(map.next_value::<super::StandardMenu>()?);
                        }
                        "items" if items.is_none() => {
                            items = Some(map.next_value_seed(ItemsSeed(1))?);
                        }
                        _ => return Err(M::Error::custom("unknown or duplicate menu field")),
                    }
                }
                match (label, standard, items) {
                    (Some(label), None, Some(items)) => Ok(super::Menu::Custom { label, items }),
                    (None, Some(standard), None) => Ok(super::Menu::Standard { standard }),
                    _ => Err(M::Error::custom("invalid menu shape")),
                }
            }
        }
        decoder.deserialize_map(MenuVisitor)
    }
}

impl serde::Serialize for MenuSeparator {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_bool(true)
    }
}
