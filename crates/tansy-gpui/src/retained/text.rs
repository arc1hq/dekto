//! Paragraph state: flattened runs, a memo of GPUI shaping results, painting through
//! GPUI's own `WrappedLine::paint`, and press-target lookup by character position.
//!
//! GPUI keeps shaped layouts for two frames only (`LineLayoutCache::finish_frame`), so
//! the renderer holds the `WrappedLine`s it painted. An unchanged paragraph is never
//! shaped again; a changed one rebuilds its memo once per distinct measured wrap width.
use super::{Counters, layout};
use crate::{
    overlay::{self, Activity},
    paragraph, style,
};
use gpui::{
    App, Bounds, Pixels, Point, SharedString, TextAlign, TextRun, Window, WindowTextSystem,
    WrappedLine, WrappedLineLayout, px,
};
use std::{cell::OnceCell, ops::Range, rc::Rc, sync::Arc};
use taffy::AvailableSpace;
use tansy_core::{
    Kind, NodeId, NodeKind, NodeRef,
    editing::{self, ByteOffset},
};

/// What a rebuild changed, from cheapest to most expensive consequence.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Rebuild {
    /// Nothing that is drawn or measured.
    Unchanged,
    /// Colours, alignment or press targets: repaint without layout.
    Repaint,
    /// Content, fonts or metrics: the measured size may change.
    Remeasure,
}

/// Font size and line height of the paragraph root; spans cannot change them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Metrics {
    pub(super) font_size: Pixels,
    /// Unsnapped logical line height.
    line_height: Pixels,
}

impl Metrics {
    pub(super) fn of(style: &tansy_core::Style) -> Self {
        let font_size = px(style::number(
            style
                .font_size
                .map_or(style::DEFAULT_FONT_SIZE, tansy_core::NonNegative::get),
        ));
        let line_height = style.line_height.map_or_else(
            || font_size * style::DEFAULT_LINE_HEIGHT,
            |value| px(style::number(value.get())),
        );
        Self {
            font_size,
            line_height,
        }
    }

    // `Window::pixel_snap`, which GPUI's text element applies to its line height.
    pub(super) fn snapped_line_height(self, scale: f32) -> Pixels {
        px(layout::device(f32::from(self.line_height), scale) / scale)
    }
}

/// Byte ranges of a paragraph's content and the innermost span of interest for each.
#[derive(Debug, PartialEq)]
struct Spans {
    /// Sorted and disjoint.
    ranges: Vec<Range<usize>>,
    /// The span for the range at the same index.
    nodes: Vec<NodeId>,
}

impl Spans {
    fn at(&self, index: usize) -> Option<NodeId> {
        let slot = self.ranges.partition_point(|range| range.end <= index);
        self.ranges
            .get(slot)
            .filter(|range| range.contains(&index))
            .and_then(|_| self.nodes.get(slot))
            .copied()
    }
}

/// Press and hover interest of one paragraph, shared by every hit region painted from it.
#[derive(Debug, PartialEq)]
pub(super) struct Targets {
    /// The paragraph itself when it is pressable.
    own: Option<NodeId>,
    /// Innermost pressable span per range.
    press: Spans,
    /// Innermost span with a hover overlay or cursor per range.
    hover: Spans,
    /// `None` unless the paragraph or one of its spans declares `context_menu`. Boxed
    /// so every paragraph's `Rc<Targets>` grows by one pointer, not by a span list
    /// and an id: inline, they made it 176 bytes and paragraph-heavy frames slower.
    context_menu: Option<Box<ContextMenuTargets>>,
}

/// Context-menu interest of a paragraph that has some.
#[derive(Debug, PartialEq)]
struct ContextMenuTargets {
    /// The paragraph itself when it declares `context_menu`.
    own: Option<NodeId>,
    /// Innermost span declaring `context_menu` per range.
    spans: Spans,
}

impl ContextMenuTargets {
    /// `None` when neither the paragraph nor any span declares `context_menu`, so
    /// `Targets::context_menu` is `Some` exactly when there is interest.
    fn of(own: Option<NodeId>, spans: Spans) -> Option<Box<Self>> {
        (own.is_some() || !spans.nodes.is_empty()).then(|| Box::new(Self { own, spans }))
    }
}

impl Targets {
    fn interest(&self) -> Interest {
        let press = self.own.is_some() || !self.press.nodes.is_empty();
        Interest {
            press,
            select: false,
            any: press || self.context_menu.is_some() || !self.hover.nodes.is_empty(),
        }
    }
}

/// What `Targets` can resolve, cached beside them: paint asks every paragraph each
/// frame, and reading these flags touches no `Targets` cache line.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Interest {
    press: bool,
    select: bool,
    /// Press, context-menu or span hover.
    any: bool,
}

/// Geometry of painted lines, enough to map a pointer position to a press target as
/// GPUI's `TextLayout::index_for_position` did for the element renderer, plus the
/// per-row alignment shift that lookup ignored: GPUI's line painter moves each wrapped
/// row of centred or end-aligned text right by the row's free space, so hits do too.
pub(super) struct TextHit {
    lines: Vec<Arc<WrappedLineLayout>>,
    line_height: Pixels,
    align: TextAlign,
    targets: Rc<Targets>,
    text: HitText,
    line_tops: OnceCell<Vec<LineTop>>,
}

// TX-1's separate display pointer grew this to 96 bytes; the display now shares the
// content slot, so hits on text that never truncates carry no truncation state.
const _: () = assert!(size_of::<TextHit>() == 88);

/// The text whose byte offsets a hit's lines are laid out in: the source itself, or a
/// truncated display that maps its offsets back to source offsets. One enum in the
/// slot the content always used, so `TextHit` stays its pre-truncation size.
enum HitText {
    Source(SharedString),
    Truncated(Rc<Display>),
}

impl HitText {
    /// The laid-out text.
    fn laid_out(&self) -> &str {
        match self {
            Self::Source(content) => content,
            Self::Truncated(display) => &display.content,
        }
    }

    /// The source offset for byte `offset` of the laid-out text.
    fn source_offset(&self, offset: usize) -> usize {
        match self {
            Self::Source(_) => offset,
            Self::Truncated(display) => display.source_offset(DisplayOffset(offset)).0,
        }
    }
}

/// Built only by selection queries; ordinary press/hover hits allocate no index.
struct LineTop {
    top: Pixels,
    start: usize,
}

/// What a selection press resolves under the pointer, as byte offsets into the whole
/// flattened content; both are grapheme boundaries of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct PointerBoundaries {
    /// The nearest boundary, for carets and character drags.
    pub(super) nearest: usize,
    /// The start of the cluster whose glyphs contain the pointer, for word lookup;
    /// `nearest` when the pointer is past the row's glyphs.
    pub(super) under: usize,
}

impl PointerBoundaries {
    fn at(offset: usize) -> Self {
        Self {
            nearest: offset,
            under: offset,
        }
    }
}

/// The top of wrapped row `row` of a hard line whose first row is at `line_top`.
/// Selection fragments, selection hits and paint all place rows and hard lines with
/// this one expression, so a row's bottom is exactly the next row's top at every scale.
/// It is monotonic in `row`, and with `row` equal to the line's row count it is
/// bit-identical to adding GPUI's `WrappedLineLayout::size` height.
fn row_top(line_top: Pixels, line_height: Pixels, row: usize) -> Pixels {
    line_top + line_height * row
}

