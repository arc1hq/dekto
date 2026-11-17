//! A date-mode Stepper's field: segment text formatted from the environment locale,
//! one shaped line per leaf behind a key that only glyph-changing inputs touch, the
//! value-independent intrinsic size, and the per-segment rectangles paint fills and
//! pointer input (DP-4) hits.
//!
//! It also owns the segment cursor of the one focused date leaf (DP-4): the selected
//! segment, the pending digit buffer and its timer tag, the date keys and the commit
//! rules, all native, so typing and stepping work while JS is blocked.
//!
//! Nothing here runs for a numeric Stepper or any other node: the renderer reaches
//! this module only from the Stepper style branch and from `record_stepper`'s date
//! branch, both behind `Interest::STEPPER` or a Stepper kind match, and key routing
//! reaches it only after one emptiness test while the tree has no date leaf.
use super::{Counters, Renderer};
use gpui::{
    Bounds, DecorationRun, Font, FontWeight, Hsla, LineLayout, Pixels, Point, SharedString,
    TextRun, WindowTextSystem, point, px, size,
};
use std::{cell::Cell, collections::HashMap, ops::Range, rc::Rc, sync::Arc};
use tansy_core::{
    CivilDate, DateSegment, Kind, Locale, Modifiers, NodeId, NodeKind, PatternKind, PatternToken,
    PendingDigits, PushOutcome, StepperDirection, StepperProps, Tree,
};

/// `NSDatePicker`'s regular control font, the default when the leaf declares no size.
pub(super) const DEFAULT_FONT_SIZE: f32 = 13.0;

/// The font size A8's regular geometry was measured at; arrow metrics scale from it.
const REGULAR_FONT_SIZE: f32 = 13.0;

/// Space between the field's left edge and its first segment slot with arrows. With
/// slots of `CoreText`'s widest en-US digit (74.09 pt of text at 13 pt) a right-aligned
/// "17" inks from 6.1 pt (N1: 6.0).
const TEXT_INSET: f32 = 2.0;

/// Space either side of the slots without arrows (CUA-3 C3-2). `AppKit`'s field-only
/// digits ink 5.5 pt in from the 79 pt frame's left edge and stop 3.5 pt short of its
/// right one; Tansy's shaped line, 70 pt of ink in a 77.5 pt frame, inked at 5.0 and
/// stopped 2.5 short with 2 pt either side. The frame becomes 79 pt on screen (79.6 with
/// `CoreText`'s advances, A8's 79 within a point).
const FIELD_INSET: Sides = Sides {
    left: 2.5,
    right: 3.0,
};

/// How far the field-only text sits above the frame's centre at 13 pt, scaled with
/// the font: `AppKit` centres the digits' ink in the frame, and a centred GPUI line
/// box put it 1 pt low (CUA-3 Trip capture).
const FIELD_RAISE: f32 = 1.0;

/// How far the field-only bezel is drawn outside the leaf's frame on every side:
/// `AppKit` draws an 81 × 23 pt bezel for its 79 × 21 frame (CUA-3 C3-2; TI-1 found
/// the same for text fields). Layout, hit-testing and the intrinsic size keep the frame.
const FIELD_OUTSET: f32 = 1.0;

/// The field-only bezel's outer corner radius, fitted to the 2x `AppKit` corner of an
/// offscreen `NSDatePicker` (DP-FIX-3 probe): the arc runs about 6 pt along each edge.
const FIELD_RADIUS: Pixels = px(6.0);

/// Field height beyond the text's rounded-up line box: 21 at 13 pt and 19 at 11 pt,
/// `NSDatePicker`'s field-only fitting heights.
const FIELD_PADDING: f32 = 5.0;

/// The arrow column of one `NSDatePicker` control size, measured at that size's font.
/// A leaf scales the nearer anchor (`ArrowMetrics::of`): there is no control-size prop,
/// so the font size stands for it.
#[derive(Clone, Copy, Debug, PartialEq)]
struct ArrowMetrics {
    /// The font size the anchor was measured at.
    font_size: f32,
    /// From the last slot's right edge to the arrow face.
    gap: f32,
    face: Size2,
    /// From the face's right edge to the leaf's.
    margin: f32,
    /// How far the arrows' hit area reaches left of the face: the `NSStepper` frame is
    /// its face plus this on each side. It runs right to the leaf's edge and over the
    /// leaf's full height.
    reach: f32,
    /// Leaf height with arrows.
    height: f32,
    /// The bezel's inset from the leaf's top and bottom.
    bezel_inset: f32,
    /// The chevrons' width (about 0.6 of it tall); the Stepper's chevron shape is drawn
    /// at this width, which keeps its proportions.
    chevron_width: f32,
}

/// The regular size at 13 pt (CUA-2 N4, A8, DP-FIX-1). The year's last digit inks about
/// 0.75 pt inside its slot, which makes N1's 7.5 pt text-to-face gap; `NSStepper`'s 20 pt
/// hit area starts 3.5 pt left of the face. Frame 99.3 × 26 (A8: 99 × 26), with 24 pt of
/// bezel 1 pt off its top and bottom (N3).
const REGULAR_ARROWS: ArrowMetrics = ArrowMetrics {
    font_size: 13.0,
    gap: 6.75,
    face: Size2 {
        width: 13.0,
        height: 20.0,
    },
    margin: 3.5,
    reach: 3.5,
    height: 26.0,
    bezel_inset: 1.0,
    chevron_width: 7.5,
};

/// The small size at 11 pt (CUA-3 C3-1 capture and the DP-FIX-3 offscreen probe): a
/// 13 × 16 face 2 pt in from the right with chevrons as wide as the regular ones. The
/// gap stays the regular one scaled by 11/13, which already put the face's left edge
/// where `AppKit`'s is (71 pt in, 6 pt after the year's ink, in the capture's shaped
/// text); the wider face and narrower margin then make the frame `AppKit`'s 86 on screen
/// (86.7 with `CoreText`'s advances, A8's 86 within a point). The 2 pt reach is derived
/// from the small `NSStepper`'s 17 pt frame, not clicked. The bezel fills the 22 pt
/// frame (CUA-4 C4-3): `AppKit`'s border rows run the frame's full height, 3 pt above
/// and below the face, where an inset bezel was 20 tall, 2 pt from the face.
const SMALL_ARROWS: ArrowMetrics = ArrowMetrics {
    font_size: 11.0,
    gap: 6.75 * 11.0 / 13.0,
    face: Size2 {
        width: 13.0,
        height: 16.0,
    },
    margin: 2.0,
    reach: 2.0,
    height: 22.0,
    bezel_inset: 0.0,
    chevron_width: 7.5,
};

impl ArrowMetrics {
    /// The anchor nearer `font_size`, small below 12 pt and regular from it, scaled by
    /// `font_size` over the anchor's font size: the step mirrors `AppKit`'s control
    /// sizes, and any other size keeps its anchor's proportions.
    fn of(font_size: f32) -> Self {
        let anchor = if font_size < 12.0 {
            SMALL_ARROWS
        } else {
            REGULAR_ARROWS
        };
        let ratio = font_size / anchor.font_size;
        Self {
            font_size,
            gap: anchor.gap * ratio,
            face: Size2 {
                width: anchor.face.width * ratio,
                height: anchor.face.height * ratio,
            },
            margin: anchor.margin * ratio,
            reach: anchor.reach * ratio,
            height: anchor.height * ratio,
            bezel_inset: anchor.bezel_inset * ratio,
            chevron_width: anchor.chevron_width * ratio,
        }
    }

    /// The column right of the bezel: gap, face and margin.
    fn column(&self) -> f32 {
        self.gap + self.face.width + self.margin
    }
}

/// The with-arrows bezel's outer corner radius (CUA-4 C4-2). One fit of the 2x corner
/// profile read `AppKit`'s regular and small bezels at 6.25 and 6.5, and Tansy's own
/// 4.5 and 6 pt corners 0.25 low; the two sizes differ by less than a device pixel, so
/// both take 6.5.
const BEZEL_RADIUS: Pixels = px(6.5);

/// The bezel's border width.
pub(super) const BEZEL_BORDER: Pixels = px(1.0);

/// How far the selected-segment fill reaches past the segment's slot on each side.
/// A 2-digit slot at 13 pt (16.58 pt) plus both is CUA-2's 18.5 pt fill within 0.1.
pub(super) const SEGMENT_PAD: f32 = 1.0;

/// The selected-segment fill's height at 13 pt (N2: 16), scaled with the font and
/// centred on the line box.
const FILL_HEIGHT: f32 = 16.0;

/// Corner radius of the selected-segment fill.
pub(super) const SEGMENT_RADIUS: Pixels = px(4.0);

/// A width and a height of one metric, named rather than a positional pair.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Size2 {
    width: f32,
    height: f32,
}

/// A left and a right inset, named rather than a positional pair.
#[derive(Clone, Copy)]
struct Sides {
    left: f32,
    right: f32,
}

/// The protocol line height factor GPUI text uses, so the field's line box matches a
/// Text leaf of the same size.
const LINE_HEIGHT: f32 = crate::style::DEFAULT_LINE_HEIGHT;

/// Largest UTF-8 length of a formatted field: four digits of at most 8 bytes each.
const MAX_FIELD_BYTES: usize = 4 * tansy_core::MAX_LOCALE_DIGIT_BYTES;

