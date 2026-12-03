use crate::MAX_ID;

/// Maximum magnitude of every numeric style input (2^24).
pub const MAX_MAGNITUDE: f64 = 16_777_216.0;

/// Typed construction constraints; decoders add paths at their own boundary.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum ValueError {
    /// Invalid outline level or expanded leaf.
    #[error("invalid outline row")]
    OutlineRow,
    /// Invalid disclosure revision or index.
    #[error("invalid disclosure intent")]
    Disclosure,
    /// Invalid native windowed range request.
    #[error("invalid list range request")]
    ListRange,
    /// Invalid windowed rows wire shape or bound.
    #[error("invalid list rows declaration")]
    ListRows,
    /// Invalid canonical selection shape or bound.
    #[error("invalid list selection")]
    ListSelection,
    /// Invalid sparse list metadata.
    #[error("invalid list metadata")]
    ListMetadata,
    /// A transition duration must be whole milliseconds in the supported range.
    #[error("transition_duration: {value} must be an integer in 0..={max}", max = MAX_TRANSITION_DURATION_MS)]
    TransitionDuration {
        /// Rejected milliseconds.
        value: f64,
    },
    /// Pixel dimensions must fit the loader limits.
    #[error("image dimension must be in 1..4096")]
    ImageDimension,
    /// Invalid list measurement, with the field and its full constraint.
    #[error("{field}: {value} must be {constraint}")]
    ListNumber {
        /// Wire field name.
        field: &'static str,
        /// Required numeric constraint.
        constraint: &'static str,
        /// Rejected input.
        value: f64,
    },
    /// Nonfinite floating-point input.
    #[error("{value} must be finite")]
    NonFinite {
        /// Rejected primitive.
        value: f64,
    },
    /// Finite value below a lower bound.
    #[error("{value} must be at least {minimum}")]
    BelowMinimum {
        /// Rejected primitive.
        value: f64,
        /// Inclusive lower bound.
        minimum: f64,
    },
    /// Finite value outside inclusive bounds.
    #[error("{value} must be in {minimum}..={maximum}")]
    OutOfRange {
        /// Rejected primitive.
        value: f64,
        /// Inclusive lower bound.
        minimum: f64,
        /// Inclusive upper bound.
        maximum: f64,
    },
    /// Identity exceeds the exact JavaScript integer range.
    #[error("identity {value} exceeds {maximum}")]
    IdentityRange {
        /// Rejected primitive.
        value: u64,
        /// Inclusive upper bound.
        maximum: u64,
    },
    /// Finite style input exceeds the supported magnitude.
    #[error("magnitude of {value} exceeds {bound}")]
    Magnitude {
        /// Rejected primitive.
        value: f64,
        /// Inclusive magnitude bound.
        bound: f64,
    },
    /// Event priority contradicts its kind.
    #[error("priority contradicts event kind")]
    EventPriority,
    /// Key strings must contain one through 32 UTF-8 bytes.
    #[error("key length {bytes} must be in 1..=32 UTF-8 bytes")]
    KeyLength {
        /// Rejected byte length.
        bytes: usize,
    },
    /// An accessibility label or hint exceeds `MAX_ACCESSIBILITY_TEXT_BYTES`.
    #[error(
        "accessibility text length {bytes} exceeds {} UTF-8 bytes",
        crate::MAX_ACCESSIBILITY_TEXT_BYTES
    )]
    AccessibilityTextLength {
        /// Rejected byte length.
        bytes: usize,
    },
    /// Event text exceeds `MAX_TEXT_BYTES`.
    #[error("text length {bytes} exceeds {} UTF-8 bytes", crate::MAX_TEXT_BYTES)]
    TextLength {
        /// Rejected byte length.
        bytes: usize,
    },
    /// Editing revision exceeds the exact JavaScript integer range.
    #[error("revision {value} exceeds {maximum}")]
    EditRevision {
        /// Rejected primitive.
        value: u64,
        /// Inclusive upper bound.
        maximum: u64,
    },
    /// Selection endpoint is past the text's UTF-16 length or splits a surrogate pair.
    #[error("selection offset {offset} is not a UTF-16 scalar boundary of the text")]
    SelectionOffset {
        /// Rejected UTF-16 offset.
        offset: usize,
    },
    /// A `set_input_state` request carries neither text nor a selection.
    #[error("input state request needs text, a selection or both")]
    EmptyInputState,
    /// A `set_split_pane` request carries neither `size` nor `collapsed`.
    #[error("split pane request needs size, collapsed or both")]
    EmptySplitPaneRequest,
    /// A `split_change` snapshot must list `1..=MAX_SPLIT_PANES` panes.
    #[error(
        "split change pane count {count} must be in 1..={}",
        crate::MAX_SPLIT_PANES
    )]
    SplitPanes {
        /// Rejected pane count.
        count: usize,
    },
    /// A `toolbar_overflow` event must list `1..=MAX_TOOLBAR_OVERFLOW_ITEMS` items.
    #[error(
        "toolbar overflow item count {count} must be in 1..={}",
        crate::MAX_TOOLBAR_OVERFLOW_ITEMS
    )]
    ToolbarOverflowItems {
        /// Rejected item count.
        count: usize,
    },
    /// Composing range is reversed, past the text's UTF-16 length or splits a
    /// surrogate pair.
    #[error("composing range {start}..{end} is not an ordered UTF-16 scalar range of the text")]
    ComposingRange {
        /// Rejected start offset.
        start: usize,
        /// Rejected end offset.
        end: usize,
    },
}

