//! View-only `chevron` declaration (protocol v50; `double_right` since v58,
//! `inactive_color` since v59, `search` since v69): a native chevron or magnifier mark,
//! drawn by the renderer from a cached template in the declared ink, with an intrinsic size
//! so layout needs no font. It replaces text glyphs that depended on font fallback.
use crate::ColorValue;

#[cfg(feature = "serde")]
mod wire;

wire_enum! {
    /// Which mark a `chevron` View draws; `Down` when the wire omits it.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
    pub enum ChevronDirection {
        /// One chevron pointing down, as `NSComboBox` and a pull-down `NSPopUpButton` draw.
        #[default]
        Down = "down",
        /// A chevron pointing up above one pointing down, as a pop-up `NSPopUpButton` draws.
        UpDown = "up_down",
        /// Two chevrons pointing right, side by side, as `NSToolbar`'s overflow button draws
        /// (protocol v58).
        DoubleRight = "double_right",
        /// A magnifier, its handle to the lower right, as `NSSearchField` draws (protocol
        /// v69). No direction, but a mark drawn the same way, so it shares the declaration.
        Search = "search",
    }
}

/// View-only `chevron` declaration: the View draws `direction`'s mark in `color`,
/// centred in its content box, or in `inactive_color` while its window is not key when
/// one is declared. On the wire `color` is required, `direction` defaults to `down` and
/// `inactive_color` is optional (never `null`); serialization writes the first two and
/// `inactive_color` only when present.
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(
    feature = "serde",
    serde(
        from = "crate::protocol::wire::MapOnly<wire::ChevronWire>",
        into = "wire::ChevronWire"
    )
)]
pub struct Chevron {
    /// The mark drawn.
    pub direction: ChevronDirection,
    /// The mark's ink, which a renderer resolves for its window (HUE-1), multiplied by the
    /// View's inherited opacity.
    pub color: ColorValue,
    /// The ink while the View's window is not key (v59), multiplied by the inherited
    /// opacity like `color`; `None` draws `color` in both states.
    pub inactive_color: Option<ColorValue>,
}
