use super::*;

fn look(font_size: f32, arrows: bool) -> Look {
    Look {
        font_size: px(font_size),
        weight: FontWeight::NORMAL,
        color: None,
        arrows,
    }
}

/// `value` on the pixel grid of a screen of `scale`, as the layout and the scene place it.
fn on_grid(value: Pixels, scale: f32) -> Pixels {
    px(super::super::layout::device(f32::from(value), scale) / scale)
}

fn at_origin(frame: gpui::Size<Pixels>) -> Bounds<Pixels> {
    Bounds::new(point(px(0.0), px(0.0)), frame)
}

/// What an offscreen `NSDatePicker` measures on macOS 27.2 for one date pattern, at 2x: the
/// frame's width and the right end of the bezel with its stepper, then the frame's width
/// without (hue-12's probe).
struct Measured {
    pattern: &'static str,
    frame: f32,
    bezel_right: f32,
    field: f32,
}

const REGULAR: [Measured; 4] = [
    Measured {
        pattern: "dd/MM/yyyy",
        frame: 98.0,
        bezel_right: 78.0,
        field: 78.0,
    },
    Measured {
        pattern: "dd.MM.yyyy",
        frame: 97.5,
        bezel_right: 77.5,
        field: 77.5,
    },
    Measured {
        pattern: "yyyy-MM-dd",
        frame: 102.5,
        bezel_right: 82.5,
        field: 82.5,
    },
    Measured {
        pattern: "yyyy. MM. dd.",
        frame: 108.5,
        bezel_right: 88.5,
        field: 88.5,
    },
];

/// The frame, the bezel and the arrow face have `NSDatePicker`'s places in every field order,
/// to the pixel of a 2x screen: the bezel ends 2.75 pt after the last digit, and not on it as
/// desk-23 saw. The widths are the advances of the 13 pt system font, because GPUI's test
/// shaper has fixed ones.
#[test]
fn the_regular_field_has_nsdatepickers_places_in_every_order() {
    let arrowed = look(13.0, true);
    let field = look(13.0, false);
    for measured in REGULAR {
        let Measured { pattern, .. } = measured;
        let text: f32 = pattern
            .chars()
            .map(|part| advance_13(if part.is_alphabetic() { '0' } else { part }))
            .sum();
        let natural = intrinsic(px(text), &arrowed);
        assert_eq!(natural.height, px(26.0), "{pattern}");
        let width = on_grid(natural.width, 2.0);
        assert_eq!(width, px(measured.frame), "{pattern}: the frame");
        let frame = at_origin(size(width, natural.height));
        let drawn = snapped(bezel(frame, &arrowed), |value| on_grid(value, 2.0));
        assert_eq!(
            drawn,
            Bounds::new(
                point(px(0.0), px(1.0)),
                size(px(measured.bezel_right), px(24.0))
            ),
            "{pattern}: the bezel"
        );
        let last_digit = TEXT_INSET.left + text;
        assert!(
            f32::from(drawn.right()) - last_digit >= 2.0,
            "{pattern}: the line at {drawn:?} touches the text's end at {last_digit}"
        );
        // `AppKit`'s face starts 7.5 pt after the bezel and stands half a point out of the frame.
        assert_eq!(
            arrow_face(frame, &arrowed),
            Bounds::new(
                point(px(measured.bezel_right + 7.5), px(3.0)),
                size(px(13.0), px(20.0))
            ),
            "{pattern}: the arrow face"
        );
        let natural = intrinsic(px(text), &field);
        assert_eq!(natural.height, px(21.0), "{pattern}");
        assert_eq!(
            on_grid(natural.width, 2.0),
            px(measured.field),
            "{pattern}: the frame without arrows"
        );
    }
}

/// Without arrows the bezel is drawn 1 pt outside the frame: for `NSDatePicker`'s frame of
/// 79 × 21 it is 81 × 23 (CUA-3 C3-2; hue-12's probe sees the same outset on macOS 27.2).
#[test]
fn the_field_only_bezel_is_drawn_a_point_outside_the_frame() {
    let frame = at_origin(size(px(79.0), px(21.0)));
    assert_eq!(
        bezel(frame, &look(13.0, false)),
        Bounds::new(point(px(-1.0), px(-1.0)), size(px(81.0), px(23.0)))
    );
}

