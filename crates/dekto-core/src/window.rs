//! Windows a bundle opens beside the native startup window (MW-1): the spec an
//! `open_window` op carries, its bounds, the refusal reasons and the report an accepted
//! batch gives for each window that opened or closed.
use crate::{FIRST_NODE_ID, MAX_MAGNITUDE, NodeId};

#[cfg(feature = "serde")]
mod wire;

/// Most windows open at once, the native startup window included (MW-1). An
/// `open_window` that would exceed it fails `limit` with resource `windows`.
pub const MAX_WINDOWS: usize = 16;

/// Largest root identity `open_window` accepts: the last native root identity, one below
/// [`FIRST_NODE_ID`]. Window roots are 1..=`MAX_WINDOW_ROOT`, strictly increasing over a
/// session and never reused.
pub const MAX_WINDOW_ROOT: u64 = FIRST_NODE_ID - 1;

/// Shortest transparent titlebar, in points.
pub const MIN_TRANSPARENT_TITLEBAR: f64 = 28.0;

/// Tallest transparent titlebar, in points.
pub const MAX_TRANSPARENT_TITLEBAR: f64 = 96.0;

/// Height of a transparent titlebar that declares none, in points.
pub const DEFAULT_TRANSPARENT_TITLEBAR: f64 = 52.0;

/// A window spec value outside its bounds. Decoders add the field path.
#[derive(Debug, Clone, Copy, PartialEq, thiserror::Error)]
pub enum WindowSpecError {
    /// A size or minimum size is not finite, not positive or above `MAX_MAGNITUDE`.
    #[error("{value} must be finite points above 0 and at most 16777216")]
    Extent {
        /// Rejected points.
        value: f64,
    },
    /// A transparent titlebar height is not finite or outside 28..=96 points.
    #[error("{value} must be finite points in 28..=96")]
    TitlebarHeight {
        /// Rejected points.
        value: f64,
    },
}

/// A window width or height in points: finite, above zero and at most `MAX_MAGNITUDE`.
#[derive(Debug, Clone, Copy, PartialEq, PartialOrd)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(try_from = "f64", into = "f64"))]
pub struct WindowExtent(f64);

// Construction excludes NaN, so equality is reflexive.
impl Eq for WindowExtent {}

impl WindowExtent {
    /// Checks the value once.
    ///
    /// # Errors
    /// Returns `Extent` for a value that is not finite, not above zero or above
    /// `MAX_MAGNITUDE`.
    pub fn new(value: f64) -> Result<Self, WindowSpecError> {
        if value.is_finite() && value > 0.0 && value <= MAX_MAGNITUDE {
            Ok(Self(value))
        } else {
            Err(WindowSpecError::Extent { value })
        }
    }

    /// The validated points.
    #[must_use]
    pub const fn get(self) -> f64 {
        self.0
    }
}

impl TryFrom<f64> for WindowExtent {
    type Error = WindowSpecError;

    fn try_from(value: f64) -> Result<Self, Self::Error> {
        Self::new(value)
    }
}

impl From<WindowExtent> for f64 {
    fn from(value: WindowExtent) -> Self {
        value.0
    }
}

/// A transparent titlebar's height in points: finite, in
/// `MIN_TRANSPARENT_TITLEBAR..=MAX_TRANSPARENT_TITLEBAR`.
#[derive(Debug, Clone, Copy, PartialEq, PartialOrd)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(try_from = "f64", into = "f64"))]
pub struct TitlebarHeight(f64);

// Construction excludes NaN, so equality is reflexive.
impl Eq for TitlebarHeight {}

impl TitlebarHeight {
    /// Checks the value once.
    ///
    /// # Errors
    /// Returns `TitlebarHeight` for a value that is not finite or is outside 28..=96.
    pub fn new(value: f64) -> Result<Self, WindowSpecError> {
        if (MIN_TRANSPARENT_TITLEBAR..=MAX_TRANSPARENT_TITLEBAR).contains(&value) {
            Ok(Self(value))
        } else {
            Err(WindowSpecError::TitlebarHeight { value })
        }
    }

    /// The validated points.
    #[must_use]
    pub const fn get(self) -> f64 {
        self.0
    }
}

impl TryFrom<f64> for TitlebarHeight {
    type Error = WindowSpecError;

    fn try_from(value: f64) -> Result<Self, Self::Error> {
        Self::new(value)
    }
}

impl From<TitlebarHeight> for f64 {
    fn from(value: TitlebarHeight) -> Self {
        value.0
    }
}

/// A window's titlebar, fixed when it opens. On the wire `"standard"` or
/// `{"transparent":{"height":H}}`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(
    feature = "serde",
    serde(from = "wire::TitlebarWire", into = "wire::TitlebarWire")
)]
pub enum WindowTitlebar {
    /// The system titlebar.
    #[default]
    Standard,
    /// Content runs beneath the native controls, centred in a bar of `height` points.
    Transparent {
        /// Bar height.
        height: TitlebarHeight,
    },
}

/// What a JS-opened window is when it opens; nothing in it changes afterwards. Each field
/// is valid on its own by construction; `Tree::apply` refuses a minimum above the initial
/// size on its axis.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(
    feature = "serde",
    serde(
        from = "crate::protocol::wire::MapOnly<wire::WindowSpecWire>",
        into = "wire::WindowSpecWire"
    )
)]
pub struct WindowSpec {
    /// Initial content width.
    pub width: WindowExtent,
    /// Initial content height.
    pub height: WindowExtent,
    /// Smallest content width; `None` leaves the system minimum.
    pub min_width: Option<WindowExtent>,
    /// Smallest content height; `None` leaves the system minimum.
    pub min_height: Option<WindowExtent>,
    /// Whether the user can resize the window. Wire default `true`.
    pub resizable: bool,
    /// Whether the close button and Close Window ask JS to close it. Wire default `true`.
    pub closable: bool,
    /// The titlebar. Wire default `"standard"`.
    pub titlebar: WindowTitlebar,
}

impl WindowSpec {
    /// A resizable, closable window of the given initial size with a standard titlebar
    /// and no minimum size: every wire default.
    #[must_use]
    pub const fn new(width: WindowExtent, height: WindowExtent) -> Self {
        Self {
            width,
            height,
            min_width: None,
            min_height: None,
            resizable: true,
            closable: true,
            titlebar: WindowTitlebar::Standard,
        }
    }

    /// Whether each declared minimum is at most the initial size on its axis.
    #[must_use]
    pub fn minimum_fits(&self) -> bool {
        self.min_width.is_none_or(|minimum| minimum <= self.width)
            && self.min_height.is_none_or(|minimum| minimum <= self.height)
    }
}

wire_enum! {
    /// Why `open_window` or `close_window` was refused. `Display` writes the wire spelling.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum WindowReason {
        /// A minimum size is above the initial size on its axis.
        Size = "size",
        /// The root was not opened by `open_window`: the startup window or another
        /// native root, which only native closes.
        Native = "native",
        /// The root still has children; a batch empties a window before it closes it.
        NotEmpty = "not_empty",
    }
}

impl std::fmt::Display for WindowReason {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(crate::WireEnum::as_wire(*self))
    }
}

/// A window whose open state an accepted batch changed, reported in op order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WindowChange {
    /// `open_window` registered `root`, and it is still open at batch end.
    Opened {
        /// The new window root.
        root: NodeId,
        /// What the platform window is opened with.
        spec: WindowSpec,
    },
    /// `close_window` closed `root`, which was open before the batch. Its identity is
    /// retired for good.
    Closed {
        /// The closed window root.
        root: NodeId,
    },
}
