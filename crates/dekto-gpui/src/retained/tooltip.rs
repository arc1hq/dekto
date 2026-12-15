//! The native tooltip box: one shaping per showing, placement through the popover
//! arithmetic, and the last thing the frame draws.
//!
//! GPUI keeps shaped layouts for two frames only, so the shown tooltip holds its own
//! lines, keyed by owner, text allocation, display scale and palette. Frames that keep
//! the same tooltip shown reuse them and allocate nothing. The box records no hit
//! region, takes no focus and is not a node: a pointer that reaches it hovers what is
//! below. Its colours follow the window's appearance, which the renderer records
//! outside paint.
use super::{Counters, Renderer, layout, popover};
use dekto_core::{NodeId, PopoverAlign, PopoverSide, Tree};
use gpui::{
    App, BorderStyle, Bounds, ContentMask, Corners, Edges, Font, Hsla, Pixels, Point, SharedString,
    Size, TextAlign, TextRun, Window, WindowAppearance, WindowTextSystem, WrappedLine, hsla, point,
    px, quad, size,
};

/// Lines wrap at this logical width.
const WRAP_WIDTH: Pixels = px(300.0);

/// At most this many rows are drawn, counting hard and wrapped lines.
const MAX_ROWS: usize = 20;

/// `NSFont.toolTipsFont(ofSize: 0)`, the `AppKit` tooltip font: 11 pt on macOS 26.5.
/// desk-1 measured a real `NSToolTip` box at 165×19 pt on screen (2x) for a string Dekto
/// drew 180×23 pt in 12 pt.
const FONT_POINTS: f32 = 11.0;

const FONT_SIZE: Pixels = px(FONT_POINTS);

/// The protocol's default line height factor at the tooltip's font size.
const LINE_HEIGHT: f32 = FONT_POINTS * crate::style::DEFAULT_LINE_HEIGHT;

const PADDING_X: f32 = 8.0;

/// With an 11 pt line (13 pt on whole device pixels at 1x and 2x) this makes a one-line
/// box 19 pt tall, as desk-1 measured the `NSToolTip`, rim included.
const PADDING_Y: f32 = 3.0;

/// Gap below the frozen pointer point, so the box clears the arrow cursor.
const OFFSET: Pixels = px(18.0);

const BORDER: Pixels = px(1.0);

const RADIUS: Pixels = px(4.0);

/// The Light `NSToolTip` fill: desk-1 measured 233 on screen beside a real tooltip
/// (macOS 26.5, 2x), opaque, the same in a capture of the tooltip window alone.
const BACKGROUND: Hsla = hsla(0.0, 0.0, 233.0 / 255.0, 1.0);

/// 191: desk-1 measured the same 191 rim line on a real Light `NSToolTip`.
const BORDER_COLOUR: Hsla = hsla(0.0, 0.0, 0.75, 1.0);

/// The ink a real Light `NSToolTip` draws on screen: desk-3 found its glyph stems flat at
/// exactly 70 on the 233 fill (682 pixels at 2x, macOS 26.5), where black at 216/255
/// (`toolTipTextColor` under `aqua`, look-2's headless probe) gave Dekto 36, so `NSToolTip`
/// does not draw with that colour. Opaque rather than black at about 178/255: the fill
/// is always opaque, so both composite alike, and the opaque value lands on 70 without
/// alpha rounding. WCAG contrast 7.8:1 on the fill.
const TEXT_COLOUR: Hsla = hsla(0.0, 0.0, 70.0 / 255.0, 1.0);

/// DARK-1's offscreen probe: an `NSVisualEffectView` of the `.toolTip` material under
/// `darkAqua`, blended within a window over the Dark window colour 30, draws 39 (the
/// proxy Popover's Dark panel takes from the `.popover` material, which the same probe
/// reads as 36). The probe draws no border.
const DARK_BACKGROUND: Hsla = hsla(0.0, 0.0, 39.0 / 255.0, 1.0);

/// `NSColor.separatorColor` under `darkAqua`, white at 25/255: the package's Dark
/// separator, since the probe shows no measured border.
const DARK_BORDER_COLOUR: Hsla = hsla(0.0, 0.0, 1.0, 25.0 / 255.0);

