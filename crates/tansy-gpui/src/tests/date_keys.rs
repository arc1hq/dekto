//! Date field keys, pointer and the 500 ms pending-digit timer (DP-4) through the
//! production surface in GPUI's test window. Time is GPUI's deterministic executor
//! clock. No test commits a reply batch, so every native edit here also runs with JS
//! blocked: the event callback only records.
use super::{fixtures::*, *};
use crate::selection_colors::{SelectionColors, StepperColors};
use gpui::{Hsla, Pixels, Point, VisualTestContext};
use std::{sync::Arc, time::Duration};
use tansy_core::{
    CivilDate, DateMode, DateSegment, Patch, PropsPatch, SliderPatch, StepperProps,
    StepperValueRequest, ValueChange,
};

/// Creation order is identity order: the column, a focusable before the field, the
/// field, a focusable after it.
const COLUMN: u64 = 65_536;

const BEFORE: u64 = 65_537;

const DATE: u64 = 65_538;

const AFTER: u64 = 65_539;

const LIGHT: StepperColors = SelectionColors::FALLBACK.stepper;

fn epoch(year: i32, month: i32, day: i32) -> i32 {
    tansy_core::days_from_civil(CivilDate { year, month, day })
        .unwrap_or_else(|error| unreachable!("test date: {error}"))
}

fn civil(value: i32) -> CivilDate {
    tansy_core::civil_from_days(value).unwrap_or_else(|error| unreachable!("test day: {error}"))
}

/// An uncontrolled date field subscribed to `value_change`, en-US (`M/d/y`).
fn date(value: i32) -> StepperProps {
    StepperProps {
        date: Some(Box::new(DateMode { arrows: true })),
        min: f64::from(tansy_core::MIN_DAY),
        max: f64::from(tansy_core::MAX_DAY),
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
        focusable: true,
        press: true,
        style: sized(40.0, 20.0).into(),
        ..Props::default()
    }
}

struct Field {
    view: gpui::Entity<Surface>,
    cx: VisualTestContext,
    events: Rc<RefCell<Vec<Event>>>,
}

impl Field {
    fn new(app: &mut TestAppContext, props: StepperProps) -> Result<Self, Box<dyn Error>> {
        Self::in_column(app, props, view_op(COLUMN))
    }

    /// As `new`, with `column` as the field's parent: a pressable one stands in for
    /// `calendarOverlay`'s anchor View.
    fn in_column(
        app: &mut TestAppContext,
        props: StepperProps,
        column: tansy_core::Op,
    ) -> Result<Self, Box<dyn Error>> {
        let events = Rc::new(RefCell::new(Vec::new()));
        let emitted = events.clone();
        let (view, cx) = app.add_window_view(move |window, cx| {
            surface(
                Rc::new(move |event| emitted.borrow_mut().push(event)),
                window,
                cx,
            )
        });
        let mut cx = cx.clone();
        cx.update(|window, _| window.activate_window());
        commit(
            &mut cx,
            &view,
            vec![
                column,
                tansy_core::Op::Create {
                    id: id(BEFORE),
                    kind: Kind::View(focusable()),
                },
                tansy_core::Op::Create {
                    id: id(DATE),
                    kind: Kind::Stepper(Box::new(props)),
                },
                tansy_core::Op::Create {
                    id: id(AFTER),
                    kind: Kind::View(focusable()),
                },
                append(COLUMN, BEFORE),
                append(COLUMN, DATE),
                append(COLUMN, AFTER),
                append(0, COLUMN),
            ],
        )?;
        let mut field = Self { view, cx, events };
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
        self.key_with(
            name,
            Modifiers {
                shift,
                ..Modifiers::default()
            },
            held,
        );
    }

