//! Serde mirror of the `status_items` wire shapes, compiled only with the `serde` feature:
//! the Rust test DSL and the oracle the production decoder is diffed against. Every object
//! is exact and decodes only from a map; no key may be `null`. Lists stop one past their
//! own bound while streaming, and a menu's `items` key is refused at the depth limit
//! before its value is read. The cross-list totals are `validate`'s.
use super::{
    MAX_STATUS_ITEMS, MAX_STATUS_MENU_ITEMS, StatusIcon, StatusItem, StatusItems, StatusMenuItem,
    StatusRole,
};
use crate::{MAX_MENU_DEPTH, MenuItemToken, MenuSeparator};
use serde::de::{DeserializeSeed, Error, MapAccess, SeqAccess, Visitor};
use serde::ser::SerializeSeq;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::fmt;

#[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "serde's skip_serializing_if passes the field by reference"
)]
pub(super) fn is_true(value: &bool) -> bool {
    *value
}

/// Stores a key's value once; a repeated key is an error.
fn once<'de, M: MapAccess<'de>, T: Deserialize<'de>>(
    map: &mut M,
    slot: &mut Option<T>,
) -> Result<(), M::Error> {
    if slot.is_some() {
        return Err(M::Error::custom("duplicate field"));
    }
    *slot = Some(map.next_value()?);
    Ok(())
}

/// One menu entry at `depth`, where an item's own menu is level 1.
struct EntrySeed(usize);

impl<'de> DeserializeSeed<'de> for EntrySeed {
    type Value = StatusMenuItem;

    fn deserialize<D: Deserializer<'de>>(self, decoder: D) -> Result<StatusMenuItem, D::Error> {
        decoder.deserialize_map(self)
    }
}

impl<'de> Visitor<'de> for EntrySeed {
    type Value = StatusMenuItem;

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("an exact status menu entry")
    }

    fn visit_map<M: MapAccess<'de>>(self, mut map: M) -> Result<StatusMenuItem, M::Error> {
        let mut item = None::<MenuItemToken>;
        let mut label = None::<String>;
        let mut checked = None::<bool>;
        let mut disabled = None::<bool>;
        let mut activates = None::<bool>;
        let mut role = None::<StatusRole>;
        let mut separator = None::<bool>;
        let mut items = None;
        while let Some(key) = map.next_key::<String>()? {
            match key.as_str() {
                "item" => once(&mut map, &mut item)?,
                "label" => once(&mut map, &mut label)?,
                "checked" => once(&mut map, &mut checked)?,
                "disabled" => once(&mut map, &mut disabled)?,
                "activates" => once(&mut map, &mut activates)?,
                "role" => once(&mut map, &mut role)?,
                "separator" => once(&mut map, &mut separator)?,
                "items" => {
                    if items.is_some() {
                        return Err(M::Error::custom("duplicate field"));
                    }
                    if self.0 >= MAX_MENU_DEPTH {
                        return Err(M::Error::custom("status menu depth"));
                    }
                    items = Some(map.next_value_seed(MenuSeed(self.0 + 1))?);
                }
                _ => return Err(M::Error::custom("unknown status menu field")),
            }
        }
        let command_fields = checked.is_some() || disabled.is_some() || activates.is_some();
        match (item, label, role, separator, items) {
            (Some(item), Some(label), None, None, None) => Ok(StatusMenuItem::Command {
                item,
                label,
                checked: checked.unwrap_or(false),
                disabled: disabled.unwrap_or(false),
                activates: activates.unwrap_or(false),
            }),
            (None, None, Some(role), None, None) if !command_fields => {
                Ok(StatusMenuItem::Role { role })
            }
            (None, None, None, Some(true), None) if !command_fields => {
                Ok(StatusMenuItem::Separator {
                    separator: MenuSeparator,
                })
            }
            (None, Some(label), None, None, Some(items)) if !command_fields => {
                Ok(StatusMenuItem::Submenu { label, items })
            }
            _ => Err(M::Error::custom("invalid status menu shape")),
        }
    }
}

/// One menu list at `depth`.
struct MenuSeed(usize);

impl<'de> DeserializeSeed<'de> for MenuSeed {
    type Value = Vec<StatusMenuItem>;

    fn deserialize<D: Deserializer<'de>>(self, decoder: D) -> Result<Self::Value, D::Error> {
        decoder.deserialize_seq(self)
    }
}