macro_rules! scalar {
    ($name:ident, $doc:literal, $valid:expr, $error:expr) => {
        #[doc = $doc]
        #[derive(Debug, Clone, Copy, PartialEq, PartialOrd)]
        #[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
        #[cfg_attr(feature = "serde", serde(try_from = "f64", into = "f64"))]
        pub struct $name(f64);

        impl $name {
            /// Checks finiteness and the scalar constraint once.
            ///
            /// # Errors
            /// Returns the violated constraint with the offending value.
            pub fn new(value: f64) -> Result<Self, ValueError> {
                if !value.is_finite() {
                    return Err(ValueError::NonFinite { value });
                }
                if value.abs() > MAX_MAGNITUDE {
                    return Err(ValueError::Magnitude {
                        value,
                        bound: MAX_MAGNITUDE,
                    });
                }
                if ($valid)(value) {
                    Ok(Self(value))
                } else {
                    Err(($error)(value))
                }
            }

            /// Returns the validated primitive without conversion or allocation.
            #[must_use]
            pub const fn get(self) -> f64 {
                self.0
            }
        }

        impl TryFrom<f64> for $name {
            type Error = ValueError;

            fn try_from(value: f64) -> Result<Self, Self::Error> {
                Self::new(value)
            }
        }

        impl From<$name> for f64 {
            fn from(value: $name) -> Self {
                value.0
            }
        }
    };
}

scalar!(
    Finite,
    "Finite signed logical-point value, including negative margins.",
    |value: f64| value.is_finite(),
    |value| ValueError::NonFinite { value }
);

scalar!(
    NonNegative,
    "Finite nonnegative measurement or flex factor; magnitude at most 2^24.",
    |value: f64| value.is_finite() && value >= 0.0,
    |value| ValueError::BelowMinimum {
        value,
        minimum: 0.0
    }
);

impl NonNegative {
    /// Zero is a valid nonnegative measurement.
    pub const ZERO: Self = Self(0.0);
}

/// Smallest accepted `aspect_ratio` (2^-24): a box at most 2^24 times taller than wide.
pub const MIN_ASPECT_RATIO: f64 = 1.0 / 16_777_216.0;

/// Largest accepted `aspect_ratio` (2^24, `MAX_MAGNITUDE`): a box at most 2^24 times
/// wider than tall.
pub const MAX_ASPECT_RATIO: f64 = 16_777_216.0;

scalar!(
    AspectRatio,
    "Width divided by height, finite in `MIN_ASPECT_RATIO..=MAX_ASPECT_RATIO`, so it is \
     positive and so is its reciprocal.",
    |value: f64| (MIN_ASPECT_RATIO..=MAX_ASPECT_RATIO).contains(&value),
    |value| ValueError::OutOfRange {
        value,
        minimum: MIN_ASPECT_RATIO,
        maximum: MAX_ASPECT_RATIO
    }
);

scalar!(
    Opacity,
    "Finite ancestor-multiplied alpha in the inclusive range 0..=1.",
    |value: f64| value.is_finite() && (0.0..=1.0).contains(&value),
    |value| ValueError::OutOfRange {
        value,
        minimum: 0.0,
        maximum: 1.0
    }
);

/// Largest accepted shadow blur in logical points. A blur paints three radii past the
/// shadow's box, so this bounds how far one shadow's ink can spread.
pub const MAX_SHADOW_BLUR: f64 = 256.0;

/// Largest accepted shadow offset magnitude in logical points, per axis.
pub const MAX_SHADOW_OFFSET: f64 = 1024.0;

scalar!(
    ShadowBlur,
    "Finite shadow blur in logical points, in `0..=MAX_SHADOW_BLUR`.",
    |value: f64| (0.0..=MAX_SHADOW_BLUR).contains(&value),
    |value| ValueError::OutOfRange {
        value,
        minimum: 0.0,
        maximum: MAX_SHADOW_BLUR
    }
);

scalar!(
    ShadowOffset,
    "Finite signed shadow offset along one axis in logical points, in \
     `-MAX_SHADOW_OFFSET..=MAX_SHADOW_OFFSET`.",
    |value: f64| (-MAX_SHADOW_OFFSET..=MAX_SHADOW_OFFSET).contains(&value),
    |value| ValueError::OutOfRange {
        value,
        minimum: -MAX_SHADOW_OFFSET,
        maximum: MAX_SHADOW_OFFSET
    }
);

/// JS-safe identity, never an arena index. Root/JS ranges are checked at allocation
/// because references can legally name either class.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(try_from = "u64", into = "u64"))]
pub struct NodeId(u64);

