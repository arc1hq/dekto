//! Civil arithmetic shared fixtures and independent full-domain day counter.
#![cfg(feature = "serde")]
use serde::Deserialize;
use tansy_core::{StepperDirection, civil::*};

#[derive(Deserialize)]
struct Fixture {
    conversion: Vec<Conversion>,
    arithmetic: Vec<Arithmetic>,
    typing: Vec<Typing>,
}

#[derive(Deserialize)]
struct Conversion {
    epoch: i32,
    year: i32,
    month: i32,
    day: i32,
}

#[derive(Deserialize)]
struct Arithmetic {
    value: i32,
    segment: String,
    direction: String,
    min: i32,
    max: i32,
    result: i32,
}

#[derive(Deserialize)]
struct Typing {
    value: i32,
    segment: String,
    digits: Vec<u8>,
    outcomes: Vec<String>,
    min: i32,
    max: i32,
    result: i32,
}

fn segment(name: &str) -> DateSegment {
    match name {
        "year" => DateSegment::Year,
        "month" => DateSegment::Month,
        "day" => DateSegment::Day,
        _ => unreachable!("fixture segment"),
    }
}

#[test]
fn shared_date_arithmetic() -> Result<(), Box<dyn std::error::Error>> {
    let fixture: Fixture =
        serde_json::from_str(include_str!("../../../fixtures/protocol/stepper-date.json"))?;
    for case in fixture.conversion {
        let date = CivilDate {
            year: case.year,
            month: case.month,
            day: case.day,
        };
        assert_eq!(days_from_civil(date)?, case.epoch);
        assert_eq!(civil_from_days(case.epoch)?, date);
    }
    for case in fixture.arithmetic {
        let direction = if case.direction == "increment" {
            StepperDirection::Increment
        } else {
            StepperDirection::Decrement
        };
        assert_eq!(
            date_step(
                case.value,
                segment(&case.segment),
                direction,
                case.min,
                case.max
            ),
            case.result
        );
    }
    for case in fixture.typing {
        let selected = segment(&case.segment);
        let mut buffer = PendingDigits::new(case.value, selected)?;
        for (digit, outcome) in case.digits.into_iter().zip(case.outcomes) {
            let actual = match buffer.push(digit) {
                PushOutcome::Pending => "pending",
                PushOutcome::Complete => "complete",
                PushOutcome::Rejected => "rejected",
            };
            assert_eq!(actual, outcome);
        }
        assert_eq!(
            buffer.commit(case.value, selected, case.min, case.max),
            case.result
        );
    }
    Ok(())
}

#[test]
fn naive_counter_covers_every_day_and_round_trips_samples() -> Result<(), DateRangeError> {
    let mut epoch = MIN_DAY;
    for year in 1..=9999 {
        for month in 1..=12 {
            let length = match month {
                2 => {
                    if year % 4 == 0 && (year % 100 != 0 || year % 400 == 0) {
                        29
                    } else {
                        28
                    }
                }
                4 | 6 | 9 | 11 => 30,
                _ => 31,
            };
            for day in 1..=length {
                if epoch % 97 == 0 || epoch == MIN_DAY || epoch == MAX_DAY {
                    let date = CivilDate { year, month, day };
                    assert_eq!(civil_from_days(epoch)?, date);
                    assert_eq!(days_from_civil(date)?, epoch);
                }
                epoch += 1;
            }
        }
    }
    assert_eq!(epoch, MAX_DAY + 1);
    Ok(())
}

#[test]
fn empty_backspace_zero_and_hostile_inputs() -> Result<(), DateRangeError> {
    let mut buffer = PendingDigits::new(0, DateSegment::Year)?;
    assert_eq!(buffer.commit(0, DateSegment::Year, 10, 20), 0);
    buffer.pop();
    assert_eq!(buffer.push(255), PushOutcome::Rejected);
    assert_eq!(buffer.push(9), PushOutcome::Pending);
    assert_eq!(buffer.push(9), PushOutcome::Pending);
    buffer.pop();
    assert_eq!(buffer.number(), 9);
    assert_eq!(buffer.len(), 1);
    buffer.pop();
    assert!(buffer.is_empty());
    assert_eq!(buffer.commit(0, DateSegment::Year, MIN_DAY, MAX_DAY), 0);
    for value in [i32::MIN, MIN_DAY - 1, MAX_DAY + 1, i32::MAX] {
        assert!(civil_from_days(value).is_err());
        assert!(PendingDigits::new(value, DateSegment::Day).is_err());
        assert!((MIN_DAY..=MAX_DAY).contains(&date_step(
            value,
            DateSegment::Day,
            StepperDirection::Increment,
            i32::MAX,
            i32::MIN
        )));
    }
    for date in [
        CivilDate {
            year: i32::MIN,
            month: 1,
            day: 1,
        },
        CivilDate {
            year: 2000,
            month: 0,
            day: 1,
        },
        CivilDate {
            year: 2100,
            month: 2,
            day: 29,
        },
        CivilDate {
            year: 2000,
            month: 2,
            day: 0,
        },
    ] {
        assert!(days_from_civil(date).is_err());
    }
    Ok(())
}