/// The top of the hard line after `line`.
fn next_line_top(line_top: Pixels, line: &WrappedLineLayout, line_height: Pixels) -> Pixels {
    row_top(line_top, line_height, line.wrap_boundaries().len() + 1)
}

/// The wrapped row of `line` (first row at `line_top`) holding `y`, which lies in the
/// line: the row `r` with `row_top(r) <= y < row_top(r + 1)`, from a division that
/// rounding can leave one row off, corrected against `row_top` itself.
fn row_at(line_top: Pixels, line_height: Pixels, line: &WrappedLineLayout, y: Pixels) -> usize {
    let last = line.wrap_boundaries().len();
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "y is finite and at or below the line top; truncation of a nonnegative is a floor"
    )]
    let mut row = (((y - line_top) / line_height).max(0.0) as usize).min(last);
    if row > 0 && row_top(line_top, line_height, row) > y {
        row -= 1;
    } else if row < last && row_top(line_top, line_height, row + 1) <= y {
        row += 1;
    }
    row
}

/// A fragment spanning `left..right` horizontally and `top..bottom` vertically whose
/// `bottom()` never exceeds `bottom`: `top + (bottom - top)` can round one unit in the
/// last place above `bottom`, which would overlap the next row's fragment.
fn fragment(left: Pixels, right: Pixels, top: Pixels, bottom: Pixels) -> Bounds<Pixels> {
    let mut height = bottom - top;
    if top + height > bottom {
        height = px(f32::from(height).next_down());
    }
    debug_assert!(top + height <= bottom);
    Bounds::new(gpui::point(left, top), gpui::size(right - left, height))
}

impl TextHit {
    /// The innermost pressable span under `position`, else the paragraph if pressable.
    /// `bounds` are the text leaf's painted bounds.
    pub(super) fn target(&self, bounds: Bounds<Pixels>, position: Point<Pixels>) -> Option<NodeId> {
        self.index(bounds, position)
            .and_then(|index| self.targets.press.at(index))
            .or(self.targets.own)
    }

    /// Context-menu candidates under `position`, innermost first: the innermost
    /// interested span there, then the paragraph if it is interested itself.
    pub(super) fn context_targets(
        &self,
        bounds: Bounds<Pixels>,
        position: Point<Pixels>,
    ) -> [Option<NodeId>; 2] {
        let Some(context_menu) = &self.targets.context_menu else {
            return [None, None];
        };
        let span = self
            .index(bounds, position)
            .and_then(|index| context_menu.spans.at(index))
            .filter(|span| Some(*span) != context_menu.own);
        [span, context_menu.own]
    }

    /// The innermost span with a hover overlay or cursor under `position`, if any.
    pub(super) fn hover_target(
        &self,
        bounds: Bounds<Pixels>,
        position: Point<Pixels>,
    ) -> Option<NodeId> {
        self.index(bounds, position)
            .and_then(|index| self.targets.hover.at(index))
    }

    /// Nearest grapheme boundary of the whole content, clamped to row ends and
    /// paragraph ends. Non-finite points have no result. See `pointer_boundaries`.
    pub(super) fn closest_boundary(
        &self,
        bounds: Bounds<Pixels>,
        position: Point<Pixels>,
    ) -> Option<usize> {
        self.pointer_boundaries(bounds, position)
            .map(|boundaries| boundaries.nearest)
    }

    /// The nearest grapheme boundary under `position` and the start of the cluster
    /// whose glyphs contain it. Both are boundaries of the whole flattened content, not
    /// only of the hard line: a CR before the content's LF ends its row at the CR,
    /// since CR LF is one cluster. Rows are found with `row_top`, as selection
    /// fragments and paint place them. The first query indexes hard lines; later
    /// queries use O(log hard lines) lookup plus GPUI's glyph search in the chosen
    /// hard line.
    pub(super) fn pointer_boundaries(
        &self,
        bounds: Bounds<Pixels>,
        position: Point<Pixels>,
    ) -> Option<PointerBoundaries> {
        let boundaries = self.display_boundaries(bounds, position)?;
        Some(PointerBoundaries {
            nearest: self.text.source_offset(boundaries.nearest),
            under: self.text.source_offset(boundaries.under),
        })
    }

    fn display_boundaries(
        &self,
        bounds: Bounds<Pixels>,
        position: Point<Pixels>,
    ) -> Option<PointerBoundaries> {
        if !f32::from(position.x).is_finite()
            || !f32::from(position.y).is_finite()
            || self.line_height <= Pixels::ZERO
        {
            return None;
        }
        let content = self.text.laid_out();
        let local = position - bounds.origin;
        let paragraph_end = PointerBoundaries::at(content.len());
        if local.y < Pixels::ZERO {
            return Some(PointerBoundaries::at(0));
        }
        let tops = self.line_tops.get_or_init(|| {
            let mut top = Pixels::ZERO;
            let mut start = 0;
            self.lines
                .iter()
                .map(|line| {
                    let entry = LineTop { top, start };
                    top = next_line_top(top, line, self.line_height);
                    start += line.len() + 1;
                    entry
                })
                .collect()
        });
        let index = tops
            .partition_point(|entry| entry.top <= local.y)
            .saturating_sub(1);
        let Some((entry, line)) = tops.get(index).zip(self.lines.get(index)) else {
            return Some(PointerBoundaries::at(0));
        };
        if local.y >= next_line_top(entry.top, line, self.line_height) {
            return Some(paragraph_end);
        }
        let row = row_at(entry.top, self.line_height, line, local.y);
        let row_range = wrapped_row(line, row);
        let shift = row_shift(line, row, bounds.size.width, self.align);
        let x = local.x - shift + line.unwrapped_layout.x_for_index(row_range.start);
        let source = content.get(entry.start..entry.start + line.len())?;
        // The row's centre keeps GPUI's own row choice equal to `row`.
        let centre = self.line_height * row + self.line_height / 2.0;
        let estimate = line
            .closest_index_for_position(gpui::point(local.x - shift, centre), self.line_height)
            .unwrap_or_else(|edge| edge)
            .clamp(row_range.start, row_range.end);
        let cluster = editing::grapheme_range(source, ByteOffset(estimate));
        let previous = cluster.start.0.checked_sub(1).map_or(0, |before| {
            editing::grapheme_range(source, ByteOffset(source.floor_char_boundary(before)))
                .start
                .0
        });
        let next = source
            .get(cluster.end.0..)
            .and_then(|rest| rest.chars().next())
            .map_or(source.len(), |scalar| {
                editing::grapheme_range(source, ByteOffset(cluster.end.0 + scalar.len_utf8()))
                    .end
                    .0
            });
        let x_of = |offset| line.unwrapped_layout.x_for_index(offset);
        let candidates = [previous, cluster.start.0, cluster.end.0, next];
        let in_row = |offset: &usize| row_range.start <= *offset && *offset <= row_range.end;
        let best = candidates
            .into_iter()
            .filter(in_row)
            .min_by(|left, right| {
                (x_of(*left) - x)
                    .abs()
                    .partial_cmp(&(x_of(*right) - x).abs())
                    .unwrap_or(std::cmp::Ordering::Equal)
                    .then(left.cmp(right))
            })?;
        // Left of the nearest boundary, the glyph under the pointer ends there.
        let under = if x < x_of(best) {
            candidates
                .into_iter()
                .filter(|offset| in_row(offset) && *offset < best)
                .max()
                .unwrap_or(best)
        } else {
            best
        };
        // Hard lines exclude their LF, so the end of a line ending in CR is the one
        // hard-line boundary inside a cluster of the whole content.
        let global = |offset: usize| {
            if offset == line.len()
                && source.ends_with('\r')
                && entry.start + offset < content.len()
            {
                entry.start + offset - 1
            } else {
                entry.start + offset
            }
        };
        Some(PointerBoundaries {
            nearest: global(best),
            under: global(under),
        })
    }

