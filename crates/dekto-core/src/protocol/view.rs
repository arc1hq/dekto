//! Rare View declarations and their patches, stored behind shared copy-on-write storage
//! so that `Props` and `PropsPatch` keep their size.
use super::{EllipsizeMode, FocusGroup, Layer, Patch, Props, PropsPatch};
use crate::Overlay;

#[cfg(feature = "serde")]
use super::wire;

/// Exact file-drop interest. Only `files: true` is accepted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub struct Drop {
    /// File drops are enabled; false is invalid on the wire.
    pub files: bool,
}

/// Rare View and Text declarations, including line limits and selected-row overlays.
/// Empty overlays have their usual canonical form.
#[derive(Debug, Clone, PartialEq, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[expect(clippy::struct_excessive_bools, reason = "independent wire flags")]
pub struct ViewDeclarations {
    /// View-only native drag-region declaration; absence disables it.
    #[cfg_attr(
        feature = "serde",
        serde(
            default,
            skip_serializing_if = "std::ops::Not::not",
            deserialize_with = "wire::decode_true"
        )
    )]
    pub window_drag: bool,
    /// View-only: this View's box is where the system's focus ring goes while it, its
    /// parent (if this cannot take the focus itself) or a focus-group member inside it shows
    /// focus; absence draws none.
    #[cfg_attr(
        feature = "serde",
        serde(
            default,
            skip_serializing_if = "std::ops::Not::not",
            deserialize_with = "wire::decode_true"
        )
    )]
    pub focus_ring: bool,
    /// Text-only line cap, 1 through `MAX_NUMBER_OF_LINES`; absence leaves wrapping
    /// unlimited.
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
            deserialize_with = "wire::decode_layer"
        )
    )]
    pub layer: Option<Box<Layer>>,
    /// Declared file-drop interest; absence disables it.
    #[cfg_attr(
        feature = "serde",
        serde(
            default,
            skip_serializing_if = "Option::is_none",
            deserialize_with = "wire::decode_drop"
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
            deserialize_with = "wire::present"
        )
    )]
    pub split: Option<crate::Split>,
    /// View-only pane declaration, inert unless the parent declares `split`.
    #[cfg_attr(
        feature = "serde",
        serde(
            default,
            skip_serializing_if = "Option::is_none",
            deserialize_with = "wire::present"
        )
    )]
    pub split_pane: Option<crate::SplitPane>,
    /// Mounted View row hierarchy, inert until outline native integration.
    #[cfg_attr(
        feature = "serde",
        serde(
            default,
            skip_serializing_if = "Option::is_none",
            deserialize_with = "wire::present"
        )
    )]
    pub outline_row: Option<crate::OutlineRow>,
    /// View-only table container declaration; the shape rule applies at batch end.
    #[cfg_attr(
        feature = "serde",
        serde(
            default,
            skip_serializing_if = "Option::is_none",
            deserialize_with = "wire::present"
        )
    )]
    pub table: Option<crate::Table>,
    /// View-only body cell declaration, inert unless the View is a body row's child.
    #[cfg_attr(
        feature = "serde",
        serde(
            default,
            skip_serializing_if = "Option::is_none",
            deserialize_with = "wire::present"
        )
    )]
    pub table_cell: Option<crate::TableCell>,
    /// View-only native chevron mark (v50); absence draws none.
    #[cfg_attr(
        feature = "serde",
        serde(
            default,
            skip_serializing_if = "Option::is_none",
            deserialize_with = "wire::present"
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
            deserialize_with = "wire::present"
        )
    )]
    pub focus_entry: Option<u32>,
    /// View-only toolbar overflow role (v58); absence takes no part in overflow.
    #[cfg_attr(
        feature = "serde",
        serde(
            default,
            skip_serializing_if = "Option::is_none",
            deserialize_with = "wire::present"
        )
    )]
    pub toolbar: Option<crate::Toolbar>,
    /// View-only: native keeps the View at its end while its content or viewport changes
    /// (CTL-1). Stored without effect on a View that does not scroll exactly one axis.
    #[cfg_attr(
        feature = "serde",
        serde(default, skip_serializing_if = "std::ops::Not::not")
    )]
    pub stick_to_end: bool,
    /// View-only interest in `at_end_change` events, independent of `stick_to_end`
    /// (CTL-1). Stored without effect on a View that is no list and does not scroll
    /// exactly one axis.
    #[cfg_attr(
        feature = "serde",
        serde(default, skip_serializing_if = "std::ops::Not::not")
    )]
    pub at_end_change: bool,
    /// Interest in `layout_change` events (CTL-1). Valid on View, Text, `TextInput` and
    /// Image; an inline Text stores it without effect.
    #[cfg_attr(
        feature = "serde",
        serde(default, skip_serializing_if = "std::ops::Not::not")
    )]
    pub layout_change: bool,
    /// View-only: the scope's default button (HUE-1). Enter that nothing with a better
    /// claim takes presses the first such View that has `press`, in the topmost blocking
    /// layer or else in the window outside its layers. When only such Views without `press`
    /// are shown there, as a disabled button is, Enter does not press the focused node.
    #[cfg_attr(
        feature = "serde",
        serde(default, skip_serializing_if = "std::ops::Not::not")
    )]
    pub default_action: bool,
}

/// Rare replacement patches, including the View/Text selected-row overlay.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ViewPatch {
    /// Keep, reset or enable the View-only drag-region declaration.
    pub window_drag: Patch<bool>,
    /// Keep, reset or enable the View-only focus-ring declaration.
    pub focus_ring: Patch<bool>,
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
    /// Keep, remove or replace the View-only toolbar overflow role (v58).
    pub toolbar: Patch<crate::Toolbar>,
    /// Keep, reset or replace the View-only stick-to-end declaration (CTL-1).
    pub stick_to_end: Patch<bool>,
    /// Keep, reset or replace the View-only interest in `at_end_change` (CTL-1).
    pub at_end_change: Patch<bool>,
    /// Keep, reset or replace the interest in `layout_change` (CTL-1). Valid on View,
    /// Text, `TextInput` and Image.
    pub layout_change: Patch<bool>,
    /// Keep, reset or replace the View-only default-button declaration (HUE-1).
    pub default_action: Patch<bool>,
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

    /// Whether this View's box carries the system's focus ring; only a View declares it.
    #[must_use]
    pub fn focus_ring(&self) -> bool {
        self.view.focus_ring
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
