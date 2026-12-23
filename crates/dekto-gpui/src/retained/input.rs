//! Retained `TextInput` drawing and geometry: single-line and multiline leaves.
//! The single-line path keeps one shaped line per input, painted,
//! hit-tested and measured from exactly the same placement.
//!
//! The live text comes from core's `EditState`, never from props. A shaping is reused
//! while the edit revision is unchanged, and also when a newer revision kept the text
//! (a selection-only change): only a text or look change shapes again. The horizontal
//! offset (zero off the focus target) is recomputed only when focus, the revision, content
//! width or shaping changes, so an unchanged frame does no text work and allocates nothing.
//!
//! Recording a frame stores the line's placement (content box, clip, scrolled line
//! origin). Paint and every coordinate conversion read that placement, so a click maps
//! to the same glyphs the user sees. GPUI line APIs take UTF-8 byte indices; UTF-16
//! offsets, which platform text input uses, are converted at this boundary.
//!
//! A `secure` input shapes bullets, and nothing here holds its text (PWD-1): the line has
//! its own offsets, which `drawn` translates to and from the text's.
//!
//! A multiline input scrolls vertically through its node's ordinary scroll state, so
//! wheel routing and indicators are the containers' own; its extent comes from the
//! text model, and only rows inside the scrolled viewport are shaped and painted.
use super::{Counters, Renderer, field_frame, layout, text::Metrics};
use crate::{fonts::SessionFonts, selection_colors::TextInks, style, system_colors::SystemColors};
use dekto_core::{
    NodeId, Style, Tree,
    editing::{self, ByteOffset, EditState, Utf16Offset},
};
use gpui::{
    App, Bounds, ContentMask, Font, Hsla, Pixels, Point, ShapedLine, SharedString, TextAlign,
    TextRun, Window, WindowTextSystem, fill, px,
};
use std::ops::Range;

mod commands;
mod drawn;
mod edits;
mod ime;
mod multiline;

pub(crate) use commands::{
    EditAvailability, KeyAction, Motion, is_secure, key_action, multiline_key_action,
};
use drawn::{Bullet, Bullets, Drawn, LineOffset};
pub(super) use ime::PlatformText;
use multiline::MultilineState;

/// The character a secure input in `font` draws for each grapheme cluster, for checks on
/// the platform's real fonts, which no unit test can load.
#[cfg(any(test, feature = "test-support"))]
pub(crate) fn secure_bullet(font: &Font, text: &WindowTextSystem) -> char {
    Bullet::of(font, text).character()
}

/// Logical width of the caret bar.
pub(super) const CARET_WIDTH: f32 = 1.0;

// Wrapping stays in logical content space, independent of snapped absolute edges.
// A zero-width clipped leaf still needs a positive width after the caret allowance.
fn multiline_content_width(device_width: f32, scale: f32) -> f32 {
    (device_width / scale).max(CARET_WIDTH + 0.01)
}

/// Logical thickness of the underline under marked (composing) text.
const MARK_UNDERLINE: f32 = 1.0;

/// Alpha of placeholder text relative to an explicit text colour: the muted placeholder
/// look. An input with no colour takes the system placeholder ink instead.
const PLACEHOLDER_ALPHA: f32 = 0.5;

/// Everything that decides glyph shapes and colours, apart from text and opacity.
#[derive(Clone, Debug, PartialEq)]
struct Look {
    metrics: Metrics,
    /// The value and marked-text underline colour, and a read-only input's caret; an
    /// editable input's caret takes the palette's insertion point (`input_caret`).
    color: Hsla,
    /// The placeholder colour, before opacity.
    placeholder_color: Hsla,
    /// Family, weight and face, built once per restyle: value, placeholder and caret shape with it.
    font: Font,
    placeholder: SharedString,
}

impl Look {
    /// The input's look in its effective `style`. A style with no colour takes the
    /// window's label ink for the value and its placeholder ink for the placeholder, as
    /// an editable `NSTextField` draws them; an explicit colour always wins, with its
    /// placeholder at [`PLACEHOLDER_ALPHA`], and a pair or a name draws as `system` has it. A
    /// declared family's face comes from `fonts`.
    fn of(
        style: &Style,
        placeholder: &str,
        ink: TextInks,
        system: &SystemColors,
        fonts: &SessionFonts,
    ) -> Self {
        let explicit = style.color.map(|color| style::resolve(color, system));
        Self {
            metrics: Metrics::of(style),
            color: explicit.unwrap_or(ink.label),
            placeholder_color: explicit
                .map_or(ink.placeholder, |color| color.opacity(PLACEHOLDER_ALPHA)),
            font: style::font_of(fonts, style),
            placeholder: SharedString::from(placeholder.to_owned()),
        }
    }
}

/// One shaping of the live text, of the bullets that hide it, or of the placeholder while
/// the text is empty.
struct Shaped {
    /// Latest edit revision known to show exactly this line.
    revision: u64,
    drawn: Drawn,
    /// Ancestor opacity baked into the run colour.
    opacity: f32,
    /// Run colour before opacity: the text colour, or its muted placeholder form.
    #[cfg(test)]
    color: Hsla,
    /// Distinguishes shapings for the scroll key: a reshape can move the head.
    generation: u64,
    line: ShapedLine,
}

