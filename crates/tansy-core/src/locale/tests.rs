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
fn shared_locale_fixture() -> Result<(), serde_json::Error> {
    use serde_json::Value;
    let fixture: Value =
        serde_json::from_str(include_str!("../../../../fixtures/protocol/locale.json"))?;
    let base = &fixture["locale"];
    assert_eq!(admit(base.clone()), Ok(()));
    let mut checked = 0;
    for entry in fixture["field_cases"].as_array().into_iter().flatten() {
        let mut value = base.clone();
        let field = entry["field"].as_str().unwrap_or_default();
        match entry["index"].as_u64() {
            Some(index) => {
                value[field][usize::try_from(index).unwrap_or_default()] = entry["value"].clone();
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
