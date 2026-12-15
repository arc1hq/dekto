//! The View-only focus-group declaration: its axes, wrapping, activation and grid columns.
#[cfg(feature = "serde")]
use super::wire;

wire_enum! {
    /// Axes accepted by a declared native focus group.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
    pub enum FocusGroupOrientation {
        /// Accept horizontal arrow keys.
        Horizontal = "horizontal",
        /// Accept vertical arrow keys.
        Vertical = "vertical",
        /// Accept arrows on either axis.
        #[default]
        Both = "both",
    }
}

wire_enum! {
    /// Whether moving focus within a group also requests a press.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
    pub enum FocusGroupActivation {
        /// Selection requires an explicit activation.
        #[default]
        Manual = "manual",
        /// Moving focus requests activation of the destination.
        Automatic = "automatic",
    }
}

/// Largest `columns` a grid focus group may declare (protocol v47).
pub const MAX_FOCUS_GROUP_COLUMNS: u16 = 1024;

/// Why a grid focus-group declaration cannot be built.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum FocusGroupError {
    /// `columns` was outside `1..=MAX_FOCUS_GROUP_COLUMNS`.
    #[error("focus_group columns must be an integer in 1..=1024")]
    ColumnsRange,
    /// `columns` was declared on a group whose orientation is not `both`.
    #[error("focus_group columns requires orientation both")]
    ColumnsOrientation,
}

/// View-only declaration of native group navigation; contains no live focus state.
///
/// Two bytes with alignment one: the configuration byte keeps spare discriminants, so
/// `Option` and `Patch` of a declaration also occupy two bytes and `Props` keeps its
/// size. A grid declaration (`columns`) always has orientation `both`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(
    feature = "serde",
    serde(
        try_from = "wire::MapOnly<wire::focus_group::Wire>",
        into = "wire::focus_group::Wire"
    )
)]
pub struct FocusGroup {
    config: FocusGroupConfig,
    /// Low eight bits of `columns - 1` in a grid declaration; always zero otherwise,
    /// so derived equality compares declarations.
    columns_low: u8,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
// Automatic activation is bit 0 and non-wrapping bit 1. Below 16, bits 2–3 hold the
// axis. From 16 (bit 4, a grid of orientation both), bits 2–3 hold the high two bits
// of `columns - 1`. Unused discriminants let Option and Patch occupy no extra byte.
#[repr(u8)]
enum FocusGroupConfig {
    BothWrapManual,
    BothWrapAutomatic,
    BothStopManual,
    BothStopAutomatic,
    HorizontalWrapManual,
    HorizontalWrapAutomatic,
    HorizontalStopManual,
    HorizontalStopAutomatic,
    VerticalWrapManual,
    VerticalWrapAutomatic,
    VerticalStopManual,
    VerticalStopAutomatic,
    // Grid0 holds columns 1..=256, Grid1 257..=512, Grid2 513..=768, Grid3 769..=1024.
    Grid0WrapManual = 16,
    Grid0WrapAutomatic,
    Grid0StopManual,
    Grid0StopAutomatic,
    Grid1WrapManual,
    Grid1WrapAutomatic,
    Grid1StopManual,
    Grid1StopAutomatic,
    Grid2WrapManual,
    Grid2WrapAutomatic,
    Grid2StopManual,
    Grid2StopAutomatic,
    Grid3WrapManual,
    Grid3WrapAutomatic,
    Grid3StopManual,
    Grid3StopAutomatic,
}

const GRID_BIT: u8 = 16;

impl FocusGroup {
    /// Constructs a complete non-grid declaration with no allocation.
    #[must_use]
    pub const fn new(
        orientation: FocusGroupOrientation,
        wrap: bool,
        activation: FocusGroupActivation,
    ) -> Self {
        let config = match (orientation, wrap, activation) {
            (FocusGroupOrientation::Both, true, FocusGroupActivation::Manual) => {
                FocusGroupConfig::BothWrapManual
            }
            (FocusGroupOrientation::Both, true, FocusGroupActivation::Automatic) => {
                FocusGroupConfig::BothWrapAutomatic
            }
            (FocusGroupOrientation::Both, false, FocusGroupActivation::Manual) => {
                FocusGroupConfig::BothStopManual
            }
            (FocusGroupOrientation::Both, false, FocusGroupActivation::Automatic) => {
                FocusGroupConfig::BothStopAutomatic
            }
            (FocusGroupOrientation::Horizontal, true, FocusGroupActivation::Manual) => {
                FocusGroupConfig::HorizontalWrapManual
            }
            (FocusGroupOrientation::Horizontal, true, FocusGroupActivation::Automatic) => {
                FocusGroupConfig::HorizontalWrapAutomatic
            }
            (FocusGroupOrientation::Horizontal, false, FocusGroupActivation::Manual) => {
                FocusGroupConfig::HorizontalStopManual
            }
            (FocusGroupOrientation::Horizontal, false, FocusGroupActivation::Automatic) => {
                FocusGroupConfig::HorizontalStopAutomatic
            }
            (FocusGroupOrientation::Vertical, true, FocusGroupActivation::Manual) => {
                FocusGroupConfig::VerticalWrapManual
            }
            (FocusGroupOrientation::Vertical, true, FocusGroupActivation::Automatic) => {
                FocusGroupConfig::VerticalWrapAutomatic
            }
            (FocusGroupOrientation::Vertical, false, FocusGroupActivation::Manual) => {
                FocusGroupConfig::VerticalStopManual
            }
            (FocusGroupOrientation::Vertical, false, FocusGroupActivation::Automatic) => {
                FocusGroupConfig::VerticalStopAutomatic
            }
        };
        Self {
            config,
            columns_low: 0,
        }
    }