fn day_of(year: i32, month: i32, day: i32) -> Result<i32, DateRangeError> {
    days_from_civil(CivilDate { year, month, day })
}

fn outcome_name(outcome: PushOutcome) -> &'static str {
    match outcome {
        PushOutcome::Pending => "pending",
        PushOutcome::Complete => "complete",
        PushOutcome::Rejected => "rejected",
    }
}

/// One NP-1 R2 digit row (`/tmp/tansy-np1/REPORT.md` §3).
struct DigitRow {
    case: &'static str,
    start: (i32, i32, i32),
    segment: DateSegment,
    digits: &'static [u8],
    outcomes: &'static [&'static str],
    /// The buffer afterwards.
    number: i32,
    shown: u8,
}

const NOV_17: (i32, i32, i32) = (2026, 11, 17);

const DIGIT_ROWS: &[DigitRow] = &[
    DigitRow {
        case: "Nov day 3",
        start: NOV_17,
        segment: DateSegment::Day,
        digits: &[3],
        outcomes: &["pending"],
        number: 3,
        shown: 1,
    },
    DigitRow {
        case: "day 4 at once",
        start: NOV_17,
        segment: DateSegment::Day,
        digits: &[4],
        outcomes: &["complete"],
        number: 4,
        shown: 1,
    },
    DigitRow {
        case: "Nov 3,1: 1 dropped",
        start: NOV_17,
        segment: DateSegment::Day,
        digits: &[3, 1],
        outcomes: &["pending", "rejected"],
        number: 3,
        shown: 1,
    },
    DigitRow {
        case: "Nov 3,1,2: both dropped",
        start: NOV_17,
        segment: DateSegment::Day,
        digits: &[3, 1, 2],
        outcomes: &["pending", "rejected", "rejected"],
        number: 3,
        shown: 1,
    },
    DigitRow {
        case: "Nov 3,1,0: still open",
        start: NOV_17,
        segment: DateSegment::Day,
        digits: &[3, 1, 0],
        outcomes: &["pending", "rejected", "complete"],
        number: 30,
        shown: 2,
    },
    DigitRow {
        case: "Dec 3,1",
        start: (2026, 12, 17),
        segment: DateSegment::Day,
        digits: &[3, 1],
        outcomes: &["pending", "complete"],
        number: 31,
        shown: 2,
    },
    DigitRow {
        case: "Sep 3,5",
        start: (2026, 9, 17),
        segment: DateSegment::Day,
        digits: &[3, 5],
        outcomes: &["pending", "rejected"],
        number: 3,
        shown: 1,
    },
    DigitRow {
        case: "Sep 3,1",
        start: (2026, 9, 17),
        segment: DateSegment::Day,
        digits: &[3, 1],
        outcomes: &["pending", "rejected"],
        number: 3,
        shown: 1,
    },
    DigitRow {
        case: "day 0",
        start: NOV_17,
        segment: DateSegment::Day,
        digits: &[0],
        outcomes: &["pending"],
        number: 0,
        shown: 1,
    },
    DigitRow {
        case: "day 0,5 at once",
        start: NOV_17,
        segment: DateSegment::Day,
        digits: &[0, 5],
        outcomes: &["pending", "complete"],
        number: 5,
        shown: 1,
    },
    DigitRow {
        case: "day 0,2 waits",
        start: NOV_17,
        segment: DateSegment::Day,
        digits: &[0, 2],
        outcomes: &["pending", "pending"],
        number: 2,
        shown: 1,
    },
    DigitRow {
        case: "day 0,0,5",
        start: NOV_17,
        segment: DateSegment::Day,
        digits: &[0, 0, 5],
        outcomes: &["pending", "pending", "complete"],
        number: 5,
        shown: 1,
    },
    DigitRow {
        case: "month 1 waits",
        start: NOV_17,
        segment: DateSegment::Month,
        digits: &[1],
        outcomes: &["pending"],
        number: 1,
        shown: 1,
    },
    DigitRow {
        case: "month 2 at once",
        start: NOV_17,
        segment: DateSegment::Month,
        digits: &[2],
        outcomes: &["complete"],
        number: 2,
        shown: 1,
    },
    DigitRow {
        case: "month 1,5,0",
        start: NOV_17,
        segment: DateSegment::Month,
        digits: &[1, 5, 0],
        outcomes: &["pending", "rejected", "complete"],
        number: 10,
        shown: 2,
    },
    DigitRow {
        case: "month 1,2",
        start: NOV_17,
        segment: DateSegment::Month,
        digits: &[1, 2],
        outcomes: &["pending", "complete"],
        number: 12,
        shown: 2,
    },
    DigitRow {
        case: "month 0,1 waits",
        start: NOV_17,
        segment: DateSegment::Month,
        digits: &[0, 1],
        outcomes: &["pending", "pending"],
        number: 1,
        shown: 1,
    },
    DigitRow {
        case: "year 2,0,2,7",
        start: NOV_17,
        segment: DateSegment::Year,
        digits: &[2, 0, 2, 7],
        outcomes: &["pending", "pending", "pending", "complete"],
        number: 2027,
        shown: 4,
    },
    // Leading zeroes collapse, so a year completes at four value digits.
    DigitRow {
        case: "year 0,0,2,0",
        start: NOV_17,
        segment: DateSegment::Year,
        digits: &[0, 0, 2, 0],
        outcomes: &["pending", "pending", "pending", "pending"],
        number: 20,
        shown: 2,
    },
];

