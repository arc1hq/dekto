use crate::editing::{self, EditState, MAX_EDIT_REVISION, Utf16Offset};
use crate::{MAX_TEXT_BYTES, NodeId, Overlay, ValueError};

/// Three-way property update; absence defaults to Keep.
#[derive(Debug, Clone, PartialEq, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "snake_case"))]
pub enum Patch<T> {
    /// Leave the current value unchanged.
    #[default]
    Keep,
    /// Restore its default.
    Reset,
    /// Replace with this complete value.
    Set(T),
}

/// Native ellipsis placement when a paragraph has a line limit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "snake_case"))]
pub enum EllipsizeMode {
    /// Preserve the beginning and append an ellipsis.
    #[default]
    Tail,
    /// Preserve both ends of a single nonselectable line.
    Middle,
    /// Preserve the end of a single nonselectable line.
    Head,
    /// Cut overflowing text without an ellipsis.
    Clip,
}

/// Axes along which a `View` scrolls its content. The scroll offset itself is native
/// state owned by the renderer, never a prop.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "snake_case"))]
pub enum Scroll {
    /// Not a scroll container.
    #[default]
    None,
    /// Scrolls along the vertical axis only.
    Vertical,
    /// Scrolls along the horizontal axis only.
    Horizontal,
    /// Scrolls along both axes.
    Both,
}

impl Scroll {
    /// Whether content can move horizontally.
    #[must_use]
    pub const fn horizontal(self) -> bool {
        matches!(self, Self::Horizontal | Self::Both)
    }

    /// Whether content can move vertically.
    #[must_use]
    pub const fn vertical(self) -> bool {
        matches!(self, Self::Vertical | Self::Both)
    }
}

/// Axes accepted by a declared native focus group.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "snake_case"))]
pub enum FocusGroupOrientation {
    /// Accept horizontal arrow keys.
    Horizontal,
    /// Accept vertical arrow keys.
    Vertical,
    /// Accept arrows on either axis.
    #[default]
    Both,
}

/// Whether moving focus within a group also requests a press.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "snake_case"))]
pub enum FocusGroupActivation {
    /// Selection requires an explicit activation.
    #[default]
    Manual,
    /// Moving focus requests activation of the destination.
    Automatic,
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
    serde(try_from = "MapOnly<focus_group::Wire>", into = "focus_group::Wire")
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

#[cfg(feature = "serde")]
mod focus_group {
    use super::{FocusGroup, FocusGroupActivation, FocusGroupError, FocusGroupOrientation};

    #[derive(serde::Serialize, serde::Deserialize)]
    #[serde(deny_unknown_fields)]
    pub(super) struct Wire {
        #[serde(default)]
        orientation: FocusGroupOrientation,
        #[serde(default = "wrap_default")]
        wrap: bool,
        #[serde(default)]
        activation: FocusGroupActivation,
        // `present` makes an explicit null a decode error rather than absence.
        #[serde(
            default,
            skip_serializing_if = "Option::is_none",
            deserialize_with = "super::present"
        )]
        columns: Option<u16>,
    }

    const fn wrap_default() -> bool {
        true
    }

    impl TryFrom<super::MapOnly<Wire>> for FocusGroup {
        type Error = FocusGroupError;

        fn try_from(super::MapOnly(wire): super::MapOnly<Wire>) -> Result<Self, Self::Error> {
            let group = Self::new(wire.orientation, wire.wrap, wire.activation);
            match wire.columns {
                Some(columns) => group.with_columns(columns),
                None => Ok(group),
            }
        }
    }

    impl From<FocusGroup> for Wire {
        fn from(group: FocusGroup) -> Self {
            Self {
                orientation: group.orientation(),
                wrap: group.wrap(),
                activation: group.activation(),
                columns: group.columns().map(std::num::NonZeroU16::get),
            }
        }
    }
}

#[cfg(feature = "serde")]
fn decode_focus_group<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<FocusGroup>, D::Error> {
    serde::Deserialize::deserialize(deserializer).map(Some)
}

/// Initial view or paragraph properties. Raw text has no properties.
///
/// The effective style is `style`, then `inactive_style` (v53) while the window is
/// not key, then `focus_style` while focus-visible, then `hover_style` while hovered,
/// then `pressed_style` while pressed. Each field overrides the one before; the
/// renderer evaluates these states without JS.
///
/// `scroll` is valid on `View` only. A `Text` carrying anything but `Scroll::None` is
/// rejected: by decoders, whose Text shape has no `scroll` field, and by `Tree::apply`
/// with a `kind` error for batches built in Rust.
#[derive(Debug, Clone, PartialEq, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(deny_unknown_fields))]
// Press, context-menu, focus and visibility flags are independent wire fields.
#[allow(clippy::struct_excessive_bools)]
pub struct Props {
    /// Declarative style overrides; the default shares one immutable allocation.
    #[cfg_attr(feature = "serde", serde(default))]
    pub style: crate::StyleStorage,
    /// Fields applied over `style` while the pointer is over this node or a descendant.
    /// Omitted from serialized output when empty.
    #[cfg_attr(
        feature = "serde",
        serde(default, skip_serializing_if = "Overlay::is_empty")
    )]
    pub hover_style: Overlay,
    /// Fields applied over `style` while the node is focus-visible.
    /// Omitted from serialized output when empty.
    #[cfg_attr(
        feature = "serde",
        serde(default, skip_serializing_if = "Overlay::is_empty")
    )]
    pub focus_style: Overlay,
    /// Fields applied over `style` and `hover_style` while a primary press that began on
    /// this node, or on a pressable descendant, is held. Omitted when empty.
    #[cfg_attr(
        feature = "serde",
        serde(default, skip_serializing_if = "Overlay::is_empty")
    )]
    pub pressed_style: Overlay,
    /// Whether native press events should be delivered.
    #[cfg_attr(feature = "serde", serde(default))]
    pub press: bool,
    /// Whether native `context_menu` events should be delivered. Valid on View and Text
    /// (inline spans included) only; omitted from serialized output when false.
    #[cfg_attr(
        feature = "serde",
        serde(default, skip_serializing_if = "std::ops::Not::not")
    )]
    pub context_menu: bool,
    /// Text-only selection declaration; inline spans store it without effect.
    /// Omitted when false; native selection behavior is implemented separately.
    // Props is the View wire shape; Text uses the explicit text_props adapter.
    #[cfg_attr(feature = "serde", serde(skip))]
    pub selectable: bool,
    /// Whether this node participates in native focus navigation.
    #[cfg_attr(feature = "serde", serde(default))]
    pub focusable: bool,
    /// Hide this node and its subtree from layout, paint and input.
    #[cfg_attr(feature = "serde", serde(default))]
    pub hidden: bool,
    /// Scroll axes of a `View`; always `Scroll::None` on `Text`.
    #[cfg_attr(feature = "serde", serde(default))]
    pub scroll: Scroll,
    /// Fixed-extent native list configuration, valid only on View.
    /// Stored out of line so nodes without a list pay only one pointer of storage.
    #[cfg_attr(
        feature = "serde",
        serde(
            default,
            skip_serializing_if = "Option::is_none",
            deserialize_with = "decode_list"
        )
    )]
    pub list: Option<Box<ListConfig>>,
    /// Declared accessibility semantics on every kind with props; no layout or paint
    /// effect. Stored out of line, and `None` is the canonical form of an empty
    /// declaration. Inline Text spans store it without effect.
    #[cfg_attr(
        feature = "serde",
        serde(
            default,
            skip_serializing_if = "Option::is_none",
            deserialize_with = "crate::accessibility::decode_declaration"
        )
    )]
    pub accessibility: Option<Box<crate::Accessibility>>,
    /// Shared, copy-on-write rare View declarations, flattened on the wire.
    #[cfg_attr(feature = "serde", serde(flatten))]
    pub view: ViewDeclarationsStorage,
    /// Native focus-group declaration, valid only on View; absence is not a group.
    #[cfg_attr(
        feature = "serde",
        serde(
            default,
            skip_serializing_if = "Option::is_none",
            deserialize_with = "decode_focus_group"
        )
    )]
    pub focus_group: Option<FocusGroup>,
}

// Every mount moves these records by value. Style lives behind one pointer so
// common ops and arena nodes stay compact; hot style reads need only a dereference.
// The out-of-line layer declaration adds exactly one pointer to Props and to
// PropsPatch (protocol v20), so each cap grew by 8 bytes and no more.
const _: () = assert!(size_of::<Props>() <= 64);
const _: () = assert!(size_of::<PropsPatch>() <= 120);
// Style storage shares defaults and clones; mutation preserves owned value semantics.
// Patch remains the largest op, including its id and enum discriminant; it grows by
// the one layer pointer in PropsPatch.
const _: () = assert!(size_of::<Op>() <= 128);
const _: () = assert!(size_of::<EventKind>() <= 80);

/// Exact file-drop interest. Only `files: true` is accepted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub struct Drop {
    /// File drops are enabled; false is invalid on the wire.
    pub files: bool,
}

#[cfg(feature = "serde")]
impl<'de> serde::Deserialize<'de> for Drop {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(serde::Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Wire {
            #[serde(deserialize_with = "decode_true")]
            files: bool,
        }
        let MapOnly(wire) = MapOnly::<Wire>::deserialize(deserializer)?;
        Ok(Self { files: wire.files })
    }
}

/// Rare View and Text declarations, including line limits and selected-row overlays.
/// Empty overlays have their usual canonical form.
#[derive(Debug, Clone, PartialEq, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct ViewDeclarations {
    /// View-only native drag-region declaration; absence disables it.
    #[cfg_attr(
        feature = "serde",
        serde(
            default,
            skip_serializing_if = "std::ops::Not::not",
            deserialize_with = "decode_true"
        )
    )]
    pub window_drag: bool,
    /// Text-only line cap, 1 through 65535; absence leaves wrapping unlimited.
    #[cfg_attr(feature = "serde", serde(skip))]
    pub number_of_lines: Option<std::num::NonZeroU16>,
    /// Text-only truncation placement; inert without a line cap.
    #[cfg_attr(feature = "serde", serde(skip))]
    pub ellipsize_mode: EllipsizeMode,

    /// Overlay layer declaration, valid only on a View that is a direct child of a
    /// root. Stored out of line like `list`, so nodes without one pay one pointer.
    #[cfg_attr(
        feature = "serde",
        serde(
            default,
            skip_serializing_if = "Option::is_none",
            deserialize_with = "decode_layer"
        )
    )]
    pub layer: Option<Box<Layer>>,
    /// Declared file-drop interest; absence disables it.
    #[cfg_attr(
        feature = "serde",
        serde(
            default,
            skip_serializing_if = "Option::is_none",
            deserialize_with = "decode_drop"
        )
    )]
    pub drop: Option<Drop>,
    /// Overlay on the resolved drop target, after all other overlays.
    #[cfg_attr(
        feature = "serde",
        serde(default, skip_serializing_if = "Overlay::is_empty")
    )]
    pub drop_style: Overlay,
    /// Overlay within an emphasized selected list row (View and Text).
    #[cfg_attr(
        feature = "serde",
        serde(default, skip_serializing_if = "Overlay::is_empty")
    )]
    pub selected_style: Overlay,
    /// Overlay applied over `style`, under every interaction overlay, while the node's
    /// window is not key (v53). Valid on View, Text, `TextInput` and Image; stored here
    /// so that Props keeps its size.
    #[cfg_attr(
        feature = "serde",
        serde(default, skip_serializing_if = "Overlay::is_empty")
    )]
    pub inactive_style: Overlay,
    /// View-only split container declaration; absence is not a split.
    #[cfg_attr(
        feature = "serde",
        serde(
            default,
            skip_serializing_if = "Option::is_none",
            deserialize_with = "present"
        )
    )]
    pub split: Option<crate::Split>,
    /// View-only pane declaration, inert unless the parent declares `split`.
    #[cfg_attr(
        feature = "serde",
        serde(
            default,
            skip_serializing_if = "Option::is_none",
            deserialize_with = "present"
        )
    )]
    pub split_pane: Option<crate::SplitPane>,
    /// Mounted View row hierarchy, inert until outline native integration.
    #[cfg_attr(
        feature = "serde",
        serde(
            default,
            skip_serializing_if = "Option::is_none",
            deserialize_with = "present"
        )
    )]
    pub outline_row: Option<crate::OutlineRow>,
    /// View-only table container declaration; the shape rule applies at batch end.
    #[cfg_attr(
        feature = "serde",
        serde(
            default,
            skip_serializing_if = "Option::is_none",
            deserialize_with = "present"
        )
    )]
    pub table: Option<crate::Table>,
    /// View-only body cell declaration, inert unless the View is a body row's child.
    #[cfg_attr(
        feature = "serde",
        serde(
            default,
            skip_serializing_if = "Option::is_none",
            deserialize_with = "present"
        )
    )]
    pub table_cell: Option<crate::TableCell>,
    /// View-only native chevron mark (v50); absence draws none.
    #[cfg_attr(
        feature = "serde",
        serde(
            default,
            skip_serializing_if = "Option::is_none",
            deserialize_with = "present"
        )
    )]
    pub chevron: Option<crate::Chevron>,
    /// View-only focus-group entry (v52): the position, among this View's direct
    /// children, of the cell where Tab and Shift+Tab enter the group this View
    /// declares. Inert without `focus_group`; absence keeps the selection rule.
    #[cfg_attr(
        feature = "serde",
        serde(
            default,
            skip_serializing_if = "Option::is_none",
            deserialize_with = "present"
        )
    )]
    pub focus_entry: Option<u32>,
}

#[cfg(feature = "serde")]
fn decode_true<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<bool, D::Error> {
    if <bool as serde::Deserialize>::deserialize(deserializer)? {
        Ok(true)
    } else {
        Err(serde::de::Error::custom("must be true"))
    }
}

#[cfg(feature = "serde")]
fn decode_true_patch<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Patch<bool>, D::Error> {
    let patch = <Patch<bool> as serde::Deserialize>::deserialize(deserializer)?;
    if patch == Patch::Set(false) {
        return Err(serde::de::Error::custom("must be true"));
    }
    Ok(patch)
}

#[cfg(feature = "serde")]
fn decode_drop<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<Drop>, D::Error> {
    serde::Deserialize::deserialize(deserializer).map(Some)
}

/// Rare replacement patches, including the View/Text selected-row overlay.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ViewPatch {
    /// Keep, reset or enable the View-only drag-region declaration.
    pub window_drag: Patch<bool>,
    /// Keep, remove or replace the Text-only line cap.
    pub number_of_lines: Patch<std::num::NonZeroU16>,
    /// Keep, reset to tail or replace Text-only truncation placement.
    pub ellipsize_mode: Patch<EllipsizeMode>,

    /// Keep, reset or replace the layer.
    pub layer: Option<Box<Patch<Layer>>>,
    /// Keep, reset or replace file-drop interest.
    pub drop: Patch<Drop>,
    /// Keep, reset or replace the target overlay.
    pub drop_style: Patch<Overlay>,
    /// Keep, reset or replace the selected-row overlay.
    pub selected_style: Patch<Overlay>,
    /// Keep, reset or replace the inactive-window overlay (v53). Valid on View, Text,
    /// `TextInput` and Image.
    pub inactive_style: Patch<Overlay>,
    /// Keep, remove or replace the View-only split declaration.
    pub split: Patch<crate::Split>,
    /// Keep, remove or replace the View-only pane declaration.
    pub split_pane: Patch<crate::SplitPane>,
    /// Keep, remove or replace the mounted row declaration.
    pub outline_row: Patch<crate::OutlineRow>,
    /// Keep, remove or replace the View-only table declaration.
    pub table: Patch<crate::Table>,
    /// Keep, remove or replace the View-only body cell declaration.
    pub table_cell: Patch<crate::TableCell>,
    /// Keep, remove or replace the View-only chevron declaration.
    pub chevron: Patch<crate::Chevron>,
    /// Keep, remove or replace the View-only native focus-group declaration.
    pub focus_group: Patch<FocusGroup>,
    /// Keep, remove or replace the View-only focus-group entry position (v52).
    pub focus_entry: Patch<u32>,
}

