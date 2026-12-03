//! `-- --wrap-grid-only` times scroll frames over a grid of 2,000 tiles in a
//! window-filling `ScrollView`, laid out two ways that put every tile in the same place
//! (`shapes::wrap_grid`): one content row that wraps its tiles (`wrap`), and a column of
//! single-line rows of ten (`rows`, the grid an app built before wrapping existed).
//! Paint binary-searches the children of a clipped container only while their
//! main-axis positions never go backwards. A wrapping row's next line starts again at
//! the left, so `wrap` tests the extent of every tile on every frame, where `rows`
//! searches its 200 rows and tests the ten tiles of each visible one.
//!
//! CSV is `shape,tiles,layout,metric,median_ms,p95_ms,samples` for the timing rows,
//! then `shape,tiles,layout,offset,painted,extent_reads` with the work of one scroll
//! frame at each of the two offsets the frames alternate between (`down` shows twelve
//! lines in part, `up` eleven). Gates: each wheel event draws exactly one frame, both
//! layouts paint the same tiles, and every frame at an offset does the same work. The
//! tile count is the same under `cargo test`, as the counters do not depend on the build.

use crate::bench::{Result, print_row};
use crate::frames::{MOUNT_WARMUP, UPDATE_WARMUP, UPDATES, WINDOWS};
use dekto_gpui::{
    headless::{Headless, RenderWork},
    shapes::{self, GRID_COLUMNS, GridLayout},
};
use std::time::{Duration, Instant};

/// Tiles in each grid: 200 lines of ten.
const TILES: usize = 2_000;

/// The paint work of one scroll frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct FrameWork {
    painted: u64,
    extent_reads: u64,
}

/// Scroll frames of one layout and the work of each.
struct GridSamples {
    frames: Vec<Duration>,
    work: Vec<FrameWork>,
    painted_tiles: Vec<usize>,
}

fn measure(layout: GridLayout) -> Result<GridSamples> {
    let mut samples = GridSamples {
        frames: Vec::new(),
        work: Vec::new(),
        painted_tiles: Vec::new(),
    };
    for sample in 0..WINDOWS {
        let mut window = Headless::new()?;
        let grid = shapes::wrap_grid(TILES, window.root(), layout)?;
        for batch in grid.batches {
            window.handle().submit(batch)?;
            window.apply_next()?;
        }
        // Start in the middle so both directions move: 44pt per line.
        let middle = f32::from(u16::try_from(TILES / GRID_COLUMNS / 2)?) * 44.0;
        if !window.scroll_node(grid.viewport, 0.0, -middle) {
            return Err("wrap grid was not painted".into());
        }
        for update in 0..2 * UPDATES {
            let delta = if update.is_multiple_of(2) {
                -37.0
            } else {
                37.0
            };
            let (before, work) = (window.frames(), window.render_work());
            let start = Instant::now();
            window.scroll_node(grid.viewport, 0.0, delta);
            let elapsed = start.elapsed();
            if window.frames() != before + 1 {
                return Err("a scroll event must draw exactly one frame".into());
            }
            let RenderWork {
                painted,
                extent_reads,
                ..
            } = window.render_work();
            samples.work.push(FrameWork {
                painted: painted - work.painted,
                extent_reads: extent_reads - work.extent_reads,
            });
            if sample >= MOUNT_WARMUP && update >= 2 * UPDATE_WARMUP {
                samples.frames.push(elapsed);
            }
        }
        if sample == 0 {
            samples.painted_tiles = grid
                .rows
                .iter()
                .enumerate()
                .filter(|(_, tile)| window.painted_bounds(**tile).is_some())
                .map(|(index, _)| index)
                .collect();
        }
    }
    Ok(samples)
}

/// See the module documentation for `--wrap-grid-only`.
pub(crate) fn report_wrap_grid() -> Result<()> {
    println!("shape,tiles,layout,metric,median_ms,p95_ms,samples");
    let mut painted = Vec::new();
    let mut work = Vec::new();
    for layout in [GridLayout::Wrap, GridLayout::Rows] {
        let mut samples = measure(layout)?;
        print_row(
            format_args!("wrap_grid,{TILES},{},scroll_frame", layout.name()),
            3,
            &mut samples.frames,
        )?;
        let (Some(&down), Some(&up)) = (samples.work.first(), samples.work.get(1)) else {
            return Err("no scroll frames".into());
        };
        // Frames alternate between two offsets; each offset costs the same every time.
        if samples.work.chunks(2).any(|pair| {
            pair.first() != Some(&down) || pair.get(1).is_some_and(|&frame| frame != up)
        }) {
            return Err(format!("{} frames differ: {:?}", layout.name(), samples.work).into());
        }
        painted.push(samples.painted_tiles);
        work.push((layout, [("down", down), ("up", up)]));
    }
    if painted.first() != painted.get(1) || painted.first().is_none_or(Vec::is_empty) {
        return Err(format!("the two layouts painted different tiles: {painted:?}").into());
    }
    println!("shape,tiles,layout,offset,painted,extent_reads");
    for (layout, offsets) in work {
        for (
            offset,
            FrameWork {
                painted,
                extent_reads,
            },
        ) in offsets
        {
            println!(
                "wrap_grid,{TILES},{},{offset},{painted},{extent_reads}",
                layout.name()
            );
        }
    }
    Ok(())
}
