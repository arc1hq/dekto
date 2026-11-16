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