/// Shared rare data with allocation-free defaults and copy-on-write mutation.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(
    feature = "serde",
    serde(from = "ViewDeclarations", into = "ViewDeclarations")
)]
pub struct ViewDeclarationsStorage(std::sync::Arc<ViewDeclarations>);

impl From<Layer> for ViewDeclarationsStorage {
    fn from(layer: Layer) -> Self {
        ViewDeclarations {
            layer: Some(Box::new(layer)),
            ..ViewDeclarations::default()
        }
        .into()
    }
}

impl From<Patch<Layer>> for ViewPatchStorage {
    fn from(layer: Patch<Layer>) -> Self {
        ViewPatch {
            layer: (layer != Patch::Keep).then(|| Box::new(layer)),
            ..ViewPatch::default()
        }
        .into()
    }
}

impl Default for ViewDeclarationsStorage {
    fn default() -> Self {
        static DEFAULT: std::sync::LazyLock<std::sync::Arc<ViewDeclarations>> =
            std::sync::LazyLock::new(|| std::sync::Arc::new(ViewDeclarations::default()));
        Self(std::sync::Arc::clone(&DEFAULT))
    }
}

impl From<ViewDeclarations> for ViewDeclarationsStorage {
    fn from(value: ViewDeclarations) -> Self {
        if value == ViewDeclarations::default() {
            Self::default()
        } else {
            Self(std::sync::Arc::new(value))
        }
    }
}

impl From<ViewDeclarationsStorage> for ViewDeclarations {
    fn from(value: ViewDeclarationsStorage) -> Self {
        std::sync::Arc::unwrap_or_clone(value.0)
    }
}

impl std::ops::Deref for ViewDeclarationsStorage {
    type Target = ViewDeclarations;
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl std::ops::DerefMut for ViewDeclarationsStorage {
    fn deref_mut(&mut self) -> &mut Self::Target {
        std::sync::Arc::make_mut(&mut self.0)
    }
}

impl Props {
    /// Whether this View declares a native drag region; no JS callback is required.
    #[must_use]
    pub fn window_drag(&self) -> bool {
        self.view.window_drag
    }
}

impl std::ops::Deref for Props {
    type Target = ViewDeclarations;
    fn deref(&self) -> &Self::Target {
        &self.view
    }
}

impl std::ops::DerefMut for Props {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.view
    }
}

/// Shared rare data with allocation-free defaults and copy-on-write mutation.
#[derive(Debug, Clone, PartialEq)]
pub struct ViewPatchStorage(std::sync::Arc<ViewPatch>);

impl Default for ViewPatchStorage {
    fn default() -> Self {
        static DEFAULT: std::sync::LazyLock<std::sync::Arc<ViewPatch>> =
            std::sync::LazyLock::new(|| std::sync::Arc::new(ViewPatch::default()));
        Self(std::sync::Arc::clone(&DEFAULT))
    }
}

impl From<ViewPatch> for ViewPatchStorage {
    fn from(value: ViewPatch) -> Self {
        if value == ViewPatch::default() {
            Self::default()
        } else {
            Self(std::sync::Arc::new(value))
        }
    }
}

impl From<ViewPatchStorage> for ViewPatch {
    fn from(value: ViewPatchStorage) -> Self {
        std::sync::Arc::unwrap_or_clone(value.0)
    }
}

impl std::ops::Deref for ViewPatchStorage {
    type Target = ViewPatch;
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl std::ops::DerefMut for ViewPatchStorage {
    fn deref_mut(&mut self) -> &mut Self::Target {
        std::sync::Arc::make_mut(&mut self.0)
    }
}

impl std::ops::Deref for PropsPatch {
    type Target = ViewPatch;
    fn deref(&self) -> &Self::Target {
        &self.view
    }
}

impl std::ops::DerefMut for PropsPatch {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.view
    }
}

/// Editable combobox links. IDs need only be in range; dangling and self links are legal.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub struct Combobox {
    /// Optional popup list node, resolved by native behavior in a later stage.
    #[cfg_attr(feature = "serde", serde(skip_serializing_if = "Option::is_none"))]
    pub list: Option<NodeId>,
    /// Optional disclosure button node, resolved by native behavior in a later stage.
    #[cfg_attr(feature = "serde", serde(skip_serializing_if = "Option::is_none"))]
    pub button: Option<NodeId>,
}

#[cfg(feature = "serde")]
impl<'de> serde::Deserialize<'de> for Combobox {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(serde::Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Wire {
            #[serde(default, deserialize_with = "present")]
            list: Option<NodeId>,
            #[serde(default, deserialize_with = "present")]
            button: Option<NodeId>,
        }
        let MapOnly(wire) = MapOnly::<Wire>::deserialize(deserializer)?;
        Ok(Self {
            list: wire.list,
            button: wire.button,
        })
    }
}

/// Changes to the properties only a `TextInput` has. `PropsPatch` stores this out of
/// line so that the much more common ops of other kinds stay compact.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct TextInputPatch {
    /// Initial text; later patches are validated but ignored.
    pub default_value: Patch<String>,
    /// Placeholder charged to the retained text budget.
    pub placeholder: Patch<String>,
    /// Whether native edits are allowed; defaults to true.
    pub editable: Patch<bool>,
    /// Optional inclusive UTF-16 limit, at most `MAX_TEXT_BYTES`, on later insertions;
    /// live text already over a lowered limit is kept.
    pub max_length_utf16: Patch<usize>,
    /// Controlled value; the mode is fixed at creation, so application rejects
    /// anything but `Keep`. Later values travel as `Op::SetInputState`.
    pub value: Patch<String>,
    /// Whether JS subscribes to text snapshots.
    pub change_text: Patch<bool>,
    /// Whether JS subscribes to submit events.
    pub submit: Patch<bool>,
    /// Replace configuration without changing the creation-fixed multiline mode.
    pub multiline: Patch<crate::Multiline>,
    /// Replace or remove the single-line combobox links.
    pub combobox: Patch<Box<Combobox>>,
}

impl TextInputPatch {
    /// Whether every field is `Keep`, so applying it changes nothing.
    #[must_use]
    pub fn is_keep(&self) -> bool {
        *self == Self::default()
    }
}

/// Patch style as a whole; callers merge individual style fields in JS.
///
/// On the wire the input-only fields sit flat beside the common ones; only the Rust
/// representation groups them.
#[derive(Debug, Clone, PartialEq, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(
    feature = "serde",
    serde(from = "MapOnly<props_patch::Wire>", into = "props_patch::Wire")
)]
pub struct PropsPatch {
    /// Shared numeric declarations, stored out of line.
    pub slider: Option<Box<crate::SliderPatch>>,
    /// Keep, restore true or replace the activity-indicator animation declaration.
    pub animating: Patch<bool>,
    /// Image-only changes, stored out of line to keep common ops compact.
    pub image: Option<Box<ImagePatch>>,
    /// Input-only changes. `None` and a patch whose fields are all `Keep` both mean
    /// that no input field changes. Any other value on a node that is not a
    /// `TextInput` is rejected by `Tree::apply` with a `kind` error.
    pub input: Option<Box<TextInputPatch>>,
    /// Keep, reset or replace the complete style, stored out of line.
    pub style: Patch<crate::StyleStorage>,
    /// Keep, reset or replace the complete hover overlay.
    pub hover_style: Patch<Overlay>,
    /// Keep, reset or replace the complete focus overlay.
    pub focus_style: Patch<Overlay>,
    /// Keep, reset or replace the complete pressed overlay.
    pub pressed_style: Patch<Overlay>,
    /// Keep, reset or replace press interest.
    pub press: Patch<bool>,
    /// Keep, reset or replace context-menu interest. Anything but `Keep` on a target
    /// other than View or Text is rejected by `Tree::apply` with a `kind` error.
    pub context_menu: Patch<bool>,
    /// Text-only selection interest; non-Keep on any other kind is a kind error.
    pub selectable: Patch<bool>,
    /// Keep, reset or replace focus eligibility.
    pub focusable: Patch<bool>,
    /// Hide this node and its subtree from layout, paint and input.
    pub hidden: Patch<bool>,
    /// Keep, reset or replace scroll axes. Anything but `Keep` on a `Text` target is
    /// rejected by `Tree::apply` with a `kind` error.
    pub scroll: Patch<Scroll>,
    /// Keep, reset or replace the View-only list configuration.
    /// The complete patch is boxed so absence and explicit keep allocate nothing.
    pub list: Option<Box<Patch<ListConfig>>>,
    /// Keep, reset or replace the whole accessibility declaration on any kind with
    /// props, stored out of line. `None` and `Some(Patch::Keep)` both keep it; setting
    /// an empty declaration equals resetting it.
    pub accessibility: Option<Box<Patch<crate::Accessibility>>>,
    /// Rare View patches, stored together to preserve the patch size budget. Since
    /// protocol v47 this includes `focus_group`, which grew to two bytes.
    pub view: ViewPatchStorage,
}

/// Leaf input declaration. Live text belongs to the node's `EditState`; `value` selects
/// controlled mode once, at creation.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(
    feature = "serde",
    serde(from = "MapOnly<input_props::Wire>", into = "input_props::Wire")
)]
pub struct TextInputProps {
    /// Common style, visibility and focus properties; scroll and list are invalid.
    pub props: Props,
    /// Initial text; later patches are validated but ignored.
    pub default_value: String,
    /// Placeholder charged to the retained text budget.
    pub placeholder: String,
    /// Whether native edits are allowed; defaults to true.
    pub editable: bool,
    /// Optional inclusive UTF-16 limit, at most `MAX_TEXT_BYTES`, on later insertions;
    /// live text already over a lowered limit is kept.
    pub max_length_utf16: Option<usize>,
    /// Initial text of a controlled input; `None` creates an uncontrolled input. Like
    /// `default_value` it initializes the live buffer once and is never the live text.
    pub value: Option<String>,
    /// Whether JS subscribes to text snapshots.
    pub change_text: bool,
    /// Whether JS subscribes to submit events.
    pub submit: bool,
    /// Presence selects creation-fixed multiline mode.
    pub multiline: Option<crate::Multiline>,
    /// Single-line combobox declaration; links are range-checked, not resolved.
    pub combobox: Option<Box<Combobox>>,
}

impl Default for TextInputProps {
    fn default() -> Self {
        Self {
            props: Props {
                focusable: true,
                ..Props::default()
            },
            default_value: String::new(),
            placeholder: String::new(),
            editable: true,
            max_length_utf16: None,
            value: None,
            change_text: false,
            submit: false,
            multiline: None,
            combobox: None,
        }
    }
}

/// A created node'value content; roots can only be registered by native code.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "snake_case"))]
pub enum Kind {
    /// Native uncontrolled numeric leaf.
    Slider(Box<crate::SliderProps>),
    /// Arrows-only numeric leaf; native state is introduced separately.
    Stepper(Box<crate::StepperProps>),
    /// Styled leaf with a native animation declaration and no intrinsic size.
    ActivityIndicator(Box<ActivityIndicatorProps>),
    /// Replaced leaf; this stage paints only its styled box.
    Image(Box<ImageProps>),
    /// Container of views and paragraphs.
    View(Props),
    /// Focusable single-line input with no children.
    TextInput(Box<TextInputProps>),
    /// Paragraph containing raw text and nested paragraphs/spans. Its wire shape has no
    /// `scroll` field, so decoding one is an unknown-field error.
    #[cfg_attr(
        feature = "serde",
        serde(
            serialize_with = "text_props::serialize",
            deserialize_with = "text_props::deserialize"
        )
    )]
    Text(Props),
    /// React text instance, containing no children.
    Raw(String),
}

#[cfg(feature = "serde")]
impl<'de> serde::Deserialize<'de> for Kind {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(serde::Deserialize)]
        #[serde(rename_all = "snake_case")]
        enum Wire {
            Slider(Box<crate::SliderProps>),
            Stepper(Box<crate::StepperProps>),
            ActivityIndicator(Box<ActivityIndicatorProps>),
            Image(Box<ImageProps>),
            View(Props),
            TextInput(Box<TextInputProps>),
            Text(#[serde(deserialize_with = "text_props::deserialize")] Props),
            Raw(String),
        }

        let kind = match Wire::deserialize(deserializer)? {
            Wire::Slider(props) => Self::Slider(props),
            Wire::Stepper(props) => Self::Stepper(props),
            Wire::ActivityIndicator(props) => Self::ActivityIndicator(props),
            Wire::Image(props) => Self::Image(props),
            Wire::View(props) => Self::View(props),
            Wire::TextInput(props) => Self::TextInput(props),
            Wire::Text(props) => Self::Text(props),
            Wire::Raw(text) => Self::Raw(text),
        };
        let props = match &kind {
            Self::View(props) | Self::Text(props) => props,
            Self::Image(props) => &props.props,
            Self::Slider(props) => &props.props,
            Self::Stepper(props) => &props.props,
            Self::ActivityIndicator(props) => &props.props,
            Self::TextInput(_) | Self::Raw(_) => return Ok(kind),
        };
        if props
            .accessibility
            .as_ref()
            .and_then(|declaration| declaration.role)
            == Some(crate::AccessibilityRole::SearchBox)
        {
            return Err(serde::de::Error::custom(
                "searchbox role requires TextInput",
            ));
        }
        Ok(kind)
    }
}

/// Sequential operation; structural moves require removal first.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(
    feature = "serde",
    serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)
)]
pub enum Op {
    /// Replace the menu declaration for a registered native root; null restores defaults.
    MenuBar {
        /// Native root identity.
        root: NodeId,
        /// Whole declaration, boxed to preserve the operation record size.
        #[cfg_attr(feature = "serde", serde(deserialize_with = "decode_menu"))]
        menu: Option<Box<crate::MenuBar>>,
    },
    /// Replace a native root's title and edited indicator.
    Window {
        /// Native root identity.
        root: NodeId,
        /// UTF-8 title without controls, or null to restore the launch title.
        #[cfg_attr(feature = "serde", serde(deserialize_with = "decode_window_title"))]
        title: Option<String>,
        /// Unsaved-work indicator; must be false when title is null.
        edited: bool,
    },
    /// Request one main-axis list movement, validated against the final tree.
    ScrollList(crate::ListScroll),
    /// Declare logical rows and the mounted child binding of a windowed list.
    ListRows(Box<crate::ListRowsRequest>),
    /// Conditional replacement in the batch’s final logical row space.
    SetListSelection(Box<crate::ListSelectionRequest>),
    /// Command one pane's live size, collapsed state or both.
    SetSplitPane(crate::SplitPaneRequest),
    /// Allocate a detached node with initial content.
    Create {
        /// Fresh increasing JS ID.
        id: NodeId,
        /// Node content.
        kind: Kind,
    },
    /// Patch a view or paragraph'value properties.
    Patch {
        /// Existing non-root target.
        id: NodeId,
        /// Property changes.
        props: PropsPatch,
    },
    /// Replace raw text content.
    Text {
        /// Raw target.
        id: NodeId,
        /// Replacement text.
        text: String,
    },
    /// Attach a detached child at the end.
    Append {
        /// Existing root or node.
        parent: NodeId,
        /// Detached node.
        child: NodeId,
    },
    /// Attach a detached child before a direct child.
    Insert {
        /// Existing root or node.
        parent: NodeId,
        /// Detached node.
        child: NodeId,
        /// Direct child used as insertion anchor.
        before: NodeId,
    },
    /// Detach a direct child without destroying it.
    Remove {
        /// Current parent.
        parent: NodeId,
        /// Direct child.
        child: NodeId,
    },
    /// Destroy a detached subtree iteratively, retiring every ID.
    Destroy {
        /// Detached non-root subtree root.
        id: NodeId,
    },
    /// Conditionally replace a controlled input's live text and selection.
    SetInputState(InputStateRequest),
    /// Conditionally replace a controlled slider value.
    SetSliderValue(Box<SliderValueRequest>),
    /// Conditionally replace a controlled stepper value.
    SetStepperValue(Box<StepperValueRequest>),
}

