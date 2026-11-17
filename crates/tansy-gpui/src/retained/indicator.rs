//! Visibility of overlay scroll indicators, as `AppKit`'s overlay scroller style shows
//! its knobs: hidden at rest, shown at once while content scrolls, held for a short
//! delay after the last scroll, then faded out. A scroll area that is drawn for the
//! first time with overflow flashes its indicator once (fade in, hold, fade out).
//!
//! Only indicators that are not hidden have state, so a window at rest keeps this map
//! empty, reads no clock for it, arms no timer and requests no frame. The alpha of an
//! entry is a pure function of its latest activity, its hover and the frame's clock,
//! so a second recording of one frame draws the same value and a frame that arrives
//! late (an occluded window) catches up without replaying anything. The hold is waited
//! out by the surface's timer (`Surface::arm_indicator_timer`); frames are requested
//! only while an alpha moves.
//!
//! The timings were read from `AppKit` itself, without a screen (docs/gpui.md, "Overlay
//! scroll indicators hide at rest"): `NSScrollerImpPair` asks for the knob alpha 1 with
//! duration 0 when content scrolls, asks for alpha 0 with duration 0.25 s 0.5 s after
//! the last scroll (or after a scroll gesture ends), and on `flashScrollers` fades the
//! knob in over 0.5 s and starts the fade out 1.0 s after the flash. The sampled fade
//! is S-shaped, about half way at its midpoint.
use gpui::{Bounds, Pixels, Point};
use std::{
    collections::HashMap,
    time::{Duration, Instant},
};
use tansy_core::NodeId;

/// How long an indicator stays fully shown after the latest scroll.
const HOLD: Duration = Duration::from_millis(500);

/// How long a hiding indicator takes to fade out.
const FADE_OUT: Duration = Duration::from_millis(250);

/// How long a flashed indicator takes to fade in.
const FLASH_IN: Duration = Duration::from_millis(500);

/// From the start of a flash to the start of its fade out.
const FLASH_HOLD: Duration = Duration::from_millis(1000);

/// Width of the strip along a scroll area's edge that holds a shown indicator while
/// the pointer is over it: `AppKit`'s regular overlay scroller width on macOS 26
/// (`NSScroller.scrollerWidth(for: .regular, scrollerStyle: .overlay)`, read by the
/// probe).
const HOVER_STRIP: f32 = 17.0;

/// Why an indicator is shown, which decides how it appears and how long it holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Cause {
    /// Content moved: shown at once, held for `HOLD`.
    Scroll,
    /// First drawn with overflow: faded in over `FLASH_IN`, held until `FLASH_HOLD`.
    Flash,
}

/// One indicator that is not hidden.
#[derive(Clone, Copy, Debug)]
struct Shown {
    cause: Cause,
    /// The latest activity; `None` until a frame's clock stamps it, since activity is
    /// noted where no clock is at hand.
    since: Option<Instant>,
    /// The pointer is over the strip of a drawn bar, which holds it shown.
    hovered: bool,
    /// Its fade out has started, so its deadline has passed and frames drive it.
    fading: bool,
    /// Hover strips of its bars in window coordinates, clipped as the bars were.
    strips: [Option<Bounds<Pixels>>; 2],
    /// The recording that last drew it.
    drawn: u64,
}

/// What a recording draws for one scroll area's indicators.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Sample {
    /// Multiplies the indicator colour's alpha; zero draws nothing.
    pub(super) alpha: f32,
    /// The alpha is moving, so the frame needs a successor unless motion is reduced.
    pub(super) animating: bool,
}

impl Sample {
    const HIDDEN: Self = Self {
        alpha: 0.0,
        animating: false,
    };

    const SHOWN: Self = Self {
        alpha: 1.0,
        animating: false,
    };
}

/// One drawn scroll area whose content overflows.
#[derive(Clone, Copy, Debug)]
pub(super) struct Area {
    pub(super) id: NodeId,
    /// Drawn for the first time with overflow: flash once.
    pub(super) flash: bool,
    /// Its bars, vertical then horizontal, as `ScrollState::indicators` places them.
    pub(super) bars: [Option<Bounds<Pixels>>; 2],
    /// Its padding box, which the bars run along.
    pub(super) viewport: Bounds<Pixels>,
    /// The clip its bars are drawn under.
    pub(super) clip: Bounds<Pixels>,
}

