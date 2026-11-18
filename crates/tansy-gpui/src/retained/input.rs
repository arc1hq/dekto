//! Retained `TextInput` drawing and geometry: single-line and multiline leaves.
//! The single-line path keeps one shaped line per input, painted,
//! hit-tested and measured from exactly the same placement.
//!
//! The live text comes from core's `EditState`, never from props. A shaping is reused
//! while the edit revision is unchanged, and also when a newer revision kept the text
//! (a selection-only change): only a text or look change shapes again. The horizontal
//! scroll offset is recomputed only when the revision, content width or shaping
//! changes, so an unchanged frame does no text work and allocates nothing here.
//!
//! Recording a frame stores the line's placement (content box, clip, scrolled line
//! origin). Paint and every coordinate conversion read that placement, so a click maps
//! to the same glyphs the user sees. GPUI line APIs take UTF-8 byte indices; UTF-16
//! offsets, which platform text input uses, are converted at this boundary.
//!
//! A multiline input scrolls vertically through its node's ordinary scroll state, so
//! wheel routing and indicators are the containers' own; its extent comes from the
//! text model, and only rows inside the scrolled viewport are shaped and painted.
use super::{Counters, Renderer, layout, text::Metrics};
use crate::{
    overlay::{self, Activity},
    selection_colors::TextInks,
    style,
};
use gpui::{
    App, Bounds, ContentMask, Font, FontWeight, Hsla, Pixels, Point, ShapedLine, SharedString,
    TextAlign, TextRun, Window, WindowTextSystem, fill, px,
};
use std::ops::Range;
use tansy_core::{
    Event, EventKind, NodeId, Props, TextChange, Tree,
    editing::{self, ByteOffset, EditCommand, EditState, Selection, Utf16Offset},
};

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
    weight: FontWeight,
    placeholder: SharedString,
}

impl Look {
    /// The input's look in its effective style. A style with no colour takes the
    /// window's label ink for the value and its placeholder ink for the placeholder, as
    /// an editable `NSTextField` draws them; an explicit colour always wins, with its
    /// placeholder at [`PLACEHOLDER_ALPHA`].
    fn of(props: &Props, activity: Activity, placeholder: &str, ink: TextInks) -> Self {
        let style = overlay::effective(props, activity);
        let explicit = style.color.map(style::color);
        Self {
            metrics: Metrics::of(&style),
            color: explicit.unwrap_or(ink.label),
            placeholder_color: explicit
                .map_or(ink.placeholder, |color| color.opacity(PLACEHOLDER_ALPHA)),
            weight: style::weight(style.font_weight),
            placeholder: SharedString::from(placeholder.to_owned()),
        }
    }
}