/// A validated `set_input_state` request: replace the live text, the selection or both
/// of controlled input `id`, but only if its edit revision still equals
/// `expected_revision`. Construction guarantees that at least one of text and
/// selection is present and that the revision is at most `MAX_EDIT_REVISION`; the
/// text and selection rules that depend on the target are checked by `Tree::apply`.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(
    feature = "serde",
    serde(try_from = "MapOnly<InputStateWire>", into = "InputStateWire")
)]
pub struct InputStateRequest {
    id: NodeId,
    expected_revision: u64,
    text: Option<String>,
    selection: Option<TextSelection>,
}

impl InputStateRequest {
    /// Validates the target-independent shape of a request.
    ///
    /// # Errors
    /// Returns `EditRevision` for a revision above `MAX_EDIT_REVISION`,
    /// `SelectionOffset` for a selection offset above `MAX_ID` (no JavaScript number
    /// can name it exactly) and `EmptyInputState` when both text and selection are
    /// absent.
    pub fn new(
        id: NodeId,
        expected_revision: u64,
        text: Option<String>,
        selection: Option<TextSelection>,
    ) -> Result<Self, ValueError> {
        if expected_revision > MAX_EDIT_REVISION {
            return Err(ValueError::EditRevision {
                value: expected_revision,
                maximum: MAX_EDIT_REVISION,
            });
        }
        if let Some(offset) = selection
            .into_iter()
            .flat_map(|selection| [selection.anchor, selection.head])
            .find(|offset| u64::try_from(offset.0).is_ok_and(|offset| offset > crate::MAX_ID))
        {
            return Err(ValueError::SelectionOffset { offset: offset.0 });
        }
        if text.is_none() && selection.is_none() {
            return Err(ValueError::EmptyInputState);
        }
        Ok(Self {
            id,
            expected_revision,
            text,
            selection,
        })
    }

    /// The controlled input to update.
    #[must_use]
    pub const fn id(&self) -> NodeId {
        self.id
    }

    /// The edit revision the request was computed against, at most `MAX_EDIT_REVISION`.
    #[must_use]
    pub const fn expected_revision(&self) -> u64 {
        self.expected_revision
    }

    /// Replacement text, if any.
    #[must_use]
    pub fn text(&self) -> Option<&str> {
        self.text.as_deref()
    }

    /// Replacement selection in UTF-16 code units of the resulting text, if any.
    #[must_use]
    pub const fn selection(&self) -> Option<TextSelection> {
        self.selection
    }

    /// Moves the text out without copying it, for application.
    #[must_use]
    pub fn into_text(self) -> Option<String> {
        self.text
    }
}

#[cfg(feature = "serde")]
#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct InputStateWire {
    id: NodeId,
    expected_revision: u64,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "present"
    )]
    text: Option<String>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "present"
    )]
    selection: Option<MapOnly<TextSelectionWire>>,
}

#[cfg(feature = "serde")]
impl From<InputStateRequest> for InputStateWire {
    fn from(request: InputStateRequest) -> Self {
        Self {
            id: request.id,
            expected_revision: request.expected_revision,
            text: request.text,
            selection: request.selection.map(|selection| {
                MapOnly(TextSelectionWire {
                    anchor: selection.anchor.0,
                    head: selection.head.0,
                })
            }),
        }
    }
}

#[cfg(feature = "serde")]
impl TryFrom<MapOnly<InputStateWire>> for InputStateRequest {
    type Error = ValueError;

    fn try_from(MapOnly(wire): MapOnly<InputStateWire>) -> Result<Self, Self::Error> {
        Self::new(
            wire.id,
            wire.expected_revision,
            wire.text,
            wire.selection.map(|MapOnly(selection)| TextSelection {
                anchor: Utf16Offset(selection.anchor),
                head: Utf16Offset(selection.head),
            }),
        )
    }
}

/// Decodes an optional field that, when present, must not be `null`.
#[cfg(feature = "serde")]
pub(crate) fn present<'de, D: serde::Deserializer<'de>, T: serde::Deserialize<'de>>(
    deserializer: D,
) -> Result<Option<T>, D::Error> {
    T::deserialize(deserializer).map(Some)
}

/// All host mutations of one React commit, applied atomically. A commit that mutates
/// nothing sends no batch; an empty batch is legal and still advances the revision.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(from = "MapOnly<BatchWire>"))]
pub struct Batch {
    /// Must equal `PROTOCOL_VERSION`.
    pub version: u32,
    /// Operations evaluated in order.
    pub ops: Vec<Op>,
}

/// Wire shape of `Text` props: `Props` without `scroll`.
#[cfg(feature = "serde")]
mod text_props {
    use super::{Props, Scroll};
    use crate::Overlay;

    #[derive(serde::Deserialize)]
    #[serde(deny_unknown_fields)]
    // Press, context-menu, focus and visibility flags are independent wire fields.
    #[allow(clippy::struct_excessive_bools)]
    struct TextProps {
        #[serde(default)]
        style: crate::StyleStorage,
        #[serde(default)]
        hover_style: Overlay,
        #[serde(default)]
        focus_style: Overlay,
        #[serde(default)]
        pressed_style: Overlay,
        #[serde(default)]
        selected_style: Overlay,
        #[serde(default)]
        inactive_style: Overlay,
        #[serde(default)]
        press: bool,
        #[serde(default)]
        context_menu: bool,
        #[serde(default)]
        selectable: bool,
        #[serde(default, deserialize_with = "super::present")]
        number_of_lines: Option<std::num::NonZeroU16>,
        #[serde(default)]
        ellipsize_mode: super::EllipsizeMode,
        #[serde(default)]
        focusable: bool,
        #[serde(default)]
        hidden: bool,
        #[serde(default, deserialize_with = "crate::accessibility::decode_declaration")]
        accessibility: Option<Box<crate::Accessibility>>,
    }

    #[derive(serde::Serialize)]
    // Press, context-menu, focus and visibility flags are independent wire fields.
    #[allow(clippy::struct_excessive_bools)]
    struct TextPropsRef<'a> {
        style: &'a crate::Style,
        #[serde(skip_serializing_if = "empty")]
        hover_style: &'a Overlay,
        #[serde(skip_serializing_if = "empty")]
        focus_style: &'a Overlay,
        #[serde(skip_serializing_if = "empty")]
        pressed_style: &'a Overlay,
        #[serde(skip_serializing_if = "empty")]
        selected_style: &'a Overlay,
        #[serde(skip_serializing_if = "empty")]
        inactive_style: &'a Overlay,
        press: bool,
        #[serde(skip_serializing_if = "std::ops::Not::not")]
        context_menu: bool,
        #[serde(skip_serializing_if = "std::ops::Not::not")]
        selectable: bool,
        #[serde(skip_serializing_if = "Option::is_none")]
        number_of_lines: Option<std::num::NonZeroU16>,
        #[serde(skip_serializing_if = "is_tail")]
        ellipsize_mode: super::EllipsizeMode,
        focusable: bool,
        hidden: bool,
        #[serde(skip_serializing_if = "undeclared")]
        accessibility: &'a Option<Box<crate::Accessibility>>,
    }

    // Serde skip predicates receive a reference to the serialized field.
    #[allow(clippy::trivially_copy_pass_by_ref)]
    fn is_tail(mode: &super::EllipsizeMode) -> bool {
        *mode == super::EllipsizeMode::Tail
    }

    // serde passes a reference to the borrowed field.
    #[allow(clippy::trivially_copy_pass_by_ref)]
    fn empty(overlay: &&Overlay) -> bool {
        overlay.is_empty()
    }

    // serde passes a reference to the borrowed field.
    #[allow(clippy::trivially_copy_pass_by_ref, clippy::ref_option)]
    fn undeclared(declaration: &&Option<Box<crate::Accessibility>>) -> bool {
        declaration.is_none()
    }

    pub(super) fn serialize<S: serde::Serializer>(
        props: &Props,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        if props.scroll != Scroll::None
            || props.list.is_some()
            || props.layer.is_some()
            || props.focus_group.is_some()
            || props.window_drag
            || props.drop.is_some()
            || !props.drop_style.is_empty()
            || props.outline_row.is_some()
            || props.table.is_some()
            || props.table_cell.is_some()
            || props.chevron.is_some()
            || props.focus_entry.is_some()
        {
            return Err(serde::ser::Error::custom(
                "text has no scroll, list, layer or focus_group prop",
            ));
        }
        serde::Serialize::serialize(
            &TextPropsRef {
                style: &props.style,
                hover_style: &props.hover_style,
                focus_style: &props.focus_style,
                pressed_style: &props.pressed_style,
                selected_style: &props.selected_style,
                inactive_style: &props.inactive_style,
                press: props.press,
                context_menu: props.context_menu,
                selectable: props.selectable,
                number_of_lines: props.number_of_lines,
                ellipsize_mode: props.ellipsize_mode,
                focusable: props.focusable,
                hidden: props.hidden,
                accessibility: &props.accessibility,
            },
            serializer,
        )
    }

    pub(super) fn deserialize<'de, D: serde::Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Props, D::Error> {
        let super::MapOnly(TextProps {
            style,
            hover_style,
            focus_style,
            pressed_style,
            selected_style,
            inactive_style,
            press,
            context_menu,
            selectable,
            number_of_lines,
            ellipsize_mode,
            focusable,
            hidden,
            accessibility,
        }) = serde::Deserialize::deserialize(deserializer)?;
        Ok(Props {
            style,
            hover_style,
            focus_style,
            pressed_style,
            press,
            context_menu,
            selectable,
            focusable,
            hidden,
            scroll: Scroll::None,
            list: None,
            accessibility,
            view: super::ViewDeclarations {
                number_of_lines,
                ellipsize_mode,
                selected_style,
                inactive_style,
                ..super::ViewDeclarations::default()
            }
            .into(),
            focus_group: None,
        })
    }
}

/// Native startup data, supplied before executing app code.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
#[cfg_attr(feature = "serde", serde(deny_unknown_fields))]
pub struct Startup {
    /// Contract version; the receiver must reject mismatches.
    pub version: u32,
    /// Native window roots already registered in the tree.
    pub roots: Vec<NodeId>,
    /// Initial sole-window environment, validated before evaluation.
    pub environment: crate::EnvironmentSnapshot,
}

#[cfg(feature = "serde")]
impl<'de> serde::Deserialize<'de> for Startup {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(serde::Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Wire {
            version: u32,
            roots: Vec<NodeId>,
            environment: crate::EnvironmentSnapshot,
        }
        let MapOnly(wire) = MapOnly::<Wire>::deserialize(deserializer)?;
        if wire.version != crate::PROTOCOL_VERSION {
            return Err(serde::de::Error::custom("unsupported startup version"));
        }
        wire.environment
            .validate(&wire.roots)
            .map_err(serde::de::Error::custom)?;
        Ok(Self {
            version: wire.version,
            roots: wire.roots,
            environment: wire.environment,
        })
    }
}

/// JS acknowledgement; native checks the version before accepting commits. Decodes
/// from an object only.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(from = "MapOnly<AcknowledgementWire>"))]
pub struct Acknowledgement {
    /// Version understood by JS.
    pub version: u32,
}

#[cfg(feature = "serde")]
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct AcknowledgementWire {
    version: u32,
}

#[cfg(feature = "serde")]
impl From<MapOnly<AcknowledgementWire>> for Acknowledgement {
    fn from(MapOnly(wire): MapOnly<AcknowledgementWire>) -> Self {
        Self {
            version: wire.version,
        }
    }
}

/// Event classes mapped by JS to reconciler priorities.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "snake_case"))]
pub enum Priority {
    /// Synchronous user activation.
    Discrete,
    /// Continuous input such as pointer movement.
    Continuous,
    /// Ordinary asynchronous updates.
    Default,
}

/// Exact modifier state carried with native key events.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(deny_unknown_fields))]
// Each physical modifier is independent; the exact wire shape requires five booleans.
#[allow(clippy::struct_excessive_bools)]
pub struct Modifiers {
    /// Control key state.
    pub control: bool,
    /// Alt key state.
    pub alt: bool,
    /// Shift key state.
    pub shift: bool,
    /// Platform command key state.
    pub platform: bool,
    /// Function key state.
    pub function: bool,
}

/// Native input with owned, validated payload data.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
#[cfg_attr(
    feature = "serde",
    serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)
)]
pub enum EventKind {
    /// Ordered file-drop gesture, boxed to preserve event storage size.
    DropFiles(Box<DropFiles>),
    /// Ordered native list reorder outcome.
    Reorder(Reorder),
    /// Latest native list-selection snapshot.
    SelectionChange(Box<crate::SelectionChange>),
    /// Ordered double-click on an item row.
    RowAction(crate::RowAction),
    /// Ordered structural intent in a revisioned outline row space.
    Disclosure(crate::Disclosure),
    /// Latest pane snapshot of a split View.
    SplitChange(Box<crate::SplitChange>),
    /// Ordered selection of a custom command, targeted at its native root.
    MenuSelect {
        /// Session-unique JS handler token.
        item: crate::MenuItemToken,
    },
    /// Coarse native request for logical rows of a windowed list.
    ListRange(crate::ListRange),
    /// Native numeric snapshot.
    ValueChange(crate::ValueChange),
    /// Pointer sliding began.
    SlideStart,
    /// Pointer sliding ended.
    SlideEnd,
    /// A committed image request began loading.
    ImageLoadStart {
        /// Request identity for stale-event rejection.
        request: ImageRequestId,
    },
    /// Image metadata became ready (not a display acknowledgement).
    ImageLoad {
        /// Request identity.
        request: ImageRequestId,
        /// Validated pixel width.
        width: ImageDimension,
        /// Validated pixel height.
        height: ImageDimension,
    },
    /// Image request failed without exposing source contents.
    ImageError {
        /// Request identity.
        request: ImageRequestId,
        /// Stable sanitized error code.
        code: ImageErrorCode,
    },

    /// Pointer or keyboard activation of an interested target.
    Press,
    /// Target gained focus.
    Focus,
    /// Target lost focus.
    Blur,
    /// Key pressed while the target was focused.
    KeyDown {
        /// Bounded native key name.
        key: crate::Key,
        /// Modifier snapshot.
        modifiers: Modifiers,
        /// Whether this is an auto-repeat.
        repeat: bool,
    },
    /// Key released while the target was focused.
    KeyUp {
        /// Bounded native key name.
        key: crate::Key,
        /// Modifier snapshot.
        modifiers: Modifiers,
    },
    /// Full snapshot of an editable field after a native text, selection or
    /// composition change. Delivery may skip intermediate snapshots of one node.
    ChangeText(TextChange),
    /// Single-line submission; ordered and payload-free.
    Submit,
    /// Escape asked the topmost open modal layer to close; ordered and payload-free.
    RequestClose,
    /// A modal layer finished appearing; ordered and payload-free.
    Show,
    /// A closing modal layer finished disappearing; ordered and payload-free.
    Dismiss,
    /// A context menu was requested on an interested View or Text at a window point.
    ContextMenu(WindowPoint),
}

/// Invalid native drag-and-drop event payloads.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum DragDropError {
    /// A file field, count, total or combined byte budget is invalid.
    #[error("invalid file-drop payload")]
    DropPayload,
    /// Reorder indices must differ and remain below the logical row limit.
    #[error("invalid reorder indices")]
    ReorderIndices,
}

/// Maximum entries retained in a single drop event.
pub const MAX_DROP_FILES: usize = 256;
/// Maximum UTF-8 bytes of a dropped basename.
pub const MAX_DROP_NAME_BYTES: usize = 1024;
/// Maximum UTF-8 bytes of a revealed absolute path.
pub const MAX_DROP_PATH_BYTES: usize = 4096;
/// Maximum combined basename and path bytes per event.
pub const MAX_DROP_BYTES: usize = 256 * 1024;
/// Maximum live native dropped-file handles per session.
pub const MAX_DROP_HANDLES: usize = 4096;

/// Nonzero opaque dropped-file identity, distinct from node and request identities.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(transparent))]
pub struct DroppedFileHandle(std::num::NonZeroU32);

impl DroppedFileHandle {
    /// Constructs a session handle; zero is never a valid identity.
    #[must_use]
    pub const fn new(value: u32) -> Option<Self> {
        match std::num::NonZeroU32::new(value) {
            Some(value) => Some(Self(value)),
            None => None,
        }
    }

    /// Returns the exact nonzero wire identity.
    #[must_use]
    pub const fn get(self) -> u32 {
        self.0.get()
    }
}

