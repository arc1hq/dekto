//! A node's decoration quads: its background before its content and its border after,
//! scroll indicator bars, and the text-field focus ring around a field box.

use super::{ClipId, ClippedQuad, Scratch, Traversal, Visit};
use crate::{
    retained::{
        nodes::{Decoration, Nodes, Slot},
        scroll,
    },
    system_colors::SystemColors,
};
use dekto_core::{SystemColor, Tree};
use gpui::{BorderStyle, Bounds, Corners, Edges, PaintQuad, Pixels, px, quad};

/// How far the text-field focus ring reaches outside the field box's border box (TI-1).
/// `AppKit` draws the ring from 3 pt outside a field's frame to 0.5 pt inside it, and its
/// bezel line from 1 pt outside the frame to the frame; a Dekto field box's border box
/// is that bezel line's outer edge, so the ring starts 2 pt outside it.
const FIELD_RING_OUTSET: f32 = 2.0;

/// How far the text-field focus ring reaches inside the field box's border box: over
/// the 1 pt bezel line and 0.5 pt beyond it, as the `AppKit` ring tints its bezel line.
const FIELD_RING_INSET: f32 = 1.5;

/// How much larger the text-field focus ring's outer corner radius is than the field
/// box's (CB-FIX-4). Measured, not derived: `AppKit`'s text-field bezel matches a
/// 6.375 pt circular corner and its ring's outer edge a 9.125 pt one (CUA-4 captures
/// of `NSTextField`, `NSSearchField` and `NSComboBox`, all three alike), so the ring is
/// 0.75 pt rounder than a concentric corner 2 pt out would be. `AppKit` has one
/// text-field bezel radius, so whether its ring keeps this offset at other radii is
/// unknown; the offset is the simplest rule that reproduces the one measured pair.
const FIELD_RING_RADIUS_OUTSET: f32 = 2.75;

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
fn strokes(decoration: &Decoration) -> bool {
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

/// The box whose border box the text-field focus ring surrounds this frame: `None`
/// unless the focus target is a single-line text field (`focus::is_text_field`) showing its
/// focus style, and declares no focus style of its own, which is then its indicator, as for
/// Slider and Stepper. `AppKit` draws no ring around a text view. The box is the field's own
/// when it paints a border (any side wider than zero in a visible colour) or a fill;
/// otherwise its parent's when that paints a border, the bezel a `SearchField` or a
/// `ComboBox` draws around a borderless input and its glyphs or chevron; otherwise its
/// own again. Two slot reads a frame, and nothing at all without a focused field.
pub(super) fn field_ring(
    nodes: &Nodes,
    tree: &Tree,
    focus: &super::super::focus::Focus,
) -> Option<Slot> {
    let id = focus
        .target
        .filter(|&id| focus.text_field && focus.shows_ring_on(id))?;
    let Some(dekto_core::NodeKind::Element(dekto_core::Kind::TextInput(input))) =
        tree.get(id).map(dekto_core::NodeRef::kind)
    else {
        unreachable!("a text field is a live TextInput");
    };
    if input.multiline.is_some() || !input.props.focus_style.is_empty() {
        return None;
    }
    // A live focus target can lack derived state: the outline headless fixture's row
    // input has none when it paints. Nothing paints such a node, so there is no box.
    let slot = nodes.slot(id)?;
    let field = nodes.get(slot);
    let paints_border = |decoration: &Decoration| {
        strokes(decoration)
            && decoration
                .border_color
                .is_some_and(|color| !color.is_transparent())
    };
    let paints_fill = |decoration: &Decoration| {
        decoration
            .background
            .is_some_and(|color| !color.is_transparent())
    };
    if paints_border(&field.decoration) || paints_fill(&field.decoration) {
        return Some(slot);
    }
    Some(
        field
            .parent
            .filter(|&parent| paints_border(&nodes.get(parent).decoration))
            .unwrap_or(slot),
    )
}

/// Defers the text-field focus ring around a box painted at `bounds` with
/// `decoration`, to pop after the box's content and border: from `FIELD_RING_OUTSET`
/// outside its border box to `FIELD_RING_INSET` inside, each outer corner the box's
/// radius there plus `FIELD_RING_RADIUS_OUTSET`, clamped to half the ring's shorter side as
/// the box's own are, in the platform's keyboard focus colour. Out of line, as only
/// the one ringed box per frame reaches it.
#[cold]
#[inline(never)]
pub(super) fn record_field_ring(
    traversal: &Traversal<'_>,
    scratch: &mut Scratch,
    stack: &mut Vec<Visit>,
    decoration: &Decoration,
    bounds: Bounds<Pixels>,
    opacity: f32,
    clip: Option<ClipId>,
) {
    let color = traversal.selection_colors.stepper.ring.opacity(opacity);
    let mut clear = color;
    clear.a = 0.0;
    let ring_bounds = bounds.dilate(px(FIELD_RING_OUTSET));
    // A pill-shaped box would otherwise ask for more than half the ring's height;
    // `Window::paint_quad` hands radii to the shader unclamped.
    let outset = px(FIELD_RING_RADIUS_OUTSET);
    let inner = radii(decoration, bounds);
    let outer = Corners {
        top_left: inner.top_left + outset,
        top_right: inner.top_right + outset,
        bottom_right: inner.bottom_right + outset,
        bottom_left: inner.bottom_left + outset,
    };
    let ring = quad(
        ring_bounds,
        outer.clamp_radii_for_quad_size(ring_bounds.size),
        clear,
        Edges::all(px(FIELD_RING_OUTSET + FIELD_RING_INSET)),
        color,
        BorderStyle::default(),
    );
    stack.push(scratch.defer(ClippedQuad { quad: ring, clip }));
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