/// Where the digits' feet stand in a field without arrows, on a screen of `scale`: the system
/// font's line (`CoreText`'s ascent and descent) centred in the line's box, as
/// `DateRow::paint` places it, and rounded to a pixel as GPUI rounds a glyph.
fn field_baseline(font_size: f32, scale: f32) -> Pixels {
    let field = look(font_size, false);
    let snap = |value: Pixels| on_grid(value, scale);
    let line_height = snap(field.line_height());
    let frame = at_origin(size(px(70.0), intrinsic(px(60.0), &field).height));
    let origin = field.text_origin(frame, line_height, snap);
    let ascent = font_size * 0.966_796_9;
    let descent = font_size * 0.211_425_78;
    snap(origin.y + (line_height - px(ascent + descent)) / 2.0 + px(ascent))
}

/// The digits of a field without arrows stand where `NSDatePicker`'s do: their feet are 15.5 pt
/// down its 21 pt at the regular size and 13.5 pt down its 19 pt at the small one. desk-23 saw
/// ours 1.5 and 1 pt higher. On a 1x screen the line lies on the whole point nearest to it.
#[test]
fn the_field_only_digits_stand_on_nsdatepickers_baseline() {
    assert_eq!(field_baseline(13.0, 2.0), px(15.5));
    assert_eq!(field_baseline(11.0, 2.0), px(13.5));
    assert_eq!(field_baseline(13.0, 1.0), px(16.0));
    assert_eq!(field_baseline(11.0, 1.0), px(14.0));
}

/// The regular column in a 98 pt frame: the hit area runs from 3.5 pt left of the face to the
/// frame's edge, over its whole height; the bezel is 24 pt tall and 20 pt short of the frame.
#[test]
fn the_regular_arrow_column_has_its_hit_area_corner_and_chevrons() {
    let regular = look(13.0, true);
    let frame = at_origin(size(px(98.0), px(26.0)));
    assert_eq!(
        arrow_hit(frame, &regular),
        Bounds::new(point(px(82.0), px(0.0)), size(px(16.0), px(26.0)))
    );
    assert_eq!(
        bezel(frame, &regular),
        Bounds::new(point(px(0.0), px(1.0)), size(px(78.0), px(24.0)))
    );
    // C4-2: `AppKit`'s regular corner fits 6.25, the small one 6.5, and the fit reads
    // Dekto's known corners 0.25 low; both sizes take 6.5, the field-only form 6.
    assert_eq!(regular.bezel_radius(), px(6.5));
    assert_eq!(look(13.0, false).bezel_radius(), px(6.0));
    let chevrons = REGULAR_ARROWS.chevron_width;
    assert!((regular.arrow_metrics().chevron_width - chevrons).abs() < 1e-6);
    // N2: the fill is 16 pt tall at 13 pt.
    assert!((FILL_HEIGHT * regular.ratio() - 16.0).abs() < 1e-3);
}