impl NodeId {
    /// Constructs an exactly representable JS integer.
    ///
    /// # Errors
    /// Rejects values above 2^53-1.
    pub fn new(value: u64) -> Result<Self, ValueError> {
        if value <= MAX_ID {
            Ok(Self(value))
        } else {
            Err(ValueError::IdentityRange {
                value,
                maximum: MAX_ID,
            })
        }
    }

    /// Returns the wire identity, never a storage slot.
    #[must_use]
    pub const fn get(self) -> u64 {
        self.0
    }
}

impl TryFrom<u64> for NodeId {
    type Error = ValueError;
    fn try_from(value: u64) -> Result<Self, Self::Error> {
        Self::new(value)
    }
}

impl From<NodeId> for u64 {
    fn from(value: NodeId) -> Self {
        value.0
    }
}

/// Owned key name containing one through 32 UTF-8 bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(try_from = "String", into = "String"))]
pub struct Key(String);

impl Key {
    /// Validates the UTF-8 byte bound before retaining a key name.
    ///
    /// # Errors
    /// Returns `KeyLength` for an empty name or more than 32 bytes.
    pub fn new(value: String) -> Result<Self, ValueError> {
        if value.is_empty() || value.len() > crate::MAX_KEY_BYTES {
            return Err(ValueError::KeyLength { bytes: value.len() });
        }
        Ok(Self(value))
    }

    /// Returns the validated key name.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl TryFrom<String> for Key {
    type Error = ValueError;
    fn try_from(value: String) -> Result<Self, Self::Error> {
        Self::new(value)
    }
}

impl From<Key> for String {
    fn from(value: Key) -> Self {
        value.0
    }
}

macro_rules! list_scalar {
    ($name:ident, $field:literal, $positive:expr, $constraint:literal) => {
        #[doc = concat!("Validated ", $field, ": ", $constraint, ".")]
        #[derive(Debug, Clone, Copy, PartialEq)]
        #[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
        #[cfg_attr(feature = "serde", serde(try_from = "f64", into = "f64"))]
        pub struct $name(f64);

        impl $name {
            /// Validates the named list field before retaining it.
            ///
            /// # Errors
            /// Returns the field and required constraint for invalid input.
            pub fn new(value: f64) -> Result<Self, ValueError> {
                if value.is_finite()
                    && value <= MAX_MAGNITUDE
                    && if $positive { value > 0.0 } else { value >= 0.0 }
                {
                    Ok(Self(value))
                } else {
                    Err(ValueError::ListNumber {
                        field: $field,
                        constraint: $constraint,
                        value,
                    })
                }
            }

            /// Returns the validated measurement in points.
            #[must_use]
            pub const fn get(self) -> f64 {
                self.0
            }
        }

        impl TryFrom<f64> for $name {
            type Error = ValueError;

            fn try_from(value: f64) -> Result<Self, Self::Error> {
                Self::new(value)
            }
        }

        impl From<$name> for f64 {
            fn from(value: $name) -> Self {
                value.0
            }
        }
    };
}

list_scalar!(
    ItemExtent,
    "item_extent",
    true,
    "finite, greater than 0 and at most 16777216"
);

list_scalar!(
    Overscan,
    "overscan",
    false,
    "finite, at least 0 and at most 16777216"
);

list_scalar!(
    EstimatedItemExtent,
    "estimated_item_extent",
    true,
    "finite, greater than 0 and at most 16777216"
);

/// Longest accepted `transition_duration`, in milliseconds.
pub const MAX_TRANSITION_DURATION_MS: u16 = 10_000;

/// Whole milliseconds in 0..=`MAX_TRANSITION_DURATION_MS`; zero disables transitions.
/// Stored offset by one so optional durations occupy only two bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(try_from = "f64", into = "u16"))]
pub struct TransitionDuration(std::num::NonZeroU16);

impl Default for TransitionDuration {
    fn default() -> Self {
        Self(std::num::NonZeroU16::MIN)
    }
}

impl TransitionDuration {
    /// Validates whole milliseconds before storage.
    ///
    /// # Errors
    /// Rejects nonfinite, fractional or out-of-range durations.
    pub fn new(value: f64) -> Result<Self, ValueError> {
        if !value.is_finite()
            || !(0.0..=f64::from(MAX_TRANSITION_DURATION_MS)).contains(&value)
            || value.fract() != 0.0
        {
            return Err(ValueError::TransitionDuration { value });
        }
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "the range and integer checks above prove this conversion is exact"
        )]
        let milliseconds = value as u16;
        Ok(Self(std::num::NonZeroU16::MIN.saturating_add(milliseconds)))
    }

    /// Returns validated whole milliseconds without allocation.
    #[must_use]
    pub const fn get(self) -> u16 {
        self.0.get() - 1
    }
}

impl TryFrom<f64> for TransitionDuration {
    type Error = ValueError;

    fn try_from(value: f64) -> Result<Self, Self::Error> {
        Self::new(value)
    }
}

impl From<TransitionDuration> for u16 {
    fn from(value: TransitionDuration) -> Self {
        value.get()
    }
}
