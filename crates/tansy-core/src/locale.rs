//! Environment `locale` (v45, two abbreviated name arrays from v49): bounded locale
//! data and the date-pattern grammar.
//!
//! Native capture builds a [`Locale`], [`Locale::validate`] admits it into a snapshot,
//! and [`parse_pattern`] turns either of its patterns into the tokens a date field
//! paints. Nothing here depends on a platform or a JS engine.

/// Largest `tag`, in bytes.
pub const MAX_LOCALE_TAG_BYTES: usize = 64;

/// Largest month or weekday name, in UTF-8 bytes.
pub const MAX_LOCALE_NAME_BYTES: usize = 128;

/// Largest `date_pattern` or `long_date_pattern`, in UTF-8 bytes.
pub const MAX_LOCALE_PATTERN_BYTES: usize = 64;

/// Largest single entry of `digits`, in UTF-8 bytes.
pub const MAX_LOCALE_DIGIT_BYTES: usize = 8;

/// Largest compact JSON encoding of the whole `locale` object, in UTF-8 bytes.
pub const MAX_LOCALE_WIRE_BYTES: usize = 8192;

/// Locale data for date formatting, Gregorian only. Values come from native capture;
/// a snapshot carrying one is valid only when [`Locale::validate`] accepts it.
///
/// Name arrays are in Foundation order: months January first, weekdays Sunday first.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(deny_unknown_fields))]
pub struct Locale {
    /// BCP 47 language tag: 1..=64 ASCII letters, digits and hyphens.
    pub tag: Box<str>,
    /// Numeric field pattern with exactly one year, month and day field.
    pub date_pattern: Box<str>,
    /// Spoken-date pattern; may also use month and weekday names.
    pub long_date_pattern: Box<str>,
    /// First day of the week, 1 (Sunday) to 7 (Saturday).
    pub first_weekday: u8,
    /// The locale's digits for zero to nine, each 1..=8 bytes.
    pub digits: [Box<str>; 10],
    /// Format-context month names.
    pub months: [Box<str>; 12],
    /// Full standalone month names ("November"), as spoken labels use them.
    pub months_standalone: [Box<str>; 12],
    /// Abbreviated standalone month names ("Nov"), as the macOS calendar header shows
    /// them (v49; CLDR width "abbreviated", Foundation `shortStandaloneMonthSymbols`).
    pub months_standalone_abbreviated: [Box<str>; 12],
    /// Full weekday names.
    pub weekdays: [Box<str>; 7],
    /// Narrow weekday names ("S"; Foundation `veryShortWeekdaySymbols`).
    pub weekdays_very_short: [Box<str>; 7],
    /// Short standalone weekday names ("Su"), as the macOS calendar weekday row shows
    /// them (v49; CLDR width "short", the `cccccc` pattern; not Foundation's
    /// `shortWeekdaySymbols`, which are the abbreviated "Sun").
    pub weekdays_standalone_short: [Box<str>; 7],
}

/// Which of the two locale patterns a parse admits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PatternKind {
    /// `date_pattern`: numeric fields only, exactly one each of year, month and day.
    Date,
    /// `long_date_pattern`: also month and weekday names; no field-count rule.
    LongDate,
}

/// A numeric date field of `date_pattern`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DateField {
    /// `y`.
    Year,
    /// `M` or `MM`.
    Month,
    /// `d` or `dd`.
    Day,
}

/// One element of a parsed pattern, in pattern order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PatternToken<'pattern> {
    /// Any run of `y`: the full year, never truncated to two digits.
    Year,
    /// `M` (unpadded) or `MM` (zero-padded to two digits).
    Month {
        /// Whether the number is zero-padded to two digits.
        padded: bool,
    },
    /// `MMMM`: a name from `months` (long pattern only).
    MonthName,
    /// `d` (unpadded) or `dd` (zero-padded to two digits).
    Day {
        /// Whether the number is zero-padded to two digits.
        padded: bool,
    },
    /// `E` (abbreviated) or `EEEE` (full) weekday name (long pattern only). The
    /// snapshot carries full names only, so both widths format from `weekdays`.
    Weekday {
        /// Whether the source asked for the abbreviated width.
        abbreviated: bool,
    },
    /// Literal text, painted as written: a run of non-letters, quoted text, or one
    /// `'` from a doubled quote. Never empty; borrows from the pattern.
    Literal(&'pattern str),
}

