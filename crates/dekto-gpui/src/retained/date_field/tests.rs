use super::*;

fn look(font_size: f32, arrows: bool) -> Look {
    Look {
        font_size: px(font_size),
        weight: FontWeight::NORMAL,
        color: None,
        arrows,
    }
}

/// A8 against the widest en-US text `CoreText` measured for the system font
/// (digit 4 is widest: 8.290 at 13 pt, 7.144 at 11 pt; `/` is 3.885 and 3.416),
/// re-measured for DP-FIX-1 with `CTFontGetAdvancesForGlyphs` on macOS 26.5.1.
/// GPUI's test shaper has fixed advances, so the real advances are injected.
#[test]
fn en_us_geometry_matches_a8_within_a_point() {
    let regular = px(8.0 * 8.290 + 2.0 * 3.885);
    let small = px(8.0 * 7.144 + 2.0 * 3.416);
    let within = |actual: Pixels, target: f32| (f32::from(actual) - target).abs() <= 1.0;
    let with_arrows = intrinsic(regular, &look(13.0, true));
    assert!(within(with_arrows.width, 99.0), "{with_arrows:?}");
    assert!(within(with_arrows.height, 26.0), "{with_arrows:?}");
    let field = intrinsic(regular, &look(13.0, false));
    assert!(within(field.width, 79.0), "{field:?}");
    assert!(within(field.height, 21.0), "{field:?}");
    let small_arrows = intrinsic(small, &look(11.0, true));
    assert!(within(small_arrows.width, 86.0), "{small_arrows:?}");
    assert!(within(small_arrows.height, 22.0), "{small_arrows:?}");
}

fn at_origin(frame: gpui::Size<Pixels>) -> Bounds<Pixels> {
    Bounds::new(point(px(0.0), px(0.0)), frame)
}

/// C3-2 against the CUA-3 Trip capture. Its 77.5 pt frame with the old 2 pt insets
/// puts GPUI's shaped widest text at 73.5 pt; its 70 pt of ink started 3 pt into
/// the slots and ended 0.5 pt before their end. `AppKit`: frame 79 × 21, bezel
/// drawn 81 × 23, ink 6.5 pt from the drawn left edge and 4.5 pt from the right.
#[test]
fn the_field_only_frame_and_drawn_bezel_match_the_cua3_capture() {
    let field = look(13.0, false);
    let text = 73.5;
    let frame = intrinsic(px(text), &field);
    assert_eq!(frame, size(px(79.0), px(21.0)));
    let drawn = bezel(at_origin(frame), &field);
    assert_eq!(
        drawn,
        Bounds::new(point(px(-1.0), px(-1.0)), size(px(81.0), px(23.0)))
    );
    let ink_start = f32::from(field.left_inset()) + 3.0;
    let ink_end = f32::from(field.left_inset()) + text - 0.5;
    assert!((ink_start - f32::from(drawn.left()) - 6.5).abs() < 1e-3);
    assert!((f32::from(drawn.right()) - ink_end - 4.5).abs() < 1e-3);
}

/// The with-arrows geometry CUA-3 passed stays: in the 99 pt frame (99.34 on the
/// device grid) the face is 13 × 20 at 82.5–95.5, the hit area 20 pt from 79, and
/// the bezel 24 pt tall, ending at the 23.25 pt arrow column.
#[test]
fn the_regular_arrow_column_keeps_the_cua3_pass_numbers() {
    let regular = look(13.0, true);
    let frame = at_origin(size(px(99.0), px(26.0)));
    assert_eq!(
        arrow_face(frame, &regular),
        Bounds::new(point(px(82.5), px(3.0)), size(px(13.0), px(20.0)))
    );
    assert_eq!(
        arrow_hit(frame, &regular),
        Bounds::new(point(px(79.0), px(0.0)), size(px(20.0), px(26.0)))
    );
    assert_eq!(
        bezel(frame, &regular),
        Bounds::new(point(px(0.0), px(1.0)), size(px(75.75), px(24.0)))
    );
    // C4-2: `AppKit`'s regular corner fits 6.25, the small one 6.5, and the fit reads
    // Dekto's known corners 0.25 low; both sizes take 6.5, the field-only form 6.
    assert_eq!(regular.bezel_radius(), px(6.5));
    assert_eq!(look(13.0, false).bezel_radius(), px(6.0));
    let chevrons = REGULAR_ARROWS.chevron_width;
    assert!((regular.arrow_metrics().chevron_width - chevrons).abs() < 1e-6);
}

