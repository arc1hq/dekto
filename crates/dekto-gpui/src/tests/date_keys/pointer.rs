//! Date field presses and arrows: segment selection, stepping with carry, disabled
//! fields, and native edits with JS blocked.
use super::*;

#[test]
fn a_press_selects_its_segment_and_commits_pending_digits() -> TestResult {
    let mut app = TestAppContext::single();
    let mut field = Field::new(&mut app, date(nov_15()))?;
    let day = field.segment_centre(DateSegment::Day)?;
    field.click(day);
    assert_eq!(field.focus_target(), Some(id(DATE)));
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
fn pressable_column() -> dekto_core::Op {
    view(
        COLUMN,
        Props {
            press: true,
            style: Style {
                align: Some(dekto_core::Align::Start),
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
    field.press(day);
    // The press focuses the field without a ring and selects the segment at once.
    assert_eq!(field.focus_target(), Some(id(DATE)));
    assert_eq!(field.segment(), Some(DateSegment::Day));
    assert!(!field.read(|surface| surface.renderer.focus_ring_on(id(DATE))));
    // Press-down delivers nothing; the release completes the anchor's press.
    assert_eq!(field.column_presses(), 0);
    field.release(day);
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
    assert_eq!(field.focus_target(), Some(id(DATE)));
    assert_eq!(ymd(field.date()), (2026, 12, 15));
    assert_eq!(field.column_presses(), 0, "an arrow press is consumed");
    // Held: the hold repeats natively and the release still presses nothing.
    field.press(up);
    field.wake(500);
    field.release(up);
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
    assert_eq!(field.focus_target(), None);
    field.click(gap);
    assert_eq!(field.focus_target(), Some(id(DATE)));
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
            min: f64::from(dekto_core::MIN_DAY),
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
    assert_eq!(field.focus_target(), Some(id(DATE)));
    assert_eq!(ymd(field.date()), (2026, 10, 15));
    // Focused on the day: the arrows step the day, and a held arrow repeats on it until
    // max, where it stops (no further wake).
    let day = field.segment_centre(DateSegment::Day)?;
    field.click(day);
    field.click(up);
    assert_eq!(ymd(field.date()), (2026, 10, 16));
    let revision = field
        .read_with(|surface, cx| {
            surface
                .tree(cx)
                .stepper_state(id(DATE))
                .map(dekto_core::StepperState::revision)
        })
        .ok_or("a stepper")?;
    field.commit(vec![dekto_core::Op::SetStepperValue(Box::new(
        StepperValueRequest::new(id(DATE), revision, f64::from(epoch(2026, 11, 16)))?,
    ))])?;
    field.press(up);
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
    field.release(up);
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
    let mut at_max = Field::new(&mut app, bounded(nov_15(), dekto_core::MIN_DAY, nov_15()))?;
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
    let mut at_min = Field::new(&mut app, bounded(nov_15(), nov_15(), dekto_core::MAX_DAY))?;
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
        field.focus_target(),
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
    field.commit(vec![dekto_core::Op::Patch {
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
    assert_eq!(field.focus_target(), Some(id(DATE)));
    assert_eq!(
        field.read_with(|surface, cx| surface.renderer.focused_input(surface.tree(cx))),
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
    field.press(up);
    field.wake(500);
    field.release(up);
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
    assert_eq!(field.focus_target(), Some(id(BEFORE)));
    let arrows = field.arrows()?;
    let up = point(
        arrows.center().x,
        arrows.origin.y + arrows.size.height / 4.0,
    );
    field.click(up);
    assert_eq!(field.focus_target(), Some(id(DATE)));
    assert_eq!(ymd(field.date()), (2026, 12, 15));
    assert_eq!(field.segment(), Some(DateSegment::Month));
    Ok(())
}
