//! Date field keys, pointer and the 500 ms pending-digit timer (DP-4) through the
//! production surface in GPUI's test window. Time is GPUI's deterministic executor
//! clock. No test commits a reply batch, so every native edit here also runs with JS
//! blocked: the event callback only records.
use super::{
    fixtures::*,
    support::{TestWindow, test_window_harness},
    *,
};
use crate::selection_colors::{SelectionColors, StepperColors};
use dekto_core::{
    CivilDate, DateMode, DateSegment, Patch, PropsPatch, SliderPatch, StepperProps,
    StepperValueRequest, ValueChange,
};
use gpui::{Hsla, Pixels, Point};
use std::sync::Arc;

/// Creation order is identity order: the column, a focusable before the field, the
/// field, a focusable after it.
const COLUMN: u64 = 65_536;

const BEFORE: u64 = 65_537;

const DATE: u64 = 65_538;

const AFTER: u64 = 65_539;

const LIGHT: StepperColors = SelectionColors::FALLBACK.stepper;

fn epoch(year: i32, month: i32, day: i32) -> i32 {
    dekto_core::days_from_civil(CivilDate { year, month, day }).expect("test date")
}

fn civil(value: i32) -> CivilDate {
    dekto_core::civil_from_days(value).expect("test day")
}

/// An uncontrolled date field subscribed to `value_change`, en-US (`M/d/y`).
fn date(value: i32) -> StepperProps {
    StepperProps {
        date: Some(Box::new(DateMode { arrows: true })),
        min: f64::from(dekto_core::MIN_DAY),
        max: f64::from(dekto_core::MAX_DAY),
        default_value: Some(f64::from(value)),
        value_change: true,
        ..StepperProps::default()
    }
}

/// As `date`, controlled, so a test can replace the value as JS does.
fn controlled(value: i32) -> StepperProps {
    StepperProps {
        default_value: None,
        value: Some(f64::from(value)),
        ..date(value)
    }
}

fn bounded(value: i32, min: i32, max: i32) -> StepperProps {
    StepperProps {
        min: f64::from(min),
        max: f64::from(max),
        ..date(value)
    }
}

fn focusable() -> Props {
    Props {
        focusable: true.into(),
        press: true,
        style: sized(40.0, 20.0).into(),
        ..Props::default()
    }
}

struct Field {
    base: TestWindow,
}

test_window_harness!(Field);

impl Field {
    fn new(app: &mut TestAppContext, props: StepperProps) -> Result<Self, Box<dyn Error>> {
        Self::in_column(app, props, view_op(COLUMN))
    }

    /// As `new`, with `column` as the field's parent: a pressable one stands in for
    /// `calendarOverlay`'s anchor View.
    fn in_column(
        app: &mut TestAppContext,
        props: StepperProps,
        column: dekto_core::Op,
    ) -> Result<Self, Box<dyn Error>> {
        let base = TestWindow::new(
            app,
            vec![
                column,
                dekto_core::Op::Create {
                    id: id(BEFORE),
                    kind: Kind::View(focusable()),
                },
                dekto_core::Op::Create {
                    id: id(DATE),
                    kind: Kind::Stepper(Box::new(props)),
                },
                dekto_core::Op::Create {
                    id: id(AFTER),
                    kind: Kind::View(focusable()),
                },
                append(COLUMN, BEFORE),
                append(COLUMN, DATE),
                append(COLUMN, AFTER),
                append(0, COLUMN),
            ],
        )?;
        let mut field = Self { base };
        field.redraw();
        Ok(field)
    }

    /// A field focused by Tab from the focusable before it: its first segment.
    fn focused(app: &mut TestAppContext, props: StepperProps) -> Result<Self, Box<dyn Error>> {
        let mut field = Self::new(app, props)?;
        field.keys(&["tab", "tab"]);
        field.events.borrow_mut().clear();
        Ok(field)
    }

    fn chord(&mut self, name: &str, shift: bool, held: bool) {
        self.typed(
            name,
            Modifiers {
                shift,
                ..Modifiers::default()
            },
            held,
        );
    }

    fn keys(&mut self, names: &[&str]) {
        for name in names {
            self.chord(name, false, false);
        }
    }

