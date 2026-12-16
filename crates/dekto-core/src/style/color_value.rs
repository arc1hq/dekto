//! A colour as JS declares it: one colour, a pair the window's appearance chooses
//! from, or the name of a colour the system defines (HUE-1).
use super::Color;

#[cfg(feature = "serde")]
mod wire;

wire_enum! {
    /// A colour macOS defines, by its role. Its value is the platform's and belongs to one
    /// window: it follows the appearance, the accent colour and Increase Contrast, so only
    /// a renderer can resolve it.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum SystemColor {
        /// `NSColor.labelColor`: text, and what text with no colour draws in.
        Label = "label",
        /// `NSColor.secondaryLabelColor`: text of less importance, as a subtitle.
        SecondaryLabel = "secondary_label",
        /// `NSColor.tertiaryLabelColor`: text of still less importance.
        TertiaryLabel = "tertiary_label",
        /// `NSColor.placeholderTextColor`: the hint in an empty field.
        Placeholder = "placeholder",
        /// `NSColor.linkColor`.
        Link = "link",
        /// `NSColor.separatorColor`: a line between two parts of one content.
        Separator = "separator",
        /// `NSColor.windowBackgroundColor`, which a window fills itself with.
        WindowBackground = "window_background",
        /// `NSColor.controlBackgroundColor`: behind a list or a table.
        ControlBackground = "control_background",
        /// `NSColor.textBackgroundColor`: behind text that can be edited.
        TextBackground = "text_background",
        /// `NSColor.secondarySystemFillColor`, a translucent grey: a push button's face.
        Fill = "fill",
        /// `NSColor.controlAccentColor`, which the person chooses in System Settings.
        Accent = "accent",
        /// The accent under 10% of black in Light and of white in Dark: a held accent button.
        AccentPressed = "accent_pressed",
        /// `NSColor.selectedContentBackgroundColor`: behind a selected row in the list that
        /// takes keys.
        Selection = "selection",
        /// `NSColor.alternateSelectedControlTextColor`: text on `Selection`.
        SelectedLabel = "selected_label",
        /// `NSColor.systemRedColor`: an action that destroys something.
        Destructive = "destructive",
        /// The system red under the same: a held red button.
        DestructivePressed = "destructive_pressed",
        /// `NSColor.keyboardFocusIndicatorColor`: the ring of the control that takes keys.
        FocusRing = "focus_ring",
    }
}

/// A declared colour that a renderer resolves for one window: a style's, a slider's parts,
/// a split's dividers and a chevron's ink. Paint that nothing about a window changes (a
/// shadow) is a [`Color`] instead, so a signature says whether a colour still has to be
/// resolved.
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
    /// What the system draws for this role in the window: its name on the wire.
    System(SystemColor),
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

impl From<SystemColor> for ColorValue {
    fn from(name: SystemColor) -> Self {
        Self::System(name)
    }
}