/// Why a pattern is outside the v45 grammar. Never contains pattern text.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum PatternError {
    /// Empty, or longer than [`MAX_LOCALE_PATTERN_BYTES`].
    #[error("pattern length out of range")]
    Length,
    /// Contains a control character (C0, DEL or C1).
    #[error("pattern contains a control character")]
    Control,
    /// An ASCII letter outside the grammar, such as an era `G`.
    #[error("pattern uses an unsupported field")]
    UnknownField,
    /// A supported letter at an unsupported width, such as `MMM` or `ddd`.
    #[error("pattern uses an unsupported field width")]
    Width,
    /// A month or weekday name in `date_pattern`.
    #[error("numeric date pattern uses a name field")]
    NameField,
    /// A `'` opens quoted text that never closes.
    #[error("pattern has an unterminated quote")]
    UnterminatedQuote,
    /// `date_pattern` repeats a field.
    #[error("numeric date pattern repeats a field")]
    Duplicate(DateField),
    /// `date_pattern` lacks a field.
    #[error("numeric date pattern lacks a field")]
    Missing(DateField),
}

/// One name array of a [`Locale`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NameList {
    /// `months`.
    Months,
    /// `months_standalone`.
    MonthsStandalone,
    /// `months_standalone_abbreviated`.
    MonthsStandaloneAbbreviated,
    /// `weekdays`.
    Weekdays,
    /// `weekdays_very_short`.
    WeekdaysVeryShort,
    /// `weekdays_standalone_short`.
    WeekdaysStandaloneShort,
}

/// Why a [`Locale`] is invalid. Never contains locale text.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum LocaleError {
    /// `tag` is empty, too long, or has a character outside ASCII letters, digits and `-`.
    #[error("locale tag is not a bounded ASCII BCP 47 tag")]
    Tag,
    /// A pattern breaks its bounds or the grammar.
    #[error("locale pattern invalid: {error}")]
    Pattern {
        /// Which pattern.
        kind: PatternKind,
        /// The first violation in pattern order.
        error: PatternError,
    },
    /// `first_weekday` is outside 1..=7.
    #[error("locale first weekday out of range")]
    FirstWeekday,
    /// A digit entry is empty, too long, or has a control character.
    #[error("locale digits invalid")]
    Digits,
    /// A name is empty, too long, or has a control character.
    #[error("locale names invalid")]
    Names(NameList),
    /// The compact JSON encoding exceeds [`MAX_LOCALE_WIRE_BYTES`].
    #[error("locale exceeds its encoded size limit")]
    Size,
}

impl Locale {
    /// The en-US Gregorian constants: what non-macOS backends publish and what native
    /// capture substitutes for a field it cannot admit. Always valid.
    #[must_use]
    pub fn en_us() -> Self {
        fn names<const COUNT: usize>(values: [&str; COUNT]) -> [Box<str>; COUNT] {
            values.map(Box::from)
        }
        let months = names([
            "January",
            "February",
            "March",
            "April",
            "May",
            "June",
            "July",
            "August",
            "September",
            "October",
            "November",
            "December",
        ]);
        Self {
            tag: "en-US".into(),
            date_pattern: "M/d/y".into(),
            long_date_pattern: "EEEE, MMMM d, y".into(),
            first_weekday: 1,
            digits: names(["0", "1", "2", "3", "4", "5", "6", "7", "8", "9"]),
            months_standalone: months.clone(),
            months,
            months_standalone_abbreviated: names([
                "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
            ]),
            weekdays: names([
                "Sunday",
                "Monday",
                "Tuesday",
                "Wednesday",
                "Thursday",
                "Friday",
                "Saturday",
            ]),
            weekdays_very_short: names(["S", "M", "T", "W", "T", "F", "S"]),
            weekdays_standalone_short: names(["Su", "Mo", "Tu", "We", "Th", "Fr", "Sa"]),
        }
    }