impl Shaped {
    /// Whether this shaping shows `edit`'s current text. A revision match is O(1); a
    /// selection-only change compares the text once, without allocating. Bullets compare
    /// cluster edges instead: the text they were made from is not kept.
    fn shows(&self, edit: &EditState) -> bool {
        self.revision == edit.revision()
            || match &self.drawn {
                Drawn::Placeholder => edit.text().is_empty(),
                Drawn::Text => self.line.text.as_ref() == edit.text(),
                Drawn::Bullets(bullets) => bullets.fits(edit.text()),
            }
    }
}

/// What the horizontal offset was computed from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ScrollKey {
    revision: u64,
    width: u32,
    generation: u64,
}

/// Where the latest recorded frame placed the line, in logical window coordinates.
#[derive(Clone, Debug)]
struct Placement {
    frame: u64,
    /// The content box (border box minus border and padding), unclipped.
    content: Bounds<Pixels>,
    /// The content box (border box minus border and padding) intersected with every clip around the input.
    clip: Bounds<Pixels>,
    /// Device-snapped origin of the line's top-left, scroll offset applied.
    origin: Point<Pixels>,
    line_height: Pixels,
    scale: f32,
    /// Non-empty ordered selection to draw while this field is the focus target,
    /// including when its window is inactive.
    selection: Option<Range<LineOffset>>,
    /// The selection colour, ancestor opacity applied.
    selection_color: Hsla,
    /// The caret's place on the line; `None` while the input lacks focus.
    head: Option<LineOffset>,
    /// Non-empty part of the line the input-method composition underlines.
    mark: Option<Range<LineOffset>>,
}

/// What one frame recorded for an input: its boxes, ancestor opacity and focus.
pub(super) struct Frame {
    pub(super) number: u64,
    pub(super) content: Bounds<Pixels>,
    pub(super) clip: Bounds<Pixels>,
    pub(super) opacity: f32,
    /// Draws the caret and owns input-method coordinates.
    pub(super) focused: bool,
    /// Retained focus target, independent of window activation or GPUI focus.
    pub(super) focus_target: bool,
    /// The palette colour for this input's selection emphasis, before opacity.
    pub(super) selection: Hsla,
    pub(super) scale: f32,
    /// Logical vertical offset of a multiline input's rows inside its content box;
    /// zero for single-line inputs, which keep their own horizontal offset. IME
    /// geometry never reads a stored frame's copy: see `Frame::at_offset`.
    pub(super) scroll: Pixels,
}

impl Frame {
    /// This frame's boxes with the rows at `scroll`, the node's live offset, which
    /// an IME query may have moved since this frame was recorded.
    fn at_offset(&self, scroll: Pixels) -> Self {
        Self {
            number: self.number,
            content: self.content,
            clip: self.clip,
            opacity: self.opacity,
            focused: self.focused,
            focus_target: self.focus_target,
            selection: self.selection,
            scale: self.scale,
            scroll,
        }
    }
}

/// A multiline input's vertical offset exactly as paint reads it in `record_input`:
/// from the node's own scroll state, the one source of truth for the offset.
fn live_offset(scroll: Option<&super::scroll::ScrollState>) -> Pixels {
    scroll.map_or(Pixels::ZERO, |scroll| px(scroll.drawing_offset().y))
}

/// Only the focused input compares this key after paint; frame numbers and mark
/// decoration do not affect the coordinates the platform queries.
#[derive(PartialEq)]
struct Coordinates {
    multiline_look: Option<Look>,
    generation: u64,
    content: Bounds<Pixels>,
    clip: Bounds<Pixels>,
    origin: Point<Pixels>,
    line_height: Pixels,
    scale: f32,
    head: usize,
    /// A multiline input's painted vertical offset: a wheel moves the composition's
    /// rows even while the caret, and so `origin`, is scrolled out of view. Zero for
    /// single-line inputs, whose `origin` already carries their offset.
    scroll: Pixels,
}

pub(super) struct InputState {
    multiline: Option<MultilineState>,
    look: Look,
    /// Declared `secure`: the line is bullets, and only ever made from them.
    secure: bool,
    /// Declared `frame`, as layout last read it.
    frame: bool,
    shaped: Option<Shaped>,
    generations: u64,
    shape_dirty: bool,
    coordinates: Option<Coordinates>,
    #[cfg(test)]
    coordinate_invalidations: u64,
    /// Logical horizontal offset of the line inside the content box, never negative.
    scroll: Pixels,
    scroll_key: Option<ScrollKey>,
    placement: Option<Placement>,
    /// The unit of the latest pointer selection while that selection stands.
    pointer_unit: Option<edits::UnitSelection>,
    /// The edit revision a double or triple click selected at: for it the field keeps its
    /// scroll offsets, as `NSTextField` and `NSTextView` do (txt-3). A drag, a key or JS
    /// makes another revision, which reveals the head again.
    still: Option<u64>,
    #[cfg(test)]
    pub(super) painted: Option<debug_tests::PaintedInput>,
}