/// NP-1 R2: completeness by value, a zero buffer, and a rejected digit that leaves
/// the buffer open.
#[test]
fn digits_complete_by_value_and_a_rejected_digit_keeps_the_buffer() -> Result<(), DateRangeError> {
    for row in DIGIT_ROWS {
        let (year, month, day) = row.start;
        let mut buffer = PendingDigits::new(day_of(year, month, day)?, row.segment)?;
        let actual: Vec<&str> = row
            .digits
            .iter()
            .map(|digit| outcome_name(buffer.push(*digit)))
            .collect();
        assert_eq!(actual, row.outcomes, "{}", row.case);
        assert_eq!(
            (buffer.number(), buffer.len()),
            (row.number, row.shown),
            "{}",
            row.case
        );
    }
    Ok(())
}

/// R2.2 and R2.4: a zero buffer is discarded at commit; a valid one stores literally
/// and then clamps (A4).
#[test]
fn a_zero_buffer_commits_to_nothing_and_a_valid_one_stores() -> Result<(), DateRangeError> {
    let value = day_of(2026, 11, 17)?;
    let mut zero = PendingDigits::new(value, DateSegment::Day)?;
    assert_eq!(zero.push(0), PushOutcome::Pending);
    assert!(!zero.is_empty() && !zero.is_valid());
    assert_eq!(
        zero.commit(value, DateSegment::Day, MIN_DAY, MAX_DAY),
        value
    );
    let mut three = PendingDigits::new(value, DateSegment::Day)?;
    three.push(3);
    three.push(1);
    assert!(three.is_valid());
    assert_eq!(
        three.commit(value, DateSegment::Day, MIN_DAY, MAX_DAY),
        day_of(2026, 11, 3)?
    );
    let minimum = day_of(2026, 11, 10)?;
    assert_eq!(
        three.commit(value, DateSegment::Day, minimum, MAX_DAY),
        minimum
    );
    Ok(())
}

/// One NP-1 R1 row: the buffer Backspace starts on a field with no buffer.
struct BackspaceRow {
    case: &'static str,
    start: (i32, i32, i32),
    segment: DateSegment,
    padded: bool,
    number: i32,
    shown: u8,
}

const BACKSPACE_ROWS: &[BackspaceRow] = &[
    BackspaceRow {
        case: "day 17",
        start: (2026, 11, 17),
        segment: DateSegment::Day,
        padded: true,
        number: 1,
        shown: 1,
    },
    BackspaceRow {
        case: "day 05",
        start: (2026, 11, 5),
        segment: DateSegment::Day,
        padded: true,
        number: 0,
        shown: 1,
    },
    BackspaceRow {
        case: "day 01",
        start: (2026, 11, 1),
        segment: DateSegment::Day,
        padded: true,
        number: 0,
        shown: 1,
    },
    BackspaceRow {
        case: "unpadded day 5",
        start: (2026, 11, 5),
        segment: DateSegment::Day,
        padded: false,
        number: 0,
        shown: 0,
    },
    BackspaceRow {
        case: "unpadded day 17",
        start: (2026, 11, 17),
        segment: DateSegment::Day,
        padded: false,
        number: 1,
        shown: 1,
    },
    BackspaceRow {
        case: "month 11",
        start: (2026, 11, 17),
        segment: DateSegment::Month,
        padded: true,
        number: 1,
        shown: 1,
    },
    BackspaceRow {
        case: "month 05",
        start: (2026, 5, 17),
        segment: DateSegment::Month,
        padded: true,
        number: 0,
        shown: 1,
    },
    BackspaceRow {
        case: "year 2026",
        start: (2026, 11, 17),
        segment: DateSegment::Year,
        padded: false,
        number: 202,
        shown: 3,
    },
    BackspaceRow {
        case: "year 7",
        start: (7, 11, 17),
        segment: DateSegment::Year,
        padded: false,
        number: 0,
        shown: 0,
    },
];

