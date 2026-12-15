//! `-- --window-commit-only` times commits through the window router (mw-5): mounting
//! a 10,000-row scroll list (30,002 nodes, in the batches `shapes::scroll_list` splits
//! it into) and a paint-only background patch of 1,000 of its rows in one commit. Each
//! runs in the main window, where the router takes its fast path, and in a secondary
//! window a commit opened, where it splits every commit (the main window then draws an
//! empty root). A sample is `Headless::apply_next` for each batch of the step, so the
//! commit's application and the frames it draws, plus a frame of the window holding the
//! content when the commit drew none there; a mount sums its batches. CSV is
//! `path,rows,metric,median_ms,p95_ms,samples`. Gates: the fast path splits no commit;
//! the routed path splits each commit once, moves no node and walks at most each
//! changed node and its ancestors once per commit.

use crate::bench::{Result, print_row};
use crate::frames::scaled;
use dekto_core::{Batch, Color, Edges, NodeId, NonNegative, Op, Patch, PropsPatch, Style};
use dekto_gpui::headless::{Headless, RouterWork};
use dekto_gpui::shapes;
use std::time::{Duration, Instant};

const ROWS: usize = scaled(10_000, 60);
const UPDATED: usize = scaled(1_000, 20);
/// Sessions per path; each mounts once and then runs the updates.
const MOUNTS: usize = scaled(12, 3);
const MOUNT_WARMUP: usize = scaled(2, 1);
const UPDATES: usize = scaled(40, 3);
const UPDATE_WARMUP: usize = scaled(10, 1);
/// The secondary window's root.
const WINDOW_ROOT: u64 = 1;

/// A session whose content goes under the returned root: the main root, or a secondary
/// window's root that a commit opened and a surface draws, selected.
fn session(routed: bool) -> Result<(Headless, NodeId)> {
    let mut window = Headless::new()?;
    if !routed {
        let root = window.root();
        return Ok((window, root));
    }
    let root = NodeId::new(WINDOW_ROOT)?;
    let extent = |points| dekto_core::WindowExtent::new(points);
    window.handle().submit(Batch {
        version: dekto_core::PROTOCOL_VERSION,
        ops: vec![Op::OpenWindow {
            root,
            window: dekto_core::WindowSpec::new(extent(640.0)?, extent(480.0)?),
        }],
    })?;
    window.apply_next()?;
    window.open_window(root)?;
    window.select_window(root)?;
    Ok((window, root))
}

/// Applies the queued commits one by one, each with a frame of the selected window,
/// and returns their summed time.
fn commits(window: &mut Headless, count: usize) -> Result<Duration> {
    let mut total = Duration::ZERO;
    for _ in 0..count {
        let before = window.frames();
        let start = Instant::now();
        window.apply_next()?;
        if window.frames() == before {
            window.render_pass();
        }
        total += start.elapsed();
    }
    Ok(total)
}

/// A paint-only patch of the first `UPDATED` rows: the rows' own padding with a new
/// background.
fn recolour(rows: &[NodeId], shade: u8) -> Result<Batch> {
    let four = NonNegative::new(4.0)?;
    let ops = rows
        .iter()
        .take(UPDATED)
        .map(|&row| Op::Patch {
            id: row,
            props: PropsPatch {
                style: Patch::Set(
                    Style {
                        padding: Some(Edges::from([four; 4])),
                        background: Some(Color::from([shade, 242, 246, 255]).into()),
                        ..Style::default()
                    }
                    .into(),
                ),
                ..PropsPatch::default()
            },
        })
        .collect();
    Ok(Batch {
        version: dekto_core::PROTOCOL_VERSION,
        ops,
    })
}

/// The router gates for `commits` commits that changed `nodes` nodes in all.
fn gate(path: &str, work: RouterWork, commits: usize, nodes: usize) -> Result<()> {
    let fine = match path {
        "main" => work == RouterWork::default(),
        // The opening commit is split too. Each commit walks each changed node and the
        // window root's chain at most once: the list is three levels deep.
        _ => {
            work.splits == commits + 1
                && work.moved == 0
                && work.walk_steps <= nodes + 4 * (commits + 1)
        }
    };
    if fine {
        Ok(())
    } else {
        Err(format!("{path}: router work {work:?} over {commits} commits of {nodes} nodes").into())
    }
}

/// See the module documentation for `--window-commit-only`.
pub(crate) fn report_window_commits() -> Result<()> {
    println!("path,rows,metric,median_ms,p95_ms,samples");
    for (path, routed) in [("main", false), ("window", true)] {
        let mut mounts = Vec::new();
        let mut updates = Vec::new();
        for mount in 0..MOUNTS {
            let (mut window, root) = session(routed)?;
            let list = shapes::scroll_list(ROWS, root, 0)?;
            let batches = list.batches.len();
            let nodes = 2 + 3 * ROWS;
            for batch in list.batches {
                window.handle().submit(batch)?;
            }
            let elapsed = commits(&mut window, batches)?;
            if mount >= MOUNT_WARMUP {
                mounts.push(elapsed);
            }
            if mount + 1 < MOUNTS {
                gate(path, window.router_work(), batches, nodes)?;
                continue;
            }
            for update in 0..UPDATES {
                let shade = if update % 2 == 0 { 200 } else { 220 };
                window.handle().submit(recolour(&list.rows, shade)?)?;
                let elapsed = commits(&mut window, 1)?;
                if update >= UPDATE_WARMUP {
                    updates.push(elapsed);
                }
            }
            gate(
                path,
                window.router_work(),
                batches + UPDATES,
                nodes + UPDATES * UPDATED,
            )?;
            let first = list.rows.first().copied();
            if first.and_then(|row| window.painted_bounds(row)).is_none() {
                return Err(format!("{path}: the list's first row was not drawn").into());
            }
        }
        print_row(format_args!("{path},{ROWS},mount"), 4, &mut mounts)?;
        print_row(format_args!("{path},{UPDATED},update"), 4, &mut updates)?;
    }
    Ok(())
}
