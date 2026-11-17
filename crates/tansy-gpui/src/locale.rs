//! Native capture of the environment `locale` (v45; two abbreviated name arrays from v49).
//!
//! Capture has two halves (compiled on macOS and in tests). [`read`] is a thin macOS layer that copies raw strings out of
//! Foundation and judges nothing. [`admit`] is pure: it turns those strings into a valid
//! [`Locale`], substituting a documented fallback for each field it cannot admit and
//! naming every such field in one [`Fallback`]. Other platforms publish the en-US
//! constants.
use std::sync::Arc;
#[cfg(any(test, target_os = "macos"))]
use tansy_core::NameList;
use tansy_core::{Locale, LocaleError};

#[cfg(any(test, target_os = "macos"))]
/// `date_pattern` published when the platform's numeric pattern is outside the grammar.
pub(crate) const FALLBACK_DATE_PATTERN: &str = "y-MM-dd";

#[cfg(any(test, target_os = "macos"))]
/// `long_date_pattern` published when the platform's long pattern is outside the grammar.
pub(crate) const FALLBACK_LONG_DATE_PATTERN: &str = "EEEE, d MMMM y";

#[cfg(any(test, target_os = "macos"))]
/// Unvalidated platform output, in wire order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Raw {
    /// Foundation's locale identifier, such as `en_US@rg=gbzzzz`.
    pub(crate) identifier: String,
    pub(crate) date_pattern: String,
    pub(crate) long_date_pattern: String,
    pub(crate) first_weekday: usize,
    pub(crate) digits: Vec<String>,
    pub(crate) months: Vec<String>,
    pub(crate) months_standalone: Vec<String>,
    pub(crate) months_standalone_abbreviated: Vec<String>,
    pub(crate) weekdays: Vec<String>,
    pub(crate) weekdays_very_short: Vec<String>,
    pub(crate) weekdays_standalone_short: Vec<String>,
}

/// The fields replaced by a fallback in one capture, in wire order; never empty.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Fallback {
    pub(crate) errors: Vec<LocaleError>,
}

/// One admitted capture.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Captured {
    /// Always passes [`Locale::validate`].
    pub(crate) locale: Arc<Locale>,
    pub(crate) fallback: Option<Fallback>,
}

impl Captured {
    /// The en-US constants with nothing to report.
    #[cfg(any(test, not(target_os = "macos")))]
    pub(crate) fn en_us() -> Self {
        Self {
            locale: Arc::new(Locale::en_us()),
            fallback: None,
        }
    }
}

#[cfg(any(test, target_os = "macos"))]
/// Turns raw platform strings into a valid locale. A field that fails its bound or
/// the grammar keeps the en-US constant, except the patterns, which fall back to
/// [`FALLBACK_DATE_PATTERN`] and [`FALLBACK_LONG_DATE_PATTERN`]. A field that would
/// push the whole object past its size limit falls back too.
pub(crate) fn admit(raw: Raw) -> Captured {
    let mut locale = Locale::en_us();
    let mut errors = Vec::new();
    let tag = bcp47(&raw.identifier);
    accept(&mut locale, &mut errors, |candidate| {
        candidate.tag = tag.into();
    });
    let date_pattern = raw.date_pattern.into_boxed_str();
    if !accept(&mut locale, &mut errors, |candidate| {
        candidate.date_pattern = date_pattern;
    }) {
        locale.date_pattern = FALLBACK_DATE_PATTERN.into();
    }
    let long_date_pattern = raw.long_date_pattern.into_boxed_str();
    if !accept(&mut locale, &mut errors, |candidate| {
        candidate.long_date_pattern = long_date_pattern;
    }) {
        locale.long_date_pattern = FALLBACK_LONG_DATE_PATTERN.into();
    }
    match u8::try_from(raw.first_weekday) {
        Ok(first_weekday) => {
            accept(&mut locale, &mut errors, |candidate| {
                candidate.first_weekday = first_weekday;
            });
        }
        Err(_) => errors.push(LocaleError::FirstWeekday),
    }
    match exact(raw.digits) {
        Some(digits) => {
            accept(&mut locale, &mut errors, |candidate| {
                candidate.digits = digits;
            });
        }
        None => errors.push(LocaleError::Digits),
    }
    names(
        &mut locale,
        &mut errors,
        NameList::Months,
        raw.months,
        |candidate, names| {
            candidate.months = names;
        },
    );
    names(
        &mut locale,
        &mut errors,
        NameList::MonthsStandalone,
        raw.months_standalone,
        |candidate, names| candidate.months_standalone = names,
    );
    names(
        &mut locale,
        &mut errors,
        NameList::MonthsStandaloneAbbreviated,
        raw.months_standalone_abbreviated,
        |candidate, names| candidate.months_standalone_abbreviated = names,
    );
    names(
        &mut locale,
        &mut errors,
        NameList::Weekdays,
        raw.weekdays,
        |candidate, names| {
            candidate.weekdays = names;
        },
    );
    names(
        &mut locale,
        &mut errors,
        NameList::WeekdaysVeryShort,
        raw.weekdays_very_short,
        |candidate, names| candidate.weekdays_very_short = names,
    );
    names(
        &mut locale,
        &mut errors,
        NameList::WeekdaysStandaloneShort,
        raw.weekdays_standalone_short,
        |candidate, names| candidate.weekdays_standalone_short = names,
    );
    debug_assert_eq!(locale.validate(), Ok(()));
    Captured {
        locale: Arc::new(locale),
        fallback: (!errors.is_empty()).then_some(Fallback { errors }),
    }
}