/// The ink a real Dark `NSToolTip` draws on screen: desk-4 found its glyph stems flat at
/// exactly 233 (1,067 pixels at 2x, macOS 26.5), where white at 216/255
/// (`toolTipTextColor` under `darkAqua`, the Dark `labelColor`) gave Dekto 222 on the 39
/// fill. Opaque, as the Light ink is: the fill is always opaque, so both composite alike,
/// and the opaque value lands on 233 without alpha rounding. WCAG contrast 12.3:1 on the
/// fill.
const DARK_TEXT_COLOUR: Hsla = hsla(0.0, 0.0, 233.0 / 255.0, 1.0);

/// Which measured colours the tooltip draws in: the window's appearance, recorded on
/// the appearance lane outside render, layout and paint.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Palette {
    /// Light and Vibrant Light, and a renderer whose surface has not yet read its
    /// window's appearance.
    Light,
    /// Dark and Vibrant Dark.
    Dark,
}

impl super::SelectionLook {
    /// A new renderer's look, before its surface reads the window: the fallback
    /// selection colours, the Light scheme, a focused surface and the Light tooltip.
    pub(super) const INITIAL: Self = Self {
        colors: crate::selection_colors::SelectionColors::FALLBACK,
        scheme: dekto_core::ColorScheme::Light,
        surface_focused: true,
        tooltip: Palette::Light,
    };
}

/// The box fill, its 1 pt border and the text ink of one palette.
#[derive(Clone, Copy)]
struct Colors {
    background: Hsla,
    border: Hsla,
    text: Hsla,
}

impl Palette {
    /// The palette of `appearance`, split as the selection colours split it.
    fn of(appearance: WindowAppearance) -> Self {
        match appearance {
            WindowAppearance::Dark | WindowAppearance::VibrantDark => Self::Dark,
            WindowAppearance::Light | WindowAppearance::VibrantLight => Self::Light,
        }
    }

    const fn colors(self) -> Colors {
        match self {
            Self::Light => Colors {
                background: BACKGROUND,
                border: BORDER_COLOUR,
                text: TEXT_COLOUR,
            },
            Self::Dark => Colors {
                background: DARK_BACKGROUND,
                border: DARK_BORDER_COLOUR,
                text: DARK_TEXT_COLOUR,
            },
        }
    }
}

/// What a shaping was made from. The text is identified by its allocation; a text
/// change while shown also marks the memo stale, because a freed allocation can be
/// reused at the same address. A changed key or stale mark checks content before
/// deciding whether to reshape; a changed owner, scale or palette always reshapes,
/// because the lines carry the palette's ink.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Key {
    owner: NodeId,
    address: usize,
    length: usize,
    scale_bits: u32,
    palette: Palette,
}

/// One shaping of a shown tooltip's drawn copy.
pub(super) struct Shaped {
    key: Key,
    /// Full bounded declaration, so an accessibility-only replacement can reuse
    /// shaping even when the allocation changes.
    content: Box<str>,
    /// Empty exactly when shaping failed; nothing is drawn then, and the failure is
    /// not retried while the same tooltip stays shown.
    lines: Vec<WrappedLine>,
    /// Text extent in logical points, at most [`MAX_ROWS`] rows tall.
    text: Size<Pixels>,
    line_height: Pixels,
    /// The renderer frame that last drew this shaping.
    #[cfg(test)]
    drawn_in: Option<u64>,
}

impl Shaped {
    /// Keeps the lines that start within the first [`MAX_ROWS`] rows and measures them.
    /// GPUI accumulates the wrap clamp across hard lines; this also counts the
    /// hard rows themselves toward the drawn height limit.
    fn new(key: Key, content: &str, lines: Option<Vec<WrappedLine>>, line_height: Pixels) -> Self {
        let mut lines = lines.unwrap_or_default();
        let mut rows = 0;
        let mut kept = 0;
        let mut width = Pixels::ZERO;
        for line in &lines {
            if rows >= MAX_ROWS {
                break;
            }
            rows += line.wrap_boundaries().len() + 1;
            kept += 1;
            width = width.max(line.width());
        }
        lines.truncate(kept);
        Self {
            key,
            content: content.into(),
            lines,
            text: size(width, line_height * rows.min(MAX_ROWS)),
            line_height,
            #[cfg(test)]
            drawn_in: None,
        }
    }
}