impl InputState {
    pub(super) fn new() -> Self {
        Self {
            multiline: None,
            look: Look::of(
                &Style::default(),
                "",
                TextInks::LIGHT,
                &SystemColors::measured(dekto_core::ColorScheme::Light),
                &SessionFonts::default(),
            ),
            secure: false,
            frame: false,
            shaped: None,
            generations: 0,
            shape_dirty: true,
            coordinates: None,
            #[cfg(test)]
            coordinate_invalidations: 0,
            scroll: Pixels::ZERO,
            scroll_key: None,
            placement: None,
            pointer_unit: None,
            still: None,
            #[cfg(test)]
            painted: None,
        }
    }

    /// Re-reads the effective text `style`, its colour out of `system`, the placeholder, the
    /// default `ink` and the session's `fonts`. Invalidates the shaping when they changed;
    /// returns whether the line height changed, which changes the measure.
    pub(super) fn refresh(
        &mut self,
        style: &Style,
        placeholder: &str,
        ink: TextInks,
        system: &SystemColors,
        fonts: &SessionFonts,
    ) -> bool {
        let look = Look::of(style, placeholder, ink, system, fonts);
        if look == self.look {
            return false;
        }
        let remeasure = look.metrics != self.look.metrics;
        self.look = look;
        self.shape_dirty = true;
        if let Some(multiline) = &mut self.multiline {
            multiline.invalidate();
        }
        remeasure
    }

    /// Adopts the declared `secure` flag; a change shapes the line again. An input that
    /// becomes secure drops its old line and placement now, not at the next recording,
    /// which an input outside every clip may never reach: no shaping keeps the text it
    /// must hide. Until it is recorded again it has no geometry, as before its first
    /// recording.
    fn set_secure(&mut self, secure: bool) {
        if self.secure == secure {
            return;
        }
        self.secure = secure;
        self.shape_dirty = true;
        if secure {
            self.shaped = None;
            self.placement = None;
        }
    }

    /// Records the declared `frame` that layout now reads.
    pub(super) fn lay_out_frame(&mut self, node: dekto_core::NodeRef<'_>) {
        self.frame = field_frame::framed(node);
    }

    /// Invalidates shaping for a scale change, retaining the last geometry for IME queries.
    pub(super) fn forget_shapes(&mut self) {
        self.shape_dirty = true;
        if let Some(multiline) = &mut self.multiline {
            multiline.invalidate();
        }
    }

    /// Measures zero content width and device-snapped height: one line for single-line
    /// inputs, clamped visual rows for multiline inputs.
    pub(super) fn measure(
        &mut self,
        known: taffy::Size<Option<f32>>,
        available: taffy::Size<taffy::AvailableSpace>,
        scale: f32,
        text: &WindowTextSystem,
        counters: &mut Counters,
    ) -> taffy::Size<f32> {
        counters.measures += 1;
        if let Some(multiline) = &mut self.multiline {
            let width = known
                .width
                .or(match available.width {
                    taffy::AvailableSpace::Definite(width) => Some(width),
                    _ => None,
                })
                .map(|width| multiline_content_width(width, scale));
            return taffy::Size {
                width: 0.0,
                height: {
                    let height = multiline.height(width, &self.look, text, scale);
                    if width.is_some() {
                        multiline.last_width = width;
                        multiline.measured_height = Some(height);
                    }
                    height
                },
            };
        }
        taffy::Size {
            width: 0.0,
            height: (f32::from(self.look.metrics.snapped_line_height(scale)) * scale).ceil(),
        }
    }

    /// How far a multiline input's rows reach below a content box `viewport` logical
    /// points tall, from its own text model at the measured width. Zero for single-line
    /// inputs, which have no vertical scroll.
    pub(super) fn scroll_extent(
        &mut self,
        viewport: f64,
        text: &WindowTextSystem,
        scale: f32,
    ) -> f32 {
        let Some(multiline) = &mut self.multiline else {
            return 0.0;
        };
        multiline.scroll_extent(style::number(viewport), &self.look, text, scale)
    }

    /// Keeps multiline wrapping in unsnapped content space while its clip follows
    /// the snapped painted box; single-line placement retains its existing policy.
    pub(super) fn content_box(
        &self,
        bounds: Bounds<Pixels>,
        inset: taffy::Rect<f32>,
        outer_width: f32,
        scale: f32,
    ) -> Bounds<Pixels> {
        let mut content = super::paint::padding_box(bounds, inset, scale);
        if self.multiline.is_some() {
            // Taffy subtracts the sum of the two insets before measuring a leaf.
            content.size.width = px(multiline_content_width(
                outer_width - (inset.left + inset.right),
                scale,
            ));
        }
        content
    }

