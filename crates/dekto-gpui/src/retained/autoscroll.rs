//! Frame-driven autoscroll shared by two clients: a text selection drag
//! (`selection.rs`) and a list reorder drag (`drag.rs`).
//!
//! While a client's held pointer lies in a trigger zone of one of its scroll
//! ancestors' viewports, along an axis that ancestor can still move towards, that
//! ancestor scrolls towards the pointer once per animation frame, by a speed
//! proportional to the pointer's depth into the zone times the executor time since the
//! previous frame (at most `MAX_STEP`). The walk goes innermost first, up to and
//! including the nearest layer, and each axis goes to the first ancestor that can take
//! it. Offsets change through `ScrollState::consume`, as a wheel does, so windowed
//! lists post their coalesced range requests through `windowed_scrolled`. Nothing runs
//! per frame unless a client is autoscrolling; each client keeps its step out of line.
use super::{
    Renderer, nodes::Slot, paint::padding_box, props, scroll::LogicalAxes, scroll_motion::Mover,
};
use dekto_core::NodeRef;
use gpui::{Bounds, Pixels, Point};
use std::time::{Duration, Instant};

/// Speed in points per second for each point of overshoot, before the floor and cap.
const GAIN: f64 = 10.0;

/// Slowest autoscroll, so a pointer just inside the zone still visibly moves content.
const MIN_SPEED: f64 = 40.0;

/// Fastest autoscroll, reached 240 points into the zone.
const MAX_SPEED: f64 = 2_400.0;

/// Longest time one frame accounts for, so a stalled main thread does not jump.
const MAX_STEP: Duration = Duration::from_millis(100);

/// Widest reorder trigger band, in points from a viewport edge.
const BAND: f64 = 32.0;

/// Where a client's trigger zone lies relative to each viewport.
#[derive(Clone, Copy)]
pub(super) enum Trigger {
    /// Beyond the viewport's edges: a text selection extends past what is visible.
    Beyond,
    /// Inside the viewport, within `min(BAND, extent / 4)` of each edge, and beyond
    /// it: a reorder drop must land over the list, so the zone starts inside it.
    /// Overshoot is measured from the band's inner edge.
    Band,
}

impl Trigger {
    /// How far `position` lies in this zone along one axis of `start..end`:
    /// negative towards the start, positive towards the end, zero outside the zone.
    fn overshoot(self, position: Pixels, start: Pixels, end: Pixels) -> f64 {
        let position = f64::from(f32::from(position));
        let mut start = f64::from(f32::from(start));
        let mut end = f64::from(f32::from(end));
        if matches!(self, Self::Band) {
            let band = BAND.min((end - start).max(0.0) / 4.0);
            start += band;
            end -= band;
        }
        if position < start {
            position - start
        } else if position > end {
            position - end
        } else {
            0.0
        }
    }
}

/// The wheel-convention delta (positive reveals content above or to the left) that
/// moves towards an overshoot of `over` points within `seconds`.
pub(super) fn delta(over: f64, seconds: f64) -> f64 {
    let speed = (over.abs() * GAIN).clamp(MIN_SPEED, MAX_SPEED);
    -over.signum() * speed * seconds
}

/// Executor time of a client's previous autoscroll step.
#[derive(Clone, Copy, Default)]
pub(super) struct Clock {
    /// `None` before the first frame, which therefore moves nothing.
    last: Option<Instant>,
}

impl Clock {
    /// The time this step accounts for: since the previous step, at most `MAX_STEP`,
    /// none on the first. Records `now` as the previous step.
    pub(super) fn tick(&mut self, now: Instant) -> Duration {
        let elapsed = self.last.map_or(Duration::ZERO, |last| {
            now.saturating_duration_since(last).min(MAX_STEP)
        });
        self.last = Some(now);
        elapsed
    }
}

impl Renderer {
    /// The visible padding box `slot` scrolls its children in, as the latest frame
    /// painted it; `None` when it does not scroll or was not painted.
    fn scroll_viewport(&self, slot: Slot) -> Option<Bounds<Pixels>> {
        let state = self.nodes.get(slot);
        state.scroll.as_ref()?;
        let bounds = self.painted_bounds(state.id)?;
        let viewport = padding_box(bounds, self.layout.border(state.layout), self.scale?);
        Some(viewport.intersect(&self.hits.viewport()))
    }