    fn shift_tab(&mut self) {
        self.chord("tab", true, false);
    }

    fn value(&mut self) -> i32 {
        let value = self.stepper_value(DATE).expect("the field is mounted");
        #[expect(clippy::cast_possible_truncation, reason = "integral, in-range dates")]
        let value = value as i32;
        value
    }

    fn date(&mut self) -> CivilDate {
        let value = self.value();
        civil(value)
    }

    fn segment(&mut self) -> Option<DateSegment> {
        self.read(|surface| surface.renderer.date_cursor(id(DATE)))
            .map(|cursor| cursor.segment)
    }

    /// The buffer's (number, length), `None` without one.
    fn pending(&mut self) -> Option<(i32, u8)> {
        self.read(|surface| surface.renderer.date_cursor(id(DATE)))
            .and_then(|cursor| cursor.pending)
            .map(|pending| (pending.number(), pending.len()))
    }

    fn deadline(&mut self) -> Option<u64> {
        self.read(|surface| surface.renderer.date_deadline())
    }

    fn timer_starts(&mut self) -> usize {
        self.read(|surface| surface.date_timer.starts)
    }

    /// Value changes the field posted since the log was last cleared.
    fn changes(&mut self) -> Vec<f64> {
        self.events
            .borrow()
            .iter()
            .filter_map(|event| match event.kind {
                EventKind::ValueChange(change) if event.node == id(DATE) => {
                    Some(ValueChange::value(&change))
                }
                _ => None,
            })
            .collect()
    }

    fn text(&mut self) -> Vec<String> {
        self.read(|surface| surface.renderer.recorded_date_rows())
            .into_iter()
            .map(|recorded| recorded.row.text)
            .collect()
    }

    fn segment_centre(&mut self, segment: DateSegment) -> Result<Point<Pixels>, Box<dyn Error>> {
        let rects = self
            .read(|surface| surface.renderer.date_segments(id(DATE)))
            .ok_or("recorded segments")?;
        Ok(rects.get(segment).center())
    }

    fn arrows(&mut self) -> Result<Bounds<Pixels>, Box<dyn Error>> {
        Ok(self
            .read_with(|surface, cx| {
                surface
                    .renderer
                    .stepper_geometry(surface.tree(cx), id(DATE))
            })
            .ok_or("arrow geometry")?
            .0)
    }

    fn centre_of(&mut self, node: u64) -> Result<Point<Pixels>, Box<dyn Error>> {
        Ok(self.painted(node).ok_or("painted")?.center())
    }
}

fn view_op(node: u64) -> dekto_core::Op {
    view(
        node,
        styled(Style {
            align: Some(dekto_core::Align::Start),
            ..Style::default()
        }),
    )
}

const NOV_15: (i32, i32, i32) = (2026, 11, 15);

fn nov_15() -> i32 {
    epoch(NOV_15.0, NOV_15.1, NOV_15.2)
}

fn ymd(date: CivilDate) -> (i32, i32, i32) {
    (date.year, date.month, date.day)
}

#[test]
fn tab_enters_first_shift_tab_enters_last_and_the_edges_fall_through() -> TestResult {
    let mut app = TestAppContext::single();
    let mut field = Field::new(&mut app, date(nov_15()))?;
    field.keys(&["tab"]);
    assert_eq!(field.focus_target(), Some(id(BEFORE)));
    field.keys(&["tab"]);
    assert_eq!(field.focus_target(), Some(id(DATE)));
    assert_eq!(field.segment(), Some(DateSegment::Month));
    // Inner Tab moves between segments in pattern order and keeps focus.
    field.keys(&["tab"]);
    assert_eq!(
        (field.focus_target(), field.segment()),
        (Some(id(DATE)), Some(DateSegment::Day))
    );
    field.keys(&["tab"]);
    assert_eq!(field.segment(), Some(DateSegment::Year));
    // At the last segment Tab traverses to the next focusable (R3).
    field.keys(&["tab"]);
    assert_eq!(field.focus_target(), Some(id(AFTER)));
    assert_eq!(field.segment(), None, "a blurred field keeps no cursor");
    // Shift-Tab entry selects the last segment, then walks back to the first.
    field.shift_tab();
    assert_eq!(
        (field.focus_target(), field.segment()),
        (Some(id(DATE)), Some(DateSegment::Year))
    );
    field.shift_tab();
    assert_eq!(field.segment(), Some(DateSegment::Day));
    field.shift_tab();
    assert_eq!(field.segment(), Some(DateSegment::Month));
    field.shift_tab();
    assert_eq!(field.focus_target(), Some(id(BEFORE)));
    assert_eq!(field.date(), civil(nov_15()));
    Ok(())
}

