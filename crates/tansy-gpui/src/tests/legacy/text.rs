//! The element renderer's paragraph leaf: GPUI's `StyledText` measure, paint and hit
//! test (crates/gpui/src/elements/text.rs:601-760, :786-865 at the pinned revision),
//! without its measurement cache.
//!
//! That cache answers a probe with no wrap width (min- or max-content) from whatever size
//! the paragraph was measured at last, at any width (text.rs:662-669). The answer then
//! depends on which probes Taffy happened to make earlier in the frame: after a probe at a
//! known 0pt width, a max-content probe reads a paragraph 0pt wide, narrower than its
//! min-content width, which is its unwrapped line (protocol.md, "A Text's min-content
//! width"). Every probe here shapes the paragraph at its own wrap width, so the oracle
//! measures what GPUI's text element measures on a cold cache. Workarounds §11 records it.
use gpui::{
    App, AvailableSpace, Bounds, Element, ElementId, GlobalElementId, InspectorElementId, LayoutId,
    Pixels, Point, SharedString, Size, TextRun, WhiteSpace, Window, WrappedLine,
};
use std::{cell::RefCell, rc::Rc};

/// A paragraph's shaped text, laid out as GPUI's `StyledText` lays it out.
pub(in crate::tests) struct Paragraph {
    text: SharedString,
    runs: Vec<TextRun>,
    layout: Layout,
}

impl Paragraph {
    pub(super) fn new(text: SharedString, runs: Vec<TextRun>) -> Self {
        Self {
            text,
            runs,
            layout: Layout::default(),
        }
    }

    pub(super) fn layout(&self) -> &Layout {
        &self.layout
    }
}

/// The lines of the paragraph's last measure and the bounds it was placed at, shared with
/// the oracle and the press hit test as `StyledText`'s `TextLayout` is.
#[derive(Clone, Default)]
pub(in crate::tests) struct Layout(Rc<RefCell<Option<Shaped>>>);

struct Shaped {
    lines: Vec<WrappedLine>,
    line_height: Pixels,
    bounds: Option<Bounds<Pixels>>,
}

impl Layout {
    fn read<R>(&self, read: impl FnOnce(&Shaped) -> R) -> R {
        let shaped = self.0.borrow();
        read(shaped.as_ref().expect("the paragraph was measured"))
    }

    /// The bounds the paragraph was painted at.
    pub(in crate::tests) fn bounds(&self) -> Bounds<Pixels> {
        self.read(|shaped| shaped.bounds.expect("the paragraph was placed"))
    }

    pub(in crate::tests) fn line_height(&self) -> Pixels {
        self.read(|shaped| shaped.line_height)
    }

    /// Reads the painted lines in source order.
    pub(in crate::tests) fn with_lines<R>(&self, read: impl FnOnce(&[WrappedLine]) -> R) -> R {
        self.read(|shaped| read(&shaped.lines))
    }

    /// The byte index at `position`, as `TextLayout::index_for_position` finds it.
    pub(super) fn index_for_position(&self, position: Point<Pixels>) -> Result<usize, usize> {
        self.read(|shaped| {
            let bounds = shaped.bounds.expect("the paragraph was placed");
            if position.y < bounds.top() {
                return Err(0);
            }
            let mut line_origin = bounds.origin;
            let mut line_start = 0;
            for line in &shaped.lines {
                let line_bottom = line_origin.y + line.size(shaped.line_height).height;
                if position.y > line_bottom {
                    line_origin.y = line_bottom;
                    line_start += line.len() + 1;
                } else {
                    return line
                        .index_for_position(position - line_origin, shaped.line_height)
                        .map(|index| line_start + index)
                        .map_err(|index| line_start + index);
                }
            }
            Err(line_start.saturating_sub(1))
        })
    }
}

impl Element for Paragraph {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        _: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let text_style = window.text_style();
        // `legacy::text` declares no truncation, which `StyledText` measures separately.
        debug_assert!(text_style.text_overflow.is_none());
        let font_size = text_style.font_size.to_pixels(window.rem_size());
        let line_height = window.pixel_snap(
            text_style
                .line_height
                .to_pixels(font_size.into(), window.rem_size()),
        );
        let wraps = text_style.white_space == WhiteSpace::Normal;
        let line_clamp = text_style.line_clamp;
        let text = self.text.clone();
        let runs = self.runs.clone();
        let layout = self.layout.clone();
        let id = window.request_measured_layout(
            gpui::Style::default(),
            move |known, available, window, _| {
                let wrap_width = if wraps {
                    known.width.or(match available.width {
                        AvailableSpace::Definite(width) => Some(width),
                        AvailableSpace::MinContent | AvailableSpace::MaxContent => None,
                    })
                } else {
                    None
                };
                // GPUI logs a shaping failure and lays the paragraph out empty.
                let lines: Vec<WrappedLine> = window
                    .text_system()
                    .shape_text(text.clone(), font_size, &runs, wrap_width, line_clamp)
                    .map(IntoIterator::into_iter)
                    .map(Iterator::collect)
                    .unwrap_or_default();
                let mut size = Size::<Pixels>::default();
                for line in &lines {
                    let line_size = line.size(line_height);
                    size.height += line_size.height;
                    size.width = size.width.max(line_size.width).ceil();
                }
                layout.0.replace(Some(Shaped {
                    lines,
                    line_height,
                    bounds: None,
                }));
                size
            },
        );
        (id, ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        (): &mut Self::RequestLayoutState,
        _: &mut Window,
        _: &mut App,
    ) {
        self.layout
            .0
            .borrow_mut()
            .as_mut()
            .expect("the paragraph was measured")
            .bounds = Some(bounds);
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        (): &mut Self::RequestLayoutState,
        (): &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let align = window.text_style().text_align;
        let shaped = self.layout.0.borrow();
        let shaped = shaped.as_ref().expect("the paragraph was measured");
        let bounds = shaped.bounds.expect("the paragraph was placed");
        let mut origin = bounds.origin;
        for line in &shaped.lines {
            // GPUI's text element logs and skips lines it cannot paint.
            let _ =
                line.paint_background(origin, shaped.line_height, align, Some(bounds), window, cx);
            let _ = line.paint(origin, shaped.line_height, align, Some(bounds), window, cx);
            origin.y += line.size(shaped.line_height).height;
        }
    }
}
