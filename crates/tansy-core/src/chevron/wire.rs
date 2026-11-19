//! Serde mirror of the `chevron` wire shapes, compiled only with the `serde` feature: the
//! Rust test DSL and the oracle the production decoder is diffed against.
use super::{Chevron, ChevronDirection};
use crate::Color;

#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct ChevronWire {
    #[serde(default)]
    direction: ChevronDirection,
    color: Color,
}

impl From<crate::protocol::wire::MapOnly<ChevronWire>> for Chevron {
    fn from(
        crate::protocol::wire::MapOnly(wire): crate::protocol::wire::MapOnly<ChevronWire>,
    ) -> Self {
        Self {
            direction: wire.direction,
            color: wire.color,
        }
    }
}

impl From<Chevron> for ChevronWire {
    fn from(chevron: Chevron) -> Self {
        Self {
            direction: chevron.direction,
            color: chevron.color,
        }
    }
}