/// The drawn copy: everything before the 20th `\n`, so a string of thousands of
/// newlines never makes shaping walk thousands of hard lines. Accessibility publishes
/// the full text.
fn drawn_copy(text: &str) -> &str {
    text.match_indices('\n')
        .nth(MAX_ROWS - 1)
        .map_or(text, |(end, _)| text.get(..end).unwrap_or(text))
}

/// The tooltip text of `owner`. A shown owner always has one: removing it resolves
/// ownership again in the same commit and hides the box.
fn text_of(tree: &Tree, owner: NodeId) -> Option<&str> {
    let declaration = super::props(tree.get(owner)?)?.accessibility.as_deref()?;
    declaration
        .tooltip
        .as_ref()
        .map(dekto_core::AccessibilityText::as_str)
}

fn shape(
    key: Key,
    content: &str,
    scale: f32,
    text: &WindowTextSystem,
    counters: &mut Counters,
) -> Shaped {
    counters.shapes += 1;
    let drawn = drawn_copy(content);
    let runs = [TextRun {
        len: drawn.len(),
        color: key.palette.colors().text,
        font: Font::default(),
        ..TextRun::default()
    }];
    let lines = text
        .shape_text(
            SharedString::from(drawn.to_owned()),
            FONT_SIZE,
            &runs,
            Some(WRAP_WIDTH),
            Some(MAX_ROWS),
        )
        .ok()
        .map(|lines| lines.into_iter().collect());
    Shaped::new(
        key,
        content,
        lines,
        px(layout::device(LINE_HEIGHT, scale) / scale),
    )
}

/// Rounds a logical length up to whole device pixels.
fn ceil_device(length: Pixels, scale: f32) -> Pixels {
    px((f32::from(length) * scale).ceil() / scale)
}

/// Rounds a logical coordinate to the nearest device pixel.
fn round_device(coordinate: Pixels, scale: f32) -> Pixels {
    px((f32::from(coordinate) * scale).round() / scale)
}

/// The box for text of extent `text` shown from the frozen pointer `anchor` in
/// `window`: padded, clamped to the window, placed below the point (start-aligned,
/// 18 pt away) by the popover arithmetic, and rounded to device pixels.
pub(super) fn layout_box(
    text: Size<Pixels>,
    anchor: Point<Pixels>,
    window: Bounds<Pixels>,
    scale: f32,
) -> Bounds<Pixels> {
    let extent = size(
        ceil_device(text.width + px(2.0 * PADDING_X), scale).min(window.size.width),
        ceil_device(text.height + px(2.0 * PADDING_Y), scale).min(window.size.height),
    );
    let placed = popover::place(
        popover::Preferred {
            side: PopoverSide::Bottom,
            align: PopoverAlign::Start,
            offset: OFFSET,
        },
        Bounds {
            origin: anchor,
            size: Size::default(),
        },
        extent,
        window,
    );
    Bounds {
        origin: point(
            round_device(placed.origin.x, scale),
            round_device(placed.origin.y, scale),
        ),
        size: extent,
    }
}

/// Paints `shaped` from `origin`, clipped to the box `mask` within the window mask.
fn paint_lines(
    shaped: &Shaped,
    origin: Point<Pixels>,
    mask: Bounds<Pixels>,
    window: &mut Window,
    cx: &mut App,
) {
    window.with_content_mask(Some(ContentMask { bounds: mask }), |window| {
        let mut origin = origin;
        for line in &shaped.lines {
            // GPUI's text element logs and skips lines whose glyphs cannot be
            // rasterized; a tooltip does the same.
            let _ = line.paint(
                origin,
                shaped.line_height,
                TextAlign::Left,
                None,
                window,
                cx,
            );
            origin.y += line.size(shaped.line_height).height;
        }
    });
}

impl Renderer {
    /// Records the palette of the window's `appearance`. Called only outside render,
    /// layout and paint, beside the selection colours. True when it changed, so a frame
    /// must redraw; a shown tooltip then reshapes once in the new ink.
    pub(crate) fn set_tooltip_appearance(&mut self, appearance: WindowAppearance) -> bool {
        let palette = Palette::of(appearance);
        let changed = self.selection_look.tooltip != palette;
        self.selection_look.tooltip = palette;
        changed
    }