    /// Selection fragments of `selected` for a leaf `width` wide, from exactly the lines,
    /// snapped line height and alignment this geometry was built from.
    pub(super) fn selection_rects_into(
        &self,
        rectangles: &mut Vec<Bounds<Pixels>>,
        width: Pixels,
        selected: Range<usize>,
    ) {
        selection_rects_into(
            rectangles,
            &self.lines,
            self.line_height,
            self.align,
            width,
            selected,
        );
    }

    fn index(&self, bounds: Bounds<Pixels>, position: Point<Pixels>) -> Option<usize> {
        if position.y < bounds.top() {
            return None;
        }
        let mut line_origin = bounds.origin;
        let mut line_start = 0;
        for line in &self.lines {
            let line_bottom = next_line_top(line_origin.y, line, self.line_height);
            if position.y > line_bottom {
                line_origin.y = line_bottom;
                line_start += line.len() + 1;
            } else {
                let mut local = position - line_origin;
                // The row choice matches `WrappedLineLayout::index_for_position`.
                #[expect(
                    clippy::cast_possible_truncation,
                    clippy::cast_sign_loss,
                    reason = "positions are at or below the line origin, so truncation is a floor"
                )]
                let row = (local.y / self.line_height) as usize;
                local.x -= row_shift(line, row, bounds.size.width, self.align);
                return line
                    .index_for_position(local, self.line_height)
                    .ok()
                    .map(|index| self.text.source_offset(line_start + index));
            }
        }
        None
    }
}

/// How far GPUI's `paint_line` moves wrapped row `row` of `line` right when aligning it
/// within `align_width` (its `aligned_origin_x`). Rows past the last have no shift.
fn row_shift(
    line: &WrappedLineLayout,
    row: usize,
    align_width: Pixels,
    align: TextAlign,
) -> Pixels {
    if align == TextAlign::Left || line.len() == 0 {
        return Pixels::ZERO;
    }
    let boundary_x = |index: usize| {
        let boundary = line.wrap_boundaries().get(index)?;
        let run = line.runs().get(boundary.run_ix)?;
        Some(run.glyphs.get(boundary.glyph_ix)?.position.x)
    };
    let start = match row.checked_sub(1) {
        None => Pixels::ZERO,
        Some(previous) => match boundary_x(previous) {
            Some(x) => x,
            None => return Pixels::ZERO,
        },
    };
    let end = boundary_x(row).unwrap_or(line.unwrapped_layout.width);
    let free = align_width - (end - start);
    match align {
        TextAlign::Left => Pixels::ZERO,
        TextAlign::Center => free / 2.0,
        TextAlign::Right => free,
    }
}

/// Byte range of a wrapped row. Shaping owns valid run/glyph wrap references.
fn wrapped_row(line: &WrappedLineLayout, row: usize) -> Range<usize> {
    let boundary = |index: usize| {
        let boundary = line.wrap_boundaries().get(index)?;
        Some(
            line.runs()
                .get(boundary.run_ix)?
                .glyphs
                .get(boundary.glyph_ix)?
                .index,
        )
    };
    row.checked_sub(1).and_then(boundary).unwrap_or(0)..boundary(row).unwrap_or(line.len())
}

/// Selection fragments in leaf-local coordinates, in y order and disjoint in y, written
/// into `rectangles` (cleared first, capacity reused). Rows and hard lines are placed
/// by `row_top`, exactly as `ParagraphState::paint` advances its line origin and as
/// selection hits find rows, and each fragment ends where the next row begins. Continuing selections fill to the leaf's right
/// edge, including selected LF on empty hard lines. Hard lines before the range cost
/// one addition each and the walk stops at the range end; inside it the cost is
/// O(glyphs + wrap rows), with at most two full glyph lookups per hard line.
pub(super) fn selection_rects_into(
    rectangles: &mut Vec<Bounds<Pixels>>,
    lines: &[Arc<WrappedLineLayout>],
    line_height: Pixels,
    align: TextAlign,
    width: Pixels,
    selected: Range<usize>,
) {
    rectangles.clear();
    if selected.is_empty() || line_height <= Pixels::ZERO || width <= Pixels::ZERO {
        return;
    }
    let mut line_start = 0;
    let mut line_top = Pixels::ZERO;
    for (line_index, line) in lines.iter().enumerate() {
        if selected.end <= line_start {
            break;
        }
        if selected.start > line_start + line.len() {
            line_top = next_line_top(line_top, line, line_height);
            line_start += line.len() + 1;
            continue;
        }
        let local_start = selected.start.saturating_sub(line_start).min(line.len());
        let local_end = selected.end.saturating_sub(line_start).min(line.len());
        let start_x = line.unwrapped_layout.x_for_index(local_start);
        let end_x = line.unwrapped_layout.x_for_index(local_end);
        for row in 0..=line.wrap_boundaries().len() {
            let range = wrapped_row(line, row);
            let start = line_start + range.start;
            let end = line_start + range.end;
            let hard_lf = row == line.wrap_boundaries().len() && line_index + 1 < lines.len();
            if selected.end > start && (selected.start < end || (selected.start == end && hard_lf))
            {
                let row_x = row
                    .checked_sub(1)
                    .and_then(|previous| line.wrap_boundaries().get(previous))
                    .and_then(|boundary| {
                        line.runs()
                            .get(boundary.run_ix)?
                            .glyphs
                            .get(boundary.glyph_ix)
                    })
                    .map_or(Pixels::ZERO, |glyph| glyph.position.x);
                let shift = row_shift(line, row, width, align);
                let left = if selected.start <= start {
                    shift
                } else {
                    start_x - row_x + shift
                };
                let right = if selected.end > end {
                    width
                } else {
                    end_x - row_x + shift
                };
                if right > left {
                    rectangles.push(fragment(
                        left,
                        right,
                        row_top(line_top, line_height, row),
                        row_top(line_top, line_height, row + 1),
                    ));
                }
            }
        }
        line_top = next_line_top(line_top, line, line_height);
        line_start += line.len() + 1;
    }
}

/// `selection_rects_into` with a fresh vector, for tests that compare whole outputs.
#[cfg(test)]
fn selection_rects(
    lines: &[Arc<WrappedLineLayout>],
    line_height: Pixels,
    align: TextAlign,
    width: Pixels,
    selected: Range<usize>,
) -> Vec<Bounds<Pixels>> {
    let mut rectangles = Vec::new();
    selection_rects_into(&mut rectangles, lines, line_height, align, width, selected);
    rectangles
}

/// Which memo entry holds a shaping.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Memo {
    Unwrapped,
    Wrapped,
}