#[cfg(any(test, target_os = "macos"))]
/// Applies `edit` when the result still validates; otherwise records why and keeps
/// `locale` unchanged. `locale` is valid before and after, so a failure names the
/// edited field (or the size limit the edit would break).
fn accept(
    locale: &mut Locale,
    errors: &mut Vec<LocaleError>,
    edit: impl FnOnce(&mut Locale),
) -> bool {
    let mut candidate = locale.clone();
    edit(&mut candidate);
    match candidate.validate() {
        Ok(()) => {
            *locale = candidate;
            true
        }
        Err(error) => {
            errors.push(error);
            false
        }
    }
}

#[cfg(any(test, target_os = "macos"))]
fn names<const COUNT: usize>(
    locale: &mut Locale,
    errors: &mut Vec<LocaleError>,
    list: NameList,
    raw: Vec<String>,
    set: impl FnOnce(&mut Locale, [Box<str>; COUNT]),
) {
    match exact(raw) {
        Some(names) => {
            accept(locale, errors, |candidate| set(candidate, names));
        }
        None => errors.push(LocaleError::Names(list)),
    }
}

#[cfg(any(test, target_os = "macos"))]
/// Exactly `COUNT` entries, or `None`.
fn exact<const COUNT: usize>(raw: Vec<String>) -> Option<[Box<str>; COUNT]> {
    raw.into_iter()
        .map(String::into_boxed_str)
        .collect::<Vec<_>>()
        .try_into()
        .ok()
}

#[cfg(any(test, target_os = "macos"))]
/// The BCP 47 spelling of a Foundation identifier: keywords after `@` dropped and `_`
/// separators turned into `-`, so `en_US@rg=gbzzzz` becomes `en-US`. Validation still
/// judges the result.
pub(crate) fn bcp47(identifier: &str) -> String {
    let base = identifier
        .split_once('@')
        .map_or(identifier, |(base, _)| base);
    base.replace('_', "-")
}

#[cfg(any(test, target_os = "macos"))]
/// `identifier` with its calendar keyword replaced by `gregorian`, so patterns and
/// names follow the Gregorian calendar whatever calendar the user picked (D8). Other
/// keywords, such as a region or numbering override, are kept.
pub(crate) fn gregorian(identifier: &str) -> String {
    let (base, keywords) = identifier.split_once('@').unwrap_or((identifier, ""));
    let mut kept: Vec<&str> = keywords
        .split(';')
        .filter(|keyword| {
            !keyword.is_empty()
                && !keyword
                    .split_once('=')
                    .is_some_and(|(key, _)| key.eq_ignore_ascii_case("calendar"))
        })
        .collect();
    kept.push("calendar=gregorian");
    format!("{base}@{}", kept.join(";"))
}

/// The current user locale, read and admitted. Never fails: anything Foundation
/// cannot supply falls back.
pub(crate) fn current() -> Captured {
    #[cfg(target_os = "macos")]
    {
        admit(read(
            &objc2_foundation::NSLocale::autoupdatingCurrentLocale(),
        ))
    }
    #[cfg(not(target_os = "macos"))]
    {
        Captured::en_us()
    }
}