    /// Draws the shown tooltip's box and lines. Called after the frame's recorded ops
    /// are emitted, once `rehover` has settled ownership, so the box is drawn after
    /// every root child and layer. It is deliberately not a paint op: an op variant,
    /// even plain data, made every text-repainting frame without a tooltip about 11%
    /// slower, and an op holding the lines gave every op drop glue. A frame with no
    /// tooltip state costs one `Option` test.
    #[inline]
    pub(super) fn paint_tooltip(
        &mut self,
        tree: &Tree,
        window_bounds: Bounds<Pixels>,
        text: &WindowTextSystem,
        window: &mut Window,
        cx: &mut App,
    ) {
        if self.tooltip.is_some() {
            self.paint_tooltip_state(tree, window_bounds, text, window, cx);
        }
    }

    // Out of line: a frame with no tooltip state carries only the wrapper's test.
    #[inline(never)]
    fn paint_tooltip_state(
        &mut self,
        tree: &Tree,
        window_bounds: Bounds<Pixels>,
        text: &WindowTextSystem,
        window: &mut Window,
        cx: &mut App,
    ) {
        let scale = window.scale_factor();
        let palette = self.selection_look.tooltip;
        let Some(tooltip) = self.tooltip.as_deref_mut() else {
            return;
        };
        let Some(shown) = tooltip.shown_mut() else {
            return;
        };
        let owner = shown.owner;
        let Some(content) = text_of(tree, owner) else {
            debug_assert!(false, "a shown tooltip owner has tooltip text");
            return;
        };
        let key = Key {
            owner,
            address: content.as_ptr().addr(),
            length: content.len(),
            scale_bits: scale.to_bits(),
            palette,
        };
        // Compare content only after a commit replaced the declaration or marked
        // it stale. Updating the key keeps unchanged frames at O(1); the comparison
        // is bounded by the protocol's 4096-byte tooltip limit.
        let reusable = shown.shaped.as_deref().is_some_and(|shaped| {
            shaped.key.owner == key.owner
                && shaped.key.scale_bits == key.scale_bits
                && shaped.key.palette == key.palette
                && ((!*shown.stale_shape && shaped.key == key)
                    || shaped.content.as_ref() == content)
        });
        *shown.stale_shape = false;
        let shaped: &mut Shaped = match shown.shaped {
            Some(shaped) if reusable => {
                shaped.key = key;
                shaped
            }
            slot => slot.insert(Box::new(shape(
                key,
                content,
                scale,
                text,
                &mut self.counters,
            ))),
        };
        if shaped.lines.is_empty() {
            return;
        }
        let bounds = layout_box(shaped.text, shown.point, window_bounds, scale);
        if bounds.size.width <= Pixels::ZERO || bounds.size.height <= Pixels::ZERO {
            return;
        }
        let colors = palette.colors();
        // The window's content mask only, never a node clip, and no hit region.
        window.paint_quad(quad(
            bounds,
            Corners::all(RADIUS),
            colors.background,
            Edges::all(BORDER),
            colors.border,
            BorderStyle::Solid,
        ));
        paint_lines(
            shaped,
            bounds.origin + point(px(PADDING_X), px(PADDING_Y)),
            bounds,
            window,
            cx,
        );
        #[cfg(test)]
        {
            shaped.drawn_in = Some(self.frame);
        }
    }

    /// Whether the latest frame drew the tooltip, which it does after everything else.
    #[cfg(test)]
    pub(crate) fn tooltip_drawn_last(&self) -> bool {
        self.tooltip
            .as_deref()
            .and_then(super::interaction::Tooltip::shown_shape)
            .is_some_and(|shaped| shaped.drawn_in == Some(self.frame))
    }
}

/// The quad the box paints, for tests that find it in the scene.
#[cfg(test)]
pub(super) fn painted(quad: &gpui::Quad) -> bool {
    quad.background.as_solid() == Some(BACKGROUND)
        && quad.border_color == BORDER_COLOUR
        && quad.corner_radii.top_left > gpui::ScaledPixels(0.0)
}

#[cfg(test)]
#[path = "../tests/tooltip_paint.rs"]
mod tests;
