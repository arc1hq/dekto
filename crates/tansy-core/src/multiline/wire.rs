//! Serde mirror of the `multiline` wire shapes, compiled only with the `serde` feature: the
//! Rust test DSL and the oracle the production decoder is diffed against.
use super::{InputEnter, Multiline, MultilineError};

#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Wire {
    #[serde(default)]
    enter: InputEnter,
    #[serde(default = "one")]
    min_lines: u64,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "present"
    )]
    max_lines: Option<u64>,
}

fn one() -> u64 {
    1
}

fn present<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<Option<u64>, D::Error> {
    <u64 as serde::Deserialize>::deserialize(deserializer).map(Some)
}

impl TryFrom<crate::protocol::wire::MapOnly<Wire>> for Multiline {
    type Error = MultilineError;

    fn try_from(
        crate::protocol::wire::MapOnly(wire): crate::protocol::wire::MapOnly<Wire>,
    ) -> Result<Self, Self::Error> {
        Self::new(wire.enter, wire.min_lines, wire.max_lines)
    }
}

impl From<Multiline> for Wire {
    fn from(value: Multiline) -> Self {
        Self {
            enter: value.enter,
            min_lines: u64::from(value.min_lines),
            max_lines: value.max_lines.map(u64::from),
        }
    }
}
