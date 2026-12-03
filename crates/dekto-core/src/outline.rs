//! Bounded outline declarations, ordered disclosure intents and the list config rule
//! the tree checks for outline lists.
use crate::{MAX_ID, MAX_LIST_COUNT, ValueError};

#[cfg(feature = "serde")]
mod wire;

/// Maximum logical outline depth, independent of host-tree depth.
pub const MAX_OUTLINE_LEVEL: u32 = 4096;

/// Mounted wrapper hierarchy. Construction rejects expanded leaves and invalid depth.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(
    feature = "serde",
    serde(try_from = "crate::protocol::wire::MapOnly<wire::OutlineRowWire>")
)]
pub struct OutlineRow {
    level: u32,
    expandable: bool,
    expanded: bool,
}

impl OutlineRow {
    /// Constructs a one-based bounded depth and consistent expansion declaration.
    ///
    /// # Errors
    /// Returns `OutlineRow` for depth outside 1..=4096 or an expanded leaf.
    pub fn new(level: u32, expandable: bool, expanded: bool) -> Result<Self, ValueError> {
        if !(1..=MAX_OUTLINE_LEVEL).contains(&level) || (expanded && !expandable) {
            return Err(ValueError::OutlineRow);
        }
        Ok(Self {
            level,
            expandable,
            expanded,
        })
    }

    /// One-based logical depth.
    #[must_use]
    pub const fn level(self) -> u32 {
        self.level
    }

    /// Whether this row has children.
    #[must_use]
    pub const fn expandable(self) -> bool {
        self.expandable
    }

    /// Committed expansion state; leaves are always false.
    #[must_use]
    pub const fn expanded(self) -> bool {
        self.expanded
    }
}

/// Structural navigation or an idempotent desired expansion state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(
    feature = "serde",
    derive(serde::Serialize, serde::Deserialize),
    serde(rename_all = "snake_case")
)]
pub enum DisclosureAction {
    /// Expand, or enter the first child if already expanded.
    Right,
    /// Collapse, or navigate to the parent if already collapsed.
    Left,
    /// Request expansion.
    Expand,
    /// Request collapse.
    Collapse,
}

/// Origin of a disclosure intent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(
    feature = "serde",
    derive(serde::Serialize, serde::Deserialize),
    serde(rename_all = "snake_case")
)]
pub enum DisclosureInput {
    /// Native structural key routing.
    Keyboard,
    /// Native triangle hit capture.
    Pointer,
    /// Platform accessibility action.
    Accessibility,
}

/// Ordered intent identified by row-space revision and index, including unmounted rows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(
    feature = "serde",
    serde(try_from = "crate::protocol::wire::MapOnly<wire::DisclosureWire>")
)]
pub struct Disclosure {
    rows_revision: u64,
    index: u32,
    /// Structural command.
    pub action: DisclosureAction,
    /// Apply expansion/collapse recursively to the subtree.
    pub recursive: bool,
    /// Native source of the intent.
    pub input: DisclosureInput,
}

impl Disclosure {
    /// Constructs an intent with a safe revision and index below 2^24.
    ///
    /// # Errors
    /// Returns `Disclosure` for an unsafe revision or out-of-range index.
    pub fn new(
        rows_revision: u64,
        index: u32,
        action: DisclosureAction,
        recursive: bool,
        input: DisclosureInput,
    ) -> Result<Self, ValueError> {
        if rows_revision > MAX_ID || index >= MAX_LIST_COUNT {
            return Err(ValueError::Disclosure);
        }
        Ok(Self {
            rows_revision,
            index,
            action,
            recursive,
            input,
        })
    }

    /// Revision against which the index establishes row identity.
    #[must_use]
    pub const fn rows_revision(self) -> u64 {
        self.rows_revision
    }

    /// Logical target row, whether mounted or a placeholder.
    #[must_use]
    pub const fn index(self) -> u32 {
        self.index
    }
}

/// Whether an outline list config also declares a combination v36 rejects with
/// `conflict`: a horizontal axis, no selection, reorder, or any row metadata. Row
/// metadata is the only way to mark sticky, header or decoration rows, so a config
/// that passes this check makes every direct child of the list an item row.
pub(crate) fn outline_conflicts(config: &crate::ListConfig) -> bool {
    config.outline
        && (config.axis != crate::ListAxis::Vertical
            || config.selection.is_none()
            || config.reorder
            || !config.row_metadata.is_empty())
}