/// One GPUI shaping of the whole paragraph at one wrap width.
struct Shaped {
    /// The wrap width when `wraps`; meaningless otherwise. Read through
    /// `wrap_width()`. A bare width and a flag instead of `Option<Pixels>` put the flag
    /// in padding after `colours_current`: 48 bytes instead of 56 per memo entry,
    /// which keeps `ParagraphState` small enough to carry the truncation box.
    width: Pixels,
    wraps: bool,
    /// Logical size exactly as GPUI's text element measured it, before device snapping.
    size: gpui::Size<Pixels>,
    lines: Vec<WrappedLine>,
    /// Whether `lines` carry the current run colours (layout is colour-independent).
    colours_current: bool,
    hit: Option<Rc<TextHit>>,
}

impl Shaped {
    /// The width GPUI wrapped this shaping at; `None` for max-content shaping.
    fn wrap_width(&self) -> Option<Pixels> {
        self.wraps.then_some(self.width)
    }

    fn fits(&self, width: Pixels) -> bool {
        self.lines
            .iter()
            .all(|line| line.unwrapped_layout.width <= width)
    }
}

pub(super) struct ParagraphState {
    pub(super) leaf: layout::LayoutNode,
    content: SharedString,
    /// Span colours times nested span opacity; ancestor opacity is applied when painting.
    runs: Vec<TextRun>,
    targets: Rc<Targets>,
    /// Target interest plus the paragraph root's native selection flag.
    interest: Interest,
    metrics: Metrics,
    align: TextAlign,
    /// `Some` exactly when the paragraph declares `number_of_lines`.
    truncation: Option<Box<Truncation>>,
    /// Max-content shaping, also reused for every width it fits in.
    unwrapped: Option<Shaped>,
    /// The most recent shaping at a definite wrap width.
    wrapped: Option<Shaped>,
    #[cfg(test)]
    pub(super) painted: Option<PaintedLines>,
}

// TX-1's inline cap, mode and display box made this 200 bytes and quiet frames over
// many paragraphs slower; all of it now sits behind the one optional box.
#[cfg(not(test))]
const _: () = assert!(size_of::<ParagraphState>() == 184);

/// What the last paint drew, for comparing against the element renderer in tests.
#[cfg(test)]
#[derive(Clone)]
pub(crate) struct PaintedLines {
    pub(crate) bounds: Bounds<Pixels>,
    pub(crate) line_height: Pixels,
    pub(crate) lines: Vec<Arc<WrappedLineLayout>>,
    pub(crate) align: TextAlign,
    /// Selection quads drawn behind these lines in the same frame, if it is the owner.
    pub(crate) selection: Option<PaintedSelection>,
}

#[cfg(test)]
impl PaintedLines {
    /// SEL-S2's fragments of `selected` in exactly these lines, at the painted leaf
    /// origin and unculled: what selection paint must agree with.
    pub(crate) fn expected_selection(&self, selected: Range<usize>) -> Vec<Bounds<Pixels>> {
        selection_rects(
            &self.lines,
            self.line_height,
            self.align,
            self.bounds.size.width,
            selected,
        )
        .into_iter()
        .map(|rect| Bounds::new(rect.origin + self.bounds.origin, rect.size))
        .collect()
    }
}

/// The selection quads one text op drew: window bounds in paint order and their colour.
#[cfg(test)]
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct PaintedSelection {
    pub(crate) rects: Vec<Bounds<Pixels>>,
    pub(crate) color: gpui::Hsla,
}

fn props(node: NodeRef<'_>) -> &tansy_core::Props {
    match node.kind() {
        NodeKind::Element(Kind::Text(props)) => props,
        NodeKind::Root
        | NodeKind::Element(
            Kind::View(_)
            | Kind::Raw(_)
            | Kind::TextInput(_)
            | Kind::Image(_)
            | Kind::ActivityIndicator(_)
            | Kind::Slider(_)
            | Kind::Stepper(_),
        ) => {
            unreachable!("paragraph state belongs to a Text node")
        }
    }
}

impl ParagraphState {
    /// Shares content for owner-change validation without copying UTF-8 bytes.
    pub(super) fn content_shared(&self) -> SharedString {
        self.content.clone()
    }

    /// Whether the paragraph root declares selection interest.
    pub(super) fn selectable(&self) -> bool {
        self.interest.select
    }

    /// Full flattened source text, retained independently of any truncated display.
    pub(super) fn content(&self) -> &str {
        &self.content
    }

    pub(super) fn new(leaf: layout::LayoutNode) -> Self {
        Self {
            leaf,
            content: SharedString::default(),
            runs: Vec::new(),
            targets: Rc::new(Targets {
                own: None,
                press: Spans {
                    ranges: Vec::new(),
                    nodes: Vec::new(),
                },
                hover: Spans {
                    ranges: Vec::new(),
                    nodes: Vec::new(),
                },
                context_menu: None,
            }),
            interest: Interest::default(),
            metrics: Metrics::of(&tansy_core::Style::default()),
            align: TextAlign::Left,
            truncation: None,
            unwrapped: None,
            wrapped: None,
            #[cfg(test)]
            painted: None,
        }
    }

    /// Re-reads the paragraph rooted at `node`, drawing the root and its spans with the
    /// effective styles of their `activity` and text no span colours in `ink`, and
    /// reports the strongest consequence. A new `ink` alone is a repaint.
    pub(super) fn rebuild(
        &mut self,
        node: NodeRef<'_>,
        ink: gpui::Hsla,
        activity: impl Fn(NodeId) -> Activity,
    ) -> Rebuild {
        let props = props(node);
        let root = if overlay::has_overlays(props) {
            activity(node.id())
        } else {
            Activity::IDLE
        };
        let style = overlay::effective(props, root);
        let metrics = Metrics::of(&style);
        let align = style::text_align(style.text_align);
        let built = paragraph::styled(node, ink, activity);
        let targets = Targets {
            own: props.press.then_some(node.id()),
            press: Spans {
                ranges: built.ranges,
                nodes: built.targets,
            },
            hover: Spans {
                ranges: built.hover_ranges,
                nodes: built.hover_targets,
            },
            context_menu: ContextMenuTargets::of(
                props.context_menu.then_some(node.id()),
                Spans {
                    ranges: built.context_menu_ranges,
                    nodes: built.context_menu_targets,
                },
            ),
        };
        let cap = props.number_of_lines.map(|limit| {
            let mode = if props.selectable || limit.get() > 1 {
                match props.ellipsize_mode {
                    tansy_core::EllipsizeMode::Head | tansy_core::EllipsizeMode::Middle => {
                        tansy_core::EllipsizeMode::Tail
                    }
                    mode => mode,
                }
            } else {
                props.ellipsize_mode
            };
            Cap { limit, mode }
        });
        let shaping_changed = cap != self.truncation.as_ref().map(|truncation| truncation.cap)
            || built.content != self.content.as_ref()
            || metrics != self.metrics
            || built.runs.len() != self.runs.len()
            || built
                .runs
                .iter()
                .zip(&self.runs)
                .any(|(new, old)| new.len != old.len || new.font != old.font);
        let colours_changed = built.runs != self.runs;
        let result = if shaping_changed {
            self.content = built.content.into();
            self.forget_shapes();
            Rebuild::Remeasure
        } else if colours_changed || align != self.align || targets != *self.targets {
            for shaped in [&mut self.unwrapped, &mut self.wrapped]
                .into_iter()
                .flatten()
            {
                shaped.colours_current &= !colours_changed;
                shaped.hit = None;
            }
            Rebuild::Repaint
        } else {
            Rebuild::Unchanged
        };
        self.runs = built.runs;
        self.metrics = metrics;
        // A changed cap is a shaping change, so a kept box has no stale display.
        match cap {
            None => self.truncation = None,
            Some(cap) => {
                self.truncation
                    .get_or_insert_with(|| Box::new(Truncation::new(cap)))
                    .cap = cap;
            }
        }
        self.align = align;
        if *self.targets != targets {
            self.targets = Rc::new(targets);
        }
        self.interest = self.targets.interest();
        self.interest.select = props.selectable;
        result
    }