    /// Walks scroll containers from `first` outwards, innermost first, up to and
    /// including the nearest layer. Along each axis the first container whose
    /// `trigger` zone holds the pointer and that can still move towards it takes that
    /// axis. With `elapsed` it moves those containers, as a wheel would; without, it
    /// only looks. Returns whether any container took an axis, which keeps the
    /// client autoscrolling. O(ancestors).
    pub(super) fn autoscroll_pass(
        &mut self,
        first: Option<NodeRef<'_>>,
        pointer: Point<Pixels>,
        trigger: Trigger,
        elapsed: Option<Duration>,
    ) -> bool {
        let mut free = (true, true);
        let mut active = false;
        let mut moved = false;
        let mut cursor = first;
        while let Some(node) = cursor {
            if !free.0 && !free.1 {
                break;
            }
            if let Some(slot) = self.nodes.slot(node.id())
                && let Some(viewport) = self.scroll_viewport(slot)
                && let Some(&state) = self.nodes.get(slot).scroll.as_deref()
            {
                let over_x = trigger.overshoot(pointer.x, viewport.left(), viewport.right());
                let over_y = trigger.overshoot(pointer.y, viewport.top(), viewport.bottom());
                // A copy probes whether the container can move one point that way.
                // `signum` of zero is one, so only nonzero overshoots get a direction.
                let towards = |over: f64| if over == 0.0 { 0.0 } else { -over.signum() };
                let reaches = |x: f64, y: f64| {
                    let mut probe = state;
                    probe.consume(&mut LogicalAxes {
                        x: towards(x),
                        y: towards(y),
                    })
                };
                let take_x = free.0 && over_x != 0.0 && reaches(over_x, 0.0);
                let take_y = free.1 && over_y != 0.0 && reaches(0.0, over_y);
                free.0 &= !take_x;
                free.1 &= !take_y;
                active |= take_x || take_y;
                if let Some(elapsed) = elapsed
                    && (take_x || take_y)
                {
                    let seconds = elapsed.as_secs_f64();
                    let input = LogicalAxes {
                        x: if take_x { delta(over_x, seconds) } else { 0.0 },
                        y: if take_y { delta(over_y, seconds) } else { 0.0 },
                    };
                    let mut remaining = input;
                    let state = self
                        .nodes
                        .get_mut(slot)
                        .scroll
                        .as_deref_mut()
                        .unwrap_or_else(|| unreachable!("the viewport came from its scroll"));
                    let before = state.logical_offset();
                    state.consume(&mut remaining);
                    if self.scrolled(slot, before, Mover::Native) {
                        moved = true;
                        self.windowed_scrolled(node.id(), input);
                    }
                }
            }
            if props(node).is_some_and(|props| props.layer.is_some()) {
                break;
            }
            cursor = node.parent();
        }
        if moved {
            self.a11y_dirty = true;
            // As a wheel does: the user's newest position wins over a pending reveal.
            self.focus.cancel_reveal();
        }
        active
    }
}

#[cfg(test)]
mod tests {
    use super::{Trigger, delta};
    use gpui::px;

    #[test]
    fn beyond_measures_from_the_viewport_edges() {
        let over = |at: f32| Trigger::Beyond.overshoot(px(at), px(100.0), px(300.0));
        assert!((over(90.0) + 10.0).abs() < 1e-9);
        assert!(over(100.0).abs() < 1e-9);
        assert!(over(299.0).abs() < 1e-9);
        assert!((over(305.0) - 5.0).abs() < 1e-9);
    }

    #[test]
    fn the_band_starts_inside_and_never_exceeds_a_quarter() {
        // A 200-point viewport: a 32-point band, inner edges at 132 and 268.
        let over = |at: f32| Trigger::Band.overshoot(px(at), px(100.0), px(300.0));
        assert!(over(133.0).abs() < 1e-9);
        assert!((over(131.0) + 1.0).abs() < 1e-9);
        assert!((over(290.0) - 22.0).abs() < 1e-9);
        assert!(
            (over(310.0) - 42.0).abs() < 1e-9,
            "beyond the edge keeps growing"
        );
        // A 40-point viewport: the band is 10 points, a quarter.
        let small = |at: f32| Trigger::Band.overshoot(px(at), px(0.0), px(40.0));
        assert!(small(10.0).abs() < 1e-9);
        assert!((small(5.0) + 5.0).abs() < 1e-9);
        assert!((small(35.0) - 5.0).abs() < 1e-9);
    }

    #[test]
    fn speed_grows_with_depth_between_floor_and_cap() {
        assert!((delta(-1.0, 1.0) - 40.0).abs() < 1e-9, "floor");
        assert!((delta(10.0, 1.0) + 100.0).abs() < 1e-9);
        assert!((delta(20.0, 1.0) + 200.0).abs() < 1e-9);
        assert!((delta(1_000.0, 0.5) + 1_200.0).abs() < 1e-9, "cap");
    }
}