/// One element of the numeric date pattern, owned so a frame never re-parses it.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Part {
    Field {
        segment: DateSegment,
        /// `MM` / `dd`: at least two digits. The year is never padded.
        padded: bool,
    },
    Literal(Box<str>),
}

/// One element of the long (spoken) date pattern, owned so a snapshot never re-parses
/// it. Unlike the numeric pattern it may hold names, and any field any number of
/// times, or none.
#[derive(Debug, Clone, PartialEq, Eq)]
enum LongPart {
    Year,
    Month {
        padded: bool,
    },
    /// A format-context name from `months`.
    MonthName,
    Day {
        padded: bool,
    },
    /// A full name from `weekdays`: the snapshot carries no abbreviated names, so `E`
    /// formats as `EEEE` does (`PatternToken::Weekday`).
    Weekday,
    Literal(Box<str>),
}

/// One value per segment, addressed by segment rather than by a panicking index.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub(crate) struct PerSegment<T> {
    pub(crate) year: T,
    pub(crate) month: T,
    pub(crate) day: T,
}

impl<T> PerSegment<T> {
    pub(crate) fn get(&self, segment: DateSegment) -> &T {
        match segment {
            DateSegment::Year => &self.year,
            DateSegment::Month => &self.month,
            DateSegment::Day => &self.day,
        }
    }

    fn get_mut(&mut self, segment: DateSegment) -> &mut T {
        match segment {
            DateSegment::Year => &mut self.year,
            DateSegment::Month => &mut self.month,
            DateSegment::Day => &mut self.day,
        }
    }
}

/// The locale's numeric pattern and digits, parsed once per renderer locale revision.
struct Format {
    locale: Arc<Locale>,
    /// Counts distinct locales this renderer adopted. An environment revision also
    /// moves for bounds and appearance, which must not re-measure a date leaf.
    revision: u64,
    parts: Box<[Part]>,
    /// The three segments in pattern order: the first is Tab's entry segment.
    order: [DateSegment; 3],
    /// The pattern literals' characters a typed separator may be: neither
    /// whitespace nor a bidi or other format mark.
    separators: Box<[char]>,
    /// `long_date_pattern`, which the accessibility value speaks.
    long: Box<[LongPart]>,
}

impl Format {
    fn new(locale: Arc<Locale>, revision: u64) -> Self {
        let tokens = tansy_core::parse_pattern(&locale.date_pattern, PatternKind::Date)
            .unwrap_or_else(|_| unreachable!("a validated locale's date pattern parses"));
        let mut parts = Vec::with_capacity(tokens.len());
        let mut order = Vec::with_capacity(3);
        for token in tokens {
            let part = match token {
                PatternToken::Year => Part::Field {
                    segment: DateSegment::Year,
                    padded: false,
                },
                PatternToken::Month { padded } => Part::Field {
                    segment: DateSegment::Month,
                    padded,
                },
                PatternToken::Day { padded } => Part::Field {
                    segment: DateSegment::Day,
                    padded,
                },
                PatternToken::Literal(text) => Part::Literal(text.into()),
                PatternToken::MonthName | PatternToken::Weekday { .. } => {
                    unreachable!("the numeric pattern grammar admits no names")
                }
            };
            if let Part::Field { segment, .. } = &part {
                order.push(*segment);
            }
            parts.push(part);
        }
        let order = <[DateSegment; 3]>::try_from(order)
            .unwrap_or_else(|_| unreachable!("a numeric pattern has each field once"));
        let mut separators: Vec<char> = parts
            .iter()
            .filter_map(|part| match part {
                Part::Literal(text) => Some(text.chars()),
                Part::Field { .. } => None,
            })
            .flatten()
            .filter(|character| !character.is_whitespace() && !is_format_mark(*character))
            .collect();
        separators.sort_unstable();
        separators.dedup();
        let long = tansy_core::parse_pattern(&locale.long_date_pattern, PatternKind::LongDate)
            .unwrap_or_else(|_| unreachable!("a validated locale's long pattern parses"))
            .into_iter()
            .map(|token| match token {
                PatternToken::Year => LongPart::Year,
                PatternToken::Month { padded } => LongPart::Month { padded },
                PatternToken::MonthName => LongPart::MonthName,
                PatternToken::Day { padded } => LongPart::Day { padded },
                PatternToken::Weekday { .. } => LongPart::Weekday,
                PatternToken::Literal(text) => LongPart::Literal(text.into()),
            })
            .collect();
        Self {
            locale,
            revision,
            parts: parts.into_boxed_slice(),
            order,
            separators: separators.into_boxed_slice(),
            long,
        }
    }

    /// Epoch day `value` (which core keeps in the civil range) in the locale's long
    /// pattern, names and digits: "Sunday, November 15, 2026" for en-US. The weekday
    /// comes from the day count itself; the one allocation is the returned string.
    fn spoken(&self, value: i32) -> String {
        let date = tansy_core::civil_from_days(value)
            .unwrap_or_else(|_| unreachable!("core keeps a date Stepper's value in range"));
        // Day 0, 1970-01-01, was a Thursday: index 4 of the Sunday-first names.
        let weekday = usize::try_from((i64::from(value) + 4).rem_euclid(7))
            .unwrap_or_else(|_| unreachable!("a Euclidean remainder by 7 is in 0..7"));
        let month = usize::try_from(date.month - 1)
            .unwrap_or_else(|_| unreachable!("a civil month is 1..=12"));
        let mut text = String::with_capacity(self.locale.long_date_pattern.len() + 32);
        let mut buffer = [0; 4];
        for part in &self.long {
            match part {
                LongPart::Year => self.push_digits(decimal(date.year, 1, &mut buffer), &mut text),
                LongPart::Month { padded } => self.push_digits(
                    decimal(date.month, if *padded { 2 } else { 1 }, &mut buffer),
                    &mut text,
                ),
                LongPart::Day { padded } => self.push_digits(
                    decimal(date.day, if *padded { 2 } else { 1 }, &mut buffer),
                    &mut text,
                ),
                LongPart::MonthName => text.push_str(name(&self.locale.months, month)),
                LongPart::Weekday => text.push_str(name(&self.locale.weekdays, weekday)),
                LongPart::Literal(literal) => text.push_str(literal),
            }
        }
        text
    }

    /// The decimal value of a typed `text`: an ASCII digit or one of the locale's ten
    /// digits. Anything else, full-width digits of a Latin locale included, is not one.
    fn digit(&self, text: &str) -> Option<u8> {
        if let [byte @ b'0'..=b'9'] = text.as_bytes() {
            return Some(byte - b'0');
        }
        let position = self
            .locale
            .digits
            .iter()
            .position(|glyph| &**glyph == text)?;
        u8::try_from(position).ok()
    }

    /// Whether a typed `text` is one character of the pattern's literals.
    fn is_separator(&self, text: &str) -> bool {
        let mut characters = text.chars();
        matches!(
            (characters.next(), characters.next()),
            (Some(character), None) if self.separators.binary_search(&character).is_ok()
        )
    }

    /// Where `segment` sits in the pattern order.
    fn position(&self, segment: DateSegment) -> usize {
        self.order
            .iter()
            .position(|candidate| *candidate == segment)
            .unwrap_or_else(|| unreachable!("the order holds every segment"))
    }

    /// The segment after (`forward`) or before `segment` in pattern order; past an
    /// end it wraps round, or is `None` without `wrap`.
    fn moved(&self, segment: DateSegment, forward: bool, wrap: bool) -> Option<DateSegment> {
        let position = self.position(segment);
        let target = match (forward, wrap) {
            (true, true) => (position + 1) % 3,
            (false, true) => (position + 2) % 3,
            (true, false) => position.checked_add(1).filter(|target| *target < 3)?,
            (false, false) => position.checked_sub(1)?,
        };
        Some(
            *self
                .order
                .get(target)
                .unwrap_or_else(|| unreachable!("a position below three indexes the order")),
        )
    }

    /// The locale's glyphs for `digits` (ASCII `0`-`9`), appended to `text`.
    fn push_digits(&self, digits: &[u8], text: &mut String) {
        for digit in digits {
            let digit = usize::from(digit.saturating_sub(b'0'));
            let glyph = self
                .locale
                .digits
                .get(digit)
                .unwrap_or_else(|| unreachable!("decimal digits index ten entries"));
            text.push_str(glyph);
        }
    }

    /// The field text and each segment's byte range: `value`'s fields, except that a
    /// nonempty `pending` buffer shows its digits in its segment unpadded, so a zero
    /// buffer shows one "0" (R1, R2); the slot layout right-aligns them.
    fn display(&self, date: CivilDate, pending: Option<PendingShown>) -> (String, Ranges) {
        let mut text = String::with_capacity(self.locale.date_pattern.len() + 3 * MAX_FIELD_BYTES);
        let mut ranges = Ranges::default();
        for part in &self.parts {
            match part {
                Part::Literal(literal) => text.push_str(literal),
                Part::Field { segment, padded } => {
                    let start = text.len();
                    let mut buffer = [0; 4];
                    let digits =
                        if let Some(shown) = pending.filter(|shown| shown.segment == *segment) {
                            decimal(shown.number, usize::from(shown.len), &mut buffer)
                        } else {
                            let number = match segment {
                                DateSegment::Year => date.year,
                                DateSegment::Month => date.month,
                                DateSegment::Day => date.day,
                            };
                            decimal(number, if *padded { 2 } else { 1 }, &mut buffer)
                        };
                    self.push_digits(digits, &mut text);
                    *ranges.get_mut(*segment) = start..text.len();
                }
            }
        }
        (text, ranges)
    }