#[test]
fn left_and_right_wrap_and_commit_pending_digits() -> TestResult {
    let mut app = TestAppContext::single();
    let mut field = Field::focused(&mut app, date(nov_15()))?;
    field.keys(&["left"]);
    assert_eq!(field.segment(), Some(DateSegment::Year));
    field.keys(&["right"]);
    assert_eq!(field.segment(), Some(DateSegment::Month));
    field.keys(&["right", "1"]);
    assert_eq!(field.pending(), Some((1, 1)));
    assert_eq!(
        field.date(),
        civil(nov_15()),
        "a pending digit is not stored"
    );
    field.keys(&["right"]);
    assert_eq!(
        (field.segment(), field.pending()),
        (Some(DateSegment::Year), None)
    );
    assert_eq!(ymd(field.date()), (2026, 11, 1));
    assert_eq!(field.changes(), [f64::from(epoch(2026, 11, 1))]);
    field.keys(&["right"]);
    assert_eq!(field.segment(), Some(DateSegment::Month), "Right wraps");
    assert_eq!(field.focus_target(), Some(id(DATE)));
    Ok(())
}

#[test]
fn month_digits_follow_the_measured_appkit_rows() -> TestResult {
    let mut app = TestAppContext::single();
    let mut field = Field::focused(&mut app, date(nov_15()))?;
    // `1` could start 10-12, so it waits; `2` completes 12 and stays on the month.
    field.keys(&["1"]);
    assert_eq!(field.pending(), Some((1, 1)));
    assert_eq!(
        field.text(),
        ["1/15/2026"],
        "the typed digit paints unpadded"
    );
    field.keys(&["2"]);
    assert_eq!(ymd(field.date()), (2026, 12, 15));
    assert_eq!(
        (field.segment(), field.pending()),
        (Some(DateSegment::Month), None)
    );
    // `3` cannot start a two-digit month: March at once.
    field.keys(&["3"]);
    assert_eq!(ymd(field.date()), (2026, 3, 15));
    assert_eq!(field.pending(), None);
    // A leading zero waits; `0`,`9` is September.
    field.keys(&["0"]);
    assert_eq!(field.pending(), Some((0, 1)));
    field.keys(&["9"]);
    assert_eq!(ymd(field.date()), (2026, 9, 15));
    assert_eq!(field.segment(), Some(DateSegment::Month));
    assert_eq!(
        field.changes(),
        [
            f64::from(epoch(2026, 12, 15)),
            f64::from(epoch(2026, 3, 15)),
            f64::from(epoch(2026, 9, 15)),
        ]
    );
    Ok(())
}

#[test]
fn day_and_year_digits_commit_at_their_length_and_never_advance() -> TestResult {
    let mut app = TestAppContext::single();
    let mut field = Field::focused(&mut app, date(nov_15()))?;
    // Day `4` commits the 4th at once, and Up then steps the day: no auto-advance.
    field.keys(&["right", "4"]);
    assert_eq!(ymd(field.date()), (2026, 11, 4));
    field.keys(&["up"]);
    assert_eq!(ymd(field.date()), (2026, 11, 5));
    assert_eq!(field.segment(), Some(DateSegment::Day));
    // The year commits at four digits, not before.
    field.keys(&["right", "2", "0", "3"]);
    assert_eq!(field.pending(), Some((203, 3)));
    assert_eq!(field.date().year, 2026);
    field.keys(&["1"]);
    assert_eq!(ymd(field.date()), (2031, 11, 5));
    assert_eq!(
        (field.segment(), field.pending()),
        (Some(DateSegment::Year), None)
    );
    // A two-digit year is literal: `9`,`9`, Tab is year 99 (paints `99`, unpadded),
    // and Tab at the last segment then leaves the field.
    field.keys(&["9", "9", "tab"]);
    assert_eq!(ymd(field.date()), (99, 11, 5));
    assert_eq!(field.focus_target(), Some(id(AFTER)));
    Ok(())
}

