//! Backspace and digit replays (NP-1), row by row against the measured `AppKit`
//! behaviour, the pending-digit timer they restart, and how a buffer paints.
use super::*;

/// One input of an NP-1 row (`/tmp/dekto-np1/REPORT.md`).
#[derive(Debug, Clone, Copy)]
enum Step {
    Key(&'static str),
    /// Test-clock milliseconds.
    Wait(u64),
    /// A press on the focusable after the field: a blur.
    Blur,
}

use Step::{Blur, Key, Wait};

/// One NP-1 table row, replayed on a fresh padded (`dd/MM/y`) field focused on the
/// row's segment.
struct Row {
    case: &'static str,
    start: (i32, i32, i32),
    segment: DateSegment,
    steps: &'static [Step],
    /// The buffer afterwards as (number, shown digits).
    pending: Option<(i32, u8)>,
    stored: (i32, i32, i32),
    /// Value changes posted, in order, as dates.
    posted: &'static [(i32, i32, i32)],
}

impl Field {
    /// A field in a padded `dd/MM/y` locale (NP-1's `en_US@rg=bdzzzz` display),
    /// focused by Tab on its day segment.
    fn padded(app: &mut TestAppContext, props: StepperProps) -> Result<Self, Box<dyn Error>> {
        let mut field = Self::new(app, props)?;
        let mut locale = dekto_core::Locale::en_us();
        locale.tag = "en-BD".into();
        locale.date_pattern = "dd/MM/y".into();
        locale.validate()?;
        let locale = Arc::new(locale);
        field.base.cx.update(|_, cx| {
            field.base.entity.update(cx, |surface, cx| {
                if surface.renderer.set_locale(&locale) {
                    cx.notify();
                }
            });
        });
        field.redraw();
        field.keys(&["tab", "tab"]);
        field.events.borrow_mut().clear();
        Ok(field)
    }