    /// Whether pointer presses can resolve to this paragraph or one of its spans.
    pub(super) fn pressable(&self) -> bool {
        self.interest.press
    }

    /// Whether pointer presses or hover can resolve to one of its spans, or presses or
    /// context-menu presses to the paragraph itself.
    pub(super) fn interactive(&self) -> bool {
        self.interest.any
    }

    /// Hit geometry of the lines this paragraph paints at `wrap_width` (its leaf's
    /// unsnapped logical width), for hit regions recorded before the frame is emitted.
    /// Shapes only on a memo miss, exactly as `paint` would; colour never moves glyphs,
    /// so a recolour at paint keeps this geometry valid.
    pub(super) fn hit(
        &mut self,
        wrap_width: Pixels,
        scale: f32,
        text: &WindowTextSystem,
        counters: &mut Counters,
    ) -> Rc<TextHit> {
        let which = self.shaped(Some(wrap_width), text, scale, counters);
        // A reused hit must not clone the shared content on each quiet frame.
        if let Some(hit) = &self.entry(which).hit {
            return Rc::clone(hit);
        }
        let line_height = self.metrics.snapped_line_height(scale);
        let align = self.align;
        let targets = self.targets.clone();
        let laid_out = match self.display(which) {
            Some(display) => HitText::Truncated(Rc::clone(display)),
            None => HitText::Source(self.content.clone()),
        };
        let shaped = self.entry(which);
        shaped
            .hit
            .get_or_insert_with(|| {
                Rc::new(TextHit {
                    lines: shaped.lines.iter().map(|line| Arc::clone(line)).collect(),
                    line_height,
                    align,
                    targets,
                    text: laid_out,
                    line_tops: OnceCell::new(),
                })
            })
            .clone()
    }

    /// Reuses painted geometry in constant time during drags. The general shaping
    /// memo checks every hard line for fit; selection must not repeat that walk.
    pub(super) fn selection_hit(
        &mut self,
        wrap_width: Pixels,
        scale: f32,
        text: &WindowTextSystem,
        counters: &mut Counters,
    ) -> Rc<TextHit> {
        let shaped = self
            .wrapped
            .as_ref()
            .filter(|shaped| shaped.wrap_width() == Some(wrap_width))
            .or_else(|| {
                self.unwrapped
                    .as_ref()
                    .filter(|shaped| self.truncation.is_none() && shaped.size.width <= wrap_width)
            });
        if let Some(hit) = shaped.and_then(|shaped| shaped.hit.as_ref()) {
            return Rc::clone(hit);
        }
        self.hit(wrap_width, scale, text, counters)
    }

    /// Drops every shaping, for a change of display scale.
    pub(super) fn forget_shapes(&mut self) {
        self.unwrapped = None;
        self.wrapped = None;
        if let Some(truncation) = &mut self.truncation {
            truncation.forget();
        }
    }

    /// GPUI's text measure function in device pixels: wrap at the known or definite
    /// available width, measure in logical points, then round up to device pixels.
    pub(super) fn measure(
        &mut self,
        known: taffy::Size<Option<f32>>,
        available: taffy::Size<AvailableSpace>,
        scale: f32,
        text: &WindowTextSystem,
        counters: &mut Counters,
    ) -> taffy::Size<f32> {
        counters.measures += 1;
        let wrap_width = known
            .width
            .map(|width| px(width / scale))
            .or(match available.width {
                AvailableSpace::Definite(width) => Some(px(width / scale)),
                AvailableSpace::MinContent | AvailableSpace::MaxContent => None,
            });
        let memo = self.shaped(wrap_width, text, scale, counters);
        let size = self.entry(memo).size;
        taffy::Size {
            width: (f32::from(size.width).max(0.0) * scale).ceil(),
            height: (f32::from(size.height).max(0.0) * scale).ceil(),
        }
    }

    /// Paints with GPUI's line painter at the text leaf's `bounds`. `wrap_width` is the
    /// leaf's unsnapped logical width, which GPUI's final measure pass wrapped at.
    pub(super) fn paint(
        &mut self,
        bounds: Bounds<Pixels>,
        wrap_width: Pixels,
        scale: f32,
        window: &mut Window,
        cx: &mut App,
        counters: &mut Counters,
    ) {
        let text = window.text_system().clone();
        let which = self.shaped(Some(wrap_width), &text, scale, counters);
        let recolour = {
            let shaped = self.entry(which);
            !shaped.colours_current
        };
        if recolour {
            // Colour never moves glyphs, so the size layout used stays authoritative.
            let (shape_width, size) = {
                let shaped = self.entry(which);
                (shaped.wrap_width(), shaped.size)
            };
            let mut recoloured = self.shape(shape_width, &text, scale, counters);
            recoloured.size = size;
            *self.entry(which) = recoloured;
        }
        let line_height = self.metrics.snapped_line_height(scale);
        let align = self.align;
        #[cfg(test)]
        {
            let lines = self
                .entry(which)
                .lines
                .iter()
                .map(|line| Arc::clone(line))
                .collect();
            self.painted = Some(PaintedLines {
                bounds,
                line_height,
                lines,
                align,
                selection: None,
            });
        }
        let shaped = self.entry(which);
        let mut origin = bounds.origin;
        for line in &shaped.lines {
            // GPUI's text element logs and skips lines whose glyphs cannot be rasterized.
            let _ = line.paint(origin, line_height, align, Some(bounds), window, cx);
            origin.y = next_line_top(origin.y, line, line_height);
        }
    }

    /// The memoised shaping for `wrap_width`, shaping once on a miss. Unwrapped lines
    /// answer every width they fit in: GPUI wraps only past the wrap width, so shaping
    /// again at that width would produce the same lines and size. A capped paragraph
    /// never paints its max-content shaping, which is not truncated.
    fn shaped(
        &mut self,
        wrap_width: Option<Pixels>,
        text: &WindowTextSystem,
        scale: f32,
        counters: &mut Counters,
    ) -> Memo {
        let hit = match wrap_width {
            None => self.unwrapped.is_some().then_some(Memo::Unwrapped),
            Some(width) => {
                if self.truncation.is_none()
                    && self
                        .unwrapped
                        .as_ref()
                        .is_some_and(|shaped| shaped.fits(width))
                {
                    Some(Memo::Unwrapped)
                } else {
                    self.wrapped
                        .as_ref()
                        .is_some_and(|shaped| shaped.wrap_width() == Some(width))
                        .then_some(Memo::Wrapped)
                }
            }
        };
        if let Some(memo) = hit {
            return memo;
        }
        if wrap_width.is_some() {
            // Single-row truncation measures its cuts on the max-content shaping.
            if self.unwrapped.is_none()
                && self
                    .truncation
                    .as_ref()
                    .is_some_and(|truncation| truncation.cap.limit.get() == 1)
            {
                self.unwrapped = Some(self.shape(None, text, scale, counters));
            }
            self.wrapped = Some(self.shape(wrap_width, text, scale, counters));
            Memo::Wrapped
        } else {
            self.unwrapped = Some(self.shape(None, text, scale, counters));
            Memo::Unwrapped
        }
    }