/// One native file entry. Paths are absent unless the packager grants disclosure.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(from = "MapOnly<DroppedFileWire>"))]
pub struct DroppedFile {
    /// UTF-8 basename, never a path.
    pub name: String,
    /// Nonzero opaque session handle.
    pub handle: DroppedFileHandle,
    /// Granted absolute path, or explicit null.
    #[cfg_attr(feature = "serde", serde(deserialize_with = "required_path"))]
    pub path: Option<String>,
}

#[cfg(feature = "serde")]
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct DroppedFileWire {
    name: String,
    handle: DroppedFileHandle,
    #[serde(deserialize_with = "required_path")]
    path: Option<String>,
}

#[cfg(feature = "serde")]
impl From<MapOnly<DroppedFileWire>> for DroppedFile {
    fn from(MapOnly(wire): MapOnly<DroppedFileWire>) -> Self {
        Self {
            name: wire.name,
            handle: wire.handle,
            path: wire.path,
        }
    }
}

#[cfg(feature = "serde")]
fn required_path<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<String>, D::Error> {
    serde::Deserialize::deserialize(deserializer)
}

/// Bounded file-drop gesture; native construction must honor the same caps.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(try_from = "MapOnly<DropFilesWire>"))]
pub struct DropFiles {
    /// Horizontal window coordinate.
    pub x: crate::Finite,
    /// Vertical window coordinate.
    pub y: crate::Finite,
    /// Files admitted in pasteboard order.
    pub files: Vec<DroppedFile>,
    /// Number offered before caps were applied.
    pub total: u32,
}

// Finite coordinates and owned strings have reflexive equality.
impl Eq for DropFiles {}

impl DropFiles {
    /// Whether all payload bounds and basename/path invariants hold.
    #[must_use]
    pub fn is_valid(&self) -> bool {
        self.files.len() <= MAX_DROP_FILES
            && usize::try_from(self.total).is_ok_and(|total| total >= self.files.len())
            && self.files.iter().all(|file| {
                !file.name.is_empty()
                    && file.name.len() <= MAX_DROP_NAME_BYTES
                    && !file.name.contains(['/', '\0'])
                    && file.path.as_ref().is_none_or(|path| {
                        path.starts_with('/')
                            && path.len() <= MAX_DROP_PATH_BYTES
                            && !path.contains('\0')
                    })
            })
            && self.payload_bytes() <= MAX_DROP_BYTES
    }

    /// Combined basename and path bytes charged to transport budgets.
    #[must_use]
    pub fn payload_bytes(&self) -> usize {
        self.files.iter().fold(0_usize, |bytes, file| {
            bytes
                .saturating_add(file.name.len())
                .saturating_add(file.path.as_ref().map_or(0, String::len))
        })
    }
}

#[cfg(feature = "serde")]
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct DropFilesWire {
    x: crate::Finite,
    y: crate::Finite,
    files: Vec<DroppedFile>,
    total: u32,
}

#[cfg(feature = "serde")]
impl TryFrom<MapOnly<DropFilesWire>> for DropFiles {
    type Error = DragDropError;
    fn try_from(MapOnly(wire): MapOnly<DropFilesWire>) -> Result<Self, Self::Error> {
        let value = Self {
            x: wire.x,
            y: wire.y,
            files: wire.files,
            total: wire.total,
        };
        if value.is_valid() {
            Ok(value)
        } else {
            Err(DragDropError::DropPayload)
        }
    }
}

/// Input that completed a native reorder gesture.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "snake_case"))]
pub enum ReorderInput {
    /// Primary-pointer gesture.
    Pointer,
    /// Native keyboard command.
    Keyboard,
}

/// Reorder outcome; the tree itself stays unchanged until JS commits.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(try_from = "MapOnly<ReorderWire>"))]
pub struct Reorder {
    /// Identity of the dragged row wrapper.
    pub row: NodeId,
    /// Original logical row index.
    pub from: u32,
    /// Final logical row index, after removal of the source.
    pub to: u32,
    /// Completed input path.
    pub input: ReorderInput,
}

#[cfg(feature = "serde")]
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct ReorderWire {
    row: NodeId,
    from: u32,
    to: u32,
    input: ReorderInput,
}

#[cfg(feature = "serde")]
impl TryFrom<MapOnly<ReorderWire>> for Reorder {
    type Error = DragDropError;
    fn try_from(MapOnly(wire): MapOnly<ReorderWire>) -> Result<Self, Self::Error> {
        if wire.from == wire.to
            || wire.from >= crate::MAX_LIST_COUNT
            || wire.to >= crate::MAX_LIST_COUNT
        {
            return Err(DragDropError::ReorderIndices);
        }
        Ok(Self {
            row: wire.row,
            from: wire.from,
            to: wire.to,
            input: wire.input,
        })
    }
}

/// A point in window logical coordinates. Each coordinate is finite with magnitude at
/// most 2^24, so the wire carries neither NaN, the infinities nor unbounded values.
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(deny_unknown_fields))]
pub struct WindowPoint {
    /// Horizontal coordinate from the window's left edge.
    pub x: crate::Finite,
    /// Vertical coordinate from the window's top edge.
    pub y: crate::Finite,
}

// `Finite` excludes NaN, so equality on both coordinates is reflexive.
impl Eq for WindowPoint {}

impl EventKind {
    /// Authoritative priority mapping shared by constructors and wire encoding.
    ///
    /// `ChangeText` is discrete so that its state is committed before the handler of
    /// any later discrete event (submit, blur, press) runs.
    #[must_use]
    pub const fn priority(&self) -> Priority {
        match self {
            Self::ListRange(_) | Self::SplitChange(_) => Priority::Continuous,
            Self::ImageLoadStart { .. } | Self::ImageLoad { .. } | Self::ImageError { .. } => {
                Priority::Default
            }
            Self::DropFiles(_)
            | Self::Reorder(_)
            | Self::RowAction(_)
            | Self::Disclosure(_)
            | Self::MenuSelect { .. }
            | Self::SlideStart
            | Self::SlideEnd
            | Self::Submit
            | Self::RequestClose
            | Self::Show
            | Self::Dismiss
            | Self::ContextMenu(_)
            | Self::Press
            | Self::Focus
            | Self::Blur
            | Self::KeyDown { .. }
            | Self::KeyUp { .. }
            | Self::ValueChange(_)
            | Self::SelectionChange(_)
            | Self::ChangeText(_) => Priority::Discrete,
        }
    }

    /// Authoritative delivery mapping: the transport routes every event by this table
    /// and nothing else, so a kind's delivery class cannot vary per event.
    #[must_use]
    pub const fn delivery(&self) -> Delivery {
        match self {
            Self::ListRange(_) => Delivery::Latest(Channel::Range),
            Self::SelectionChange(_) => Delivery::Latest(Channel::Selection),
            Self::SplitChange(_) => Delivery::Latest(Channel::Split),
            Self::ImageLoadStart { .. } | Self::ImageLoad { .. } | Self::ImageError { .. } => {
                Delivery::Latest(Channel::Image)
            }
            Self::DropFiles(_)
            | Self::Reorder(_)
            | Self::RowAction(_)
            | Self::Disclosure(_)
            | Self::MenuSelect { .. }
            | Self::SlideStart
            | Self::SlideEnd
            | Self::Submit
            | Self::RequestClose
            | Self::Show
            | Self::Dismiss
            | Self::ContextMenu(_)
            | Self::Press
            | Self::Focus
            | Self::Blur
            | Self::KeyDown { .. }
            | Self::KeyUp { .. } => Delivery::Ordered,
            Self::ChangeText(_) => Delivery::Latest(Channel::Text),
            Self::ValueChange(_) => Delivery::Latest(Channel::Value),
        }
    }

    /// UTF-8 bytes of the variable-length strings this event owns: the key name of a
    /// key event (at most `MAX_KEY_BYTES`) or the text of a `ChangeText` (at most
    /// `MAX_TEXT_BYTES`). Payload-free kinds report zero. The transport charges this
    /// against its byte budgets; fixed-size fields are covered by its per-entry overhead.
    #[must_use]
    pub fn payload_bytes(&self) -> usize {
        match self {
            Self::DropFiles(drop) => drop.payload_bytes(),
            Self::SelectionChange(change) => change.ranges.len() * 8,
            Self::SplitChange(change) => change.payload_bytes(),
            Self::Reorder(_)
            | Self::RowAction(_)
            | Self::Disclosure(_)
            | Self::MenuSelect { .. }
            | Self::ListRange(_)
            | Self::ImageLoadStart { .. }
            | Self::ImageLoad { .. }
            | Self::ImageError { .. }
            | Self::SlideStart
            | Self::SlideEnd
            | Self::Submit
            | Self::RequestClose
            | Self::Show
            | Self::Dismiss
            | Self::ContextMenu(_)
            | Self::Press
            | Self::Focus
            | Self::Blur
            | Self::ValueChange(_) => 0,
            Self::KeyDown { key, .. } | Self::KeyUp { key, .. } => key.as_str().len(),
            Self::ChangeText(change) => change.text().len(),
        }
    }
}

/// How the transport carries an event. Always derived from the kind by
/// [`EventKind::delivery`], never chosen per event.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Delivery {
    /// FIFO in post order, bounded; an event refused at post is never delivered.
    Ordered,
    /// Only the newest value per (node, channel) must arrive; intermediate values may be
    /// coalesced, but the newest value of a live node is never dropped.
    Latest(Channel),
}

/// A latest-value stream: each node has at most one value per channel in flight.
/// Variants are added together with the event kind that uses them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Channel {
    /// Windowed list logical row requests.
    Range,
    /// Native list selection snapshots.
    Selection,
    /// Split View pane snapshots.
    Split,
    /// Slider numeric snapshots.
    Value,
    /// Image lifecycle state shared by start, success and failure.
    Image,
    /// Editable text state carried by `change_text`.
    Text,
}

/// Direction-preserving selection in UTF-16 code units of the snapshot's text. A caret
/// has `anchor == head`; `head < anchor` is a backward selection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TextSelection {
    /// Fixed end of the selection.
    pub anchor: Utf16Offset,
    /// Active end of the selection, where the caret is drawn.
    pub head: Utf16Offset,
}

/// Ordered range in UTF-16 code units of the snapshot's text; `start == end` is empty.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TextRange {
    /// First code unit of the range.
    pub start: Utf16Offset,
    /// One past the last code unit of the range.
    pub end: Utf16Offset,
}

/// Validated `change_text` payload. Construction guarantees that `text` has at most
/// `MAX_TEXT_BYTES` UTF-8 bytes, that `revision` is at most `MAX_EDIT_REVISION`
/// (2^53 - 1), and that every selection and composing offset is a scalar boundary no
/// greater than the text's UTF-16 length, so none splits a surrogate pair. A composing
/// range also has `start <= end`. `sync` is false unless set by [`Self::with_sync`].
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(
    feature = "serde",
    serde(try_from = "MapOnly<TextChangeWire>", into = "TextChangeWire")
)]
pub struct TextChange {
    text: String,
    revision: u64,
    selection: TextSelection,
    composing: Option<TextRange>,
    sync: bool,
}

impl TextChange {
    /// Validates a snapshot of native edit state before it can be posted or encoded.
    ///
    /// # Errors
    /// Returns `TextLength` for oversized text, `EditRevision` for a revision above
    /// `MAX_EDIT_REVISION`, `SelectionOffset` for a selection endpoint past the end of
    /// the text or inside a surrogate pair, and `ComposingRange` for a reversed composing
    /// range or one with such an endpoint.
    pub fn new(
        text: String,
        revision: u64,
        selection: TextSelection,
        composing: Option<TextRange>,
    ) -> Result<Self, ValueError> {
        if text.len() > MAX_TEXT_BYTES {
            return Err(ValueError::TextLength { bytes: text.len() });
        }
        if revision > MAX_EDIT_REVISION {
            return Err(ValueError::EditRevision {
                value: revision,
                maximum: MAX_EDIT_REVISION,
            });
        }
        for offset in [selection.anchor, selection.head] {
            if !is_scalar_boundary(&text, offset) {
                return Err(ValueError::SelectionOffset { offset: offset.0 });
            }
        }
        if let Some(range) = composing
            && (range.start > range.end
                || !is_scalar_boundary(&text, range.start)
                || !is_scalar_boundary(&text, range.end))
        {
            return Err(ValueError::ComposingRange {
                start: range.start.0,
                end: range.end.0,
            });
        }
        Ok(Self {
            text,
            revision,
            selection,
            composing,
            sync: false,
        })
    }

    /// The snapshot of native edit state `edit`: its text, revision, selection and mark
    /// in UTF-16 code units, equal to what [`Self::new`] returns for those values.
    /// Infallible and unvalidated because `EditState` already upholds everything `new`
    /// checks (text within `MAX_TEXT_BYTES`, revision within `MAX_EDIT_REVISION`,
    /// ordered endpoints on scalar boundaries); untrusted values must use `new`. Copies
    /// the text and scans it once up to the furthest endpoint, block-wise.
    #[must_use]
    pub fn from_edit_state(edit: &EditState) -> Self {
        let text = edit.text();
        let selection = edit.selection();
        let (anchor, head) = editing::utf8_pair_to_utf16(text, selection.anchor, selection.head);
        let composing = edit.marked_range().map(|range| {
            let (start, end) = editing::utf8_pair_to_utf16(text, range.start, range.end);
            TextRange { start, end }
        });
        let snapshot = Self {
            text: text.to_owned(),
            revision: edit.revision(),
            selection: TextSelection { anchor, head },
            composing,
            sync: false,
        };
        debug_assert_eq!(
            Self::new(
                snapshot.text.clone(),
                snapshot.revision,
                snapshot.selection,
                snapshot.composing
            )
            .as_ref(),
            Ok(&snapshot)
        );
        snapshot
    }

    /// Marks this snapshot as a reply to `set_input_state` (an acknowledgement or a
    /// resync) that carries no native edit JS has not already been sent. When one
    /// snapshot coalesces another of the same node, the survivor is a sync reply only
    /// if both were: see [`Self::coalesce`].
    #[must_use]
    pub const fn with_sync(mut self, sync: bool) -> Self {
        self.sync = sync;
        self
    }

    /// Whether this snapshot only replies to `set_input_state`; JS then updates its
    /// revision bookkeeping without calling the user's change handler.
    #[must_use]
    pub const fn sync(&self) -> bool {
        self.sync
    }

    /// Replaces `self` with the newer snapshot `next` of the same node, as latest-value
    /// delivery does when `self` was never delivered. The result is `next`, except that
    /// it is a sync reply only if both were, so coalescing never hides a native edit.
    #[must_use]
    pub fn coalesce(self, next: Self) -> Self {
        let sync = self.sync && next.sync;
        next.with_sync(sync)
    }

    /// Complete field text, at most `MAX_TEXT_BYTES` UTF-8 bytes.
    #[must_use]
    pub fn text(&self) -> &str {
        &self.text
    }

    /// Edit-state revision of this snapshot, at most `MAX_EDIT_REVISION`. It is the
    /// field's own counter, not the tree revision.
    #[must_use]
    pub const fn revision(&self) -> u64 {
        self.revision
    }

    /// Selection in UTF-16 code units of [`Self::text`], on scalar boundaries.
    #[must_use]
    pub const fn selection(&self) -> TextSelection {
        self.selection
    }

    /// Marked (input-method composition) range in UTF-16 code units of
    /// [`Self::text`], or `None` when no composition is in progress.
    #[must_use]
    pub const fn composing(&self) -> Option<TextRange> {
        self.composing
    }
}

/// Whether `offset` UTF-16 code units into `text` is within the text and not inside a
/// surrogate pair. Linear in the text before the offset.
fn is_scalar_boundary(text: &str, offset: Utf16Offset) -> bool {
    editing::utf16_boundary_to_utf8(text, offset).is_some()
}

/// Decodes `T` only from a map. Derived struct decoding also accepts a sequence, which
/// the TypeScript schema rejects; both decoders must give the same outcome.
#[cfg(feature = "serde")]
pub(crate) struct MapOnly<T>(pub(crate) T);

#[cfg(feature = "serde")]
impl<T: serde::Serialize> serde::Serialize for MapOnly<T> {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.0.serialize(serializer)
    }
}