    /// The pieces of a text `display` formatted with segment `ranges`, in byte order.
    fn pieces(&self, ranges: &Ranges) -> Vec<Piece> {
        let mut pieces = Vec::with_capacity(self.parts.len());
        let mut cursor = 0;
        for part in &self.parts {
            let (bytes, segment) = match part {
                Part::Literal(literal) => (cursor..cursor + literal.len(), None),
                Part::Field { segment, .. } => (ranges.get(*segment).clone(), Some(*segment)),
            };
            debug_assert_eq!(bytes.start, cursor, "parts tile the text in order");
            cursor = bytes.end;
            pieces.push(Piece { bytes, segment });
        }
        pieces
    }

    /// The widest text any value can show: every digit position in the widest of the
    /// locale's digits, four for the year and two for month and day (A8: the width
    /// never follows the value).
    fn widest(&self, digit: usize) -> String {
        let glyph = self
            .locale
            .digits
            .get(digit)
            .unwrap_or_else(|| unreachable!("the widest digit indexes ten entries"));
        let mut text = String::with_capacity(self.locale.date_pattern.len() + 3 * MAX_FIELD_BYTES);
        for part in &self.parts {
            match part {
                Part::Literal(literal) => text.push_str(literal),
                Part::Field { segment, .. } => {
                    let positions = if *segment == DateSegment::Year { 4 } else { 2 };
                    for _ in 0..positions {
                        text.push_str(glyph);
                    }
                }
            }
        }
        text
    }
}

/// How many widest digits a segment's slot holds: four for the year, two for month
/// and day, whatever their padding (A8: the width never follows the value).
fn slot_digits(segment: DateSegment) -> u8 {
    if segment == DateSegment::Year { 4 } else { 2 }
}

/// One run of a formatted field's text: a segment, or a pattern literal between
/// segments. Pieces tile the text in byte order.
#[derive(Debug, Clone, PartialEq)]
struct Piece {
    bytes: Range<usize>,
    segment: Option<DateSegment>,
}

/// Where one piece's glyphs paint: the shaped line's glyphs from byte `start` on
/// (to the next piece's start) move right by `shift`.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Shift {
    start: usize,
    shift: Pixels,
}

/// The slot layout of one shaped line, built when its shape key changes and never on
/// a quiet frame or a recolour.
#[derive(Debug, Clone, PartialEq)]
struct Slots {
    /// Byte-ordered piece shifts; the first starts at byte 0.
    shifts: Arc<[Shift]>,
    /// Each segment's slot as x offsets from the line origin.
    segments: PerSegment<Range<Pixels>>,
    /// The laid-out line's width: the slots and literals end to end.
    width: Pixels,
}

impl Slots {
    /// Lays `layout`'s pieces out left to right in their visual order: each segment
    /// in a slot of `slot_digits` × `digit`, its glyphs right-aligned in it (N1), and
    /// each literal at its shaped advance. A pending buffer's digits right-align in
    /// their segment's full slot (N2). Bidi marks may reorder pieces visually; the
    /// order is the pieces' shaped positions, so an RTL pattern keeps its reordering.
    fn new(layout: &LineLayout, pieces: &[Piece], digit: Pixels) -> Self {
        let mut placed: Vec<Placed<'_>> = pieces
            .iter()
            .map(|piece| {
                let start = layout.x_for_index(piece.bytes.start);
                let end = layout.x_for_index(piece.bytes.end);
                Placed {
                    left: start.min(end),
                    right: start.max(end),
                    piece,
                }
            })
            .collect();
        placed.sort_by(|first, second| {
            f32::from(first.left)
                .total_cmp(&f32::from(second.left))
                .then(first.piece.bytes.start.cmp(&second.piece.bytes.start))
        });
        let mut shifts: Vec<Shift> = Vec::with_capacity(placed.len());
        let mut slots = PerSegment::<Range<Pixels>>::default();
        let mut cursor = Pixels::ZERO;
        for Placed { left, right, piece } in placed {
            let advance = right - left;
            let shift = if let Some(segment) = piece.segment {
                let slot = digit * f32::from(slot_digits(segment));
                *slots.get_mut(segment) = cursor..cursor + slot;
                cursor += slot;
                cursor - advance - left
            } else {
                let shift = cursor - left;
                cursor += advance;
                shift
            };
            shifts.push(Shift {
                start: piece.bytes.start,
                shift,
            });
        }
        shifts.sort_by_key(|entry| entry.start);
        debug_assert_eq!(
            shifts.first().map(|entry| entry.start),
            Some(0),
            "the pieces tile the text from byte 0"
        );
        Self {
            shifts: shifts.into(),
            segments: slots,
            width: cursor,
        }
    }
}

/// One piece at its shaped extent, before the slot layout moves it.
struct Placed<'a> {
    left: Pixels,
    right: Pixels,
    piece: &'a Piece,
}

/// The shift of the glyph at byte `index`: that of the last piece starting at or
/// before it. `Slots::new` makes the first piece start at byte 0, so one always does.
fn shift_at(shifts: &[Shift], index: usize) -> Pixels {
    let after = shifts.partition_point(|entry| entry.start <= index);
    let Some(entry) = after
        .checked_sub(1)
        .and_then(|position| shifts.get(position))
    else {
        unreachable!("the first piece starts at byte 0, at or before every glyph");
    };
    entry.shift
}

/// Entry `index` of a locale name list; callers index by a civil month or weekday.
fn name(names: &[Box<str>], index: usize) -> &str {
    names
        .get(index)
        .unwrap_or_else(|| unreachable!("a civil month or weekday indexes its names"))
}

/// Bidi controls and other invisible marks a pattern may carry around its literals;
/// they are never typed as separators.
fn is_format_mark(character: char) -> bool {
    matches!(
        character,
        '\u{061c}' | '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}'
    )
}

/// `number`'s ASCII decimal digits, zero-padded to `minimum`, in the tail of `buffer`.
/// Every caller's number is a civil field or a pending buffer: 0..=9999.
fn decimal(number: i32, minimum: usize, buffer: &mut [u8; 4]) -> &[u8] {
    debug_assert!((0..=9999).contains(&number));
    let mut rest = number.clamp(0, 9999).unsigned_abs();
    let width = buffer.len();
    let mut start = width;
    for slot in buffer.iter_mut().rev() {
        // `rest % 10` is a single decimal digit.
        #[allow(clippy::cast_possible_truncation)]
        let digit = (rest % 10) as u8;
        *slot = b'0' + digit;
        rest /= 10;
        start -= 1;
        if rest == 0 && width - start >= minimum.clamp(1, 4) {
            break;
        }
    }
    buffer
        .get(start..)
        .unwrap_or_else(|| unreachable!("start stays within the buffer"))
}

type Ranges = PerSegment<Range<usize>>;

/// What a pending buffer shows: its typed digits, or nothing when it is empty.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct PendingShown {
    segment: DateSegment,
    number: i32,
    len: u8,
}

/// The text style a date leaf draws with, resolved from its effective style at restyle.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Look {
    font_size: Pixels,
    weight: FontWeight,
    /// A declared text colour; `None` takes the appearance's label ink.
    color: Option<Hsla>,
    arrows: bool,
}

impl Look {
    fn of(style: &tansy_core::Style, arrows: bool) -> Self {
        Self {
            font_size: px(style
                .font_size
                .map_or(DEFAULT_FONT_SIZE, |size| crate::style::number(size.get()))),
            weight: crate::style::weight(style.font_weight),
            color: style.color.map(crate::style::color),
            arrows,
        }
    }

    fn font(&self) -> FontKey {
        FontKey {
            size: f32::from(self.font_size).to_bits(),
            weight: self.weight.0.to_bits(),
        }
    }

    /// The text ink: the declared colour, else the appearance's label ink, dimmed
    /// for a disabled field.
    fn ink(&self, colors: &crate::selection_colors::SelectionColors, disabled: bool) -> Hsla {
        self.color.unwrap_or(if disabled {
            colors.stepper.disabled_ink
        } else {
            colors.stepper.ink
        })
    }

    /// Font size relative to the 13 pt the arrow metrics were measured at.
    fn ratio(&self) -> f32 {
        f32::from(self.font_size) / REGULAR_FONT_SIZE
    }

    /// The unsnapped logical line box GPUI text of this size takes.
    fn line_height(&self) -> Pixels {
        self.font_size * LINE_HEIGHT
    }

    /// The arrow column's metrics at this font size; meaningful only with arrows.
    fn arrow_metrics(&self) -> ArrowMetrics {
        ArrowMetrics::of(f32::from(self.font_size))
    }

    /// Space between the leaf's left edge and its first slot.
    fn left_inset(&self) -> Pixels {
        px(if self.arrows {
            TEXT_INSET
        } else {
            FIELD_INSET.left
        })
    }

    /// The drawn bezel's outer corner radius.
    fn bezel_radius(&self) -> Pixels {
        if self.arrows {
            BEZEL_RADIUS
        } else {
            FIELD_RADIUS
        }
    }