    /// The truncated display `memo` paints, if it is truncated. Max-content shaping
    /// has no width to truncate at, so only the wrapped memo ever has one.
    fn display(&self, memo: Memo) -> Option<&Rc<Display>> {
        match memo {
            Memo::Unwrapped => None,
            Memo::Wrapped => self.truncation.as_ref()?.display.as_ref(),
        }
    }

    fn entry(&mut self, memo: Memo) -> &mut Shaped {
        let entry = match memo {
            Memo::Unwrapped => &mut self.unwrapped,
            Memo::Wrapped => &mut self.wrapped,
        };
        match entry {
            Some(shaped) => shaped,
            None => unreachable!("memo entries are returned only once stored"),
        }
    }

    /// Shapes the paragraph at `wrap_width`. A capped paragraph shaped at a width also
    /// records the display it truncated to, which belongs to the wrapped memo.
    fn shape(
        &mut self,
        wrap_width: Option<Pixels>,
        text: &WindowTextSystem,
        scale: f32,
        counters: &mut Counters,
    ) -> Shaped {
        counters.shapes += 1;
        // Out of `self` while it is filled, so the shaping helpers can borrow `self`.
        let mut truncation = self.truncation.take();
        let lines = match (truncation.as_deref_mut(), wrap_width) {
            (Some(truncation), Some(width)) => {
                let (lines, display) = self.truncated_lines(truncation, width, text);
                truncation.display = display;
                lines
            }
            (_, wrap_width) => shape_source(
                text,
                self.content.clone(),
                self.metrics.font_size,
                &self.runs,
                wrap_width,
            ),
        };
        let limit = truncation.as_ref().map(|truncation| truncation.cap.limit);
        self.truncation = truncation;
        let line_height = self.metrics.snapped_line_height(scale);
        let mut size = gpui::Size::<Pixels>::default();
        for line in &lines {
            let line_size = line.size(line_height);
            size.height += line_size.height;
            size.width = size.width.max(line_size.width).ceil();
        }
        if let Some(limit) = limit {
            size.height = size.height.min(line_height * usize::from(limit.get()));
        }
        Shaped {
            width: wrap_width.unwrap_or(Pixels::ZERO),
            wraps: wrap_width.is_some(),
            size,
            lines,
            colours_current: true,
            hit: None,
        }
    }

    /// The lines of a capped paragraph at `width`, and the display they show when the
    /// source does not fit in the cap.
    fn truncated_lines(
        &mut self,
        truncation: &mut Truncation,
        width: Pixels,
        text: &WindowTextSystem,
    ) -> (Vec<WrappedLine>, Option<Rc<Display>>) {
        let limit = usize::from(truncation.cap.limit.get());
        if limit == 1 {
            let source = self
                .unwrapped
                .take()
                .unwrap_or_else(|| unreachable!("single-line shaping primes max-content first"));
            let result = if fits_lines(&source.lines, width, 1) {
                (
                    shape_source(
                        text,
                        self.content.clone(),
                        self.metrics.font_size,
                        &self.runs,
                        Some(width),
                    ),
                    None,
                )
            } else {
                let (display, lines) =
                    self.single_line_display(width, text, &source.lines, truncation);
                (lines, Some(Rc::new(display)))
            };
            self.unwrapped = Some(source);
            return result;
        }
        let lines = shape_source(
            text,
            self.content.clone(),
            self.metrics.font_size,
            &self.runs,
            Some(width),
        );
        if fits_lines(&lines, width, limit) {
            return (lines, None);
        }
        let display = self.search_display(width, limit, truncation.cap.mode, text);
        let lines = truncation_shape(text, &display, self.metrics.font_size, width);
        (lines, Some(Rc::new(display)))
    }

    fn search_display(
        &self,
        width: Pixels,
        limit: usize,
        mode: tansy_core::EllipsizeMode,
        text: &WindowTextSystem,
    ) -> Display {
        truncate_display(&self.content, &self.runs, mode, |display| {
            fits_lines(
                &truncation_shape(text, display, self.metrics.font_size, width),
                width,
                limit,
            )
        })
    }

    fn single_line_display(
        &self,
        width: Pixels,
        text: &WindowTextSystem,
        source_lines: &[WrappedLine],
        truncation: &mut Truncation,
    ) -> (Display, Vec<WrappedLine>) {
        let mode = truncation.cap.mode;
        // Font advances survive width and colour changes, so they live in the box.
        let advances = &mut truncation.ellipses;
        let mut estimate = |display: &Display| {
            let advance = if display.affix == 0 {
                Pixels::ZERO
            } else {
                let run = display
                    .runs
                    .iter()
                    .scan(0, |end, run| {
                        *end += run.len;
                        Some((*end, run))
                    })
                    .find(|(end, _)| *end > display.prefix)
                    .map_or_else(
                        || unreachable!("ellipsis has a covering run"),
                        |(_, run)| run,
                    );
                let cached = advances
                    .iter()
                    .find(|entry| entry.font == run.font)
                    .map(|entry| entry.advance);
                if let Some(advance) = cached {
                    advance
                } else {
                    let mut ellipsis = run.clone();
                    ellipsis.len = "…".len();
                    test_count!(TRUNCATION_SHAPES);
                    let lines =
                        shape_source(text, "…".into(), self.metrics.font_size, &[ellipsis], None);
                    let advance = lines.first().map_or(Pixels::ZERO, |line| line.width());
                    advances.push(EllipsisAdvance {
                        font: run.font.clone(),
                        advance,
                    });
                    advance
                }
            };
            range_advance(source_lines, 0..display.prefix)
                + advance
                + range_advance(source_lines, display.suffix..self.content.len())
        };
        let display = truncate_display(&self.content, &self.runs, mode, |display| {
            estimate(display) <= width
        });
        let mut shaped = truncation_shape(text, &display, self.metrics.font_size, width);
        let fits = fits_lines(&shaped, width, 1);
        // A cut that fits is kept even when kerning across it makes the joined advance
        // differ from the estimate: at worst it keeps one grapheme fewer than the exact
        // search would, and real fonts would otherwise send most width changes of a
        // column drag down the full search.
        if fits && !force_truncation_fallback() {
            return (display, shaped);
        }
        // Cross-cut kerning can defeat the source advance estimate. Bound local
        // repairs, then retain the old search as the correctness backstop.
        if !fits && !force_truncation_fallback() {
            let boundaries = GraphemeBoundaries::new(&self.content);
            let retained = boundaries
                .offsets
                .partition_point(|offset| *offset < display.prefix)
                + boundaries.offsets.len()
                - boundaries
                    .offsets
                    .partition_point(|offset| *offset < display.suffix)
                - 1;
            for step in 1..=3.min(retained) {
                let repaired =
                    boundaries.display(&self.runs, mode, retained - step, display.affix > 0);
                shaped = truncation_shape(text, &repaired, self.metrics.font_size, width);
                if fits_lines(&shaped, width, 1) {
                    return (repaired, shaped);
                }
            }
        }
        test_count!(TRUNCATION_FALLBACKS);
        let display = self.search_display(width, 1, mode, text);
        shaped = truncation_shape(text, &display, self.metrics.font_size, width);
        (display, shaped)
    }
}

