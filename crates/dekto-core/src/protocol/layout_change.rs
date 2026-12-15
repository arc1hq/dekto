//! The frame a `layout_change` event reports (CTL-1).

/// A laid-out element's border box in logical points, relative to its parent's border
/// box, as the latest `layout_change` event reports it. Every number is finite with
/// magnitude at most 2^24 and neither size is negative, because the field types admit
/// nothing else.
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(deny_unknown_fields))]
pub struct LayoutChange {
    /// Horizontal distance from the parent's left edge.
    pub x: crate::Finite,
    /// Vertical distance from the parent's top edge.
    pub y: crate::Finite,
    /// Border-box width.
    pub width: crate::NonNegative,
    /// Border-box height.
    pub height: crate::NonNegative,
}

// The field types exclude NaN, so equality is reflexive.
impl Eq for LayoutChange {}