    /// The text line's origin in a leaf laid out at `bounds`: the left inset in, the
    /// `line_height` box centred vertically, and without arrows `FIELD_RAISE` above
    /// centre; both coordinates snapped by `snap`.
    fn text_origin(
        &self,
        bounds: Bounds<Pixels>,
        line_height: Pixels,
        snap: impl Fn(Pixels) -> Pixels,
    ) -> Point<Pixels> {
        let raise = if self.arrows {
            Pixels::ZERO
        } else {
            px(FIELD_RAISE * self.ratio())
        };
        point(
            snap(bounds.origin.x + self.left_inset()),
            snap(bounds.origin.y + (bounds.size.height - line_height) / 2.0 - raise),
        )
    }
}

/// Font identity for shaping: size and weight bits (the family is always the system
/// font). Bits, not floats, so equal keys compare and hash exactly.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct FontKey {
    size: u32,
    weight: u32,
}

/// Everything that changes the shaped glyphs, and nothing else: colours, focus,
/// activation, the selected segment and opacity are decoration inputs at paint.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct ShapeKey {
    value: i32,
    pending: Option<PendingShown>,
    revision: u64,
    font: FontKey,
}

struct Shaped {
    key: ShapeKey,
    layout: Arc<LineLayout>,
    text: SharedString,
    ranges: Ranges,
    slots: Slots,
}

/// The renderer state of one date leaf.
#[derive(Default)]
struct Leaf {
    /// Set at restyle; `None` only before the leaf's first style conversion.
    look: Option<Look>,
    /// The segment cursor: renderer state, meaningful only while the leaf has focus.
    /// `None` selects the pattern's first segment, as Tab entry does.
    cursor: Option<DateSegment>,
    /// The cursor segment's edit buffer, not yet committed (NP-1 R1, R2).
    pending: Option<Buffer>,
    shaped: Option<Shaped>,
    /// Segment rectangles from the latest recording, in window points.
    segments: Option<PerSegment<Bounds<Pixels>>>,
    /// The accessibility value for one (value, locale revision). Interior, because
    /// snapshot builds read the renderer; taken and put back, never borrowed across.
    spoken: Cell<Option<Spoken>>,
}

/// A date leaf's edit buffer and what the renderer keeps beside it. One value, so a
/// clear can never leave a stale revision or timer flag behind.
#[derive(Debug, Clone, Copy)]
struct Buffer {
    digits: PendingDigits,
    /// The value revision the buffer was started against: a different live revision
    /// means JS (or another native edit) replaced the value, and the buffer is
    /// dropped, never committed over it.
    revision: u64,
    /// Whether the 500 ms commit timer runs for it. Every typed digit arms it, a
    /// rejected one included (R2); a Backspace never does and cancels it (R1.3), so a
    /// Backspace remainder waits for the next key or blur.
    armed: bool,
}

/// One date leaf's formatted long date and what it was formatted from.
struct Spoken {
    value: i32,
    revision: u64,
    text: String,
}

/// Date-field state of one renderer: the locale's parsed pattern, the widest-text
/// measurement per font, and one entry per date leaf. Empty of leaves, and never
/// touched, while the tree has no date Stepper.
pub(super) struct DateFields {
    format: Format,
    /// The window's text system, bound by the first layout: style conversion measures
    /// a new font's widest text with it.
    text: Option<Rc<WindowTextSystem>>,
    /// Widest digit and widest text per font, for the current locale revision only.
    widths: Vec<(FontKey, Metrics)>,
    leaves: HashMap<NodeId, Leaf>,
    /// The leaf whose segment cursor is live: the focus target, once the renderer
    /// has seen it focused. At most one leaf has a cursor or a buffer.
    focused: Option<NodeId>,
    /// Moves on every buffer edit and clear, so the surface's one pending-digit timer
    /// can tell its own deadline from a later one (A1).
    generation: u64,
    /// The latest key was Shift-Tab: a date leaf it focuses enters at its last segment.
    entry_reverse: bool,
    #[cfg(test)]
    records: usize,
    /// Long-date formats since this renderer began; interior, as `spoken` is.
    #[cfg(test)]
    spoken_formats: Cell<usize>,
}

impl Default for DateFields {
    fn default() -> Self {
        Self {
            format: Format::new(Arc::new(Locale::en_us()), 0),
            text: None,
            widths: Vec::new(),
            leaves: HashMap::new(),
            focused: None,
            generation: 0,
            entry_reverse: false,
            #[cfg(test)]
            records: 0,
            #[cfg(test)]
            spoken_formats: Cell::new(0),
        }
    }
}

/// One font's measurements, taken once per (locale revision, font).
#[derive(Debug, Clone, Copy)]
struct Metrics {
    /// The widest of the locale's ten digits: one slot position.
    digit: Pixels,
    /// The widest text any value can show.
    text: Pixels,
}

/// The bezel's fill and border colours.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct BezelColors {
    pub(super) fill: Hsla,
    pub(super) border: Hsla,
}

/// The text area's bezel as one recording draws it, opacity applied.
pub(super) struct Bezel {
    /// The drawn bezel, which without arrows lies outside the leaf (C3-2).
    pub(super) bounds: Bounds<Pixels>,
    pub(super) radius: Pixels,
    pub(super) colors: BezelColors,
}

/// A date field's arrows as one recording draws them.
pub(super) struct Arrows {
    /// The drawn face, centred vertically at the leaf's right.
    pub(super) face: Bounds<Pixels>,
    /// The chevron size relative to the numeric Stepper's (N4: 7.5 pt at 13 pt).
    pub(super) chevron_scale: f32,
}

/// The parts of one date field a recording draws, in window points.
pub(super) struct Recorded {
    /// The text area's bezel (N3).
    pub(super) bezel: Bezel,
    /// The arrow face, `None` for `arrows: false`.
    pub(super) arrows: Option<Arrows>,
    /// The selected segment's fill and colour, opacity applied.
    pub(super) fill: Option<(Bounds<Pixels>, Hsla)>,
    pub(super) row: DateRow,
}

/// The inputs of one recording that do not come from the leaf itself.
pub(super) struct Frame<'a> {
    pub(super) bounds: Bounds<Pixels>,
    pub(super) scale: f32,
    /// The leaf is the focus target of the active window, holding GPUI focus (A7).
    pub(super) emphasized: bool,
    pub(super) colors: &'a crate::selection_colors::SelectionColors,
    pub(super) opacity: f32,
    /// A reorder drag's preview: it draws the leaf elsewhere, so the segment
    /// rectangles pointer input hits keep their in-place recording.
    pub(super) preview: bool,
}

/// The field's text as one shaped line and its colour runs: at most three, because
/// only the selected segment's ink differs from the rest.
pub(super) struct DateRow {
    layout: Arc<LineLayout>,
    origin: Point<Pixels>,
    line_height: Pixels,
    runs: [DecorationRun; 3],
    run_count: usize,
    /// The slot layout's per-piece glyph shifts, shared with the shaped line.
    shifts: Arc<[Shift]>,
    /// The slot layout's width, which the paint layer covers so the shifted glyphs
    /// order above the fill and bezel they overlap.
    width: Pixels,
    #[cfg(test)]
    text: SharedString,
}

impl DateRow {
    fn runs(&self) -> &[DecorationRun] {
        self.runs
            .get(..self.run_count)
            .unwrap_or_else(|| unreachable!("at most three runs are recorded"))
    }

    /// The colour of the glyph at byte `index`: its run's.
    fn color_at(&self, index: usize) -> Hsla {
        let mut end = 0;
        let mut color = Hsla::transparent_black();
        for run in self.runs() {
            end += run.len as usize;
            color = run.color;
            if index < end {
                break;
            }
        }
        color
    }

    /// Each shaped glyph with its paint origin: its shaped position on the baseline
    /// GPUI's line painter uses, moved right by its piece's slot shift. `paint` and
    /// the test probe both read it, so a test sees exactly where glyphs paint.
    fn glyphs(&self) -> impl Iterator<Item = (gpui::FontId, &gpui::ShapedGlyph, Point<Pixels>)> {
        let layout = &*self.layout;
        let padding_top = (self.line_height - layout.ascent - layout.descent) / 2.0;
        let baseline = self.origin.y + padding_top + layout.ascent;
        layout.runs.iter().flat_map(move |run| {
            run.glyphs.iter().map(move |glyph| {
                let origin = point(
                    self.origin.x + glyph.position.x + shift_at(&self.shifts, glyph.index),
                    baseline + glyph.position.y,
                );
                (run.font_id, glyph, origin)
            })
        })
    }

    /// Paints the shaped glyphs as GPUI's line painter does (same baseline, glyph
    /// calls and layer), each at its `glyphs` origin and coloured by its run. No
    /// shaping and no allocation. A fully transparent glyph (a blank segment) is
    /// skipped.
    pub(super) fn paint(&self, window: &mut gpui::Window) {
        let layout = &*self.layout;
        let bounds = Bounds::new(
            self.origin,
            size(layout.width.max(self.width), self.line_height),
        );
        window.paint_layer(bounds, |window| {
            for (font_id, glyph, origin) in self.glyphs() {
                // As GPUI's line painter does, a glyph that cannot be rasterized is
                // skipped (its error carries nothing to report).
                let _ = if glyph.is_emoji {
                    window.paint_emoji(origin, font_id, glyph.id, layout.font_size)
                } else {
                    let color = self.color_at(glyph.index);
                    if color.a <= 0.0 {
                        continue;
                    }
                    window.paint_glyph(origin, font_id, glyph.id, layout.font_size, color)
                };
            }
        });
    }