#[cfg(feature = "serde")]
impl<'de, T: serde::Deserialize<'de>> serde::Deserialize<'de> for MapOnly<T> {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct MapVisitor<T>(std::marker::PhantomData<T>);

        impl<'de, T: serde::Deserialize<'de>> serde::de::Visitor<'de> for MapVisitor<T> {
            type Value = T;

            fn expecting(&self, formatter: &mut std::fmt::Formatter) -> std::fmt::Result {
                formatter.write_str("an object")
            }

            fn visit_map<A: serde::de::MapAccess<'de>>(self, map: A) -> Result<T, A::Error> {
                T::deserialize(serde::de::value::MapAccessDeserializer::new(map))
            }
        }

        deserializer
            .deserialize_map(MapVisitor(std::marker::PhantomData))
            .map(Self)
    }
}

/// [`MapOnly`] as a `deserialize_with` function, for a field whose type derives its
/// struct decoding.
#[cfg(feature = "serde")]
pub(crate) fn map_only<'de, D, T>(deserializer: D) -> Result<T, D::Error>
where
    D: serde::Deserializer<'de>,
    T: serde::Deserialize<'de>,
{
    let MapOnly(value) = serde::Deserialize::deserialize(deserializer)?;
    Ok(value)
}

/// [`map_only`] for the value of a keep/reset/set patch.
#[cfg(feature = "serde")]
pub(crate) fn map_only_patch<'de, D, T>(deserializer: D) -> Result<Patch<T>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: serde::Deserialize<'de>,
{
    Ok(match serde::Deserialize::deserialize(deserializer)? {
        Patch::Keep => Patch::Keep,
        Patch::Reset => Patch::Reset,
        Patch::Set(MapOnly(value)) => Patch::Set(value),
    })
}

/// Decodes a field that must be present but may be `null`; a derived `Option` field
/// would otherwise treat absence as `null`.
#[cfg(feature = "serde")]
pub(crate) fn required_nullable<'de, D, T>(deserializer: D) -> Result<Option<T>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: serde::Deserialize<'de>,
{
    serde::Deserialize::deserialize(deserializer)
}

#[cfg(feature = "serde")]
#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct TextSelectionWire {
    anchor: usize,
    head: usize,
}

#[cfg(feature = "serde")]
#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct TextRangeWire {
    start: usize,
    end: usize,
}

#[cfg(feature = "serde")]
#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct TextChangeWire {
    text: String,
    revision: u64,
    selection: MapOnly<TextSelectionWire>,
    #[serde(deserialize_with = "required_nullable")]
    composing: Option<MapOnly<TextRangeWire>>,
    sync: bool,
}

#[cfg(feature = "serde")]
impl From<TextChange> for TextChangeWire {
    fn from(change: TextChange) -> Self {
        Self {
            text: change.text,
            revision: change.revision,
            selection: MapOnly(TextSelectionWire {
                anchor: change.selection.anchor.0,
                head: change.selection.head.0,
            }),
            composing: change.composing.map(|range| {
                MapOnly(TextRangeWire {
                    start: range.start.0,
                    end: range.end.0,
                })
            }),
            sync: change.sync,
        }
    }
}

#[cfg(feature = "serde")]
impl TryFrom<MapOnly<TextChangeWire>> for TextChange {
    type Error = ValueError;

    fn try_from(MapOnly(wire): MapOnly<TextChangeWire>) -> Result<Self, Self::Error> {
        let MapOnly(selection) = wire.selection;
        Self::new(
            wire.text,
            wire.revision,
            TextSelection {
                anchor: Utf16Offset(selection.anchor),
                head: Utf16Offset(selection.head),
            },
            wire.composing.map(|MapOnly(range)| TextRange {
                start: Utf16Offset(range.start),
                end: Utf16Offset(range.end),
            }),
        )
        .map(|change| change.with_sync(wire.sync))
    }
}

/// Owned native event. Priority is derived, never independently mutable.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(try_from = "EventWire", into = "EventWire"))]
pub struct Event {
    /// Live target at production time; JS discards stale events.
    pub node: NodeId,
    /// Activation kind, which determines the wire priority.
    pub kind: EventKind,
}

#[cfg(feature = "serde")]
#[derive(serde::Serialize, serde::Deserialize)]
struct EventWire {
    node: NodeId,
    #[serde(flatten)]
    kind: EventKind,
    priority: Priority,
}

#[cfg(feature = "serde")]
impl From<Event> for EventWire {
    fn from(error: Event) -> Self {
        Self {
            node: error.node,
            priority: error.kind.priority(),
            kind: error.kind,
        }
    }
}

#[cfg(feature = "serde")]
impl TryFrom<EventWire> for Event {
    type Error = crate::ValueError;
    fn try_from(error: EventWire) -> Result<Self, Self::Error> {
        if error.priority != error.kind.priority() {
            return Err(crate::ValueError::EventPriority);
        }
        Ok(Self {
            node: error.node,
            kind: error.kind,
        })
    }
}

#[cfg(feature = "serde")]
impl<'de> serde::Deserialize<'de> for EventKind {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        // Empty struct variants reject surplus payload fields, unlike serde unit variants.
        #[derive(serde::Deserialize)]
        #[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
        enum Input {
            DropFiles(Box<DropFiles>),
            Reorder(Reorder),
            SelectionChange(Box<crate::SelectionChange>),
            RowAction(crate::RowAction),
            /// Ordered structural intent in a revisioned outline row space.
            Disclosure(crate::Disclosure),
            SplitChange(Box<crate::SplitChange>),
            MenuSelect {
                item: crate::MenuItemToken,
            },
            ListRange(crate::ListRange),
            /// A committed image request began loading.
            ImageLoadStart {
                /// Request identity for stale-event rejection.
                request: ImageRequestId,
            },
            /// Image metadata became ready (not a display acknowledgement).
            ImageLoad {
                /// Request identity.
                request: ImageRequestId,
                /// Validated pixel width.
                width: ImageDimension,
                /// Validated pixel height.
                height: ImageDimension,
            },
            /// Image request failed without exposing source contents.
            ImageError {
                /// Request identity.
                request: ImageRequestId,
                /// Stable sanitized error code.
                code: ImageErrorCode,
            },

            ValueChange(crate::ValueChange),
            SlideStart {},
            SlideEnd {},
            Submit {},
            RequestClose {},
            Show {},
            Dismiss {},
            ContextMenu(WindowPoint),
            Press {},
            Focus {},
            Blur {},
            KeyDown {
                key: crate::Key,
                #[serde(deserialize_with = "map_only")]
                modifiers: Modifiers,
                repeat: bool,
            },
            KeyUp {
                key: crate::Key,
                #[serde(deserialize_with = "map_only")]
                modifiers: Modifiers,
            },
            ChangeText(TextChange),
        }
        Ok(match Input::deserialize(deserializer)? {
            Input::DropFiles(drop) => Self::DropFiles(drop),
            Input::Reorder(reorder) => Self::Reorder(reorder),
            Input::SelectionChange(change) => Self::SelectionChange(change),
            Input::RowAction(action) => Self::RowAction(action),
            Input::Disclosure(intent) => Self::Disclosure(intent),
            Input::SplitChange(change) => Self::SplitChange(change),
            Input::MenuSelect { item } => Self::MenuSelect { item },
            Input::ListRange(range) => Self::ListRange(range),
            Input::ImageLoadStart { request } => Self::ImageLoadStart { request },
            Input::ImageLoad {
                request,
                width,
                height,
            } => Self::ImageLoad {
                request,
                width,
                height,
            },
            Input::ImageError { request, code } => Self::ImageError { request, code },
            Input::ValueChange(change) => Self::ValueChange(change),
            Input::SlideStart {} => Self::SlideStart,
            Input::SlideEnd {} => Self::SlideEnd,
            Input::Submit {} => Self::Submit,
            Input::RequestClose {} => Self::RequestClose,
            Input::Show {} => Self::Show,
            Input::Dismiss {} => Self::Dismiss,
            Input::ContextMenu(point) => Self::ContextMenu(point),
            Input::Press {} => Self::Press,
            Input::Focus {} => Self::Focus,
            Input::Blur {} => Self::Blur,
            Input::KeyDown {
                key,
                modifiers,
                repeat,
            } => Self::KeyDown {
                key,
                modifiers,
                repeat,
            },
            Input::KeyUp { key, modifiers } => Self::KeyUp { key, modifiers },
            Input::ChangeText(change) => Self::ChangeText(change),
        })
    }
}

/// Native animation of a modal layer's appearance and disappearance.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "snake_case"))]
pub enum LayerAnimation {
    /// Appear and disappear in one frame.
    #[default]
    None,
    /// Fade the layer in and out.
    Fade,
    /// Slide the layer in from and out to the bottom edge.
    Slide,
}

/// A modal layer: native occludes everything beneath it while it is open.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ModalLayer {
    /// Appearance and disappearance animation; defaults to `None`.
    pub animation: LayerAnimation,
    /// Whether the modal is open; false means closing or closed. Defaults to true.
    pub open: bool,
}

impl Default for ModalLayer {
    fn default() -> Self {
        Self {
            animation: LayerAnimation::None,
            open: true,
        }
    }
}

/// A content-sized sheet declaration; native owns placement and motion.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(deny_unknown_fields))]
pub struct SheetLayer {
    /// Whether the sheet is open; false means closing or closed. Defaults to true.
    #[cfg_attr(feature = "serde", serde(default = "modal_open"))]
    pub open: bool,
}

impl Default for SheetLayer {
    fn default() -> Self {
        Self { open: true }
    }
}

/// Bounded node identity or window-space point; decoding never resolves a node.
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "snake_case"))]
pub enum PopoverAnchor {
    /// A node identity, which may be dangling when applied.
    Node(NodeId),
    /// Exactly two finite signed coordinates, each of magnitude at most 2^24.
    Point([crate::Finite; 2]),
}

/// Validated placement and keyboard declarations for an anchored layer.
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(deny_unknown_fields))]
pub struct PopoverLayer {
    /// Required anchor; node validity is a renderer concern.
    pub anchor: PopoverAnchor,
    /// Preferred side, default bottom.
    #[cfg_attr(feature = "serde", serde(default))]
    pub side: PopoverSide,
    /// Cross-axis alignment, default start.
    #[cfg_attr(feature = "serde", serde(default))]
    pub align: PopoverAlign,
    /// Nonnegative gap in points, at most 2^24.
    #[cfg_attr(feature = "serde", serde(default = "popover_offset"))]
    pub offset: crate::NonNegative,
    /// Match the anchor width on top/bottom placements, default false.
    #[cfg_attr(feature = "serde", serde(default))]
    pub match_width: bool,
    /// Native navigation policy, default tab.
    #[cfg_attr(feature = "serde", serde(default))]
    pub navigation: PopoverNavigation,
    /// Which item takes focus when the popover opens, default first (v25). Only `Menu`
    /// navigation reads it; on `Tab` it is stored without effect. Serde output omits
    /// the default, so pre-v25 snapshots of a popover stay unchanged.
    #[cfg_attr(
        feature = "serde",
        serde(default, skip_serializing_if = "PopoverInitialFocus::is_first")
    )]
    pub initial_focus: PopoverInitialFocus,
}

#[cfg(feature = "serde")]
fn popover_offset() -> crate::NonNegative {
    crate::NonNegative::ZERO
}

/// Preferred side of an anchor.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "snake_case"))]
pub enum PopoverSide {
    /// Above the anchor.
    Top,
    /// Below the anchor.
    #[default]
    Bottom,
    /// Left of the anchor.
    Left,
    /// Right of the anchor.
    Right,
}

/// Cross-axis alignment against the anchor.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "snake_case"))]
pub enum PopoverAlign {
    /// Align leading cross-axis edges.
    #[default]
    Start,
    /// Center along the cross axis.
    Center,
    /// Align trailing cross-axis edges.
    End,
}

/// Native keyboard navigation policy.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "snake_case"))]
pub enum PopoverNavigation {
    /// Native roving menu navigation.
    Menu,
    /// Passive navigation declaration; native behavior arrives in a later stage.
    None,
    /// Native Tab-based focus navigation.
    #[default]
    Tab,
}

/// Item a menu-navigation popover focuses when it opens (v25).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "snake_case"))]
pub enum PopoverInitialFocus {
    /// The menu's open rules: the first item after a keyboard open, the layer after a
    /// pointer open.
    #[default]
    First,
    /// The first focusable, shown item whose declared state is `checked: true`, after
    /// either kind of open; the `First` rules when there is none.
    Checked,
}

#[cfg(feature = "serde")]
impl PopoverInitialFocus {
    // serde passes skipped fields by reference.
    #[allow(clippy::trivially_copy_pass_by_ref)]
    fn is_first(&self) -> bool {
        *self == Self::First
    }
}

/// View-only overlay declaration. On the wire it is an object with exactly one key
/// naming the variant; modal, sheet and popover shapes remain independent.
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(from = "LayerWire", into = "LayerWire"))]
pub enum Layer {
    /// Modal dialog layer.
    Modal(ModalLayer),
    /// Content-sized, window-centred dialog layer.
    Sheet(SheetLayer),
    /// Content-sized anchored overlay; anchor existence is resolved by native rendering.
    Popover(PopoverLayer),
}

// Externally tagged, so null, an empty object, an unknown key and two keys all fail.
// The inner object goes through `MapOnly` because derived struct decoding would also
// accept a sequence, which the TypeScript schema and the live decoder reject.
#[cfg(feature = "serde")]
#[derive(serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
enum LayerWire {
    Modal(MapOnly<ModalLayerWire>),
    Sheet(MapOnly<SheetLayer>),
    Popover(MapOnly<PopoverLayer>),
}

#[cfg(feature = "serde")]
#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct ModalLayerWire {
    #[serde(default)]
    animation: LayerAnimation,
    #[serde(default = "modal_open")]
    open: bool,
}

#[cfg(feature = "serde")]
const fn modal_open() -> bool {
    true
}

#[cfg(feature = "serde")]
impl From<LayerWire> for Layer {
    fn from(wire: LayerWire) -> Self {
        match wire {
            LayerWire::Sheet(MapOnly(sheet)) => Self::Sheet(sheet),
            LayerWire::Popover(MapOnly(popover)) => Self::Popover(popover),
            LayerWire::Modal(MapOnly(modal)) => Self::Modal(ModalLayer {
                animation: modal.animation,
                open: modal.open,
            }),
        }
    }
}

#[cfg(feature = "serde")]
impl From<Layer> for LayerWire {
    fn from(layer: Layer) -> Self {
        match layer {
            Layer::Sheet(sheet) => Self::Sheet(MapOnly(sheet)),
            Layer::Popover(popover) => Self::Popover(MapOnly(popover)),
            Layer::Modal(modal) => Self::Modal(MapOnly(ModalLayerWire {
                animation: modal.animation,
                open: modal.open,
            })),
        }
    }
}

#[cfg(feature = "serde")]
fn decode_layer<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<Box<Layer>>, D::Error> {
    serde::Deserialize::deserialize(deserializer).map(|layer| Some(Box::new(layer)))
}

/// Main axis of a native fixed or measured list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "snake_case"))]
pub enum ListAxis {
    /// Rows advance downwards.
    Vertical,
    /// Rows advance rightwards.
    Horizontal,
}

/// Exactly one validated sizing mode for a native list.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ListExtent {
    /// Every row has this exact main-axis border-box size.
    Fixed(crate::ItemExtent),
    /// Never-measured rows use this hint until native layout replaces it.
    Estimated(crate::EstimatedItemExtent),
}

impl ListExtent {
    /// Returns the declared fixed size or provisional estimate in points.
    #[must_use]
    pub const fn get(self) -> f64 {
        match self {
            Self::Fixed(value) => value.get(),
            Self::Estimated(value) => value.get(),
        }
    }
}