    /// Returns this declaration as a grid of `columns` cells per row, keeping `wrap`
    /// and `activation`. Fails unless the orientation is `both` and `columns` is in
    /// `1..=MAX_FOCUS_GROUP_COLUMNS`.
    ///
    /// # Errors
    ///
    /// [`FocusGroupError::ColumnsOrientation`] for a horizontal or vertical group, and
    /// [`FocusGroupError::ColumnsRange`] for zero or more than 1024 columns.
    pub fn with_columns(self, columns: u16) -> Result<Self, FocusGroupError> {
        if self.orientation() != FocusGroupOrientation::Both {
            return Err(FocusGroupError::ColumnsOrientation);
        }
        if columns == 0 || columns > MAX_FOCUS_GROUP_COLUMNS {
            return Err(FocusGroupError::ColumnsRange);
        }
        let [high, columns_low] = (columns - 1).to_be_bytes();
        let config = match (high, self.wrap(), self.activation()) {
            (0, true, FocusGroupActivation::Manual) => FocusGroupConfig::Grid0WrapManual,
            (0, true, FocusGroupActivation::Automatic) => FocusGroupConfig::Grid0WrapAutomatic,
            (0, false, FocusGroupActivation::Manual) => FocusGroupConfig::Grid0StopManual,
            (0, false, FocusGroupActivation::Automatic) => FocusGroupConfig::Grid0StopAutomatic,
            (1, true, FocusGroupActivation::Manual) => FocusGroupConfig::Grid1WrapManual,
            (1, true, FocusGroupActivation::Automatic) => FocusGroupConfig::Grid1WrapAutomatic,
            (1, false, FocusGroupActivation::Manual) => FocusGroupConfig::Grid1StopManual,
            (1, false, FocusGroupActivation::Automatic) => FocusGroupConfig::Grid1StopAutomatic,
            (2, true, FocusGroupActivation::Manual) => FocusGroupConfig::Grid2WrapManual,
            (2, true, FocusGroupActivation::Automatic) => FocusGroupConfig::Grid2WrapAutomatic,
            (2, false, FocusGroupActivation::Manual) => FocusGroupConfig::Grid2StopManual,
            (2, false, FocusGroupActivation::Automatic) => FocusGroupConfig::Grid2StopAutomatic,
            // The range check above bounds `columns - 1` by 1023, so `high` is 3 here.
            (_, true, FocusGroupActivation::Manual) => FocusGroupConfig::Grid3WrapManual,
            (_, true, FocusGroupActivation::Automatic) => FocusGroupConfig::Grid3WrapAutomatic,
            (_, false, FocusGroupActivation::Manual) => FocusGroupConfig::Grid3StopManual,
            (_, false, FocusGroupActivation::Automatic) => FocusGroupConfig::Grid3StopAutomatic,
        };
        debug_assert!(high <= 3, "columns - 1 fits in ten bits");
        Ok(Self {
            config,
            columns_low,
        })
    }

    /// Returns the declared arrow-key axes; every grid declaration is `both`.
    #[must_use]
    pub const fn orientation(self) -> FocusGroupOrientation {
        let code = self.config as u8;
        if code & GRID_BIT != 0 {
            return FocusGroupOrientation::Both;
        }
        match code / 4 {
            1 => FocusGroupOrientation::Horizontal,
            2 => FocusGroupOrientation::Vertical,
            _ => FocusGroupOrientation::Both,
        }
    }

    /// Returns whether navigation wraps at either end.
    #[must_use]
    pub const fn wrap(self) -> bool {
        self.config as u8 & 2 == 0
    }

    /// Returns the declaration's activation policy.
    #[must_use]
    pub const fn activation(self) -> FocusGroupActivation {
        if self.config as u8 & 1 == 0 {
            FocusGroupActivation::Manual
        } else {
            FocusGroupActivation::Automatic
        }
    }

    /// Returns the grid row length, in `1..=MAX_FOCUS_GROUP_COLUMNS`, or `None` for a
    /// group that is not a grid.
    #[must_use]
    pub fn columns(self) -> Option<std::num::NonZeroU16> {
        let code = self.config as u8;
        if code & GRID_BIT == 0 {
            return None;
        }
        let high = (code >> 2) & 3;
        std::num::NonZeroU16::new(u16::from_be_bytes([high, self.columns_low]) + 1)
    }
}

impl Default for FocusGroup {
    fn default() -> Self {
        Self::new(
            FocusGroupOrientation::Both,
            true,
            FocusGroupActivation::Manual,
        )
    }
}
