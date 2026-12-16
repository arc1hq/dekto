//! Serde mirror of the `split` wire shapes, compiled only with the `serde` feature: the
//! Rust test DSL and the oracle the production decoder is diffed against.
use super::{
    DEFAULT_DIVIDER_COLOR, DividerDrag, MAX_SPLIT_PANES, Split, SplitChange, SplitPane,
    SplitPaneRequest, SplitPaneSnapshot, SplitPriority, SplitThickness,
};
use crate::{ColorValue, Direction, NodeId, NonNegative, ValueError};

#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct SplitWire {
    #[serde(default = "default_direction")]
    direction: Direction,
    #[serde(default = "default_thickness")]
    thickness: SplitThickness,
    #[serde(default = "default_divider_color")]
    divider_color: ColorValue,
    #[serde(default)]
    split_change: bool,
    #[serde(default)]
    drag: DividerDrag,
    #[serde(default = "zero")]
    divider_inset: NonNegative,
}

const fn default_direction() -> Direction {
    Direction::Row
}

const fn default_thickness() -> SplitThickness {
    SplitThickness::DEFAULT
}

const fn default_divider_color() -> ColorValue {
    DEFAULT_DIVIDER_COLOR
}

impl From<crate::protocol::wire::MapOnly<SplitWire>> for Split {
    fn from(
        crate::protocol::wire::MapOnly(wire): crate::protocol::wire::MapOnly<SplitWire>,
    ) -> Self {
        Self {
            direction: wire.direction,
            thickness: wire.thickness,
            divider_color: wire.divider_color,
            split_change: wire.split_change,
            drag: wire.drag,
            divider_inset: wire.divider_inset,
        }
    }
}

impl From<Split> for SplitWire {
    fn from(split: Split) -> Self {
        Self {
            direction: split.direction,
            thickness: split.thickness,
            divider_color: split.divider_color,
            split_change: split.split_change,
            drag: split.drag,
            divider_inset: split.divider_inset,
        }
    }
}

#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct SplitPaneWire {
    #[serde(default = "zero")]
    min: NonNegative,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "crate::protocol::wire::present"
    )]
    max: Option<NonNegative>,
    #[serde(default = "default_priority")]
    priority: SplitPriority,
    #[serde(default)]
    collapsible: bool,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "crate::protocol::wire::present"
    )]
    default_size: Option<NonNegative>,
    #[serde(default)]
    default_collapsed: bool,
}

const fn zero() -> NonNegative {
    NonNegative::ZERO
}

const fn default_priority() -> SplitPriority {
    SplitPriority::DEFAULT
}

impl From<crate::protocol::wire::MapOnly<SplitPaneWire>> for SplitPane {
    fn from(
        crate::protocol::wire::MapOnly(wire): crate::protocol::wire::MapOnly<SplitPaneWire>,
    ) -> Self {
        Self {
            min: wire.min,
            max: wire.max,
            priority: wire.priority,
            collapsible: wire.collapsible,
            default_size: wire.default_size,
            default_collapsed: wire.default_collapsed,
        }
    }
}

impl From<SplitPane> for SplitPaneWire {
    fn from(pane: SplitPane) -> Self {
        Self {
            min: pane.min,
            max: pane.max,
            priority: pane.priority,
            collapsible: pane.collapsible,
            default_size: pane.default_size,
            default_collapsed: pane.default_collapsed,
        }
    }
}

#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct SplitPaneRequestWire {
    id: NodeId,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "crate::protocol::wire::present"
    )]
    size: Option<NonNegative>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "crate::protocol::wire::present"
    )]
    collapsed: Option<bool>,
}

impl TryFrom<crate::protocol::wire::MapOnly<SplitPaneRequestWire>> for SplitPaneRequest {
    type Error = ValueError;

    fn try_from(
        crate::protocol::wire::MapOnly(wire): crate::protocol::wire::MapOnly<SplitPaneRequestWire>,
    ) -> Result<Self, Self::Error> {
        Self::new(wire.id, wire.size, wire.collapsed)
    }
}

impl From<SplitPaneRequest> for SplitPaneRequestWire {
    fn from(request: SplitPaneRequest) -> Self {
        Self {
            id: request.id,
            size: request.size,
            collapsed: request.collapsed,
        }
    }
}

#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct SplitPaneSnapshotWire {
    node: NodeId,
    size: NonNegative,
    collapsed: bool,
}

impl From<crate::protocol::wire::MapOnly<SplitPaneSnapshotWire>> for SplitPaneSnapshot {
    fn from(
        crate::protocol::wire::MapOnly(wire): crate::protocol::wire::MapOnly<SplitPaneSnapshotWire>,
    ) -> Self {
        Self {
            node: wire.node,
            size: wire.size,
            collapsed: wire.collapsed,
        }
    }
}

impl From<SplitPaneSnapshot> for SplitPaneSnapshotWire {
    fn from(pane: SplitPaneSnapshot) -> Self {
        Self {
            node: pane.node,
            size: pane.size,
            collapsed: pane.collapsed,
        }
    }
}

#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct SplitChangeWire {
    #[serde(deserialize_with = "decode_panes")]
    panes: Box<[SplitPaneSnapshot]>,
    active: bool,
}

impl TryFrom<crate::protocol::wire::MapOnly<SplitChangeWire>> for SplitChange {
    type Error = ValueError;

    fn try_from(
        crate::protocol::wire::MapOnly(wire): crate::protocol::wire::MapOnly<SplitChangeWire>,
    ) -> Result<Self, Self::Error> {
        Self::new(wire.panes, wire.active)
    }
}

impl From<SplitChange> for SplitChangeWire {
    fn from(change: SplitChange) -> Self {
        Self {
            panes: change.panes,
            active: change.active,
        }
    }
}

/// Decodes at most `MAX_SPLIT_PANES + 1` entries, so an oversized array fails without
/// buffering it; `SplitChange::new` reports the count error.
fn decode_panes<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Box<[SplitPaneSnapshot]>, D::Error> {
    struct Visitor;

    impl<'de> serde::de::Visitor<'de> for Visitor {
        type Value = Box<[SplitPaneSnapshot]>;

        fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            formatter.write_str("at most 256 split panes")
        }

        fn visit_seq<A: serde::de::SeqAccess<'de>>(
            self,
            mut sequence: A,
        ) -> Result<Self::Value, A::Error> {
            let mut panes = Vec::new();
            while let Some(pane) = sequence.next_element::<SplitPaneSnapshot>()? {
                if panes.len() == MAX_SPLIT_PANES {
                    return Err(serde::de::Error::custom("split pane cap"));
                }
                panes.push(pane);
            }
            Ok(panes.into_boxed_slice())
        }
    }

    deserializer.deserialize_seq(Visitor)
}