/// NP-1 R1 (§1, §2): Backspace with no buffer keeps the displayed digits minus the
/// last; with one, it drops a digit; the remainder commits literally or is discarded.
#[test]
fn backspace_keeps_the_displayed_digits_minus_the_last() -> Result<(), DateRangeError> {
    for row in BACKSPACE_ROWS {
        let (year, month, day) = row.start;
        let buffer = PendingDigits::backspaced(day_of(year, month, day)?, row.segment, row.padded)?;
        assert_eq!(
            (buffer.number(), buffer.len()),
            (row.number, row.shown),
            "{}",
            row.case
        );
    }
    let value = day_of(2026, 11, 17)?;
    // Year 2026, BS: 202 commits as year 202 itself; BS, BS: year 20.
    let mut year = PendingDigits::backspaced(value, DateSegment::Year, false)?;
    assert_eq!(
        civil_from_days(year.commit(value, DateSegment::Year, MIN_DAY, MAX_DAY))?,
        CivilDate {
            year: 202,
            month: 11,
            day: 17
        }
    );
    year.pop();
    assert_eq!((year.number(), year.len()), (20, 2));
    assert_eq!(
        civil_from_days(year.commit(value, DateSegment::Year, MIN_DAY, MAX_DAY))?.year,
        20
    );
    // A digit appends under R2: 202 + 2 is 2022 at once; 17 BS + 2 is 12 at once;
    // 05 BS + 2 waits as " 2".
    let mut year = PendingDigits::backspaced(value, DateSegment::Year, false)?;
    assert_eq!(year.push(2), PushOutcome::Complete);
    assert_eq!(year.number(), 2022);
    let mut day = PendingDigits::backspaced(value, DateSegment::Day, true)?;
    assert_eq!(day.push(2), PushOutcome::Complete);
    assert_eq!(day.number(), 12);
    let fifth = day_of(2026, 11, 5)?;
    let mut day = PendingDigits::backspaced(fifth, DateSegment::Day, true)?;
    assert_eq!(day.push(2), PushOutcome::Pending);
    assert_eq!((day.number(), day.len()), (2, 1));
    // 05 BS leaves a zero buffer, discarded at commit; BS again empties it.
    let mut day = PendingDigits::backspaced(fifth, DateSegment::Day, true)?;
    assert_eq!(day.commit(fifth, DateSegment::Day, MIN_DAY, MAX_DAY), fifth);
    day.pop();
    assert!(day.is_empty());
    // A typed 1 then BS empties; 1, 2, BS leaves 1, which commits (year 1).
    let mut typed = PendingDigits::new(value, DateSegment::Year)?;
    typed.push(1);
    typed.push(2);
    typed.pop();
    assert_eq!((typed.number(), typed.len()), (1, 1));
    assert_eq!(
        civil_from_days(typed.commit(value, DateSegment::Year, MIN_DAY, MAX_DAY))?.year,
        1
    );
    typed.pop();
    assert!(typed.is_empty());
    assert_eq!(
        typed.commit(value, DateSegment::Year, MIN_DAY, MAX_DAY),
        value
    );
    assert!(PendingDigits::backspaced(MAX_DAY + 1, DateSegment::Day, true).is_err());
    Ok(())
}

/// R1.6: a day step carries across months and years as `NSDatePicker`'s does (NP-1
/// "17, BS, Down" commits Nov 1, then Down gives Oct 31).
#[test]
fn a_day_step_carries_across_months_and_years() -> Result<(), DateRangeError> {
    let rows = [
        ((2026, 11, 1), StepperDirection::Decrement, (2026, 10, 31)),
        ((2026, 10, 31), StepperDirection::Increment, (2026, 11, 1)),
        ((2026, 1, 1), StepperDirection::Decrement, (2025, 12, 31)),
        ((2024, 3, 1), StepperDirection::Decrement, (2024, 2, 29)),
    ];
    for ((year, month, day), direction, (to_year, to_month, to_day)) in rows {
        assert_eq!(
            date_step(
                day_of(year, month, day)?,
                DateSegment::Day,
                direction,
                MIN_DAY,
                MAX_DAY
            ),
            day_of(to_year, to_month, to_day)?
        );
    }
    Ok(())
}
