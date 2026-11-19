//! Every timed sample is a whole notify-to-drawn frame. GPUI's test harness draws dirty
//! windows when an update returns, so timing `apply_next` covers commit application,
//! derived-state update, layout, prepaint and paint of exactly one frame; the harness
//! checks that one frame was drawn. "No change" times a forced redraw of an unchanged
//! tree. Excludes GPU presentation; glyph rasterization only with `--platform-text`.

use crate::bench::Result;
use std::time::{Duration, Instant};
use tansy_gpui::headless::Headless;

/// `full` in the benchmark, `test` under `cargo test`, which runs every mode's gates at
/// sizes the debug test suite affords. The benchmark binary sees only `full`, so its
/// shapes, warm-ups and sample counts do not depend on the test build.
pub(crate) const fn scaled<T: Copy>(full: T, test: T) -> T {
    if cfg!(test) { test } else { full }
}

/// Windows per configuration; each mounts once and then runs `UPDATES` of each kind.
pub(crate) const WINDOWS: usize = scaled(25, 3);
/// Windows whose mount is discarded as warm-up.
pub(crate) const MOUNT_WARMUP: usize = scaled(5, 1);
/// Updates of each kind per window; the first `UPDATE_WARMUP` are discarded.
pub(crate) const UPDATES: usize = 6;
pub(crate) const UPDATE_WARMUP: usize = 2;

/// Applies the next queued commit and returns the time to the drawn frame.
pub(crate) fn frame(window: &mut Headless) -> Result<Duration> {
    let before = window.frames();
    let start = Instant::now();
    window.apply_next()?;
    let elapsed = start.elapsed();
    if window.frames() != before + 1 {
        return Err("a commit must draw exactly one frame".into());
    }
    Ok(elapsed)
}

/// Times `input`, which must draw exactly one frame.
pub(crate) fn input_frame(
    window: &mut Headless,
    input: impl FnOnce(&mut Headless),
) -> Result<Duration> {
    let before = window.frames();
    let start = Instant::now();
    input(window);
    let elapsed = start.elapsed();
    if window.frames() != before + 1 {
        return Err(format!(
            "an input must draw exactly one frame: before {before}, after {}",
            window.frames()
        )
        .into());
    }
    Ok(elapsed)
}

/// Check actual per-frame budgets, including mounting and every continuation.
pub(crate) fn scroll_frame_gate(window: &mut Headless) -> Result<()> {
    let work = window.sticky_work();
    if work.computations > 32 || work.admitted > 512 {
        return Err(format!("scroll frame exceeds measurement/admission budget: {work:?}").into());
    }
    Ok(())
}

pub(crate) fn scroll_frame(window: &mut Headless) -> Result<Duration> {
    let elapsed = frame(window)?;
    scroll_frame_gate(window)?;
    Ok(elapsed)
}
