//! Pure Gregorian arithmetic for date fields. No locale, clock or renderer state.

use crate::StepperDirection;

/// First supported epoch day (0001-01-01).
pub const MIN_DAY: i32 = -719_162;

/// Last supported epoch day (9999-12-31).
pub const MAX_DAY: i32 = 2_932_896;

/// A civil date; conversion validates its fields before doing arithmetic.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CivilDate {
    /// Gregorian year, 1..=9999.
    pub year: i32,
    /// Month, 1..=12.
    pub month: i32,
    /// Day, 1..=the month's length.
    pub day: i32,
}

/// Invalid civil fields or an unsupported epoch day.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum DateRangeError {
    /// Civil fields or epoch day exceed the supported Gregorian domain.
    #[error("date is outside 0001-01-01..9999-12-31")]
    OutOfRange,
}

/// Whether a proleptic Gregorian year is leap, including outside the supported range.
#[must_use]
pub const fn is_leap_year(year: i32) -> bool {
    year % 4 == 0 && (year % 100 != 0 || year % 400 == 0)
}

/// Month length.
///
/// # Errors
/// Returns an error for months outside 1..=12.
pub fn month_length(year: i32, month: i32) -> Result<i32, DateRangeError> {
    if !(1..=12).contains(&month) {
        return Err(DateRangeError::OutOfRange);
    }
    Ok(bounded_month_length(year, month))
}

// Private callers establish the month bound before reaching this function.
fn bounded_month_length(year: i32, month: i32) -> i32 {
    debug_assert!((1..=12).contains(&month));
    match month {
        2 => {
            if is_leap_year(year) {
                29
            } else {
                28
            }
        }
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

// Called only with bounded years: all intermediates fit i32.
fn year_start(year: i32) -> i32 {
    let previous = year - 1;
    previous * 365 + previous / 4 - previous / 100 + previous / 400 + MIN_DAY
}

/// Converts validated civil fields to an epoch day without overflow.
///
/// # Errors
/// Returns an error for invalid fields or years outside 1..=9999.
pub fn days_from_civil(date: CivilDate) -> Result<i32, DateRangeError> {
    if !(1..=9999).contains(&date.year)
        || !(1..=month_length(date.year, date.month)?).contains(&date.day)
    {
        return Err(DateRangeError::OutOfRange);
    }
    let mut result = year_start(date.year) + date.day - 1;
    for month in 1..date.month {
        result += bounded_month_length(date.year, month);
    }
    Ok(result)
}

/// Converts a supported epoch day to Gregorian fields in bounded time.
///
/// # Errors
/// Returns an error outside `MIN_DAY..=MAX_DAY`.
pub fn civil_from_days(value: i32) -> Result<CivilDate, DateRangeError> {
    if !(MIN_DAY..=MAX_DAY).contains(&value) {
        return Err(DateRangeError::OutOfRange);
    }
    Ok(bounded_civil_from_days(value))
}

// The public entry point and stepping clamp establish this domain.
fn bounded_civil_from_days(value: i32) -> CivilDate {
    debug_assert!((MIN_DAY..=MAX_DAY).contains(&value));
    let mut lower = 1;
    let mut upper = 10000;
    while upper - lower > 1 {
        let middle = lower + (upper - lower) / 2;
        if year_start(middle) <= value {
            lower = middle;
        } else {
            upper = middle;
        }
    }
    let mut remaining = value - year_start(lower);
    let mut month = 1;
    while remaining >= bounded_month_length(lower, month) {
        remaining -= bounded_month_length(lower, month);
        month += 1;
    }
    CivilDate {
        year: lower,
        month,
        day: remaining + 1,
    }
}

/// Editable field segment, independent of locale display order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DateSegment {
    /// Gregorian year.
    Year,
    /// Gregorian month.
    Month,
    /// Day of month.
    Day,
}

fn clamp(value: i32, min: i32, max: i32) -> i32 {
    let minimum = min.clamp(MIN_DAY, MAX_DAY);
    // Reversed caller bounds collapse to the lower bound, without panicking.
    value.max(minimum).min(max.clamp(minimum, MAX_DAY))
}

fn replace(mut date: CivilDate, segment: DateSegment, value: i32) -> i32 {
    match segment {
        DateSegment::Year => date.year = value.clamp(1, 9999),
        DateSegment::Month => date.month = value.clamp(1, 12),
        DateSegment::Day => date.day = value.max(1),
    }
    date.day = date.day.min(bounded_month_length(date.year, date.month));
    let mut epoch = year_start(date.year) + date.day - 1;
    for month in 1..date.month {
        epoch += bounded_month_length(date.year, month);
    }
    epoch
}

/// Steps with year/month carry and day truncation, then clamps to the range.
/// Unsupported values are first clamped to the civil domain; reversed bounds
/// collapse to their lower bound. No caller input can overflow or panic.
#[must_use]
pub fn date_step(
    value: i32,
    segment: DateSegment,
    direction: StepperDirection,
    min: i32,
    max: i32,
) -> i32 {
    let value = value.clamp(MIN_DAY, MAX_DAY);
    let offset = match direction {
        StepperDirection::Increment => 1,
        StepperDirection::Decrement => -1,
    };
    let mut date = bounded_civil_from_days(value);
    let next = match segment {
        DateSegment::Day => value + offset,
        DateSegment::Year => {
            let year = date.year + offset;
            if year < 1 {
                MIN_DAY
            } else if year > 9999 {
                MAX_DAY
            } else {
                replace(date, segment, year)
            }
        }
        DateSegment::Month => {
            let month_index = (date.year - 1) * 12 + date.month - 1 + offset;
            if month_index < 0 {
                MIN_DAY
            } else if month_index >= 9999 * 12 {
                MAX_DAY
            } else {
                date.year = month_index / 12 + 1;
                replace(date, segment, month_index % 12 + 1)
            }
        }
    };
    clamp(next, min, max)
}

/// Result of appending a digit. Rejection preserves the buffer and tells the
/// renderer to commit it (A3); completion tells it to commit at once and keep the
/// same segment selected (P2: typing never advances; a separator does).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PushOutcome {
    /// More digits may be appended.
    Pending,
    /// The segment is complete.
    Complete,
    /// Invalid append; commit the preserved buffer.
    Rejected,
}