/// The small size (11 pt) on macOS 27.2: `NSDatePicker`'s frame is 84 pt wide with its stepper
/// and 67 without, its bezel ends 17 pt before the frame and its 11 × 16 face starts 7 pt after
/// the bezel and stands 1 pt out of the frame. `AppKit` sets the small digits about a point
/// closer together than their advances, so our widths are a point more. The bezel fills the
/// 22 pt frame (CUA-4 C4-3), 3 pt above and below the face.
#[test]
fn the_small_arrow_column_is_nsdatepickers_small_one() {
    let small = look(11.0, true);
    let text = 8.0 * 6.993 + 2.0 * 3.416;
    let natural = intrinsic(px(text), &small);
    assert!(
        (f32::from(natural.width) - 84.0).abs() <= 1.1,
        "{natural:?}"
    );
    assert_eq!(natural.height, px(22.0));
    let field = intrinsic(px(text), &look(11.0, false));
    assert!((f32::from(field.width) - 67.0).abs() <= 1.1, "{field:?}");
    assert_eq!(field.height, px(19.0));
    let frame = at_origin(size(px(84.0), px(22.0)));
    assert_eq!(
        bezel(frame, &small),
        Bounds::new(point(px(0.0), px(0.0)), size(px(67.0), px(22.0)))
    );
    assert_eq!(
        arrow_face(frame, &small),
        Bounds::new(point(px(74.0), px(3.0)), size(px(11.0), px(16.0)))
    );
    // The small `NSStepper` is 17 pt wide, 3 pt more than its face on each side.
    assert_eq!(
        arrow_hit(frame, &small),
        Bounds::new(point(px(71.0), px(0.0)), size(px(13.0), px(22.0)))
    );
    assert_eq!(small.bezel_radius(), px(6.5));
    assert!((small.arrow_metrics().chevron_width - 7.5).abs() < 1e-6);
    // Below 12 pt the small anchor scales, from 12 pt the regular one.
    assert_eq!(ArrowMetrics::of(11.0), SMALL_ARROWS);
    assert_eq!(ArrowMetrics::of(13.0), REGULAR_ARROWS);
    assert!((ArrowMetrics::of(5.5).face.height - 8.0).abs() < 1e-6);
    assert!((ArrowMetrics::of(26.0).face.height - 40.0).abs() < 1e-6);
    assert!((ArrowMetrics::of(12.0).face.height - 20.0 * 12.0 / 13.0).abs() < 1e-5);
    // The inset scales with its anchor: none below 12 pt, 1 pt × size/13 from it.
    assert!(ArrowMetrics::of(5.5).bezel_inset.abs() < 1e-6);
    assert!((ArrowMetrics::of(26.0).bezel_inset - 2.0).abs() < 1e-6);
}

/// One digit of the 13 pt system font with tabular digits (`CoreText`, macOS 27.2).
const DIGIT_13: f32 = 8.112;

/// `CoreText` advances of that font.
fn advance_13(character: char) -> f32 {
    match character {
        '0'..='9' => DIGIT_13,
        '/' => 3.885,
        '.' => 3.783,
        '-' => 6.056,
        ' ' => 3.580,
        _ => unreachable!("test text holds digits and separators"),
    }
}

/// `text` shaped as one LTR run with `advance` per character.
fn line(text: &str, advance: impl Fn(char) -> f32) -> LineLayout {
    let mut x = 0.0;
    let glyphs = text
        .char_indices()
        .map(|(index, character)| {
            let glyph = gpui::ShapedGlyph {
                id: gpui::GlyphId(0),
                position: point(px(x), px(0.0)),
                index,
                is_emoji: false,
            };
            x += advance(character);
            glyph
        })
        .collect();
    LineLayout {
        font_size: px(13.0),
        width: px(x),
        ascent: px(12.0),
        descent: px(3.0),
        runs: vec![gpui::ShapedRun {
            font_id: gpui::FontId(0),
            glyphs,
        }],
        len: text.len(),
    }
}

fn slots(format: &Format, date: CivilDate, pending: Option<PendingShown>) -> (String, Slots) {
    let (text, ranges) = format.display(date, pending);
    let layout = line(&text, advance_13);
    let slots = Slots::new(&layout, &format.pieces(&ranges), px(DIGIT_13));
    (text, slots)
}

