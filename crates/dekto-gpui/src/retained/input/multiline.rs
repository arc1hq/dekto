//! The multiline text model: the wrap index per content width, visible-row shaping,
//! caret rows and reveal, vertical caret plans, IME geometry and pointer hits, and
//! the layout-time hooks that keep the focused input's caret row in view.
use super::{
    CARET_WIDTH, Frame, InputState, Look, MARK_UNDERLINE, Motion, ScrollKey,
    multiline_content_width, nearest_grapheme, under_grapheme,
};
use crate::retained::{Counters, Renderer, layout};
use crate::style;
use dekto_core::{
    Tree,
    editing::{self, ByteOffset, EditCommand, EditState, Utf16Offset},
};
use gpui::{
    App, Bounds, ContentMask, Font, Hsla, Pixels, Point, ShapedLine, SharedString, TextAlign,
    TextRun, Window, WindowTextSystem, fill, px,
};
use std::ops::Range;

/// A width-specific wrap index. Two entries absorb Taffy's alternating width probes.
pub(super) struct WidthIndex {
    width: f32,
    pub(super) lines: crate::retained::input_lines::InputLines,
}

pub(super) struct InputRow {
    pub(super) range: Range<usize>,
    pub(super) origin: Point<Pixels>,
    pub(super) line: ShapedLine,
    pub(super) selection: Option<Bounds<Pixels>>,
    pub(super) underline: Option<Bounds<Pixels>>,
}