#[test]
fn a_separator_commits_and_moves_on_but_never_wraps() -> TestResult {
    let mut app = TestAppContext::single();
    let mut field = Field::focused(&mut app, date(nov_15()))?;
    field.keys(&["1", "/"]);
    assert_eq!(ymd(field.date()), (2026, 1, 15));
    assert_eq!(
        (field.segment(), field.pending()),
        (Some(DateSegment::Day), None)
    );
    field.keys(&["/"]);
    assert_eq!(field.segment(), Some(DateSegment::Year));
    // At the last segment a separator only commits.
    field.keys(&["2", "/"]);
    assert_eq!(field.date().year, 2);
    assert_eq!(
        (field.segment(), field.pending()),
        (Some(DateSegment::Year), None)
    );
    // A character that is not one of the pattern's literals has no field meaning.
    field.keys(&["left", "1", "-"]);
    assert_eq!(
        field.pending(),
        Some((1, 1)),
        "`-` is not an en-US separator"
    );
    Ok(())
}

#[test]
fn an_invalid_second_digit_is_dropped_and_the_buffer_stays_open() -> TestResult {
    let mut app = TestAppContext::single();
    let mut field = Field::focused(&mut app, date(nov_15()))?;
    // R2: November has 30 days, so `3`,`1` drops the 1 and keeps `3` open, unpainted
    // beyond the 3; a later `0` still appends.
    field.keys(&["right", "3", "1"]);
    assert_eq!(field.pending(), Some((3, 1)));
    assert_eq!(field.date(), civil(nov_15()), "a rejection stores nothing");
    assert_eq!(field.text(), ["11/3/2026"]);
    field.keys(&["0"]);
    assert_eq!(ymd(field.date()), (2026, 11, 30));
    assert_eq!(
        (field.segment(), field.pending()),
        (Some(DateSegment::Day), None)
    );
    Ok(())
}

#[test]
fn a_typed_date_clamps_to_min_and_max() -> TestResult {
    let mut app = TestAppContext::single();
    let min = epoch(2026, 1, 10);
    let max = epoch(2026, 1, 25);
    let mut field = Field::focused(&mut app, bounded(epoch(2026, 1, 20), min, max))?;
    // A4: typed Jan 1 with min Jan 10 is Jan 10 (`0`,`1` waits for 10-19, so the
    // timer commits it); Jan 31 with max Jan 25 is Jan 25.
    field.keys(&["right", "0", "1"]);
    field.wake(500);
    assert_eq!(ymd(field.date()), (2026, 1, 10));
    field.keys(&["3", "1"]);
    assert_eq!(ymd(field.date()), (2026, 1, 25));
    // A year commits literally, then clamps: Backspace on 2026 leaves 202, and
    // leaving the segment stores year 202, clamped up to the minimum.
    field.keys(&["right", "backspace", "left"]);
    assert_eq!(ymd(field.date()), (2026, 1, 10));
    Ok(())
}

#[test]
fn backspace_edits_the_buffer_and_an_empty_buffer_never_stores() -> TestResult {
    let mut app = TestAppContext::single();
    let mut field = Field::focused(&mut app, date(nov_15()))?;
    // With a typed buffer, Backspace removes its last digit: empty, blank, selected.
    field.keys(&["1", "backspace"]);
    assert_eq!(field.pending(), Some((0, 0)));
    assert_eq!(field.segment(), Some(DateSegment::Month));
    // An empty buffer commits to the stored value: no change, no event.
    field.keys(&["right"]);
    assert_eq!((field.date(), field.pending()), (civil(nov_15()), None));
    assert!(field.changes().is_empty());
    // With none, Delete keeps the displayed digits minus the last: en-US shows the
    // day unpadded, so "15" leaves 1. Up then commits the 1st and steps to the 2nd.
    field.keys(&["delete"]);
    assert_eq!(field.pending(), Some((1, 1)));
    field.keys(&["up"]);
    assert_eq!(ymd(field.date()), (2026, 11, 2));
    assert_eq!(field.pending(), None);
    // An unpadded one-digit day leaves an empty buffer, which no time commits.
    field.keys(&["backspace"]);
    assert_eq!(field.pending(), Some((0, 0)));
    field.wake(5_000);
    assert_eq!(field.pending(), Some((0, 0)));
    field.keys(&["left"]);
    assert_eq!((ymd(field.date()), field.pending()), ((2026, 11, 2), None));
    assert_eq!(
        field.changes(),
        [f64::from(epoch(2026, 11, 1)), f64::from(epoch(2026, 11, 2))]
    );
    Ok(())
}

