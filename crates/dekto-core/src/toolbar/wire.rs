//! Serde mirror of the `toolbar` wire shapes, compiled only with the `serde` feature: the
//! Rust test DSL and the oracle the production decoder is diffed against.
use super::{MAX_TOOLBAR_OVERFLOW_ITEMS, Toolbar, ToolbarOverflow, ToolbarPriority};
use crate::protocol::wire::MapOnly;
use crate::{NodeId, ValueError};

// Externally tagged, so null, an empty object, an unknown key and two keys all fail.
// Each body goes through `MapOnly` because derived struct decoding would also accept a
// sequence, which the TypeScript schema and the live decoder reject.
#[derive(serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum ToolbarWire {
    Bar(MapOnly<Empty>),
    Item(MapOnly<ItemWire>),
    Space(MapOnly<Empty>),
    Overflow(MapOnly<Empty>),
}

/// A role body that takes no field.
#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Empty {}

#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct ItemWire {
    #[serde(default, skip_serializing_if = "standard")]
    priority: ToolbarPriority,
}

#[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "serde passes skipped fields by reference"
)]
fn standard(priority: &ToolbarPriority) -> bool {
    *priority == ToolbarPriority::Standard
}

impl From<ToolbarWire> for Toolbar {
    fn from(wire: ToolbarWire) -> Self {
        match wire {
            ToolbarWire::Bar(_) => Self::Bar,
            ToolbarWire::Item(MapOnly(item)) => Self::Item {
                priority: item.priority,
            },
            ToolbarWire::Space(_) => Self::Space,
            ToolbarWire::Overflow(_) => Self::Overflow,
        }
    }
}

impl From<Toolbar> for ToolbarWire {
    fn from(toolbar: Toolbar) -> Self {
        match toolbar {
            Toolbar::Bar => Self::Bar(MapOnly(Empty {})),
            Toolbar::Item { priority } => Self::Item(MapOnly(ItemWire { priority })),
            Toolbar::Space => Self::Space(MapOnly(Empty {})),
            Toolbar::Overflow => Self::Overflow(MapOnly(Empty {})),
        }
    }
}

#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct ToolbarOverflowWire {
    #[serde(deserialize_with = "decode_items")]
    items: Box<[NodeId]>,
}

impl TryFrom<MapOnly<ToolbarOverflowWire>> for ToolbarOverflow {
    type Error = ValueError;

    fn try_from(MapOnly(wire): MapOnly<ToolbarOverflowWire>) -> Result<Self, Self::Error> {
        Self::new(wire.items)
    }
}

impl From<ToolbarOverflow> for ToolbarOverflowWire {
    fn from(overflow: ToolbarOverflow) -> Self {
        Self {
            items: overflow.items,
        }
    }
}

/// Decodes at most `MAX_TOOLBAR_OVERFLOW_ITEMS + 1` entries, so an oversized array
/// fails without buffering it; `ToolbarOverflow::new` reports the count error.
fn decode_items<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Box<[NodeId]>, D::Error> {
    struct Visitor;

    impl<'de> serde::de::Visitor<'de> for Visitor {
        type Value = Box<[NodeId]>;

        fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            formatter.write_str("at most 255 toolbar items")
        }

        fn visit_seq<A: serde::de::SeqAccess<'de>>(
            self,
            mut sequence: A,
        ) -> Result<Self::Value, A::Error> {
            let mut items = Vec::new();
            while let Some(item) = sequence.next_element::<NodeId>()? {
                if items.len() == MAX_TOOLBAR_OVERFLOW_ITEMS {
                    return Err(serde::de::Error::custom("toolbar item cap"));
                }
                items.push(item);
            }
            Ok(items.into_boxed_slice())
        }
    }

    deserializer.deserialize_seq(Visitor)
}
