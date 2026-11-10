//! Native scroll state: per-container offsets owned by Rust, wheel deltas routed from
//! the innermost container outwards, and the static overlay indicator.
//!
//! Offsets are logical points measured from the top-left of the content, so a change of
//! display scale keeps the visible content in place. Each frame's layout clamps every
//! offset into `[0, content − viewport]`; paint subtracts it from the children's
//! positions. No step calls into JS: wheel input changes state on the main thread and
//! requests a repaint.
use gpui::{Bounds, Hsla, Pixels, point, px, size};
use tansy_core::Scroll;

/// A per-axis amount in logical points.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Axes {
    pub(super) x: f32,
    pub(super) y: f32,
}

impl Axes {
    pub(super) const ZERO: Self = Self { x: 0.0, y: 0.0 };

    fn is_zero(self) -> bool {
        self.x == 0.0 && self.y == 0.0
    }
}

/// Scroll position of one container.
///
/// Invariant: `0 <= offset <= max` on each axis, and both are zero on an axis the
/// container does not scroll. `max` is the content extent beyond the viewport from the
/// latest layout; before the first layout it is zero, so the offset is zero.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct ScrollState {
    axes: Scroll,
    offset: Axes,
    max: Axes,
}

impl ScrollState {
    /// State for a container scrolling along `axes`; `None` for `Scroll::None`.
    pub(super) fn new(axes: Scroll) -> Option<Self> {
        (axes != Scroll::None).then_some(Self {
            axes,
            offset: Axes::ZERO,
            max: Axes::ZERO,
        })
    }

    /// Changes the scrolling axes, zeroing the offset along any axis that stops scrolling.
    pub(super) fn set_axes(&mut self, axes: Scroll) {
        debug_assert!(axes != Scroll::None, "scroll state is dropped instead");
        self.axes = axes;
        self.clamp(self.max);
    }

    /// Records the scrollable extent from a fresh layout and clamps the offset into it.
    pub(super) fn clamp(&mut self, max: Axes) {
        self.max = Axes {
            x: if self.axes.horizontal() {
                max.x.max(0.0)
            } else {
                0.0
            },
            y: if self.axes.vertical() {
                max.y.max(0.0)
            } else {
                0.0
            },
        };
        self.offset = Axes {
            x: self.offset.x.clamp(0.0, self.max.x),
            y: self.offset.y.clamp(0.0, self.max.y),
        };
    }

    pub(super) fn offset(&self) -> Axes {
        self.offset
    }

    /// Applies as much of `delta` as this container can take and leaves the remainder
    /// in it. A positive delta moves content towards the bottom-right, as GPUI reports
    /// wheel and trackpad motion, so it decreases the offset. Returns whether the offset
    /// moved.
    pub(super) fn consume(&mut self, delta: &mut Axes) -> bool {
        let before = self.offset;
        let take = |offset: &mut f32, max: f32, delta: &mut f32| {
            let next = (*offset - *delta).clamp(0.0, max);
            *delta -= *offset - next;
            *offset = next;
        };
        take(&mut self.offset.x, self.max.x, &mut delta.x);
        take(&mut self.offset.y, self.max.y, &mut delta.y);
        self.offset != before
    }

    /// Overlay bars along each scrolling axis whose content overflows `viewport`.
    pub(super) fn indicators(&self, viewport: Bounds<Pixels>) -> [Option<Bounds<Pixels>>; 2] {
        let width = f32::from(viewport.size.width);
        let height = f32::from(viewport.size.height);
        let vertical = (self.max.y > 0.0).then(|| {
            let (start, length) = bar(height, self.max.y, self.offset.y);
            Bounds {
                origin: viewport.origin
                    + point(px(width - INDICATOR_THICKNESS - INDICATOR_INSET), px(start)),
                size: size(px(INDICATOR_THICKNESS), px(length)),
            }
        });
        let horizontal = (self.max.x > 0.0).then(|| {
            let (start, length) = bar(width, self.max.x, self.offset.x);
            Bounds {
                origin: viewport.origin
                    + point(
                        px(start),
                        px(height - INDICATOR_THICKNESS - INDICATOR_INSET),
                    ),
                size: size(px(length), px(INDICATOR_THICKNESS)),
            }
        });
        [vertical, horizontal]
    }
}

/// Indicator bar width across its axis, in logical points.
pub(super) const INDICATOR_THICKNESS: f32 = 3.0;

/// Gap between a bar and the viewport edges it runs along and across.
const INDICATOR_INSET: f32 = 2.0;

/// Shortest bar, so very long content keeps a visible thumb.
const INDICATOR_MIN_LENGTH: f32 = 16.0;

/// Translucent neutral that reads on light and dark content.
pub(super) fn indicator_color() -> Hsla {
    gpui::hsla(0.0, 0.0, 0.0, 0.35)
}

/// Start and length of a bar along an axis of `viewport` points whose content is
/// `max` points longer than the viewport, at `offset`.
fn bar(viewport: f32, max: f32, offset: f32) -> (f32, f32) {
    let track = (viewport - 2.0 * INDICATOR_INSET).max(0.0);
    let content = viewport + max;
    let length = (track * viewport / content)
        .max(INDICATOR_MIN_LENGTH)
        .min(track);
    let travel = track - length;
    let progress = if max > 0.0 { offset / max } else { 0.0 };
    (INDICATOR_INSET + travel * progress, length)
}

/// Whether nothing of `delta` is left to route.
pub(super) fn spent(delta: Axes) -> bool {
    delta.is_zero()
}
