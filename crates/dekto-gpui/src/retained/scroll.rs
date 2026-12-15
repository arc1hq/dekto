//! Native scroll state: per-container offsets owned by Rust, wheel deltas routed from
//! the innermost container outwards, and the overlay indicator's geometry (its
//! visibility is `indicator.rs`'s).
//!
//! Offsets are logical points measured from the top-left of the content, so a change of
//! display scale keeps the visible content in place. Each frame's layout clamps every
//! offset into `[0, content − viewport]`; paint subtracts it from the children's
//! positions. No step calls into JS: wheel input changes state on the main thread and
//! requests a repaint.
use dekto_core::Scroll;
use gpui::{Bounds, Hsla, Pixels, point, px, size};

/// A per-axis amount in logical points.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Axes {
    pub(super) x: f32,
    pub(super) y: f32,
}

impl Axes {
    pub(super) const ZERO: Self = Self { x: 0.0, y: 0.0 };
}

/// Scroll position of one container.
///
/// Invariant: `0 <= offset <= max` on each axis, and both are zero on an axis the
/// container does not scroll. `max` is the content extent beyond the viewport from the
/// latest layout; before the first layout it is zero, so the offset is zero.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct OrdinaryScroll {
    axes: Scroll,
    offset: Axes,
    max: Axes,
}

impl OrdinaryScroll {
    /// State for a container scrolling along `axes`; `None` for `Scroll::None`.
    pub(super) fn new(axes: Scroll) -> Option<Self> {
        (axes != Scroll::None).then_some(Self {
            axes,
            offset: Axes::ZERO,
            max: Axes::ZERO,
        })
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

    /// Puts the offset at `offset`, or the nearest reachable one, along each scrolling axis.
    fn place(&mut self, offset: Axes) {
        self.offset = offset;
        self.clamp(self.max);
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

/// An ordinary container's position along the only axis it scrolls.
#[derive(Clone, Copy, Debug)]
pub(super) struct MainScroll {
    /// `Vertical` or `Horizontal`.
    pub(super) axis: Scroll,
    /// Within `0..=max`.
    pub(super) offset: f32,
    /// The content extent beyond the viewport from the latest layout.
    pub(super) max: f32,
}

/// How far from its end a container still counts as there, in logical points.
const END_TOLERANCE: f32 = 1.0;

/// Per-axis logical points, retaining list precision through nested wheel routing.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct LogicalAxes {
    /// Horizontal logical points.
    pub(crate) x: f64,
    /// Vertical logical points.
    pub(crate) y: f64,
}

impl LogicalAxes {
    pub(super) const ZERO: Self = Self { x: 0.0, y: 0.0 };
}

impl From<Axes> for LogicalAxes {
    fn from(value: Axes) -> Self {
        Self {
            x: f64::from(value.x),
            y: f64::from(value.y),
        }
    }
}

/// Ordinary containers retain f32 arithmetic; lists retain logical f64 state even
/// while dormant. Drawing conversions are explicit and never written back.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum ScrollState {
    /// A `ScrollView` retaining its original f32 arithmetic.
    Ordinary(OrdinaryScroll),
    /// A List whose logical state must never be narrowed on storage.
    List {
        axes: Scroll,
        offset: LogicalAxes,
        max: LogicalAxes,
    },
}

impl ScrollState {
    /// Creates the appropriate storage for a scrolling container.
    pub(super) fn new(axes: Scroll, list: bool) -> Option<Self> {
        if list {
            (axes != Scroll::None).then_some(Self::List {
                axes,
                offset: LogicalAxes::ZERO,
                max: LogicalAxes::ZERO,
            })
        } else {
            OrdinaryScroll::new(axes).map(Self::Ordinary)
        }
    }

    /// Changes axes without narrowing retained list state. Switching container kind
    /// starts fresh because the two kinds have incompatible coordinate contracts.
    pub(super) fn configure(&mut self, axes: Scroll, list: bool) {
        if matches!(self, Self::List { .. }) != list {
            *self = Self::new(axes, list)
                .unwrap_or_else(|| unreachable!("configured scrollers have axes"));
            return;
        }
        match self {
            Self::Ordinary(state) => {
                state.axes = axes;
                state.clamp(state.max);
            }
            Self::List {
                axes: current,
                offset,
                max,
                ..
            } => {
                *current = axes;
                clamp_logical(axes, offset, max);
            }
        }
    }

    /// Offset for logical arithmetic and inspection, never narrowed for lists.
    pub(super) fn logical_offset(self) -> LogicalAxes {
        match self {
            Self::Ordinary(state) => state.offset.into(),
            Self::List { offset, .. } => offset,
        }
    }

    /// Offset for existing f32 drawing coordinates only.
    pub(super) fn drawing_offset(self) -> Axes {
        let offset = self.logical_offset();
        Axes {
            x: crate::style::number(offset.x),
            y: crate::style::number(offset.y),
        }
    }