    fn key_with(&mut self, name: &str, modifiers: Modifiers, held: bool) {
        let mut characters = name.chars();
        let key_char = match (characters.next(), characters.next()) {
            (Some(_), None) => Some(name.to_owned()),
            _ => None,
        };
        let keystroke = gpui::Keystroke {
            modifiers,
            key: name.to_owned(),
            key_char,
        };
        self.cx.simulate_event(gpui::KeyDownEvent {
            keystroke: keystroke.clone(),
            is_held: held,
            prefer_character_input: false,
        });
        self.cx.simulate_event(gpui::KeyUpEvent { keystroke });
    }

    fn keys(&mut self, names: &[&str]) {
        for name in names {
            self.chord(name, false, false);
        }
    }

    fn shift_tab(&mut self) {
        self.chord("tab", true, false);
    }

    fn read<R>(&mut self, read: impl FnOnce(&Surface) -> R) -> R {
        self.cx.update(|_, cx| read(self.view.read(cx)))
    }

    fn value(&mut self) -> i32 {
        let value = self
            .read(|surface| {
                surface
                    .tree
                    .stepper_state(id(DATE))
                    .map(tansy_core::StepperState::value)
            })
            .unwrap_or_else(|| unreachable!("the field is mounted"));
        // Core keeps date values integral and in range.
        #[allow(clippy::cast_possible_truncation)]
        let value = value as i32;
        value
    }

    fn date(&mut self) -> CivilDate {
        let value = self.value();
        civil(value)
    }

    fn target(&mut self) -> Option<NodeId> {
        self.read(|surface| surface.renderer.focus_target())
    }

    fn segment(&mut self) -> Option<DateSegment> {
        self.read(|surface| surface.renderer.date_cursor(id(DATE)))
            .map(|(segment, _)| segment)
    }

    /// The buffer's (number, length), `None` without one.
    fn pending(&mut self) -> Option<(i32, u8)> {
        self.read(|surface| surface.renderer.date_cursor(id(DATE)))
            .and_then(|(_, pending)| pending)
            .map(|pending| (pending.number(), pending.len()))
    }

    fn deadline(&mut self) -> Option<u64> {
        self.read(|surface| surface.renderer.date_deadline())
    }

    fn timer_starts(&mut self) -> usize {
        self.read(|surface| surface.date_timer.starts)
    }

    fn frames(&mut self) -> u64 {
        self.read(|surface| surface.renderer.frames())
    }

    fn wake(&mut self, millis: u64) {
        self.cx
            .executor()
            .advance_clock(Duration::from_millis(millis));
        self.cx.run_until_parked();
    }

    fn redraw(&mut self) {
        self.cx.update(|window, _| window.refresh());
        self.cx.run_until_parked();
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
            .map(|(row, _)| row.text)
            .collect()
    }

    fn segment_centre(&mut self, segment: DateSegment) -> Result<Point<Pixels>, Box<dyn Error>> {
        let (rects, _) = self
            .read(|surface| surface.renderer.date_segments(id(DATE)))
            .ok_or("recorded segments")?;
        Ok(rects.get(segment).center())
    }

    fn arrows(&mut self) -> Result<Bounds<Pixels>, Box<dyn Error>> {
        Ok(self
            .read(|surface| surface.renderer.stepper_geometry(&surface.tree, id(DATE)))
            .ok_or("arrow geometry")?
            .0)
    }

    fn down(&mut self, position: Point<Pixels>) {
        self.cx
            .simulate_mouse_down(position, MouseButton::Left, Modifiers::default());
    }

    fn up(&mut self, position: Point<Pixels>) {
        self.cx
            .simulate_mouse_up(position, MouseButton::Left, Modifiers::default());
    }

    fn click(&mut self, position: Point<Pixels>) {
        self.down(position);
        self.up(position);
    }

    fn centre_of(&mut self, node: u64) -> Result<Point<Pixels>, Box<dyn Error>> {
        Ok(self
            .read(|surface| surface.renderer.painted_bounds(id(node)))
            .ok_or("painted")?
            .center())
    }

