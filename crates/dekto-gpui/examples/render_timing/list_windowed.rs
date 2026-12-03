//! `-- --windowed-only` runs only the List C shapes: windowed lists of 10k, 100k and 1M
//! logical rows with no row mounted until native asks, answered by an in-process
//! scripted responder that commits what the JS `List` would (row creates and destroys
//! plus one `list_rows` at the request's revision) before the next wheel step. Each
//! wheel step is one viewport (`fling_frame`, `jump_frame`); the answer's commit is
//! `mount_frame` and measurement continuations are `continuation_frame`. `wcounters`
//! rows count native posts apart from responder deliveries and answers, and count
//! wheel frames whose viewport showed a placeholder, both right after the wheel frame
//! and after the step's answers settled. `DEKTO_WINDOWED_SHAPE=<name>` runs one shape.
//! The run fails when a shape exceeds the mounted reservoir's node count, a prepend
//! moves the anchor row, held JS is not answered exactly once on release, or the
//! surface keeps requesting frames after settling; timing is never asserted.

use crate::bench::{Result, quantiles};
use crate::frames::{frame, input_frame, scaled};
use dekto_gpui::{headless::Headless, shapes};
use std::time::{Duration, Instant};

/// Logical row counts of every windowed shape.
pub(crate) const WINDOWED_ROWS: [u32; 3] = [10_000, 100_000, 1_000_000];
/// The logical row counts `--windowed-only` runs. The test counts stay above the
/// 512-row mounted reservoir and leave room for the held fling plus four viewports,
/// while keeping the three scroll-through shapes, linear in rows, affordable.
const ROWS: [u32; 3] = scaled(WINDOWED_ROWS, [600, 1_000, 1_600]);
/// Windows per windowed configuration; the first is discarded as warm-up.
pub(crate) const WINDOWED_WINDOWS: usize = 3;
/// Wheel steps of one fling, and their length: one 480pt viewport per frame.
const FLING_STEPS: usize = scaled(200, 12);
const FLING_STEP: f32 = 480.0;
/// Fling frames with JS held, before it is released.
const HELD_STEPS: usize = scaled(300, 20);
/// Scrollbar-style jumps per window.
const JUMPS: usize = scaled(48, 6);
/// Prepend edits per window, and rows each prepends.
const PREPENDS: usize = scaled(12, 3);
const PREPEND_ROWS: u32 = 1_000;
/// Hide-and-unhide pairs of `list_windowed_hide`.
const HIDE_TOGGLES: usize = scaled(40, 4);
/// Prepend commits of `list_windowed_splice`, and rows each prepends.
const SPLICE_COMMITS: usize = scaled(40, 4);
const SPLICE_ROWS: u32 = 10;
/// Quiet frames sampled per window after a fling settles.
const QUIET_FRAMES: usize = scaled(24, 4);
/// Frames one settle may draw before the harness reports a livelock.
pub(crate) const MAX_SETTLE_FRAMES: usize = 4_096;
/// The windowed lists' estimate; fixed lists use it as their item extent.
pub(crate) const WINDOWED_EXTENT: f64 = 25.0;

pub(crate) fn windowed_extent(measured: bool) -> shapes::WindowedExtent {
    if measured {
        shapes::WindowedExtent::Measured {
            estimate: WINDOWED_EXTENT,
            extent: shapes::varied_extent,
        }
    } else {
        shapes::WindowedExtent::Fixed(WINDOWED_EXTENT)
    }
}

/// Timings by metric, in first-recorded order, and deterministic counts of one shape.
#[derive(Default)]
pub(crate) struct WindowedMetrics {
    pub(crate) times: Vec<(&'static str, Vec<Duration>)>,
    /// Wheel frames, and those whose viewport showed a placeholder after the frame.
    wheel_frames: usize,
    placeholder_wheel_frames: usize,
    /// Wheel steps whose viewport still showed a placeholder after every answer and
    /// continuation of the step had been applied.
    placeholder_after_answer: usize,
    pub(crate) continuation_frames: usize,
    max_settle_frames: usize,
    max_nodes: usize,
    pub(crate) stats: shapes::ResponderStats,
    /// Shape-specific evidence, printed verbatim.
    pub(crate) extra: String,
}

impl WindowedMetrics {
    pub(crate) fn push(&mut self, metric: &'static str, sample: Duration) {
        match self.times.iter_mut().find(|(name, _)| *name == metric) {
            Some((_, samples)) => samples.push(sample),
            None => self.times.push((metric, vec![sample])),
        }
    }