/// One segment's pending digits, bound to the current other segments.
/// Leading zero is allowed as a prefix; committing an all-zero buffer leaves the
/// stored date unchanged. Separators and the 500 ms timer belong to the renderer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PendingDigits {
    context: CivilDate,
    segment: DateSegment,
    number: i32,
    length: u8,
}

impl PendingDigits {
    /// Starts an empty buffer using validated current fields.
    ///
    /// # Errors
    /// Returns an error for an unsupported epoch day.
    pub fn new(value: i32, segment: DateSegment) -> Result<Self, DateRangeError> {
        Ok(Self {
            context: civil_from_days(value)?,
            segment,
            number: 0,
            length: 0,
        })
    }

    /// Number of digits, including leading zeroes.
    #[must_use]
    pub const fn len(&self) -> u8 {
        self.length
    }

    /// Whether committing must leave the stored date unchanged.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.length == 0
    }

    /// Pending numeric digits (use len to preserve leading zeroes when painting).
    #[must_use]
    pub const fn number(&self) -> i32 {
        self.number
    }

    /// Appends only valid prefixes, preserving existing digits on rejection.
    pub fn push(&mut self, digit: u8) -> PushOutcome {
        let limit = if self.segment == DateSegment::Year {
            4
        } else {
            2
        };
        if digit > 9 || self.length >= limit {
            return PushOutcome::Rejected;
        }
        let candidate = self.number * 10 + i32::from(digit);
        let maximum = match self.segment {
            DateSegment::Year => 9999,
            DateSegment::Month => 12,
            DateSegment::Day => bounded_month_length(self.context.year, self.context.month),
        };
        if candidate > maximum || (candidate == 0 && self.length + 1 == limit) {
            return PushOutcome::Rejected;
        }
        self.number = candidate;
        self.length += 1;
        if self.length == limit || (self.segment != DateSegment::Year && candidate * 10 > maximum) {
            PushOutcome::Complete
        } else {
            PushOutcome::Pending
        }
    }

    /// Removes the last digit; empty buffers stay empty.
    pub fn pop(&mut self) {
        self.number /= 10;
        self.length = self.length.saturating_sub(1);
    }

    /// Sets this buffer's segment on the current stored date, truncates its day
    /// if needed, then clamps min/max. Empty or zero prefixes keep value unchanged.
    #[must_use]
    pub fn commit(&self, value: i32, segment: DateSegment, min: i32, max: i32) -> i32 {
        if self.is_empty() || self.number == 0 {
            return value;
        }
        match civil_from_days(value) {
            Ok(date) => clamp(replace(date, segment, self.number), min, max),
            Err(_) => clamp(value, min, max),
        }
    }
}