    /// The row's text, origin and runs as (byte range, colour), for tests.
    #[cfg(test)]
    pub(crate) fn probe(&self) -> DateRowProbe {
        let mut start = 0;
        let runs = self
            .runs()
            .iter()
            .map(|run| {
                let end = start + run.len as usize;
                let range = start..end;
                start = end;
                (range, run.color)
            })
            .collect();
        DateRowProbe {
            glyphs: self
                .glyphs()
                .map(|(_, glyph, origin)| (glyph.index, origin.x))
                .collect(),
            text: self.text.to_string(),
            origin: self.origin,
            line_height: self.line_height,
            runs,
        }
    }
}

/// What a test reads of a recorded date row.
#[cfg(test)]
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct DateRowProbe {
    /// Each glyph's byte index and the x it paints at.
    pub(crate) glyphs: Vec<(usize, Pixels)>,
    pub(crate) text: String,
    pub(crate) origin: Point<Pixels>,
    pub(crate) line_height: Pixels,
    pub(crate) runs: Vec<(Range<usize>, Hsla)>,
}

/// Core validates a date Stepper's value as an integer epoch day in the civil range.
fn epoch_day(stepper: &StepperProps) -> i32 {
    bound(stepper.state.value())
}

fn shape(
    text: &WindowTextSystem,
    content: &str,
    look: &Look,
    counters: &mut Counters,
) -> Arc<LineLayout> {
    counters.shapes += 1;
    let run = TextRun {
        len: content.len(),
        font: Font {
            weight: look.weight,
            ..Font::default()
        },
        // Glyph colour lives in the decoration runs at paint; shaping ignores it.
        color: gpui::black(),
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    text.layout_line(content, look.font_size, &[run], None)
}

fn run(len: usize, color: Hsla) -> DecorationRun {
    DecorationRun {
        len: u32::try_from(len)
            .unwrap_or_else(|_| unreachable!("a date field's text is a few hundred bytes")),
        color,
        background_color: None,
        underline: None,
        strikethrough: None,
    }
}

impl DateFields {
    /// Binds the window's text system once; later layouts keep the first binding, as a
    /// renderer draws into one window for its whole life.
    pub(super) fn bind(&mut self, text: &Rc<WindowTextSystem>) {
        if self.text.is_none() {
            self.text = Some(Rc::clone(text));
        }
    }

    /// Whether the renderer has seen no date leaf (or every one retired).
    pub(super) fn is_empty(&self) -> bool {
        self.leaves.is_empty()
    }

    /// Forgets a destroyed node's state. A destroyed focused leaf's buffer is dropped
    /// with no event, and its timer disarms.
    pub(super) fn remove(&mut self, id: NodeId) {
        if self
            .leaves
            .remove(&id)
            .is_some_and(|leaf| leaf.pending.is_some())
        {
            self.generation = self.generation.wrapping_add(1);
        }
        if self.focused == Some(id) {
            self.focused = None;
        }
    }

    /// Distinct locales this renderer adopted: the long date's locale input.
    pub(super) fn locale_revision(&self) -> u64 {
        self.format.revision
    }

    /// Date leaf `id`'s accessibility value: epoch day `value` as the current locale's
    /// long date. Formatted once per (value, locale revision) per leaf; a leaf with no
    /// renderer state yet (an unrealized list row) is formatted without caching.
    pub(super) fn spoken(&self, id: NodeId, value: i32) -> Box<str> {
        let revision = self.format.revision;
        let format = || {
            #[cfg(test)]
            self.spoken_formats.set(self.spoken_formats.get() + 1);
            self.format.spoken(value)
        };
        let Some(leaf) = self.leaves.get(&id) else {
            return format().into_boxed_str();
        };
        let spoken = leaf
            .spoken
            .take()
            .filter(|spoken| spoken.value == value && spoken.revision == revision)
            .unwrap_or_else(|| Spoken {
                value,
                revision,
                text: format(),
            });
        // The published node owns its value, so each publication takes one copy.
        let text = Box::from(spoken.text.as_str());
        leaf.spoken.set(Some(spoken));
        text
    }

    /// Whether `id` is a date leaf: one hash lookup.
    pub(super) fn contains(&self, id: NodeId) -> bool {
        self.leaves.contains_key(&id)
    }

    /// Records whether the latest key-down was Shift-Tab, for the entry segment.
    pub(super) fn set_entry_reverse(&mut self, reverse: bool) {
        self.entry_reverse = reverse;
    }

    /// The segment date leaf `id`'s arrows and Up/Down step: its cursor, or the
    /// pattern's first segment when the leaf has none (it is not focused).
    pub(super) fn selected(&self, id: NodeId) -> DateSegment {
        self.leaves
            .get(&id)
            .and_then(|leaf| leaf.cursor)
            .unwrap_or(self.format.order[0])
    }

    /// The pending-digit deadline's tag while the focused leaf holds an armed buffer
    /// (one a digit last edited), `None` otherwise: an idle field and a Backspace
    /// remainder have no deadline.
    pub(super) fn deadline(&self) -> Option<u64> {
        let id = self.focused?;
        self.leaves
            .get(&id)?
            .pending
            .is_some_and(|buffer| buffer.armed)
            .then_some(self.generation)
    }

    /// The segment whose recorded rectangle is under `position`, else the one nearest
    /// it horizontally; `None` before the leaf's first recording.
    fn segment_at(&self, id: NodeId, position: Point<Pixels>) -> Option<DateSegment> {
        let rects = self.leaves.get(&id)?.segments?;
        let distance = |segment: DateSegment| {
            let rect = rects.get(segment);
            if position.x < rect.left() {
                rect.left() - position.x
            } else if position.x > rect.right() {
                position.x - rect.right()
            } else {
                Pixels::ZERO
            }
        };
        self.format.order.iter().copied().min_by(|left, right| {
            f32::from(distance(*left)).total_cmp(&f32::from(distance(*right)))
        })
    }

    fn leaf_mut(&mut self, id: NodeId) -> &mut Leaf {
        self.leaves
            .get_mut(&id)
            .unwrap_or_else(|| unreachable!("callers name a restyled date leaf"))
    }

    /// Replaces `id`'s buffer, moving the timer tag: an armed buffer's timer restarts
    /// from now, and any other change cancels it.
    fn set_pending(&mut self, id: NodeId, pending: Option<Buffer>) {
        self.generation = self.generation.wrapping_add(1);
        self.leaf_mut(id).pending = pending;
    }

    /// Whether `segment` displays at least two digits in the locale's pattern.
    fn padded(&self, segment: DateSegment) -> bool {
        self.format.parts.iter().any(|part| {
            matches!(part, Part::Field { segment: field, padded: true } if *field == segment)
        })
    }

    /// Whether `node` is a date leaf whose declared `arrows` differs from the one its
    /// frame was measured with, so it must restyle.
    pub(super) fn arrows_changed(&self, node: tansy_core::NodeRef<'_>) -> bool {
        let tansy_core::NodeKind::Element(tansy_core::Kind::Stepper(stepper)) = node.kind() else {
            return false;
        };
        let (Some(date), Some(look)) = (
            stepper.date.as_deref(),
            self.leaves.get(&node.id()).and_then(|leaf| leaf.look),
        ) else {
            return false;
        };
        date.arrows != look.arrows
    }

    /// Records date leaf `id`'s effective `style` and returns its intrinsic size in
    /// logical points: the widest text plus the text insets, and with arrows the gap,
    /// the arrow face and its margin. It depends on the locale and font only, never on
    /// the value, and measures each (locale revision, font) once.
    pub(super) fn restyle(
        &mut self,
        id: NodeId,
        style: &tansy_core::Style,
        arrows: bool,
        counters: &mut Counters,
    ) -> gpui::Size<Pixels> {
        let look = Look::of(style, arrows);
        self.leaves.entry(id).or_default().look = Some(look);
        let metrics = self.metrics(&look, counters);
        intrinsic(metrics.text, &look)
    }

    /// The widest digit's advance and the widest text's width for `look`'s font: 11
    /// shapes the first time per (locale revision, font), a lookup afterwards.
    fn metrics(&mut self, look: &Look, counters: &mut Counters) -> Metrics {
        let font = look.font();
        if let Some((_, metrics)) = self.widths.iter().find(|(key, _)| *key == font) {
            return *metrics;
        }
        let Some(text) = self.text.as_deref() else {
            unreachable!("layout binds the text system before it converts any style");
        };
        let mut widest = 0;
        let mut widest_advance = Pixels::ZERO;
        for (digit, glyph) in self.format.locale.digits.iter().enumerate() {
            let advance = shape(text, glyph, look, counters).width;
            if advance > widest_advance {
                widest = digit;
                widest_advance = advance;
            }
        }
        let metrics = Metrics {
            digit: widest_advance,
            text: shape(text, &self.format.widest(widest), look, counters).width,
        };
        self.widths.push((font, metrics));
        metrics
    }

    /// Adopts `locale` if it differs from the current one; returns the date leaves to
    /// restyle (all of them, and nothing when the locale is equal).
    fn set_locale(&mut self, locale: &Arc<Locale>) -> Option<impl Iterator<Item = NodeId> + '_> {
        if Arc::ptr_eq(&self.format.locale, locale) || *self.format.locale == **locale {
            return None;
        }
        let revision = self.format.revision + 1;
        self.format = Format::new(Arc::clone(locale), revision);
        self.widths.clear();
        Some(self.leaves.keys().copied())
    }

    /// The arrows' hit area inside a date leaf laid out at `bounds`, `None` without
    /// arrows or before the leaf's first restyle: from the size's reach left of the drawn
    /// face to the leaf's right edge, over the leaf's full height. Its vertical middle
    /// is the face's, so the pointer's halves split where the paint's do.
    pub(super) fn arrow_bounds(
        &self,
        id: NodeId,
        bounds: Bounds<Pixels>,
    ) -> Option<Bounds<Pixels>> {
        let look = self.leaves.get(&id)?.look?;
        look.arrows.then(|| arrow_hit(bounds, &look))
    }

    /// Whether `position` in date leaf `id` laid out at `bounds` lies in the gap between
    /// the bezel's right edge and the arrows' hit area, where `NSDatePicker` neither
    /// selects a segment nor passes the click on (CUA-3 C3-5). False without arrows.
    pub(super) fn in_arrow_gap(
        &self,
        id: NodeId,
        bounds: Bounds<Pixels>,
        position: Point<Pixels>,
    ) -> bool {
        self.leaves
            .get(&id)
            .and_then(|leaf| leaf.look)
            .is_some_and(|look| {
                look.arrows
                    && position.x >= bezel(bounds, &look).right()
                    && position.x < arrow_hit(bounds, &look).left()
            })
    }

    /// Shapes (on a key change only) and places date leaf `id` for one recording.
    pub(super) fn record(
        &mut self,
        id: NodeId,
        stepper: &StepperProps,
        frame: &Frame<'_>,
        text: &WindowTextSystem,
        counters: &mut Counters,
    ) -> Recorded {
        #[cfg(test)]
        {
            self.records += 1;
        }
        // Style conversion, which every layout runs before paint, registers the leaf.
        let Some(look) = self.leaves.get(&id).and_then(|leaf| leaf.look) else {
            unreachable!("a painted date leaf was restyled");
        };
        // Restyle measured this font, so this is a lookup.
        let digit = self.metrics(&look, counters).digit;
        let format = &self.format;
        let Some(leaf) = self.leaves.get_mut(&id) else {
            unreachable!("looked up just above");
        };
        let value = epoch_day(stepper);
        let date = tansy_core::civil_from_days(value)
            .unwrap_or_else(|_| unreachable!("core keeps a date Stepper's value in range"));
        let segment = leaf.cursor.unwrap_or(format.order[0]);
        let pending = leaf
            .pending
            .map(|buffer| buffer.digits)
            .filter(|digits| !digits.is_empty())
            .map(|digits| PendingShown {
                segment,
                number: digits.number(),
                len: digits.len(),
            });
        let key = ShapeKey {
            value,
            pending,
            revision: format.revision,
            font: look.font(),
        };
        if leaf.shaped.as_ref().is_none_or(|shaped| shaped.key != key) {
            leaf.shaped = Some(Shaped::new(format, key, date, text, &look, digit, counters));
        }
        let Some(shaped) = leaf.shaped.as_ref() else {
            unreachable!("shaped just above");
        };
        let bounds = frame.bounds;
        let snap =
            |value: Pixels| px(super::layout::device(f32::from(value), frame.scale) / frame.scale);
        let line_height = snap(look.line_height());
        let origin = look.text_origin(bounds, line_height, snap);
        let fill_height = snap(px(FILL_HEIGHT * look.ratio()));
        let fill_top = snap(origin.y + (line_height - fill_height) / 2.0);
        let segments = shaped.segment_rects(origin.x, fill_top, fill_height, snap);
        if !frame.preview {
            leaf.segments = Some(segments);
        }
        let colors = frame.colors;
        let opacity = frame.opacity;
        let ink = look.ink(colors, stepper.disabled).opacity(opacity);
        // An empty buffer blanks its segment (R1) whether or not the fill shows.
        let blank = leaf.pending.is_some_and(|buffer| buffer.digits.is_empty());
        let highlighted = frame.emphasized && !stepper.disabled;
        let selected_ink = if blank {
            Some(Hsla::transparent_black())
        } else if highlighted {
            Some(colors.alternate_selected_text.opacity(opacity))
        } else {
            None
        };
        let (runs, run_count) = colour_runs(
            shaped.text.len(),
            shaped.ranges.get(segment),
            ink,
            selected_ink,
        );
        // The appearance lane picks the bezel pair with the rest of the Stepper
        // chrome. A disabled field keeps its bezel; its ink and arrows dim instead.
        let stepper_colors = &colors.stepper;
        Recorded {
            bezel: Bezel {
                bounds: snapped(bezel(bounds, &look), snap),
                radius: look.bezel_radius(),
                colors: BezelColors {
                    fill: stepper_colors.bezel.opacity(opacity),
                    border: stepper_colors.bezel_border.opacity(opacity),
                },
            },
            arrows: look.arrows.then(|| Arrows {
                face: arrow_face(bounds, &look),
                chevron_scale: look.arrow_metrics().chevron_width / super::stepper::CHEVRON_WIDTH,
            }),
            fill: highlighted.then(|| {
                (
                    *segments.get(segment),
                    colors.content_active.opacity(opacity),
                )
            }),
            row: DateRow {
                layout: Arc::clone(&shaped.layout),
                origin,
                line_height,
                runs,
                run_count,
                shifts: Arc::clone(&shaped.slots.shifts),
                width: shaped.slots.width,
                #[cfg(test)]
                text: shaped.text.clone(),
            },
        }
    }
}