    fn add_stats(&mut self, stats: shapes::ResponderStats) {
        self.stats.posts += stats.posts;
        self.stats.deliveries += stats.deliveries;
        self.stats.answers += stats.answers;
        self.stats.created += stats.created;
        self.stats.destroyed += stats.destroyed;
    }
}

/// One headless window of windowed lists, each answered by its scripted responder.
pub(crate) struct WindowedBench {
    pub(crate) window: Headless,
    pub(crate) lists: Vec<shapes::WindowedList>,
    /// Whether timings are recorded; false in the warm-up window.
    pub(crate) keep: bool,
}

impl WindowedBench {
    /// Mounts `lists` windowed lists of `rows` logical rows, stacked in the window,
    /// and settles them: the first request of each is answered and measured.
    fn new(rows: u32, measured: bool, lists: usize, metrics: &mut WindowedMetrics) -> Result<Self> {
        let mut window = Headless::new()?;
        let built =
            shapes::windowed_lists(rows, lists, window.root(), 0, windowed_extent(measured))?;
        for shape in &built {
            window.handle().submit(shape.batch.clone())?;
            frame(&mut window)?;
        }
        let mut bench = Self {
            window,
            lists: built,
            keep: false,
        };
        bench.settle(metrics)?;
        Ok(bench)
    }

    pub(crate) fn list(&self, index: usize) -> Result<&shapes::WindowedList> {
        Ok(self.lists.get(index).ok_or("no such windowed list")?)
    }

    pub(crate) fn record(
        &self,
        metrics: &mut WindowedMetrics,
        metric: &'static str,
        sample: Duration,
    ) {
        if self.keep {
            metrics.push(metric, sample);
        }
    }

    /// Delivers posted requests to the responders and applies every answer, each as
    /// one timed `mount_frame`, until no responder has anything to commit.
    fn deliver(&mut self, metrics: &mut WindowedMetrics) -> Result<usize> {
        let mut applied = 0;
        loop {
            let events = self.window.take_events();
            let mut answers = Vec::new();
            for list in &mut self.lists {
                list.responder.observe(&events);
                if let Some(batch) = list.responder.answer()? {
                    answers.push(batch);
                }
            }
            if answers.is_empty() {
                return Ok(applied);
            }
            for batch in answers {
                self.window.handle().submit(batch)?;
                let sample = frame(&mut self.window)?;
                self.record(metrics, "mount_frame", sample);
                applied += 1;
            }
            self.count_nodes(metrics)?;
        }
    }

    /// Answers requests and runs requested frames until nothing is posted or
    /// requested; each continuation frame is timed. Fails as a livelock after
    /// `MAX_SETTLE_FRAMES` continuation frames.
    fn settle(&mut self, metrics: &mut WindowedMetrics) -> Result<usize> {
        let mut frames = 0;
        loop {
            self.deliver(metrics)?;
            let before = self.window.frames();
            let start = Instant::now();
            let callbacks = self.window.next_frame();
            let elapsed = start.elapsed();
            if callbacks == 0 {
                if self.window.take_events().is_empty() {
                    if self.keep {
                        metrics.max_settle_frames = metrics.max_settle_frames.max(frames);
                    }
                    return Ok(frames);
                }
                return Err("a frame-less callback posted an event".into());
            }
            if self.window.frames() != before + 1 {
                return Err("a continuation must draw exactly one frame".into());
            }
            frames += 1;
            if self.keep {
                metrics.continuation_frames += 1;
            }
            self.record(metrics, "continuation_frame", elapsed);
            if frames > MAX_SETTLE_FRAMES {
                return Err(format!(
                    "windowed lists did not settle within {MAX_SETTLE_FRAMES} frames (livelock)"
                )
                .into());
            }
        }
    }