/// The facts of the recording that samples.
#[derive(Clone, Copy, Debug)]
pub(super) struct Frame {
    /// The frame's clock; `None` when nothing animated as the frame began.
    pub(super) now: Option<Instant>,
    /// Identifies the recording, for `end_frame`.
    pub(super) recording: u64,
    /// Reduce Motion: no fades.
    pub(super) snap: bool,
}

/// Per-window indicator visibility; see the module documentation.
#[derive(Debug, Default)]
pub(super) struct Indicators {
    /// The system shows overlay scrollers. Otherwise (legacy scrollers, or a platform
    /// that reports nothing) every indicator is always shown, as before this existed.
    overlay: bool,
    shown: HashMap<NodeId, Shown>,
    /// The latest recording drew an indicator noted after the frame's clock was read,
    /// so the next frame must run to stamp it, with motion reduced or not.
    unstamped: bool,
}

impl Indicators {
    /// Whether no indicator has state: true at rest and whenever overlay is off.
    pub(super) fn is_empty(&self) -> bool {
        self.shown.is_empty()
    }

    /// Follows the system scroller style. Returns whether it changed. Leaving overlay
    /// drops every entry, since every indicator is then always shown.
    pub(super) fn set_overlay(&mut self, overlay: bool) -> bool {
        if self.overlay == overlay {
            return false;
        }
        self.overlay = overlay;
        self.shown.clear();
        true
    }

    /// Content of `id` moved: show its indicator at once and restart its hold, which
    /// the next frame's clock stamps.
    pub(super) fn scrolled(&mut self, id: NodeId) {
        if !self.overlay {
            return;
        }
        let entry = self.shown.entry(id).or_insert(Shown {
            cause: Cause::Scroll,
            since: None,
            hovered: false,
            fading: false,
            strips: [None, None],
            drawn: 0,
        });
        entry.cause = Cause::Scroll;
        entry.since = None;
        entry.fading = false;
    }

    /// Forgets `id`, which was destroyed.
    pub(super) fn remove(&mut self, id: NodeId) {
        if !self.shown.is_empty() {
            self.shown.remove(&id);
        }
    }

    /// What one recording draws for `area`'s indicators at `frame`. A flash request
    /// for an indicator already shown keeps its state.
    // Called once per drawn scroll area with overflow: inlined so an empty map costs
    // one test; the rest stays out of line.
    #[inline]
    pub(super) fn sample(&mut self, area: &Area, frame: Frame) -> Sample {
        if !self.overlay {
            return Sample::SHOWN;
        }
        if self.shown.is_empty() && !area.flash {
            return Sample::HIDDEN;
        }
        self.sample_shown(area, frame)
    }

    /// `sample` for a window where some indicator is shown or flashes.
    #[cold]
    #[inline(never)]
    fn sample_shown(&mut self, area: &Area, frame: Frame) -> Sample {
        let entry = if area.flash {
            self.shown.entry(area.id).or_insert(Shown {
                cause: Cause::Flash,
                since: None,
                hovered: false,
                fading: false,
                strips: [None, None],
                drawn: 0,
            })
        } else if let Some(entry) = self.shown.get_mut(&area.id) {
            entry
        } else {
            return Sample::HIDDEN;
        };
        entry.drawn = frame.recording;
        entry.strips = strips(area);
        let snap = frame.snap;
        let Some(now) = frame.now else {
            // Noted during this frame's recording, after the clock was read: shown as
            // it starts, and the next frame stamps it.
            self.unstamped = true;
            return Sample {
                alpha: if entry.cause == Cause::Flash && !snap {
                    0.0
                } else {
                    1.0
                },
                animating: false,
            };
        };
        let since = *entry.since.get_or_insert(now);
        if entry.hovered {
            entry.fading = false;
            return Sample::SHOWN;
        }
        let (fade_in, hold) = match entry.cause {
            Cause::Scroll => (None, HOLD),
            Cause::Flash => (Some(FLASH_IN), FLASH_HOLD),
        };
        let elapsed = now.saturating_duration_since(since);
        if elapsed < hold {
            entry.fading = false;
            return match fade_in {
                Some(duration) if !snap && elapsed < duration => Sample {
                    alpha: gpui::ease_in_out(elapsed.as_secs_f32() / duration.as_secs_f32()),
                    animating: true,
                },
                _ => Sample::SHOWN,
            };
        }
        let fading = elapsed.saturating_sub(hold);
        if snap || fading >= FADE_OUT {
            self.shown.remove(&area.id);
            return Sample::HIDDEN;
        }
        entry.fading = true;
        Sample {
            alpha: 1.0 - gpui::ease_in_out(fading.as_secs_f32() / FADE_OUT.as_secs_f32()),
            animating: true,
        }
    }