#[test]
fn up_and_down_commit_then_step_the_same_segment_with_carry() -> TestResult {
    let mut app = TestAppContext::single();
    let mut field = Field::focused(&mut app, date(epoch(2026, 12, 31)))?;
    // Exactly one month per key: the generic Stepper path must not also step a day.
    field.keys(&["up"]);
    assert_eq!(ymd(field.date()), (2027, 1, 31));
    // OS key repeats step too.
    field.chord("down", false, true);
    assert_eq!(ymd(field.date()), (2026, 12, 31));
    // A2: pending `1` plus Up commits January, then steps the month to February,
    // clamping the day.
    field.keys(&["1", "up"]);
    assert_eq!(ymd(field.date()), (2026, 2, 28));
    assert_eq!(
        (field.segment(), field.pending()),
        (Some(DateSegment::Month), None)
    );
    assert_eq!(
        field.changes(),
        [
            f64::from(epoch(2027, 1, 31)),
            f64::from(epoch(2026, 12, 31)),
            f64::from(epoch(2026, 1, 31)),
            f64::from(epoch(2026, 2, 28)),
        ]
    );
    // At a bound a step changes nothing and posts nothing.
    let mut field = Field::focused(&mut app, bounded(nov_15(), nov_15(), nov_15()))?;
    field.keys(&["up", "down", "tab", "up"]);
    assert_eq!(field.date(), civil(nov_15()));
    assert!(field.changes().is_empty());
    Ok(())
}

#[test]
fn alt_and_cmd_arrows_step_the_selected_segment_like_plain_arrows() -> TestResult {
    let mut app = TestAppContext::single();
    let mut field = Field::focused(&mut app, date(nov_15()))?;
    field.keys(&["right"]);
    assert_eq!(field.segment(), Some(DateSegment::Day));
    let alt = Modifiers {
        alt: true,
        ..Modifiers::default()
    };
    let cmd = Modifiers {
        platform: true,
        ..Modifiers::default()
    };
    field.typed("down", alt, false);
    assert_eq!(ymd(field.date()), (2026, 11, 14));
    field.typed("down", cmd, false);
    assert_eq!(ymd(field.date()), (2026, 11, 13));
    field.typed("up", alt, true);
    assert_eq!(ymd(field.date()), (2026, 11, 14), "an OS repeat steps too");
    field.typed("up", cmd, false);
    assert_eq!(ymd(field.date()), (2026, 11, 15));
    assert_eq!(field.segment(), Some(DateSegment::Day));
    // As plain Up does, the chord commits pending digits, then steps their segment.
    field.keys(&["2"]);
    field.typed("up", alt, false);
    assert_eq!(ymd(field.date()), (2026, 11, 3));
    assert_eq!(field.pending(), None);
    // Alt and Cmd together step as either alone does (CUA-3 C3-4).
    let alt_cmd = Modifiers {
        alt: true,
        platform: true,
        ..Modifiers::default()
    };
    field.typed("down", alt_cmd, false);
    assert_eq!(ymd(field.date()), (2026, 11, 2));
    field.typed("up", alt_cmd, true);
    assert_eq!(ymd(field.date()), (2026, 11, 3));
    assert_eq!(field.changes().len(), 8);
    // Other chords keep no field meaning: Alt+Left, Control+Down, Control+Cmd+Down,
    // Shift+Alt+Down, Shift+Alt+Cmd+Down and Fn+Alt+Cmd+Down neither step nor move
    // the segment.
    field.typed("left", alt, false);
    for chord in [
        Modifiers {
            control: true,
            ..Modifiers::default()
        },
        Modifiers {
            control: true,
            platform: true,
            ..Modifiers::default()
        },
        Modifiers {
            alt: true,
            shift: true,
            ..Modifiers::default()
        },
        Modifiers {
            shift: true,
            ..alt_cmd
        },
        Modifiers {
            function: true,
            ..alt_cmd
        },
    ] {
        field.typed("down", chord, false);
    }
    assert_eq!(ymd(field.date()), (2026, 11, 3));
    assert_eq!(field.segment(), Some(DateSegment::Day));
    assert_eq!(field.focus_target(), Some(id(DATE)));
    Ok(())
}

