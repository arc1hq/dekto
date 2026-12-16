//! A node's drop shadow: recorded before its background, emitted outside any quad-run
//! layer. GPUI draws a scene's shadows before its quads of the same order
//! (`PrimitiveKind` lists `Shadow` first), so a shadow inside a run's layer would draw
//! under every quad of that run, the cards before it included; as its own op it ends
//! the run and takes an order above everything it overlaps, as a `div`'s does. A slider's
//! thumb, which is no node, has an op of its own for the same reason.
use super::{ClipId, Clips, PaintOp, Scratch, decoration::radii};
use crate::retained::{
    nodes::{Nodes, Slot},
    slider,
};
use gpui::{Bounds, ContentMask, Pixels, Window};

/// Queues `slot`'s shadow under the box painted at `bounds`, with the ancestors'
/// `opacity` and the clip in effect at the node: its own overflow does not clip it.
/// Out of line, as only shadowed nodes reach it from the paint loop.
#[inline(never)]
pub(super) fn record_shadow(
    scratch: &mut Scratch,
    slot: Slot,
    bounds: Bounds<Pixels>,
    opacity: f32,
    clip: Option<ClipId>,
) {
    scratch.ops.push(PaintOp::Shadow {
        slot,
        bounds,
        opacity,
        clip,
    });
}

/// Paints a recorded shadow as GPUI's `div` does: around `bounds` with the node's
/// corner radii clamped to it, its colour times `opacity`, inside the recorded clip.
#[inline(never)]
pub(super) fn paint_shadow(
    nodes: &Nodes,
    clips: &Clips,
    slot: Slot,
    bounds: Bounds<Pixels>,
    opacity: f32,
    clip: Option<ClipId>,
    window: &mut Window,
) {
    let Some(shadow) = nodes.shadow(slot) else {
        unreachable!("a shadow op is recorded only for a node whose decoration flags one");
    };
    let mut shadow = shadow.clone();
    shadow.color = shadow.color.opacity(opacity);
    let radii = radii(&nodes.get(slot).decoration, bounds);
    let mask = clips.bounds(clip).map(|bounds| ContentMask { bounds });
    window.with_content_mask(mask, |window| {
        window.paint_drop_shadows(bounds, radii, &[shadow]);
    });
}

/// Paints the shadows of a slider's thumb at `bounds`, their colour times `opacity`, inside
/// the recorded clip.
#[inline(never)]
pub(super) fn paint_thumb_shadows(
    clips: &Clips,
    bounds: Bounds<Pixels>,
    opacity: f32,
    clip: Option<ClipId>,
    window: &mut Window,
) {
    let mask = clips.bounds(clip).map(|bounds| ContentMask { bounds });
    window.with_content_mask(mask, |window| {
        window.paint_drop_shadows(
            bounds,
            slider::capsule(bounds),
            &slider::thumb_shadows(opacity),
        );
    });
}