/// Validated list declaration; offsets and measurements remain native state.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(
    feature = "serde",
    serde(from = "MapOnly<ListWire>", into = "ListWire")
)]
pub struct ListConfig {
    /// Sparse immutable row classifications, empty when absent.
    pub row_metadata: crate::ListMetadata,
    /// Mount only the logical rows declared by `list_rows`.
    pub windowed: bool,
    /// Whether rows declare an outline hierarchy.
    pub outline: bool,
    /// Whether native row reorder gestures are enabled.
    pub reorder: bool,
    /// Optional native row-selection declaration.
    pub selection: Option<crate::SelectionConfig>,
    /// Axis along which rows advance and scroll.
    pub axis: ListAxis,
    /// Exclusive fixed or estimated main-axis sizing declaration.
    pub extent: ListExtent,
    /// Window extension on either side; absent means one viewport length.
    pub overscan: Option<crate::Overscan>,
}

// Separate strict variants preserve the flat wire shape and reject both/neither,
// including explicit nulls, without allowing invalid public Rust configurations.
#[cfg(feature = "serde")]
#[derive(serde::Serialize, serde::Deserialize)]
#[serde(untagged)]
enum ListWire {
    Fixed(FixedListWire),
    Estimated(EstimatedListWire),
}

#[cfg(feature = "serde")]
#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct FixedListWire {
    #[serde(default, skip_serializing_if = "crate::ListMetadata::is_empty")]
    row_metadata: crate::ListMetadata,
    #[serde(
        default,
        skip_serializing_if = "std::ops::Not::not",
        deserialize_with = "decode_windowed"
    )]
    windowed: bool,
    #[serde(
        default,
        skip_serializing_if = "std::ops::Not::not",
        deserialize_with = "decode_true"
    )]
    outline: bool,
    #[serde(
        default,
        skip_serializing_if = "std::ops::Not::not",
        deserialize_with = "decode_true"
    )]
    reorder: bool,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "present"
    )]
    selection: Option<crate::SelectionConfig>,
    axis: ListAxis,
    item_extent: crate::ItemExtent,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "decode_overscan"
    )]
    overscan: Option<crate::Overscan>,
}

#[cfg(feature = "serde")]
#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct EstimatedListWire {
    #[serde(default, skip_serializing_if = "crate::ListMetadata::is_empty")]
    row_metadata: crate::ListMetadata,
    #[serde(
        default,
        skip_serializing_if = "std::ops::Not::not",
        deserialize_with = "decode_windowed"
    )]
    windowed: bool,
    #[serde(
        default,
        skip_serializing_if = "std::ops::Not::not",
        deserialize_with = "decode_true"
    )]
    outline: bool,
    #[serde(
        default,
        skip_serializing_if = "std::ops::Not::not",
        deserialize_with = "decode_true"
    )]
    reorder: bool,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "present"
    )]
    selection: Option<crate::SelectionConfig>,
    axis: ListAxis,
    estimated_item_extent: crate::EstimatedItemExtent,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "decode_overscan"
    )]
    overscan: Option<crate::Overscan>,
}

#[cfg(feature = "serde")]
impl From<MapOnly<ListWire>> for ListConfig {
    fn from(MapOnly(value): MapOnly<ListWire>) -> Self {
        match value {
            ListWire::Fixed(value) => Self {
                row_metadata: value.row_metadata,
                axis: value.axis,
                extent: ListExtent::Fixed(value.item_extent),
                overscan: value.overscan,
                windowed: value.windowed,
                outline: value.outline,
                reorder: value.reorder,
                selection: value.selection,
            },
            ListWire::Estimated(value) => Self {
                row_metadata: value.row_metadata,
                axis: value.axis,
                extent: ListExtent::Estimated(value.estimated_item_extent),
                overscan: value.overscan,
                windowed: value.windowed,
                outline: value.outline,
                reorder: value.reorder,
                selection: value.selection,
            },
        }
    }
}

#[cfg(feature = "serde")]
impl From<ListConfig> for ListWire {
    fn from(value: ListConfig) -> Self {
        match value.extent {
            ListExtent::Fixed(item_extent) => Self::Fixed(FixedListWire {
                row_metadata: value.row_metadata,
                axis: value.axis,
                item_extent,
                overscan: value.overscan,
                windowed: value.windowed,
                outline: value.outline,
                reorder: value.reorder,
                selection: value.selection,
            }),
            ListExtent::Estimated(estimated_item_extent) => Self::Estimated(EstimatedListWire {
                row_metadata: value.row_metadata,
                axis: value.axis,
                estimated_item_extent,
                overscan: value.overscan,
                windowed: value.windowed,
                outline: value.outline,
                reorder: value.reorder,
                selection: value.selection,
            }),
        }
    }
}

#[cfg(feature = "serde")]
fn decode_list<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<Box<ListConfig>>, D::Error> {
    serde::Deserialize::deserialize(deserializer).map(Some)
}

#[cfg(feature = "serde")]
fn decode_overscan<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<crate::Overscan>, D::Error> {
    serde::Deserialize::deserialize(deserializer).map(Some)
}

#[cfg(feature = "serde")]
mod props_patch {
    use super::{
        Combobox, FocusGroup, Layer, ListConfig, Patch, PropsPatch, Scroll, TextInputPatch,
    };
    use crate::Overlay;

    /// The flat wire record. Field order matches the order before the input fields
    /// moved out of line, so serialized patches are unchanged.
    #[derive(serde::Serialize, serde::Deserialize)]
    #[serde(deny_unknown_fields)]
    pub(super) struct Wire {
        #[serde(default)]
        min: Patch<crate::slider::SliderNumber>,
        #[serde(default)]
        date: Patch<Box<crate::DateMode>>,
        #[serde(default)]
        wraps: Patch<bool>,
        #[serde(default)]
        autorepeat: Patch<bool>,
        #[serde(default)]
        max: Patch<crate::slider::SliderNumber>,
        #[serde(default)]
        step: Patch<crate::slider::StepNumber>,
        #[serde(default)]
        disabled: Patch<bool>,
        #[serde(default)]
        value_change: Patch<bool>,
        #[serde(default)]
        slide: Patch<bool>,
        #[serde(default)]
        track_color: Patch<crate::Color>,
        #[serde(default)]
        fill_color: Patch<crate::Color>,
        #[serde(default)]
        thumb_color: Patch<crate::Color>,

        #[serde(default)]
        animating: Patch<bool>,
        #[serde(default, deserialize_with = "super::map_only_patch")]
        source: super::Patch<super::ImageRequest>,
        #[serde(default)]
        resize_mode: super::Patch<super::ResizeMode>,
        #[serde(default)]
        load_start: super::Patch<bool>,
        #[serde(default)]
        load: super::Patch<bool>,
        #[serde(default)]
        error: super::Patch<bool>,

        #[serde(default)]
        default_value: Patch<crate::slider::DefaultValue>,
        #[serde(default)]
        placeholder: Patch<String>,
        #[serde(default)]
        editable: Patch<bool>,
        #[serde(default)]
        max_length_utf16: Patch<usize>,
        #[serde(default)]
        value: Patch<crate::slider::DefaultValue>,
        #[serde(default)]
        change_text: Patch<bool>,
        #[serde(default)]
        submit: Patch<bool>,
        #[serde(default)]
        multiline: Patch<crate::Multiline>,
        #[serde(default)]
        combobox: Patch<Box<Combobox>>,
        #[serde(default)]
        style: Patch<crate::StyleStorage>,
        #[serde(default)]
        hover_style: Patch<Overlay>,
        #[serde(default)]
        focus_style: Patch<Overlay>,
        #[serde(default)]
        pressed_style: Patch<Overlay>,
        #[serde(default)]
        press: Patch<bool>,
        #[serde(default)]
        context_menu: Patch<bool>,
        #[serde(default)]
        selectable: Patch<bool>,
        #[serde(default)]
        number_of_lines: Patch<std::num::NonZeroU16>,
        #[serde(default)]
        ellipsize_mode: Patch<super::EllipsizeMode>,
        #[serde(default)]
        focusable: Patch<bool>,
        #[serde(default)]
        hidden: Patch<bool>,
        #[serde(default)]
        scroll: Patch<Scroll>,
        #[serde(default)]
        list: Patch<Box<ListConfig>>,
        #[serde(default)]
        accessibility: Patch<crate::Accessibility>,
        #[serde(default)]
        layer: Patch<Layer>,
        #[serde(default)]
        focus_group: Patch<FocusGroup>,
        #[serde(default)]
        drop: Patch<super::Drop>,
        #[serde(default, deserialize_with = "super::decode_true_patch")]
        window_drag: Patch<bool>,
        #[serde(default)]
        drop_style: Patch<Overlay>,
        #[serde(default)]
        selected_style: Patch<Overlay>,
        #[serde(default)]
        inactive_style: Patch<Overlay>,
        #[serde(default)]
        split: Patch<crate::Split>,
        #[serde(default)]
        split_pane: Patch<crate::SplitPane>,
        #[serde(default)]
        outline_row: Patch<crate::OutlineRow>,
        #[serde(default)]
        table: Patch<crate::Table>,
        #[serde(default)]
        table_cell: Patch<crate::TableCell>,
        #[serde(default)]
        chevron: Patch<crate::Chevron>,
        #[serde(default)]
        focus_entry: Patch<u32>,
    }

    impl From<super::MapOnly<Wire>> for PropsPatch {
        fn from(super::MapOnly(wire): super::MapOnly<Wire>) -> Self {
            let image = super::ImagePatch {
                source: wire.source,
                resize_mode: wire.resize_mode,
                load_start: wire.load_start,
                load: wire.load,
                error: wire.error,
            };
            let stepper = crate::StepperPatch {
                date: wire.date,
                wraps: wire.wraps,
                autorepeat: wire.autorepeat,
            };
            let mut slider = crate::SliderPatch {
                stepper: (!stepper.is_keep()).then(|| Box::new(stepper)),
                min: wire.min.map_number(),
                max: wire.max.map_number(),
                step: wire.step.map_number(),
                disabled: wire.disabled,
                value_change: wire.value_change,
                slide: wire.slide,
                track_color: wire.track_color,
                fill_color: wire.fill_color,
                thumb_color: wire.thumb_color,
                ..crate::SliderPatch::default()
            };
            let default_value = match wire.default_value {
                Patch::Keep => Patch::Keep,
                Patch::Reset => Patch::Reset,
                Patch::Set(crate::slider::DefaultValue::Text(text)) => Patch::Set(text),
                Patch::Set(crate::slider::DefaultValue::Number(number)) => {
                    slider.default_value = Patch::Set(number.0);
                    Patch::Keep
                }
            };
            let value = match wire.value {
                Patch::Keep => Patch::Keep,
                Patch::Reset => Patch::Reset,
                Patch::Set(crate::slider::DefaultValue::Text(text)) => Patch::Set(text),
                Patch::Set(crate::slider::DefaultValue::Number(number)) => {
                    slider.value = Patch::Set(number.0);
                    Patch::Keep
                }
            };
            let input = TextInputPatch {
                default_value,
                placeholder: wire.placeholder,
                editable: wire.editable,
                max_length_utf16: wire.max_length_utf16,
                value,
                change_text: wire.change_text,
                submit: wire.submit,
                multiline: wire.multiline,
                combobox: wire.combobox,
            };
            Self {
                slider: (!slider.is_keep()).then(|| Box::new(slider)),
                animating: wire.animating,
                // Patches without input fields, nearly all of them, allocate nothing.
                input: (!input.is_keep()).then(|| Box::new(input)),
                image: (!image.is_keep()).then(|| Box::new(image)),
                style: wire.style,
                hover_style: wire.hover_style,
                focus_style: wire.focus_style,
                pressed_style: wire.pressed_style,
                press: wire.press,
                context_menu: wire.context_menu,
                selectable: wire.selectable,
                focusable: wire.focusable,
                hidden: wire.hidden,
                scroll: wire.scroll,
                list: match wire.list {
                    Patch::Keep => None,
                    Patch::Reset => Some(Box::new(Patch::Reset)),
                    Patch::Set(config) => Some(Box::new(Patch::Set(*config))),
                },
                accessibility: (wire.accessibility != Patch::Keep)
                    .then(|| Box::new(wire.accessibility)),
                // Explicit keep normalises to absence, as `list` does.
                view: super::ViewPatch {
                    focus_group: wire.focus_group,
                    layer: (wire.layer != Patch::Keep).then(|| Box::new(wire.layer)),
                    drop: wire.drop,
                    window_drag: wire.window_drag,
                    drop_style: wire.drop_style,
                    selected_style: wire.selected_style,
                    inactive_style: wire.inactive_style,
                    number_of_lines: wire.number_of_lines,
                    ellipsize_mode: wire.ellipsize_mode,
                    split: wire.split,
                    split_pane: wire.split_pane,
                    outline_row: wire.outline_row,
                    table: wire.table,
                    table_cell: wire.table_cell,
                    chevron: wire.chevron,
                    focus_entry: wire.focus_entry,
                }
                .into(),
            }
        }
    }

    impl From<PropsPatch> for Wire {
        fn from(patch: PropsPatch) -> Self {
            let mut slider = patch.slider.map(|slider| *slider).unwrap_or_default();
            let stepper = slider
                .stepper
                .take()
                .map(|stepper| *stepper)
                .unwrap_or_default();
            let image = patch.image.map(|image| *image).unwrap_or_default();
            let input = patch.input.map(|input| *input).unwrap_or_default();
            Self {
                date: stepper.date,
                wraps: stepper.wraps,
                autorepeat: stepper.autorepeat,
                min: slider.min.into_number(),
                max: slider.max.into_number(),
                step: slider.step.into_number(),
                disabled: slider.disabled,
                value_change: slider.value_change,
                slide: slider.slide,
                track_color: slider.track_color,
                fill_color: slider.fill_color,
                thumb_color: slider.thumb_color,
                animating: patch.animating,
                source: image.source,
                resize_mode: image.resize_mode,
                load_start: image.load_start,
                load: image.load,
                error: image.error,
                default_value: match slider.default_value {
                    Patch::Set(value) => Patch::Set(crate::slider::DefaultValue::Number(
                        crate::slider::SliderNumber(value),
                    )),
                    Patch::Reset => Patch::Reset,
                    Patch::Keep => match input.default_value {
                        Patch::Keep => Patch::Keep,
                        Patch::Reset => Patch::Reset,
                        Patch::Set(text) => Patch::Set(crate::slider::DefaultValue::Text(text)),
                    },
                },
                placeholder: input.placeholder,
                editable: input.editable,
                max_length_utf16: input.max_length_utf16,
                value: match slider.value {
                    Patch::Reset => Patch::Reset,
                    Patch::Set(value) => Patch::Set(crate::slider::DefaultValue::Number(
                        crate::slider::SliderNumber(value),
                    )),
                    Patch::Keep => match input.value {
                        Patch::Keep => Patch::Keep,
                        Patch::Reset => Patch::Reset,
                        Patch::Set(text) => Patch::Set(crate::slider::DefaultValue::Text(text)),
                    },
                },
                change_text: input.change_text,
                submit: input.submit,
                multiline: input.multiline,
                combobox: input.combobox,
                style: patch.style,
                hover_style: patch.hover_style,
                focus_style: patch.focus_style,
                pressed_style: patch.pressed_style,
                press: patch.press,
                context_menu: patch.context_menu,
                selectable: patch.selectable,
                focusable: patch.focusable,
                hidden: patch.hidden,
                scroll: patch.scroll,
                list: match patch.list.map(|update| *update).unwrap_or_default() {
                    Patch::Keep => Patch::Keep,
                    Patch::Reset => Patch::Reset,
                    Patch::Set(config) => Patch::Set(Box::new(config)),
                },
                accessibility: patch
                    .accessibility
                    .map(|accessibility| *accessibility)
                    .unwrap_or_default(),
                focus_group: patch.view.focus_group.clone(),
                layer: patch
                    .view
                    .layer
                    .clone()
                    .map(|layer| *layer)
                    .unwrap_or_default(),
                drop: patch.view.drop.clone(),
                window_drag: patch.view.window_drag.clone(),
                drop_style: patch.view.drop_style.clone(),
                selected_style: patch.view.selected_style.clone(),
                inactive_style: patch.view.inactive_style.clone(),
                number_of_lines: patch.view.number_of_lines.clone(),
                ellipsize_mode: patch.view.ellipsize_mode.clone(),
                split: patch.view.split.clone(),
                split_pane: patch.view.split_pane.clone(),
                outline_row: patch.view.outline_row.clone(),
                table: patch.view.table.clone(),
                table_cell: patch.view.table_cell.clone(),
                chevron: patch.view.chevron.clone(),
                focus_entry: patch.view.focus_entry.clone(),
            }
        }
    }
}