impl Shaped {
    /// Formats, shapes once and lays out the slots of `date` (with `key`'s pending
    /// digits) in `look`'s font, whose widest digit is `digit`.
    fn new(
        format: &Format,
        key: ShapeKey,
        date: CivilDate,
        text: &WindowTextSystem,
        look: &Look,
        digit: Pixels,
        counters: &mut Counters,
    ) -> Self {
        let (content, ranges) = format.display(date, key.pending);
        let layout = shape(text, &content, look, counters);
        let slots = Slots::new(&layout, &format.pieces(&ranges), digit);
        Self {
            key,
            layout,
            text: content.into(),
            ranges,
            slots,
        }
    }

    /// Each segment's slot plus `SEGMENT_PAD` a side, `fill_height` tall from
    /// `fill_top`, for a line whose origin is at `left`: the selected fill and the
    /// pointer's hit rectangles. Edges snap to device pixels as the scene places them.
    fn segment_rects(
        &self,
        left: Pixels,
        fill_top: Pixels,
        fill_height: Pixels,
        snap: impl Fn(Pixels) -> Pixels,
    ) -> PerSegment<Bounds<Pixels>> {
        let rect = |slot: &Range<Pixels>| {
            let start = snap(left + slot.start - px(SEGMENT_PAD));
            let end = snap(left + slot.end + px(SEGMENT_PAD));
            Bounds::new(point(start, fill_top), size(end - start, fill_height))
        };
        let slots = &self.slots.segments;
        PerSegment {
            year: rect(&slots.year),
            month: rect(&slots.month),
            day: rect(&slots.day),
        }
    }
}

/// Colour runs over a `len`-byte line: `ink` throughout, or `selected` over `range`
/// with `ink` either side. Empty runs are left out.
fn colour_runs(
    len: usize,
    range: &Range<usize>,
    ink: Hsla,
    selected: Option<Hsla>,
) -> ([DecorationRun; 3], usize) {
    let mut runs = [run(len, ink), run(0, ink), run(0, ink)];
    let Some(selected) = selected else {
        return (runs, 1);
    };
    let mut count = 0;
    for (length, color) in [
        (range.start, ink),
        (range.end - range.start, selected),
        (len - range.end, ink),
    ] {
        if length == 0 {
            continue;
        }
        let Some(slot) = runs.get_mut(count) else {
            unreachable!("three parts fill at most three runs");
        };
        *slot = run(length, color);
        count += 1;
    }
    (runs, count)
}

/// The arrow face of a leaf laid out at `bounds`: the size's face (`ArrowMetrics`),
/// its margin in from the right and centred vertically, never larger than the leaf.
fn arrow_face(bounds: Bounds<Pixels>, look: &Look) -> Bounds<Pixels> {
    let metrics = look.arrow_metrics();
    let margin = px(metrics.margin).min(bounds.size.width);
    let width = px(metrics.face.width).min(bounds.size.width - margin);
    let height = px(metrics.face.height).min(bounds.size.height);
    Bounds::new(
        point(
            bounds.right() - margin - width,
            bounds.origin.y + (bounds.size.height - height) / 2.0,
        ),
        size(width, height),
    )
}

/// The arrows' hit area: the size's reach left of the face to the leaf's right edge,
/// the leaf's full height.
fn arrow_hit(bounds: Bounds<Pixels>, look: &Look) -> Bounds<Pixels> {
    let face = arrow_face(bounds, look);
    let left = (face.origin.x - px(look.arrow_metrics().reach)).max(bounds.origin.x);
    Bounds::new(
        point(left, bounds.origin.y),
        size(bounds.right() - left, bounds.size.height),
    )
}