    /// Checks every v45 bound and both patterns' grammar, in wire order, then the
    /// encoded size, without allocating. Accepting implies both patterns parse with
    /// [`parse_pattern`].
    ///
    /// # Errors
    /// Returns the first violated rule.
    pub fn validate(&self) -> Result<(), LocaleError> {
        if !valid_tag(&self.tag) {
            return Err(LocaleError::Tag);
        }
        for (kind, pattern) in [
            (PatternKind::Date, &self.date_pattern),
            (PatternKind::LongDate, &self.long_date_pattern),
        ] {
            check_pattern(pattern, kind).map_err(|error| LocaleError::Pattern { kind, error })?;
        }
        if !(1..=7).contains(&self.first_weekday) {
            return Err(LocaleError::FirstWeekday);
        }
        if !self
            .digits
            .iter()
            .all(|digit| valid_text(digit, MAX_LOCALE_DIGIT_BYTES))
        {
            return Err(LocaleError::Digits);
        }
        for (list, names) in self.name_lists() {
            if !names
                .iter()
                .all(|name| valid_text(name, MAX_LOCALE_NAME_BYTES))
            {
                return Err(LocaleError::Names(list));
            }
        }
        if self.wire_bytes() > MAX_LOCALE_WIRE_BYTES {
            return Err(LocaleError::Size);
        }
        Ok(())
    }

    /// The six name arrays with their identities, in wire order.
    #[must_use]
    pub fn name_lists(&self) -> [(NameList, &[Box<str>]); 6] {
        [
            (NameList::Months, &self.months),
            (NameList::MonthsStandalone, &self.months_standalone),
            (
                NameList::MonthsStandaloneAbbreviated,
                &self.months_standalone_abbreviated,
            ),
            (NameList::Weekdays, &self.weekdays),
            (NameList::WeekdaysVeryShort, &self.weekdays_very_short),
            (
                NameList::WeekdaysStandaloneShort,
                &self.weekdays_standalone_short,
            ),
        ]
    }

    /// Byte length of the compact JSON encoding (`JSON.stringify` and `serde_json`
    /// agree on it): no whitespace, `"` and `\` escaped as two bytes, other C0
    /// controls as JSON escapes, every other character as raw UTF-8. Key order does
    /// not change the length.
    #[must_use]
    pub fn wire_bytes(&self) -> usize {
        fn string(value: &str) -> usize {
            2 + value.chars().map(escaped_len).sum::<usize>()
        }
        fn list(values: &[Box<str>]) -> usize {
            2 + values.len().saturating_sub(1)
                + values.iter().map(|value| string(value)).sum::<usize>()
        }
        let weekday_digits = match self.first_weekday {
            0..=9 => 1,
            10..=99 => 2,
            _ => 3,
        };
        let members = [
            ("tag", string(&self.tag)),
            ("date_pattern", string(&self.date_pattern)),
            ("long_date_pattern", string(&self.long_date_pattern)),
            ("first_weekday", weekday_digits),
            ("digits", list(&self.digits)),
            ("months", list(&self.months)),
            ("months_standalone", list(&self.months_standalone)),
            (
                "months_standalone_abbreviated",
                list(&self.months_standalone_abbreviated),
            ),
            ("weekdays", list(&self.weekdays)),
            ("weekdays_very_short", list(&self.weekdays_very_short)),
            (
                "weekdays_standalone_short",
                list(&self.weekdays_standalone_short),
            ),
        ];
        // Braces, separating commas, and per member a quoted key and a colon.
        2 + (members.len() - 1)
            + members
                .iter()
                .map(|(key, value)| key.len() + 3 + value)
                .sum::<usize>()
    }
}

/// JSON-escaped UTF-8 length of one character.
fn escaped_len(character: char) -> usize {
    match character {
        '"' | '\\' | '\u{8}' | '\u{c}' | '\n' | '\r' | '\t' => 2,
        '\0'..='\u{1f}' => 6,
        _ => character.len_utf8(),
    }
}

fn valid_tag(tag: &str) -> bool {
    (1..=MAX_LOCALE_TAG_BYTES).contains(&tag.len())
        && tag
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
}

/// 1..=`maximum` UTF-8 bytes with no Unicode `Cc` character (C0, DEL, C1). Bidi
/// marks such as U+200F are format characters, not controls, and pass.
fn valid_text(text: &str, maximum: usize) -> bool {
    (1..=maximum).contains(&text.len()) && !text.chars().any(char::is_control)
}