/// C3-1: at 11 pt the face is `AppKit`'s 13 × 16, 2 pt from the right of the 86 pt
/// frame and 71 pt in, with 7.5 pt chevrons; other sizes scale the nearer anchor.
/// The CUA-3 small capture's 85 pt frame with the old 19.67 pt column puts GPUI's
/// shaped widest text at 63.33 pt (`CoreText`'s advances give 63.98). C4-3: the
/// bezel is the frame's full 22 pt (CUA-4: `AppKit`'s border rows 18 and 61 at 2x,
/// Dekto's were 19 and 58), so the 22 pt frame and the face keep their place.
#[test]
fn the_small_arrow_column_matches_the_cua3_capture() {
    let small = look(11.0, true);
    let coretext = intrinsic(px(8.0 * 7.144 + 2.0 * 3.416), &small);
    assert!(
        (f32::from(coretext.width) - 86.0).abs() <= 1.0,
        "{coretext:?}"
    );
    let text = 85.0 - 2.0 - 23.25 * 11.0 / 13.0;
    let frame = intrinsic(px(text), &small);
    assert!((f32::from(frame.width) - 86.0).abs() < 0.1, "{frame:?}");
    assert_eq!(frame.height, px(22.0));
    let face = arrow_face(at_origin(frame), &small);
    assert!((f32::from(face.left()) - 71.0).abs() < 0.1, "{face:?}");
    assert_eq!(face.size, size(px(13.0), px(16.0)));
    assert_eq!(face.top(), px(3.0));
    let drawn = bezel(at_origin(frame), &small);
    assert_eq!((drawn.top(), drawn.size.height), (px(0.0), px(22.0)));
    assert!(
        (f32::from(drawn.right()) - 71.0 + 5.71).abs() < 0.1,
        "{drawn:?}"
    );
    assert_eq!(small.bezel_radius(), px(6.5));
    assert!((small.arrow_metrics().chevron_width - 7.5).abs() < 1e-6);
    assert_eq!(arrow_hit(at_origin(frame), &small).size.width, px(17.0));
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

/// `CoreText` advances of the 13 pt system font (`.SFNS-Regular`, macOS 26.5.1),
/// and the ink extents the N1 checks need.
fn advance_13(character: char) -> f32 {
    match character {
        '0' => 8.112,
        '1' => 5.954,
        '2' => 7.770,
        '3' => 8.074,
        '4' => 8.290,
        '5' => 7.960,
        '6' | '9' => 8.201,
        '7' => 7.325,
        '8' => 8.227,
        '/' => 3.885,
        _ => unreachable!("test text holds digits and slashes"),
    }
}

/// Ink of "1" starts 0.832 pt into its advance; ink of "6" ends at 7.465 pt.
const ONE_INK_START: f32 = 0.832;

const SIX_INK_END: f32 = 7.465;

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
    let slots = Slots::new(&layout, &format.pieces(&ranges), px(advance_13('4')));
    (text, slots)
}

/// N1 and N2 at 13 pt against `CoreText`'s advances, in the d/M/y locale CUA-2
/// measured "17/ 11/2026" in.
#[test]
fn segment_slots_match_the_cua2_measurements() -> Result<(), Box<dyn std::error::Error>> {
    let mut locale = Locale::en_us();
    locale.date_pattern = "d/M/y".into();
    locale.validate()?;
    let format = Format::new(Arc::new(locale), 1);
    let date = CivilDate {
        year: 2026,
        month: 11,
        day: 17,
    };
    let (text, slots) = slots(&format, date, None);
    assert_eq!(text, "17/11/2026");
    let digit = advance_13('4');
    let within = |actual: f32, target: f32, tolerance: f32| (actual - target).abs() <= tolerance;
    // The day's slot is two widest digits from the text inset; "17" right-aligns
    // in it, inking 6.0 pt in (N1).
    assert_eq!(slots.segments.day.start, px(0.0));
    assert!(within(f32::from(slots.segments.day.end), 2.0 * digit, 1e-3));
    let ink_start = TEXT_INSET + f32::from(shift_at(&slots.shifts, 0)) + ONE_INK_START;
    assert!(within(ink_start, 6.0, 0.25), "{ink_start}");
    // N2: the fill is the whole slot plus the pad, 18.5 × 16 pt.
    let fill = 2.0 * digit + 2.0 * SEGMENT_PAD;
    assert!(within(fill, 18.5, 0.1), "{fill}");
    assert!(within(FILL_HEIGHT * look(13.0, true).ratio(), 16.0, 0.0));
    // The slash follows the day's slot; "11" right-aligns in the month's slot.
    let month = &slots.segments.month;
    assert!(within(
        f32::from(month.start),
        2.0 * digit + advance_13('/'),
        1e-3
    ));
    let month_shift = shift_at(&slots.shifts, 3);
    let month_glyphs = 2.0 * advance_13('1');
    let month_x = advance_13('1') + advance_13('7') + advance_13('/');
    assert!(within(
        f32::from(month_shift) + month_x + month_glyphs,
        f32::from(month.end),
        1e-3
    ));
    // The slots tile the widest text exactly, so the frame never moves.
    let widest = 8.0 * digit + 2.0 * advance_13('/');
    assert!(within(f32::from(slots.segments.year.end), widest, 1e-3));
    // N1: 7.5 pt from the year's ink to the arrow face in the intrinsic frame.
    let frame = intrinsic(px(widest), &look(13.0, true));
    let face = arrow_face(
        Bounds::new(point(px(0.0), px(0.0)), frame),
        &look(13.0, true),
    );
    let six = text.len() - 1;
    let six_x = f32::from(line(&text, advance_13).x_for_index(six));
    let ink_end = TEXT_INSET + f32::from(shift_at(&slots.shifts, six)) + six_x + SIX_INK_END;
    let gap = f32::from(face.origin.x) - ink_end;
    assert!(within(gap, 7.5, 0.25), "{gap}");
    // N4: a 13 × 20 face centred in the 26 pt frame, 3.5 pt from its right edge;
    // the hit area is 20 pt wide from 3.5 pt left of the face, full height.
    assert_eq!(face.size, size(px(13.0), px(20.0)));
    assert_eq!(face.origin.y, px(3.0));
    let hit = arrow_hit(
        Bounds::new(point(px(0.0), px(0.0)), frame),
        &look(13.0, true),
    );
    assert!(within(f32::from(hit.size.width), 20.0, 1e-3), "{hit:?}");
    assert_eq!(hit.size.height, frame.height);
    // N3: the bezel stops where the arrow column starts, 1 pt off top and bottom.
    let bezel = bezel(
        Bounds::new(point(px(0.0), px(0.0)), frame),
        &look(13.0, true),
    );
    assert!(within(f32::from(bezel.right()), TEXT_INSET + widest, 1e-3));
    assert_eq!((bezel.origin.y, bezel.size.height), (px(1.0), px(24.0)));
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
    let digit = advance_13('4');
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