/// What `number_of_lines` declares, after head and middle fold to tail where they
/// cannot apply.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Cap {
    limit: std::num::NonZeroU16,
    mode: tansy_core::EllipsizeMode,
}

/// Everything a capped paragraph needs beyond an uncapped one, in one allocation that
/// exists exactly while `number_of_lines` is set. Paragraphs without a cap carry one
/// null pointer: TX-1's inline cap fields and display box made every `ParagraphState`
/// 200 bytes and quiet frames over thousands of paragraphs slower.
struct Truncation {
    cap: Cap,
    /// The display the wrapped memo shows, when it is truncated; `None` when the source
    /// fits in the cap at that width or the memo is not shaped.
    display: Option<Rc<Display>>,
    /// Ellipsis advance per adjacent font, for single-row cut estimates.
    ellipses: Vec<EllipsisAdvance>,
}

impl Truncation {
    fn new(cap: Cap) -> Self {
        test_count!(TRUNCATION_ALLOCATIONS);
        Self {
            cap,
            display: None,
            ellipses: Vec::new(),
        }
    }

    /// Drops what was derived from the shaping, which the paragraph just dropped too.
    fn forget(&mut self) {
        self.display = None;
        self.ellipses.clear();
    }
}

struct EllipsisAdvance {
    font: gpui::Font,
    advance: Pixels,
}

fn range_advance(lines: &[WrappedLine], range: Range<usize>) -> Pixels {
    if range.is_empty() {
        return Pixels::ZERO;
    }
    let mut start = 0;
    for line in lines {
        let end = start + line.len();
        if range.start >= start && range.end <= end {
            return line.unwrapped_layout.x_for_index(range.end - start)
                - line.unwrapped_layout.x_for_index(range.start - start);
        }
        start = end + 1;
    }
    // A retained hard break cannot fit in a single row.
    px(f32::INFINITY)
}

fn shape_source(
    text: &WindowTextSystem,
    content: SharedString,
    font_size: Pixels,
    runs: &[TextRun],
    width: Option<Pixels>,
) -> Vec<WrappedLine> {
    // Match GPUI's empty geometry on a shaping error.
    text.shape_text(content, font_size, runs, width, None)
        .map(|lines| lines.into_iter().collect())
        .unwrap_or_default()
}

fn truncation_shape(
    text: &WindowTextSystem,
    display: &Display,
    font_size: Pixels,
    width: Pixels,
) -> Vec<WrappedLine> {
    test_count!(TRUNCATION_SHAPES);
    shape_source(
        text,
        display.content.clone(),
        font_size,
        &display.runs,
        Some(width),
    )
}

#[cfg(test)]
thread_local! {
    static TRUNCATION_SHAPES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    static TRUNCATION_FALLBACKS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    static FORCE_TRUNCATION_FALLBACK: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static TRUNCATION_ALLOCATIONS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Truncation work on one test thread since the last `take_truncation_stats`.
#[cfg(test)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct TruncationStats {
    /// Truncation shape calls.
    pub(crate) shapes: usize,
    /// Fallback searches.
    pub(crate) fallbacks: usize,
}

fn force_truncation_fallback() -> bool {
    #[cfg(test)]
    return FORCE_TRUNCATION_FALLBACK.with(std::cell::Cell::get);
    #[cfg(not(test))]
    false
}

/// Tests derive display text from the exact retained lines the painter used, without
/// adding test-only storage to paragraphs or their painted geometry.
#[cfg(test)]
impl super::Renderer {
    /// Reads and resets actual truncation shape calls and fallback searches on this thread.
    pub(crate) fn take_truncation_stats() -> TruncationStats {
        TruncationStats {
            shapes: TRUNCATION_SHAPES.replace(0),
            fallbacks: TRUNCATION_FALLBACKS.replace(0),
        }
    }

    /// Reads and resets how many paragraphs allocated truncation state on this thread.
    pub(crate) fn take_truncation_allocations() -> usize {
        TRUNCATION_ALLOCATIONS.with(|allocations| allocations.replace(0))
    }

    /// Whether the paragraph `id` holds truncation state.
    pub(crate) fn has_truncation_state(&self, id: NodeId) -> Option<bool> {
        let paragraph = self.nodes.get(self.nodes.slot(id)?).paragraph_ref()?;
        Some(paragraph.truncation.is_some())
    }

    /// Forces the correctness backstop without relying on platform font kerning.
    pub(crate) fn force_truncation_fallback(force: bool) {
        FORCE_TRUNCATION_FALLBACK.with(|value| value.set(force));
    }

    /// Compares the exact display and retained run attributes to TX-1's shaping search.
    pub(crate) fn assert_truncation_oracle(
        &self,
        id: NodeId,
        width: Pixels,
        text: &WindowTextSystem,
    ) -> Option<()> {
        let paragraph = self.nodes.get(self.nodes.slot(id)?).paragraph_ref()?;
        let mode = paragraph.truncation.as_ref()?.cap.mode;
        let expected = paragraph.search_display(width, 1, mode, text);
        let actual = paragraph.display(Memo::Wrapped)?;
        assert_eq!(actual.content, expected.content, "width {width:?}");
        assert_eq!(actual.runs, expected.runs);
        assert_eq!(
            (actual.prefix, actual.suffix, actual.affix),
            (expected.prefix, expected.suffix, expected.affix)
        );
        Some(())
    }

    /// Reconstructs the last painted display from retained lines without shaping.
    pub(crate) fn displayed_text(&self, id: NodeId) -> Option<String> {
        let paragraph = self.nodes.get(self.nodes.slot(id)?).paragraph_ref()?;
        let painted = paragraph.painted.as_ref()?;
        [&paragraph.unwrapped, &paragraph.wrapped]
            .into_iter()
            .flatten()
            .find(|shaped| {
                shaped.lines.len() == painted.lines.len()
                    && shaped
                        .lines
                        .iter()
                        .zip(&painted.lines)
                        .all(|(line, painted)| Arc::ptr_eq(line, painted))
            })
            .map(|shaped| {
                shaped
                    .lines
                    .iter()
                    .map(|line| line.text.as_ref())
                    .collect::<Vec<_>>()
                    .join("\n")
            })
    }
}

/// A display assembled from source ranges; generated ellipses map to the cut.
struct Display {
    content: SharedString,
    runs: Vec<TextRun>,
    prefix: usize,
    suffix: usize,
    affix: usize,
    source_len: usize,
}

/// A byte offset into generated display text, distinct from core source offsets.
#[derive(Clone, Copy)]
struct DisplayOffset(usize);

impl Display {
    fn source_offset(&self, DisplayOffset(offset): DisplayOffset) -> ByteOffset {
        ByteOffset(
            if self.prefix == 0 && self.suffix < self.source_len && offset <= self.affix {
                self.suffix
            } else if offset <= self.prefix {
                offset
            } else if offset < self.prefix + self.affix {
                self.prefix
            } else if self.suffix < self.source_len {
                self.suffix + offset.saturating_sub(self.prefix + self.affix)
            } else {
                self.prefix
            },
        )
    }
}