    /// Shapes if needed, updates the scroll offset if its inputs changed (only the focus
    /// target follows its caret; `NSTextField` draws any other field from its start), and
    /// stores the placement this frame paints and hit-tests with.
    // Large and called once per input from the paint loop: never inlined, so that loop
    // compiles the same whichever codegen unit this module shares with paint.
    #[inline(never)]
    pub(super) fn record(
        &mut self,
        edit: &EditState,
        frame: &Frame,
        text: &WindowTextSystem,
        counters: &mut Counters,
    ) {
        if let Some(multiline) = &mut self.multiline {
            multiline.record(edit, frame, &self.look, text, counters);
            return;
        }
        self.ensure_shaped(edit, frame.opacity, text, counters);
        let Some(shaped) = &self.shaped else {
            unreachable!("ensure_shaped stores a shaping");
        };
        let key = frame.focus_target.then(|| ScrollKey {
            revision: edit.revision(),
            width: f32::from(frame.content.size.width).to_bits(),
            generation: shaped.generation,
        });
        if self.scroll_key != key {
            counters.input_reveals += 1;
            self.scroll_key = key;
            self.scroll = if shaped.is_placeholder() || key.is_none() {
                Pixels::ZERO
            } else if key.map(|key| key.revision) == self.still {
                clamp(self.scroll, shaped.line.width(), frame.content.size.width)
            } else {
                reveal(
                    self.scroll,
                    shaped
                        .line
                        .x_for_index(shaped.line_offset(edit.selection().head).0),
                    shaped.line.width(),
                    frame.content.size.width,
                )
            };
        }
        let line_height = self.look.metrics.snapped_line_height(frame.scale);
        let top = frame.content.origin.y + (frame.content.size.height - line_height) / 2.0;
        let snap = |value: Pixels| px(layout::device(f32::from(value), frame.scale) / frame.scale);
        let selection = edit.selection();
        let selected =
            Some(selection.anchor.min(selection.head)..selection.anchor.max(selection.head))
                .filter(|range| frame.focus_target && !range.is_empty() && !shaped.is_placeholder())
                .map(|range| shaped.line_range(range));
        let head = frame.focused.then(|| shaped.line_offset(selection.head));
        let mut selection_color = frame.selection;
        selection_color.a *= frame.opacity;
        let mark = edit
            .marked_range()
            .filter(|range| !range.is_empty() && !shaped.is_placeholder())
            .map(|range| shaped.line_range(range));
        self.placement = Some(Placement {
            frame: frame.number,
            content: frame.content,
            clip: frame.clip,
            origin: gpui::point(snap(frame.content.origin.x - self.scroll), snap(top)),
            line_height,
            scale: frame.scale,
            selection: selected,
            selection_color,
            head,
            mark,
        });
    }

