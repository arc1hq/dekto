//! Visibility of overlay scroll indicators, as `AppKit`'s overlay scroller style shows
//! its knobs: hidden at rest, shown at once while content scrolls, held for a short
//! delay after the last scroll, then faded out. A scroll area that appears shows
//! nothing until it scrolls: on screen, `AppKit` shows no knob when a scroll view or its
//! window first appears (`docs/gpui/components/scroll-indicator.md`, SC-2).
//!
//! Only indicators that are not hidden have state, so a window at rest keeps this map
//! empty, reads no clock for it, arms no timer and requests no frame. The alpha of an
//! entry is a pure function of its latest activity, its hover and the frame's clock,
//! so a second recording of one frame draws the same value and a frame that arrives
//! late (an occluded window) catches up without replaying anything. The hold is waited
//! out by the surface's timer (`Surface::arm_indicator_timer`); frames are requested
//! only while an alpha moves.
//!
//! The timings were read from `AppKit` itself, without a screen
//! (`docs/gpui/components/scroll-indicator.md`, "Show, hold and fade"):
//! `NSScrollerImpPair` asks for the knob alpha 1 with duration 0 when content scrolls,
//! asks for alpha 0 with duration 0.25 s 0.5 s after the last scroll (or after a scroll
//! gesture ends). The sampled fade is S-shaped, about half way at its midpoint.
use dekto_core::NodeId;
use gpui::{Bounds, Pixels, Point};
use std::{
    collections::HashMap,
    time::{Duration, Instant},
};

/// How long an indicator stays fully shown after the latest scroll.
const HOLD: Duration = Duration::from_millis(500);

/// How long a hiding indicator takes to fade out.
const FADE_OUT: Duration = Duration::from_millis(250);

/// Width of the strip along a scroll area's edge that holds a shown indicator while
/// the pointer is over it: `AppKit`'s regular overlay scroller width on macOS 26
/// (`NSScroller.scrollerWidth(for: .regular, scrollerStyle: .overlay)`, read by the
/// probe).
const HOVER_STRIP: f32 = 17.0;

/// One indicator that is not hidden: its content scrolled, so it is shown at once and
/// held for `HOLD` after the latest scroll.
#[derive(Clone, Copy, Debug)]
struct Shown {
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
    /// The frame's clock; `None` when nothing animated as the frame began, which
    /// implies that no indicator has state.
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
            since: None,
            hovered: false,
            fading: false,
            strips: [None, None],
            drawn: 0,
        });
        entry.since = None;
        entry.fading = false;
    }

    /// Forgets `id`, which was destroyed.
    pub(super) fn remove(&mut self, id: NodeId) {
        if !self.shown.is_empty() {
            self.shown.remove(&id);
        }
    }

    /// What one recording draws for `area`'s indicators at `frame`: hidden unless its
    /// content scrolled, including the first frame that draws it.
    // Called once per drawn scroll area with overflow: inlined so an empty map costs
    // one test; the rest stays out of line.
    #[inline]
    pub(super) fn sample(&mut self, area: &Area, frame: Frame) -> Sample {
        if !self.overlay {
            return Sample::SHOWN;
        }
        if self.shown.is_empty() {
            return Sample::HIDDEN;
        }
        self.sample_shown(area, frame)
    }

    /// `sample` for a window where some indicator is shown.
    #[cold]
    #[inline(never)]
    fn sample_shown(&mut self, area: &Area, frame: Frame) -> Sample {
        let Some(entry) = self.shown.get_mut(&area.id) else {
            return Sample::HIDDEN;
        };
        entry.drawn = frame.recording;
        entry.strips = strips(area);
        let Some(now) = frame.now else {
            // Entries are made only by `scrolled`, which runs in event handlers, prepaint
            // and layout, never inside a recording; `Animations::begin_frame` and
            // `ensure_clock` read the clock before any recording while one exists.
            unreachable!("paint reads the clock before recording a shown indicator");
        };
        let since = *entry.since.get_or_insert(now);
        if entry.hovered {
            entry.fading = false;
            return Sample::SHOWN;
        }
        let elapsed = now.saturating_duration_since(since);
        if elapsed < HOLD {
            entry.fading = false;
            return Sample::SHOWN;
        }
        let fading = elapsed.saturating_sub(HOLD);
        if frame.snap || fading >= FADE_OUT {
            self.shown.remove(&area.id);
            return Sample::HIDDEN;
        }
        entry.fading = true;
        Sample {
            alpha: 1.0 - gpui::ease_in_out(fading.as_secs_f32() / FADE_OUT.as_secs_f32()),
            animating: true,
        }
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
            .filter_map(|entry| Some(entry.since? + HOLD))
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
mod tests;
