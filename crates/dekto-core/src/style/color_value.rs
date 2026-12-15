//! A style colour as JS declares it: one colour, or a pair the window's appearance
//! chooses from (HUE-1).
use super::Color;

#[cfg(feature = "serde")]
mod wire;

/// A declared style colour that a renderer resolves for one window's appearance. Plain
/// paint that no appearance changes (a shadow, a slider's parts) is a [`Color`] instead,
/// so a signature says whether a colour still has to be resolved.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ColorValue {
    /// The same colour in every appearance: four channels on the wire.
    Rgba(Color),
    /// One colour for each appearance: eight channels on the wire, light's four first.
    Pair {
        /// Drawn while the window's effective appearance is light.
        light: Color,
        /// Drawn while it is dark.
        dark: Color,
    },
}

impl From<Color> for ColorValue {
    fn from(color: Color) -> Self {
        Self::Rgba(color)
    }
}

impl From<[u8; 4]> for ColorValue {
    fn from(channels: [u8; 4]) -> Self {
        Self::Rgba(channels.into())
    }
}
