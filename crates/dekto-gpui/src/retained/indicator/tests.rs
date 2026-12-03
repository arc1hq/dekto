use super::*;
use gpui::{point, px, size};

fn node() -> NodeId {
    NodeId::new(65536).expect("test id")
}

fn viewport() -> Bounds<Pixels> {
    Bounds {
        origin: point(px(0.0), px(0.0)),
        size: size(px(100.0), px(200.0)),
    }
}

fn area() -> Area {
    Area {
        id: node(),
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
    fn frame(&mut self, indicators: &mut Indicators, milliseconds: u64, snap: bool) -> Sample {
        self.recording += 1;
        let sample = indicators.sample(
            &area(),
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
    assert_eq!(clock.frame(&mut indicators, 0, false), Sample::HIDDEN);
    assert!(indicators.is_empty());
    assert_eq!(indicators.deadline(), None);
    assert!(indicators.set_overlay(false));
    indicators.scrolled(node());
    assert!(indicators.is_empty());
    assert_eq!(clock.frame(&mut indicators, 0, false), Sample::SHOWN);
    assert!(indicators.is_empty());
}

#[test]
fn scroll_shows_at_once_holds_then_fades_out() {
    let mut clock = Clock::new();
    let mut indicators = overlay();
    indicators.scrolled(node());
    assert_eq!(indicators.deadline(), None, "not stamped before a frame");
    assert_eq!(clock.frame(&mut indicators, 0, false), Sample::SHOWN);
    assert_eq!(indicators.deadline(), Some(clock.at(500)));
    assert_eq!(clock.frame(&mut indicators, 499, false), Sample::SHOWN);
    let start = clock.frame(&mut indicators, 500, false);
    assert_eq!(start.alpha.to_bits(), 1.0_f32.to_bits());
    assert!(start.animating);
    assert_eq!(indicators.deadline(), None, "frames drive the fade");
    let middle = clock.frame(&mut indicators, 625, false);
    assert!((middle.alpha - 0.5).abs() < 1e-6);
    assert!(middle.animating);
    assert_eq!(clock.frame(&mut indicators, 750, false), Sample::HIDDEN);
    assert!(indicators.is_empty());
    assert_eq!(clock.frame(&mut indicators, 800, false), Sample::HIDDEN);
}

#[test]
fn continued_scrolling_restarts_the_hold_and_cancels_a_fade() {
    let mut clock = Clock::new();
    let mut indicators = overlay();
    indicators.scrolled(node());
    clock.frame(&mut indicators, 0, false);
    indicators.scrolled(node());
    assert_eq!(clock.frame(&mut indicators, 400, false), Sample::SHOWN);
    assert_eq!(indicators.deadline(), Some(clock.at(900)));
    assert_eq!(clock.frame(&mut indicators, 899, false), Sample::SHOWN);
    assert!(clock.frame(&mut indicators, 1000, false).alpha < 1.0);
    indicators.scrolled(node());
    assert_eq!(clock.frame(&mut indicators, 1010, false), Sample::SHOWN);
    assert_eq!(indicators.deadline(), Some(clock.at(1510)));
}

#[test]
fn a_first_drawn_area_is_hidden_and_leaves_no_state() {
    let mut clock = Clock::new();
    let mut indicators = overlay();
    // The first frame of a window at rest reads no clock.
    clock.recording += 1;
    let first = indicators.sample(
        &area(),
        Frame {
            now: None,
            recording: clock.recording,
            snap: false,
        },
    );
    indicators.end_frame(clock.recording);
    assert_eq!(first, Sample::HIDDEN);
    assert!(indicators.is_empty());
    assert_eq!(indicators.deadline(), None);
    for milliseconds in [0, 250, 500, 1000, 1250] {
        assert_eq!(
            clock.frame(&mut indicators, milliseconds, false),
            Sample::HIDDEN
        );
        assert!(indicators.is_empty());
    }
    assert_eq!(clock.frame(&mut indicators, 0, true), Sample::HIDDEN);
    assert!(indicators.is_empty());
}

#[test]
fn hover_holds_a_shown_indicator_and_leaving_restarts_the_hold() {
    let mut clock = Clock::new();
    let mut indicators = overlay();
    // Hidden: the pointer over the strip shows nothing.
    assert!(!indicators.hover(Some(point(px(95.0), px(100.0)))));
    assert_eq!(clock.frame(&mut indicators, 0, false), Sample::HIDDEN);
    indicators.scrolled(node());
    clock.frame(&mut indicators, 0, false);
    // 17 pt strip along the right edge, the whole height.
    assert!(!indicators.hover(Some(point(px(82.0), px(150.0)))));
    assert!(indicators.hover(Some(point(px(84.0), px(150.0)))));
    assert_eq!(indicators.deadline(), None);
    assert_eq!(clock.frame(&mut indicators, 5000, false), Sample::SHOWN);
    assert!(indicators.hover(Some(point(px(50.0), px(150.0)))));
    assert_eq!(clock.frame(&mut indicators, 6000, false), Sample::SHOWN);
    assert_eq!(indicators.deadline(), Some(clock.at(6500)));
    // Leaving the window also releases the hold.
    assert!(indicators.hover(Some(point(px(90.0), px(10.0)))));
    assert!(indicators.hover(None));
    clock.frame(&mut indicators, 7000, false);
    assert_eq!(indicators.deadline(), Some(clock.at(7500)));
    // Hovering a fading indicator shows it again.
    assert!(clock.frame(&mut indicators, 7600, false).animating);
    assert!(indicators.hover(Some(point(px(90.0), px(10.0)))));
    assert_eq!(clock.frame(&mut indicators, 7650, false), Sample::SHOWN);
}

#[test]
fn reduce_motion_skips_the_fade() {
    let mut clock = Clock::new();
    let mut indicators = overlay();
    assert_eq!(clock.frame(&mut indicators, 0, true), Sample::HIDDEN);
    indicators.scrolled(node());
    assert_eq!(clock.frame(&mut indicators, 2000, true), Sample::SHOWN);
    assert_eq!(indicators.deadline(), Some(clock.at(2500)));
    assert_eq!(clock.frame(&mut indicators, 2499, true), Sample::SHOWN);
    assert_eq!(clock.frame(&mut indicators, 2500, true), Sample::HIDDEN);
    assert!(indicators.is_empty());
}

#[test]
fn an_undrawn_indicator_is_forgotten_and_a_removed_one_too() {
    let mut clock = Clock::new();
    let mut indicators = overlay();
    indicators.scrolled(node());
    assert_eq!(clock.frame(&mut indicators, 0, false), Sample::SHOWN);
    clock.recording += 1;
    indicators.end_frame(clock.recording);
    assert!(indicators.is_empty());
    assert_eq!(clock.frame(&mut indicators, 10, false), Sample::HIDDEN);
    indicators.scrolled(node());
    assert_eq!(indicators.deadline(), None, "not stamped before a frame");
    indicators.remove(node());
    assert!(indicators.is_empty());
    assert_eq!(clock.frame(&mut indicators, 20, false), Sample::HIDDEN);
}
