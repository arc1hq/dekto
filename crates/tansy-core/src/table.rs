//! Table container and cell declarations (protocol v39) and the batch-end shape rule
//! the tree checks for every table a batch touched.
//!
//! A table is a composition, not a node kind: a View declaring `table` whose direct
//! children are one row `split` (the header) and one vertical fixed-extent list (the
//! body). Body cells declare `table_cell` and stay inert unless they sit in a body row.
use crate::{Direction, ListAxis, ListConfig, ListExtent, MAX_SPLIT_PANES, Props, ValueError};

#[cfg(feature = "serde")]
mod wire;

/// Largest `table_cell.column`: one below the most panes a header split may have.
pub const MAX_TABLE_COLUMN: u32 = 255;

// The column fits a byte exactly, and names every pane ordinal a header can have.
const _: () = assert!(MAX_TABLE_COLUMN as usize == MAX_SPLIT_PANES - 1);
const _: () = assert!(MAX_TABLE_COLUMN == u8::MAX as u32);

/// View-only table container declaration. `{}` is the all-default table.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(
    feature = "serde",
    serde(from = "crate::protocol::wire::MapOnly<wire::TableWire>")
)]
pub struct Table {
    /// Whether native paints alternating row backgrounds under the body; default false.
    pub alternating: bool,
}

/// View-only body cell declaration: the header pane ordinal this cell is laid out
/// under. Construction guarantees `column <= MAX_TABLE_COLUMN`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(
    feature = "serde",
    serde(try_from = "crate::protocol::wire::MapOnly<wire::TableCellWire>")
)]
pub struct TableCell {
    column: u8,
}

impl TableCell {
    /// Accepts a column in `0..=MAX_TABLE_COLUMN`.
    ///
    /// # Errors
    /// Returns `OutOfRange` for a larger column.
    pub fn new(column: u32) -> Result<Self, ValueError> {
        u8::try_from(column)
            .map(|column| Self { column })
            .map_err(|_| ValueError::OutOfRange {
                value: f64::from(column),
                minimum: 0.0,
                maximum: f64::from(MAX_TABLE_COLUMN),
            })
    }

    /// The in-flow header pane ordinal this cell names.
    #[must_use]
    pub const fn column(self) -> u8 {
        self.column
    }
}

/// Whether a list config can be a table body: vertical, fixed extent, not an outline.
fn is_table_body(config: &ListConfig) -> bool {
    config.axis == ListAxis::Vertical
        && matches!(config.extent, ListExtent::Fixed(_))
        && !config.outline
}

#[cfg(test)]
thread_local! {
    // Direct children read by the shape rule; lets tests prove the work is bounded.
    pub(crate) static SHAPE_VISITS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// The v39 shape rule over a table's direct children, given as their common props
/// (`None` for a Raw child): exactly one child carries `split`, and it is a row split
/// (the header); exactly one carries `list`, and it is a table body. Other children
/// carry neither and are allowed. Reads each child once and stops at the first child
/// that makes the shape invalid.
pub(crate) fn shape_valid<'tree>(children: impl Iterator<Item = Option<&'tree Props>>) -> bool {
    let mut header = false;
    let mut body = false;
    for props in children {
        #[cfg(test)]
        SHAPE_VISITS.with(|visits| visits.set(visits.get() + 1));
        let Some(props) = props else {
            continue;
        };
        if let Some(split) = &props.split {
            if header || split.direction != Direction::Row {
                return false;
            }
            header = true;
        }
        // `conflict` keeps `split` and `list` off one View, so a child is at most one.
        if let Some(config) = props.list.as_deref() {
            if body || !is_table_body(config) {
                return false;
            }
            body = true;
        }
    }
    header && body
}

#[cfg(test)]
mod tests;