/// Parses a locale pattern into tokens, checking its bounds (1..=64 bytes, no control
/// characters) and the v45 grammar for `kind`.
///
/// Pattern letters are ASCII `A`-`Z` and `a`-`z`, as in Unicode Technical Standard 35; every other
/// character outside quotes is literal. Supported fields: any run of `y`; `M`, `MM`;
/// `d`, `dd`; and in [`PatternKind::LongDate`] also `MMMM`, `E`, `EEEE`. `'text'` is
/// quoted literal text and `''` is one literal quote, inside or outside quotes.
/// [`PatternKind::Date`] must have exactly one each of year, month and day.
///
/// The token list is never empty, adjacent tokens never come from overlapping bytes,
/// and concatenating literals and formatted fields in order reproduces the pattern's
/// meaning.
///
/// # Errors
/// Returns the first violation in pattern order; a missing field is reported after
/// the whole pattern is scanned, year before month before day.
pub fn parse_pattern(
    pattern: &str,
    kind: PatternKind,
) -> Result<Vec<PatternToken<'_>>, PatternError> {
    let mut tokens = Vec::new();
    scan(pattern, kind, &mut |token| tokens.push(token))?;
    Ok(tokens)
}

/// Checks `pattern` exactly as [`parse_pattern`] does, without building the token
/// list: validation runs on every environment sample and must not allocate.
///
/// # Errors
/// Returns the same first violation [`parse_pattern`] would.
pub fn check_pattern(pattern: &str, kind: PatternKind) -> Result<(), PatternError> {
    scan(pattern, kind, &mut |_| {})
}

/// The parser: hands each token to `emit` in pattern order.
fn scan<'pattern>(
    pattern: &'pattern str,
    kind: PatternKind,
    emit: &mut dyn FnMut(PatternToken<'pattern>),
) -> Result<(), PatternError> {
    if !(1..=MAX_LOCALE_PATTERN_BYTES).contains(&pattern.len()) {
        return Err(PatternError::Length);
    }
    if pattern.chars().any(char::is_control) {
        return Err(PatternError::Control);
    }
    let mut counts = FieldCounts::default();
    let mut rest = pattern;
    while let Some(first) = rest.chars().next() {
        let consumed = if first == '\'' {
            quoted(rest, emit)?
        } else if first.is_ascii_alphabetic() {
            // ASCII letters are one byte each, so the run length is also its byte length.
            let width = rest.chars().take_while(|&letter| letter == first).count();
            let token = field(first, width, kind)?;
            counts.record(token, kind)?;
            emit(token);
            width
        } else {
            let length = rest
                .find(|character: char| character == '\'' || character.is_ascii_alphabetic())
                .unwrap_or(rest.len());
            emit(PatternToken::Literal(slice(rest, 0, length)));
            length
        };
        rest = slice(rest, consumed, rest.len());
    }
    counts.complete(kind)
}

/// Splits `text` at byte offsets that the parser found on character boundaries.
fn slice(text: &str, start: usize, end: usize) -> &str {
    debug_assert!(start <= end && text.is_char_boundary(start) && text.is_char_boundary(end));
    // Invariant: every offset is a `find` result, a run of one-byte ASCII letters, or
    // a position next to a one-byte `'`, all within `text`, so these are boundaries.
    #[allow(clippy::indexing_slicing)] // Boundaries are guaranteed by the parser above.
    &text[start..end]
}

/// Consumes one quote construct at the start of `rest` (which begins with `'`) and
/// returns its byte length.
fn quoted<'pattern>(
    rest: &'pattern str,
    emit: &mut dyn FnMut(PatternToken<'pattern>),
) -> Result<usize, PatternError> {
    if rest.starts_with("''") {
        emit(PatternToken::Literal(slice(rest, 0, 1)));
        return Ok(2);
    }
    // Inside quotes, `''` is one quote and a lone `'` closes the text.
    let mut position = 1;
    loop {
        let inner = slice(rest, position, rest.len());
        let Some(quote) = inner.find('\'') else {
            return Err(PatternError::UnterminatedQuote);
        };
        if quote > 0 {
            emit(PatternToken::Literal(slice(inner, 0, quote)));
        }
        if inner.get(quote + 1..quote + 2) == Some("'") {
            emit(PatternToken::Literal(slice(inner, quote, quote + 1)));
            position += quote + 2;
        } else {
            return Ok(position + quote + 1);
        }
    }
}