impl InputRow {
    pub(super) fn new(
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
pub(super) struct RevealViewport {
    /// Content box height in logical points.
    pub(super) height: f32,
    pub(super) scale: f32,
    /// Whether an IME query asks. Its reveal is provisional, because the query sees
    /// the last layout's viewport (or the content height it predicts) and the next
    /// layout may produce another.
    pub(super) query: bool,
    /// Whether the selection is the one a double or triple click made, which reveals
    /// nothing (`InputState::still`).
    pub(super) still: bool,
}

/// Where the caret row is and what one `reveal_caret` call did.
pub(super) struct CaretReveal {
    /// The caret row's unscrolled top in content points.
    top: f32,
    line_height: f32,
    /// Whether the reveal ran (the caret row was recomputed, or layout corrected a
    /// query's provisional reveal), whether or not the offset then moved.
    pub(super) revealed: bool,
    pub(super) moved: bool,
}

/// The content x that Up, Down and Page moves keep. It holds only while the edit
/// revision is the one the last vertical move produced, so typing, a click, an undo or
/// a JS acknowledgement (each a new revision) drops it without any reset hook.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Goal {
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
    pub(super) scroll: f32,
}

/// A pointer or point query resolved to the text.
pub(super) struct Hit {
    pub(super) byte: usize,
    /// The start of the cluster under the point ([`super::under_grapheme`]). Past the end of
    /// a row that has text it is the row's last cluster, as in `NSTextView` with `TextKit` 2:
    /// the space a wrapped row wrapped at, the last letter or mark of a line (txt-3). Past
    /// an empty line's end it is that line's break, or the text's end.
    pub(super) under: usize,
    /// The hit is at its row's end: past the end of the row's text.
    pub(super) row_end: bool,
}

/// The placeholder's wrap at one content width, kept until the look, scale or width
/// changes so an idle empty field wraps nothing per frame.
struct PlaceholderLines {
    width: u32,
    lines: crate::retained::input_lines::InputLines,
}

/// Multiline measurement and visible-row shaping; platform geometry remains separate.
pub(super) struct MultilineState {
    pub(super) config: dekto_core::Multiline,
    pub(super) fixed: bool,
    pub(super) seed: Option<String>,
    paragraphs: usize,
    pub(super) revision: Option<u64>,
    pub(super) indices: Vec<WidthIndex>,
    pub(super) last_width: Option<f32>,
    pub(super) measured_height: Option<f32>,
    pub(super) rows: Vec<InputRow>,
    pub(super) placeholder_rows: Vec<InputRow>,
    pub(super) frame: Option<Frame>,
    pub(super) caret: Option<Bounds<Pixels>>,
    opacity: f32,
    pub(super) line_height: Pixels,
    color: Hsla,
    pub(super) affinity: crate::retained::input_lines::Affinity,
    affinity_revision: Option<u64>,
    /// The x vertical moves aim for; see `Goal`.
    pub(super) goal: Option<Goal>,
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
    pub(super) placeholder_builds: u64,
    ime_shape: Option<ImeShape>,
    #[cfg(test)]
    pub(super) ime_shapes: usize,
}

impl MultilineState {
    pub(super) fn new(config: dekto_core::Multiline) -> Self {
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
            affinity: crate::retained::input_lines::Affinity::Downstream,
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

    pub(super) fn invalidate(&mut self) {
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
    fn affinity_for(&mut self, revision: u64) -> crate::retained::input_lines::Affinity {
        if self.affinity_revision != Some(revision) {
            self.affinity = crate::retained::input_lines::Affinity::Downstream;
            self.affinity_revision = Some(revision);
        }
        self.affinity
    }

    /// Rows at the measured width (unwrapped paragraphs before any width is known)
    /// times the line height, less a `viewport` points tall: the scrollable extent.
    pub(super) fn scroll_extent(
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
        #[expect(clippy::cast_precision_loss, reason = "rows <= 1,048,577 (byte limit)")]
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
                crate::retained::input_lines::ByteOffset(edit.selection().head.0),
                affinity,
                &mut wrapper,
            )
            .unwrap_or_else(|error| unreachable!("core selection is scalar-aligned: {error}"));
        #[expect(clippy::cast_precision_loss, reason = "byte-limited row, exact in f32")]
        let top = row.0 as f32 * f32::from(look.metrics.snapped_line_height(scale));
        self.reveal = Some((key, top));
        Some((top, true))
    }

    /// The content box height, in logical points, that an IME query expects the next
    /// layout to give this input, without laying out. A field whose last content box
    /// was exactly its measured content height follows its current rows; a fixed
    /// height, or one Taffy constrained, keeps `laid_out`.
    pub(super) fn predicted_viewport(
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
    pub(super) fn reveal_caret(
        &mut self,
        edit: &EditState,
        look: &Look,
        text: &WindowTextSystem,
        scroll: &mut crate::retained::scroll::ScrollState,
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
        if viewport.still || (!recomputed && !stale) {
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
        let moved = scroll.consume_drawing(crate::retained::Axes {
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
    pub(super) fn caret_plan(
        &mut self,
        edit: &EditState,
        motion: Motion,
        page_rows: usize,
        look: &Look,
        text: &WindowTextSystem,
    ) -> Option<CaretPlan> {
        use crate::retained::input_lines::{ByteOffset as LineByte, RowIndex};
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
        let row_range = |lines: &mut crate::retained::input_lines::InputLines,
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
        #[expect(
            clippy::cast_precision_loss,
            reason = "page rows, viewport height over line height: exact below 2^24 rows"
        )]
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
    pub(super) fn line_start_deletion(
        &mut self,
        edit: &EditState,
        look: &Look,
        text: &WindowTextSystem,
    ) -> Option<EditCommand<'static>> {
        use crate::retained::input_lines::ByteOffset as LineByte;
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
    pub(super) fn finish_move(&mut self, plan: &CaretPlan, revision: u64) {
        self.goal = plan.goal.map(|x| Goal { x, revision });
        self.set_affinity(plan.upstream, revision);
    }

    /// Sets the wrap affinity for `revision`; `affinity_for` resets it on the next.
    pub(super) fn set_affinity(&mut self, upstream: bool, revision: u64) {
        self.affinity = if upstream {
            crate::retained::input_lines::Affinity::Upstream
        } else {
            crate::retained::input_lines::Affinity::Downstream
        };
        self.affinity_revision = Some(revision);
    }

    pub(super) fn font(look: &Look) -> Font {
        look.font.clone()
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
    pub(super) fn sync(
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
                    crate::retained::input_lines::ByteOffset(old.start)
                        ..crate::retained::input_lines::ByteOffset(old.end),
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

    pub(super) fn index(
        &mut self,
        width: f32,
        look: &Look,
        text: &WindowTextSystem,
    ) -> &mut WidthIndex {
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
            let lines =
                crate::retained::input_lines::InputLines::new(&source, px(width), &mut wrapper)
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

    pub(super) fn height(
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
        #[expect(clippy::cast_precision_loss, reason = "rows <= 1,048,577 (byte limit)")]
        let height = rows as f32 * f32::from(look.metrics.snapped_line_height(scale)) * scale;
        height
    }

    pub(super) fn record(
        &mut self,
        edit: &EditState,
        frame: &Frame,
        look: &Look,
        text: &WindowTextSystem,
        counters: &mut Counters,
    ) {
        use crate::retained::input_lines::ByteOffset as LineByte;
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
                    .row(crate::retained::input_lines::RowIndex(row), &mut wrapper)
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
            test_count!(self.placeholder_builds);
            self.placeholder = Some(PlaceholderLines {
                width: width.to_bits(),
                lines: crate::retained::input_lines::InputLines::new(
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
                .row(crate::retained::input_lines::RowIndex(row), &mut wrapper)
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

    pub(super) fn paint(
        &self,
        caret: Option<crate::retained::input_caret::CaretInk>,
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
    pub(super) fn selection_fill(frame: &Frame) -> Hsla {
        let mut color = frame.selection;
        color.a *= frame.opacity;
        color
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
        test_count!(self.ime_shapes);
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
    pub(super) fn ime_bounds(
        &mut self,
        edit: &EditState,
        range: Range<Utf16Offset>,
        look: &Look,
        text: &WindowTextSystem,
        selection: bool,
        scroll: Pixels,
    ) -> Vec<Bounds<Pixels>> {
        use crate::retained::input_lines::{Affinity, RowIndex, Utf16Offset as LineUtf16};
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
            #[expect(clippy::cast_precision_loss, reason = "byte-limited row, exact in f32")]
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
    pub(super) fn ime_index(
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
            .utf16_for_byte(crate::retained::input_lines::ByteOffset(hit.byte))
            .ok()
            .map(|offset| Utf16Offset(offset.0))
    }

    /// [`InputState::on_selection`](super::InputState::on_selection) for the visible rows.
    pub(super) fn on_selection(&self, edit: &EditState, frame: u64, point: Point<Pixels>) -> bool {
        self.revision == Some(edit.revision())
            && self
                .frame
                .as_ref()
                .is_some_and(|recorded| recorded.number == frame)
            && self
                .rows
                .iter()
                .filter_map(|row| row.selection)
                .any(|highlight| highlight.contains(&point))
    }

    /// The grapheme boundary nearest window point `point` on whichever row lies under
    /// it at live offset `scroll`, painted or not: row tops are `row × line height −
    /// offset` from the content top, so a point above or below the viewport (a drag
    /// past its edge) lands on the scrolled-away row there, clamped to the first and
    /// last rows. Shapes at most that one row. `None` before the first paint or for a
    /// non-finite point.
    pub(super) fn hit(
        &mut self,
        edit: &EditState,
        point: Point<Pixels>,
        look: &Look,
        text: &WindowTextSystem,
        scroll: Pixels,
    ) -> Option<Hit> {
        use crate::retained::input_lines::RowIndex;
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
            #[expect(clippy::cast_precision_loss, reason = "byte-limited row, exact in f32")]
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
        let local = point.x - origin.x;
        let nearest = nearest_grapheme(&line, source, local);
        let mut under = under_grapheme(&line, source, local, nearest) + range.start;
        if under == range.end
            && let Some(last) = source.len().checked_sub(1)
        {
            let last = ByteOffset(source.floor_char_boundary(last));
            under = editing::grapheme_range(source, last).start.0 + range.start;
        }
        let byte = nearest + range.start;
        Some(Hit {
            byte,
            under,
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
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "finite, non-negative coordinates; `as` saturates past the row count, which callers bound"
    )]
    let start = (f32::from((frame.clip.origin.y - top).max(Pixels::ZERO)) / f32::from(height))
        .floor() as usize;
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "finite, non-negative coordinates; `as` saturates past the row count, which callers bound"
    )]
    let end = (f32::from((frame.clip.bottom() - top).max(Pixels::ZERO)) / f32::from(height)).ceil()
        as usize;
    start..end
}

pub(super) fn row_origin(frame: &Frame, height: Pixels, row: usize) -> Point<Pixels> {
    #[expect(clippy::cast_precision_loss, reason = "byte-limited row, exact in f32")]
    let top = frame.content.origin.y - frame.scroll + height * row as f32;
    let snap = |value: Pixels| px(layout::device(f32::from(value), frame.scale) / frame.scale);
    gpui::point(snap(frame.content.origin.x), snap(top))
}

/// The band `selected` paints over row `range`: from the selection's start, or the row's,
/// to its end, or to the content box's right edge exactly when the selection runs past the
/// row's end, through the line break that ends it or on past a soft wrap. So an empty line
/// whose break is selected shows a full-width band, and a row selected only up to its end,
/// the text's last row or a wrapped row up to its wrap, shows one over its text, as
/// `NSTextView` with `TextKit` 2 draws them (txt-3). `None` when no part of the row is selected.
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
    let right = if selected.end > range.end {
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
    pub(in crate::retained) fn reveal_input_caret(
        &mut self,
        tree: &Tree,
        text: &WindowTextSystem,
        scale: f32,
    ) -> Vec<crate::retained::Slot> {
        let outer = self.focus.caret.take();
        let Some(id) = self.focus.target else {
            return Vec::new();
        };
        let (Some(slot), Some(edit)) = (self.nodes.slot(id), tree.edit_state(id)) else {
            return Vec::new();
        };
        let viewport = self.input_viewport(slot, self.is_row_root(slot), scale);
        let state = self.nodes.get_mut(slot);
        let (crate::retained::nodes::Content::Input(input), Some(scroll)) =
            (&mut state.content, state.scroll.as_deref_mut())
        else {
            return Vec::new();
        };
        let InputState {
            multiline: Some(multiline),
            look,
            still,
            ..
        } = &mut **input
        else {
            return Vec::new();
        };
        let still = *still == Some(edit.revision());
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
                still,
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
        if outer != Some(id) || still {
            return Vec::new();
        }
        let offset = scroll.drawing_offset().y;
        self.a11y_dirty = true;
        self.reveal_rect(
            tree,
            slot,
            crate::retained::focus::RevealRect {
                left: viewport.left,
                top: viewport.top + f64::from(top - offset),
                width: viewport.width,
                height: f64::from(line_height),
            },
        )
    }

    /// Refresh native edits before Taffy can reuse a multiline leaf's height cache.
    pub(crate) fn consume_input_damage(&mut self, tree: &mut Tree, window: &Window) {
        for id in &self.inputs.multiline {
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
    pub(in crate::retained) fn seed_input(&mut self, tree: &Tree, slot: crate::retained::Slot) {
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

    pub(in crate::retained) fn sync_multiline(&mut self, tree: &Tree, window: &Window) {
        self.inputs.retain_realized(&self.nodes);
        for id in &self.inputs.multiline {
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
