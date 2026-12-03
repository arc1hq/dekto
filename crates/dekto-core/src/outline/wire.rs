//! Serde mirror of the `outline` wire shapes, compiled only with the `serde` feature: the
//! Rust test DSL and the oracle the production decoder is diffed against.
use super::{Disclosure, DisclosureAction, DisclosureInput, OutlineRow};
use crate::ValueError;

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct OutlineRowWire {
    level: u32,
    expandable: bool,
    expanded: bool,
}

impl TryFrom<crate::protocol::wire::MapOnly<OutlineRowWire>> for OutlineRow {
    type Error = ValueError;

    fn try_from(
        crate::protocol::wire::MapOnly(wire): crate::protocol::wire::MapOnly<OutlineRowWire>,
    ) -> Result<Self, Self::Error> {
        Self::new(wire.level, wire.expandable, wire.expanded)
    }
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct DisclosureWire {
    rows_revision: u64,
    index: u32,
    action: DisclosureAction,
    recursive: bool,
    input: DisclosureInput,
}

impl TryFrom<crate::protocol::wire::MapOnly<DisclosureWire>> for Disclosure {
    type Error = ValueError;

    fn try_from(
        crate::protocol::wire::MapOnly(wire): crate::protocol::wire::MapOnly<DisclosureWire>,
    ) -> Result<Self, Self::Error> {
        Self::new(
            wire.rows_revision,
            wire.index,
            wire.action,
            wire.recursive,
            wire.input,
        )
    }
}
