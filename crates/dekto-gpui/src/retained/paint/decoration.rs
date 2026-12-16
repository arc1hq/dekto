//! A node's decoration quads: its background before its content and its border after, and
//! scroll indicator bars.

use super::{ClipId, ClippedQuad, Scratch, Visit};
use crate::{
    retained::{nodes::Decoration, scroll},
    system_colors::SystemColors,
};
use dekto_core::SystemColor;
use gpui::{BorderStyle, Bounds, Corners, Edges, PaintQuad, Pixels, px, quad};

#[inline]
pub(super) fn background(
    decoration: &Decoration,
    bounds: Bounds<Pixels>,
    opacity: f32,
) -> Option<PaintQuad> {
    let color = decoration
        .background
        .filter(|color| !color.is_transparent())?;
    let mut clear = color;
    clear.a = 0.0;
    // GPUI's div stamps its border style on the fill quad too; the oracle compares it.
    Some(quad(
        bounds,
        radii(decoration, bounds),
        color.opacity(opacity),
        Edges::default(),
        clear.opacity(opacity),
        decoration.border_style,
    ))
}

#[inline]
fn border(decoration: &Decoration, bounds: Bounds<Pixels>, opacity: f32) -> Option<PaintQuad> {
    let color = decoration
        .border_color
        .filter(|color| !color.is_transparent())?;
    if !strokes(decoration) {
        return None;
    }
    let mut clear = color;
    clear.a = 0.0;
    Some(quad(
        bounds,
        radii(decoration, bounds),
        clear.opacity(opacity),
        decoration.border_widths,
        color.opacity(opacity),
        decoration.border_style,
    ))
}

/// Whether any side of the border is wider than zero.
#[inline]
pub(super) fn strokes(decoration: &Decoration) -> bool {
    decoration.border_widths.any(|width| *width > Pixels::ZERO)
}

/// A scroll indicator bar, which its visibility and its ancestors fade to `opacity`. It is
/// `secondaryLabelColor`, as `AppKit` fills an overlay scroller's knob: dark in Light and
/// light in Dark (hue-5b).
#[inline]
pub(super) fn indicator(bounds: Bounds<Pixels>, system: &SystemColors, opacity: f32) -> PaintQuad {
    let color = system.get(SystemColor::SecondaryLabel);
    let mut clear = color;
    clear.a = 0.0;
    quad(
        bounds,
        Corners::all(px(scroll::INDICATOR_THICKNESS / 2.0)),
        color.opacity(opacity),
        Edges::default(),
        clear,
        BorderStyle::default(),
    )
}

#[inline]
pub(super) fn radii(decoration: &Decoration, bounds: Bounds<Pixels>) -> Corners<Pixels> {
    decoration
        .corner_radii
        .clamp_radii_for_quad_size(bounds.size)
}

/// An image's corners inside its box's border: each corner's declared radius less the
/// wider of the two sides that meet there, at least zero.
#[inline]
pub(super) fn image_radii(decoration: &Decoration) -> Corners<Pixels> {
    let radii = decoration.corner_radii;
    let widths = decoration.border_widths;
    let inner = |radius: Pixels, first: Pixels, second: Pixels| {
        (radius - first.max(second)).max(Pixels::ZERO)
    };
    Corners {
        top_left: inner(radii.top_left, widths.top, widths.left),
        top_right: inner(radii.top_right, widths.top, widths.right),
        bottom_right: inner(radii.bottom_right, widths.bottom, widths.right),
        bottom_left: inner(radii.bottom_left, widths.bottom, widths.left),
    }
}

/// Queues a node's background now and its border after its content, so an image or
/// children paint between them.
#[inline]
pub(super) fn record_decoration(
    scratch: &mut Scratch,
    stack: &mut Vec<Visit>,
    decoration: &Decoration,
    bounds: Bounds<Pixels>,
    opacity: f32,
    clip: Option<ClipId>,
) {
    if let Some(background) = background(decoration, bounds, opacity) {
        scratch.quad(ClippedQuad {
            quad: background,
            clip,
        });
    }
    if let Some(border) = border(decoration, bounds, opacity) {
        stack.push(scratch.defer(ClippedQuad { quad: border, clip }));
    }
}