fn field(
    letter: char,
    width: usize,
    kind: PatternKind,
) -> Result<PatternToken<'static>, PatternError> {
    let token = match (letter, width) {
        ('y', _) => PatternToken::Year,
        ('M', 1 | 2) => PatternToken::Month { padded: width == 2 },
        ('M', 4) => PatternToken::MonthName,
        ('d', 1 | 2) => PatternToken::Day { padded: width == 2 },
        ('E', 1 | 4) => PatternToken::Weekday {
            abbreviated: width == 1,
        },
        ('M' | 'd' | 'E', _) => return Err(PatternError::Width),
        _ => return Err(PatternError::UnknownField),
    };
    if kind == PatternKind::Date
        && matches!(
            token,
            PatternToken::MonthName | PatternToken::Weekday { .. }
        )
    {
        return Err(PatternError::NameField);
    }
    Ok(token)
}

/// Numeric field occurrences seen so far in a `date_pattern`.
#[derive(Default)]
struct FieldCounts {
    year: bool,
    month: bool,
    day: bool,
}

impl FieldCounts {
    fn record(&mut self, token: PatternToken<'_>, kind: PatternKind) -> Result<(), PatternError> {
        if kind != PatternKind::Date {
            return Ok(());
        }
        let (seen, field) = match token {
            PatternToken::Year => (&mut self.year, DateField::Year),
            PatternToken::Month { .. } => (&mut self.month, DateField::Month),
            PatternToken::Day { .. } => (&mut self.day, DateField::Day),
            // `field` rejects names in a date pattern and literals are not fields.
            PatternToken::MonthName | PatternToken::Weekday { .. } | PatternToken::Literal(_) => {
                return Ok(());
            }
        };
        if *seen {
            return Err(PatternError::Duplicate(field));
        }
        *seen = true;
        Ok(())
    }