#[cfg(feature = "serde")]
mod input_props {
    use super::{Combobox, Props, TextInputProps};
    use crate::Overlay;

    #[derive(serde::Serialize, serde::Deserialize)]
    #[serde(deny_unknown_fields)]
    // Subscription, visibility and editability flags are independent wire fields.
    #[allow(clippy::struct_excessive_bools)]
    pub(super) struct Wire {
        #[serde(default)]
        style: crate::StyleStorage,
        #[serde(default)]
        hover_style: Overlay,
        #[serde(default)]
        focus_style: Overlay,
        #[serde(default)]
        pressed_style: Overlay,
        #[serde(default, skip_serializing_if = "Overlay::is_empty")]
        inactive_style: Overlay,
        #[serde(default)]
        press: bool,
        #[serde(default = "enabled")]
        focusable: bool,
        #[serde(default)]
        hidden: bool,
        #[serde(default)]
        default_value: String,
        #[serde(default)]
        placeholder: String,
        #[serde(default = "enabled")]
        editable: bool,
        #[serde(
            default,
            skip_serializing_if = "Option::is_none",
            deserialize_with = "present"
        )]
        max_length_utf16: Option<usize>,
        #[serde(
            default,
            skip_serializing_if = "Option::is_none",
            deserialize_with = "present"
        )]
        value: Option<String>,
        #[serde(default)]
        change_text: bool,
        #[serde(default)]
        submit: bool,
        #[serde(
            default,
            skip_serializing_if = "Option::is_none",
            deserialize_with = "present"
        )]
        multiline: Option<crate::Multiline>,
        #[serde(
            default,
            skip_serializing_if = "Option::is_none",
            deserialize_with = "present"
        )]
        combobox: Option<Box<Combobox>>,
        #[serde(
            default,
            skip_serializing_if = "Option::is_none",
            deserialize_with = "crate::accessibility::decode_declaration"
        )]
        accessibility: Option<Box<crate::Accessibility>>,
    }

    fn enabled() -> bool {
        true
    }

    fn present<'de, D: serde::Deserializer<'de>, T: serde::Deserialize<'de>>(
        deserializer: D,
    ) -> Result<Option<T>, D::Error> {
        T::deserialize(deserializer).map(Some)
    }

    impl From<super::MapOnly<Wire>> for TextInputProps {
        fn from(super::MapOnly(wire): super::MapOnly<Wire>) -> Self {
            Self {
                props: Props {
                    style: wire.style,
                    hover_style: wire.hover_style,
                    focus_style: wire.focus_style,
                    pressed_style: wire.pressed_style,
                    press: wire.press,
                    focusable: wire.focusable,
                    hidden: wire.hidden,
                    accessibility: wire.accessibility,
                    view: super::ViewDeclarations {
                        inactive_style: wire.inactive_style,
                        ..super::ViewDeclarations::default()
                    }
                    .into(),
                    ..Props::default()
                },
                default_value: wire.default_value,
                placeholder: wire.placeholder,
                editable: wire.editable,
                max_length_utf16: wire.max_length_utf16,
                value: wire.value,
                change_text: wire.change_text,
                submit: wire.submit,
                multiline: wire.multiline,
                combobox: wire.combobox,
            }
        }
    }

    impl From<TextInputProps> for Wire {
        fn from(input: TextInputProps) -> Self {
            Self {
                style: input.props.style,
                hover_style: input.props.hover_style,
                focus_style: input.props.focus_style,
                inactive_style: input.props.view.inactive_style.clone(),
                pressed_style: input.props.pressed_style,
                press: input.props.press,
                focusable: input.props.focusable,
                hidden: input.props.hidden,
                default_value: input.default_value,
                placeholder: input.placeholder,
                editable: input.editable,
                max_length_utf16: input.max_length_utf16,
                value: input.value,
                change_text: input.change_text,
                submit: input.submit,
                multiline: input.multiline,
                combobox: input.combobox,
                accessibility: input.props.accessibility,
            }
        }
    }
}

/// Maximum source path length; mirrors the bounded asset loader.
pub const MAX_IMAGE_PATH_BYTES: usize = 4096;
/// Longest JPEG header plus padded base64 for eight mebibytes.
pub const MAX_IMAGE_DATA_BYTES: usize =
    "data:image/jpeg;base64,".len() + (8 * 1024 * 1024usize).div_ceil(3) * 4;
/// Source bytes carried by creates and replacements in one batch.
pub const MAX_BATCH_IMAGE_BYTES: usize = 32 * 1024 * 1024;
/// Source bytes retained by all image nodes, including detached nodes.
pub const MAX_TOTAL_IMAGE_BYTES: usize = 64 * 1024 * 1024;

/// Exact source authority declaration; roots are native configuration.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(
    feature = "serde",
    serde(rename_all = "snake_case", deny_unknown_fields)
)]
pub enum ImageSource {
    /// Opaque session-scoped native dropped-file handle; never a path.
    Dropped(DroppedFileHandle),
    /// Relative path under the bundle asset root.
    Bundle(#[cfg_attr(feature = "serde", serde(deserialize_with = "decode_image_path"))] String),
    /// Relative path under the optional native file grant.
    File(#[cfg_attr(feature = "serde", serde(deserialize_with = "decode_image_path"))] String),
    /// Bounded data URI; content validation belongs to the later loader stage.
    Data(#[cfg_attr(feature = "serde", serde(deserialize_with = "decode_image_data"))] String),
}

impl ImageSource {
    /// Returns source-string bytes without resolving or reading them; opaque dropped
    /// handles have no string bytes and return an empty string.
    #[must_use]
    pub fn as_str(&self) -> &str {
        match self {
            Self::Bundle(value) | Self::File(value) | Self::Data(value) => value,
            Self::Dropped(_) => "",
        }
    }

    /// Maximum UTF-8 bytes allowed for this source variant.
    #[must_use]
    pub const fn byte_limit(&self) -> usize {
        match self {
            Self::Data(_) => MAX_IMAGE_DATA_BYTES,
            _ => MAX_IMAGE_PATH_BYTES,
        }
    }
}

/// Source and safe-integer request identity are replaced together.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(deny_unknown_fields))]
pub struct ImageRequest {
    /// Request identity, independent of the node identity space.
    pub request: ImageRequestId,
    /// Exact one-key source union.
    pub value: ImageSource,
}

/// Geometry for the later pixel painting stage.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "snake_case"))]
pub enum ResizeMode {
    /// Uniform minimum scale, centered; may upscale.
    #[default]
    Contain,
    /// Uniform maximum scale, centered and clipped.
    Cover,
    /// Nonuniform scale to fill both axes.
    Stretch,
    /// Center with uniform scale down only.
    Center,
}

/// Image declaration; no file access or decode occurs during application.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(
    feature = "serde",
    serde(from = "MapOnly<image_props::Wire>", into = "image_props::Wire")
)]
pub struct ImageProps {
    /// Common style, input and visibility properties; padding is rejected.
    pub props: Props,
    /// Required source and request identity. Shared so subscription-only patches
    /// cannot duplicate megabytes of unchanged data in the rollback journal.
    pub source: std::sync::Arc<ImageRequest>,
    /// Geometry, default contain.
    pub resize_mode: ResizeMode,
    /// Lifecycle subscription flags, independent of one another.
    pub load_start: bool,
    /// Interest in successful image metadata.
    pub load: bool,
    /// Interest in typed loading errors.
    pub error: bool,
}

/// Image-only patch group; source reset is an application error.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ImagePatch {
    /// Replace source and request together; reset is invalid.
    pub source: Patch<ImageRequest>,
    /// Keep, reset or replace geometry.
    pub resize_mode: Patch<ResizeMode>,
    /// Keep, reset or replace load-start interest.
    pub load_start: Patch<bool>,
    /// Keep, reset or replace load interest.
    pub load: Patch<bool>,
    /// Keep, reset or replace error interest.
    pub error: Patch<bool>,
}

impl ImagePatch {
    /// Whether the patch changes no image-only field.
    #[must_use]
    pub fn is_keep(&self) -> bool {
        *self == Self::default()
    }
}

#[cfg(feature = "serde")]
mod image_props {
    use super::{ImageProps, ImageRequest, Props, ResizeMode};

    use crate::Overlay;

    #[derive(serde::Serialize, serde::Deserialize)]
    #[serde(deny_unknown_fields)]
    // Independent native event interests and common state flags.
    #[allow(clippy::struct_excessive_bools)]
    pub(super) struct Wire {
        #[serde(deserialize_with = "super::map_only")]
        source: ImageRequest,
        #[serde(default)]
        resize_mode: ResizeMode,
        #[serde(default)]
        load_start: bool,
        #[serde(default)]
        load: bool,
        #[serde(default)]
        error: bool,
        #[serde(default)]
        style: crate::StyleStorage,
        #[serde(default)]
        hover_style: Overlay,
        #[serde(default)]
        pressed_style: Overlay,
        #[serde(default)]
        focus_style: Overlay,
        #[serde(default, skip_serializing_if = "Overlay::is_empty")]
        inactive_style: Overlay,
        #[serde(default)]
        press: bool,
        #[serde(default)]
        focusable: bool,
        #[serde(default)]
        hidden: bool,
        #[serde(
            default,
            skip_serializing_if = "Option::is_none",
            deserialize_with = "crate::accessibility::decode_declaration"
        )]
        accessibility: Option<Box<crate::Accessibility>>,
    }

    impl From<super::MapOnly<Wire>> for ImageProps {
        fn from(super::MapOnly(wire): super::MapOnly<Wire>) -> Self {
            Self {
                source: std::sync::Arc::new(wire.source),
                resize_mode: wire.resize_mode,
                load_start: wire.load_start,
                load: wire.load,
                error: wire.error,
                props: Props {
                    style: wire.style,
                    hover_style: wire.hover_style,
                    pressed_style: wire.pressed_style,
                    focus_style: wire.focus_style,
                    press: wire.press,
                    focusable: wire.focusable,
                    hidden: wire.hidden,
                    accessibility: wire.accessibility,
                    view: super::ViewDeclarations {
                        inactive_style: wire.inactive_style,
                        ..super::ViewDeclarations::default()
                    }
                    .into(),
                    ..Props::default()
                },
            }
        }
    }

    impl From<ImageProps> for Wire {
        fn from(image: ImageProps) -> Self {
            Self {
                source: std::sync::Arc::unwrap_or_clone(image.source),
                resize_mode: image.resize_mode,
                load_start: image.load_start,
                load: image.load,
                error: image.error,
                style: image.props.style,
                hover_style: image.props.hover_style,
                pressed_style: image.props.pressed_style,
                inactive_style: image.props.view.inactive_style.clone(),
                focus_style: image.props.focus_style,
                press: image.props.press,
                focusable: image.props.focusable,
                hidden: image.props.hidden,
                accessibility: image.props.accessibility,
            }
        }
    }
}

/// Closed, sanitized image failure catalogue.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "snake_case"))]
pub enum ImageErrorCode {
    /// Native authority denied access.
    Denied,
    /// Source does not exist.
    NotFound,
    /// Source or dimensions exceed limits.
    TooLarge,
    /// Format is outside the allowlist.
    UnsupportedFormat,
    /// Malformed image data.
    Decode,
    /// Native admission budget exhausted.
    ResourceLimit,
}

/// Pixel dimension bounded to the loader's inclusive 1..4096 range.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(try_from = "u32", into = "u32"))]
pub struct ImageDimension(u32);

impl TryFrom<u32> for ImageDimension {
    type Error = crate::ValueError;
    fn try_from(value: u32) -> Result<Self, Self::Error> {
        if (1..=4096).contains(&value) {
            Ok(Self(value))
        } else {
            Err(crate::ValueError::ImageDimension)
        }
    }
}

impl From<ImageDimension> for u32 {
    fn from(value: ImageDimension) -> Self {
        value.0
    }
}

#[cfg(feature = "serde")]
fn decode_image_path<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<String, D::Error> {
    decode_image_string::<D, MAX_IMAGE_PATH_BYTES>(deserializer)
}

#[cfg(feature = "serde")]
fn decode_image_data<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<String, D::Error> {
    decode_image_string::<D, MAX_IMAGE_DATA_BYTES>(deserializer)
}

#[cfg(feature = "serde")]
fn decode_image_string<'de, D: serde::Deserializer<'de>, const LIMIT: usize>(
    deserializer: D,
) -> Result<String, D::Error> {
    struct Bounded<const CAP: usize>;
    impl<const CAP: usize> serde::de::Visitor<'_> for Bounded<CAP> {
        type Value = String;
        fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            formatter.write_str("a bounded image source string")
        }
        fn visit_str<E: serde::de::Error>(self, value: &str) -> Result<String, E> {
            if value.len() > CAP {
                return Err(E::custom("image source exceeds byte limit"));
            }
            Ok(value.to_owned())
        }
    }
    deserializer.deserialize_str(Bounded::<LIMIT>)
}

/// Safe-integer identity of an image request, separate from the tree node space.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(try_from = "u64", into = "u64"))]
pub struct ImageRequestId(u64);

impl ImageRequestId {
    /// Validates a request identity without reserving any node identity.
    ///
    /// # Errors
    /// Rejects values above the largest JavaScript safe integer.
    pub fn new(value: u64) -> Result<Self, ValueError> {
        if value > crate::MAX_ID {
            return Err(ValueError::IdentityRange {
                value,
                maximum: crate::MAX_ID,
            });
        }
        Ok(Self(value))
    }

    /// Returns the exact wire integer.
    #[must_use]
    pub const fn get(self) -> u64 {
        self.0
    }
}

impl TryFrom<u64> for ImageRequestId {
    type Error = ValueError;
    fn try_from(value: u64) -> Result<Self, Self::Error> {
        Self::new(value)
    }
}

impl From<ImageRequestId> for u64 {
    fn from(value: ImageRequestId) -> Self {
        value.0
    }
}

/// Activity indicator declaration; animation stays entirely on the native thread.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(
    feature = "serde",
    serde(
        from = "MapOnly<indicator_props::Wire>",
        into = "indicator_props::Wire"
    )
)]
pub struct ActivityIndicatorProps {
    /// Common properties; scroll and list are invalid for this leaf.
    pub props: Props,
    /// Whether the native arc runs; defaults to true and resets to true.
    pub animating: bool,
}

impl ActivityIndicatorProps {
    /// Arc colour when neither the style nor an active overlay declares one.
    pub const DEFAULT_COLOR: crate::Color = crate::Color {
        r: 153,
        g: 153,
        b: 153,
        a: 255,
    };

    /// Base arc colour, with the native gray default; ancestor text colour is ignored.
    /// Renderers resolve state overlays before applying this same fallback.
    #[must_use]
    pub fn color(&self) -> crate::Color {
        self.props.style.color.unwrap_or(Self::DEFAULT_COLOR)
    }
}

impl Default for ActivityIndicatorProps {
    fn default() -> Self {
        Self {
            props: Props::default(),
            animating: true,
        }
    }
}

#[cfg(feature = "serde")]
mod indicator_props {
    use super::{ActivityIndicatorProps, Props};

    use crate::Overlay;

