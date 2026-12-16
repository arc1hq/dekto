//! Serde mirror of the `chevron` wire shapes, compiled only with the `serde` feature: the
//! Rust test DSL and the oracle the production decoder is diffed against.
use super::{Chevron, ChevronDirection};
use crate::ColorValue;

#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct ChevronWire {
    #[serde(default)]
    direction: ChevronDirection,
    color: ColorValue,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "crate::protocol::wire::present"
    )]
    inactive_color: Option<ColorValue>,
}

impl From<crate::protocol::wire::MapOnly<ChevronWire>> for Chevron {
    fn from(
        crate::protocol::wire::MapOnly(wire): crate::protocol::wire::MapOnly<ChevronWire>,
    ) -> Self {
        Self {
            direction: wire.direction,
            color: wire.color,
            inactive_color: wire.inactive_color,
        }
    }
}

impl From<Chevron> for ChevronWire {
    fn from(chevron: Chevron) -> Self {
        Self {
            direction: chevron.direction,
            color: chevron.color,
            inactive_color: chevron.inactive_color,
        }
    }
}