    /// One wheel event of `delta` points down list `index`, which must draw one frame.
    fn wheel(&mut self, index: usize, delta: f32) -> Result<Duration> {
        let list = self.list(index)?.list;
        input_frame(&mut self.window, |window| {
            window.scroll_node(list, 0.0, -delta);
        })
    }

    /// The list's exact main-axis offset.
    pub(crate) fn offset(&mut self, index: usize) -> Result<f64> {
        let list = self.list(index)?.list;
        Ok(self
            .window
            .precise_scroll_offset(list)
            .ok_or("windowed list does not scroll")?
            .y)
    }

    /// Whether the latest frame left any part of list `index`'s viewport without a
    /// painted mounted row, which is where it drew a placeholder.
    fn placeholder_visible(&mut self, index: usize) -> Result<bool> {
        let list = self.list(index)?;
        let id = list.list;
        let rows: Vec<_> = list.responder.mounted().collect();
        let viewport = self
            .window
            .painted_bounds(id)
            .ok_or("windowed list was not painted")?;
        let bottom = viewport.y + viewport.height;
        let mut covered = viewport.y;
        for row in rows {
            if let Some(bounds) = self.window.painted_bounds(row)
                && bounds.y <= covered + 0.01
            {
                covered = covered.max(bounds.y + bounds.height);
                if covered >= bottom - 0.01 {
                    return Ok(false);
                }
            }
        }
        Ok(true)
    }

    pub(crate) fn count_nodes(&mut self, metrics: &mut WindowedMetrics) -> Result<()> {
        let nodes = self.window.inspect(|tree| tree.nodes().count());
        // The root, each list, and at most 512 rows plus one pin per list.
        if nodes > 1 + self.lists.len() * 514 {
            return Err(format!("{nodes} nodes exceed the mounted reservoir").into());
        }
        metrics.max_nodes = metrics.max_nodes.max(nodes);
        Ok(())
    }

    /// A timed wheel step on list `index`, then every answer and continuation it
    /// causes, counting placeholder frames.
    fn step(
        &mut self,
        index: usize,
        delta: f32,
        metric: &'static str,
        metrics: &mut WindowedMetrics,
    ) -> Result<()> {
        let sample = self.wheel(index, delta)?;
        self.record(metrics, metric, sample);
        let placeholder = self.placeholder_visible(index)?;
        self.settle(metrics)?;
        let after = self.placeholder_visible(index)?;
        if self.keep {
            metrics.wheel_frames += 1;
            metrics.placeholder_wheel_frames += usize::from(placeholder);
            metrics.placeholder_after_answer += usize::from(after);
        }
        Ok(())
    }