fn fits_lines(lines: &[WrappedLine], width: Pixels, limit: usize) -> bool {
    lines
        .iter()
        .map(|line| line.wrap_boundaries().len() + 1)
        .sum::<usize>()
        <= limit
        && lines.iter().all(|line| {
            (0..=line.wrap_boundaries().len()).all(|row| {
                let range = wrapped_row(line, row);
                line.unwrapped_layout.x_for_index(range.end)
                    - line.unwrapped_layout.x_for_index(range.start)
                    <= width
            })
        })
}

/// Copy only intersections with retained source ranges, preserving every run attribute.
fn slice_runs(runs: &[TextRun], range: Range<usize>, output: &mut Vec<TextRun>) {
    let mut start = 0;
    for run in runs {
        let end = start + run.len;
        let len = end.min(range.end).saturating_sub(start.max(range.start));
        if len > 0 {
            let mut retained = run.clone();
            retained.len = len;
            output.push(retained);
        }
        start = end;
        if start >= range.end {
            break;
        }
    }
}

/// Offsets are source grapheme boundaries, including zero and EOF. Only this type
/// indexes its storage; callers use cluster counts bounded by `offsets.len() - 1`.
struct GraphemeBoundaries<'a> {
    source: &'a str,
    offsets: Vec<usize>,
}

impl<'a> GraphemeBoundaries<'a> {
    fn new(source: &'a str) -> Self {
        let mut offsets = vec![0];
        let mut next = 0;
        for (index, scalar) in source.char_indices() {
            if index < next {
                continue;
            }
            next = editing::grapheme_range(source, ByteOffset(index + scalar.len_utf8()))
                .end
                .0;
            debug_assert!(next > index);
            offsets.push(next);
        }
        Self { source, offsets }
    }

    #[expect(
        clippy::indexing_slicing,
        reason = "cluster counts come from the binary search bounded by this storage's length"
    )]
    fn at(&self, cluster: usize) -> usize {
        debug_assert!(cluster < self.offsets.len());
        self.offsets[cluster]
    }

    // `at` returns a valid source boundary maintained by the constructor.
    fn prefix(&self, cluster: usize) -> &str {
        &self.source[..self.at(cluster)]
    }

    // `at` returns a valid source boundary maintained by the constructor.
    fn suffix(&self, cluster: usize) -> &str {
        &self.source[self.at(cluster)..]
    }
}

impl GraphemeBoundaries<'_> {
    fn display(
        &self,
        runs: &[TextRun],
        mode: tansy_core::EllipsizeMode,
        retained: usize,
        ellipsis: bool,
    ) -> Display {
        use tansy_core::EllipsizeMode;
        let source = self.source;
        let clusters = self.offsets.len() - 1;
        let (prefix_count, suffix_count) = match mode {
            EllipsizeMode::Tail | EllipsizeMode::Clip => (retained, 0),
            EllipsizeMode::Head => (0, retained),
            EllipsizeMode::Middle => (retained.div_ceil(2), retained / 2),
        };
        // Counts are bounded by `clusters`; boundaries contains both ends.
        let prefix = self.at(prefix_count);
        let suffix = self.at(clusters - suffix_count);
        let affix = if ellipsis { "…" } else { "" };
        let mut display_runs = Vec::new();
        slice_runs(runs, 0..prefix, &mut display_runs);
        if !affix.is_empty() {
            let mut start = 0;
            let adjacent = if prefix == 0 && suffix < source.len() {
                suffix + 1
            } else {
                prefix.max(1)
            };
            let style = runs.iter().find(|run| {
                start += run.len;
                start >= adjacent
            });
            let style = style.unwrap_or_else(|| {
                unreachable!("nonempty paragraph runs cover every truncation cut")
            });
            let mut run = style.clone();
            run.len = affix.len();
            display_runs.push(run);
        }
        slice_runs(runs, suffix..source.len(), &mut display_runs);
        let content = format!(
            "{}{affix}{}",
            self.prefix(prefix_count),
            self.suffix(clusters - suffix_count)
        )
        .into();
        Display {
            content,
            runs: display_runs,
            prefix,
            suffix,
            affix: affix.len(),
            source_len: source.len(),
        }
    }
}

/// Search grapheme boundaries using actual multi-font shaping, rather than a single
/// font's estimated character widths. Work is restricted to capped paragraphs.
fn truncate_display(
    source: &str,
    runs: &[TextRun],
    mode: tansy_core::EllipsizeMode,
    mut fits: impl FnMut(&Display) -> bool,
) -> Display {
    use tansy_core::EllipsizeMode;
    let boundaries = GraphemeBoundaries::new(source);
    let clusters = boundaries.offsets.len() - 1;
    let make = |retained, ellipsis| boundaries.display(runs, mode, retained, ellipsis);
    let ellipsis = mode != EllipsizeMode::Clip;
    let mut best = make(0, ellipsis);
    if !fits(&best) {
        return make(0, false);
    }
    let mut low = 0;
    let mut high = clusters.saturating_sub(usize::from(ellipsis));
    while low < high {
        let middle = low + (high - low).div_ceil(2);
        let candidate = make(middle, ellipsis);
        if fits(&candidate) {
            low = middle;
            best = candidate;
        } else {
            high = middle - 1;
        }
    }
    best
}

#[cfg(test)]
mod size_tests {
    /// Every paragraph allocates one `Targets`; context-menu interest adds only a
    /// pointer to it.
    #[test]
    fn targets_stay_120_bytes() {
        assert_eq!(size_of::<super::Targets>(), 120);
    }
}

#[cfg(test)]
mod selection_geometry_tests;

#[cfg(test)]
mod truncation_tests {
    use super::*;
    use tansy_core::EllipsizeMode;

    #[test]
    fn truncation_preserves_clusters_runs_and_maps_generated_bytes() {
        let source = "ae\u{301}👨‍👩‍👧🇯🇵\r\nxyz";
        let runs = [
            TextRun {
                len: 4,
                color: gpui::red(),
                ..TextRun::default()
            },
            TextRun {
                len: source.len() - 4,
                color: gpui::blue(),
                ..TextRun::default()
            },
        ];
        for mode in [
            EllipsizeMode::Tail,
            EllipsizeMode::Head,
            EllipsizeMode::Middle,
            EllipsizeMode::Clip,
        ] {
            for budget in 0..=source.chars().count() {
                let display = truncate_display(source, &runs, mode, |display| {
                    display.content.chars().count() <= budget
                });
                assert!(display.content.chars().count() <= budget);
                assert_eq!(
                    display.runs.iter().map(|run| run.len).sum::<usize>(),
                    display.content.len()
                );
                for boundary in [display.prefix, display.suffix] {
                    assert!(source.is_char_boundary(boundary));
                    let cluster = editing::grapheme_range(source, ByteOffset(boundary));
                    assert_eq!(cluster.start, cluster.end);
                }
                for (offset, _) in display.content.char_indices() {
                    let source_offset = display.source_offset(DisplayOffset(offset));
                    assert!(source.is_char_boundary(source_offset.0));
                }
                for run in &display.runs {
                    assert!(run.color == gpui::red() || run.color == gpui::blue());
                }
                if display.affix > 0 {
                    let cut = if display.prefix == 0 && display.suffix < source.len() {
                        display.suffix
                    } else {
                        display.prefix
                    };
                    assert_eq!(
                        display.source_offset(DisplayOffset(display.prefix + 1)),
                        ByteOffset(cut)
                    );
                }
            }
        }
    }
}