/// The text area's bezel as drawn (N3): with arrows, the leaf less the arrow column on
/// the right and the column's `bezel_inset` off the top and bottom; without, the leaf grown by
/// `FIELD_OUTSET` on every side, as `AppKit` draws it (C3-2).
fn bezel(bounds: Bounds<Pixels>, look: &Look) -> Bounds<Pixels> {
    if !look.arrows {
        return bounds.dilate(px(FIELD_OUTSET));
    }
    let metrics = look.arrow_metrics();
    let column = px(metrics.column());
    let inset = px(metrics.bezel_inset).min(bounds.size.height / 2.0);
    Bounds::new(
        point(bounds.origin.x, bounds.origin.y + inset),
        size(
            (bounds.size.width - column).max(Pixels::ZERO),
            bounds.size.height - inset * 2.0,
        ),
    )
}

/// `bounds` with each edge snapped by `snap` (device pixels keep the bezel's 1 pt
/// border crisp).
fn snapped(bounds: Bounds<Pixels>, snap: impl Fn(Pixels) -> Pixels) -> Bounds<Pixels> {
    let left = snap(bounds.origin.x);
    let top = snap(bounds.origin.y);
    Bounds::new(
        point(left, top),
        size(snap(bounds.right()) - left, snap(bounds.bottom()) - top),
    )
}

/// The intrinsic size of a field whose widest text is `width` wide.
fn intrinsic(width: Pixels, look: &Look) -> gpui::Size<Pixels> {
    let field_height = px(f32::from(look.line_height()).ceil() + FIELD_PADDING);
    if !look.arrows {
        return size(
            width + px(FIELD_INSET.left + FIELD_INSET.right),
            field_height,
        );
    }
    let metrics = look.arrow_metrics();
    size(
        width + px(TEXT_INSET + metrics.column()),
        field_height.max(px(metrics.height)),
    )
}

impl Renderer {
    /// Adopts the environment's locale. A locale equal to the current one does
    /// nothing; a different one re-parses the pattern once, drops every widest-text
    /// measurement and restyles the date leaves only, so they re-measure at the next
    /// layout and reshape at their next recording. True when a frame must redraw.
    pub(crate) fn set_locale(&mut self, locale: &Arc<Locale>) -> bool {
        let Some(leaves) = self.date_fields.set_locale(locale) else {
            return false;
        };
        let slots: Vec<_> = leaves.filter_map(|id| self.nodes.slot(id)).collect();
        // A leaf without a slot is not realized (an evicted list row); realizing it
        // converts its style afresh.
        for slot in slots {
            self.queue_restyle(slot);
        }
        true
    }

    /// Restyles `slot` when its Stepper declaration changed (`slider_changed`) and it is
    /// a date leaf whose `arrows` patch changes its intrinsic frame. One emptiness test
    /// while the tree has no date leaf.
    pub(super) fn restyle_changed_arrows(
        &mut self,
        slider_changed: bool,
        slot: super::nodes::Slot,
        node: tansy_core::NodeRef<'_>,
    ) {
        if slider_changed && !self.date_fields.is_empty() && self.date_fields.arrows_changed(node) {
            self.queue_restyle(slot);
        }
    }

    /// Moves date leaf `id`'s segment cursor and pending digit buffer. `pending` belongs
    /// to `segment` (or the pattern's first segment for `None`); an empty buffer paints
    /// the segment blank. Changes no value and no layout. False for a non-date node.
    /// DP-3's paint tests set the cursor directly; DP-4's keys and pointer own it.
    #[cfg(test)]
    pub(crate) fn set_date_cursor(
        &mut self,
        id: NodeId,
        segment: Option<DateSegment>,
        pending: Option<PendingDigits>,
    ) -> bool {
        let Some(leaf) = self.date_fields.leaves.get_mut(&id) else {
            return false;
        };
        leaf.cursor = segment;
        leaf.pending = pending.map(|digits| Buffer {
            digits,
            revision: 0,
            armed: false,
        });
        true
    }

    /// Date leaf `id`'s segment rectangles from its latest recording, in window points,
    /// with the pattern's segment order. Presses hit-test against them.
    #[cfg(test)]
    pub(crate) fn date_segments(
        &self,
        id: NodeId,
    ) -> Option<(PerSegment<Bounds<Pixels>>, [DateSegment; 3])> {
        let segments = self.date_fields.leaves.get(&id)?.segments?;
        Some((segments, self.date_fields.format.order))
    }

    /// The focused date leaf's cursor and buffer, for tests.
    #[cfg(test)]
    pub(crate) fn date_cursor(&self, id: NodeId) -> Option<(DateSegment, Option<PendingDigits>)> {
        let leaf = self.date_fields.leaves.get(&id)?;
        Some((leaf.cursor?, leaf.pending.map(|buffer| buffer.digits)))
    }

    /// Date-field recordings since this renderer began.
    #[cfg(test)]
    pub(crate) fn date_records(&self) -> usize {
        self.date_fields.records
    }

    /// Date leaves with renderer state.
    #[cfg(test)]
    pub(crate) fn date_leaves(&self) -> usize {
        self.date_fields.leaves.len()
    }

    /// The renderer's locale revision: distinct locales adopted.
    #[cfg(test)]
    pub(crate) fn date_locale_revision(&self) -> u64 {
        self.date_fields.format.revision
    }

    /// Long-date accessibility values formatted since this renderer began.
    #[cfg(test)]
    pub(crate) fn date_spoken_formats(&self) -> usize {
        self.date_fields.spoken_formats.get()
    }
}

/// A date leaf's declaration, `None` for any other node.
fn date_declaration(tree: &Tree, id: NodeId) -> Option<&StepperProps> {
    match tree.get(id)?.kind() {
        NodeKind::Element(Kind::Stepper(props)) if props.date.is_some() => Some(props),
        _ => None,
    }
}

/// Up/Down with Alt, Cmd or both and nothing else: `NSDatePicker` steps the selected
/// segment with them exactly as with plain Up/Down (A9, CUA-3 C3-4), and never opens a
/// calendar overlay. Any other chord has no field meaning.
fn is_step_chord(name: &str, modifiers: Modifiers) -> bool {
    matches!(name, "up" | "down")
        && (modifiers.alt || modifiers.platform)
        && !modifiers.control
        && !modifiers.function
        && !modifiers.shift
}

/// A date Stepper's value or bound as an epoch day: core validates each as an integer
/// in the civil range.
fn bound(value: f64) -> i32 {
    debug_assert!(
        value.fract() == 0.0
            && (f64::from(tansy_core::MIN_DAY)..=f64::from(tansy_core::MAX_DAY)).contains(&value)
    );
    // In range and integral by the invariant above, so the cast is exact.
    #[allow(clippy::cast_possible_truncation)]
    let day = value as i32;
    day
}

impl Renderer {
    /// The key-down hook key routing runs first among the navigation keys, only while
    /// the tree has a date leaf: records whether this key is Shift-Tab (a date leaf it
    /// focuses enters at its last segment when the surface settles after the key) and
    /// gives the focused date leaf its field keys. It runs before Tab traversal and
    /// arrow or group navigation; Escape has already reached the layers.
    pub(super) fn route_date_key(
        &mut self,
        tree: &mut Tree,
        name: &str,
        text: &str,
        modifiers: Modifiers,
    ) -> bool {
        self.date_fields
            .set_entry_reverse(name == "tab" && modifiers.shift);
        self.focused_date()
            .is_some_and(|id| self.date_key(tree, id, name, text, modifiers))
    }

    /// The focused date leaf, if the focus target is one. One emptiness test while the
    /// tree has no date leaf.
    pub(super) fn focused_date(&self) -> Option<NodeId> {
        if self.date_fields.is_empty() {
            return None;
        }
        self.focus
            .target
            .filter(|id| self.date_fields.contains(*id))
    }

    /// The surface's settle after an input or commit: `settle_date_cursor`, then the
    /// Shift-Tab entry flag ends with its key, unless a list traversal it started has
    /// yet to land. True when a frame must redraw. Free while the tree has no date leaf.
    pub(crate) fn settle_date(&mut self, tree: &mut Tree) -> bool {
        if self.date_fields.is_empty() {
            return false;
        }
        let repaint = self.settle_date_cursor(tree);
        if self.focus.traversal.is_none() {
            self.date_fields.entry_reverse = false;
        }
        repaint
    }