    pub(crate) fn finish(self, metrics: &mut WindowedMetrics) {
        if self.keep {
            for list in &self.lists {
                metrics.add_stats(list.responder.stats());
            }
        }
    }
}

/// Where a fling of `steps` wheel steps starts: the middle of the estimated content,
/// moved up so that the fling ends at least two viewports before the end.
fn fling_start(rows: u32, steps: usize) -> Result<f32> {
    let total = f64::from(rows) * WINDOWED_EXTENT;
    let travel = f64::from(u32::try_from(steps)?) * f64::from(FLING_STEP);
    let start = (total / 2.0)
        .min(total - travel - 4.0 * f64::from(FLING_STEP))
        .max(0.0);
    // Offsets are below 2^25 points, which f32 holds to a quarter point at worst.
    #[expect(clippy::cast_possible_truncation, reason = "offsets fit f32 as stated")]
    Ok(start as f32)
}

/// `list_windowed_fixed` / `list_windowed_measured`: a fling of one viewport per frame
/// from the middle, then quiet frames over the settled list.
fn windowed_fling(rows: u32, measured: bool) -> Result<WindowedMetrics> {
    let mut metrics = WindowedMetrics::default();
    for sample in 0..WINDOWED_WINDOWS {
        let mut bench = WindowedBench::new(rows, measured, 1, &mut metrics)?;
        bench.wheel(0, fling_start(rows, FLING_STEPS)?)?;
        bench.settle(&mut metrics)?;
        bench.keep = sample > 0;
        for _ in 0..FLING_STEPS {
            bench.step(0, FLING_STEP, "fling_frame", &mut metrics)?;
        }
        for _ in 0..QUIET_FRAMES {
            let quiet = bench.window.render_pass();
            bench.record(&mut metrics, "quiet_frame", quiet);
        }
        let list = bench.list(0)?.list;
        if bench.keep
            && let Some(state) = bench.window.list_window(list)
        {
            metrics.extra = format!(
                "settled measured={} realized={} candidates={}",
                state.measured, state.realized, state.candidates
            );
        }
        bench.finish(&mut metrics);
    }
    Ok(metrics)
}

/// `list_windowed_jump`: scrollbar-style jumps to spread offsets across the list.
pub(crate) fn windowed_jump(rows: u32, measured: bool) -> Result<WindowedMetrics> {
    let mut metrics = WindowedMetrics::default();
    let span = f64::from(rows) * WINDOWED_EXTENT - 2.0 * f64::from(FLING_STEP);
    for sample in 0..WINDOWED_WINDOWS {
        let mut bench = WindowedBench::new(rows, measured, 1, &mut metrics)?;
        bench.keep = sample > 0;
        for jump in 1..=JUMPS {
            // Golden-ratio steps visit the whole list without repeating a region.
            let target = (f64::from(u32::try_from(jump)?) * 0.618_033_988_75).fract() * span;
            let delta = target - bench.offset(0)?;
            #[expect(clippy::cast_possible_truncation, reason = "offsets fit f32")]
            bench.step(0, delta as f32, "jump_frame", &mut metrics)?;
        }
        bench.finish(&mut metrics);
    }
    Ok(metrics)
}

/// `list_windowed_prepend`: prepends 1,000 rows above the viewport while scrolled to
/// the middle; times apply, layout and paint of the edit commit and checks that the
/// first painted row stays still.
fn windowed_prepend(rows: u32, measured: bool) -> Result<WindowedMetrics> {
    let mut metrics = WindowedMetrics::default();
    let mut displacement: f32 = 0.0;
    for sample in 0..WINDOWED_WINDOWS {
        let mut bench = WindowedBench::new(rows, measured, 1, &mut metrics)?;
        bench.wheel(0, fling_start(rows, 0)?)?;
        bench.settle(&mut metrics)?;
        bench.keep = sample > 0;
        for _ in 0..PREPENDS {
            let list = bench.list(0)?;
            let (id, rows): (_, Vec<_>) = (list.list, list.responder.mounted().collect());
            let top = bench
                .window
                .painted_bounds(id)
                .ok_or("windowed list was not painted")?
                .y;
            let mut anchor = None;
            for row in rows {
                if let Some(bounds) = bench.window.painted_bounds(row)
                    && bounds.y + bounds.height > top
                {
                    anchor = Some((row, bounds.y));
                    break;
                }
            }
            let (anchor, before) = anchor.ok_or("no painted row in the viewport")?;
            let edit = bench
                .lists
                .first_mut()
                .ok_or("no windowed list")?
                .responder
                .prepend(PREPEND_ROWS)?;
            bench.window.handle().submit(edit)?;
            let sample = frame(&mut bench.window)?;
            bench.record(&mut metrics, "prepend_frame", sample);
            let after = bench
                .window
                .painted_bounds(anchor)
                .ok_or("the anchor row left the window after a prepend")?
                .y;
            displacement = displacement.max((after - before).abs());
            if (after - before).abs() > 0.5 {
                return Err(format!("prepend moved the anchor row by {}pt", after - before).into());
            }
            bench.settle(&mut metrics)?;
        }
        bench.finish(&mut metrics);
    }
    metrics.extra = format!("max_anchor_displacement_pt={displacement:.3}");
    Ok(metrics)
}

/// `two_windowed_lists`: two measured windowed lists in one surface, flung in turn;
/// the surface must settle (no frame requested) after measuring.
fn two_windowed_lists(rows: u32) -> Result<WindowedMetrics> {
    let mut metrics = WindowedMetrics::default();
    for sample in 0..WINDOWED_WINDOWS {
        let mut bench = WindowedBench::new(rows, true, 2, &mut metrics)?;
        let start = fling_start(rows, FLING_STEPS)?;
        bench.wheel(0, start)?;
        bench.wheel(1, start / 2.0)?;
        bench.settle(&mut metrics)?;
        bench.keep = sample > 0;
        for step in 0..FLING_STEPS {
            bench.step(step % 2, FLING_STEP, "fling_frame", &mut metrics)?;
        }
        bench.settle(&mut metrics)?;
        if bench.window.next_frame() != 0 {
            return Err("two windowed lists still request frames after settling".into());
        }
        bench.finish(&mut metrics);
    }
    "settled next_frame()=0".clone_into(&mut metrics.extra);
    Ok(metrics)
}

/// The held-JS case: the responder is held for 300 fling frames, then released;
/// exactly one request must be delivered on release.
fn windowed_held(rows: u32, measured: bool) -> Result<WindowedMetrics> {
    let mut metrics = WindowedMetrics::default();
    let mut evidence = String::new();
    for sample in 0..WINDOWED_WINDOWS {
        let mut bench = WindowedBench::new(rows, measured, 1, &mut metrics)?;
        bench.wheel(0, fling_start(rows, HELD_STEPS)?)?;
        bench.settle(&mut metrics)?;
        bench.keep = sample > 0;
        let held = bench.list(0)?.responder.stats();
        bench
            .lists
            .first_mut()
            .ok_or("no windowed list")?
            .responder
            .hold(true);
        for _ in 0..HELD_STEPS {
            bench.step(0, FLING_STEP, "held_fling_frame", &mut metrics)?;
        }
        let during = bench.list(0)?.responder.stats();
        let responder = &mut bench.lists.first_mut().ok_or("no windowed list")?.responder;
        if during.deliveries != held.deliveries || !responder.pending() {
            return Err("a held responder must deliver nothing and keep the latest post".into());
        }
        responder.hold(false);
        let Some(batch) = responder.answer()? else {
            return Err("the latest held request must be answered on release".into());
        };
        if responder.pending() {
            return Err("release must deliver exactly one request".into());
        }
        bench.window.handle().submit(batch)?;
        let release = frame(&mut bench.window)?;
        bench.record(&mut metrics, "release_mount_frame", release);
        let released = bench.list(0)?.responder.stats();
        bench.settle(&mut metrics)?;
        let after = bench.list(0)?.responder.stats();
        if bench.keep {
            evidence = format!(
                "held_posts={} held_deliveries=0 release_deliveries={} posts_after_release={} deliveries_after_release={} placeholder_after_release={}",
                during.posts - held.posts,
                released.deliveries - during.deliveries,
                after.posts - released.posts,
                after.deliveries - released.deliveries,
                bench.placeholder_visible(0)?,
            );
        }
        bench.finish(&mut metrics);
    }
    metrics.extra = evidence;
    Ok(metrics)
}

/// Scroll-through: one window flings one viewport per frame from the top to the end
/// of a measured list, measuring every row it passes. Early and late frames are timed
/// apart, so a cost that grows with the remembered chunks shows as a gap. The
/// content length at the end is printed beside the style and estimate totals.
fn windowed_scroll_through(rows: u32) -> Result<WindowedMetrics> {
    let mut metrics = WindowedMetrics::default();
    let mut bench = WindowedBench::new(rows, true, 1, &mut metrics)?;
    bench.keep = true;
    let total_estimated = f64::from(rows) * WINDOWED_EXTENT;
    // Rows measure at most 29 points, so the end is reached within this many steps.
    let limit = usize::try_from(rows)? * 30 / 480;
    let list = bench.list(0)?.list;
    let mut steps = 0;
    let mut samples = Vec::new();
    let mut lengths = Vec::new();
    // Remembered bytes after each settled step: the largest seen, and per eighth of
    // the run, so a plateau under the 4 MiB list cap shows in the report.
    let mut remembered_max = 0;
    let mut remembered = Vec::new();
    let started = Instant::now();
    loop {
        let before = bench.window.frames();
        let start = Instant::now();
        bench.window.scroll_node(list, 0.0, -FLING_STEP);
        let sample = start.elapsed();
        if bench.window.frames() == before {
            break;
        }
        if bench.window.frames() != before + 1 {
            return Err("a wheel step must draw exactly one frame".into());
        }
        samples.push(sample);
        metrics.wheel_frames += 1;
        bench.settle(&mut metrics)?;
        steps += 1;
        let bytes = bench
            .window
            .list_remembered_bytes(list)
            .ok_or("windowed list has no remembered state")?;
        remembered_max = remembered_max.max(bytes);
        if steps % (limit / 8).max(1) == 0 {
            lengths.push(format!("{steps}:{:.0}", bench.offset(0)?));
            remembered.push(format!("{steps}:{bytes}"));
        }
        if steps > limit {
            return Err("scroll-through never reached the end".into());
        }
    }
    let elapsed = started.elapsed();
    // The first and last 2.5% of steps, apart from the rest.
    let edge = (samples.len() / 40).max(2);
    for (index, sample) in samples.iter().enumerate() {
        let metric = if index < edge {
            "through_early_frame"
        } else if index + edge >= samples.len() {
            "through_late_frame"
        } else {
            "through_frame"
        };
        bench.record(&mut metrics, metric, *sample);
    }
    let viewport = f64::from(
        bench
            .window
            .painted_bounds(list)
            .ok_or("windowed list was not painted")?
            .height,
    );
    bench.window.scroll_node(list, 0.0, -1.0e9);
    bench.settle(&mut metrics)?;
    let length = bench.offset(0)? + viewport;
    // Style heights summed, for comparison with the content length native reports.
    let styled: f64 = (0..usize::try_from(rows)?).map(shapes::varied_extent).sum();
    if bench.window.next_frame() != 0 {
        return Err("the scrolled-through list still requests frames".into());
    }
    metrics.extra = format!(
        "steps={steps} offsets={} wall_s={:.1} content_pt={length:.1} styled_rows_pt={styled:.1} estimated_pt={total_estimated:.1} remembered_max={remembered_max} remembered={} settled",
        lengths.join("/"),
        elapsed.as_secs_f64(),
        remembered.join("/")
    );
    bench.finish(&mut metrics);
    Ok(metrics)
}

/// `list_windowed_hide`: a measured list scrolled through to its end first, so its
/// remembered extents sit at the list cap, then ten steps back up; then
/// `HIDE_TOGGLES` pairs of commits that hide and unhide one mounted row
/// (`hide_frame`, `unhide_frame`), alternately the first row painted in the viewport
/// (the anchor: the next row keeps its place, and the row comes back there) and the
/// second (the first row stays still). Each is a commit that collapses or restores
/// one logical row and splices none. Fails when a row moves from where the anchor
/// keeps it.
fn windowed_hide(rows: u32) -> Result<WindowedMetrics> {
    use dekto_core::{Batch, Op, PROTOCOL_VERSION, Patch, PropsPatch};
    let mut metrics = WindowedMetrics::default();
    let (mut bench, steps, remembered) = scrolled_through(rows, &mut metrics)?;
    let list = bench.list(0)?.list;
    bench.keep = true;
    let mut displacement: f32 = 0.0;
    for toggle in 0..HIDE_TOGGLES {
        let top = bench
            .window
            .painted_bounds(list)
            .ok_or("windowed list was not painted")?
            .y;
        let mounted: Vec<_> = bench.list(0)?.responder.mounted().collect();
        let mut painted: Vec<_> = mounted
            .into_iter()
            .filter_map(|row| bench.window.painted_bounds(row).map(|bounds| (row, bounds)))
            .filter(|(_, bounds)| bounds.y + bounds.height > top)
            .collect();
        painted.sort_by(|(_, left), (_, right)| left.y.total_cmp(&right.y));
        let [(first, first_bounds), (second, second_bounds), ..] = painted[..] else {
            return Err("fewer than two rows painted in the viewport".into());
        };
        let (hidden, still, before) = if toggle % 2 == 0 {
            (first, second, second_bounds.y)
        } else {
            (second, first, first_bounds.y)
        };
        for (hide, metric) in [(true, "hide_frame"), (false, "unhide_frame")] {
            bench.window.handle().submit(Batch {
                version: PROTOCOL_VERSION,
                ops: vec![Op::Patch {
                    id: hidden,
                    props: PropsPatch {
                        hidden: Patch::Set(hide),
                        ..PropsPatch::default()
                    },
                }],
            })?;
            let sample = frame(&mut bench.window)?;
            bench.record(&mut metrics, metric, sample);
            // Hiding the anchor row moves the viewport's top into the row before
            // it, which then stays still when the row comes back, so the row comes
            // back where the next row was.
            let watched = if hide || toggle % 2 == 1 {
                still
            } else {
                hidden
            };
            let after = bench
                .window
                .painted_bounds(watched)
                .ok_or("the watched row left the window after a hide")?
                .y;
            displacement = displacement.max((after - before).abs());
            if (after - before).abs() > 0.5 {
                return Err(format!(
                    "toggle {toggle} (hide {hide}): a row moved by {}pt from where the anchor keeps it; first {first_bounds:?}, second {second_bounds:?}, viewport top {top}",
                    after - before
                )
                .into());
            }
            bench.settle(&mut metrics)?;
        }
    }
    metrics.extra = format!(
        "through_steps={steps} remembered={remembered} max_still_displacement_pt={displacement:.3}"
    );
    bench.finish(&mut metrics);
    Ok(metrics)
}

/// A measured windowed list scrolled through to its end, so its remembered extents
/// sit at the list cap, then ten steps back up and settled; with the steps taken and
/// the remembered bytes. Nothing is recorded.
fn scrolled_through(
    rows: u32,
    metrics: &mut WindowedMetrics,
) -> Result<(WindowedBench, usize, usize)> {
    let mut bench = WindowedBench::new(rows, true, 1, metrics)?;
    let list = bench.list(0)?.list;
    let limit = usize::try_from(rows)? * 30 / 480;
    let mut steps = 0;
    loop {
        let before = bench.window.frames();
        bench.window.scroll_node(list, 0.0, -FLING_STEP);
        if bench.window.frames() == before {
            break;
        }
        bench.settle(metrics)?;
        steps += 1;
        if steps > limit {
            return Err("scroll-through never reached the end".into());
        }
    }
    for _ in 0..10 {
        bench.wheel(0, -FLING_STEP)?;
        bench.settle(metrics)?;
    }
    let remembered = bench
        .window
        .list_remembered_bytes(list)
        .ok_or("windowed list has no remembered state")?;
    Ok((bench, steps, remembered))
}

/// `list_windowed_splice`: a measured list scrolled through to its end first, so its
/// remembered extents sit at the list cap, then ten steps back up; then
/// `SPLICE_COMMITS` commits that each prepend `SPLICE_ROWS` rows (`splice_frame`),
/// so every one splices a store of thousands of chunks. Fails when the first row
/// painted in the viewport moves.
fn windowed_splice(rows: u32) -> Result<WindowedMetrics> {
    let mut metrics = WindowedMetrics::default();
    let (mut bench, steps, remembered) = scrolled_through(rows, &mut metrics)?;
    let list = bench.list(0)?.list;
    bench.keep = true;
    let mut displacement: f32 = 0.0;
    for _ in 0..SPLICE_COMMITS {
        let top = bench
            .window
            .painted_bounds(list)
            .ok_or("windowed list was not painted")?
            .y;
        let mounted: Vec<_> = bench.list(0)?.responder.mounted().collect();
        let (anchor, before) = mounted
            .into_iter()
            .filter_map(|row| bench.window.painted_bounds(row).map(|bounds| (row, bounds)))
            .filter(|(_, bounds)| bounds.y + bounds.height > top)
            .min_by(|(_, left), (_, right)| left.y.total_cmp(&right.y))
            .map(|(row, bounds)| (row, bounds.y))
            .ok_or("no painted row in the viewport")?;
        let edit = bench
            .lists
            .first_mut()
            .ok_or("no windowed list")?
            .responder
            .prepend(SPLICE_ROWS)?;
        bench.window.handle().submit(edit)?;
        let sample = frame(&mut bench.window)?;
        bench.record(&mut metrics, "splice_frame", sample);
        let after = bench
            .window
            .painted_bounds(anchor)
            .ok_or("the anchor row left the window after a prepend")?
            .y;
        displacement = displacement.max((after - before).abs());
        if (after - before).abs() > 0.5 {
            return Err(format!("a prepend moved the anchor row by {}pt", after - before).into());
        }
        bench.settle(&mut metrics)?;
    }
    metrics.extra = format!(
        "through_steps={steps} remembered={remembered} max_anchor_displacement_pt={displacement:.3}"
    );
    bench.finish(&mut metrics);
    Ok(metrics)
}

pub(crate) fn print_windowed(
    rows: u32,
    shape: &str,
    metrics: &mut WindowedMetrics,
    p95s: &mut Vec<(String, &'static str, u32, f64)>,
) -> Result<()> {
    for (metric, samples) in &mut metrics.times {
        if samples.len() < 2 {
            continue;
        }
        let (median, p95) = quantiles(samples)?;
        println!(
            "test,{rows},{shape},windowed,{metric},{median:.3},{p95:.3},{}",
            samples.len()
        );
        p95s.push((shape.to_owned(), metric, rows, p95));
    }
    let stats = metrics.stats;
    println!(
        "wcounters,{rows},{shape},{},{},{},{},{},{},{},{},{},{},{}",
        stats.posts,
        stats.deliveries,
        stats.answers,
        metrics.wheel_frames,
        metrics.placeholder_wheel_frames,
        metrics.placeholder_after_answer,
        metrics.continuation_frames,
        metrics.max_settle_frames,
        metrics.max_nodes,
        stats.created,
        metrics.extra
    );
    Ok(())
}

/// Runs one windowed shape at a logical row count.
type WindowedShape = fn(u32) -> Result<WindowedMetrics>;

/// List C windowed shapes at 10k, 100k and 1M logical rows, answered in process.
pub(crate) fn report_windowed_lists() -> Result<()> {
    println!("text,nodes,shape,labels,metric,median_ms,p95_ms,samples");
    println!(
        "wcounters,rows,shape,posts,deliveries,answers,wheel_frames,placeholder_wheel_frames,placeholder_after_answer,continuation_frames,max_settle_frames,max_nodes,rows_created,evidence"
    );
    let only = std::env::var("DEKTO_WINDOWED_SHAPE").ok();
    let wanted = |shape: &str| only.as_deref().is_none_or(|only| only == shape);
    let mut p95s = Vec::new();
    for rows in ROWS {
        let runs: [(&str, WindowedShape); 8] = [
            ("list_windowed_fixed", |rows| windowed_fling(rows, false)),
            ("list_windowed_measured", |rows| windowed_fling(rows, true)),
            ("list_windowed_jump_fixed", |rows| {
                windowed_jump(rows, false)
            }),
            ("list_windowed_jump", |rows| windowed_jump(rows, true)),
            ("list_windowed_prepend_fixed", |rows| {
                windowed_prepend(rows, false)
            }),
            ("list_windowed_prepend", |rows| windowed_prepend(rows, true)),
            ("two_windowed_lists", two_windowed_lists),
            ("list_windowed_held", |rows| windowed_held(rows, true)),
        ];
        for (shape, run) in runs {
            if wanted(shape) {
                print_windowed(rows, shape, &mut run(rows)?, &mut p95s)?;
            }
        }
        if wanted("list_windowed_held_fixed") {
            print_windowed(
                rows,
                "list_windowed_held_fixed",
                &mut windowed_held(rows, false)?,
                &mut p95s,
            )?;
        }
        if wanted("list_windowed_hide") {
            print_windowed(
                rows,
                "list_windowed_hide",
                &mut windowed_hide(rows)?,
                &mut p95s,
            )?;
        }
        if wanted("list_windowed_splice") {
            print_windowed(
                rows,
                "list_windowed_splice",
                &mut windowed_splice(rows)?,
                &mut p95s,
            )?;
        }
        if wanted("list_windowed_through") {
            print_windowed(
                rows,
                "list_windowed_through",
                &mut windowed_scroll_through(rows)?,
                &mut p95s,
            )?;
        }
    }
    println!("ratio,shape,metric,p95_10k_ms,p95_1m_ms,1m_over_10k");
    let [smallest, _, largest] = ROWS;
    for (shape, metric, rows, large) in &p95s {
        if *rows != largest {
            continue;
        }
        if let Some((_, _, _, small)) = p95s
            .iter()
            .find(|(name, other, size, _)| name == shape && other == metric && *size == smallest)
        {
            println!(
                "ratio,{shape},{metric},{small:.3},{large:.3},{:.2}",
                large / small
            );
        }
    }
    Ok(())
}
