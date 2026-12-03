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

/// Steps one segment, then clamps to the range. A day step moves one epoch day, so
/// it carries across months and years as `NSDatePicker` does (day 1 Down is the
/// previous month's last day); a month step carries into the year; a month or year
/// step truncates the day to the target month's length.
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

/// Result of appending a digit (NP-1 rule R2). Completeness is by value: a buffer is
/// complete once no further digit could keep it in range. Typing never advances the
/// segment (P2); a separator does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PushOutcome {
    /// The digit was appended and more may follow: the renderer (re)arms its commit
    /// timer. A zero buffer ("0") is pending too, and commits to nothing.
    Pending,
    /// The digit was appended and the segment is complete: commit at once.
    Complete,
    /// The digit would leave the segment's range: it was dropped, the buffer is
    /// unchanged and still open, and the renderer re-arms its timer from this key.
    Rejected,
}

/// One segment's edit buffer (NP-1 rules R1 and R2), bound to the current other
/// segments: empty, or a number shown as its unpadded decimal digits. Typed leading
/// zeroes collapse into the value, so a zero buffer shows one "0". Committing an
/// empty or zero buffer leaves the stored date unchanged. The commit timer belongs
/// to the renderer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PendingDigits {
    context: CivilDate,
    segment: DateSegment,
    number: i32,
    /// Digits shown: 0 for an empty buffer, else the decimal digit count of
    /// `number` (1 for zero).
    length: u8,
}

/// Decimal digits of a buffer value in 0..=9999, counting zero as one digit.
fn digit_count(number: i32) -> u8 {
    debug_assert!((0..=9999).contains(&number));
    match number {
        ..=9 => 1,
        10..=99 => 2,
        100..=999 => 3,
        _ => 4,
    }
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

    /// The buffer a Backspace starts on a segment with no buffer (R1): the stored
    /// field's displayed digits minus the last. `padded` says the field displays at
    /// least two digits, so day 5 shows "05" and leaves a zero buffer ("0"), while an
    /// unpadded "5" leaves an empty one. Day 17 leaves 1; year 2026 leaves 202.
    ///
    /// # Errors
    /// Returns an error for an unsupported epoch day.
    pub fn backspaced(
        value: i32,
        segment: DateSegment,
        padded: bool,
    ) -> Result<Self, DateRangeError> {
        let mut buffer = Self::new(value, segment)?;
        let stored = match segment {
            DateSegment::Year => buffer.context.year,
            DateSegment::Month => buffer.context.month,
            DateSegment::Day => buffer.context.day,
        };
        let shown = if padded {
            digit_count(stored).max(2)
        } else {
            digit_count(stored)
        };
        buffer.number = stored / 10;
        buffer.length = if shown > 1 {
            digit_count(buffer.number)
        } else {
            0
        };
        Ok(buffer)
    }

    /// Number of digits shown: 0 when empty, 1 for a zero buffer.
    #[must_use]
    pub const fn len(&self) -> u8 {
        self.length
    }

    /// Whether the buffer holds no digit; it paints its segment's fill only.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.length == 0
    }

    /// The buffer's value; 0 for an empty or zero buffer (see `len`).
    #[must_use]
    pub const fn number(&self) -> i32 {
        self.number
    }

    /// Whether a commit stores this buffer (R1.5, R2.4): a value of at least 1. The
    /// upper bound holds by construction, since `push` never admits an out-of-range
    /// value and a Backspace remainder is below the stored field.
    #[must_use]
    pub const fn is_valid(&self) -> bool {
        self.number >= 1
    }

    /// The segment's largest value for the current other segments.
    fn maximum(&self) -> i32 {
        match self.segment {
            DateSegment::Year => 9999,
            DateSegment::Month => 12,
            DateSegment::Day => bounded_month_length(self.context.year, self.context.month),
        }
    }

    /// Appends `digit` by R2: `c = number·10 + digit` against the segment's real
    /// range. Out of range drops the digit and keeps the buffer; otherwise the buffer
    /// becomes `c`, complete when `c·10` exceeds the maximum (a year at four digits).
    pub fn push(&mut self, digit: u8) -> PushOutcome {
        if digit > 9 {
            return PushOutcome::Rejected;
        }
        let maximum = self.maximum();
        let candidate = self.number * 10 + i32::from(digit);
        if candidate > maximum {
            return PushOutcome::Rejected;
        }
        self.number = candidate;
        self.length = digit_count(candidate);
        if candidate * 10 > maximum {
            PushOutcome::Complete
        } else {
            PushOutcome::Pending
        }
    }

    /// Removes the last digit (R1.2): one digit becomes empty; empty stays empty.
    pub fn pop(&mut self) {
        self.number /= 10;
        self.length = self.length.saturating_sub(1);
        debug_assert!(self.length == 0 || self.length == digit_count(self.number));
    }

    /// Sets this buffer's segment on the current stored date literally (year 202 is
    /// year 202), truncates its day if needed, then clamps min/max (A4). An empty or
    /// zero buffer is discarded: the value comes back unchanged.
    #[must_use]
    pub fn commit(&self, value: i32, segment: DateSegment, min: i32, max: i32) -> i32 {
        if !self.is_valid() {
            return value;
        }
        match civil_from_days(value) {
            Ok(date) => clamp(replace(date, segment, self.number), min, max),
            Err(_) => clamp(value, min, max),
        }
    }
}