/// Copies the raw strings for `locale` out of Foundation, through a Gregorian calendar
/// and formatter. Missing values become empty, which [`admit`] then rejects.
#[cfg(target_os = "macos")]
pub(crate) fn read(locale: &objc2_foundation::NSLocale) -> Raw {
    use objc2_foundation::{
        NSArray, NSCalendar, NSDate, NSDateFormatter, NSLocale, NSNumber, NSNumberFormatter,
        NSString, NSTimeZone, ns_string,
    };
    fn strings(array: &NSArray<NSString>) -> Vec<String> {
        array.to_vec().iter().map(ToString::to_string).collect()
    }
    let identifier = locale.localeIdentifier().to_string();
    let gregorian_locale =
        NSLocale::localeWithLocaleIdentifier(&NSString::from_str(&gregorian(&identifier)));
    // "gregorian" is the documented value of NSCalendarIdentifierGregorian; naming it
    // avoids reading an extern static.
    let calendar = NSCalendar::calendarWithIdentifier(ns_string!("gregorian"));
    let formatter = NSDateFormatter::new();
    formatter.setLocale(Some(&gregorian_locale));
    if let Some(calendar) = &calendar {
        calendar.setLocale(Some(&gregorian_locale));
        formatter.setCalendar(Some(calendar));
    }
    let pattern = |template: &NSString| {
        NSDateFormatter::dateFormatFromTemplate_options_locale(template, 0, Some(&gregorian_locale))
            .map(|pattern| pattern.to_string())
            .unwrap_or_default()
    };
    // Formatting 0..=9 follows the locale's numbering system, including `@numbers=`
    // overrides, without a table of numbering-system names to keep in sync.
    // Foundation has no symbol list for CLDR's short weekday width ("Su"), so format
    // noon UTC of Sunday 1970-01-04 and the six days after it with the standalone
    // pattern, in UTC so the local zone cannot shift the day.
    let weekday = NSDateFormatter::new();
    weekday.setLocale(Some(&gregorian_locale));
    if let Some(calendar) = &calendar {
        weekday.setCalendar(Some(calendar));
    }
    weekday.setTimeZone(Some(&NSTimeZone::timeZoneForSecondsFromGMT(0)));
    weekday.setDateFormat(Some(ns_string!("cccccc")));
    let weekdays_standalone_short = (0..7_u32)
        .map(|offset| {
            let seconds = f64::from((3 + offset) * 86_400 + 43_200);
            weekday
                .stringFromDate(&NSDate::dateWithTimeIntervalSince1970(seconds))
                .to_string()
        })
        .collect();
    let numbers = NSNumberFormatter::new();
    numbers.setLocale(Some(locale));
    numbers.setUsesGroupingSeparator(false);
    Raw {
        identifier,
        date_pattern: pattern(ns_string!("yMd")),
        long_date_pattern: pattern(ns_string!("yMMMMEEEEd")),
        first_weekday: calendar
            .as_ref()
            .map_or(0, |calendar| calendar.firstWeekday()),
        digits: (0..=9)
            .map(|digit| {
                numbers
                    .stringFromNumber(&NSNumber::new_u8(digit))
                    .map(|text| text.to_string())
                    .unwrap_or_default()
            })
            .collect(),
        months: strings(&formatter.monthSymbols()),
        months_standalone: strings(&formatter.standaloneMonthSymbols()),
        months_standalone_abbreviated: strings(&formatter.shortStandaloneMonthSymbols()),
        weekdays: strings(&formatter.weekdaySymbols()),
        weekdays_very_short: strings(&formatter.veryShortWeekdaySymbols()),
        weekdays_standalone_short,
    }
}

/// The system time-zone name, read fresh: Foundation caches the system zone until it is
/// reset. Empty where there is no platform zone.
pub(crate) fn system_time_zone() -> String {
    #[cfg(target_os = "macos")]
    {
        objc2_foundation::NSTimeZone::resetSystemTimeZone();
        objc2_foundation::NSTimeZone::systemTimeZone()
            .name()
            .to_string()
    }
    #[cfg(not(target_os = "macos"))]
    {
        String::new()
    }
}