/// One shaping of the live text, or of the placeholder while the text is empty.
struct Shaped {
    /// Latest edit revision known to show exactly this text.
    revision: u64,
    placeholder: bool,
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
    /// selection-only change compares the text once, without allocating.
    fn shows(&self, edit: &EditState) -> bool {
        self.revision == edit.revision()
            || if self.placeholder {
                edit.text().is_empty()
            } else {
                self.line.text.as_ref() == edit.text()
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
    /// Non-empty ordered byte selection to draw while this field is the focus target,
    /// including when its window is inactive.
    selection: Option<Range<usize>>,
    /// The selection colour, ancestor opacity applied.
    selection_color: Hsla,
    /// Byte head of the caret; `None` while the input lacks focus.
    head: Option<usize>,
    /// Non-empty byte range of the input-method composition to underline.
    mark: Option<Range<usize>>,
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

/// What the last paint drew, for tests.
#[cfg(test)]
#[derive(Clone, Debug)]
pub(crate) struct PaintedInput {
    pub(crate) text: SharedString,
    pub(crate) placeholder: bool,
    pub(crate) color: Hsla,
    pub(crate) clip: Bounds<Pixels>,
    pub(crate) origin: Point<Pixels>,
    pub(crate) selection: Option<Bounds<Pixels>>,
    /// The colour the selection quad was filled with, opacity applied.
    pub(crate) selection_color: Hsla,
    pub(crate) caret: Option<Bounds<Pixels>>,
    pub(crate) underline: Option<Bounds<Pixels>>,
    pub(crate) scroll: Pixels,
    pub(crate) line: std::sync::Arc<gpui::LineLayout>,
}

/// A multiline input's selection quads, their fill and its caret, for tests.
#[cfg(test)]
#[derive(Clone, Debug)]
pub(crate) struct PaintedMultiline {
    pub(crate) selection: Vec<Bounds<Pixels>>,
    pub(crate) fill: Hsla,
    pub(crate) caret: Option<Bounds<Pixels>>,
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
    #[cfg(test)]
    pub(super) painted: Option<PaintedInput>,
}

impl InputState {
    pub(super) fn new() -> Self {
        Self {
            multiline: None,
            look: Look::of(&Props::default(), Activity::IDLE, "", TextInks::LIGHT),
            shaped: None,
            generations: 0,
            shape_dirty: true,
            coordinates: None,
            #[cfg(test)]
            coordinate_invalidations: 0,
            scroll: Pixels::ZERO,
            scroll_key: None,
            placement: None,
            #[cfg(test)]
            painted: None,
        }
    }

    /// Re-reads the effective text style, placeholder and default `ink`. Invalidates the
    /// shaping when they changed; returns whether the line height changed, which changes
    /// the measure.
    pub(super) fn refresh(
        &mut self,
        props: &Props,
        activity: Activity,
        placeholder: &str,
        ink: TextInks,
    ) -> bool {
        let look = Look::of(props, activity, placeholder, ink);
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

    /// Shapes if needed, updates the scroll offset if its inputs changed, and stores
    /// the placement this frame paints and hit-tests with.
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
        let width = frame.content.size.width;
        let key = ScrollKey {
            revision: edit.revision(),
            width: f32::from(width).to_bits(),
            generation: shaped.generation,
        };
        if self.scroll_key != Some(key) {
            counters.input_reveals += 1;
            self.scroll_key = Some(key);
            self.scroll = if shaped.placeholder {
                Pixels::ZERO
            } else {
                reveal(
                    self.scroll,
                    shaped.line.x_for_index(edit.selection().head.0),
                    shaped.line.width(),
                    width,
                )
            };
        }
        let line_height = self.look.metrics.snapped_line_height(frame.scale);
        let top = frame.content.origin.y + (frame.content.size.height - line_height) / 2.0;
        let snap = |value: Pixels| px(layout::device(f32::from(value), frame.scale) / frame.scale);
        let selection = edit.selection();
        let selected = Some(
            selection.anchor.0.min(selection.head.0)..selection.anchor.0.max(selection.head.0),
        )
        .filter(|range| frame.focus_target && !range.is_empty() && !shaped.placeholder);
        let head = frame.focused.then_some(if shaped.placeholder {
            0
        } else {
            selection.head.0
        });
        let mut selection_color = frame.selection;
        selection_color.a *= frame.opacity;
        let mark = edit
            .marked_range()
            .map(|range| range.start.0..range.end.0)
            .filter(|range| !range.is_empty() && !shaped.placeholder);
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
        let placeholder = edit.text().is_empty();
        let (content, color) = if placeholder {
            (self.look.placeholder.clone(), self.look.placeholder_color)
        } else {
            (SharedString::from(edit.text().to_owned()), self.look.color)
        };
        let run = TextRun {
            len: content.len(),
            font: Font {
                weight: self.look.weight,
                ..Font::default()
            },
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
            placeholder,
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

    /// Window x of the caret position before byte `offset` (clamped to the line).
    fn x_for_byte(placement: &Placement, shaped: &Shaped, offset: usize) -> Pixels {
        if shaped.placeholder {
            return placement.origin.x;
        }
        placement.origin.x + shaped.line.x_for_index(offset)
    }

    /// The caret bar before byte `offset`, device-snapped, in window coordinates.
    fn caret_rect(placement: &Placement, shaped: &Shaped, offset: usize) -> Bounds<Pixels> {
        let x = Self::x_for_byte(placement, shaped, offset);
        let snapped = px(layout::device(f32::from(x), placement.scale) / placement.scale);
        Bounds {
            origin: gpui::point(snapped, placement.origin.y),
            size: gpui::size(px(CARET_WIDTH), placement.line_height),
        }
    }

    /// The grapheme boundary closest to window x `x`, as a byte offset. Positions
    /// outside the line clamp to its ends; a hit inside a grapheme cluster snaps to
    /// whichever edge of the cluster is nearer, so it never lands inside one.
    fn byte_for_x(placement: &Placement, shaped: &Shaped, text: &str, x: Pixels) -> usize {
        if shaped.placeholder {
            return 0;
        }
        let local = x - placement.origin.x;
        nearest_grapheme(&shaped.line, text, local)
    }

    /// Window x of the caret before UTF-16 offset `offset`. Test-only: tests probe the
    /// painted line geometry through it; no production path asks for a bare caret x.
    #[cfg(test)]
    pub(super) fn x_for_utf16(
        &self,
        edit: &EditState,
        frame: u64,
        offset: Utf16Offset,
    ) -> Option<Pixels> {
        let (placement, shaped) = self.current(edit, frame)?;
        let bytes = editing::utf16_to_utf8(edit.text(), offset);
        Some(Self::x_for_byte(placement, shaped, bytes.0))
    }

    /// The UTF-16 offset of the grapheme boundary closest to window x `x`.
    pub(super) fn utf16_for_x(
        &self,
        edit: &EditState,
        frame: u64,
        x: Pixels,
    ) -> Option<Utf16Offset> {
        let (placement, shaped) = self.current(edit, frame)?;
        let bytes = Self::byte_for_x(placement, shaped, edit.text(), x);
        Some(editing::utf8_to_utf16(edit.text(), ByteOffset(bytes)))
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
        let text = if shaped.placeholder {
            ""
        } else {
            shaped.line.text.as_ref()
        };
        // A new composition can extend beyond every old glyph. Use the last
        // painted caret there rather than inventing a position in unshaped text.
        if !current && range.start.0.min(range.end.0) > text.encode_utf16().count() {
            let head = placement.head.unwrap_or(text.len());
            return Some(clamp_bounds(
                Self::caret_rect(placement, shaped, head),
                placement.content,
            ));
        }
        let bytes = editing::utf16_range_to_utf8(text, range);
        let bounds = if bytes.start == bytes.end {
            Self::caret_rect(placement, shaped, bytes.start.0)
        } else {
            let left = Self::x_for_byte(placement, shaped, bytes.start.0);
            let right = Self::x_for_byte(placement, shaped, bytes.end.0);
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
        let text = if shaped.placeholder {
            ""
        } else {
            shaped.line.text.as_ref()
        };
        let byte = Self::byte_for_x(placement, shaped, text, point.x);
        let offset = editing::utf8_to_utf16(text, ByteOffset(byte));
        let live = editing::utf16_to_utf8(edit.text(), offset);
        Some(editing::utf8_to_utf16(
            edit.text(),
            editing::grapheme_range(edit.text(), live).start,
        ))
    }

    /// The caret bar at the selection head in window coordinates. `None` when the
    /// latest frame did not paint the current text. Test-only: tests observe the
    /// painted caret through it; IME placement goes through the range bounds instead.
    #[cfg(test)]
    pub(super) fn caret_bounds(&self, edit: &EditState, frame: u64) -> Option<Bounds<Pixels>> {
        let (placement, shaped) = self.current(edit, frame)?;
        Some(Self::caret_rect(placement, shaped, edit.selection().head.0))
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
                #[cfg(test)]
                {
                    self.coordinate_invalidations += 1;
                }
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
        let snap = |offset: usize| {
            let x = Self::x_for_byte(placement, shaped, offset);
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
                head,
                scroll: Pixels::ZERO,
            };
            if self.coordinates.as_ref() != Some(&coordinates) {
                self.coordinates = Some(coordinates);
                // AppKit may have queried immediately after setMarkedText, before
                // this paint could replace the fallback with exact coordinates.
                window.invalidate_character_coordinates();
                #[cfg(test)]
                {
                    self.coordinate_invalidations += 1;
                }
            }
        }
        #[cfg(test)]
        {
            self.painted = Some(PaintedInput {
                text: shaped.line.text.clone(),
                placeholder: shaped.placeholder,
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

    /// The row's text, window origin and run colour, for tests.
    #[cfg(test)]
    pub(super) fn painted(&self) -> (SharedString, Point<Pixels>, Hsla) {
        (self.line.text.clone(), self.origin, self.color)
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
            if shaped.placeholder {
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
    scroll.min(line_width + caret - width).max(Pixels::ZERO)
}

impl Renderer {
    /// Ensures input `id`'s derived state shows its current look; queues a remeasure
    /// when its line height changed.
    pub(super) fn refresh_input(&mut self, slot: super::Slot, node: tansy_core::NodeRef<'_>) {
        let tansy_core::NodeKind::Element(tansy_core::Kind::TextInput(input)) = node.kind() else {
            unreachable!("input state belongs to a TextInput");
        };
        let activity = self.activity(node.id(), &input.props);
        let ink = self.selection_look.colors.ink;
        let state = self.nodes.get_mut(slot);
        let layout = state.layout;
        let Some(input_state) = state.input_mut() else {
            unreachable!("TextInput nodes own input state");
        };
        if let Some(config) = input.multiline {
            self.multiline_inputs.insert(node.id());
            let multiline = input_state
                .multiline
                .get_or_insert_with(|| MultilineState::new(config));
            multiline.config = config;
            multiline.fixed = input.props.style.height.is_some();
        }
        if input_state.refresh(&input.props, activity, &input.placeholder, ink)
            && self.layout.mark_dirty(layout)
        {
            self.counters.layout_writes += 1;
        }
    }

    /// The focus target when it is a live, shown `TextInput`: the only node the shared
    /// GPUI input handler may route to. Callers re-check this on every callback,
    /// because one GPUI focus handle serves every field.
    pub(crate) fn focused_input(&self, tree: &Tree) -> Option<NodeId> {
        self.focus
            .target
            .filter(|&id| tree.edit_state(id).is_some() && self.eligible(tree, id))
    }

    /// What the native Edit menu can act on now: the single rule its items' listeners
    /// are registered by. A focused input wins; without one (nothing focused, a
    /// non-input focus target, an input hidden in a closed modal) the window's text
    /// selection is the target, and with neither every item is unavailable.
    pub(crate) fn edit_availability(&self, tree: &Tree) -> EditAvailability {
        let Some(id) = self.focused_input(tree) else {
            return self.text_edit_availability();
        };
        let Some(tansy_core::NodeKind::Element(tansy_core::Kind::TextInput(input))) =
            tree.get(id).map(tansy_core::NodeRef::kind)
        else {
            unreachable!("the focused input is a live TextInput");
        };
        // The same test the Copy key makes before it writes the clipboard.
        let selected = tree
            .edit_state(id)
            .is_some_and(|edit| !edit.selected_text().is_empty());
        EditAvailability::Input {
            editable: input.editable,
            selected,
        }
    }

    /// The content box input `id` was last recorded with, possibly from an older
    /// frame; `None` before its first recording.
    pub(crate) fn input_content_bounds(&self, id: NodeId) -> Option<Bounds<Pixels>> {
        let state = self.nodes.get(self.nodes.slot(id)?).input_ref()?;
        if let Some(multiline) = &state.multiline {
            return Some(multiline.frame.as_ref()?.content);
        }
        Some(state.placement.as_ref()?.content)
    }

    /// Brings only the queried input up to date before an immediate OS query, so the
    /// answer is the geometry the next paint draws: its wrap index takes core's damage,
    /// then, for the focused input, its scroll offset takes the clamp and caret reveal
    /// that the next layout would apply. No layout runs: the viewport is the last
    /// layout's content box, or for a content-sized field the content height its new
    /// rows give. Layout then finds the reveal done, unless it lays out another
    /// viewport height (see `MultilineState::reveal_caret`).
    pub(crate) fn sync_input_ime(&mut self, tree: &mut Tree, id: NodeId, window: &Window) {
        let Some(slot) = self.nodes.slot(id) else {
            return;
        };
        let text = window.text_system();
        let scale = window.scale_factor();
        let focused = self.focus.target == Some(id);
        let laid_out = self.input_viewport(slot, self.is_row_root(slot), scale);
        let state = self.nodes.get_mut(slot);
        let (super::nodes::Content::Input(input), scroll) =
            (&mut state.content, state.scroll.as_deref_mut())
        else {
            return;
        };
        let InputState {
            multiline: Some(multiline),
            look,
            ..
        } = &mut **input
        else {
            return;
        };
        let damage = tree.take_input_damage(id);
        let edit = tree
            .edit_state(id)
            .unwrap_or_else(|| unreachable!("live input"));
        multiline.sync(edit, damage, look, text);
        // Before its first paint the input has no geometry for a query to answer from.
        let (true, Some(scroll), Some(_)) = (focused, scroll, &multiline.frame) else {
            return;
        };
        let height = multiline.predicted_viewport(laid_out.height, look, text, scale);
        scroll.clamp(super::Axes {
            x: 0.0,
            y: multiline.scroll_extent(height, look, text, scale),
        });
        let reveal = multiline.reveal_caret(
            edit,
            look,
            text,
            scroll,
            RevealViewport {
                height,
                scale,
                query: true,
            },
        );
        if let Some(reveal) = reveal {
            if reveal.revealed {
                self.counters.input_reveals += 1;
            }
            self.a11y_dirty |= reveal.moved;
            if reveal.moved {
                self.animation.indicator_scrolled(id);
            }
        }
    }

    /// Exact multiline IME geometry; single-line inputs retain their fallback policy.
    pub(crate) fn input_ime_bounds(
        &mut self,
        tree: &Tree,
        id: NodeId,
        range: Range<Utf16Offset>,
        text: &WindowTextSystem,
        selection: bool,
    ) -> Vec<Bounds<Pixels>> {
        let Some(slot) = self.nodes.slot(id) else {
            return Vec::new();
        };
        let Some(edit) = tree.edit_state(id) else {
            return Vec::new();
        };
        let node = self.nodes.get_mut(slot);
        let offset = live_offset(node.scroll.as_deref());
        let Some(state) = node.input_mut() else {
            return Vec::new();
        };
        if let Some(multiline) = &mut state.multiline {
            return multiline.ime_bounds(edit, range, &state.look, text, selection, offset);
        }
        if selection && range.is_empty() {
            return Vec::new();
        }
        state
            .range_bounds(edit, self.frame, range)
            .into_iter()
            .filter(|bounds| !selection || bounds.size.width > Pixels::ZERO)
            .collect()
    }

    /// Resolves a point against current multiline rows without waiting for paint.
    pub(crate) fn input_ime_index(
        &mut self,
        tree: &Tree,
        id: NodeId,
        point: Point<Pixels>,
        text: &WindowTextSystem,
    ) -> Option<Utf16Offset> {
        let node = self.nodes.get_mut(self.nodes.slot(id)?);
        let offset = live_offset(node.scroll.as_deref());
        let state = node.input_mut()?;
        let edit = tree.edit_state(id)?;
        if let Some(multiline) = &mut state.multiline {
            return multiline.ime_index(edit, point, &state.look, text, offset);
        }
        state.index_for_point(edit, self.frame, point)
    }

    /// `InputState::range_bounds` of input `id` against the latest frame.
    #[cfg(test)]
    pub(crate) fn input_range_bounds(
        &self,
        tree: &Tree,
        id: NodeId,
        range: Range<Utf16Offset>,
    ) -> Option<Bounds<Pixels>> {
        let state = self.nodes.get(self.nodes.slot(id)?).input_ref()?;
        state.range_bounds(tree.edit_state(id)?, self.frame, range)
    }

    /// Queues a `change_text` snapshot of input `id` when it subscribes or is
    /// controlled: a controlled input's JS wrapper needs every revision to compute its
    /// `set_input_state` requests, with or without a user handler. Call after any
    /// native change of its text, selection or mark; the event joins the same queue as
    /// focus and key events, so post order is preserved. A multiline input also asks
    /// the next layout to reveal its caret row in its scroll ancestors.
    pub(crate) fn post_text_change(&mut self, tree: &mut Tree, id: NodeId, text_changed: bool) {
        if text_changed {
            self.clear_combobox_on_type(tree, id);
        }
        if self.multiline_inputs.contains(&id) {
            // The next layout shows the moved caret in the input's scroll ancestors.
            self.focus.caret = Some(id);
        }
        let Some(tansy_core::NodeKind::Element(tansy_core::Kind::TextInput(input))) =
            tree.get(id).map(tansy_core::NodeRef::kind)
        else {
            unreachable!("snapshots are posted only after an edit of a live input");
        };
        if input.change_text || input.value.is_some() {
            self.post_snapshot(tree, id, false);
        }
    }

    /// Queues one `sync: true` snapshot for each `set_input_state` reply (an
    /// acknowledgement or a resync) of commit `changes`, whether or not the input
    /// subscribes: the wrapper that sent the request waits for it. Call once per
    /// accepted batch, before anything else posts for it.
    pub(crate) fn post_input_replies(&mut self, tree: &Tree, changes: &tansy_core::ChangeSet) {
        for change in changes
            .live
            .iter()
            .filter(|change| change.input_reply.is_some())
        {
            self.post_snapshot(tree, change.id, true);
        }
    }

    fn post_snapshot(&mut self, tree: &Tree, id: NodeId, sync: bool) {
        let Some(edit) = tree.edit_state(id) else {
            unreachable!("snapshots are posted only for a live TextInput, which owns edit state");
        };
        self.focus.post(Event {
            node: id,
            kind: EventKind::ChangeText(TextChange::from_edit_state(edit).with_sync(sync)),
        });
    }

    /// Queues `submit` for input `id` when it subscribes.
    pub(crate) fn post_submit(&mut self, tree: &Tree, id: NodeId) {
        if let Some(tansy_core::NodeKind::Element(tansy_core::Kind::TextInput(input))) =
            tree.get(id).map(tansy_core::NodeRef::kind)
            && input.submit
        {
            self.focus.post(Event {
                node: id,
                kind: EventKind::Submit,
            });
        }
    }

    /// The grapheme boundary of input `id` under window point `position` in the latest
    /// frame: by x alone on a single line; when multiline, on the row under it at the
    /// live offset, painted or scrolled away (`MultilineState::hit`). The flag is
    /// whether the point lies past its row's end. `None` when the input did not
    /// record the latest frame.
    fn input_offset(
        &mut self,
        tree: &mut Tree,
        id: NodeId,
        position: Point<Pixels>,
        text: &WindowTextSystem,
    ) -> Option<(usize, bool, Selection)> {
        let frame = self.frame;
        let node = self.nodes.get_mut(self.nodes.slot(id)?);
        let offset = live_offset(node.scroll.as_deref());
        let state = node.input_mut()?;
        if let Some(multiline) = &mut state.multiline {
            // An edit since the last frame must reach the wrap index before its rows
            // are read against the live text.
            let damage = tree.take_input_damage(id);
            let edit = tree.edit_state(id)?;
            multiline.sync(edit, damage, &state.look, text);
            multiline
                .frame
                .as_ref()
                .filter(|recorded| recorded.number == frame)?;
            let hit = multiline.hit(edit, position, &state.look, text, offset)?;
            return Some((hit.byte, hit.row_end, edit.selection()));
        }
        let edit = tree.edit_state(id)?;
        let (placement, shaped) = state.current(edit, frame)?;
        Some((
            InputState::byte_for_x(placement, shaped, edit.text(), position.x),
            false,
            edit.selection(),
        ))
    }

    /// After a pointer selection of input `id`: a multiline caret placed past a row's
    /// end draws at that row's end (upstream at a soft wrap) for this revision, and a
    /// pointer move drops any vertical goal.
    fn finish_pointer(&mut self, tree: &Tree, id: NodeId, row_end: bool) {
        let (revision, input) = self.live_input(tree, id);
        // A single-line input has no rows, so neither a goal nor an affinity.
        if let Some(multiline) = &mut input.multiline {
            multiline.goal = None;
            multiline.set_affinity(row_end, revision);
        }
    }

    /// The edit revision and retained state of input `id`, which the caller has just
    /// resolved a pointer or key against, so both exist.
    fn live_input(&mut self, tree: &Tree, id: NodeId) -> (u64, &mut InputState) {
        let revision = tree.edit_state(id).map_or_else(
            || unreachable!("a resolved input is live"),
            EditState::revision,
        );
        let input = self
            .nodes
            .slot(id)
            .and_then(|slot| self.nodes.get_mut(slot).input_mut())
            .unwrap_or_else(|| unreachable!("a live TextInput owns input state"));
        (revision, input)
    }

    /// Resolves caret `motion` on focused multiline input `id`. Core's pending damage
    /// first reaches the wrap index, and the scroll offset takes the clamp and reveal
    /// the next layout would apply, exactly as for an IME query (`sync_input_ime`),
    /// so the plan reads the rows the next paint draws. A page is the content box
    /// height less one row, at least one row. `None` for a single-line or unpainted
    /// input.
    pub(crate) fn caret_plan(
        &mut self,
        tree: &mut Tree,
        id: NodeId,
        motion: Motion,
        window: &Window,
    ) -> Option<CaretPlan> {
        self.sync_input_ime(tree, id, window);
        let slot = self.nodes.slot(id)?;
        let scale = window.scale_factor();
        let viewport = self.input_viewport(slot, self.is_row_root(slot), scale);
        let input = self.nodes.get_mut(slot).input_mut()?;
        let multiline = input.multiline.as_mut()?;
        let line = f64::from(input.look.metrics.snapped_line_height(scale));
        // A finite, non-negative layout height over a positive line height; `as`
        // saturates, and the plan clamps the row anyway.
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let page_rows = if line > 0.0 {
            ((viewport.height / line).floor() as usize).saturating_sub(1)
        } else {
            0
        };
        multiline.caret_plan(
            tree.edit_state(id)?,
            motion,
            page_rows,
            &input.look,
            window.text_system(),
        )
    }

    /// Cmd+Backspace on focused multiline input `id` (`line_start_deletion`), after
    /// the same synchronisation as `caret_plan`.
    pub(crate) fn line_start_deletion(
        &mut self,
        tree: &mut Tree,
        id: NodeId,
        window: &Window,
    ) -> Option<EditCommand<'static>> {
        self.sync_input_ime(tree, id, window);
        let input = self.nodes.get_mut(self.nodes.slot(id)?).input_mut()?;
        let multiline = input.multiline.as_mut()?;
        multiline.line_start_deletion(tree.edit_state(id)?, &input.look, window.text_system())
    }

    /// Records the caret move core just applied for `plan` on input `id`: its goal x
    /// and affinity hold for the resulting revision, and a page move scrolls the input
    /// by the rows it moved, so the caret keeps its place in the viewport. Returns
    /// whether the offset moved.
    pub(crate) fn finish_caret_move(&mut self, tree: &Tree, id: NodeId, plan: &CaretPlan) -> bool {
        let (revision, input) = self.live_input(tree, id);
        input
            .multiline
            .as_mut()
            .unwrap_or_else(|| unreachable!("only a multiline input makes a caret plan"))
            .finish_move(plan, revision);
        if plan.scroll == 0.0 {
            return false;
        }
        let slot = self
            .nodes
            .slot(id)
            .unwrap_or_else(|| unreachable!("a live input has a slot"));
        let scroll = self.nodes.get_mut(slot).scroll.as_deref_mut();
        debug_assert!(scroll.is_some(), "a multiline input scrolls vertically");
        // A positive delta decreases the offset; the state clamps into its extent.
        let moved = scroll.is_some_and(|scroll| {
            scroll.consume_drawing(super::Axes {
                x: 0.0,
                y: -plan.scroll,
            })
        });
        self.a11y_dirty |= moved;
        if moved {
            self.animation.indicator_scrolled(id);
        }
        moved
    }

    /// A primary press at `position`, after focus moved: when it focused the input
    /// under it, places the caret at the closest grapheme boundary, or extends the
    /// selection there when `extend` (Shift) is held, and starts a drag. Returns
    /// whether the selection changed, in which case a snapshot was queued.
    pub(crate) fn press_input(
        &mut self,
        tree: &mut Tree,
        position: Point<Pixels>,
        extend: bool,
        text: &WindowTextSystem,
    ) -> bool {
        self.input_drag = None;
        let Some(id) = self
            .focus
            .target
            .filter(|&id| self.hits.hover_target(position) == Some(id))
        else {
            return false;
        };
        // A pointer caret command closes grouping even when it lands on the same caret.
        if tree.edit_state(id).is_some() {
            let _ = tree.edit_input(id, EditCommand::CloseHistory);
        }
        let Some((offset, row_end, current)) = self.input_offset(tree, id, position, text) else {
            return false;
        };
        self.input_drag = Some(id);
        let anchor = if extend {
            current.anchor
        } else {
            ByteOffset(offset)
        };
        let changed = select(tree, id, anchor, ByteOffset(offset));
        self.finish_pointer(tree, id, row_end);
        if changed {
            self.post_text_change(tree, id, false);
        }
        changed
    }

    /// A pointer move with the primary button held: a drag that began on the focused
    /// input moves the head to the closest boundary, keeping the anchor. Positions
    /// beyond either end clamp to it; a multiline drag above or below the viewport
    /// selects into the scrolled-away rows there, revealed on the next frame.
    /// Returns whether the selection changed, in which case a snapshot was queued.
    pub(crate) fn drag_input(
        &mut self,
        tree: &mut Tree,
        position: Point<Pixels>,
        text: &WindowTextSystem,
    ) -> bool {
        let Some(id) = self.input_drag else {
            return false;
        };
        if self.focus.target != Some(id) {
            self.input_drag = None;
            return false;
        }
        let Some((offset, row_end, current)) = self.input_offset(tree, id, position, text) else {
            return false;
        };
        let changed = select(tree, id, current.anchor, ByteOffset(offset));
        self.finish_pointer(tree, id, row_end);
        if changed {
            self.post_text_change(tree, id, false);
        }
        changed
    }

    /// Number of post-paint coordinate refreshes requested for this input.
    #[cfg(test)]
    pub(crate) fn input_coordinate_invalidations(&self, id: NodeId) -> Option<u64> {
        Some(
            self.nodes
                .get(self.nodes.slot(id)?)
                .input_ref()?
                .coordinate_invalidations,
        )
    }

    /// What input `id` drew in the latest frame it painted.
    #[cfg(test)]
    pub(crate) fn painted_input(&self, id: NodeId) -> Option<PaintedInput> {
        self.nodes
            .get(self.nodes.slot(id)?)
            .input_ref()?
            .painted
            .clone()
    }

    /// What multiline input `id` paints for its selection and caret, from its latest
    /// recording.
    #[cfg(test)]
    pub(crate) fn painted_multiline_selection(&self, id: NodeId) -> Option<PaintedMultiline> {
        self.nodes
            .get(self.nodes.slot(id)?)
            .input_ref()?
            .multiline
            .as_ref()?
            .painted_selection()
    }

    /// `InputState::x_for_utf16` against the latest frame.
    #[cfg(test)]
    pub(crate) fn input_x_for_utf16(
        &self,
        tree: &Tree,
        id: NodeId,
        offset: usize,
    ) -> Option<Pixels> {
        let state = self.nodes.get(self.nodes.slot(id)?).input_ref()?;
        state.x_for_utf16(tree.edit_state(id)?, self.frame, Utf16Offset(offset))
    }

    /// `InputState::utf16_for_x` against the latest frame.
    #[cfg(test)]
    pub(crate) fn input_utf16_for_x(&self, tree: &Tree, id: NodeId, x: Pixels) -> Option<usize> {
        let state = self.nodes.get(self.nodes.slot(id)?).input_ref()?;
        Some(state.utf16_for_x(tree.edit_state(id)?, self.frame, x)?.0)
    }

    /// `InputState::caret_bounds` against the latest frame.
    #[cfg(test)]
    pub(crate) fn input_caret_bounds(&self, tree: &Tree, id: NodeId) -> Option<Bounds<Pixels>> {
        let state = self.nodes.get(self.nodes.slot(id)?).input_ref()?;
        state.caret_bounds(tree.edit_state(id)?, self.frame)
    }
}

/// Applies a pointer selection. Endpoints come from grapheme snapping within the
/// current text, so only revision exhaustion can refuse it, and then the selection
/// stays as it was.
fn select(tree: &mut Tree, id: NodeId, anchor: ByteOffset, head: ByteOffset) -> bool {
    match tree.set_selection(id, Selection { anchor, head }) {
        Ok(effect) => effect != editing::EditEffect::Unchanged,
        Err(error) => {
            debug_assert_eq!(error, editing::SelectionError::RevisionExhausted);
            false
        }
    }
}

/// What a key-down does to a focused `TextInput` before any platform text input.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum KeyAction {
    /// A native editing command.
    Edit(EditCommand<'static>),
    /// Copy the nonempty selection, optionally deleting it through the edit path.
    Copy { cut: bool },
    /// Paste bounded plain text through the edit path.
    Paste,
    /// Enter: submit, never a newline.
    Submit,
    /// Tab: focus traversal already ran; the key must not reach text input as `\t`.
    Traverse,
    /// A multiline caret move whose target depends on the wrapped rows.
    Caret {
        motion: Motion,
        /// Keep the anchor (Shift).
        extend: bool,
    },
    /// Cmd+Backspace in a multiline input: delete the selection, else back to the
    /// head's visual line start.
    DeleteToLineStart,
}

/// The Edit menu's target, from [`Renderer::edit_availability`]. Each item is available
/// exactly when its accessor says so; availability only drives the native menu's
/// enabled look, because each item re-resolves its target when it runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum EditAvailability {
    /// Nothing the Edit menu can act on: every item is unavailable.
    None,
    /// The focused `TextInput`.
    Input {
        /// Its `editable` prop.
        editable: bool,
        /// Whether its selection is non-empty.
        selected: bool,
    },
    /// The window's selectable-Text selection, with no input focused. It is read-only:
    /// only Copy and Select All apply.
    TextSelection {
        /// Whether its range is not collapsed.
        selected: bool,
    },
}

impl EditAvailability {
    /// Undo applies to an editable input; an empty history is the key's no-op.
    pub(crate) fn undo(self) -> bool {
        matches!(self, Self::Input { editable: true, .. })
    }

    /// Redo applies to an editable input; an empty history is the key's no-op.
    pub(crate) fn redo(self) -> bool {
        self.undo()
    }

    /// Cut needs an editable input with a non-empty selection.
    pub(crate) fn cut(self) -> bool {
        matches!(
            self,
            Self::Input {
                editable: true,
                selected: true
            }
        )
    }

    /// Copy needs a non-empty selection, editable or not.
    pub(crate) fn copy(self) -> bool {
        matches!(
            self,
            Self::Input { selected: true, .. } | Self::TextSelection { selected: true }
        )
    }

    /// Paste applies to an editable input.
    pub(crate) fn paste(self) -> bool {
        matches!(self, Self::Input { editable: true, .. })
    }

    /// Select All applies to any focused input and to any text selection owner.
    pub(crate) fn select_all(self) -> bool {
        matches!(self, Self::Input { .. } | Self::TextSelection { .. })
    }
}

/// A multiline caret move resolved against the wrap index (`Renderer::caret_plan`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Motion {
    /// One visual row up, keeping the goal x; from the first row, to the text start.
    RowUp,
    /// One visual row down, keeping the goal x; from the last row, to the text end.
    RowDown,
    /// The viewport less one row up, keeping the goal x, scrolling as far.
    PageUp,
    /// The viewport less one row down, keeping the goal x, scrolling as far.
    PageDown,
    /// The head's visual row start.
    LineStart,
    /// The head's visual row end, drawn at the end of that row (upstream).
    LineEnd,
}

/// The input meaning of key `name` with `modifiers`, or `None` for keys that belong
/// to platform text input (printable keys, Space, dead keys and IME keys) or that this
/// stage does not handle. A handled key stops GPUI
/// propagation so the platform input context cannot apply it a second time.
pub(crate) fn key_action(name: &str, modifiers: gpui::Modifiers) -> Option<KeyAction> {
    let gpui::Modifiers {
        control,
        alt,
        shift: extend,
        platform,
        function,
    } = modifiers;
    if control || function {
        return None;
    }
    if alt {
        if platform {
            return None;
        }
        return Some(KeyAction::Edit(match name {
            "left" => EditCommand::MoveWordLeft { extend },
            "right" => EditCommand::MoveWordRight { extend },
            "backspace" if !extend => EditCommand::BackspaceWord,
            "delete" if !extend => EditCommand::DeleteWord,
            _ => return None,
        }));
    }
    let edit = match (name, platform) {
        ("tab", _) => return Some(KeyAction::Traverse),
        ("enter", false) => return Some(KeyAction::Submit),
        ("backspace", false) => EditCommand::Backspace,
        ("delete", false) => EditCommand::Delete,
        ("left", false) => EditCommand::MoveLeft { extend },
        ("right", false) => EditCommand::MoveRight { extend },
        ("home", false) | ("left", true) => EditCommand::Home { extend },
        ("end", false) | ("right", true) => EditCommand::End { extend },
        ("z", true) => {
            if extend {
                EditCommand::Redo
            } else {
                EditCommand::Undo
            }
        }
        ("a", true) if !extend => EditCommand::SelectAll,
        ("backspace", true) if !extend => EditCommand::BackspaceToStart,
        ("c", true) if !extend => return Some(KeyAction::Copy { cut: false }),
        ("x", true) if !extend => return Some(KeyAction::Copy { cut: true }),
        ("v", true) if !extend => return Some(KeyAction::Paste),
        _ => return None,
    };
    Some(KeyAction::Edit(edit))
}

/// `key_action` for a multiline input whose Enter key does `enter`. Enter inserts
/// LF or submits: Cmd+Enter always submits; in submit mode Shift+Enter and
/// Option+Enter insert LF. Up/Down, Page Up/Down, Home/End and Cmd+Left/Right move
/// by wrapped rows; Cmd+Up/Down go to the text ends and Option+Up/Down to paragraph
/// ends; Cmd+Backspace deletes to the visual line start. Every other key means what
/// it means on a single line.
pub(crate) fn multiline_key_action(
    name: &str,
    modifiers: gpui::Modifiers,
    enter: tansy_core::InputEnter,
) -> Option<KeyAction> {
    let gpui::Modifiers {
        control,
        alt,
        shift: extend,
        platform,
        function,
    } = modifiers;
    if control || function || (alt && platform) {
        return key_action(name, modifiers);
    }
    let caret = |motion| Some(KeyAction::Caret { motion, extend });
    match (name, alt, platform) {
        ("enter", _, true) => Some(KeyAction::Submit),
        ("enter", alt, false) => {
            if enter == tansy_core::InputEnter::Submit && !alt && !extend {
                Some(KeyAction::Submit)
            } else {
                Some(KeyAction::Edit(EditCommand::Replace {
                    range: None,
                    text: "\n",
                }))
            }
        }
        ("up", true, false) => Some(KeyAction::Edit(EditCommand::ParagraphStart { extend })),
        ("down", true, false) => Some(KeyAction::Edit(EditCommand::ParagraphEnd { extend })),
        ("up", false, true) => Some(KeyAction::Edit(EditCommand::Home { extend })),
        ("down", false, true) => Some(KeyAction::Edit(EditCommand::End { extend })),
        ("up", false, false) => caret(Motion::RowUp),
        ("down", false, false) => caret(Motion::RowDown),
        ("pageup", false, false) => caret(Motion::PageUp),
        ("pagedown", false, false) => caret(Motion::PageDown),
        ("home", false, false) | ("left", false, true) => caret(Motion::LineStart),
        ("end", false, false) | ("right", false, true) => caret(Motion::LineEnd),
        ("backspace", false, true) if !extend => Some(KeyAction::DeleteToLineStart),
        _ => key_action(name, modifiers),
    }
}

impl KeyAction {
    /// Concatenates only string entries after checking the complete raw byte budget.
    /// Platform acquisition precedes this; the bound covers subsequent Tansy copies.
    pub(crate) fn clipboard_text(item: &gpui::ClipboardItem) -> Option<String> {
        let mut length = 0_usize;
        for entry in &item.entries {
            if let gpui::ClipboardEntry::String(text) = entry {
                length = length.checked_add(text.text().len())?;
                if length > tansy_core::MAX_TEXT_BYTES {
                    return None;
                }
            }
        }
        if length == 0 {
            return None;
        }
        let mut result = String::with_capacity(length);
        for entry in &item.entries {
            if let gpui::ClipboardEntry::String(text) = entry {
                result.push_str(text.text());
            }
        }
        Some(result)
    }
}

/// A width-specific wrap index. Two entries absorb Taffy's alternating width probes.
struct WidthIndex {
    width: f32,
    lines: super::input_lines::InputLines,
}

struct InputRow {
    range: Range<usize>,
    origin: Point<Pixels>,
    line: ShapedLine,
    selection: Option<Bounds<Pixels>>,
    underline: Option<Bounds<Pixels>>,
}

impl InputRow {
    fn new(
        range: Range<usize>,
        origin: Point<Pixels>,
        line: ShapedLine,
        edit: &EditState,
        frame: &Frame,
        line_height: Pixels,
        source: &str,
    ) -> Self {
        let selection = edit.selection();
        let selected =
            selection.anchor.0.min(selection.head.0)..selection.anchor.0.max(selection.head.0);
        // Drawn focused or not, in the colour `frame.selection` picks.
        let selection = fragment(
            &selected,
            &range,
            &line,
            origin,
            frame.content,
            line_height,
            source,
        );
        let underline = edit
            .marked_range()
            .and_then(|mark| {
                fragment(
                    &(mark.start.0..mark.end.0),
                    &range,
                    &line,
                    origin,
                    frame.content,
                    line_height,
                    source,
                )
            })
            .map(|mut bounds| {
                bounds.size.width = bounds
                    .size
                    .width
                    .min((origin.x + line.width() - bounds.origin.x).max(px(CARET_WIDTH)));
                bounds.origin.y += line_height - px(MARK_UNDERLINE);
                bounds.size.height = px(MARK_UNDERLINE);
                bounds
            });
        Self {
            range,
            origin,
            line,
            selection,
            underline,
        }
    }
}

/// One on-demand row, keyed by edit revision and style as well as its byte range.
struct ImeShape {
    revision: u64,
    range: Range<usize>,
    look: Look,
    line: ShapedLine,
}

/// The content box a multiline caret reveal fits the caret row into.
#[derive(Clone, Copy)]
struct RevealViewport {
    /// Content box height in logical points.
    height: f32,
    scale: f32,
    /// Whether an IME query asks. Its reveal is provisional, because the query sees
    /// the last layout's viewport (or the content height it predicts) and the next
    /// layout may produce another.
    query: bool,
}

/// Where the caret row is and what one `reveal_caret` call did.
struct CaretReveal {
    /// The caret row's unscrolled top in content points.
    top: f32,
    line_height: f32,
    /// Whether the reveal ran (the caret row was recomputed, or layout corrected a
    /// query's provisional reveal), whether or not the offset then moved.
    revealed: bool,
    moved: bool,
}

/// The content x that Up, Down and Page moves keep. It holds only while the edit
/// revision is the one the last vertical move produced, so typing, a click, an undo or
/// a JS acknowledgement (each a new revision) drops it without any reset hook.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Goal {
    x: Pixels,
    revision: u64,
}

/// Where a multiline caret move goes, before core applies it as `MoveTo`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct CaretPlan {
    /// Target caret in bytes of the current text.
    pub(crate) offset: usize,
    /// The x a vertical move keeps for the next one; `None` for line-edge moves.
    goal: Option<Pixels>,
    /// Whether the caret sits at the end of its row rather than the start of the next,
    /// which differs only at a soft wrap.
    upstream: bool,
    /// Points a page move scrolls the input by, positive downward.
    scroll: f32,
}

/// A pointer or point query resolved to the text.
struct Hit {
    byte: usize,
    /// The hit is at its row's end: past the end of the row's text.
    row_end: bool,
}

/// The placeholder's wrap at one content width, kept until the look, scale or width
/// changes so an idle empty field wraps nothing per frame.
struct PlaceholderLines {
    width: u32,
    lines: super::input_lines::InputLines,
}

/// Multiline measurement and visible-row shaping; platform geometry remains separate.
struct MultilineState {
    config: tansy_core::Multiline,
    fixed: bool,
    seed: Option<String>,
    paragraphs: usize,
    revision: Option<u64>,
    indices: Vec<WidthIndex>,
    last_width: Option<f32>,
    measured_height: Option<f32>,
    rows: Vec<InputRow>,
    placeholder_rows: Vec<InputRow>,
    frame: Option<Frame>,
    caret: Option<Bounds<Pixels>>,
    opacity: f32,
    line_height: Pixels,
    color: Hsla,
    affinity: super::input_lines::Affinity,
    affinity_revision: Option<u64>,
    /// The x vertical moves aim for; see `Goal`.
    goal: Option<Goal>,
    /// Bumped whenever the wrap indices are rebuilt, so caret reveal recomputes.
    generation: u64,
    /// What the caret row was last computed from, and its unscrolled top in points.
    reveal: Option<(ScrollKey, f32)>,
    /// The viewport height (`f32` bits) an IME query revealed the caret row in since
    /// the last layout. Layout reveals again only if it laid out a different height.
    provisional: Option<u32>,
    placeholder: Option<PlaceholderLines>,
    /// Placeholder wraps built, for the idle-frame budget test.
    #[cfg(test)]
    placeholder_builds: u64,
    ime_shape: Option<ImeShape>,
    #[cfg(test)]
    ime_shapes: usize,
}

impl MultilineState {
    fn new(config: tansy_core::Multiline) -> Self {
        Self {
            config,
            fixed: false,
            seed: Some(String::new()),
            paragraphs: 1,
            revision: None,
            indices: Vec::new(),
            last_width: None,
            measured_height: None,
            rows: Vec::new(),
            placeholder_rows: Vec::new(),
            frame: None,
            caret: None,
            opacity: 1.0,
            line_height: Pixels::ZERO,
            color: gpui::black(),
            affinity: super::input_lines::Affinity::Downstream,
            affinity_revision: None,
            goal: None,
            generation: 0,
            reveal: None,
            provisional: None,
            placeholder: None,
            #[cfg(test)]
            placeholder_builds: 0,
            ime_shape: None,
            #[cfg(test)]
            ime_shapes: 0,
        }
    }

    fn invalidate(&mut self) {
        if let Some(index) = self.indices.first() {
            self.seed = Some(index.lines.text());
        }
        self.indices.clear();
        self.rows.clear();
        self.placeholder_rows.clear();
        self.placeholder = None;
        self.generation += 1;
    }

    /// Wrap affinity for `revision`: a newer revision starts again at Downstream.
    fn affinity_for(&mut self, revision: u64) -> super::input_lines::Affinity {
        if self.affinity_revision != Some(revision) {
            self.affinity = super::input_lines::Affinity::Downstream;
            self.affinity_revision = Some(revision);
        }
        self.affinity
    }

    /// Rows at the measured width (unwrapped paragraphs before any width is known)
    /// times the line height, less a `viewport` points tall: the scrollable extent.
    fn scroll_extent(
        &mut self,
        viewport: f32,
        look: &Look,
        text: &WindowTextSystem,
        scale: f32,
    ) -> f32 {
        let rows = match self.last_width {
            Some(width) => self.index(width, look, text).lines.rows(),
            None => self.paragraphs,
        };
        // The input byte limit bounds rows to 1,048,577, exactly representable in f32.
        #[allow(clippy::cast_precision_loss)]
        let content = rows as f32 * f32::from(look.metrics.snapped_line_height(scale));
        (content - viewport).max(0.0)
    }

    /// The caret row's unscrolled top in content points at the measured width, and
    /// whether it was recomputed: only a new revision, measured width or wrap
    /// generation recomputes it, so a wheel position survives unchanged frames. `None`
    /// before any width is known.
    fn caret_row(
        &mut self,
        edit: &EditState,
        look: &Look,
        text: &WindowTextSystem,
        scale: f32,
    ) -> Option<(f32, bool)> {
        let width = self.last_width?;
        let key = ScrollKey {
            revision: edit.revision(),
            width: width.to_bits(),
            generation: self.generation,
        };
        if let Some((cached, top)) = self.reveal
            && cached == key
        {
            return Some((top, false));
        }
        let affinity = self.affinity_for(edit.revision());
        let mut wrapper = text.line_wrapper(Self::font(look), look.metrics.font_size);
        let row = self
            .index(width, look, text)
            .lines
            .row_for_byte(
                super::input_lines::ByteOffset(edit.selection().head.0),
                affinity,
                &mut wrapper,
            )
            .unwrap_or_else(|error| unreachable!("core selection is scalar-aligned: {error}"));
        // Row numbers are bounded by the core byte limit, exact in f32.
        #[allow(clippy::cast_precision_loss)]
        let top = row.0 as f32 * f32::from(look.metrics.snapped_line_height(scale));
        self.reveal = Some((key, top));
        Some((top, true))
    }

    /// The content box height, in logical points, that an IME query expects the next
    /// layout to give this input, without laying out. A field whose last content box
    /// was exactly its measured content height follows its current rows; a fixed
    /// height, or one Taffy constrained, keeps `laid_out`.
    fn predicted_viewport(
        &mut self,
        laid_out: f64,
        look: &Look,
        text: &WindowTextSystem,
        scale: f32,
    ) -> f32 {
        let kept = style::number(laid_out);
        let Some(measured) = self.measured_height.filter(|_| !self.fixed) else {
            return kept;
        };
        // Device pixels. Taffy rounding is off, so only float error from subtracting
        // border and padding separates a content-sized box from its measured height.
        if (f64::from(measured) - laid_out * f64::from(scale)).abs() > 0.5 {
            return kept;
        }
        self.height(self.last_width, look, text, scale) / scale
    }

    /// Moves `scroll` by the least amount that shows the caret row in `viewport`.
    /// Layout and IME queries both call this, so a query right after a native edit
    /// answers with the offset the next paint draws. It moves nothing unless the caret
    /// row was recomputed (see `caret_row`), which keeps a wheel position across
    /// unchanged frames and repeated queries. The one exception is layout after a
    /// query revealed against a viewport height that layout then did not produce:
    /// layout reveals again against its own. `None` before any width is known.
    fn reveal_caret(
        &mut self,
        edit: &EditState,
        look: &Look,
        text: &WindowTextSystem,
        scroll: &mut super::scroll::ScrollState,
        viewport: RevealViewport,
    ) -> Option<CaretReveal> {
        let (top, recomputed) = self.caret_row(edit, look, text, viewport.scale)?;
        let height = viewport.height;
        let stale = !viewport.query
            && self
                .provisional
                .take()
                .is_some_and(|used| used != height.to_bits());
        let line_height = f32::from(look.metrics.snapped_line_height(viewport.scale));
        if !recomputed && !stale {
            return Some(CaretReveal {
                top,
                line_height,
                revealed: false,
                moved: false,
            });
        }
        if viewport.query {
            self.provisional = Some(height.to_bits());
        }
        let offset = scroll.drawing_offset().y;
        let target = if top < offset {
            top
        } else if top + line_height > offset + height {
            top + line_height - height
        } else {
            offset
        };
        // A positive delta decreases the offset; the state clamps into its extent.
        let moved = scroll.consume_drawing(super::Axes {
            x: 0.0,
            y: offset - target,
        });
        Some(CaretReveal {
            top,
            line_height,
            revealed: true,
            moved,
        })
    }

    /// The shaping of model row `range`: the painted row while it still shows the
    /// live text, else one on-demand shaping (`ime_line`).
    fn row_line(
        &mut self,
        edit: &EditState,
        range: Range<usize>,
        look: &Look,
        text: &WindowTextSystem,
    ) -> ShapedLine {
        let painted = self.rows.iter().find(|row| {
            row.range == range && edit.text().get(range.clone()) == Some(row.line.text.as_ref())
        });
        if let Some(row) = painted {
            return row.line.clone();
        }
        self.ime_line(edit, range, look, text)
    }

    /// Where `motion` takes the head, from the rows at the last painted width (the
    /// rows the user sees). `page_rows` is how many rows a page move travels. A row
    /// move shapes at most the head's row (only when no goal is held) and the target
    /// row; lookups are binary searches. `None` before the first paint.
    fn caret_plan(
        &mut self,
        edit: &EditState,
        motion: Motion,
        page_rows: usize,
        look: &Look,
        text: &WindowTextSystem,
    ) -> Option<CaretPlan> {
        use super::input_lines::{ByteOffset as LineByte, RowIndex};
        let frame = self.frame.as_ref()?;
        let width = f32::from(frame.content.size.width);
        let line_height = f32::from(look.metrics.snapped_line_height(frame.scale));
        let affinity = self.affinity_for(edit.revision());
        let goal = self
            .goal
            .filter(|goal| goal.revision == edit.revision())
            .map(|goal| goal.x);
        let head = edit.selection().head.0;
        let mut wrapper = text.line_wrapper(Self::font(look), look.metrics.font_size);
        let lines = &mut self.index(width, look, text).lines;
        let rows = lines.rows();
        let head_row = lines
            .row_for_byte(LineByte(head), affinity, &mut wrapper)
            .unwrap_or_else(|error| unreachable!("core selection is scalar-aligned: {error}"))
            .0;
        let row_range = |lines: &mut super::input_lines::InputLines,
                         row: usize,
                         wrapper: &mut gpui::LineWrapper| {
            let range = lines
                .row(RowIndex(row), wrapper)
                .unwrap_or_else(|error| unreachable!("row within the index: {error}"));
            range.start.0..range.end.0
        };
        let head_range = row_range(lines, head_row, &mut wrapper);
        let (step, down) = match motion {
            Motion::LineStart => {
                return Some(CaretPlan {
                    offset: head_range.start,
                    goal: None,
                    upstream: false,
                    scroll: 0.0,
                });
            }
            Motion::LineEnd => {
                return Some(CaretPlan {
                    offset: head_range.end,
                    goal: None,
                    upstream: true,
                    scroll: 0.0,
                });
            }
            Motion::RowUp => (1, false),
            Motion::RowDown => (1, true),
            Motion::PageUp => (page_rows.max(1), false),
            Motion::PageDown => (page_rows.max(1), true),
        };
        let target = if down {
            head_row.checked_add(step).filter(|row| *row < rows)
        } else {
            head_row.checked_sub(step)
        };
        let target = target.map(|row| row_range(lines, row, &mut wrapper));
        let x = goal.unwrap_or_else(|| {
            let line = self.row_line(edit, head_range.clone(), look, text);
            line.x_for_index(head - head_range.start)
        });
        // Row counts are bounded by the core byte limit, exact in f32.
        #[allow(clippy::cast_precision_loss)]
        let travel = if matches!(motion, Motion::PageUp | Motion::PageDown) {
            step as f32 * line_height
        } else {
            0.0
        };
        let scroll = if down { travel } else { -travel };
        let Some(range) = target else {
            // Past the first or last row: the text start or end, as AppKit does.
            return Some(CaretPlan {
                offset: if down { edit.text().len() } else { 0 },
                goal: Some(x),
                upstream: false,
                scroll,
            });
        };
        let line = self.row_line(edit, range.clone(), look, text);
        let source = edit
            .text()
            .get(range.clone())
            .unwrap_or_else(|| unreachable!("model rows are scalar-aligned"));
        let offset = range.start + nearest_grapheme(&line, source, x);
        Some(CaretPlan {
            offset,
            goal: Some(x),
            upstream: offset == range.end,
            scroll,
        })
    }

    /// The edit Cmd+Backspace makes: the selection when there is one, else the text
    /// from the head's visual row start to the head. At any row start it does
    /// nothing, matching native editing without joining paragraphs. `None` also
    /// before the first paint.
    fn line_start_deletion(
        &mut self,
        edit: &EditState,
        look: &Look,
        text: &WindowTextSystem,
    ) -> Option<EditCommand<'static>> {
        use super::input_lines::ByteOffset as LineByte;
        let selection = edit.selection();
        if selection.anchor != selection.head {
            // Core deletes a nonempty selection and nothing else for this command.
            return Some(EditCommand::BackspaceToStart);
        }
        let start = self
            .caret_plan(edit, Motion::LineStart, 0, look, text)?
            .offset;
        let head = selection.head.0;
        if start == head {
            return None;
        }
        let width = f32::from(self.frame.as_ref()?.content.size.width);
        let lines = &self.index(width, look, text).lines;
        let utf16 = |byte| {
            let offset = lines
                .utf16_for_byte(LineByte(byte))
                .unwrap_or_else(|error| unreachable!("row starts are scalar-aligned: {error}"));
            Utf16Offset(offset.0)
        };
        Some(EditCommand::Replace {
            range: Some(utf16(start)..utf16(head)),
            text: "",
        })
    }

    /// Records a caret move core applied at `revision`: the goal x it keeps and the
    /// wrap affinity it draws with until the next revision.
    fn finish_move(&mut self, plan: &CaretPlan, revision: u64) {
        self.goal = plan.goal.map(|x| Goal { x, revision });
        self.set_affinity(plan.upstream, revision);
    }

    /// Sets the wrap affinity for `revision`; `affinity_for` resets it on the next.
    fn set_affinity(&mut self, upstream: bool, revision: u64) {
        self.affinity = if upstream {
            super::input_lines::Affinity::Upstream
        } else {
            super::input_lines::Affinity::Downstream
        };
        self.affinity_revision = Some(revision);
    }

    fn font(look: &Look) -> Font {
        Font {
            weight: look.weight,
            ..Font::default()
        }
    }

    /// A cold realization reads live core text before its first measurement.
    fn seed(&mut self, edit: &EditState) {
        if self.revision.is_none() {
            self.seed = Some(edit.text().to_owned());
            self.paragraphs = edit.text().bytes().filter(|byte| *byte == b'\n').count() + 1;
            self.revision = Some(edit.revision());
        }
    }

    /// Core damage is in new coordinates; its unchanged suffix locates the old end.
    fn sync(
        &mut self,
        edit: &EditState,
        damage: Option<Range<usize>>,
        look: &Look,
        text: &WindowTextSystem,
    ) {
        if self.revision.is_none() {
            self.seed(edit);
            return;
        }
        self.revision = Some(edit.revision());
        let Some(damage) = damage else {
            return;
        };
        let Some(first) = self.indices.first() else {
            self.seed = Some(edit.text().to_owned());
            self.paragraphs = edit.text().bytes().filter(|byte| *byte == b'\n').count() + 1;
            return;
        };
        let old = damage.start..first.lines.bytes() - (edit.text().len() - damage.end);
        let inserted = damage.len();
        let shift = |offset: usize| offset - old.end + damage.end;
        self.rows.retain_mut(|row| {
            if row.range.end <= old.start {
                true
            } else if row.range.start >= old.end {
                row.range = shift(row.range.start)..shift(row.range.end);
                true
            } else {
                false
            }
        });
        let mut wrapper = text.line_wrapper(Self::font(look), look.metrics.font_size);
        for index in &mut self.indices {
            index
                .lines
                .edit(
                    edit.text(),
                    super::input_lines::ByteOffset(old.start)
                        ..super::input_lines::ByteOffset(old.end),
                    inserted,
                    &mut wrapper,
                )
                .unwrap_or_else(|error| unreachable!("validated core damage: {error}"));
        }
        self.paragraphs = self
            .indices
            .first()
            .unwrap_or_else(|| unreachable!("index retained"))
            .lines
            .paragraphs();
    }

    fn index(&mut self, width: f32, look: &Look, text: &WindowTextSystem) -> &mut WidthIndex {
        // Zero-width leaves still need a valid wrapping policy; their paint is clipped.
        let width = multiline_content_width(width, 1.);
        let position = self
            .indices
            .iter()
            .position(|index| index.width.to_bits() == width.to_bits());
        if let Some(position) = position {
            let index = self.indices.remove(position);
            self.indices.push(index);
        } else {
            let mut wrapper = text.line_wrapper(Self::font(look), look.metrics.font_size);
            let source = self.seed.take().unwrap_or_else(|| {
                self.indices
                    .first()
                    .unwrap_or_else(|| unreachable!("seed or retained index"))
                    .lines
                    .text()
            });
            let lines = super::input_lines::InputLines::new(&source, px(width), &mut wrapper)
                .unwrap_or_else(|error| {
                    unreachable!("bounded core text and finite layout width: {error}")
                });
            if self.indices.len() == 2 {
                self.indices.remove(0);
            }
            self.indices.push(WidthIndex { width, lines });
        }
        self.indices
            .last_mut()
            .unwrap_or_else(|| unreachable!("index inserted above"))
    }

    fn height(
        &mut self,
        width: Option<f32>,
        look: &Look,
        text: &WindowTextSystem,
        scale: f32,
    ) -> f32 {
        let rows = if let Some(width) = width {
            self.index(width, look, text).lines.rows()
        } else {
            self.paragraphs
        };
        let rows = rows
            .max(usize::from(self.config.min_lines()))
            .min(self.config.max_lines().map_or(usize::MAX, usize::from));
        let rows = u32::try_from(rows).unwrap_or(u32::MAX);
        // The input byte limit bounds rows to 1,048,577, exactly representable in f32.
        #[allow(clippy::cast_precision_loss)]
        let height = rows as f32 * f32::from(look.metrics.snapped_line_height(scale)) * scale;
        height
    }

    fn record(
        &mut self,
        edit: &EditState,
        frame: &Frame,
        look: &Look,
        text: &WindowTextSystem,
        counters: &mut Counters,
    ) {
        use super::input_lines::ByteOffset as LineByte;
        self.seed(edit);
        let affinity = self.affinity_for(edit.revision());
        let width = f32::from(frame.content.size.width);
        // Measurement owns height comparisons; recording must not replace its width
        // with a fallback before the next layout measurement.
        self.last_width.get_or_insert(width);
        let line_height = look.metrics.snapped_line_height(frame.scale);
        let visible = visible_rows(frame, line_height);
        let mut wrapper = text.line_wrapper(Self::font(look), look.metrics.font_size);
        let index = self.index(width, look, text);
        let head_row = index
            .lines
            .row_for_byte(LineByte(edit.selection().head.0), affinity, &mut wrapper)
            .unwrap_or_else(|error| unreachable!("core selection is scalar-aligned: {error}"));
        let row_count = index.lines.rows();
        let ranges: Vec<_> = visible
            .take_while(|row| *row < row_count)
            .map(|row| {
                let range = index
                    .lines
                    .row(super::input_lines::RowIndex(row), &mut wrapper)
                    .unwrap_or_else(|error| unreachable!("bounded visual row: {error}"));
                (row, range.start.0..range.end.0)
            })
            .collect();
        let old_rows = std::mem::take(&mut self.rows);
        let mut shapes: std::collections::HashMap<_, _> = old_rows
            .into_iter()
            .map(|row| (row.range, row.line))
            .collect();
        self.caret = None;
        for (row, range) in ranges {
            let origin = row_origin(frame, line_height, row);
            let line = if self.opacity.to_bits() == frame.opacity.to_bits() {
                shapes.remove(&range)
            } else {
                None
            }
            .unwrap_or_else(|| {
                counters.shapes += 1;
                shape_row(edit.text(), range.clone(), look, frame.opacity, text)
            });
            if frame.focused && row == head_row.0 {
                let x = origin.x
                    + line.x_for_index(edit.selection().head.0.saturating_sub(range.start));
                self.caret = Some(Bounds {
                    origin: gpui::point(
                        px(layout::device(f32::from(x), frame.scale) / frame.scale),
                        origin.y,
                    ),
                    size: gpui::size(px(CARET_WIDTH), line_height),
                });
            }
            self.rows.push(InputRow::new(
                range,
                origin,
                line,
                edit,
                frame,
                line_height,
                edit.text(),
            ));
        }
        self.record_placeholder(edit.text().is_empty(), frame, look, text, counters);
        self.opacity = frame.opacity;
        self.line_height = line_height;
        self.color = look.color;
        self.frame = Some(Frame {
            number: frame.number,
            content: frame.content,
            clip: frame.clip,
            opacity: frame.opacity,
            focused: frame.focused,
            focus_target: frame.focus_target,
            selection: frame.selection,
            scale: frame.scale,
            scroll: frame.scroll,
        });
    }

    /// Wraps the placeholder once per width and shapes only its rows inside the
    /// scrolled viewport, reusing last frame's shapes while the opacity is unchanged.
    fn record_placeholder(
        &mut self,
        empty: bool,
        frame: &Frame,
        look: &Look,
        text: &WindowTextSystem,
        counters: &mut Counters,
    ) {
        let old_rows = std::mem::take(&mut self.placeholder_rows);
        if !empty || look.placeholder.is_empty() {
            return;
        }
        let width = multiline_content_width(f32::from(frame.content.size.width), 1.);
        let line_height = look.metrics.snapped_line_height(frame.scale);
        let mut wrapper = text.line_wrapper(Self::font(look), look.metrics.font_size);
        let wrap_current = self
            .placeholder
            .as_ref()
            .is_some_and(|placeholder| placeholder.width == width.to_bits());
        let mut shapes: std::collections::HashMap<_, _> =
            if wrap_current && self.opacity.to_bits() == frame.opacity.to_bits() {
                old_rows
                    .into_iter()
                    .map(|row| (row.range, row.line))
                    .collect()
            } else {
                std::collections::HashMap::new()
            };
        if !wrap_current {
            #[cfg(test)]
            {
                self.placeholder_builds += 1;
            }
            self.placeholder = Some(PlaceholderLines {
                width: width.to_bits(),
                lines: super::input_lines::InputLines::new(
                    &look.placeholder,
                    px(width),
                    &mut wrapper,
                )
                .unwrap_or_else(|error| unreachable!("validated placeholder: {error}")),
            });
        }
        let Some(placeholder) = &mut self.placeholder else {
            unreachable!("placeholder wrap stored above");
        };
        let mut placeholder_look = look.clone();
        placeholder_look.color = look.placeholder_color;
        let rows = placeholder.lines.rows();
        for row in visible_rows(frame, line_height).take_while(|row| *row < rows) {
            let range = placeholder
                .lines
                .row(super::input_lines::RowIndex(row), &mut wrapper)
                .unwrap_or_else(|error| unreachable!("bounded placeholder row: {error}"));
            let range = range.start.0..range.end.0;
            let line = shapes.remove(&range).unwrap_or_else(|| {
                counters.shapes += 1;
                shape_row(
                    &look.placeholder,
                    range.clone(),
                    &placeholder_look,
                    frame.opacity,
                    text,
                )
            });
            self.placeholder_rows.push(InputRow {
                line,
                range,
                origin: row_origin(frame, line_height, row),
                selection: None,
                underline: None,
            });
        }
    }

    fn paint(
        &self,
        caret: Option<super::input_caret::CaretInk>,
        window: &mut Window,
        cx: &mut App,
    ) {
        let Some(frame) = &self.frame else {
            unreachable!("record before paint")
        };
        let selection = Self::selection_fill(frame);
        window.with_content_mask(Some(ContentMask { bounds: frame.clip }), |window| {
            for row in self.rows.iter().chain(&self.placeholder_rows) {
                if let Some(bounds) = row.selection {
                    window.paint_quad(fill(bounds, selection));
                }
                let _ = row.line.paint(
                    row.origin,
                    self.line_height,
                    TextAlign::Left,
                    None,
                    window,
                    cx,
                );
                if let Some(bounds) = row.underline {
                    window.paint_quad(fill(bounds, self.color.opacity(frame.opacity)));
                }
            }
            // A hidden blink phase skips the quad only; `self.caret` keeps the geometry.
            if let Some(bounds) = self.caret
                && caret.is_none_or(|caret| caret.shown)
            {
                let color = caret.map_or(self.color, |caret| caret.color);
                window.paint_quad(fill(bounds, color.opacity(frame.opacity)));
            }
        });
    }
}

impl MultilineState {
    /// The selection fill: the frame's palette colour, alpha times ancestor opacity.
    fn selection_fill(frame: &Frame) -> Hsla {
        let mut color = frame.selection;
        color.a *= frame.opacity;
        color
    }

    /// What the latest recording paints for the selection and caret.
    #[cfg(test)]
    fn painted_selection(&self) -> Option<PaintedMultiline> {
        let frame = self.frame.as_ref()?;
        Some(PaintedMultiline {
            selection: self.rows.iter().filter_map(|row| row.selection).collect(),
            fill: Self::selection_fill(frame),
            caret: self.caret,
        })
    }

    /// All IME rectangles pass through this content-to-window mapping, which applies the
    /// input's own scroll offset exactly as `row_origin` does for paint; `ime_index`
    /// derives its inverse from it. `frame` carries the live offset (`at_offset`).
    fn ime_to_window(frame: &Frame, mut bounds: Bounds<Pixels>) -> Bounds<Pixels> {
        bounds.origin += frame.content.origin;
        bounds.origin.y -= frame.scroll;
        let snap = |value: Pixels| px(layout::device(f32::from(value), frame.scale) / frame.scale);
        bounds.origin = gpui::point(snap(bounds.origin.x), snap(bounds.origin.y));
        bounds
    }

    fn ime_line(
        &mut self,
        edit: &EditState,
        range: Range<usize>,
        look: &Look,
        text: &WindowTextSystem,
    ) -> ShapedLine {
        if let Some(cached) = &self.ime_shape
            && cached.revision == edit.revision()
            && cached.range == range
            && cached.look == *look
        {
            return cached.line.clone();
        }
        #[cfg(test)]
        {
            self.ime_shapes += 1;
        }
        let line = shape_row(edit.text(), range.clone(), look, 1., text);
        self.ime_shape = Some(ImeShape {
            revision: edit.revision(),
            range,
            look: look.clone(),
            line: line.clone(),
        });
        line
    }

    /// First-rect queries never enumerate the rest of the selected rows. `scroll` is
    /// the node's live offset (`live_offset`).
    fn ime_bounds(
        &mut self,
        edit: &EditState,
        range: Range<Utf16Offset>,
        look: &Look,
        text: &WindowTextSystem,
        selection: bool,
        scroll: Pixels,
    ) -> Vec<Bounds<Pixels>> {
        use super::input_lines::{Affinity, RowIndex, Utf16Offset as LineUtf16};
        let Some(frame) = self.frame.as_ref().map(|frame| frame.at_offset(scroll)) else {
            return Vec::new();
        };
        let height = look.metrics.snapped_line_height(frame.scale);
        let mut wrapper = text.line_wrapper(Self::font(look), look.metrics.font_size);
        let index = self.index(f32::from(frame.content.size.width), look, text);
        let Ok(start) = index.lines.byte_for_utf16(LineUtf16(range.start.0)) else {
            return Vec::new();
        };
        let Ok(end) = index.lines.byte_for_utf16(LineUtf16(range.end.0)) else {
            return Vec::new();
        };
        if start.0 > end.0 || (selection && start == end) {
            return Vec::new();
        }
        let Ok(first) = index
            .lines
            .row_for_byte(start, Affinity::Downstream, &mut wrapper)
        else {
            return Vec::new();
        };
        let Ok(last) = index
            .lines
            .row_for_byte(end, Affinity::Upstream, &mut wrapper)
        else {
            return Vec::new();
        };
        let last = if selection {
            last.0.max(first.0)
        } else {
            first.0
        };
        let mut fragments = Vec::new();
        for row in first.0..=last {
            let range = self
                .index(f32::from(frame.content.size.width), look, text)
                .lines
                .row(RowIndex(row), &mut wrapper)
                .unwrap_or_else(|error| unreachable!("validated row: {error}"));
            let range = range.start.0..range.end.0;
            if selection && range.start >= end.0 {
                continue;
            }
            let line = self.ime_line(edit, range.clone(), look, text);
            let left = line.x_for_index(start.0.saturating_sub(range.start).min(range.len()));
            let right = line.x_for_index(end.0.saturating_sub(range.start).min(range.len()));
            // Core's byte limit bounds row counts to exactly representable f32 values.
            #[allow(clippy::cast_precision_loss)]
            let top = height * row as f32;
            fragments.push(Self::ime_to_window(
                &frame,
                Bounds {
                    origin: gpui::point(left, top),
                    size: gpui::size((right - left).max(px(CARET_WIDTH)), height),
                },
            ));
        }
        fragments
    }

    /// The UTF-16 offset nearest window point `point`; `scroll` is the node's live
    /// offset (`live_offset`).
    fn ime_index(
        &mut self,
        edit: &EditState,
        point: Point<Pixels>,
        look: &Look,
        text: &WindowTextSystem,
        scroll: Pixels,
    ) -> Option<Utf16Offset> {
        let hit = self.hit(edit, point, look, text, scroll)?;
        let width = f32::from(self.frame.as_ref()?.content.size.width);
        self.index(width, look, text)
            .lines
            .utf16_for_byte(super::input_lines::ByteOffset(hit.byte))
            .ok()
            .map(|offset| Utf16Offset(offset.0))
    }

    /// The grapheme boundary nearest window point `point` on whichever row lies under
    /// it at live offset `scroll`, painted or not: row tops are `row × line height −
    /// offset` from the content top, so a point above or below the viewport (a drag
    /// past its edge) lands on the scrolled-away row there, clamped to the first and
    /// last rows. Shapes at most that one row. `None` before the first paint or for a
    /// non-finite point.
    fn hit(
        &mut self,
        edit: &EditState,
        point: Point<Pixels>,
        look: &Look,
        text: &WindowTextSystem,
        scroll: Pixels,
    ) -> Option<Hit> {
        use super::input_lines::RowIndex;
        if !f32::from(point.x).is_finite() || !f32::from(point.y).is_finite() {
            return None;
        }
        let frame = self.frame.as_ref()?.at_offset(scroll);
        let height = look.metrics.snapped_line_height(frame.scale);
        let origin = Self::ime_to_window(
            &frame,
            Bounds {
                origin: gpui::point(Pixels::ZERO, Pixels::ZERO),
                size: gpui::size(Pixels::ZERO, Pixels::ZERO),
            },
        )
        .origin;
        let width = f32::from(frame.content.size.width);
        let mut wrapper = text.line_wrapper(Self::font(look), look.metrics.font_size);
        let index = self.index(width, look, text);
        // Binary search the implicit, uniformly spaced row tops, clamping both ends.
        let mut low = 0;
        let mut high = index.lines.rows();
        while low < high {
            let middle = low + (high - low) / 2;
            // The core byte limit bounds every row index.
            #[allow(clippy::cast_precision_loss)]
            let top = origin.y + height * middle as f32;
            if top <= point.y {
                low = middle + 1;
            } else {
                high = middle;
            }
        }
        let range = index
            .lines
            .row(RowIndex(low.saturating_sub(1)), &mut wrapper)
            .ok()?;
        let range = range.start.0..range.end.0;
        let line = self.row_line(edit, range.clone(), look, text);
        let source = edit.text().get(range.clone())?;
        let byte = nearest_grapheme(&line, source, point.x - origin.x) + range.start;
        Some(Hit {
            byte,
            row_end: byte == range.end,
        })
    }
}

fn shape_row(
    source: &str,
    range: Range<usize>,
    look: &Look,
    opacity: f32,
    text: &WindowTextSystem,
) -> ShapedLine {
    let content: SharedString = source
        .get(range)
        .unwrap_or_else(|| unreachable!("model row is scalar-aligned"))
        .to_owned()
        .into();
    let run = TextRun {
        len: content.len(),
        font: MultilineState::font(look),
        color: look.color.opacity(opacity),
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    text.shape_line(content, look.metrics.font_size, &[run], None)
}

fn visible_rows(frame: &Frame, height: Pixels) -> Range<usize> {
    if height <= Pixels::ZERO {
        return 0..0;
    }
    // Row 0's top after the scroll offset; the clip lies within the content box.
    let top = frame.content.origin.y - frame.scroll;
    // Layout coordinates and the clamped offset are finite and non-negative here;
    // `as` saturates anything larger than the row count, which callers bound.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let start = (f32::from((frame.clip.origin.y - top).max(Pixels::ZERO)) / f32::from(height))
        .floor() as usize;
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let end = (f32::from((frame.clip.bottom() - top).max(Pixels::ZERO)) / f32::from(height)).ceil()
        as usize;
    start..end
}

fn row_origin(frame: &Frame, height: Pixels, row: usize) -> Point<Pixels> {
    // The model bounds row numbers by the core byte limit.
    #[allow(clippy::cast_precision_loss)]
    let top = frame.content.origin.y - frame.scroll + height * row as f32;
    let snap = |value: Pixels| px(layout::device(f32::from(value), frame.scale) / frame.scale);
    gpui::point(snap(frame.content.origin.x), snap(top))
}

fn fragment(
    selected: &Range<usize>,
    range: &Range<usize>,
    line: &ShapedLine,
    origin: Point<Pixels>,
    content: Bounds<Pixels>,
    height: Pixels,
    source: &str,
) -> Option<Bounds<Pixels>> {
    if selected.is_empty()
        || selected.end <= range.start
        || selected.start > range.end
        || (selected.start == range.end
            && !range.is_empty()
            && source.as_bytes().get(range.end) != Some(&b'\n'))
    {
        return None;
    }
    let left = origin.x + line.x_for_index(selected.start.saturating_sub(range.start));
    let right = if range.is_empty() {
        left + px(CARET_WIDTH)
    } else if selected.end > range.end
        || (selected.start <= range.start && selected.end >= range.end)
    {
        content.right()
    } else {
        origin.x + line.x_for_index(selected.end - range.start)
    };
    Some(Bounds {
        origin: gpui::point(left, origin.y),
        size: gpui::size((right - left).max(px(CARET_WIDTH)), height),
    })
}

impl Renderer {
    /// Keeps the focused multiline input's caret row inside its own viewport, then,
    /// after a native edit or caret move (`post_text_change`), reveals that row in its
    /// scroll ancestors rather than the input's whole border box, which for a tall
    /// auto-grown input would show its top. The inner offset moves only when the caret
    /// row was recomputed; the outer reveal spans the content box horizontally because
    /// the caret's x needs a shaped row, which layout does not have. Returns the lists
    /// whose offset changed.
    pub(super) fn reveal_input_caret(
        &mut self,
        tree: &Tree,
        text: &WindowTextSystem,
        scale: f32,
    ) -> Vec<super::Slot> {
        let outer = self.focus.caret.take();
        let Some(id) = self.focus.target else {
            return Vec::new();
        };
        let (Some(slot), Some(edit)) = (self.nodes.slot(id), tree.edit_state(id)) else {
            return Vec::new();
        };
        let viewport = self.input_viewport(slot, self.is_row_root(slot), scale);
        let state = self.nodes.get_mut(slot);
        let (super::nodes::Content::Input(input), Some(scroll)) =
            (&mut state.content, state.scroll.as_deref_mut())
        else {
            return Vec::new();
        };
        let InputState {
            multiline: Some(multiline),
            look,
            ..
        } = &mut **input
        else {
            return Vec::new();
        };
        let Some(CaretReveal {
            top,
            line_height,
            revealed,
            moved,
        }) = multiline.reveal_caret(
            edit,
            look,
            text,
            scroll,
            RevealViewport {
                height: style::number(viewport.height),
                scale,
                query: false,
            },
        )
        else {
            return Vec::new();
        };
        if revealed {
            self.counters.input_reveals += 1;
        }
        self.a11y_dirty |= moved;
        if moved {
            self.animation.indicator_scrolled(id);
        }
        if outer != Some(id) {
            return Vec::new();
        }
        let offset = scroll.drawing_offset().y;
        self.a11y_dirty = true;
        self.reveal_rect(
            tree,
            slot,
            super::focus::RevealRect {
                left: viewport.left,
                top: viewport.top + f64::from(top - offset),
                width: viewport.width,
                height: f64::from(line_height),
            },
        )
    }

    /// Refresh native edits before Taffy can reuse a multiline leaf's height cache.
    pub(crate) fn consume_input_damage(&mut self, tree: &mut Tree, window: &Window) {
        for id in &self.multiline_inputs {
            let Some(slot) = self.nodes.slot(*id) else {
                continue;
            };
            let damage = tree.take_input_damage(*id);
            let state = self.nodes.get_mut(slot);
            if let Some(input) = state.input_mut()
                && let Some(multiline) = &mut input.multiline
            {
                let edit = tree
                    .edit_state(*id)
                    .unwrap_or_else(|| unreachable!("live input"));
                multiline.sync(edit, damage, &input.look, window.text_system());
            }
        }
    }

    /// Seeds a newly realized leaf from live text before list island measurement.
    pub(super) fn seed_input(&mut self, tree: &Tree, slot: super::Slot) {
        let state = self.nodes.get_mut(slot);
        let id = state.id;
        if let Some(input) = state.input_mut()
            && let Some(multiline) = &mut input.multiline
        {
            multiline.seed(
                tree.edit_state(id)
                    .unwrap_or_else(|| unreachable!("live input")),
            );
        }
    }

    pub(super) fn sync_multiline(&mut self, tree: &Tree, window: &Window) {
        self.multiline_inputs
            .retain(|id| self.nodes.slot(*id).is_some());
        for id in &self.multiline_inputs {
            let slot = self
                .nodes
                .slot(*id)
                .unwrap_or_else(|| unreachable!("retained live input"));
            let state = self.nodes.get_mut(slot);
            let id = state.id;
            let layout = state.layout;
            let Some(input) = state.input_mut() else {
                continue;
            };
            let Some(multiline) = &mut input.multiline else {
                continue;
            };
            let edit = tree
                .edit_state(id)
                .unwrap_or_else(|| unreachable!("input has edit state"));
            multiline.seed(edit);
            let height = multiline.height(
                multiline.last_width,
                &input.look,
                window.text_system(),
                window.scale_factor(),
            );
            let changed = multiline
                .measured_height
                .replace(height)
                .is_some_and(|old| old.to_bits() != height.to_bits());
            if changed && !multiline.fixed && self.layout.mark_dirty(layout) {
                self.counters.layout_writes += 1;
            }
        }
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
