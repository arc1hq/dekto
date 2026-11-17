//! View-only `chevron` declaration (protocol v50): a native chevron mark, drawn by the
//! renderer from a cached template in the declared ink, with an intrinsic size so
//! layout needs no font. It replaces text glyphs that depended on font fallback.
use crate::Color;

/// Which mark a `chevron` View draws; `Down` when the wire omits it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "snake_case"))]
pub enum ChevronDirection {
    /// One chevron pointing down, as `NSComboBox` and a pull-down `NSPopUpButton` draw.
    #[default]
    Down,
    /// A chevron pointing up above one pointing down, as a pop-up `NSPopUpButton` draws.
    UpDown,
}

/// View-only `chevron` declaration: the View draws `direction`'s mark in `color`,
/// centred in its content box. On the wire `color` is required and `direction`
/// defaults to `down`; serialization writes both.
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(
    feature = "serde",
    serde(from = "crate::protocol::MapOnly<ChevronWire>", into = "ChevronWire")
)]
pub struct Chevron {
    /// The mark drawn.
    pub direction: ChevronDirection,
    /// The mark's ink, multiplied by the View's inherited opacity.
    pub color: Color,
}

#[cfg(feature = "serde")]
#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct ChevronWire {
    #[serde(default)]
    direction: ChevronDirection,
    color: Color,
}

#[cfg(feature = "serde")]
impl From<crate::protocol::MapOnly<ChevronWire>> for Chevron {
    fn from(crate::protocol::MapOnly(wire): crate::protocol::MapOnly<ChevronWire>) -> Self {
        Self {
            direction: wire.direction,
            color: wire.color,
        }
    }
}

#[cfg(feature = "serde")]
impl From<Chevron> for ChevronWire {
    fn from(chevron: Chevron) -> Self {
        Self {
            direction: chevron.direction,
            color: chevron.color,
        }
    }
}