    /// Unlike [`TestWindow::step`], runs one replay [`Step`], not one display frame.
    fn step(&mut self, step: Step) -> TestResult {
        match step {
            Key(name) => self.keys(&[name]),
            Wait(millis) => self.wake(millis),
            Blur => {
                let after = self.centre_of(AFTER)?;
                self.click(after);
            }
        }
        Ok(())
    }
}

fn replay(app: &mut TestAppContext, rows: &[Row]) -> TestResult {
    for row in rows {
        let (year, month, day) = row.start;
        let mut field = Field::padded(app, date(epoch(year, month, day)))?;
        let moves = match row.segment {
            DateSegment::Day => 0,
            DateSegment::Month => 1,
            DateSegment::Year => 2,
        };
        for _ in 0..moves {
            field.keys(&["right"]);
        }
        assert_eq!(field.segment(), Some(row.segment), "{}", row.case);
        for step in row.steps {
            field.step(*step)?;
        }
        let case = row.case;
        assert_eq!(field.pending(), row.pending, "{case}: buffer");
        assert_eq!(ymd(field.date()), row.stored, "{case}: stored");
        let posted: Vec<f64> = row
            .posted
            .iter()
            .map(|&(year, month, day)| f64::from(epoch(year, month, day)))
            .collect();
        assert_eq!(field.changes(), posted, "{case}: posted");
    }
    Ok(())
}

const NOV_17: (i32, i32, i32) = (2026, 11, 17);

const NOV_5: (i32, i32, i32) = (2026, 11, 5);

const NOV_1: (i32, i32, i32) = (2026, 11, 1);

const MAY_17: (i32, i32, i32) = (2026, 5, 17);

const JAN_17: (i32, i32, i32) = (2026, 1, 17);

const BS: Step = Key("backspace");

const DAY_ROWS: &[Row] = &[
    Row {
        case: "17 BS: ' 1', no timer for 1.7 s",
        start: NOV_17,
        segment: DateSegment::Day,
        steps: &[BS, Wait(1_700)],
        pending: Some((1, 1)),
        stored: NOV_17,
        posted: &[],
    },
    Row {
        case: "17 BS, blur commits 1",
        start: NOV_17,
        segment: DateSegment::Day,
        steps: &[BS, Wait(1_700), Blur],
        pending: None,
        stored: NOV_1,
        posted: &[NOV_1],
    },
    Row {
        case: "17 BS BS: blank, blur keeps 17",
        start: NOV_17,
        segment: DateSegment::Day,
        steps: &[BS, BS, Wait(1_700), Blur],
        pending: None,
        stored: NOV_17,
        posted: &[],
    },
    Row {
        case: "17 BS 2: 12 at once",
        start: NOV_17,
        segment: DateSegment::Day,
        steps: &[BS, Key("2")],
        pending: None,
        stored: (2026, 11, 12),
        posted: &[(2026, 11, 12)],
    },
    Row {
        case: "17 BS, 1 s, 2: 12 at once",
        start: NOV_17,
        segment: DateSegment::Day,
        steps: &[BS, Wait(1_000), Key("2")],
        pending: None,
        stored: (2026, 11, 12),
        posted: &[(2026, 11, 12)],
    },
    Row {
        case: "17 BS Up: commits 1, steps to 2",
        start: NOV_17,
        segment: DateSegment::Day,
        steps: &[BS, Key("up")],
        pending: None,
        stored: (2026, 11, 2),
        posted: &[NOV_1, (2026, 11, 2)],
    },
    Row {
        case: "17 BS Down: commits 1, steps to Oct 31",
        start: NOV_17,
        segment: DateSegment::Day,
        steps: &[BS, Key("down")],
        pending: None,
        stored: (2026, 10, 31),
        posted: &[NOV_1, (2026, 10, 31)],
    },
    Row {
        case: "17 BS Tab: commits 1",
        start: NOV_17,
        segment: DateSegment::Day,
        steps: &[BS, Key("tab")],
        pending: None,
        stored: NOV_1,
        posted: &[NOV_1],
    },
    Row {
        case: "17 BS Right: commits 1",
        start: NOV_17,
        segment: DateSegment::Day,
        steps: &[BS, Key("right")],
        pending: None,
        stored: NOV_1,
        posted: &[NOV_1],
    },
    Row {
        case: "05 BS: ' 0' for 1.7 s",
        start: NOV_5,
        segment: DateSegment::Day,
        steps: &[BS, Wait(1_700)],
        pending: Some((0, 1)),
        stored: NOV_5,
        posted: &[],
    },
    Row {
        case: "05 BS, blur: never commits",
        start: NOV_5,
        segment: DateSegment::Day,
        steps: &[BS, Wait(1_700), Blur],
        pending: None,
        stored: NOV_5,
        posted: &[],
    },
    Row {
        case: "05 BS BS: blank",
        start: NOV_5,
        segment: DateSegment::Day,
        steps: &[BS, BS, Wait(1_700)],
        pending: Some((0, 0)),
        stored: NOV_5,
        posted: &[],
    },
    Row {
        case: "05 BS 2: ' 2' waits",
        start: NOV_5,
        segment: DateSegment::Day,
        steps: &[BS, Key("2"), Wait(499)],
        pending: Some((2, 1)),
        stored: NOV_5,
        posted: &[],
    },
    Row {
        case: "05 BS 2: the timer commits 2",
        start: NOV_5,
        segment: DateSegment::Day,
        steps: &[BS, Key("2"), Wait(500)],
        pending: None,
        stored: (2026, 11, 2),
        posted: &[(2026, 11, 2)],
    },
    Row {
        case: "05 BS, 1 s, 2: the timer commits 2",
        start: NOV_5,
        segment: DateSegment::Day,
        steps: &[BS, Wait(1_000), Key("2"), Wait(500)],
        pending: None,
        stored: (2026, 11, 2),
        posted: &[(2026, 11, 2)],
    },
    Row {
        case: "05 BS Up: steps the stored 5 to 6",
        start: NOV_5,
        segment: DateSegment::Day,
        steps: &[BS, Key("up")],
        pending: None,
        stored: (2026, 11, 6),
        posted: &[(2026, 11, 6)],
    },
    Row {
        case: "05 BS Down: steps the stored 5 to 4",
        start: NOV_5,
        segment: DateSegment::Day,
        steps: &[BS, Key("down")],
        pending: None,
        stored: (2026, 11, 4),
        posted: &[(2026, 11, 4)],
    },
    Row {
        case: "05 BS Tab: restores 05",
        start: NOV_5,
        segment: DateSegment::Day,
        steps: &[BS, Key("tab")],
        pending: None,
        stored: NOV_5,
        posted: &[],
    },
    Row {
        case: "05 BS Right: restores 05",
        start: NOV_5,
        segment: DateSegment::Day,
        steps: &[BS, Key("right")],
        pending: None,
        stored: NOV_5,
        posted: &[],
    },
    Row {
        case: "01 BS: ' 0'",
        start: NOV_1,
        segment: DateSegment::Day,
        steps: &[BS, Wait(1_700)],
        pending: Some((0, 1)),
        stored: NOV_1,
        posted: &[],
    },
    Row {
        case: "01 BS 2: the timer commits 2",
        start: NOV_1,
        segment: DateSegment::Day,
        steps: &[BS, Key("2"), Wait(500)],
        pending: None,
        stored: (2026, 11, 2),
        posted: &[(2026, 11, 2)],
    },
    Row {
        case: "01 BS Up: 02",
        start: NOV_1,
        segment: DateSegment::Day,
        steps: &[BS, Key("up")],
        pending: None,
        stored: (2026, 11, 2),
        posted: &[(2026, 11, 2)],
    },
    Row {
        case: "01 BS Down: Oct 31",
        start: NOV_1,
        segment: DateSegment::Day,
        steps: &[BS, Key("down")],
        pending: None,
        stored: (2026, 10, 31),
        posted: &[(2026, 10, 31)],
    },
    Row {
        case: "01 BS Tab / blur: restores 01",
        start: NOV_1,
        segment: DateSegment::Day,
        steps: &[BS, Key("tab"), Key("left"), BS, Blur],
        pending: None,
        stored: NOV_1,
        posted: &[],
    },
    Row {
        case: "01 BS BS: blank",
        start: NOV_1,
        segment: DateSegment::Day,
        steps: &[BS, BS, Wait(1_700)],
        pending: Some((0, 0)),
        stored: NOV_1,
        posted: &[],
    },
    Row {
        case: "01 BS, 1 s, 2: the timer commits 2",
        start: NOV_1,
        segment: DateSegment::Day,
        steps: &[BS, Wait(1_000), Key("2"), Wait(500)],
        pending: None,
        stored: (2026, 11, 2),
        posted: &[(2026, 11, 2)],
    },
    Row {
        case: "01 BS Right: restores 01",
        start: NOV_1,
        segment: DateSegment::Day,
        steps: &[BS, Key("right")],
        pending: None,
        stored: NOV_1,
        posted: &[],
    },
];

/// NP-1 §1, day segment: Backspace with no buffer.
#[test]
fn np1_backspace_without_a_buffer_on_the_day() -> TestResult {
    let mut app = TestAppContext::single();
    replay(&mut app, DAY_ROWS)
}

const MONTH_YEAR_ROWS: &[Row] = &[
    Row {
        case: "month 11 BS: ' 1', no timer",
        start: NOV_17,
        segment: DateSegment::Month,
        steps: &[BS, Wait(1_700)],
        pending: Some((1, 1)),
        stored: NOV_17,
        posted: &[],
    },
    Row {
        case: "month 11 BS, blur: January",
        start: NOV_17,
        segment: DateSegment::Month,
        steps: &[BS, Blur],
        pending: None,
        stored: JAN_17,
        posted: &[JAN_17],
    },
    Row {
        case: "month 11 BS 2: December at once",
        start: NOV_17,
        segment: DateSegment::Month,
        steps: &[BS, Key("2")],
        pending: None,
        stored: (2026, 12, 17),
        posted: &[(2026, 12, 17)],
    },
    Row {
        case: "month 11 BS Up: January, then February",
        start: NOV_17,
        segment: DateSegment::Month,
        steps: &[BS, Key("up")],
        pending: None,
        stored: (2026, 2, 17),
        posted: &[JAN_17, (2026, 2, 17)],
    },
    Row {
        case: "month 11 BS Tab: January, year selected",
        start: NOV_17,
        segment: DateSegment::Month,
        steps: &[BS, Key("tab")],
        pending: None,
        stored: JAN_17,
        posted: &[JAN_17],
    },
    Row {
        case: "month 11 BS BS: blank, 11 kept",
        start: NOV_17,
        segment: DateSegment::Month,
        steps: &[BS, BS, Blur],
        pending: None,
        stored: NOV_17,
        posted: &[],
    },
    Row {
        case: "month 11 BS, 1 s, 2: December",
        start: NOV_17,
        segment: DateSegment::Month,
        steps: &[BS, Wait(1_000), Key("2")],
        pending: None,
        stored: (2026, 12, 17),
        posted: &[(2026, 12, 17)],
    },
    Row {
        case: "month 11 BS Down: January, then Dec 2025",
        start: NOV_17,
        segment: DateSegment::Month,
        steps: &[BS, Key("down")],
        pending: None,
        stored: (2025, 12, 17),
        posted: &[JAN_17, (2025, 12, 17)],
    },
    Row {
        case: "month 11 BS Right: January",
        start: NOV_17,
        segment: DateSegment::Month,
        steps: &[BS, Key("right")],
        pending: None,
        stored: JAN_17,
        posted: &[JAN_17],
    },
    Row {
        case: "month 11 BS Left: January",
        start: NOV_17,
        segment: DateSegment::Month,
        steps: &[BS, Key("left")],
        pending: None,
        stored: JAN_17,
        posted: &[JAN_17],
    },
    Row {
        case: "month 05 BS: ' 0', no timer",
        start: MAY_17,
        segment: DateSegment::Month,
        steps: &[BS, Wait(1_700)],
        pending: Some((0, 1)),
        stored: MAY_17,
        posted: &[],
    },
    Row {
        case: "month 05 BS, 1 s, 2: February",
        start: MAY_17,
        segment: DateSegment::Month,
        steps: &[BS, Wait(1_000), Key("2")],
        pending: None,
        stored: (2026, 2, 17),
        posted: &[(2026, 2, 17)],
    },
    Row {
        case: "month 05 BS 2: February at once",
        start: MAY_17,
        segment: DateSegment::Month,
        steps: &[BS, Key("2")],
        pending: None,
        stored: (2026, 2, 17),
        posted: &[(2026, 2, 17)],
    },
    Row {
        case: "month 05 BS Down: April",
        start: MAY_17,
        segment: DateSegment::Month,
        steps: &[BS, Key("down")],
        pending: None,
        stored: (2026, 4, 17),
        posted: &[(2026, 4, 17)],
    },
    Row {
        case: "month 05 BS Up: June",
        start: MAY_17,
        segment: DateSegment::Month,
        steps: &[BS, Key("up")],
        pending: None,
        stored: (2026, 6, 17),
        posted: &[(2026, 6, 17)],
    },
    Row {
        case: "month 05 BS, then Right, Left, blur and Tab: 05 kept",
        start: MAY_17,
        segment: DateSegment::Month,
        steps: &[
            BS,
            Key("right"),
            Key("left"),
            BS,
            Key("left"),
            Key("right"),
            BS,
            Key("tab"),
            Key("left"),
            BS,
            Blur,
        ],
        pending: None,
        stored: MAY_17,
        posted: &[],
    },
    Row {
        case: "year 2026 BS: ' 202', no timer",
        start: NOV_17,
        segment: DateSegment::Year,
        steps: &[BS, Wait(1_700)],
        pending: Some((202, 3)),
        stored: NOV_17,
        posted: &[],
    },
    Row {
        case: "year 2026 BS, blur: year 202",
        start: NOV_17,
        segment: DateSegment::Year,
        steps: &[BS, Blur],
        pending: None,
        stored: (202, 11, 17),
        posted: &[(202, 11, 17)],
    },
    Row {
        case: "year 2026 BS BS, blur: year 20",
        start: NOV_17,
        segment: DateSegment::Year,
        steps: &[BS, BS, Blur],
        pending: None,
        stored: (20, 11, 17),
        posted: &[(20, 11, 17)],
    },
    Row {
        case: "year 2026 BS, 1 s, 2: 2022 at once",
        start: NOV_17,
        segment: DateSegment::Year,
        steps: &[BS, Wait(1_000), Key("2")],
        pending: None,
        stored: (2022, 11, 17),
        posted: &[(2022, 11, 17)],
    },
    Row {
        case: "year 2026 BS Up: 202, then 203",
        start: NOV_17,
        segment: DateSegment::Year,
        steps: &[BS, Key("up")],
        pending: None,
        stored: (203, 11, 17),
        posted: &[(202, 11, 17), (203, 11, 17)],
    },
    Row {
        case: "year 2026 BS Down: 202, then 201",
        start: NOV_17,
        segment: DateSegment::Year,
        steps: &[BS, Key("down")],
        pending: None,
        stored: (201, 11, 17),
        posted: &[(202, 11, 17), (201, 11, 17)],
    },
    Row {
        case: "year 2026 BS Right: 202, wraps to the day",
        start: NOV_17,
        segment: DateSegment::Year,
        steps: &[BS, Key("right")],
        pending: None,
        stored: (202, 11, 17),
        posted: &[(202, 11, 17)],
    },
    Row {
        case: "month 01 BS: ' 0', no timer",
        start: JAN_17,
        segment: DateSegment::Month,
        steps: &[BS, Wait(1_700)],
        pending: Some((0, 1)),
        stored: JAN_17,
        posted: &[],
    },
    Row {
        case: "month 01 BS 2: February at once",
        start: JAN_17,
        segment: DateSegment::Month,
        steps: &[BS, Key("2")],
        pending: None,
        stored: (2026, 2, 17),
        posted: &[(2026, 2, 17)],
    },
    Row {
        case: "month 01 BS Up: steps the stored 1 to February",
        start: JAN_17,
        segment: DateSegment::Month,
        steps: &[BS, Key("up")],
        pending: None,
        stored: (2026, 2, 17),
        posted: &[(2026, 2, 17)],
    },
    Row {
        case: "month 01 BS Tab: 01 kept",
        start: JAN_17,
        segment: DateSegment::Month,
        steps: &[BS, Key("tab")],
        pending: None,
        stored: JAN_17,
        posted: &[],
    },
    Row {
        case: "year 2026 BS 2 (no wait): 2022 at once",
        start: NOV_17,
        segment: DateSegment::Year,
        steps: &[BS, Key("2")],
        pending: None,
        stored: (2022, 11, 17),
        posted: &[(2022, 11, 17)],
    },
];

/// NP-1 §1, month and year segments: Backspace with no buffer.
#[test]
fn np1_backspace_without_a_buffer_on_the_month_and_year() -> TestResult {
    let mut app = TestAppContext::single();
    replay(&mut app, MONTH_YEAR_ROWS)?;
    // Year BS Tab: 202, and focus leaves the picker; Right from the year wraps.
    let mut field = Field::padded(&mut app, date(epoch(2026, 11, 17)))?;
    field.keys(&["right", "right", "backspace", "tab"]);
    assert_eq!(field.focus_target(), Some(id(AFTER)));
    assert_eq!(ymd(field.date()), (202, 11, 17));
    let mut field = Field::padded(&mut app, date(epoch(2026, 11, 17)))?;
    field.keys(&["right", "right", "backspace", "right"]);
    assert_eq!(field.segment(), Some(DateSegment::Day));
    let mut field = Field::padded(&mut app, date(epoch(2026, 11, 17)))?;
    field.keys(&["right", "backspace", "tab"]);
    assert_eq!(field.segment(), Some(DateSegment::Year));
    Ok(())
}

const BUFFER_ROWS: &[Row] = &[
    Row {
        case: "1 BS: blank, never commits",
        start: NOV_17,
        segment: DateSegment::Day,
        steps: &[Key("1"), BS, Wait(1_700)],
        pending: Some((0, 0)),
        stored: NOV_17,
        posted: &[],
    },
    Row {
        case: "1 BS BS, blur: 17",
        start: NOV_17,
        segment: DateSegment::Day,
        steps: &[Key("1"), BS, BS, Blur],
        pending: None,
        stored: NOV_17,
        posted: &[],
    },
    Row {
        case: "1 BS 2: the timer commits 2",
        start: NOV_17,
        segment: DateSegment::Day,
        steps: &[Key("1"), BS, Key("2"), Wait(500)],
        pending: None,
        stored: (2026, 11, 2),
        posted: &[(2026, 11, 2)],
    },
    Row {
        case: "year 1 2 BS: '1' stays",
        start: NOV_17,
        segment: DateSegment::Year,
        steps: &[Key("1"), Key("2"), BS, Wait(1_700)],
        pending: Some((1, 1)),
        stored: NOV_17,
        posted: &[],
    },
    Row {
        case: "year 1 2 BS, blur: year 1",
        start: NOV_17,
        segment: DateSegment::Year,
        steps: &[Key("1"), Key("2"), BS, Wait(1_700), Blur],
        pending: None,
        stored: (1, 11, 17),
        posted: &[(1, 11, 17)],
    },
    Row {
        case: "year 1 2 BS BS, blur: 2026",
        start: NOV_17,
        segment: DateSegment::Year,
        steps: &[Key("1"), Key("2"), BS, BS, Blur],
        pending: None,
        stored: NOV_17,
        posted: &[],
    },
    Row {
        case: "control: year 1, the timer commits year 1",
        start: NOV_17,
        segment: DateSegment::Year,
        steps: &[Key("1"), Wait(500)],
        pending: None,
        stored: (1, 11, 17),
        posted: &[(1, 11, 17)],
    },
    Row {
        case: "control: day 3 waits 500 ms",
        start: NOV_17,
        segment: DateSegment::Day,
        steps: &[Key("3"), Wait(500)],
        pending: None,
        stored: (2026, 11, 3),
        posted: &[(2026, 11, 3)],
    },
    Row {
        case: "control: day 4 at once",
        start: NOV_17,
        segment: DateSegment::Day,
        steps: &[Key("4")],
        pending: None,
        stored: (2026, 11, 4),
        posted: &[(2026, 11, 4)],
    },
    Row {
        case: "control: month 1 waits, month 2 at once",
        start: NOV_17,
        segment: DateSegment::Month,
        steps: &[Key("1"), Wait(500), Key("2")],
        pending: None,
        stored: (2026, 2, 17),
        posted: &[(2026, 1, 17), (2026, 2, 17)],
    },
    Row {
        case: "Nov 3 1: the timer restarts on the rejected 1",
        start: NOV_17,
        segment: DateSegment::Day,
        steps: &[Key("3"), Wait(100), Key("1"), Wait(499)],
        pending: Some((3, 1)),
        stored: NOV_17,
        posted: &[],
    },
    Row {
        case: "Nov 3 1: commits 3 500 ms after the 1",
        start: NOV_17,
        segment: DateSegment::Day,
        steps: &[Key("3"), Wait(100), Key("1"), Wait(500)],
        pending: None,
        stored: (2026, 11, 3),
        posted: &[(2026, 11, 3)],
    },
    Row {
        case: "Dec 3 1: 31 at once",
        start: (2026, 12, 17),
        segment: DateSegment::Day,
        steps: &[Key("3"), Key("1")],
        pending: None,
        stored: (2026, 12, 31),
        posted: &[(2026, 12, 31)],
    },
    Row {
        case: "Sep 3 5: commits 3 by the timer",
        start: (2026, 9, 17),
        segment: DateSegment::Day,
        steps: &[Key("3"), Key("5"), Wait(500)],
        pending: None,
        stored: (2026, 9, 3),
        posted: &[(2026, 9, 3)],
    },
    Row {
        case: "Sep 3 1: commits 3 by the timer",
        start: (2026, 9, 17),
        segment: DateSegment::Day,
        steps: &[Key("3"), Key("1"), Wait(500)],
        pending: None,
        stored: (2026, 9, 3),
        posted: &[(2026, 9, 3)],
    },
    Row {
        case: "month 1 5: 1 kept 499 ms after the 5",
        start: NOV_17,
        segment: DateSegment::Month,
        steps: &[Key("1"), Wait(100), Key("5"), Wait(499)],
        pending: Some((1, 1)),
        stored: NOV_17,
        posted: &[],
    },
    Row {
        case: "month 1 5: January 500 ms after the 5",
        start: NOV_17,
        segment: DateSegment::Month,
        steps: &[Key("1"), Wait(100), Key("5"), Wait(500)],
        pending: None,
        stored: (2026, 1, 17),
        posted: &[(2026, 1, 17)],
    },
    Row {
        case: "month 1 2: December at once",
        start: NOV_17,
        segment: DateSegment::Month,
        steps: &[Key("1"), Key("2")],
        pending: None,
        stored: (2026, 12, 17),
        posted: &[(2026, 12, 17)],
    },
    Row {
        case: "Nov 3 1 2: 500 ms after the last rejected digit",
        start: NOV_17,
        segment: DateSegment::Day,
        steps: &[
            Key("3"),
            Wait(100),
            Key("1"),
            Wait(100),
            Key("2"),
            Wait(499),
        ],
        pending: Some((3, 1)),
        stored: NOV_17,
        posted: &[],
    },
    Row {
        case: "Nov 3 1 0: the buffer is still open",
        start: NOV_17,
        segment: DateSegment::Day,
        steps: &[Key("3"), Key("1"), Key("0")],
        pending: None,
        stored: (2026, 11, 30),
        posted: &[(2026, 11, 30)],
    },
    Row {
        case: "Nov 3 1, 340 ms, 0: 30",
        start: NOV_17,
        segment: DateSegment::Day,
        steps: &[Key("3"), Key("1"), Wait(340), Key("0")],
        pending: None,
        stored: (2026, 11, 30),
        posted: &[(2026, 11, 30)],
    },
    Row {
        case: "month 1 5 0: October",
        start: NOV_17,
        segment: DateSegment::Month,
        steps: &[Key("1"), Key("5"), Key("0")],
        pending: None,
        stored: (2026, 10, 17),
        posted: &[(2026, 10, 17)],
    },
    Row {
        case: "Nov 3 1, timer, 2: 3, then a new buffer 2",
        start: NOV_17,
        segment: DateSegment::Day,
        steps: &[
            Key("3"),
            Wait(100),
            Key("1"),
            Wait(500),
            Key("2"),
            Wait(500),
        ],
        pending: None,
        stored: (2026, 11, 2),
        posted: &[(2026, 11, 3), (2026, 11, 2)],
    },
    Row {
        case: "Nov 3 1, 1 before the timer: rejected again, restarts",
        start: NOV_17,
        segment: DateSegment::Day,
        steps: &[
            Key("3"),
            Wait(100),
            Key("1"),
            Wait(490),
            Key("1"),
            Wait(499),
        ],
        pending: Some((3, 1)),
        stored: NOV_17,
        posted: &[],
    },
    Row {
        case: "Nov 3 1, timer, 0: the new 0 buffer is discarded",
        start: NOV_17,
        segment: DateSegment::Day,
        steps: &[Key("3"), Key("1"), Wait(500), Key("0"), Wait(500)],
        pending: None,
        stored: (2026, 11, 3),
        posted: &[(2026, 11, 3)],
    },
    Row {
        case: "Nov 3 1 Up: commits 3, steps to 4",
        start: NOV_17,
        segment: DateSegment::Day,
        steps: &[Key("3"), Key("1"), Key("up")],
        pending: None,
        stored: (2026, 11, 4),
        posted: &[(2026, 11, 3), (2026, 11, 4)],
    },
    Row {
        case: "Nov 3 1 Tab: commits 3",
        start: NOV_17,
        segment: DateSegment::Day,
        steps: &[Key("3"), Key("1"), Key("tab")],
        pending: None,
        stored: (2026, 11, 3),
        posted: &[(2026, 11, 3)],
    },
    Row {
        case: "year 2 0 2 7: 2027 at once",
        start: NOV_17,
        segment: DateSegment::Year,
        steps: &[Key("2"), Key("0"), Key("2"), Key("7")],
        pending: None,
        stored: (2027, 11, 17),
        posted: &[(2027, 11, 17)],
    },
    Row {
        case: "day 0: ' 0'",
        start: NOV_17,
        segment: DateSegment::Day,
        steps: &[Key("0"), Wait(499)],
        pending: Some((0, 1)),
        stored: NOV_17,
        posted: &[],
    },
    Row {
        case: "day 0: the timer discards it",
        start: NOV_17,
        segment: DateSegment::Day,
        steps: &[Key("0"), Wait(500)],
        pending: None,
        stored: NOV_17,
        posted: &[],
    },
    Row {
        case: "day 0 5: 5 at once",
        start: NOV_17,
        segment: DateSegment::Day,
        steps: &[Key("0"), Key("5")],
        pending: None,
        stored: NOV_5,
        posted: &[NOV_5],
    },
    Row {
        case: "day 0 2: ' 2' waits",
        start: NOV_17,
        segment: DateSegment::Day,
        steps: &[Key("0"), Key("2"), Wait(499)],
        pending: Some((2, 1)),
        stored: NOV_17,
        posted: &[],
    },
    Row {
        case: "day 0 2: the timer commits 2",
        start: NOV_17,
        segment: DateSegment::Day,
        steps: &[Key("0"), Key("2"), Wait(500)],
        pending: None,
        stored: (2026, 11, 2),
        posted: &[(2026, 11, 2)],
    },
    Row {
        case: "day 0 0: discarded",
        start: NOV_17,
        segment: DateSegment::Day,
        steps: &[Key("0"), Key("0"), Wait(500)],
        pending: None,
        stored: NOV_17,
        posted: &[],
    },
    Row {
        case: "day 0 0 5: 5 at once",
        start: NOV_17,
        segment: DateSegment::Day,
        steps: &[Key("0"), Key("0"), Key("5")],
        pending: None,
        stored: NOV_5,
        posted: &[NOV_5],
    },
    Row {
        case: "month 0 1: January by the timer",
        start: NOV_17,
        segment: DateSegment::Month,
        steps: &[Key("0"), Key("1"), Wait(500)],
        pending: None,
        stored: (2026, 1, 17),
        posted: &[(2026, 1, 17)],
    },
    Row {
        case: "month 0 0: discarded",
        start: NOV_17,
        segment: DateSegment::Month,
        steps: &[Key("0"), Key("0"), Wait(500)],
        pending: None,
        stored: NOV_17,
        posted: &[],
    },
    Row {
        case: "Nov 3 1 2: commits 3 500 ms after the 2",
        start: NOV_17,
        segment: DateSegment::Day,
        steps: &[
            Key("3"),
            Wait(100),
            Key("1"),
            Wait(100),
            Key("2"),
            Wait(500),
        ],
        pending: None,
        stored: (2026, 11, 3),
        posted: &[(2026, 11, 3)],
    },
];

/// NP-1 §2: Backspace on a typed buffer, and the R2 rejected-digit and leading-zero
/// rows of §3, all in November (30 days) unless the row says otherwise.
#[test]
fn np1_backspace_on_a_buffer_and_rejected_and_zero_digits() -> TestResult {
    let mut app = TestAppContext::single();
    replay(&mut app, BUFFER_ROWS)
}

/// R1.3 and R2.3 at the timer itself: Backspace cancels the wake and requests no
/// frame; a rejected digit replaces it.
#[test]
fn backspace_cancels_the_timer_and_a_rejected_digit_restarts_it() -> TestResult {
    let mut app = TestAppContext::single();
    let mut field = Field::padded(&mut app, date(epoch(2026, 11, 17)))?;
    field.keys(&["3"]);
    assert_eq!(field.timer_starts(), 1);
    let first = field.deadline();
    assert!(first.is_some());
    field.keys(&["1"]);
    assert_eq!(field.timer_starts(), 2, "the rejected digit re-arms");
    assert!(field.deadline().is_some() && field.deadline() != first);
    field.keys(&["backspace"]);
    assert_eq!(field.deadline(), None, "Backspace cancels the wake");
    let frames = field.frames();
    field.wake(5_000);
    assert_eq!(
        field.frames(),
        frames,
        "a Backspace remainder requests no frame"
    );
    assert_eq!(field.timer_starts(), 2);
    assert_eq!(field.pending(), Some((0, 0)));
    // With no buffer, Backspace arms nothing either.
    field.keys(&["right", "backspace"]);
    assert_eq!((field.pending(), field.deadline()), (Some((1, 1)), None));
    field.wake(5_000);
    assert_eq!(field.timer_starts(), 2);
    // A digit after it arms again.
    field.keys(&["0"]);
    assert_eq!(
        ymd(field.date()),
        (2026, 10, 17),
        "1 then 0 is October at once"
    );
    field.keys(&["0"]);
    assert_eq!(field.timer_starts(), 3);
    Ok(())
}

/// Paint: a zero buffer shows one "0", a typed `0`,`2` shows "2" (never "02"), and a
/// Backspace remainder shows its digits, all unpadded in the segment's slot.
#[test]
fn buffers_paint_their_digits_unpadded() -> TestResult {
    let mut app = TestAppContext::single();
    let mut field = Field::padded(&mut app, date(epoch(2026, 11, 5)))?;
    assert_eq!(field.text(), ["05/11/2026"]);
    field.keys(&["backspace"]);
    assert_eq!(field.text(), ["0/11/2026"]);
    field.keys(&["2"]);
    assert_eq!(field.text(), ["2/11/2026"]);
    field.wake(500);
    assert_eq!(field.text(), ["02/11/2026"]);
    field.keys(&["0", "2"]);
    assert_eq!(field.text(), ["2/11/2026"]);
    field.keys(&["right", "right", "backspace"]);
    assert_eq!(field.text(), ["02/11/202"]);
    Ok(())
}
