//! Serde mirror of the `table` wire shapes, compiled only with the `serde` feature: the
//! Rust test DSL and the oracle the production decoder is diffed against.
use super::{Table, TableCell};
use crate::ValueError;

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct TableWire {
    #[serde(default)]
    alternating: bool,
}

impl From<crate::protocol::wire::MapOnly<TableWire>> for Table {
    fn from(
        crate::protocol::wire::MapOnly(wire): crate::protocol::wire::MapOnly<TableWire>,
    ) -> Self {
        Self {
            alternating: wire.alternating,
        }
    }
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct TableCellWire {
    column: u32,
}

impl TryFrom<crate::protocol::wire::MapOnly<TableCellWire>> for TableCell {
    type Error = ValueError;

    fn try_from(
        crate::protocol::wire::MapOnly(wire): crate::protocol::wire::MapOnly<TableCellWire>,
    ) -> Result<Self, Self::Error> {
        Self::new(wire.column)
    }
}
