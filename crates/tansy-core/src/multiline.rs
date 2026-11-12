//! Checked multiline input declarations shared by both decoders.

/// Native Enter-key behavior declared once by JS.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "snake_case"))]
pub enum InputEnter {
    /// Enter inserts LF.
    #[default]
    Newline,
    /// Enter submits; native modifier handling may insert LF.
    Submit,
}

/// A multiline configuration with inclusive line bounds in 1..=10,000.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(
    feature = "serde",
    serde(try_from = "crate::protocol::MapOnly<Wire>", into = "Wire")
)]
pub struct Multiline {
    enter: InputEnter,
    min_lines: u16,
    max_lines: Option<u16>,
}

/// Invalid multiline line bounds; rejected during decoding rather than application.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum MultilineError {
    /// A bound is outside 1..=10,000 or the minimum exceeds the maximum.
    #[error("multiline bounds must satisfy 1 <= min_lines <= max_lines <= 10000")]
    Bounds,
}

impl Multiline {
    /// Constructs a declaration with valid, ordered inclusive bounds.
    ///
    /// # Errors
    /// Returns an error for an out-of-range or reversed bound.
    pub fn new(
        enter: InputEnter,
        min_lines: u64,
        max_lines: Option<u64>,
    ) -> Result<Self, MultilineError> {
        if !(1..=10_000).contains(&min_lines)
            || max_lines.is_some_and(|maximum| !(min_lines..=10_000).contains(&maximum))
        {
            return Err(MultilineError::Bounds);
        }
        Ok(Self {
            enter,
            min_lines: u16::try_from(min_lines).map_err(|_| MultilineError::Bounds)?,
            max_lines: max_lines
                .map(u16::try_from)
                .transpose()
                .map_err(|_| MultilineError::Bounds)?,
        })
    }

    /// Returns the declared Enter behavior.
    #[must_use]
    pub const fn enter(self) -> InputEnter {
        self.enter
    }

    /// Returns the inclusive minimum visible line count.
    #[must_use]
    pub const fn min_lines(self) -> u16 {
        self.min_lines
    }

    /// Returns the inclusive maximum visible line count, or no bound.
    #[must_use]
    pub const fn max_lines(self) -> Option<u16> {
        self.max_lines
    }
}

#[cfg(feature = "serde")]
#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Wire {
    #[serde(default)]
    enter: InputEnter,
    #[serde(default = "one")]
    min_lines: u64,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "present"
    )]
    max_lines: Option<u64>,
}

#[cfg(feature = "serde")]
fn one() -> u64 {
    1
}

#[cfg(feature = "serde")]
fn present<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<Option<u64>, D::Error> {
    <u64 as serde::Deserialize>::deserialize(deserializer).map(Some)
}

#[cfg(feature = "serde")]
impl TryFrom<crate::protocol::MapOnly<Wire>> for Multiline {
    type Error = MultilineError;

    fn try_from(
        crate::protocol::MapOnly(wire): crate::protocol::MapOnly<Wire>,
    ) -> Result<Self, Self::Error> {
        Self::new(wire.enter, wire.min_lines, wire.max_lines)
    }
}

#[cfg(feature = "serde")]
impl From<Multiline> for Wire {
    fn from(value: Multiline) -> Self {
        Self {
            enter: value.enter,
            min_lines: u64::from(value.min_lines),
            max_lines: value.max_lines.map(u64::from),
        }
    }
}