    /// Position along the one axis; `None` for a list and for a container of two axes.
    pub(super) fn main(&self) -> Option<MainScroll> {
        let Self::Ordinary(OrdinaryScroll { axes, offset, max }) = *self else {
            return None;
        };
        let (offset, max) = match axes {
            Scroll::Vertical => (offset.y, max.y),
            Scroll::Horizontal => (offset.x, max.x),
            Scroll::None | Scroll::Both => return None,
        };
        Some(MainScroll {
            axis: axes,
            offset,
            max,
        })
    }

    /// Whether the container is at the end of the one axis it scrolls: the one test behind
    /// `stick_to_end` and `at_end_change`, for a `ScrollView` and a list alike. Content that
    /// does not overflow is at its end. `None` for a container of two axes.
    pub(super) fn at_end(&self) -> Option<bool> {
        match *self {
            Self::Ordinary(_) => {
                let MainScroll { offset, max, .. } = self.main()?;
                Some(max - offset <= END_TOLERANCE)
            }
            Self::List { axes, offset, max } => {
                let beyond = match axes {
                    Scroll::Vertical => max.y - offset.y,
                    Scroll::Horizontal => max.x - offset.x,
                    Scroll::None | Scroll::Both => return None,
                };
                Some(beyond <= f64::from(END_TOLERANCE))
            }
        }
    }

    /// Moves the container to the end of the one axis it scrolls, and returns whether it
    /// was not exactly there. Not input: it leaves no wheel remainder.
    pub(super) fn place_end(&mut self) -> bool {
        let before = self.logical_offset();
        match self {
            Self::Ordinary(state) => {
                let end = state.max;
                state.place(end);
            }
            // Along the other axis the maximum is zero.
            Self::List { offset, max, .. } => *offset = *max,
        }
        self.logical_offset() != before
    }

    /// Moves a container that has a `main` position to the nearest offset it can reach.
    /// Not input: it leaves no wheel remainder.
    pub(super) fn place_main(&mut self, offset: f32) {
        let Self::Ordinary(state) = self else {
            unreachable!("a list is placed by `place_logical`");
        };
        // The clamp zeroes the axis the container does not scroll.
        state.place(Axes {
            x: offset,
            y: offset,
        });
    }

    /// Clamps an ordinary container using its f32 layout extent.
    pub(super) fn clamp(&mut self, maximum: Axes) {
        match self {
            Self::Ordinary(state) => state.clamp(maximum),
            Self::List { .. } => unreachable!("list maxima must use logical coordinates"),
        }
    }

    /// Clamps a list without narrowing its logical maximum or offset.
    pub(super) fn clamp_logical(&mut self, maximum: LogicalAxes) {
        let Self::List {
            axes, offset, max, ..
        } = self
        else {
            unreachable!("logical maxima belong to lists");
        };
        *max = maximum;
        clamp_logical(*axes, offset, max);
    }

    /// Moves a list to a restored anchor position exactly, then clamps it into the
    /// maximum from `clamp_logical`. Not input: it leaves no wheel remainder.
    pub(super) fn place_logical(&mut self, position: LogicalAxes) {
        let Self::List {
            axes, offset, max, ..
        } = self
        else {
            unreachable!("anchored positions belong to lists");
        };
        *offset = position;
        clamp_logical(*axes, offset, max);
    }

    /// Takes a wheel delta in logical points and leaves its unconsumed remainder.
    pub(super) fn consume(&mut self, delta: &mut LogicalAxes) -> bool {
        match self {
            Self::Ordinary(state) => {
                let mut local = Axes {
                    x: crate::style::number(delta.x),
                    y: crate::style::number(delta.y),
                };
                let before = local;
                let moved = state.consume(&mut local);
                // Preserve the existing f32 remainder exactly for f32 input, and
                // retain any sub-f32 residual arriving from an inner precise list.
                delta.x += f64::from(local.x) - f64::from(before.x);
                delta.y += f64::from(local.y) - f64::from(before.y);
                moved
            }
            Self::List { offset, max, .. } => {
                let before = *offset;
                take_logical(&mut offset.x, max.x, &mut delta.x);
                take_logical(&mut offset.y, max.y, &mut delta.y);
                *offset != before
            }
        }
    }

    /// Applies a displacement obtained from existing f32 focus geometry.
    pub(super) fn consume_drawing(&mut self, delta: Axes) -> bool {
        self.consume(&mut delta.into())
    }

