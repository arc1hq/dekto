//! A date-mode Stepper's field: segment text formatted from the environment locale,
//! one shaped line per leaf behind a key that only glyph-changing inputs touch, the
//! value-independent intrinsic size, and the per-segment rectangles paint fills and
//! pointer input (DP-4) hits.
//!
//! Nothing here runs for a numeric Stepper or any other node: the renderer reaches
//! this module only from the Stepper style branch and from `record_stepper`'s date
//! branch, both behind `Interest::STEPPER` or a Stepper kind match.
use super::{Counters, Renderer};
use gpui::{
    Bounds, DecorationRun, Font, FontWeight, Hsla, LineLayout, Pixels, Point, SharedString,
    TextAlign, TextRun, WindowTextSystem, point, px, size,
};
use std::{collections::HashMap, ops::Range, rc::Rc, sync::Arc};
use tansy_core::{
    CivilDate, DateSegment, Locale, NodeId, PatternKind, PatternToken, PendingDigits, StepperProps,
};

/// `NSDatePicker`'s regular control font, the default when the leaf declares no size.
pub(super) const DEFAULT_FONT_SIZE: f32 = 13.0;

/// The font size A8's regular geometry was measured at; arrow metrics scale from it.
const REGULAR_FONT_SIZE: f32 = 13.0;

/// Horizontal space between the field edge and its text, on each side. Fitted so the
/// widest en-US text at 13 pt (74.09 pt in `CoreText`) plus both insets is A8's 79 pt
/// field-only width within a point, and the 11 pt text (63.98 pt) is `sizeToFit`'s 69.
const FIELD_INSET: f32 = 2.0;

/// Field height beyond the text's rounded-up line box: 21 at 13 pt and 19 at 11 pt,
/// `NSDatePicker`'s field-only fitting heights.
const FIELD_PADDING: f32 = 5.0;

/// Visible gap between the field and the arrow face at 13 pt (A8), scaled with the font.
const ARROW_GAP: f32 = 7.5;

/// Width of the arrow face at 13 pt (A8: about 13), scaled with the font but never
/// narrower than the Stepper's chevrons.
const ARROW_FACE: f32 = 13.0;

/// Leaf height with arrows at 13 pt (A8: 26; 22 at 11 pt), scaled with the font.
const ARROWS_HEIGHT: f32 = 26.0;

/// How far the selected-segment fill reaches past the segment's glyphs on each side.
/// DP-0's capture was lost: DP-9 compares this, and the radius, on screen.
pub(super) const SEGMENT_PAD: f32 = 1.0;

/// Corner radius of the selected-segment fill.
pub(super) const SEGMENT_RADIUS: Pixels = px(4.0);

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
        Self {
            locale,
            revision,
            parts: parts.into_boxed_slice(),
            order,
        }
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
    /// nonempty `pending` buffer shows its raw digits in its segment, unpadded but with
    /// the leading zeroes typed (A1).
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

    /// Font size relative to the 13 pt the arrow metrics were measured at.
    fn ratio(&self) -> f32 {
        f32::from(self.font_size) / REGULAR_FONT_SIZE
    }

    /// The unsnapped logical line box GPUI text of this size takes.
    fn line_height(&self) -> Pixels {
        self.font_size * LINE_HEIGHT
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
}

/// The renderer state of one date leaf.
#[derive(Default)]
struct Leaf {
    /// Set at restyle; `None` only before the leaf's first style conversion.
    look: Option<Look>,
    /// The segment cursor: renderer state, meaningful only while the leaf has focus.
    /// `None` selects the pattern's first segment, as Tab entry does.
    cursor: Option<DateSegment>,
    /// Digits typed into the cursor's segment and not yet committed (A1, A5).
    pending: Option<PendingDigits>,
    shaped: Option<Shaped>,
    /// Segment rectangles from the latest recording, in window points.
    segments: Option<PerSegment<Bounds<Pixels>>>,
}

/// Date-field state of one renderer: the locale's parsed pattern, the widest-text
/// measurement per font, and one entry per date leaf. Empty of leaves, and never
/// touched, while the tree has no date Stepper.
pub(super) struct DateFields {
    format: Format,
    /// The window's text system, bound by the first layout: style conversion measures
    /// a new font's widest text with it.
    text: Option<Rc<WindowTextSystem>>,
    /// Widest text width per font, for the current locale revision only.
    widths: Vec<(FontKey, Pixels)>,
    leaves: HashMap<NodeId, Leaf>,
    #[cfg(test)]
    records: usize,
}

