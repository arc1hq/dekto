//! Checked multiline input declarations shared by both decoders.

#[cfg(feature = "serde")]
mod wire;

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

/// Largest `min_lines` or `max_lines` a multiline input may declare, in visible lines;
/// both bounds are inclusive and start at 1.
pub const MAX_MULTILINE_LINES: u16 = 10_000;

/// A multiline configuration with inclusive line bounds in `1..=MAX_MULTILINE_LINES`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(
    feature = "serde",
    serde(
        try_from = "crate::protocol::wire::MapOnly<wire::Wire>",
        into = "wire::Wire"
    )
)]
pub struct Multiline {
    enter: InputEnter,
    min_lines: u16,
    max_lines: Option<u16>,
}

/// Invalid multiline line bounds; rejected during decoding rather than application.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum MultilineError {
    /// A bound is outside `1..=MAX_MULTILINE_LINES` or the minimum exceeds the maximum.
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
        let limit = u64::from(MAX_MULTILINE_LINES);
        if !(1..=limit).contains(&min_lines)
            || max_lines.is_some_and(|maximum| !(min_lines..=limit).contains(&maximum))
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