    /// Computes small overlay geometry after taking the ratio in stored precision.
    pub(super) fn indicators(self, viewport: Bounds<Pixels>) -> [Option<Bounds<Pixels>>; 2] {
        match self {
            Self::Ordinary(state) => state.indicators(viewport),
            Self::List { offset, max, .. } => {
                let width = f32::from(viewport.size.width);
                let height = f32::from(viewport.size.height);
                let vertical = (max.y > 0.0).then(|| {
                    let (start, length) = precise_bar(f64::from(height), max.y, offset.y);
                    Bounds {
                        origin: viewport.origin
                            + point(px(width - INDICATOR_THICKNESS - INDICATOR_INSET), px(start)),
                        size: size(px(INDICATOR_THICKNESS), px(length)),
                    }
                });
                let horizontal = (max.x > 0.0).then(|| {
                    let (start, length) = precise_bar(f64::from(width), max.x, offset.x);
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
    }
}

fn clamp_logical(axes: Scroll, offset: &mut LogicalAxes, max: &mut LogicalAxes) {
    max.x = if axes.horizontal() {
        max.x.max(0.0)
    } else {
        0.0
    };
    max.y = if axes.vertical() { max.y.max(0.0) } else { 0.0 };
    offset.x = offset.x.clamp(0.0, max.x);
    offset.y = offset.y.clamp(0.0, max.y);
}

fn take_logical(offset: &mut f64, max: f64, delta: &mut f64) {
    let next = (*offset - *delta).clamp(0.0, max);
    *delta -= *offset - next;
    *offset = next;
}

fn precise_bar(viewport: f64, max: f64, offset: f64) -> (f32, f32) {
    let track = (viewport - 2.0 * f64::from(INDICATOR_INSET)).max(0.0);
    let length = (track * viewport / (viewport + max))
        .max(f64::from(INDICATOR_MIN_LENGTH))
        .min(track);
    let start = f64::from(INDICATOR_INSET) + (track - length) * offset / max;
    (crate::style::number(start), crate::style::number(length))
}

/// Indicator bar width across its axis, in logical points: `AppKit`'s overlay scroller
/// knob at rest (6 pt, measured on screen in TB-0 and CUA-1).
pub(super) const INDICATOR_THICKNESS: f32 = 6.0;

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
pub(super) fn spent(delta: LogicalAxes) -> bool {
    delta == LogicalAxes::ZERO
}

#[cfg(test)]
mod tests {
    // These binary fractions must survive exactly; approximate equality hides loss.
    fn exact(actual: f64, expected: f64) {
        assert_eq!(actual.to_bits(), expected.to_bits());
    }
    use super::*;

    #[test]
    fn precise_wheel_clamp_and_outer_remainder() {
        let mut list = ScrollState::new(Scroll::Vertical, true).expect("test scroll state");
        list.clamp_logical(LogicalAxes {
            x: 0.0,
            y: 16_777_115.75,
        });
        let mut delta = LogicalAxes {
            x: 7.0,
            y: -16_777_115.0,
        };
        assert!(list.consume(&mut delta));
        delta.y = -0.25;
        assert!(list.consume(&mut delta));
        exact(list.logical_offset().y, 16_777_115.25);
        assert_eq!(delta, LogicalAxes { x: 7.0, y: 0.0 });
        delta.y = -1.0;
        assert!(list.consume(&mut delta));
        exact(list.logical_offset().y, 16_777_115.75);
        exact(delta.y, -0.5);
        let mut outer = ScrollState::new(Scroll::Both, false).expect("test scroll state");
        outer.clamp(Axes { x: 100.0, y: 100.0 });
        assert!(outer.consume(&mut delta));
        exact(outer.logical_offset().y, 0.5);
        assert_eq!(delta, LogicalAxes { x: 7.0, y: 0.0 });
        list.clamp_logical(LogicalAxes {
            x: 0.0,
            y: 16_777_114.125,
        });
        exact(list.logical_offset().y, 16_777_114.125);
    }

    #[test]
    fn precise_indicator_uses_logical_ratio_before_narrowing() {
        let mut list = ScrollState::new(Scroll::Vertical, true).expect("test scroll state");
        let maximum = 16_777_115.75;
        let offset = 8_388_557.125;
        list.clamp_logical(LogicalAxes { x: 0.0, y: maximum });
        list.consume(&mut LogicalAxes { x: 0.0, y: -offset });
        // A large track makes a prematurely narrowed ratio observable in f32.
        let viewport = Bounds {
            origin: point(px(0.0), px(0.0)),
            size: size(px(100.0), px(1_000_000.0)),
        };
        let bar = list.indicators(viewport)[0].expect("test scroll state");
        let track = 999_996.0_f64;
        let length = track * 1_000_000.0 / (1_000_000.0 + maximum);
        assert_eq!(
            f32::from(bar.origin.y).to_bits(),
            crate::style::number(2.0 + (track - length) * offset / maximum).to_bits()
        );
        assert_eq!(
            f32::from(bar.size.height).to_bits(),
            crate::style::number(length).to_bits()
        );
    }

    #[test]
    fn axis_changes_preserve_precise_storage_and_clear_disabled_axes() {
        let mut list = ScrollState::new(Scroll::Vertical, true).expect("test scroll state");
        list.clamp_logical(LogicalAxes {
            x: 0.0,
            y: 16_777_215.75,
        });
        list.consume(&mut LogicalAxes {
            x: 0.0,
            y: -16_777_215.25,
        });
        list.configure(Scroll::Vertical, true);
        exact(list.logical_offset().y, 16_777_215.25);
        list.configure(Scroll::Horizontal, true);
        assert_eq!(list.logical_offset(), LogicalAxes::ZERO);
    }
}
