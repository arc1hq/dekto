//! Paragraph state: flattened runs, a memo of GPUI shaping results, painting through
//! GPUI's own `WrappedLine::paint`, and press-target lookup by character position.
//!
//! GPUI keeps shaped layouts for two frames only (`LineLayoutCache::finish_frame`), so
//! the renderer holds the `WrappedLine`s it painted. An unchanged paragraph is never
//! shaped again; a changed one is shaped once per distinct wrap width it is measured at.
use super::{Counters, layout};
use crate::{
    overlay::{self, Activity},
    paragraph, style,
};
use gpui::{
    App, Bounds, Pixels, Point, SharedString, TextAlign, TextRun, Window, WindowTextSystem,
    WrappedLine, WrappedLineLayout, px,
};
use std::{ops::Range, rc::Rc, sync::Arc};
use taffy::AvailableSpace;
use tansy_core::{Kind, NodeId, NodeKind, NodeRef};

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
            any: press || self.context_menu.is_some() || !self.hover.nodes.is_empty(),
        }
    }
}

/// What `Targets` can resolve, cached beside them: paint asks every paragraph each
/// frame, and reading these flags touches no `Targets` cache line.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Interest {
    press: bool,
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

    fn index(&self, bounds: Bounds<Pixels>, position: Point<Pixels>) -> Option<usize> {
        if position.y < bounds.top() {
            return None;
        }
        let mut line_origin = bounds.origin;
        let mut line_start = 0;
        for line in &self.lines {
            let line_bottom = line_origin.y + line.size(self.line_height).height;
            if position.y > line_bottom {
                line_origin.y = line_bottom;
                line_start += line.len() + 1;
            } else {
                let mut local = position - line_origin;
                // The row choice matches `WrappedLineLayout::index_for_position`.
                // Positions are at or below the line origin, so truncation is a floor.
                #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                let row = (local.y / self.line_height) as usize;
                local.x -= row_shift(line, row, bounds.size.width, self.align);
                return line
                    .index_for_position(local, self.line_height)
                    .ok()
                    .map(|index| line_start + index);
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

/// Which memo entry holds a shaping.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Memo {
    Unwrapped,
    Wrapped,
}

/// One GPUI shaping of the whole paragraph at one wrap width.
struct Shaped {
    wrap_width: Option<Pixels>,
    /// Logical size exactly as GPUI's text element measured it, before device snapping.
    size: gpui::Size<Pixels>,
    lines: Vec<WrappedLine>,
    /// Whether `lines` carry the current run colours (layout is colour-independent).
    colours_current: bool,
    hit: Option<Rc<TextHit>>,
}

impl Shaped {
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
    /// Always `targets.interest()`.
    interest: Interest,
    metrics: Metrics,
    align: TextAlign,
    /// Max-content shaping, also reused for every width it fits in.
    unwrapped: Option<Shaped>,
    /// The most recent shaping at a definite wrap width.
    wrapped: Option<Shaped>,
    #[cfg(test)]
    pub(super) painted: Option<PaintedLines>,
}

/// What the last paint drew, for comparing against the element renderer in tests.
#[cfg(test)]
#[derive(Clone)]
pub(crate) struct PaintedLines {
    pub(crate) bounds: Bounds<Pixels>,
    pub(crate) line_height: Pixels,
    pub(crate) lines: Vec<Arc<WrappedLineLayout>>,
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
            | Kind::Slider(_),
        ) => {
            unreachable!("paragraph state belongs to a Text node")
        }
    }
}

impl ParagraphState {
    /// Visible flattened text, already maintained by paragraph rebuilds.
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
            unwrapped: None,
            wrapped: None,
            #[cfg(test)]
            painted: None,
        }
    }

    /// Re-reads the paragraph rooted at `node`, drawing the root and its spans with the
    /// effective styles of their `activity`, and reports the strongest consequence.
    pub(super) fn rebuild(
        &mut self,
        node: NodeRef<'_>,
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
        let built = paragraph::styled(node, activity);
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
        let shaping_changed = built.content != self.content.as_ref()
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
            self.unwrapped = None;
            self.wrapped = None;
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
        self.align = align;
        if *self.targets != targets {
            self.interest = targets.interest();
            self.targets = Rc::new(targets);
        }
        debug_assert_eq!(self.interest, self.targets.interest());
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
        let line_height = self.metrics.snapped_line_height(scale);
        let align = self.align;
        let targets = self.targets.clone();
        let shaped = self.entry(which);
        shaped
            .hit
            .get_or_insert_with(|| {
                Rc::new(TextHit {
                    lines: shaped.lines.iter().map(|line| Arc::clone(line)).collect(),
                    line_height,
                    align,
                    targets,
                })
            })
            .clone()
    }

    /// Drops every shaping, for a change of display scale.
    pub(super) fn forget_shapes(&mut self) {
        self.unwrapped = None;
        self.wrapped = None;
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
                (shaped.wrap_width, shaped.size)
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
            });
        }
        let shaped = self.entry(which);
        let mut origin = bounds.origin;
        for line in &shaped.lines {
            // GPUI's text element logs and skips lines whose glyphs cannot be rasterized.
            let _ = line.paint(origin, line_height, align, Some(bounds), window, cx);
            origin.y += line.size(line_height).height;
        }
    }

    /// The memoised shaping for `wrap_width`, shaping once on a miss. Unwrapped lines
    /// answer every width they fit in: GPUI wraps only past the wrap width, so shaping
    /// again at that width would produce the same lines and size.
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
                if self
                    .unwrapped
                    .as_ref()
                    .is_some_and(|shaped| shaped.fits(width))
                {
                    Some(Memo::Unwrapped)
                } else {
                    self.wrapped
                        .as_ref()
                        .is_some_and(|shaped| shaped.wrap_width == Some(width))
                        .then_some(Memo::Wrapped)
                }
            }
        };
        if let Some(memo) = hit {
            return memo;
        }
        let shaped = self.shape(wrap_width, text, scale, counters);
        if wrap_width.is_some() {
            self.wrapped = Some(shaped);
            Memo::Wrapped
        } else {
            self.unwrapped = Some(shaped);
            Memo::Unwrapped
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

    fn shape(
        &self,
        wrap_width: Option<Pixels>,
        text: &WindowTextSystem,
        scale: f32,
        counters: &mut Counters,
    ) -> Shaped {
        counters.shapes += 1;
        // GPUI's text element treats a shaping failure as empty text of zero size.
        let lines = text
            .shape_text(
                self.content.clone(),
                self.metrics.font_size,
                &self.runs,
                wrap_width,
                None,
            )
            .map(|lines| lines.into_iter().collect::<Vec<WrappedLine>>())
            .unwrap_or_default();
        let line_height = self.metrics.snapped_line_height(scale);
        let mut size = gpui::Size::<Pixels>::default();
        for line in &lines {
            let line_size = line.size(line_height);
            size.height += line_size.height;
            size.width = size.width.max(line_size.width).ceil();
        }
        Shaped {
            wrap_width,
            size,
            lines,
            colours_current: true,
            hit: None,
        }
    }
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