/// hue-10 drew `NSDatePicker` off screen in locales of each field order and selected each
/// segment in turn. These are the fills' edges from its frame's left, to 0.25 pt, in the
/// order of the pattern: 2026-11-17, whose month and day have two digits each.
#[test]
fn a_date_lays_out_as_nsdatepicker_does_in_every_field_order()
-> Result<(), Box<dyn std::error::Error>> {
    let date = CivilDate {
        year: 2026,
        month: 11,
        day: 17,
    };
    for (pattern, text, fills) in [
        (
            "M/d/y",
            "11/17/2026",
            [(1.5, 19.5), (21.5, 40.0), (41.5, 76.0)],
        ),
        (
            "d/M/y",
            "17/11/2026",
            [(1.5, 19.5), (21.5, 40.0), (41.5, 76.0)],
        ),
        (
            "d.M.y",
            "17.11.2026",
            [(1.5, 19.5), (21.5, 39.5), (41.5, 76.0)],
        ),
        (
            "d-M-y",
            "17-11-2026",
            [(1.5, 19.5), (24.0, 42.0), (46.0, 80.5)],
        ),
        (
            "y-MM-dd",
            "2026-11-17",
            [(1.5, 36.0), (40.0, 58.0), (62.5, 80.5)],
        ),
        (
            "y/M/d",
            "2026/11/17",
            [(1.5, 36.0), (38.0, 56.0), (58.0, 76.0)],
        ),
        (
            "y. M. d.",
            "2026. 11. 17.",
            [(1.5, 36.0), (41.5, 59.5), (65.0, 83.0)],
        ),
    ] {
        let mut locale = Locale::en_us();
        locale.date_pattern = pattern.into();
        locale.validate()?;
        let format = Format::new(Arc::new(locale), 1);
        let (shown, slots) = slots(&format, date, None);
        assert_eq!(shown, text);
        for (segment, (left, right)) in format.order.into_iter().zip(fills) {
            let slot = slots.segments.get(segment);
            let start = TEXT_INSET.left + f32::from(slot.start) - SEGMENT_PAD;
            let end = TEXT_INSET.left + f32::from(slot.end) + SEGMENT_PAD;
            assert!((start - left).abs() < 0.3, "{pattern} {segment:?}: {start}");
            assert!((end - right).abs() < 0.3, "{pattern} {segment:?}: {end}");
        }
        // Two-digit fields fill their slots, so no glyph moves from where it was shaped: the
        // text has the spaces of the pattern and no other (desk-22 saw "17/ 11/2026").
        for (index, _) in text.char_indices() {
            let shift = f32::from(shift_at(&slots.shifts, index));
            assert!(shift.abs() < 1e-3, "{pattern}: {shift} at byte {index}");
        }
        // The slots tile the widest text exactly, so the frame never follows the value.
        let advances: f32 = text.chars().map(advance_13).sum();
        assert!(
            (f32::from(slots.width) - advances).abs() < 1e-3,
            "{pattern}"
        );
    }
    Ok(())
}

/// N2: a pending digit right-aligns in its segment's full slot, and a narrow
/// value leaves its slot's slack on the left.
#[test]
fn a_pending_digit_right_aligns_in_the_full_slot() {
    let format = Format::new(Arc::new(Locale::en_us()), 0);
    let date = CivilDate {
        year: 2026,
        month: 1,
        day: 5,
    };
    let pending = PendingShown {
        segment: DateSegment::Day,
        number: 1,
        len: 1,
    };
    let (text, slots) = slots(&format, date, Some(pending));
    assert_eq!(text, "1/1/2026");
    let digit = DIGIT_13;
    let day = &slots.segments.day;
    assert!((f32::from(day.end - day.start) - 2.0 * digit).abs() < 1e-3);
    // The "1" of the day (byte 2) ends at its slot's right edge.
    let day_x = advance_13('1') + advance_13('/');
    let end = f32::from(shift_at(&slots.shifts, 2)) + day_x + advance_13('1');
    assert!((end - f32::from(day.end)).abs() < 1e-3, "{end} {day:?}");
    // The month's "1" too, with the slack before it.
    let month_end = f32::from(shift_at(&slots.shifts, 0)) + advance_13('1');
    assert!((month_end - 2.0 * digit).abs() < 1e-3);
    // The slash between them sits at the month slot's end, unshifted in place.
    let slash = f32::from(shift_at(&slots.shifts, 1));
    assert!(
        (slash - (2.0 * digit - advance_13('1'))).abs() < 1e-3,
        "{slash}"
    );
}