    fn ensure_shaped(
        &mut self,
        edit: &EditState,
        opacity: f32,
        text: &WindowTextSystem,
        counters: &mut Counters,
    ) {
        if !self.shape_dirty
            && let Some(shaped) = &mut self.shaped
            && shaped.opacity.to_bits() == opacity.to_bits()
            && shaped.shows(edit)
        {
            shaped.revision = edit.revision();
            return;
        }
        self.shape_dirty = false;
        counters.shapes += 1;
        let (drawn, content, color) = if edit.text().is_empty() {
            (
                Drawn::Placeholder,
                self.look.placeholder.clone(),
                self.look.placeholder_color,
            )
        } else if self.secure {
            let bullets = Bullets::of(edit.text(), Bullet::of(&self.look.font, text));
            let line = bullets.line();
            (Drawn::Bullets(bullets), line, self.look.color)
        } else {
            (
                Drawn::Text,
                SharedString::from(edit.text().to_owned()),
                self.look.color,
            )
        };
        let run = TextRun {
            len: content.len(),
            font: self.look.font.clone(),
            color: color.opacity(opacity),
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        // Core normalises every line separator out of input text and placeholders, so
        // GPUI's single-line shaper never sees a newline.
        let line = text.shape_line(content, self.look.metrics.font_size, &[run], None);
        self.generations += 1;
        self.shaped = Some(Shaped {
            revision: edit.revision(),
            drawn,
            opacity,
            #[cfg(test)]
            color,
            generation: self.generations,
            line,
        });
    }

    /// The placement and line of the latest frame, if that frame painted this input
    /// and its shaping still shows `edit`'s text.
    fn current(&self, edit: &EditState, frame: u64) -> Option<(&Placement, &Shaped)> {
        if self.shape_dirty {
            return None;
        }
        let placement = self
            .placement
            .as_ref()
            .filter(|placed| placed.frame == frame)?;
        let shaped = self.shaped.as_ref().filter(|shaped| shaped.shows(edit))?;
        Some((placement, shaped))
    }

    /// Window x of the caret position before line `offset` (clamped to the line).
    fn x_for(placement: &Placement, shaped: &Shaped, offset: LineOffset) -> Pixels {
        if shaped.is_placeholder() {
            return placement.origin.x;
        }
        placement.origin.x + shaped.line.x_for_index(offset.0)
    }

    /// The caret bar before line `offset`, device-snapped, in window coordinates.
    fn caret_rect(placement: &Placement, shaped: &Shaped, offset: LineOffset) -> Bounds<Pixels> {
        let x = Self::x_for(placement, shaped, offset);
        let snapped = px(layout::device(f32::from(x), placement.scale) / placement.scale);
        Bounds {
            origin: gpui::point(snapped, placement.origin.y),
            size: gpui::size(px(CARET_WIDTH), placement.line_height),
        }
    }

    /// The line's grapheme boundary closest to window x `x`. Positions outside the line
    /// clamp to its ends; a hit inside a grapheme cluster snaps to whichever edge of the
    /// cluster is nearer, so it never lands inside one.
    fn offset_for_x(placement: &Placement, shaped: &Shaped, x: Pixels) -> LineOffset {
        if shaped.is_placeholder() {
            return LineOffset(0);
        }
        let local = x - placement.origin.x;
        LineOffset(nearest_grapheme(&shaped.line, &shaped.line.text, local))
    }

    /// The start of the cluster under window x `x`, which a double click selects the word
    /// of; the line's end past its last glyph.
    fn under_x(placement: &Placement, shaped: &Shaped, x: Pixels) -> LineOffset {
        if shaped.is_placeholder() {
            return LineOffset(0);
        }
        let local = x - placement.origin.x;
        let text = &shaped.line.text;
        let nearest = nearest_grapheme(&shaped.line, text, local);
        LineOffset(under_grapheme(&shaped.line, text, local, nearest))
    }

    pub(super) fn is_multiline(&self) -> bool {
        self.multiline.is_some()
    }

    /// Whether `point`, inside this input, is on the selection as frame `frame` drew it:
    /// from one end to the other on a single line, at any height, and on the highlight of a
    /// row when multiline. False when that frame did not draw `edit`'s text.
    pub(super) fn on_selection(&self, edit: &EditState, frame: u64, point: Point<Pixels>) -> bool {
        if let Some(multiline) = &self.multiline {
            return multiline.on_selection(edit, frame, point);
        }
        let Some((placement, shaped)) = self.current(edit, frame) else {
            return false;
        };
        placement.selection.as_ref().is_some_and(|selected| {
            let x_for = |offset| Self::x_for(placement, shaped, offset);
            (x_for(selected.start)..x_for(selected.end)).contains(&point.x)
        })
    }

    /// The UTF-16 offset of the grapheme boundary closest to window x `x`.
    pub(super) fn utf16_for_x(
        &self,
        edit: &EditState,
        frame: u64,
        x: Pixels,
    ) -> Option<Utf16Offset> {
        let (placement, shaped) = self.current(edit, frame)?;
        Some(shaped.utf16_at(Self::offset_for_x(placement, shaped, x)))
    }

    /// Window-space bounds of UTF-16 `range` on the line, after the conversion rule
    /// rounds both ends out of surrogate pairs: the caret bar for an empty range.
    /// Between frames, map onto the last shaping and clamp into its content box.
    fn range_bounds(
        &self,
        edit: &EditState,
        frame: u64,
        range: Range<Utf16Offset>,
    ) -> Option<Bounds<Pixels>> {
        let placement = self.placement.as_ref()?;
        let Some(shaped) = self.shaped.as_ref() else {
            unreachable!("recorded placement retains its shaping until the next recording");
        };
        let current = self.current(edit, frame).is_some() && shaped.revision == edit.revision();
        // A new composition can extend beyond every old glyph. Use the last
        // painted caret there rather than inventing a position in unshaped text.
        if !current && range.start.0.min(range.end.0) > shaped.utf16_len() {
            let head = placement.head.unwrap_or(LineOffset(shaped.line.text.len()));
            return Some(clamp_bounds(
                Self::caret_rect(placement, shaped, head),
                placement.content,
            ));
        }
        let range = shaped.line_range_of_utf16(range);
        let bounds = if range.start == range.end {
            Self::caret_rect(placement, shaped, range.start)
        } else {
            let left = Self::x_for(placement, shaped, range.start);
            let right = Self::x_for(placement, shaped, range.end);
            Bounds {
                origin: gpui::point(left, placement.origin.y),
                size: gpui::size(right - left, placement.line_height),
            }
        };
        Some(if current {
            bounds
        } else {
            clamp_bounds(bounds, placement.content)
        })
    }

    /// Exact hit testing inside the current clip, or a best-effort old-shaping hit
    /// mapped back to a live grapheme boundary while geometry is stale.
    fn index_for_point(
        &self,
        edit: &EditState,
        frame: u64,
        point: Point<Pixels>,
    ) -> Option<Utf16Offset> {
        if self.current(edit, frame).is_some() {
            let placement = self.placement.as_ref()?;
            return placement
                .clip
                .contains(&point)
                .then(|| self.utf16_for_x(edit, frame, point.x))
                .flatten();
        }
        let placement = self.placement.as_ref()?;
        let Some(shaped) = self.shaped.as_ref() else {
            unreachable!("recorded placement retains its shaping until the next recording");
        };
        let offset = shaped.utf16_at(Self::offset_for_x(placement, shaped, point.x));
        let live = editing::utf16_to_utf8(edit.text(), offset);
        Some(editing::utf8_to_utf16(
            edit.text(),
            editing::grapheme_range(edit.text(), live).start,
        ))
    }

    /// `AppKit` must refresh after layout or caret movement changes the painted geometry.
    fn refresh_multiline_coordinates(&mut self, window: &mut Window) {
        let multiline = self
            .multiline
            .as_ref()
            .unwrap_or_else(|| unreachable!("multiline paint"));
        let frame = multiline
            .frame
            .as_ref()
            .unwrap_or_else(|| unreachable!("record before paint"));
        if frame.focused {
            let coordinates = Coordinates {
                multiline_look: Some(self.look.clone()),
                generation: multiline
                    .revision
                    .unwrap_or_else(|| unreachable!("record seeds revision")),
                content: frame.content,
                clip: frame.clip,
                origin: multiline
                    .caret
                    .map_or(frame.content.origin, |caret| caret.origin),
                line_height: multiline.line_height,
                scale: frame.scale,
                head: usize::from(multiline.affinity == super::input_lines::Affinity::Upstream),
                scroll: frame.scroll,
            };
            if self.coordinates.as_ref() != Some(&coordinates) {
                self.coordinates = Some(coordinates);
                window.invalidate_character_coordinates();
                test_count!(self.coordinate_invalidations);
            }
        }
    }

    /// Whether the recording of `frame` placed a caret: this input is the focus target of
    /// an active window and, when multiline, its caret row is inside the viewport.
    pub(super) fn drew_caret(&self, frame: u64) -> bool {
        match &self.multiline {
            Some(multiline) => {
                multiline.caret.is_some()
                    && multiline
                        .frame
                        .as_ref()
                        .is_some_and(|recorded| recorded.number == frame)
            }
            None => self
                .placement
                .as_ref()
                .is_some_and(|placement| placement.frame == frame && placement.head.is_some()),
        }
    }

    /// Paints the selection behind the line, the line, then the caret, all inside the
    /// clipped content box recorded this frame. `caret` is the editable focused input's
    /// ink and blink phase; without it the caret paints in the value ink.
    pub(super) fn paint(
        &mut self,
        caret: Option<super::input_caret::CaretInk>,
        window: &mut Window,
        cx: &mut App,
    ) {
        if let Some(multiline) = &self.multiline {
            multiline.paint(caret, window, cx);
            self.refresh_multiline_coordinates(window);
            return;
        }
        let (Some(placement), Some(shaped)) = (&self.placement, &self.shaped) else {
            unreachable!("inputs are painted only after they are recorded");
        };
        // GPUI snaps quad edges to device pixels; snapping here keeps the recorded
        // rectangles identical to the drawn ones.
        let snap = |offset: LineOffset| {
            let x = Self::x_for(placement, shaped, offset);
            px(layout::device(f32::from(x), placement.scale) / placement.scale)
        };
        let selection = placement.selection.as_ref().map(|range| {
            let left = snap(range.start);
            let right = snap(range.end);
            Bounds {
                origin: gpui::point(left, placement.origin.y),
                size: gpui::size(right - left, placement.line_height),
            }
        });
        // The composition's underline spans the marked glyphs along the bottom of the
        // line box; the line box top and height are already device-snapped.
        let underline = placement.mark.as_ref().map(|range| {
            let left = snap(range.start);
            let right = snap(range.end);
            let thickness = px(MARK_UNDERLINE);
            Bounds {
                origin: gpui::point(left, placement.origin.y + placement.line_height - thickness),
                size: gpui::size(right - left, thickness),
            }
        });
        let caret_bounds = placement
            .head
            .map(|head| Self::caret_rect(placement, shaped, head));
        let underline_color = self.look.color.opacity(shaped.opacity);
        let caret_color = caret.map_or(self.look.color, |caret| caret.color);
        // A hidden blink phase skips the quad only; `caret_bounds` keeps the geometry.
        let caret_quad = caret_bounds
            .filter(|_| caret.is_none_or(|caret| caret.shown))
            .map(|bounds| fill(bounds, caret_color.opacity(shaped.opacity)));
        window.with_content_mask(
            Some(ContentMask {
                bounds: placement.clip,
            }),
            |window| {
                if let Some(bounds) = selection {
                    window.paint_quad(fill(bounds, placement.selection_color));
                }
                // GPUI's text element logs and skips lines whose glyphs cannot be rasterized.
                let _ = shaped.line.paint(
                    placement.origin,
                    placement.line_height,
                    TextAlign::Left,
                    None,
                    window,
                    cx,
                );
                if let Some(bounds) = underline {
                    window.paint_quad(fill(bounds, underline_color));
                }
                if let Some(quad) = caret_quad {
                    window.paint_quad(quad);
                }
            },
        );
        if let Some(head) = placement.head {
            let coordinates = Coordinates {
                multiline_look: None,
                generation: shaped.generation,
                content: placement.content,
                clip: placement.clip,
                origin: placement.origin,
                line_height: placement.line_height,
                scale: placement.scale,
                head: head.0,
                scroll: Pixels::ZERO,
            };
            if self.coordinates.as_ref() != Some(&coordinates) {
                self.coordinates = Some(coordinates);
                // AppKit may have queried immediately after setMarkedText, before
                // this paint could replace the fallback with exact coordinates.
                window.invalidate_character_coordinates();
                test_count!(self.coordinate_invalidations);
            }
        }
        #[cfg(test)]
        {
            self.painted = Some(debug_tests::PaintedInput {
                text: shaped.line.text.clone(),
                placeholder: shaped.is_placeholder(),
                color: shaped.color,
                clip: placement.clip,
                origin: placement.origin,
                selection,
                selection_color: placement.selection_color,
                caret: caret_bounds,
                underline,
                scroll: self.scroll,
                line: std::sync::Arc::clone(&*shaped.line),
            });
        }
    }
}

/// One row of an input's text as a reorder drag's preview draws it, shaped again at the
/// preview's opacity: a shaping carries its opacity in its run colour, so the in-place
/// input's own shaping cannot be drawn at another one.
pub(super) struct PreviewRow {
    origin: Point<Pixels>,
    line_height: Pixels,
    line: ShapedLine,
    /// The run colour, opacity applied, for tests.
    #[cfg(test)]
    color: Hsla,
}

impl PreviewRow {
    pub(super) fn paint(&self, window: &mut Window, cx: &mut App) {
        // GPUI's text element logs and skips lines whose glyphs cannot be rasterized.
        let _ = self.line.paint(
            self.origin,
            self.line_height,
            TextAlign::Left,
            None,
            window,
            cx,
        );
    }
}

impl InputState {
    /// Appends to `rows` the text this input shows in place, drawn in content box
    /// `content` at `opacity` instead: a single line at its own horizontal offset, or the
    /// multiline rows (text or placeholder) the latest recording placed, moved by the
    /// content box's travel. It reads the input's shaping and placement and writes
    /// neither, so the in-place input paints, hit-tests and answers input-method queries
    /// exactly as its frame recorded it. No caret, selection or composition underline.
    /// Each row is shaped again; GPUI's line layout cache holds it from the frame
    /// before, so only the run colour is new. An input no recording has reached yet
    /// (outside every clip so far) has nothing shaped and adds no row.
    pub(super) fn preview_rows(
        &self,
        content: Bounds<Pixels>,
        opacity: f32,
        scale: f32,
        text: &WindowTextSystem,
        rows: &mut Vec<PreviewRow>,
    ) {
        let snap = |value: Pixels| px(layout::device(f32::from(value), scale) / scale);
        let mut push = |source: SharedString, origin: Point<Pixels>, line_height, color: Hsla| {
            let color = color.opacity(opacity);
            let run = TextRun {
                len: source.len(),
                font: MultilineState::font(&self.look),
                color,
                background_color: None,
                underline: None,
                strikethrough: None,
            };
            rows.push(PreviewRow {
                origin: gpui::point(snap(origin.x), snap(origin.y)),
                line_height,
                line: text.shape_line(source, self.look.metrics.font_size, &[run], None),
                #[cfg(test)]
                color,
            });
        };
        let muted = self.look.placeholder_color;
        if let Some(multiline) = &self.multiline {
            let Some(frame) = &multiline.frame else {
                return;
            };
            let travel = content.origin - frame.content.origin;
            let shown = multiline
                .rows
                .iter()
                .map(|row| (row, self.look.color))
                .chain(multiline.placeholder_rows.iter().map(|row| (row, muted)));
            for (row, color) in shown {
                push(
                    row.line.text.clone(),
                    row.origin + travel,
                    multiline.line_height,
                    color,
                );
            }
            return;
        }
        let Some(shaped) = &self.shaped else {
            return;
        };
        let line_height = self.look.metrics.snapped_line_height(scale);
        let top = content.origin.y + (content.size.height - line_height) / 2.0;
        push(
            shaped.line.text.clone(),
            gpui::point(content.origin.x - self.scroll, top),
            line_height,
            if shaped.is_placeholder() {
                muted
            } else {
                self.look.color
            },
        );
    }
}

fn nearest_grapheme(line: &ShapedLine, text: &str, local: Pixels) -> usize {
    // GPUI's estimate is a glyph start, which can be inside a cluster, and is the
    // line end for any x past the last glyph's start; the true nearest boundary is
    // an edge of its cluster or one of their neighbours.
    let hit = text.floor_char_boundary(line.closest_index_for_x(local));
    let cluster = editing::grapheme_range(text, ByteOffset(hit));
    let previous = cluster.start.0.checked_sub(1).map_or(0, |before| {
        editing::grapheme_range(text, ByteOffset(text.floor_char_boundary(before)))
            .start
            .0
    });
    let next = text
        .get(cluster.end.0..)
        .and_then(|rest| rest.chars().next())
        .map_or(text.len(), |scalar| {
            editing::grapheme_range(text, ByteOffset(cluster.end.0 + scalar.len_utf8()))
                .end
                .0
        });
    let distance = |offset: usize| f32::from((line.x_for_index(offset) - local).abs());
    // Ties keep the earliest candidate.
    [cluster.end.0, previous, next]
        .into_iter()
        .fold(cluster.start.0, |best, candidate| {
            if distance(candidate) < distance(best) {
                candidate
            } else {
                best
            }
        })
}

/// The start of the cluster under `local` on `line`, given `nearest`, the grapheme boundary
/// closest to it: left of `nearest` the cluster before it, so the right half of a word's last
/// letter is that word's, as in `NSTextView`.
fn under_grapheme(line: &ShapedLine, text: &str, local: Pixels, nearest: usize) -> usize {
    match nearest.checked_sub(1) {
        Some(before) if local < line.x_for_index(nearest) => {
            editing::grapheme_range(text, ByteOffset(text.floor_char_boundary(before)))
                .start
                .0
        }
        _ => nearest,
    }
}

/// Keep fallback geometry inside the last content box, including its caret width.
fn clamp_bounds(mut bounds: Bounds<Pixels>, content: Bounds<Pixels>) -> Bounds<Pixels> {
    bounds.size.width = bounds.size.width.max(Pixels::ZERO).min(content.size.width);
    bounds.size.height = bounds
        .size
        .height
        .max(Pixels::ZERO)
        .min(content.size.height);
    bounds.origin.x = bounds
        .origin
        .x
        .max(content.origin.x)
        .min(content.right() - bounds.size.width);
    bounds.origin.y = bounds
        .origin
        .y
        .max(content.origin.y)
        .min(content.bottom() - bounds.size.height);
    bounds
}

/// The smallest change to `scroll` that shows a caret at line x `head` in a content box
/// `width` wide, clamped so no space opens past the line's end (plus the caret).
fn reveal(scroll: Pixels, head: Pixels, line_width: Pixels, width: Pixels) -> Pixels {
    let caret = px(CARET_WIDTH);
    let mut scroll = scroll;
    if head < scroll {
        scroll = head;
    } else if head + caret > scroll + width {
        scroll = head + caret - width;
    }
    clamp(scroll, line_width, width)
}

/// `scroll` clamped so no space opens past the end of a line `line_width` wide, plus the
/// caret, in a content box `width` wide.
fn clamp(scroll: Pixels, line_width: Pixels, width: Pixels) -> Pixels {
    scroll
        .min(line_width + px(CARET_WIDTH) - width)
        .max(Pixels::ZERO)
}

impl Renderer {
    /// Ensures input `id`'s derived state shows its current look; queues a remeasure
    /// when its line height changed.
    pub(super) fn refresh_input(&mut self, slot: super::Slot, node: dekto_core::NodeRef<'_>) {
        let dekto_core::NodeKind::Element(dekto_core::Kind::TextInput(input)) = node.kind() else {
            unreachable!("input state belongs to a TextInput");
        };
        let activity = self.activity(node.id(), &input.props);
        let style = field_frame::effective(node, &input.props, activity);
        let ink = field_frame::inks(node, &input.props, self.selection_look.colors.ink);
        let state = self.nodes.get_mut(slot);
        let layout = state.layout;
        let Some(input_state) = state.input_mut() else {
            unreachable!("TextInput nodes own input state");
        };
        if let Some(config) = input.multiline {
            self.inputs.multiline.insert(node.id());
            let multiline = input_state
                .multiline
                .get_or_insert_with(|| MultilineState::new(config));
            multiline.config = config;
            multiline.fixed = input.props.style.height.is_some();
        }
        input_state.set_secure(input.secure);
        if input_state.refresh(
            &style,
            &input.placeholder,
            ink,
            &self.system_colors,
            &self.fonts,
        ) && self.layout.mark_dirty(layout)
        {
            self.counters.layout_writes += 1;
        }
    }