    /// Brings the segment cursor in line with focus: a blurred leaf commits its buffer
    /// and loses its cursor; a newly focused one enters at its first segment, or its
    /// last after Shift-Tab; the focused leaf commits on window deactivation and drops
    /// a buffer whose value JS replaced or whose leaf became disabled. True when a
    /// frame must redraw. It keeps the entry flag, so `date_key` can settle before its
    /// own Tab traversal runs.
    pub(super) fn settle_date_cursor(&mut self, tree: &mut Tree) -> bool {
        if self.date_fields.is_empty() {
            return false;
        }
        let target = self.focused_date();
        let mut repaint = false;
        if let Some(old) = self.date_fields.focused.filter(|old| Some(*old) != target) {
            repaint |= self.commit_date(tree, old);
            self.date_fields.focused = None;
            // `remove` clears `focused` with its leaf, so the old leaf is live.
            repaint |= self.date_fields.leaf_mut(old).cursor.take().is_some();
        }
        let Some(id) = target else {
            return repaint;
        };
        if self.date_fields.focused.is_none() {
            let order = self.date_fields.format.order;
            let entry = if std::mem::take(&mut self.date_fields.entry_reverse) {
                order[2]
            } else {
                order[0]
            };
            self.date_fields.focused = Some(id);
            let leaf = self.date_fields.leaf_mut(id);
            leaf.cursor = Some(entry);
            debug_assert!(leaf.pending.is_none(), "only the focused leaf buffers");
            return true;
        }
        if self.focus.inactive {
            return self.commit_date(tree, id) || repaint;
        }
        let stale = self
            .date_fields
            .leaves
            .get(&id)
            .and_then(|leaf| leaf.pending)
            .is_some_and(|buffer| {
                date_declaration(tree, id)
                    .is_none_or(|props| props.disabled || props.state.revision() != buffer.revision)
            });
        if stale {
            self.date_fields.set_pending(id, None);
        }
        repaint || stale
    }

    /// Commits date leaf `id`'s buffer if it is valid, else discards it and the
    /// stored value shows again (R1.5, R2.4); a commit then clamps the whole date to
    /// `[min, max]` (A4), storing and posting `value_change` when the value changes. A
    /// buffer whose value was replaced since it began, or on a disabled leaf, is
    /// dropped instead. True when there was a buffer, so the segment repaints.
    pub(super) fn commit_date(&mut self, tree: &mut Tree, id: NodeId) -> bool {
        // A date leaf not yet restyled (before its first layout) has no buffer.
        let Some(leaf) = self.date_fields.leaves.get(&id) else {
            return false;
        };
        let Some(buffer) = leaf.pending else {
            return false;
        };
        let segment = self.date_fields.selected(id);
        self.date_fields.set_pending(id, None);
        let Some(props) = date_declaration(tree, id)
            .filter(|props| !props.disabled && props.state.revision() == buffer.revision)
        else {
            return true;
        };
        let value = epoch_day(props);
        let next = buffer
            .digits
            .commit(value, segment, bound(props.min), bound(props.max));
        if next != value {
            match tree.set_stepper_date(id, next) {
                Ok(true) => self.stepper_value_changed(tree, id),
                Ok(false) => {}
                Err(error) => self.stepper_refused(id, error),
            }
        }
        true
    }

    /// The pending-digit deadline's tag, `None` while no armed buffer is pending (A1,
    /// R1.3).
    pub(crate) fn date_deadline(&self) -> Option<u64> {
        self.date_fields.deadline()
    }

    /// The 500 ms pending-digit timer fired: commits the buffer it was armed for if
    /// it is at least 1, else discards it (R2.4). True when a frame must redraw.
    pub(crate) fn expire_date(&mut self, tree: &mut Tree, generation: u64) -> bool {
        if self.date_fields.deadline() != Some(generation) {
            return false;
        }
        let Some(id) = self.date_fields.focused else {
            return false;
        };
        self.commit_date(tree, id)
    }

    /// A primary press anywhere commits the focused leaf's buffer before the press
    /// moves focus or selects a segment, and ends a Shift-Tab entry flag: a field the
    /// press focuses enters at its first segment. True when a frame must redraw.
    pub(crate) fn press_date(&mut self, tree: &mut Tree) -> bool {
        self.date_fields.entry_reverse = false;
        self.date_fields
            .focused
            .is_some_and(|id| self.commit_date(tree, id))
    }

    /// A press on date leaf `id`'s field, after it took pointer focus: selects the
    /// segment under `position`, or the nearest one.
    pub(super) fn press_date_segment(
        &mut self,
        tree: &mut Tree,
        id: NodeId,
        position: Point<Pixels>,
    ) {
        self.settle_date_cursor(tree);
        if self.date_fields.focused != Some(id) {
            return;
        }
        if let Some(segment) = self.date_fields.segment_at(id, position) {
            self.date_fields.leaf_mut(id).cursor = Some(segment);
        }
    }

    /// Keys with a field meaning on the focused date leaf `id` (the DP-4 table): the
    /// segment moves, Up/Down (also with Alt, Cmd or both), digits, separators and
    /// Backspace/Delete. Returns whether the key was consumed; Tab at the edge segment,
    /// other chords and keys with no field meaning fall through to ordinary routing. O(1) per key: no layout, no
    /// allocation, and no JS round trip before the echo.
    #[cold]
    #[inline(never)]
    pub(super) fn date_key(
        &mut self,
        tree: &mut Tree,
        id: NodeId,
        name: &str,
        text: &str,
        modifiers: Modifiers,
    ) -> bool {
        if (modifiers.control || modifiers.alt || modifiers.platform || modifiers.function)
            && !is_step_chord(name, modifiers)
        {
            return false;
        }
        if date_declaration(tree, id).is_none_or(|props| props.disabled) {
            return false;
        }
        self.settle_date_cursor(tree);
        let Some(props) = date_declaration(tree, id) else {
            unreachable!("settling changes no node kind");
        };
        let value = epoch_day(props);
        let revision = props.state.revision();
        let segment = self.date_fields.selected(id);
        let format = &self.date_fields.format;
        match name {
            "right" | "left" => {
                let next = format.moved(segment, name == "right", true);
                self.commit_date(tree, id);
                self.date_fields.leaf_mut(id).cursor = next;
                true
            }
            "tab" => {
                let next = format.moved(segment, !modifiers.shift, false);
                self.commit_date(tree, id);
                // At the edge segment Tab leaves the field by ordinary traversal (R3).
                let Some(next) = next else {
                    return false;
                };
                self.date_fields.leaf_mut(id).cursor = Some(next);
                true
            }
            "up" | "down" => {
                let direction = if name == "up" {
                    StepperDirection::Increment
                } else {
                    StepperDirection::Decrement
                };
                // `adjust_stepper` commits the buffer first, then steps this segment (A2).
                self.adjust_stepper(tree, id, direction);
                true
            }
            "backspace" | "delete" => {
                // R1: drop the buffer's last digit, or start one from the displayed
                // digits minus the last. Never arms the timer, and cancels one.
                let padded = self.date_fields.padded(segment);
                let leaf = self.date_fields.leaf_mut(id);
                let buffer = match leaf.pending {
                    Some(mut buffer) => {
                        buffer.digits.pop();
                        buffer.armed = false;
                        buffer
                    }
                    None => Buffer {
                        digits: PendingDigits::backspaced(value, segment, padded)
                            .unwrap_or_else(|_| unreachable!("core keeps a date value in range")),
                        revision,
                        armed: false,
                    },
                };
                self.date_fields.set_pending(id, Some(buffer));
                true
            }
            _ => {
                if let Some(digit) = format.digit(text) {
                    self.date_digit(tree, id, segment, digit, value, revision);
                    true
                } else if format.is_separator(text) {
                    let next = format.moved(segment, true, false);
                    self.commit_date(tree, id);
                    // At the last segment a separator only commits: no wrap.
                    if let Some(next) = next {
                        self.date_fields.leaf_mut(id).cursor = Some(next);
                    }
                    true
                } else {
                    false
                }
            }
        }
    }

    /// Appends a typed digit (R2): a complete append commits at once and keeps the
    /// segment selected; a pending one, and a rejected digit (dropped, buffer kept),
    /// (re)arm the 500 ms timer from this key.
    fn date_digit(
        &mut self,
        tree: &mut Tree,
        id: NodeId,
        segment: DateSegment,
        digit: u8,
        value: i32,
        revision: u64,
    ) {
        let leaf = self.date_fields.leaf_mut(id);
        let mut buffer = leaf.pending.unwrap_or_else(|| Buffer {
            digits: PendingDigits::new(value, segment)
                .unwrap_or_else(|_| unreachable!("core keeps a date value in range")),
            revision,
            armed: true,
        });
        buffer.armed = true;
        let outcome = buffer.digits.push(digit);
        self.date_fields.set_pending(id, Some(buffer));
        if outcome == PushOutcome::Complete {
            self.commit_date(tree, id);
        }
    }
}

#[cfg(test)]
mod tests {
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
        // Tansy's known corners 0.25 low; both sizes take 6.5, the field-only form 6.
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
    /// Tansy's were 19 and 58), so the 22 pt frame and the face keep their place.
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
        let within =
            |actual: f32, target: f32, tolerance: f32| (actual - target).abs() <= tolerance;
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
        let day = |year, month, day| tansy_core::days_from_civil(CivilDate { year, month, day });
        let en_us = Format::new(Arc::new(Locale::en_us()), 0);
        assert_eq!(
            en_us.spoken(day(2026, 11, 15)?),
            "Sunday, November 15, 2026"
        );
        assert_eq!(en_us.spoken(0), "Thursday, January 1, 1970");
        // Negative days: the weekday is a Euclidean remainder.
        assert_eq!(en_us.spoken(-1), "Wednesday, December 31, 1969");
        assert_eq!(en_us.spoken(tansy_core::MIN_DAY), "Monday, January 1, 1");
        assert_eq!(
            en_us.spoken(tansy_core::MAX_DAY),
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
}