    fn complete(&self, kind: PatternKind) -> Result<(), PatternError> {
        if kind != PatternKind::Date {
            return Ok(());
        }
        for (seen, field) in [
            (self.year, DateField::Year),
            (self.month, DateField::Month),
            (self.day, DateField::Day),
        ] {
            if !seen {
                return Err(PatternError::Missing(field));
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tokens(pattern: &str, kind: PatternKind) -> Vec<PatternToken<'_>> {
        parse_pattern(pattern, kind).unwrap_or_default()
    }

    #[test]
    fn en_us_is_valid_and_measures_like_serde_json() {
        let locale = Locale::en_us();
        assert_eq!(locale.validate(), Ok(()));
        #[cfg(feature = "serde")]
        {
            let encoded = serde_json::to_string(&locale).unwrap_or_default();
            assert_eq!(locale.wire_bytes(), encoded.len());
            let mut escaped = Locale::en_us();
            escaped.months[0] = "\"\\\u{1}\t\u{7f}\u{200f}\u{9f}é".into();
            let encoded = serde_json::to_string(&escaped).unwrap_or_default();
            assert_eq!(escaped.wire_bytes(), encoded.len());
        }
    }

    #[test]
    fn numeric_patterns_tokenise_in_order() {
        use PatternToken::{Day, Literal, Month, Year};
        assert_eq!(
            tokens("M/d/y", PatternKind::Date),
            [
                Month { padded: false },
                Literal("/"),
                Day { padded: false },
                Literal("/"),
                Year
            ]
        );
        assert_eq!(
            tokens("y. MM. dd.", PatternKind::Date),
            [
                Year,
                Literal(". "),
                Month { padded: true },
                Literal(". "),
                Day { padded: true },
                Literal(".")
            ]
        );
        // ar_EG puts U+200F RIGHT-TO-LEFT MARK after each separator.
        assert_eq!(
            tokens("d\u{200f}/M\u{200f}/y", PatternKind::Date),
            [
                Day { padded: false },
                Literal("\u{200f}/"),
                Month { padded: false },
                Literal("\u{200f}/"),
                Year
            ]
        );
        assert_eq!(tokens("yyyy-MM-dd", PatternKind::Date).first(), Some(&Year));
    }

    #[test]
    fn quoted_literals_and_doubled_quotes() {
        use PatternToken::{Day, Literal, Month, MonthName, Weekday, Year};
        assert_eq!(
            tokens("d 'de' MMMM 'de' y", PatternKind::LongDate),
            [
                Day { padded: false },
                Literal(" "),
                Literal("de"),
                Literal(" "),
                MonthName,
                Literal(" "),
                Literal("de"),
                Literal(" "),
                Year
            ]
        );
        assert_eq!(
            tokens("y''M'it''s'd", PatternKind::Date),
            [
                Year,
                Literal("'"),
                Month { padded: false },
                Literal("it"),
                Literal("'"),
                Literal("s"),
                Day { padded: false }
            ]
        );
        // Quoted letters are literal, not fields.
        assert_eq!(tokens("y'y'M'M'd", PatternKind::Date).len(), 5,);
        // CJK long patterns use unquoted non-ASCII literals.
        assert_eq!(
            tokens("y年M月d日EEEE", PatternKind::LongDate),
            [
                Year,
                Literal("年"),
                Month { padded: false },
                Literal("月"),
                Day { padded: false },
                Literal("日"),
                Weekday { abbreviated: false }
            ]
        );
        assert_eq!(
            tokens("E d", PatternKind::LongDate).first(),
            Some(&Weekday { abbreviated: true })
        );
    }

    #[test]
    fn grammar_rejections() {
        for (pattern, kind, error) in [
            ("", PatternKind::Date, PatternError::Length),
            (
                &format!("y-M-d{}", " ".repeat(60)),
                PatternKind::Date,
                PatternError::Length,
            ),
            ("y-M-d\n", PatternKind::Date, PatternError::Control),
            ("y-M-d\u{85}", PatternKind::LongDate, PatternError::Control),
            ("G y-M-d", PatternKind::Date, PatternError::UnknownField),
            ("h:mm", PatternKind::LongDate, PatternError::UnknownField),
            ("y-MMM-d", PatternKind::Date, PatternError::Width),
            ("y-MMM-d", PatternKind::LongDate, PatternError::Width),
            ("y-M-ddd", PatternKind::Date, PatternError::Width),
            ("EEE y", PatternKind::LongDate, PatternError::Width),
            ("d MMMM y", PatternKind::Date, PatternError::NameField),
            ("E y-M-d", PatternKind::Date, PatternError::NameField),
            (
                "y-M-d 'open",
                PatternKind::Date,
                PatternError::UnterminatedQuote,
            ),
            (
                "y-M-d '",
                PatternKind::LongDate,
                PatternError::UnterminatedQuote,
            ),
            (
                "y-M-d-y",
                PatternKind::Date,
                PatternError::Duplicate(DateField::Year),
            ),
            (
                "y-M-M-d",
                PatternKind::Date,
                PatternError::Duplicate(DateField::Month),
            ),
            (
                "d/MM/d/y",
                PatternKind::Date,
                PatternError::Duplicate(DateField::Day),
            ),
            (
                "M/y",
                PatternKind::Date,
                PatternError::Missing(DateField::Day),
            ),
            (
                "d.M",
                PatternKind::Date,
                PatternError::Missing(DateField::Year),
            ),
            (
                "'y' M d",
                PatternKind::Date,
                PatternError::Missing(DateField::Year),
            ),
            (
                "y d",
                PatternKind::Date,
                PatternError::Missing(DateField::Month),
            ),
        ] {
            assert_eq!(parse_pattern(pattern, kind), Err(error), "{pattern:?}");
        }
        // The long pattern has no field-count rule.
        assert!(parse_pattern("d d", PatternKind::LongDate).is_ok());
        assert_eq!(
            tokens(&"y".repeat(MAX_LOCALE_PATTERN_BYTES), PatternKind::LongDate),
            [PatternToken::Year]
        );
    }

    #[test]
    fn field_bounds() {
        let check = |edit: &dyn Fn(&mut Locale), expected: Result<(), LocaleError>| {
            let mut locale = Locale::en_us();
            edit(&mut locale);
            assert_eq!(locale.validate(), expected);
        };
        check(&|locale| locale.tag = "".into(), Err(LocaleError::Tag));
        check(&|locale| locale.tag = "en_US".into(), Err(LocaleError::Tag));
        check(&|locale| locale.tag = "a".repeat(64).into(), Ok(()));
        check(
            &|locale| locale.tag = "a".repeat(65).into(),
            Err(LocaleError::Tag),
        );
        check(
            &|locale| locale.first_weekday = 0,
            Err(LocaleError::FirstWeekday),
        );
        check(
            &|locale| locale.first_weekday = 8,
            Err(LocaleError::FirstWeekday),
        );
        check(&|locale| locale.first_weekday = 7, Ok(()));
        check(
            &|locale| locale.digits[9] = "".into(),
            Err(LocaleError::Digits),
        );
        check(
            &|locale| locale.digits[0] = "\u{1d7ce}\u{1d7ce}".into(),
            Ok(()),
        );
        check(
            &|locale| locale.digits[0] = "012345678".into(),
            Err(LocaleError::Digits),
        );
        check(&|locale| locale.months[11] = "é".repeat(64).into(), Ok(()));
        check(
            &|locale| locale.months_standalone[0] = "a".repeat(129).into(),
            Err(LocaleError::Names(NameList::MonthsStandalone)),
        );
        check(
            &|locale| locale.weekdays[6] = "Sat\u{7f}".into(),
            Err(LocaleError::Names(NameList::Weekdays)),
        );
        check(
            &|locale| locale.weekdays_very_short[0] = "\u{a0}S\u{200f}".into(),
            Ok(()),
        );
        check(
            &|locale| locale.months_standalone_abbreviated[11] = "".into(),
            Err(LocaleError::Names(NameList::MonthsStandaloneAbbreviated)),
        );
        check(
            &|locale| locale.months_standalone_abbreviated[0] = "a".repeat(128).into(),
            Ok(()),
        );
        check(
            &|locale| locale.weekdays_standalone_short[3] = "We\u{85}".into(),
            Err(LocaleError::Names(NameList::WeekdaysStandaloneShort)),
        );
        check(
            &|locale| locale.weekdays_standalone_short[6] = "a".repeat(129).into(),
            Err(LocaleError::Names(NameList::WeekdaysStandaloneShort)),
        );
        check(
            &|locale| locale.long_date_pattern = "G y".into(),
            Err(LocaleError::Pattern {
                kind: PatternKind::LongDate,
                error: PatternError::UnknownField,
            }),
        );
    }

    #[test]
    fn encoded_size_limit_is_reachable_within_field_bounds() {
        let mut locale = Locale::en_us();
        // Each quote encodes as two bytes, so maximal quote names exceed 8 KiB.
        let quotes: Box<str> = "\"".repeat(MAX_LOCALE_NAME_BYTES).into();
        for names in [
            &mut locale.months,
            &mut locale.months_standalone,
            &mut locale.months_standalone_abbreviated,
        ] {
            names.fill(quotes.clone());
        }
        for names in [
            &mut locale.weekdays,
            &mut locale.weekdays_very_short,
            &mut locale.weekdays_standalone_short,
        ] {
            names.fill(quotes.clone());
        }
        assert!(locale.wire_bytes() > MAX_LOCALE_WIRE_BYTES);
        assert_eq!(locale.validate(), Err(LocaleError::Size));
        // Plain maximal names stay under the limit.
        let plain: Box<str> = "a".repeat(MAX_LOCALE_NAME_BYTES).into();
        for names in [
            &mut locale.months,
            &mut locale.months_standalone,
            &mut locale.months_standalone_abbreviated,
        ] {
            names.fill(plain.clone());
        }
        for names in [
            &mut locale.weekdays,
            &mut locale.weekdays_very_short,
            &mut locale.weekdays_standalone_short,
        ] {
            names.fill(plain.clone());
        }
        // Every field at its bound, with plain characters, still fits.
        locale.tag = "a".repeat(MAX_LOCALE_TAG_BYTES).into();
        locale
            .digits
            .fill("a".repeat(MAX_LOCALE_DIGIT_BYTES).into());
        locale.date_pattern = format!("y'{}'Md", "a".repeat(MAX_LOCALE_PATTERN_BYTES - 5)).into();
        locale.long_date_pattern = "y".repeat(MAX_LOCALE_PATTERN_BYTES).into();
        assert!(
            locale.wire_bytes() <= MAX_LOCALE_WIRE_BYTES,
            "{}",
            locale.wire_bytes()
        );
        assert_eq!(locale.validate(), Ok(()));
    }

    #[cfg(feature = "serde")]
    fn pattern_code(error: PatternError) -> String {
        let field = |field: DateField| match field {
            DateField::Year => "year",
            DateField::Month => "month",
            DateField::Day => "day",
        };
        match error {
            PatternError::Length => "length".into(),
            PatternError::Control => "control".into(),
            PatternError::UnknownField => "unknown_field".into(),
            PatternError::Width => "width".into(),
            PatternError::NameField => "name_field".into(),
            PatternError::UnterminatedQuote => "unterminated_quote".into(),
            PatternError::Duplicate(date) => format!("duplicate:{}", field(date)),
            PatternError::Missing(date) => format!("missing:{}", field(date)),
        }
    }

    #[cfg(feature = "serde")]
    fn code(error: LocaleError) -> String {
        match error {
            LocaleError::Tag => "tag".into(),
            LocaleError::Pattern { kind, error } => format!(
                "pattern:{}:{}",
                match kind {
                    PatternKind::Date => "date",
                    PatternKind::LongDate => "long_date",
                },
                pattern_code(error)
            ),
            LocaleError::FirstWeekday => "first_weekday".into(),
            LocaleError::Digits => "digits".into(),
            LocaleError::Names(list) => format!(
                "names:{}",
                match list {
                    NameList::Months => "months",
                    NameList::MonthsStandalone => "months_standalone",
                    NameList::MonthsStandaloneAbbreviated => "months_standalone_abbreviated",
                    NameList::Weekdays => "weekdays",
                    NameList::WeekdaysVeryShort => "weekdays_very_short",
                    NameList::WeekdaysStandaloneShort => "weekdays_standalone_short",
                }
            ),
            LocaleError::Size => "size".into(),
        }
    }

    /// Decodes and validates one fixture locale: `Ok` when valid, `Err(Some(code))` for
    /// a validation error, `Err(None)` for a decode error.
    #[cfg(feature = "serde")]
    fn admit(value: serde_json::Value) -> Result<(), Option<String>> {
        let locale = serde_json::from_value::<Locale>(value).map_err(|_| None)?;
        locale.validate().map_err(|error| Some(code(error)))
    }

    #[test]
    #[cfg(feature = "serde")]
    #[allow(clippy::indexing_slicing)] // serde_json::Value indexing returns Null, never panics.
    fn shared_locale_fixture() -> Result<(), serde_json::Error> {
        use serde_json::Value;
        let fixture: Value =
            serde_json::from_str(include_str!("../../../fixtures/protocol/locale.json"))?;
        let base = &fixture["locale"];
        assert_eq!(admit(base.clone()), Ok(()));
        let mut checked = 0;
        for entry in fixture["field_cases"].as_array().into_iter().flatten() {
            let mut value = base.clone();
            let field = entry["field"].as_str().unwrap_or_default();
            match entry["index"].as_u64() {
                Some(index) => {
                    value[field][usize::try_from(index).unwrap_or_default()] =
                        entry["value"].clone();
                }
                None => value[field] = entry["value"].clone(),
            }
            let expected = if entry["valid"].as_bool() == Some(true) {
                Ok(())
            } else {
                Err(entry["error"].as_str().map(String::from))
            };
            assert_eq!(admit(value), expected, "{entry}");
            checked += 1;
        }
        for entry in fixture["fill_cases"].as_array().into_iter().flatten() {
            let mut value = base.clone();
            for field in entry["fields"].as_array().into_iter().flatten() {
                for name in value[field.as_str().unwrap_or_default()]
                    .as_array_mut()
                    .into_iter()
                    .flatten()
                {
                    *name = entry["value"].clone();
                }
            }
            let expected = if entry["valid"].as_bool() == Some(true) {
                Ok(())
            } else {
                Err(entry["error"].as_str().map(String::from))
            };
            assert_eq!(admit(value), expected, "{entry}");
            checked += 1;
        }
        for entry in fixture["pattern_cases"].as_array().into_iter().flatten() {
            let kind = match entry["kind"].as_str() {
                Some("date") => PatternKind::Date,
                _ => PatternKind::LongDate,
            };
            let pattern = entry["pattern"].as_str().unwrap_or_default();
            let result = parse_pattern(pattern, kind)
                .map(|_| ())
                .map_err(pattern_code);
            assert_eq!(
                check_pattern(pattern, kind).map_err(pattern_code),
                result,
                "{entry}"
            );
            let expected = match entry["error"].as_str() {
                Some(error) => Err(error.to_owned()),
                None => Ok(()),
            };
            assert_eq!(result, expected, "{entry}");
            checked += 1;
        }
        assert_eq!(checked, 135);
        Ok(())
    }
}