    /// Starts one recording; only the final one decides whether a frame must stamp.
    pub(super) fn begin_recording(&mut self) {
        self.unstamped = false;
    }

    /// Whether the next frame must run to stamp activity noted during this one.
    pub(super) fn unstamped(&self) -> bool {
        self.unstamped
    }

    /// Ends a painted frame: forgets every indicator its final recording did not draw
    /// (scrolled out, culled, no longer overflowing, detached), so it is hidden when it
    /// is drawn again.
    pub(super) fn end_frame(&mut self, recording: u64) {
        if !self.shown.is_empty() {
            self.shown.retain(|_, entry| entry.drawn == recording);
        }
    }

    /// The earliest end of a hold that no frame is driving: what the surface's timer
    /// waits for. Hovered, fading and not yet stamped indicators have none.
    pub(super) fn deadline(&self) -> Option<Instant> {
        self.shown
            .values()
            .filter(|entry| !entry.hovered && !entry.fading)
            .filter_map(|entry| {
                let since = entry.since?;
                Some(
                    since
                        + match entry.cause {
                            Cause::Scroll => HOLD,
                            Cause::Flash => FLASH_HOLD,
                        },
                )
            })
            .min()
    }

    /// Resolves which shown indicator the pointer at `pointer` (`None` once it left
    /// the window) holds. A hidden indicator has no entry and ignores the pointer.
    /// Leaving a strip restarts the hold, which the next frame stamps. Returns whether
    /// the frame must be drawn again.
    pub(super) fn hover(&mut self, pointer: Option<Point<Pixels>>) -> bool {
        let mut changed = false;
        for entry in self.shown.values_mut() {
            let hovered = pointer.is_some_and(|pointer| {
                entry
                    .strips
                    .iter()
                    .flatten()
                    .any(|strip| strip.contains(&pointer))
            });
            if hovered == entry.hovered {
                continue;
            }
            entry.hovered = hovered;
            entry.fading = false;
            if !hovered {
                entry.cause = Cause::Scroll;
                entry.since = None;
            }
            changed = true;
        }
        changed
    }
}