#[test]
fn decimal_pads_to_the_minimum_and_keeps_typed_zeroes() {
    let mut buffer = [0; 4];
    assert_eq!(decimal(5, 1, &mut buffer), b"5");
    assert_eq!(decimal(5, 2, &mut buffer), b"05");
    assert_eq!(decimal(12, 2, &mut buffer), b"12");
    assert_eq!(decimal(99, 1, &mut buffer), b"99");
    assert_eq!(decimal(2026, 1, &mut buffer), b"2026");
    assert_eq!(decimal(0, 1, &mut buffer), b"0");
    assert_eq!(decimal(0, 3, &mut buffer), b"000");
}

#[test]
fn display_follows_the_pattern_digits_and_literals() -> Result<(), Box<dyn std::error::Error>> {
    let mut locale = Locale::en_us();
    locale.date_pattern = "\u{200f}dd.MM.y".into();
    locale.digits = ["٠", "١", "٢", "٣", "٤", "٥", "٦", "٧", "٨", "٩"].map(Box::from);
    locale.validate()?;
    let format = Format::new(Arc::new(locale), 1);
    assert_eq!(
        format.order,
        [DateSegment::Day, DateSegment::Month, DateSegment::Year]
    );
    let date = CivilDate {
        year: 99,
        month: 3,
        day: 7,
    };
    let (text, ranges) = format.display(date, None);
    assert_eq!(text, "\u{200f}٠٧.٠٣.٩٩");
    assert_eq!(&text[ranges.day.clone()], "٠٧");
    assert_eq!(&text[ranges.month.clone()], "٠٣");
    assert_eq!(&text[ranges.year.clone()], "٩٩");
    let pending = PendingShown {
        segment: DateSegment::Month,
        number: 1,
        len: 1,
    };
    let (text, ranges) = format.display(date, Some(pending));
    assert_eq!(text, "\u{200f}٠٧.١.٩٩");
    assert_eq!(&text[ranges.month.clone()], "١");
    assert_eq!(format.widest(4), "\u{200f}٤٤.٤٤.٤٤٤٤");
    Ok(())
}

#[test]
fn spoken_dates_follow_the_long_pattern_names_digits_and_weekday()
-> Result<(), Box<dyn std::error::Error>> {
    let day = |year, month, day| dekto_core::days_from_civil(CivilDate { year, month, day });
    let en_us = Format::new(Arc::new(Locale::en_us()), 0);
    assert_eq!(
        en_us.spoken(day(2026, 11, 15)?),
        "Sunday, November 15, 2026"
    );
    assert_eq!(en_us.spoken(0), "Thursday, January 1, 1970");
    // Negative days: the weekday is a Euclidean remainder.
    assert_eq!(en_us.spoken(-1), "Wednesday, December 31, 1969");
    assert_eq!(en_us.spoken(dekto_core::MIN_DAY), "Monday, January 1, 1");
    assert_eq!(
        en_us.spoken(dekto_core::MAX_DAY),
        "Friday, December 31, 9999"
    );
    // Numeric and padded fields, an abbreviated weekday (full names only), a
    // repeated field and the locale's digits.
    let mut locale = Locale::en_us();
    locale.long_date_pattern = "y年MM月d日E (dd)".into();
    locale.digits = ["٠", "١", "٢", "٣", "٤", "٥", "٦", "٧", "٨", "٩"].map(Box::from);
    locale.validate()?;
    let format = Format::new(Arc::new(locale), 1);
    assert_eq!(
        format.spoken(day(2026, 3, 7)?),
        "٢٠٢٦年٠٣月٧日Saturday (٠٧)"
    );
    Ok(())
}

#[test]
fn en_us_is_unpadded_month_day_full_year() {
    let format = Format::new(Arc::new(Locale::en_us()), 0);
    let date = CivilDate {
        year: 2026,
        month: 1,
        day: 5,
    };
    assert_eq!(format.display(date, None).0, "1/5/2026");
    let typed_zero = PendingShown {
        segment: DateSegment::Day,
        number: 0,
        len: 1,
    };
    assert_eq!(format.display(date, Some(typed_zero)).0, "1/0/2026");
}