impl<'de> Visitor<'de> for MenuSeed {
    type Value = Vec<StatusMenuItem>;

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("bounded status menu entries")
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut sequence: A) -> Result<Self::Value, A::Error> {
        let mut entries = Vec::new();
        while let Some(entry) = sequence.next_element_seed(EntrySeed(self.0))? {
            if entries.len() == MAX_STATUS_MENU_ITEMS {
                return Err(A::Error::custom("status menu count"));
            }
            entries.push(entry);
        }
        Ok(entries)
    }
}

impl<'de> Deserialize<'de> for StatusMenuItem {
    fn deserialize<D: Deserializer<'de>>(decoder: D) -> Result<Self, D::Error> {
        EntrySeed(1).deserialize(decoder)
    }
}

impl<'de> Deserialize<'de> for StatusIcon {
    fn deserialize<D: Deserializer<'de>>(decoder: D) -> Result<Self, D::Error> {
        struct IconVisitor;

        impl<'de> Visitor<'de> for IconVisitor {
            type Value = StatusIcon;

            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str("an exact status icon")
            }

            fn visit_map<M: MapAccess<'de>>(self, mut map: M) -> Result<StatusIcon, M::Error> {
                let mut symbol = None::<String>;
                let mut bundle = None::<String>;
                let mut template = None::<bool>;
                while let Some(key) = map.next_key::<String>()? {
                    match key.as_str() {
                        "symbol" => once(&mut map, &mut symbol)?,
                        "bundle" => once(&mut map, &mut bundle)?,
                        "template" => once(&mut map, &mut template)?,
                        _ => return Err(M::Error::custom("unknown status icon field")),
                    }
                }
                match (symbol, bundle, template) {
                    (Some(symbol), None, None) => Ok(StatusIcon::Symbol { symbol }),
                    (None, Some(bundle), template) => Ok(StatusIcon::Bundle {
                        bundle,
                        template: template.unwrap_or(true),
                    }),
                    _ => Err(M::Error::custom("invalid status icon shape")),
                }
            }
        }
        decoder.deserialize_map(IconVisitor)
    }
}

impl<'de> Deserialize<'de> for StatusItem {
    fn deserialize<D: Deserializer<'de>>(decoder: D) -> Result<Self, D::Error> {
        struct ItemVisitor;

        impl<'de> Visitor<'de> for ItemVisitor {
            type Value = StatusItem;

            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str("an exact status item")
            }

            fn visit_map<M: MapAccess<'de>>(self, mut map: M) -> Result<StatusItem, M::Error> {
                let mut icon = None::<StatusIcon>;
                let mut title = None::<String>;
                let mut tooltip = None::<String>;
                let mut label = None::<String>;
                let mut menu = None;
                while let Some(key) = map.next_key::<String>()? {
                    match key.as_str() {
                        "icon" => once(&mut map, &mut icon)?,
                        "title" => once(&mut map, &mut title)?,
                        "tooltip" => once(&mut map, &mut tooltip)?,
                        "label" => once(&mut map, &mut label)?,
                        "menu" => {
                            if menu.is_some() {
                                return Err(M::Error::custom("duplicate field"));
                            }
                            menu = Some(map.next_value_seed(MenuSeed(1))?);
                        }
                        _ => return Err(M::Error::custom("unknown status item field")),
                    }
                }
                Ok(StatusItem {
                    icon,
                    title,
                    tooltip,
                    label,
                    menu: menu.unwrap_or_default(),
                })
            }
        }
        decoder.deserialize_map(ItemVisitor)
    }
}

impl Serialize for StatusItems {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut sequence = serializer.serialize_seq(Some(self.items.len()))?;
        for item in &self.items {
            sequence.serialize_element(item)?;
        }
        sequence.end()
    }
}

impl<'de> Deserialize<'de> for StatusItems {
    fn deserialize<D: Deserializer<'de>>(decoder: D) -> Result<Self, D::Error> {
        struct ItemsVisitor;

        impl<'de> Visitor<'de> for ItemsVisitor {
            type Value = StatusItems;

            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str("bounded status items")
            }

            fn visit_seq<A: SeqAccess<'de>>(
                self,
                mut sequence: A,
            ) -> Result<StatusItems, A::Error> {
                let mut items = Vec::new();
                while let Some(item) = sequence.next_element::<StatusItem>()? {
                    if items.len() == MAX_STATUS_ITEMS {
                        return Err(A::Error::custom("status item count"));
                    }
                    items.push(item);
                }
                Ok(StatusItems { items })
            }
        }
        decoder.deserialize_seq(ItemsVisitor)
    }
}
