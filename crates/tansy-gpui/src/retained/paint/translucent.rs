//! The paint scope translucent text needs, out of line from `emit`.

use super::super::{Counters, text::ParagraphState};
use gpui::{App, Bounds, Interactivity, Pixels, Window};

/// Where and how translucent text paints: its text op's geometry, the frame's scale
/// and the ancestors' opacity.
#[derive(Clone, Copy)]
pub(super) struct Text {
    pub(super) bounds: Bounds<Pixels>,
    pub(super) wrap_width: Pixels,
    pub(super) scale: f32,
    pub(super) opacity: f32,
}

/// Paints `paragraph` with its ancestors' opacity inside the reused image scope
/// `adapter`, the only way text gets ancestor alpha. Out of line so that `emit`'s code
/// does not depend on where GPUI's generic `Interactivity::paint` instance lands: it has
/// no `#[inline]`, so whether LLVM inlined it into `emit` depended on the codegen unit
/// rustc put it in, and inlined it grew `emit`'s frame, though only translucent text
/// runs it.
#[inline(never)]
pub(super) fn paint(
    adapter: &mut Interactivity,
    paragraph: &mut ParagraphState,
    text: Text,
    window: &mut Window,
    cx: &mut App,
    counters: &mut Counters,
) {
    #[cfg(test)]
    crate::tests::probe::record_text_opacity_scope();
    let Text {
        bounds,
        wrap_width,
        scale,
        opacity,
    } = text;
    adapter.base_style.opacity = Some(opacity);
    adapter.paint(None, None, bounds, None, window, cx, |_, window, cx| {
        paragraph.paint(bounds, wrap_width, scale, window, cx, counters);
    });
}