    #[derive(serde::Serialize, serde::Deserialize)]
    #[serde(deny_unknown_fields)]
    // Independent animation, visibility and interaction flags.
    #[allow(clippy::struct_excessive_bools)]
    pub(super) struct Wire {
        #[serde(default = "super::indicator_default_true")]
        animating: bool,
        #[serde(default)]
        style: crate::StyleStorage,
        #[serde(default)]
        hover_style: Overlay,
        #[serde(default)]
        pressed_style: Overlay,
        #[serde(default)]
        focus_style: Overlay,
        #[serde(default)]
        press: bool,
        #[serde(default)]
        focusable: bool,
        #[serde(default)]
        hidden: bool,
        #[serde(
            default,
            skip_serializing_if = "Option::is_none",
            deserialize_with = "crate::accessibility::decode_declaration"
        )]
        accessibility: Option<Box<crate::Accessibility>>,
    }

    impl From<super::MapOnly<Wire>> for ActivityIndicatorProps {
        fn from(super::MapOnly(wire): super::MapOnly<Wire>) -> Self {
            Self {
                animating: wire.animating,
                props: Props {
                    style: wire.style,
                    hover_style: wire.hover_style,
                    pressed_style: wire.pressed_style,
                    focus_style: wire.focus_style,
                    press: wire.press,
                    focusable: wire.focusable,
                    hidden: wire.hidden,
                    accessibility: wire.accessibility,
                    ..Props::default()
                },
            }
        }
    }

    impl From<ActivityIndicatorProps> for Wire {
        fn from(indicator: ActivityIndicatorProps) -> Self {
            Self {
                animating: indicator.animating,
                style: indicator.props.style,
                hover_style: indicator.props.hover_style,
                pressed_style: indicator.props.pressed_style,
                focus_style: indicator.props.focus_style,
                press: indicator.props.press,
                focusable: indicator.props.focusable,
                hidden: indicator.props.hidden,
                accessibility: indicator.props.accessibility,
            }
        }
    }
}

#[cfg(feature = "serde")]
fn indicator_default_true() -> bool {
    true
}

/// Validated conditional slider request; numeric bounds hold before application.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(
    feature = "serde",
    serde(try_from = "MapOnly<SliderValueWire>", into = "SliderValueWire")
)]
pub struct SliderValueRequest {
    pub(crate) id: NodeId,
    pub(crate) expected_revision: u64,
    pub(crate) value: f64,
}

impl SliderValueRequest {
    /// Constructs a request with a safe revision and finite bounded value.
    ///
    /// # Errors
    /// Rejects revisions beyond `MAX_ID` and invalid slider numbers.
    pub fn new(id: NodeId, expected_revision: u64, value: f64) -> Result<Self, crate::ValueError> {
        crate::slider::validate_number(value)?;
        if expected_revision > crate::MAX_ID {
            return Err(crate::ValueError::EditRevision {
                value: expected_revision,
                maximum: crate::MAX_ID,
            });
        }
        Ok(Self {
            id,
            expected_revision,
            value,
        })
    }
}

#[cfg(feature = "serde")]
#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct SliderValueWire {
    id: NodeId,
    expected_revision: u64,
    value: f64,
}

#[cfg(feature = "serde")]
impl TryFrom<MapOnly<SliderValueWire>> for SliderValueRequest {
    type Error = crate::ValueError;
    fn try_from(MapOnly(wire): MapOnly<SliderValueWire>) -> Result<Self, Self::Error> {
        Self::new(wire.id, wire.expected_revision, wire.value)
    }
}

#[cfg(feature = "serde")]
impl From<SliderValueRequest> for SliderValueWire {
    fn from(request: SliderValueRequest) -> Self {
        Self {
            id: request.id,
            expected_revision: request.expected_revision,
            value: request.value,
        }
    }
}

/// Validated conditional stepper request; numeric bounds hold before application.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(
    feature = "serde",
    serde(try_from = "MapOnly<StepperValueWire>", into = "StepperValueWire")
)]
pub struct StepperValueRequest {
    pub(crate) id: NodeId,
    pub(crate) expected_revision: u64,
    pub(crate) value: f64,
}

impl StepperValueRequest {
    /// Constructs a request with a safe revision and finite bounded value.
    ///
    /// # Errors
    /// Rejects revisions beyond `MAX_ID` and invalid stepper numbers.
    pub fn new(id: NodeId, expected_revision: u64, value: f64) -> Result<Self, crate::ValueError> {
        crate::slider::validate_number(value)?;
        if expected_revision > crate::MAX_ID {
            return Err(crate::ValueError::EditRevision {
                value: expected_revision,
                maximum: crate::MAX_ID,
            });
        }
        Ok(Self {
            id,
            expected_revision,
            value,
        })
    }
}

#[cfg(feature = "serde")]
#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct StepperValueWire {
    id: NodeId,
    expected_revision: u64,
    value: f64,
}

#[cfg(feature = "serde")]
impl TryFrom<MapOnly<StepperValueWire>> for StepperValueRequest {
    type Error = crate::ValueError;
    fn try_from(MapOnly(wire): MapOnly<StepperValueWire>) -> Result<Self, Self::Error> {
        Self::new(wire.id, wire.expected_revision, wire.value)
    }
}

#[cfg(feature = "serde")]
impl From<StepperValueRequest> for StepperValueWire {
    fn from(request: StepperValueRequest) -> Self {
        Self {
            id: request.id,
            expected_revision: request.expected_revision,
            value: request.value,
        }
    }
}

#[cfg(feature = "serde")]
fn decode_windowed<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<bool, D::Error> {
    if <bool as serde::Deserialize>::deserialize(deserializer)? {
        Ok(true)
    } else {
        Err(serde::de::Error::custom("windowed must be true or absent"))
    }
}

#[cfg(feature = "serde")]
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct BatchWire {
    version: u32,
    #[serde(deserialize_with = "decode_batch_ops")]
    ops: Vec<Op>,
}

#[cfg(feature = "serde")]
impl From<MapOnly<BatchWire>> for Batch {
    fn from(MapOnly(wire): MapOnly<BatchWire>) -> Self {
        Self {
            version: wire.version,
            ops: wire.ops,
        }
    }
}

pub(crate) fn submitted_metadata_entries(op: &Op) -> usize {
    let config = match op {
        Op::Create {
            kind: Kind::View(props),
            ..
        } => props.list.as_deref(),
        Op::Patch { props, .. } => props.list.as_deref().and_then(|patch| match patch {
            Patch::Set(config) => Some(config),
            Patch::Keep | Patch::Reset => None,
        }),
        _ => None,
    };
    config.map_or(0, |config| config.row_metadata.entries().len())
}

#[cfg(feature = "serde")]
fn decode_batch_ops<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Vec<Op>, D::Error> {
    struct Visitor;
    impl<'de> serde::de::Visitor<'de> for Visitor {
        type Value = Vec<Op>;
        fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            formatter.write_str("operations within the submitted metadata budget")
        }
        fn visit_seq<A: serde::de::SeqAccess<'de>>(
            self,
            mut sequence: A,
        ) -> Result<Self::Value, A::Error> {
            let mut ops = Vec::new();
            let mut entries = 0usize;
            // Internally tagged enums also decode a sequence led by the tag.
            while let Some(MapOnly(op)) = sequence.next_element::<MapOnly<Op>>()? {
                entries = entries.saturating_add(submitted_metadata_entries(&op));
                if entries > crate::MAX_BATCH_LIST_METADATA_ENTRIES {
                    return Err(serde::de::Error::custom(crate::ValueError::ListMetadata));
                }
                ops.push(op);
            }
            Ok(ops)
        }
    }
    deserializer.deserialize_seq(Visitor)
}

#[cfg(feature = "serde")]
fn decode_menu<'de, D: serde::Deserializer<'de>>(
    decoder: D,
) -> Result<Option<Box<crate::MenuBar>>, D::Error> {
    let menu: Option<MapOnly<Box<crate::MenuBar>>> = serde::Deserialize::deserialize(decoder)?;
    Ok(menu.map(|MapOnly(menu)| menu))
}

// Keep title required: serde otherwise treats a missing Option field as null.
#[cfg(feature = "serde")]
fn decode_window_title<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<String>, D::Error> {
    serde::Deserialize::deserialize(deserializer)
}

#[cfg(all(test, feature = "serde"))]
mod map_only_tests {
    use serde_json::{Value, json};

    fn entries<'a>(fixture: &'a Value, key: &str) -> Result<&'a Vec<Value>, String> {
        fixture
            .get(key)
            .and_then(Value::as_array)
            .ok_or_else(|| format!("missing fixture {key}"))
    }

    #[test]
    fn struct_shaped_values_require_maps() -> Result<(), Box<dyn std::error::Error>> {
        let fixture: Value = serde_json::from_str(include_str!(
            "../../../fixtures/protocol/struct-map-only.json"
        ))?;
        for step in entries(&fixture, "steps")? {
            let batch = step.get("batch").ok_or("missing fixture batch")?;
            assert!(
                serde_json::from_value::<super::Batch>(batch.clone()).is_err(),
                "accepted array for an object: {batch}"
            );
        }
        for entry in entries(&fixture, "events")? {
            let event = entry.get("event").ok_or("missing fixture event")?;
            assert!(
                serde_json::from_value::<super::Event>(event.clone()).is_err(),
                "accepted array for an object: {event}"
            );
        }

        let window = json!({"width": 1000, "height": 700, "scale": 2, "font_scale": 1});
        let environment = json!({"root": 0, "revision": 0, "color_scheme": "dark", "titlebar": {"style":"standard","height":0,"leading":0}, "locale": crate::Locale::en_us(), "window": window});
        let startup =
            json!({"version": crate::PROTOCOL_VERSION, "roots": [0], "environment": environment});
        serde_json::from_value::<super::Startup>(startup.clone())?;
        serde_json::from_value::<crate::ClipboardRequest>(json!({"root": 0, "op": "get_string"}))?;
        for startup in [
            json!([crate::PROTOCOL_VERSION, [0], environment]),
            json!({"version": crate::PROTOCOL_VERSION, "roots": [0], "environment": [0, 0, "dark", window]}),
            json!({"version": crate::PROTOCOL_VERSION, "roots": [0], "environment": {
                "root": 0, "revision": 0, "color_scheme": "dark", "window": [1000, 700, 2, 1]
            }}),
        ] {
            assert!(
                serde_json::from_value::<super::Startup>(startup.clone()).is_err(),
                "{startup}"
            );
        }
        assert!(
            serde_json::from_value::<crate::ClipboardRequest>(json!(["get_string", 0])).is_err()
        );
        Ok(())
    }

    // Decodes each case with core serde; a valid value must also survive a round trip.
    fn decodes<T>(value: &Value, accept: impl Fn(&T) -> bool) -> bool
    where
        T: serde::de::DeserializeOwned + serde::Serialize + PartialEq + std::fmt::Debug,
    {
        let Ok(decoded) = serde_json::from_value::<T>(value.clone()) else {
            return false;
        };
        let reencoded = serde_json::to_value(&decoded).map(serde_json::from_value::<T>);
        assert!(
            matches!(&reencoded, Ok(Ok(again)) if *again == decoded),
            "round trip of {value}"
        );
        accept(&decoded)
    }

    #[test]
    fn message_roots_require_maps() -> Result<(), Box<dyn std::error::Error>> {
        let fixture: Value = serde_json::from_str(include_str!(
            "../../../fixtures/protocol/root-map-only.json"
        ))?;
        let roots = [crate::NodeId::new(0)?];
        let mut wrong = Vec::new();
        let mut check = |key: &str, accepts: &dyn Fn(&Value) -> bool| -> Result<(), String> {
            for entry in entries(&fixture, key)? {
                let valid = entry
                    .get("valid")
                    .and_then(Value::as_bool)
                    .ok_or("missing fixture valid")?;
                if accepts(&entry["value"]) != valid {
                    wrong.push(format!("{key}: {entry}"));
                }
            }
            Ok(())
        };
        check("acknowledgement_cases", &|value| {
            decodes::<super::Acknowledgement>(value, |_| true)
        })?;
        check("startup_cases", &|value| {
            decodes::<super::Startup>(value, |_| true)
        })?;
        check("environment_cases", &|value| {
            decodes::<crate::EnvironmentSnapshot>(value, |snapshot| {
                snapshot.validate(&roots).is_ok()
            })
        })?;
        check("clipboard_cases", &|value| {
            decodes::<crate::ClipboardRequest>(value, |request| request.validate(&roots).is_ok())
        })?;
        check("linking_cases", &|value| {
            decodes::<crate::LinkRequest>(value, |request| request.validate(&roots).is_ok())
        })?;
        check("reason_cases", &|value| {
            decodes::<crate::Reason>(value, |_| true)
        })?;
        check("apply_error_cases", &|value| {
            decodes::<crate::ApplyError>(value, |_| true)
        })?;
        assert!(
            wrong.is_empty(),
            "wrong decode outcome:\n{}",
            wrong.join("\n")
        );
        Ok(())
    }

    // These types are reached on the decode path only as map content of an internally
    // tagged op or event, but each also decodes on its own and must refuse sequences.
    #[test]
    fn wire_backed_values_require_maps() {
        fn case<T: serde::de::DeserializeOwned>(
            name: &str,
            object: &Value,
            positional: &Value,
            wrong: &mut Vec<String>,
        ) {
            if serde_json::from_value::<T>(object.clone()).is_err() {
                wrong.push(format!("{name} rejected {object}"));
            }
            for array in [positional.clone(), json!([])] {
                if serde_json::from_value::<T>(array.clone()).is_ok() {
                    wrong.push(format!("{name} accepted {array}"));
                }
            }
        }
        let mut wrong = Vec::new();
        case::<super::TextChange>(
            "TextChange",
            &json!({"text": "", "revision": 0, "selection": {"anchor": 0, "head": 0}, "composing": null, "sync": false}),
            &json!(["", 0, {"anchor": 0, "head": 0}, null, false]),
            &mut wrong,
        );
        case::<crate::ValueChange>(
            "ValueChange",
            &json!({"value": 0.5, "revision": 3, "sync": false}),
            &json!([0.5, 3, false]),
            &mut wrong,
        );
        case::<crate::ListRange>(
            "ListRange",
            &json!({"revision": 0, "start": 0, "end": 1, "focus": null, "drag": 16_777_215}),
            &json!([0, 0, 1, null, 16_777_215]),
            &mut wrong,
        );
        case::<super::InputStateRequest>(
            "InputStateRequest",
            &json!({"id": 65536, "expected_revision": 0, "text": "abc"}),
            &json!([65536, 0, "abc"]),
            &mut wrong,
        );
        case::<super::SliderValueRequest>(
            "SliderValueRequest",
            &json!({"id": 65536, "expected_revision": 0, "value": 0.5}),
            &json!([65536, 0, 0.5]),
            &mut wrong,
        );
        case::<crate::ListRowsRequest>(
            "ListRowsRequest",
            &json!({"id": 65536, "revision": 0, "count": 1, "mounted": [{"start": 0, "count": 1}]}),
            &json!([65536, 0, 1, [{"start": 0, "count": 1}]]),
            &mut wrong,
        );
        case::<crate::ListRowMetadata>(
            "ListRowMetadata",
            &json!({"index": 0, "kind": "header", "sticky": true}),
            &json!([0, "header", true]),
            &mut wrong,
        );
        assert!(
            wrong.is_empty(),
            "wrong decode outcome:\n{}",
            wrong.join("\n")
        );
    }

    #[test]
    fn map_only_values_keep_their_set_reset_and_keep_forms()
    -> Result<(), Box<dyn std::error::Error>> {
        let source = json!({"request": 1, "value": {"bundle": "a.png"}});
        for (wire, expected) in [
            (json!({}), super::Patch::Keep),
            (json!({"source": "keep"}), super::Patch::Keep),
            (json!({"source": "reset"}), super::Patch::Reset),
            (
                json!({"source": {"set": source}}),
                super::Patch::Set(serde_json::from_value(source.clone())?),
            ),
        ] {
            let patch: super::PropsPatch = serde_json::from_value(wire.clone())?;
            let image = patch.image.as_deref().map(|image| image.source.clone());
            assert_eq!(image.unwrap_or_default(), expected, "{wire}");
            assert_eq!(
                serde_json::from_value::<super::PropsPatch>(serde_json::to_value(&patch)?)?,
                patch
            );
        }
        let batch = json!({"version": crate::PROTOCOL_VERSION, "ops": [
            {"op": "create", "id": 65536, "kind": {"text": {"style": {}}}},
            {"op": "patch", "id": 65536, "props": {"style": {"set": {}}}},
            {"op": "create", "id": 65537, "kind": {"image": {"source": source}}},
            {"op": "menu_bar", "root": 0, "menu": null},
        ]});
        let decoded: super::Batch = serde_json::from_value(batch)?;
        assert_eq!(
            serde_json::from_value::<super::Batch>(serde_json::to_value(&decoded)?)?,
            decoded
        );
        Ok(())
    }
}