#[test]
fn keys_without_a_field_meaning_route_as_before() -> TestResult {
    let mut app = TestAppContext::single();
    let mut field = Field::focused(&mut app, date(nov_15()))?;
    field.keys(&["1"]);
    for name in [
        "escape", "home", "end", "pageup", "pagedown", "enter", "space", "a",
    ] {
        field.keys(&[name]);
        assert_eq!(field.pending(), Some((1, 1)), "{name}");
        assert_eq!(field.segment(), Some(DateSegment::Month), "{name}");
        assert_eq!(field.focus_target(), Some(id(DATE)), "{name}");
    }
    // Every key still reached JS as key events, consumed field keys included.
    let downs = field
        .events
        .borrow()
        .iter()
        .filter(|event| event.node == id(DATE) && matches!(event.kind, EventKind::KeyDown { .. }))
        .count();
    assert_eq!(downs, 9);
    // Other chords have no field meaning either: Control+Up does not step. (Alt+Up
    // and Cmd+Up step, as plain Up does: A9.)
    field.cx.simulate_keystrokes("ctrl-up");
    assert_eq!(field.date(), civil(nov_15()));
    assert_eq!(field.pending(), Some((1, 1)));
    Ok(())
}

#[test]
fn the_pending_timer_commits_after_500_ms_of_test_clock() -> TestResult {
    let mut app = TestAppContext::single();
    let mut field = Field::focused(&mut app, date(nov_15()))?;
    field.keys(&["1"]);
    assert_eq!(field.timer_starts(), 1);
    field.wake(499);
    assert_eq!(field.pending(), Some((1, 1)), "not at 499 ms");
    let frames = field.frames();
    field.wake(1);
    assert_eq!(ymd(field.date()), (2026, 1, 15));
    assert_eq!(field.pending(), None);
    assert!(field.frames() > frames, "expiry requests a frame");
    assert_eq!(field.text(), ["1/15/2026"]);
    assert_eq!(field.changes(), [f64::from(epoch(2026, 1, 15))]);
    assert_eq!(field.deadline(), None);
    // A second digit re-arms: the deadline is the last digit's plus 500 ms.
    field.keys(&["right", "right", "2"]);
    field.wake(400);
    field.keys(&["0"]);
    assert_eq!(
        field.timer_starts(),
        3,
        "one wake per digit, the old one replaced"
    );
    field.wake(499);
    assert_eq!(field.pending(), Some((20, 2)));
    field.wake(1);
    assert_eq!(ymd(field.date()), (20, 1, 15));
    // No wake is left behind: more time does nothing.
    let frames = field.frames();
    field.wake(5_000);
    assert_eq!(field.frames(), frames);
    assert_eq!(field.timer_starts(), 3);
    Ok(())
}