    /// Whether layout has yet to read the declared frame of the input at `slot`, whose
    /// padding and border it changes: a commit may change it without the style.
    pub(super) fn frame_changed(&self, slot: super::Slot, node: dekto_core::NodeRef<'_>) -> bool {
        self.nodes
            .get(slot)
            .input_ref()
            .is_some_and(|state| state.frame != field_frame::framed(node))
    }

    /// The focus target when it is a live, shown `TextInput`: the only node the shared
    /// GPUI input handler may route to. Callers re-check this on every callback,
    /// because one GPUI focus handle serves every field.
    pub(crate) fn focused_input(&self, tree: &Tree) -> Option<NodeId> {
        self.focus
            .target
            .filter(|&id| tree.edit_state(id).is_some() && self.eligible(tree, id))
    }
}

#[cfg(test)]
#[path = "../tests/multiline.rs"]
mod multiline_tests;

#[cfg(test)]
#[path = "../tests/multiline_ime.rs"]
mod multiline_ime_tests;

#[cfg(test)]
#[path = "../tests/multiline_scroll.rs"]
mod multiline_scroll_tests;

#[cfg(test)]
#[path = "../tests/multiline_keys.rs"]
mod multiline_keys_tests;

#[cfg(test)]
pub(crate) mod debug_tests;