    fn commit(&mut self, ops: Vec<tansy_core::Op>) -> Result<(), tansy_core::ApplyError> {
        commit(&mut self.cx, &self.view, ops)
    }
}

fn view_op(node: u64) -> tansy_core::Op {
    view(
        node,
        styled(Style {
            align: Some(tansy_core::Align::Start),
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
    assert_eq!(field.target(), Some(id(BEFORE)));
    field.keys(&["tab"]);
    assert_eq!(field.target(), Some(id(DATE)));
    assert_eq!(field.segment(), Some(DateSegment::Month));
    // Inner Tab moves between segments in pattern order and keeps focus.
    field.keys(&["tab"]);
    assert_eq!(
        (field.target(), field.segment()),
        (Some(id(DATE)), Some(DateSegment::Day))
    );
    field.keys(&["tab"]);
    assert_eq!(field.segment(), Some(DateSegment::Year));
    // At the last segment Tab traverses to the next focusable (R3).
    field.keys(&["tab"]);
    assert_eq!(field.target(), Some(id(AFTER)));
    assert_eq!(field.segment(), None, "a blurred field keeps no cursor");
    // Shift-Tab entry selects the last segment, then walks back to the first.
    field.shift_tab();
    assert_eq!(
        (field.target(), field.segment()),
        (Some(id(DATE)), Some(DateSegment::Year))
    );
    field.shift_tab();
    assert_eq!(field.segment(), Some(DateSegment::Day));
    field.shift_tab();
    assert_eq!(field.segment(), Some(DateSegment::Month));
    field.shift_tab();
    assert_eq!(field.target(), Some(id(BEFORE)));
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
    assert_eq!(field.target(), Some(id(DATE)));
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
    assert_eq!(field.target(), Some(id(AFTER)));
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
    field.key_with("down", alt, false);
    assert_eq!(ymd(field.date()), (2026, 11, 14));
    field.key_with("down", cmd, false);
    assert_eq!(ymd(field.date()), (2026, 11, 13));
    field.key_with("up", alt, true);
    assert_eq!(ymd(field.date()), (2026, 11, 14), "an OS repeat steps too");
    field.key_with("up", cmd, false);
    assert_eq!(ymd(field.date()), (2026, 11, 15));
    assert_eq!(field.segment(), Some(DateSegment::Day));
    // As plain Up does, the chord commits pending digits, then steps their segment.
    field.keys(&["2"]);
    field.key_with("up", alt, false);
    assert_eq!(ymd(field.date()), (2026, 11, 3));
    assert_eq!(field.pending(), None);
    // Alt and Cmd together step as either alone does (CUA-3 C3-4).
    let alt_cmd = Modifiers {
        alt: true,
        platform: true,
        ..Modifiers::default()
    };
    field.key_with("down", alt_cmd, false);
    assert_eq!(ymd(field.date()), (2026, 11, 2));
    field.key_with("up", alt_cmd, true);
    assert_eq!(ymd(field.date()), (2026, 11, 3));
    assert_eq!(field.changes().len(), 8);
    // Other chords keep no field meaning: Alt+Left, Control+Down, Control+Cmd+Down,
    // Shift+Alt+Down, Shift+Alt+Cmd+Down and Fn+Alt+Cmd+Down neither step nor move
    // the segment.
    field.key_with("left", alt, false);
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
        field.key_with("down", chord, false);
    }
    assert_eq!(ymd(field.date()), (2026, 11, 3));
    assert_eq!(field.segment(), Some(DateSegment::Day));
    assert_eq!(field.target(), Some(id(DATE)));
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
        assert_eq!(field.target(), Some(id(DATE)), "{name}");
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
    assert_eq!(field.target(), Some(id(AFTER)));
    assert_eq!(field.date().year, 5);
    assert_eq!(field.deadline(), None);
    // Blur by a press elsewhere commits.
    field.shift_tab();
    field.keys(&["7"]);
    assert_eq!(field.pending(), Some((7, 1)));
    let after = field.centre_of(AFTER)?;
    field.click(after);
    assert_eq!((field.target(), field.date().year), (Some(id(AFTER)), 7));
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
        tansy_core::Op::Remove {
            parent: id(COLUMN),
            child: id(DATE),
        },
        tansy_core::Op::Destroy { id: id(DATE) },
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
        .read(|surface| {
            surface
                .tree
                .stepper_state(id(DATE))
                .map(tansy_core::StepperState::revision)
        })
        .ok_or("a stepper")?;
    let replaced = epoch(2030, 6, 6);
    field.commit(vec![tansy_core::Op::SetStepperValue(Box::new(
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

#[test]
fn a_press_selects_its_segment_and_commits_pending_digits() -> TestResult {
    let mut app = TestAppContext::single();
    let mut field = Field::new(&mut app, date(nov_15()))?;
    let day = field.segment_centre(DateSegment::Day)?;
    field.click(day);
    assert_eq!(field.target(), Some(id(DATE)));
    assert_eq!(field.segment(), Some(DateSegment::Day));
    // Pointer focus is not keyboard-visible.
    assert!(!field.read(|surface| surface.renderer.focus_ring_on(id(DATE))));
    field.keys(&["2"]);
    assert_eq!(field.pending(), Some((2, 1)));
    let year = field.segment_centre(DateSegment::Year)?;
    field.click(year);
    assert_eq!(ymd(field.date()), (2026, 11, 2));
    assert_eq!(
        (field.segment(), field.pending()),
        (Some(DateSegment::Year), None)
    );
    // A press between segments selects the nearest one: just left of the year's
    // glyphs is the year.
    let left_of_year = point(year.x - px(12.0), year.y);
    field.keys(&["left"]);
    field.click(left_of_year);
    assert_eq!(field.segment(), Some(DateSegment::Year));
    Ok(())
}

/// The column as a pressable, non-focusable View: `calendarOverlay`'s anchor.
fn pressable_column() -> tansy_core::Op {
    view(
        COLUMN,
        Props {
            press: true,
            style: Style {
                align: Some(tansy_core::Align::Start),
                ..Style::default()
            }
            .into(),
            ..Props::default()
        },
    )
}

impl Field {
    /// Presses the column received since the log was last cleared.
    fn column_presses(&mut self) -> usize {
        self.events
            .borrow()
            .iter()
            .filter(|event| event.node == id(COLUMN) && event.kind == EventKind::Press)
            .count()
    }
}

#[test]
fn a_segment_press_selects_it_and_still_presses_the_ancestor() -> TestResult {
    let mut app = TestAppContext::single();
    let mut field = Field::in_column(&mut app, date(nov_15()), pressable_column())?;
    let day = field.segment_centre(DateSegment::Day)?;
    field.down(day);
    // The press focuses the field without a ring and selects the segment at once.
    assert_eq!(field.target(), Some(id(DATE)));
    assert_eq!(field.segment(), Some(DateSegment::Day));
    assert!(!field.read(|surface| surface.renderer.focus_ring_on(id(DATE))));
    // Press-down delivers nothing; the release completes the anchor's press.
    assert_eq!(field.column_presses(), 0);
    field.up(day);
    assert_eq!(field.column_presses(), 1, "the anchor's press activates");
    // A second press on another segment commits a pending digit and presses again.
    field.keys(&["2"]);
    assert_eq!(field.pending(), Some((2, 1)));
    let year = field.segment_centre(DateSegment::Year)?;
    field.click(year);
    assert_eq!(ymd(field.date()), (2026, 11, 2));
    assert_eq!(field.segment(), Some(DateSegment::Year));
    assert_eq!(field.column_presses(), 2);
    assert_eq!(
        field.value(),
        epoch(2026, 11, 2),
        "the text press never steps"
    );
    Ok(())
}

#[test]
fn an_arrow_press_steps_and_never_presses_the_ancestor() -> TestResult {
    let mut app = TestAppContext::single();
    let mut field = Field::in_column(&mut app, date(nov_15()), pressable_column())?;
    let arrows = field.arrows()?;
    let up = point(
        arrows.center().x,
        arrows.origin.y + arrows.size.height / 4.0,
    );
    field.click(up);
    assert_eq!(field.target(), Some(id(DATE)));
    assert_eq!(ymd(field.date()), (2026, 12, 15));
    assert_eq!(field.column_presses(), 0, "an arrow press is consumed");
    // Held: the hold repeats natively and the release still presses nothing.
    field.down(up);
    field.wake(500);
    field.up(up);
    assert_eq!(ymd(field.date()), (2027, 2, 15));
    assert_eq!(field.column_presses(), 0);
    // A disabled field consumes a text press too: nothing under it activates.
    let mut disabled = Field::in_column(
        &mut app,
        StepperProps {
            disabled: true,
            ..date(nov_15())
        },
        pressable_column(),
    )?;
    let day = disabled.segment_centre(DateSegment::Day)?;
    disabled.click(day);
    assert_eq!(disabled.column_presses(), 0);
    Ok(())
}

#[test]
fn a_press_between_the_bezel_and_the_arrows_only_focuses_the_field() -> TestResult {
    let mut app = TestAppContext::single();
    let mut field = Field::in_column(&mut app, date(nov_15()), pressable_column())?;
    let arrows = field.arrows()?;
    // C3-5: the 3.25 pt gap from the bezel's right edge (the leaf less the 23.25 pt
    // arrow column) to the arrows' 20 pt hit area.
    let gap = point(arrows.origin.x - px(1.5), arrows.center().y);
    let bezel_right = arrows.right() - px(23.25);
    assert!(gap.x > bezel_right && gap.x < arrows.origin.x);
    // An unfocused field takes focus, as `NSWindow` gives a clicked control first
    // responder, and nothing else happens: no step and no ancestor press on release.
    assert_eq!(field.target(), None);
    field.click(gap);
    assert_eq!(field.target(), Some(id(DATE)));
    assert_eq!(field.value(), epoch(2026, 11, 15));
    assert_eq!(field.column_presses(), 0, "a gap press is consumed");
    // A focused field keeps its selected segment.
    let day = field.segment_centre(DateSegment::Day)?;
    field.click(day);
    assert_eq!(field.segment(), Some(DateSegment::Day));
    assert_eq!(field.column_presses(), 1);
    field.click(gap);
    assert_eq!(field.segment(), Some(DateSegment::Day));
    assert_eq!(field.value(), epoch(2026, 11, 15));
    assert_eq!(field.column_presses(), 1);
    // Just left of the gap is still the text: the nearest segment and the anchor.
    field.click(point(bezel_right - px(0.5), gap.y));
    assert_eq!(field.segment(), Some(DateSegment::Year));
    assert_eq!(field.column_presses(), 2);
    Ok(())
}

#[test]
fn arrows_step_the_selected_segment_and_a_hold_stops_at_max() -> TestResult {
    let mut app = TestAppContext::single();
    let max = epoch(2026, 11, 20);
    let mut field = Field::new(
        &mut app,
        StepperProps {
            min: f64::from(tansy_core::MIN_DAY),
            max: f64::from(max),
            ..controlled(nov_15())
        },
    )?;
    let arrows = field.arrows()?;
    let up = point(
        arrows.center().x,
        arrows.origin.y + arrows.size.height / 4.0,
    );
    let down = point(
        arrows.center().x,
        arrows.bottom() - arrows.size.height / 4.0,
    );
    // Unfocused: the first segment (the month), clamped to max.
    field.click(down);
    assert_eq!(field.target(), Some(id(DATE)));
    assert_eq!(ymd(field.date()), (2026, 10, 15));
    // Focused on the day: the arrows step the day, and a held arrow repeats on it until
    // max, where it stops (no further wake).
    let day = field.segment_centre(DateSegment::Day)?;
    field.click(day);
    field.click(up);
    assert_eq!(ymd(field.date()), (2026, 10, 16));
    let revision = field
        .read(|surface| {
            surface
                .tree
                .stepper_state(id(DATE))
                .map(tansy_core::StepperState::revision)
        })
        .ok_or("a stepper")?;
    field.commit(vec![tansy_core::Op::SetStepperValue(Box::new(
        StepperValueRequest::new(id(DATE), revision, f64::from(epoch(2026, 11, 16)))?,
    ))])?;
    field.down(up);
    assert_eq!(ymd(field.date()), (2026, 11, 17));
    // The hold keeps the segment of its press-down even if a key moves the cursor to
    // the month (whose step would clamp straight to max).
    field.keys(&["left"]);
    assert_eq!(field.segment(), Some(DateSegment::Month));
    field.wake(500);
    assert_eq!(ymd(field.date()), (2026, 11, 18));
    field.wake(100);
    assert_eq!(ymd(field.date()), (2026, 11, 19));
    field.wake(100);
    assert_eq!(ymd(field.date()), (2026, 11, 20));
    assert!(
        field
            .read(|surface| surface.renderer.stepper_deadline())
            .is_none(),
        "an arrow at its bound stops repeating"
    );
    field.wake(1_000);
    assert_eq!(field.value(), max);
    field.up(up);
    Ok(())
}

#[test]
fn date_arrows_never_dim_at_the_bounds_and_a_step_there_is_a_no_op() -> TestResult {
    let mut app = TestAppContext::single();
    let face_halves = |field: &mut Field| {
        field.cx.update(|window, _| {
            window
                .painted_quads()
                .into_iter()
                .filter(|quad| {
                    let color: Option<Hsla> = quad.background.as_solid();
                    color == Some(LIGHT.disabled_face)
                })
                .count()
        })
    };
    let mut at_max = Field::new(&mut app, bounded(nov_15(), tansy_core::MIN_DAY, nov_15()))?;
    assert_eq!(face_halves(&mut at_max), 0, "Up stays drawn at max");
    let arrows = at_max.arrows()?;
    let up = point(
        arrows.center().x,
        arrows.origin.y + arrows.size.height / 4.0,
    );
    at_max.click(up);
    assert_eq!(at_max.value(), nov_15(), "a step at the bound does nothing");
    assert!(at_max.changes().is_empty());
    at_max.redraw();
    assert_eq!(face_halves(&mut at_max), 0);
    let mut at_min = Field::new(&mut app, bounded(nov_15(), nov_15(), tansy_core::MAX_DAY))?;
    assert_eq!(face_halves(&mut at_min), 0, "Down stays drawn at min");
    // A disabled date field still draws its whole face disabled.
    let mut disabled = Field::new(
        &mut app,
        StepperProps {
            disabled: true,
            ..date(nov_15())
        },
    )?;
    assert_eq!(face_halves(&mut disabled), 1);
    Ok(())
}

#[test]
fn a_disabled_field_refuses_focus_keys_and_presses() -> TestResult {
    let mut app = TestAppContext::single();
    let mut field = Field::new(
        &mut app,
        StepperProps {
            disabled: true,
            ..date(nov_15())
        },
    )?;
    field.keys(&["tab", "tab"]);
    assert_eq!(
        field.target(),
        Some(id(AFTER)),
        "Tab skips a disabled field"
    );
    let arrows = field.arrows()?;
    let day = field.segment_centre(DateSegment::Day)?;
    field.click(day);
    field.click(arrows.center());
    field.keys(&["1", "up"]);
    assert_eq!(field.date(), civil(nov_15()));
    assert_eq!(field.segment(), None);
    assert_eq!(field.timer_starts(), 0);
    // Disabling a field with pending digits drops them.
    let mut field = Field::focused(&mut app, date(nov_15()))?;
    field.keys(&["1"]);
    field.commit(vec![tansy_core::Op::Patch {
        id: id(DATE),
        props: PropsPatch {
            slider: Some(Box::new(SliderPatch {
                disabled: Patch::Set(true),
                ..SliderPatch::default()
            })),
            ..PropsPatch::default()
        },
    }])?;
    assert_eq!(field.deadline(), None);
    assert_eq!(field.date(), civil(nov_15()));
    assert!(field.changes().is_empty());
    Ok(())
}

#[test]
fn the_field_registers_no_text_input_handler() -> TestResult {
    let mut app = TestAppContext::single();
    let mut field = Field::focused(&mut app, date(nov_15()))?;
    assert_eq!(field.target(), Some(id(DATE)));
    assert_eq!(
        field.read(|surface| surface.renderer.focused_input(&surface.tree)),
        None
    );
    // A full-width digit is not a digit of the en-US locale.
    field.keys(&["\u{ff11}"]);
    assert_eq!(field.pending(), None);
    assert_eq!(field.date(), civil(nov_15()));
    Ok(())
}

#[test]
fn everything_works_and_repaints_with_js_blocked() -> TestResult {
    let mut app = TestAppContext::single();
    // Controlled: JS would echo every change, but no reply batch ever arrives.
    let mut field = Field::focused(&mut app, controlled(nov_15()))?;
    field.keys(&["up"]);
    assert_eq!(field.text(), ["12/15/2026"]);
    field.keys(&["0"]);
    assert_eq!(field.text(), ["0/15/2026"]);
    field.wake(500);
    assert_eq!(
        field.text(),
        ["12/15/2026"],
        "an all-zero buffer keeps the value"
    );
    field.keys(&["4"]);
    assert_eq!(field.text(), ["4/15/2026"]);
    field.keys(&["1"]);
    field.wake(500);
    assert_eq!(field.text(), ["1/15/2026"]);
    let arrows = field.arrows()?;
    let up = point(
        arrows.center().x,
        arrows.origin.y + arrows.size.height / 4.0,
    );
    field.down(up);
    field.wake(500);
    field.up(up);
    assert_eq!(field.text(), ["3/15/2026"], "a held arrow repeats natively");
    assert_eq!(field.changes().len(), 5);
    Ok(())
}

#[test]
fn shift_tab_out_does_not_change_a_later_pointer_entry() -> TestResult {
    let mut app = TestAppContext::single();
    let mut field = Field::focused(&mut app, date(nov_15()))?;
    // Shift-Tab out of the field's first segment, then press its Up arrow: the press
    // focuses the field, whose arrows step the first segment (the month), not the
    // last one a Shift-Tab entry would select.
    field.shift_tab();
    assert_eq!(field.target(), Some(id(BEFORE)));
    let arrows = field.arrows()?;
    let up = point(
        arrows.center().x,
        arrows.origin.y + arrows.size.height / 4.0,
    );
    field.click(up);
    assert_eq!(field.target(), Some(id(DATE)));
    assert_eq!(ymd(field.date()), (2026, 12, 15));
    assert_eq!(field.segment(), Some(DateSegment::Month));
    Ok(())
}

/// One input of an NP-1 row (`/tmp/tansy-np1/REPORT.md`).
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
        let mut locale = tansy_core::Locale::en_us();
        locale.tag = "en-BD".into();
        locale.date_pattern = "dd/MM/y".into();
        locale.validate()?;
        let locale = Arc::new(locale);
        field.cx.update(|_, cx| {
            field.view.update(cx, |surface, cx| {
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
    assert_eq!(field.target(), Some(id(AFTER)));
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