impl Default for DateFields {
    fn default() -> Self {
        Self {
            format: Format::new(Arc::new(Locale::en_us()), 0),
            text: None,
            widths: Vec::new(),
            leaves: HashMap::new(),
            #[cfg(test)]
            records: 0,
        }
    }
}

/// The parts of one date field a recording draws, in window points.
pub(super) struct Recorded {
    /// The arrow face, `None` for `arrows: false`.
    pub(super) arrows: Option<Bounds<Pixels>>,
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
    #[cfg(test)]
    text: SharedString,
}

impl DateRow {
    fn runs(&self) -> &[DecorationRun] {
        self.runs
            .get(..self.run_count)
            .unwrap_or_else(|| unreachable!("at most three runs are recorded"))
    }

    /// Paints the line with GPUI's own line painter and this row's runs.
    pub(super) fn paint(&self, window: &mut gpui::Window, cx: &mut gpui::App) {
        // GPUI's text element logs and skips lines whose glyphs cannot be rasterized.
        let _ = self.layout.paint(
            self.origin,
            self.line_height,
            TextAlign::Left,
            None,
            self.runs(),
            window,
            cx,
        );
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
    pub(crate) text: String,
    pub(crate) origin: Point<Pixels>,
    pub(crate) line_height: Pixels,
    pub(crate) runs: Vec<(Range<usize>, Hsla)>,
}

/// Core validates a date Stepper's value as an integer epoch day in the civil range.
fn epoch_day(stepper: &StepperProps) -> i32 {
    let value = stepper.state.value();
    debug_assert!(
        value.fract() == 0.0
            && (f64::from(tansy_core::MIN_DAY)..=f64::from(tansy_core::MAX_DAY)).contains(&value)
    );
    // In range and integral by the invariant above, so the cast is exact.
    #[allow(clippy::cast_possible_truncation)]
    let day = value as i32;
    day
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

    /// Forgets a destroyed node's state.
    pub(super) fn remove(&mut self, id: NodeId) {
        self.leaves.remove(&id);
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
    /// logical points: the widest text plus the field insets, and with arrows the gap
    /// and the arrow face. It depends on the locale and font only, never on the value,
    /// and measures each (locale revision, font) once.
    pub(super) fn restyle(
        &mut self,
        id: NodeId,
        style: &tansy_core::Style,
        arrows: bool,
        counters: &mut Counters,
    ) -> gpui::Size<Pixels> {
        let look = Look::of(style, arrows);
        self.leaves.entry(id).or_default().look = Some(look);
        let width = self.widest_width(&look, counters);
        intrinsic(width, &look)
    }

    fn widest_width(&mut self, look: &Look, counters: &mut Counters) -> Pixels {
        let font = look.font();
        if let Some((_, width)) = self.widths.iter().find(|(key, _)| *key == font) {
            return *width;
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
        let width = shape(text, &self.format.widest(widest), look, counters).width;
        self.widths.push((font, width));
        width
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

    /// The arrow face inside a date leaf laid out at `bounds`, `None` without arrows
    /// or before the leaf's first restyle.
    pub(super) fn arrow_bounds(
        &self,
        id: NodeId,
        bounds: Bounds<Pixels>,
    ) -> Option<Bounds<Pixels>> {
        let look = self.leaves.get(&id)?.look?;
        look.arrows.then(|| arrow_face(bounds, &look))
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
        let format = &self.format;
        // Style conversion, which every layout runs before paint, registers the leaf.
        let Some(leaf) = self.leaves.get_mut(&id) else {
            unreachable!("a painted date leaf was restyled");
        };
        let Some(look) = leaf.look else {
            unreachable!("restyle stores a date leaf's look");
        };
        let value = epoch_day(stepper);
        let date = tansy_core::civil_from_days(value)
            .unwrap_or_else(|_| unreachable!("core keeps a date Stepper's value in range"));
        let segment = leaf.cursor.unwrap_or(format.order[0]);
        let pending = leaf
            .pending
            .filter(|pending| !pending.is_empty())
            .map(|pending| PendingShown {
                segment,
                number: pending.number(),
                len: pending.len(),
            });
        let key = ShapeKey {
            value,
            pending,
            revision: format.revision,
            font: look.font(),
        };
        if leaf.shaped.as_ref().is_none_or(|shaped| shaped.key != key) {
            let (content, ranges) = format.display(date, pending);
            let layout = shape(text, &content, &look, counters);
            leaf.shaped = Some(Shaped {
                key,
                layout,
                text: content.into(),
                ranges,
            });
        }
        let Some(shaped) = leaf.shaped.as_ref() else {
            unreachable!("shaped just above");
        };
        let bounds = frame.bounds;
        let snap =
            |value: Pixels| px(super::layout::device(f32::from(value), frame.scale) / frame.scale);
        let line_height = snap(look.line_height());
        let origin = point(
            snap(bounds.origin.x + px(FIELD_INSET)),
            snap(bounds.origin.y + (bounds.size.height - line_height) / 2.0),
        );
        let segments = shaped.segment_rects(origin, line_height, snap);
        if !frame.preview {
            leaf.segments = Some(segments);
        }
        let colors = frame.colors;
        let opacity = frame.opacity;
        let ink = look
            .color
            .unwrap_or(if stepper.disabled {
                colors.stepper.disabled_ink
            } else {
                colors.stepper.ink
            })
            .opacity(opacity);
        // An empty buffer blanks its segment (A5) whether or not the fill shows.
        let blank = leaf.pending.is_some_and(|pending| pending.is_empty());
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
        Recorded {
            arrows: look.arrows.then(|| arrow_face(bounds, &look)),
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
                #[cfg(test)]
                text: shaped.text.clone(),
            },
        }
    }
}

impl Shaped {
    /// Each segment's glyph extent plus `SEGMENT_PAD` a side, on the line box at
    /// `origin`, its edges snapped to device pixels as the scene places the fill.
    fn segment_rects(
        &self,
        origin: Point<Pixels>,
        line_height: Pixels,
        snap: impl Fn(Pixels) -> Pixels,
    ) -> PerSegment<Bounds<Pixels>> {
        let rect = |range: &Range<usize>| {
            let start = self.layout.x_for_index(range.start);
            let end = self.layout.x_for_index(range.end);
            // Bidi marks can put a segment's end left of its start.
            let left = snap(origin.x + start.min(end) - px(SEGMENT_PAD));
            let right = snap(origin.x + start.max(end) + px(SEGMENT_PAD));
            Bounds::new(point(left, origin.y), size(right - left, line_height))
        };
        PerSegment {
            year: rect(&self.ranges.year),
            month: rect(&self.ranges.month),
            day: rect(&self.ranges.day),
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

/// The arrow face at the right of a leaf laid out at `bounds`, full height.
fn arrow_face(bounds: Bounds<Pixels>, look: &Look) -> Bounds<Pixels> {
    let width = face_width(look).min(bounds.size.width);
    Bounds::new(
        point(bounds.right() - width, bounds.origin.y),
        size(width, bounds.size.height),
    )
}

fn face_width(look: &Look) -> Pixels {
    px((ARROW_FACE * look.ratio()).max(super::stepper::CHEVRON_WIDTH))
}

/// The intrinsic size of a field whose widest text is `width` wide.
fn intrinsic(width: Pixels, look: &Look) -> gpui::Size<Pixels> {
    let field = size(
        width + px(2.0 * FIELD_INSET),
        px(f32::from(look.line_height()).ceil() + FIELD_PADDING),
    );
    if !look.arrows {
        return field;
    }
    let ratio = look.ratio();
    size(
        field.width + px(ARROW_GAP * ratio) + face_width(look),
        field.height.max(px(ARROWS_HEIGHT * ratio)),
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
    // DP-4's keys and pointer drive this; until then only tests do.
    #[cfg_attr(not(test), allow(dead_code))]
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
        leaf.pending = pending;
        true
    }

    /// Date leaf `id`'s segment rectangles from its latest recording, in window points,
    /// with the pattern's segment order. DP-4 hit-tests presses against them.
    // DP-4's pointer input reads this; until then only tests do.
    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) fn date_segments(
        &self,
        id: NodeId,
    ) -> Option<(PerSegment<Bounds<Pixels>>, [DateSegment; 3])> {
        let segments = self.date_fields.leaves.get(&id)?.segments?;
        Some((segments, self.date_fields.format.order))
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
    /// (digit 4 is widest: 8.290 at 13 pt, 7.144 at 11 pt; `/` is 3.885 and 3.416).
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