/// The strip of the area's viewport along the edge of each bar, clipped like the bars.
fn strips(area: &Area) -> [Option<Bounds<Pixels>>; 2] {
    let [vertical, horizontal] = area.bars;
    let viewport = area.viewport;
    let width = gpui::px(HOVER_STRIP).min(viewport.size.width);
    let height = gpui::px(HOVER_STRIP).min(viewport.size.height);
    [
        vertical.map(|_| {
            Bounds {
                origin: gpui::point(viewport.right() - width, viewport.top()),
                size: gpui::size(width, viewport.size.height),
            }
            .intersect(&area.clip)
        }),
        horizontal.map(|_| {
            Bounds {
                origin: gpui::point(viewport.left(), viewport.bottom() - height),
                size: gpui::size(viewport.size.width, height),
            }
            .intersect(&area.clip)
        }),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{point, px, size};

    fn node() -> NodeId {
        NodeId::new(65536).unwrap_or_else(|error| unreachable!("test id: {error}"))
    }

    fn viewport() -> Bounds<Pixels> {
        Bounds {
            origin: point(px(0.0), px(0.0)),
            size: size(px(100.0), px(200.0)),
        }
    }

    fn area(flash: bool) -> Area {
        Area {
            id: node(),
            flash,
            bars: [
                Some(Bounds {
                    origin: point(px(92.0), px(2.0)),
                    size: size(px(6.0), px(40.0)),
                }),
                None,
            ],
            viewport: viewport(),
            clip: viewport(),
        }
    }

    struct Clock {
        start: Instant,
        recording: u64,
    }

    impl Clock {
        fn new() -> Self {
            Self {
                start: Instant::now(),
                recording: 0,
            }
        }

        /// Records one frame at `milliseconds` and ends it.
        fn frame(
            &mut self,
            indicators: &mut Indicators,
            milliseconds: u64,
            flash: bool,
            snap: bool,
        ) -> Sample {
            self.recording += 1;
            let sample = indicators.sample(
                &area(flash),
                Frame {
                    now: Some(self.start + Duration::from_millis(milliseconds)),
                    recording: self.recording,
                    snap,
                },
            );
            indicators.end_frame(self.recording);
            sample
        }

        fn at(&self, milliseconds: u64) -> Instant {
            self.start + Duration::from_millis(milliseconds)
        }
    }

    fn overlay() -> Indicators {
        let mut indicators = Indicators::default();
        assert!(indicators.set_overlay(true));
        indicators
    }

    #[test]
    fn hidden_at_rest_and_shown_without_overlay() {
        let mut clock = Clock::new();
        let mut indicators = overlay();
        assert_eq!(
            clock.frame(&mut indicators, 0, false, false),
            Sample::HIDDEN
        );
        assert!(indicators.is_empty());
        assert_eq!(indicators.deadline(), None);
        assert!(indicators.set_overlay(false));
        indicators.scrolled(node());
        assert!(indicators.is_empty());
        assert_eq!(clock.frame(&mut indicators, 0, true, false), Sample::SHOWN);
        assert!(indicators.is_empty());
    }

    #[test]
    fn scroll_shows_at_once_holds_then_fades_out() {
        let mut clock = Clock::new();
        let mut indicators = overlay();
        indicators.scrolled(node());
        assert_eq!(indicators.deadline(), None, "not stamped before a frame");
        assert_eq!(clock.frame(&mut indicators, 0, false, false), Sample::SHOWN);
        assert_eq!(indicators.deadline(), Some(clock.at(500)));
        assert_eq!(
            clock.frame(&mut indicators, 499, false, false),
            Sample::SHOWN
        );
        let start = clock.frame(&mut indicators, 500, false, false);
        assert_eq!(start.alpha.to_bits(), 1.0_f32.to_bits());
        assert!(start.animating);
        assert_eq!(indicators.deadline(), None, "frames drive the fade");
        let middle = clock.frame(&mut indicators, 625, false, false);
        assert!((middle.alpha - 0.5).abs() < 1e-6);
        assert!(middle.animating);
        assert_eq!(
            clock.frame(&mut indicators, 750, false, false),
            Sample::HIDDEN
        );
        assert!(indicators.is_empty());
        assert_eq!(
            clock.frame(&mut indicators, 800, false, false),
            Sample::HIDDEN
        );
    }

    #[test]
    fn continued_scrolling_restarts_the_hold_and_cancels_a_fade() {
        let mut clock = Clock::new();
        let mut indicators = overlay();
        indicators.scrolled(node());
        clock.frame(&mut indicators, 0, false, false);
        indicators.scrolled(node());
        assert_eq!(
            clock.frame(&mut indicators, 400, false, false),
            Sample::SHOWN
        );
        assert_eq!(indicators.deadline(), Some(clock.at(900)));
        assert_eq!(
            clock.frame(&mut indicators, 899, false, false),
            Sample::SHOWN
        );
        assert!(clock.frame(&mut indicators, 1000, false, false).alpha < 1.0);
        indicators.scrolled(node());
        assert_eq!(
            clock.frame(&mut indicators, 1010, false, false),
            Sample::SHOWN
        );
        assert_eq!(indicators.deadline(), Some(clock.at(1510)));
    }

    #[test]
    fn flash_fades_in_holds_and_fades_out_once() {
        let mut clock = Clock::new();
        let mut indicators = overlay();
        let first = clock.frame(&mut indicators, 0, true, false);
        assert_eq!(first.alpha.to_bits(), 0.0_f32.to_bits());
        assert!(first.animating);
        let rising = clock.frame(&mut indicators, 250, false, false);
        assert!((rising.alpha - 0.5).abs() < 1e-6);
        assert_eq!(
            clock.frame(&mut indicators, 500, false, false),
            Sample::SHOWN
        );
        assert_eq!(indicators.deadline(), Some(clock.at(1000)));
        assert!(clock.frame(&mut indicators, 1125, false, false).alpha < 0.51);
        assert_eq!(
            clock.frame(&mut indicators, 1250, false, false),
            Sample::HIDDEN
        );
        // A flash request for a shown indicator keeps its state.
        indicators.scrolled(node());
        clock.frame(&mut indicators, 2000, false, false);
        assert_eq!(
            clock.frame(&mut indicators, 2100, true, false),
            Sample::SHOWN
        );
        assert_eq!(indicators.deadline(), Some(clock.at(2500)));
    }

    #[test]
    fn hover_holds_a_shown_indicator_and_leaving_restarts_the_hold() {
        let mut clock = Clock::new();
        let mut indicators = overlay();
        // Hidden: the pointer over the strip shows nothing.
        assert!(!indicators.hover(Some(point(px(95.0), px(100.0)))));
        assert_eq!(
            clock.frame(&mut indicators, 0, false, false),
            Sample::HIDDEN
        );
        indicators.scrolled(node());
        clock.frame(&mut indicators, 0, false, false);
        // 17 pt strip along the right edge, the whole height.
        assert!(!indicators.hover(Some(point(px(82.0), px(150.0)))));
        assert!(indicators.hover(Some(point(px(84.0), px(150.0)))));
        assert_eq!(indicators.deadline(), None);
        assert_eq!(
            clock.frame(&mut indicators, 5000, false, false),
            Sample::SHOWN
        );
        assert!(indicators.hover(Some(point(px(50.0), px(150.0)))));
        assert_eq!(
            clock.frame(&mut indicators, 6000, false, false),
            Sample::SHOWN
        );
        assert_eq!(indicators.deadline(), Some(clock.at(6500)));
        // Leaving the window also releases the hold.
        assert!(indicators.hover(Some(point(px(90.0), px(10.0)))));
        assert!(indicators.hover(None));
        clock.frame(&mut indicators, 7000, false, false);
        assert_eq!(indicators.deadline(), Some(clock.at(7500)));
        // Hovering a fading indicator shows it again.
        assert!(clock.frame(&mut indicators, 7600, false, false).animating);
        assert!(indicators.hover(Some(point(px(90.0), px(10.0)))));
        assert_eq!(
            clock.frame(&mut indicators, 7650, false, false),
            Sample::SHOWN
        );
    }

    #[test]
    fn reduce_motion_skips_both_fades() {
        let mut clock = Clock::new();
        let mut indicators = overlay();
        assert_eq!(clock.frame(&mut indicators, 0, true, true), Sample::SHOWN);
        assert_eq!(
            clock.frame(&mut indicators, 999, false, true),
            Sample::SHOWN
        );
        assert_eq!(
            clock.frame(&mut indicators, 1000, false, true),
            Sample::HIDDEN
        );
        indicators.scrolled(node());
        assert_eq!(
            clock.frame(&mut indicators, 2000, false, true),
            Sample::SHOWN
        );
        assert_eq!(
            clock.frame(&mut indicators, 2500, false, true),
            Sample::HIDDEN
        );
        assert!(indicators.is_empty());
    }

    #[test]
    fn an_undrawn_indicator_is_forgotten_and_noted_activity_without_a_clock_shows() {
        let mut clock = Clock::new();
        let mut indicators = overlay();
        indicators.scrolled(node());
        clock.frame(&mut indicators, 0, false, false);
        clock.recording += 1;
        indicators.end_frame(clock.recording);
        assert!(indicators.is_empty());
        indicators.scrolled(node());
        let unstamped = indicators.sample(
            &area(false),
            Frame {
                now: None,
                recording: clock.recording,
                snap: false,
            },
        );
        assert_eq!(unstamped.alpha.to_bits(), 1.0_f32.to_bits());
        assert!(indicators.unstamped(), "the next frame stamps it");
        indicators.begin_recording();
        assert!(!indicators.unstamped());
        assert_eq!(indicators.deadline(), None);
        indicators.remove(node());
        assert!(indicators.is_empty());
    }
}