#[test]
fn a_segment_move_blur_or_removal_disarms_the_timer() -> TestResult {
    let mut app = TestAppContext::single();
    let mut field = Field::focused(&mut app, date(nov_15()))?;
    // Move.
    field.keys(&["1", "right"]);
    assert_eq!(field.deadline(), None);
    let frames = field.frames();
    field.wake(1_000);
    assert_eq!(field.frames(), frames, "a disarmed timer requests no frame");
    // Blur by Tab at the edge commits and disarms.
    field.keys(&["right", "5", "tab"]);
    assert_eq!(field.focus_target(), Some(id(AFTER)));
    assert_eq!(field.date().year, 5);
    assert_eq!(field.deadline(), None);
    // Blur by a press elsewhere commits.
    field.shift_tab();
    field.keys(&["7"]);
    assert_eq!(field.pending(), Some((7, 1)));
    let after = field.centre_of(AFTER)?;
    field.click(after);
    assert_eq!(
        (field.focus_target(), field.date().year),
        (Some(id(AFTER)), 7)
    );
    assert_eq!(field.deadline(), None);
    // Window deactivation commits.
    field.shift_tab();
    field.keys(&["8"]);
    field.cx.deactivate_window();
    field.cx.run_until_parked();
    assert_eq!(field.date().year, 8);
    assert_eq!(field.deadline(), None);
    field.cx.update(|window, _| window.activate_window());
    field.cx.run_until_parked();
    // Removal drops the buffer with no event.
    field.keys(&["9"]);
    field.events.borrow_mut().clear();
    field.commit(vec![
        dekto_core::Op::Remove {
            parent: id(COLUMN),
            child: id(DATE),
        },
        dekto_core::Op::Destroy { id: id(DATE) },
    ])?;
    assert_eq!(field.deadline(), None);
    assert!(field.changes().is_empty());
    let frames = field.frames();
    field.wake(1_000);
    assert_eq!(field.frames(), frames);
    Ok(())
}

#[test]
fn an_idle_field_arms_no_timer_and_requests_no_frame() -> TestResult {
    let mut app = TestAppContext::single();
    let mut field = Field::focused(&mut app, date(nov_15()))?;
    field.keys(&["right", "up", "left"]);
    let frames = field.frames();
    field.wake(10_000);
    assert_eq!(field.frames(), frames);
    assert_eq!(field.timer_starts(), 0);
    assert_eq!(field.deadline(), None);
    Ok(())
}

#[test]
fn a_controlled_replacement_drops_the_buffer_without_committing() -> TestResult {
    let mut app = TestAppContext::single();
    let mut field = Field::focused(&mut app, controlled(nov_15()))?;
    field.keys(&["1"]);
    let revision = field
        .read_with(|surface, cx| {
            surface
                .tree(cx)
                .stepper_state(id(DATE))
                .map(dekto_core::StepperState::revision)
        })
        .ok_or("a stepper")?;
    let replaced = epoch(2030, 6, 6);
    field.commit(vec![dekto_core::Op::SetStepperValue(Box::new(
        StepperValueRequest::new(id(DATE), revision, f64::from(replaced))?,
    ))])?;
    assert_eq!(field.pending(), None);
    assert_eq!(field.deadline(), None);
    field.wake(1_000);
    assert_eq!(field.value(), replaced, "the stale `1` never lands");
    // Only core's reply to the request, never a native commit.
    assert_eq!(field.changes(), [f64::from(replaced)]);
    assert_eq!(field.segment(), Some(DateSegment::Month));
    Ok(())
}

/// The renderer's key router alone steps both Stepper modes: a date field consumes Up
/// in its navigation handler, and a numeric Stepper takes it in the value stage, which
/// never consumes a key.
#[test]
fn numeric_and_date_steppers_take_up_through_one_router() -> TestResult {
    const NUMERIC: u64 = 65_540;
    fn up(field: &mut Field) -> bool {
        let mut consumed = false;
        field.update(|renderer, tree| {
            let plain = dekto_core::Modifiers::default();
            consumed = renderer.key(tree, "up", plain, true, false);
            renderer.key(tree, "up", plain, false, false);
        });
        consumed
    }
    let mut app = TestAppContext::single();
    let mut field = Field::focused(&mut app, date(nov_15()))?;
    field.commit(vec![
        dekto_core::Op::Create {
            id: id(NUMERIC),
            kind: Kind::Stepper(Box::default()),
        },
        append(COLUMN, NUMERIC),
    ])?;
    let numeric = field.stepper_value(NUMERIC).ok_or("a numeric stepper")?;
    assert!(up(&mut field));
    assert_eq!(ymd(field.date()), (2026, 12, 15));
    // Day, year, the focusable after the field, then the numeric Stepper.
    field.keys(&["tab", "tab", "tab", "tab"]);
    assert_eq!(field.focus_target(), Some(id(NUMERIC)));
    assert!(!up(&mut field));
    assert_eq!(field.stepper_value(NUMERIC), Some(numeric + 1.0));
    assert_eq!(ymd(field.date()), (2026, 12, 15));
    Ok(())
}

mod pointer;

mod backspace;
