//! `-- --list-scroll-only` runs bounded imperative list-scroll shapes (SC5) over the
//! windowed lists of `--windowed-only`: index scrolls to jump targets at three alignments
//! (`list_scroll_index`, `_fixed` and `_sticky`), 1,000 appends at the end of a 5,000-row
//! list (`list_scroll_end_append`) and index scrolls in a mounted 20,000-row list
//! (`list_scroll_mounted`), beside the `list_windowed_jump_fixed` wheel baseline.
//! `scounters` rows count intents, solves, tree visits against their logarithmic bound,
//! prefix walks, placements, measured rows, settle frames and range posts.
//! `DEKTO_SCROLL_SHAPE=<name>` runs one shape. The run fails when a landing misses its
//! exact offset, a row paints outside the viewport, a frame posts more than one
//! `list_range`, the responder or a hold does not settle, or the list keeps requesting
//! frames; timing is never asserted.

use crate::bench::{Result, print_row};
use crate::frames::{scroll_frame, scroll_frame_gate};
use crate::list_windowed::{
    MAX_SETTLE_FRAMES, WINDOWED_EXTENT, WINDOWED_ROWS, WINDOWED_WINDOWS, WindowedBench,
    WindowedMetrics, print_windowed, windowed_extent, windowed_jump,
};
use crate::sticky::StickyShape;
use dekto_gpui::{headless::Headless, shapes};
use std::time::Instant;

/// `scroll_list` jumps per window of each `--list-scroll-only` index shape.
const SCROLL_JUMPS: usize = 48;

/// Commits of `list_scroll_end_append`, each one appended row plus `end`.
const END_APPENDS: usize = 1_000;

/// Commits of `list_scroll_end_append` discarded as warm-up.
const END_WARMUP: usize = 20;

/// Rows of `list_scroll_end_append`'s mounted measured list before the appends.
const END_ROWS: usize = 5_000;

/// Rows of `list_scroll_mounted`'s mounted fixed list.
const MOUNTED_SCROLL_ROWS: usize = 20_000;

/// Section markers of `list_scroll_index_sticky`, spread evenly over the rows.
const SCROLL_HEADERS: u32 = 10_000;

/// Continuation frames a measured hold may draw after its target mounts: 512
/// admissions at 32 measurements per frame, each row measured once (SCROLL-DESIGN §4.5).
const HOLD_SETTLE_FRAMES: usize = 16;

/// Intrinsic row computations one surface frame may make.
const FRAME_MEASUREMENTS: u64 = 32;

/// Placement evaluations one sticky alignment may make (SCROLL-DESIGN §4.4).
const STICKY_PLACEMENTS: usize = 3;

/// Alignments the index shapes cycle through.
const SCROLL_POSITIONS: [f64; 3] = [0.0, 0.5, 1.0];

/// The two alignments of `list_scroll_index_sticky`.
const STICKY_POSITIONS: [f64; 2] = [0.0, 0.5];

/// Logical row of index jump `jump` over `rows` rows: golden-ratio steps, as in
/// `windowed_jump`, kept 1% from both ends so no alignment clamps.
fn jump_row(rows: u32, jump: usize) -> Result<u32> {
    let margin = rows / 100;
    let span = f64::from(rows - 2 * margin - 1);
    let fraction = (f64::from(u32::try_from(jump)?) * 0.618_033_988_75).fract();
    // The product is in [0, span) with span below 2^24, so it fits u32 exactly.
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a non-negative value below 2^24"
    )]
    Ok(margin + (fraction * span) as u32)
}

/// Alignment of jump `jump`, cycling through `positions`.
fn jump_position(positions: &[f64], jump: usize) -> Result<f64> {
    Ok(*positions
        .get(jump % positions.len())
        .ok_or("no alignment")?)
}

/// One commit: `ops`, then one `scroll_list` request for `list`.
fn scroll_batch(
    list: dekto_core::NodeId,
    target: dekto_core::ScrollTarget,
    mut ops: Vec<dekto_core::Op>,
) -> dekto_core::Batch {
    ops.push(dekto_core::Op::ScrollList(dekto_core::ListScroll {
        id: list,
        target,
        animated: false,
    }));
    dekto_core::Batch {
        version: dekto_core::PROTOCOL_VERSION,
        ops,
    }
}

fn index_target(row: u32, position: f64) -> Result<dekto_core::ScrollTarget> {
    Ok(dekto_core::ScrollTarget::Index(
        dekto_core::IndexTarget::new(row, position, 0.0)?,
    ))
}

/// Counters of one `--list-scroll-only` shape: per-solve and per-intent maxima, each
/// checked against its bound as it is recorded.
#[derive(Default)]
struct ScrollCounters {
    intents: usize,
    /// Destinations solved for one intent: its placement plus hold re-solves.
    max_solves: usize,
    max_tree_visits: usize,
    /// The largest tree-visit bound any intent was checked against.
    tree_bound: usize,
    max_prefix_walks: usize,
    max_placements: usize,
    /// Intrinsic row computations from an intent's frame until it settled.
    max_measured: u64,
    /// Continuation frames from an intent's frame until nothing was requested.
    max_settle_frames: usize,
    /// `list_range` posts in an intent's own frame.
    max_scroll_posts: usize,
    /// `list_range` posts from an intent's frame until it settled.
    max_intent_posts: usize,
    chunks: usize,
    capacity: usize,
}

/// One intent's work, observed from its frame until it settled.
struct IntentWork {
    work: dekto_gpui::headless::ScrollWork,
    measured: u64,
    settle_frames: usize,
    scroll_posts: usize,
    intent_posts: usize,
    frames: usize,
}

#[derive(Clone, Copy)]
struct ScrollBounds {
    tree_visits: usize,
    prefix_walks: usize,
    solves: usize,
}

impl ScrollCounters {
    /// Records one intent and fails if any counter exceeds its bound: `tree_bound`
    /// tree visits and `prefix_bound` prefix walks per solve, `solve_bound` solves,
    /// `STICKY_PLACEMENTS` placements per solve, `FRAME_MEASUREMENTS` computations per
    /// drawn frame, `HOLD_SETTLE_FRAMES` continuation frames, one `list_range` post in
    /// the intent's frame (`scroll_posts`, zero for a mounted list) and at most one
    /// per drawn frame afterwards.
    fn record(
        &mut self,
        shape: &str,
        intent: &IntentWork,
        bounds: ScrollBounds,
        scroll_posts: usize,
    ) -> Result<()> {
        let ScrollBounds {
            tree_visits: tree_bound,
            prefix_walks: prefix_bound,
            solves: solve_bound,
        } = bounds;
        let work = intent.work;
        let exceeded = [
            (work.solves == 0 || work.solves > solve_bound, "solves"),
            (work.tree_visits > tree_bound, "tree visits"),
            (work.prefix_walks > prefix_bound, "prefix walks"),
            (work.placements > STICKY_PLACEMENTS, "placement evaluations"),
            (
                intent.measured > FRAME_MEASUREMENTS * u64::try_from(intent.frames)?,
                "rows measured",
            ),
            (
                intent.settle_frames > HOLD_SETTLE_FRAMES,
                "continuation frames",
            ),
            (intent.scroll_posts != scroll_posts, "posts in the frame"),
            (intent.intent_posts > intent.frames, "list_range posts"),
        ];
        if let Some((_, counter)) = exceeded.iter().find(|(failed, _)| *failed) {
            return Err(format!(
                "{shape}: {counter} exceed the bound: {work:?}, measured {}, {} continuation frames, {} posts in the frame, {} posts over {} frames, tree bound {tree_bound}",
                intent.measured,
                intent.settle_frames,
                intent.scroll_posts,
                intent.intent_posts,
                intent.frames
            )
            .into());
        }
        self.intents += 1;
        self.max_solves = self.max_solves.max(work.solves);
        self.max_tree_visits = self.max_tree_visits.max(work.tree_visits);
        self.tree_bound = self.tree_bound.max(tree_bound);
        self.max_prefix_walks = self.max_prefix_walks.max(work.prefix_walks);
        self.max_placements = self.max_placements.max(work.placements);
        self.max_measured = self.max_measured.max(intent.measured);
        self.max_settle_frames = self.max_settle_frames.max(intent.settle_frames);
        self.max_scroll_posts = self.max_scroll_posts.max(intent.scroll_posts);
        self.max_intent_posts = self.max_intent_posts.max(intent.intent_posts);
        Ok(())
    }

    fn print(&self, rows: usize, shape: &str) {
        println!(
            "scounters,{rows},{shape},{},{},{},{},{},{},{},{},{},{},{},{}",
            self.intents,
            self.max_solves,
            self.max_tree_visits,
            self.tree_bound,
            self.max_prefix_walks,
            self.max_placements,
            self.max_measured,
            self.max_settle_frames,
            self.max_scroll_posts,
            self.max_intent_posts,
            self.chunks,
            self.capacity
        );
    }
}

/// `ceil(log2 value)`, zero for zero and one.
fn ceil_log2(value: usize) -> usize {
    value.next_power_of_two().trailing_zeros() as usize
}

/// How a windowed `scroll_list` shape builds its list and aligns its targets.
#[derive(Clone, Copy)]
struct ScrollShape {
    measured: bool,
    sticky: bool,
    positions: &'static [f64],
}

/// Summary nodes one solve of `shape` may read in a summary tree of `capacity` leaves.
/// A fixed list without hidden rows is one Uniform chunk, so two descents (rank, row
/// info) plus slack: 2 * ceil(log2 C) + 4. A measured list adds the extent query's
/// descent: each of three descents visits one node per level of the capacity-leaf tree.
/// Include count/root reads: the one-chunk fixed solve reads five nodes, exceeding
/// §6.2's estimated four by one. Use allocated capacity because the summary tree
/// reserves empty leaves.
fn tree_bound(shape: ScrollShape, capacity: usize) -> usize {
    let levels = ceil_log2(capacity);
    // Descents per solve, each one `locate` of the logical rows: rank and row info for
    // a fixed list, start, row info and extent for a measured one, and the sticky
    // queries on top of the fixed two.
    let descents = if shape.sticky {
        2 + 1 + STICKY_PLACEMENTS * 6
    } else if shape.measured {
        3
    } else {
        2
    };
    // Under debug assertions `locate` asserts its row against `count()`, which reads
    // the summary root: one more node per descent and nothing else, the difference
    // measured against a build without them.
    let asserted = if cfg!(debug_assertions) { descents } else { 0 };
    asserted
        + if shape.sticky {
            // One marker extent query plus up to three placements, each with at most
            // six logical queries (leading/header/successor).
            2 * levels + 5 + (1 + STICKY_PLACEMENTS * 6) * (levels + 2)
        } else if shape.measured {
            3 * levels + 5
        } else {
            2 * levels + 5
        }
}

/// One settled window holding one windowed list of `rows` rows, with `SCROLL_HEADERS`
/// section headers declared when the shape is sticky.
fn scroll_bench(rows: u32, shape: ScrollShape) -> Result<WindowedBench> {
    let mut window = Headless::new()?;
    let mut lists =
        shapes::windowed_lists(rows, 1, window.root(), 0, windowed_extent(shape.measured))?;
    if shape.sticky {
        let step = usize::try_from((rows / SCROLL_HEADERS).max(1))?;
        let headers: Vec<u32> = (0..rows).step_by(step).collect();
        let config = StickyShape {
            rows,
            measured: shape.measured,
            horizontal: false,
            variant: "scroll",
            scale: 1,
        }
        .config(true, &headers)?;
        let list = lists.first_mut().ok_or("missing scripted list")?;
        for op in &mut list.batch.ops {
            if let dekto_core::Op::Create {
                kind: dekto_core::Kind::View(props),
                ..
            } = op
            {
                props.list = Some(Box::new(config.clone()));
            }
        }
    }
    for list in &lists {
        window.handle().submit(list.batch.clone())?;
        scroll_frame(&mut window)?;
    }
    let mut bench = WindowedBench {
        window,
        lists,
        keep: false,
    };
    scroll_settle(&mut bench, &mut WindowedMetrics::default())?;
    Ok(bench)
}

/// `list_range` events for `list` among `events`.
fn range_posts(events: &[dekto_core::Event], list: dekto_core::NodeId) -> usize {
    events
        .iter()
        .filter(|event| {
            event.node == list && matches!(event.kind, dekto_core::EventKind::ListRange(_))
        })
        .count()
}

/// The painted bounds of logical `row`, which the responder must have mounted.
fn mounted_row_bounds(
    bench: &mut WindowedBench,
    row: u32,
) -> Result<dekto_gpui::headless::PaintedBounds> {
    let responder = &bench.list(0)?.responder;
    let first = responder.first_mounted().ok_or("nothing mounted")?;
    let id = responder
        .mounted()
        .nth(usize::try_from(
            row.checked_sub(first).ok_or("target row is not mounted")?,
        )?)
        .ok_or("target row is not mounted")?;
    Ok(bench
        .window
        .painted_bounds(id)
        .ok_or("target row is not painted")?)
}

/// Checks that logical `row` landed where `position` aligns it: exactly by offset in a
/// fixed list, by its painted top in a measured one (within half a pixel (paint snaps to the scale-1 grid)), and
/// inside the viewport in a sticky one, whose headers move the alignment.
fn check_landing(
    bench: &mut WindowedBench,
    shape: ScrollShape,
    row: u32,
    position: f64,
    viewport: f64,
) -> Result<()> {
    let list = bench.list(0)?.list;
    let top = f64::from(
        bench
            .window
            .painted_bounds(list)
            .ok_or("list not painted")?
            .y,
    );
    let bounds = mounted_row_bounds(bench, row)?;
    let extent = if shape.measured {
        shapes::varied_extent(usize::try_from(row)?)
    } else {
        WINDOWED_EXTENT
    };
    let painted = f64::from(bounds.y) - top;
    if shape.sticky {
        if painted < -0.01 || painted + extent > viewport + 0.01 {
            return Err(format!("sticky row {row} at {painted} is outside the viewport").into());
        }
        return Ok(());
    }
    let expected = position * (viewport - extent);
    if !shape.measured {
        let offset = bench.offset(0)?;
        let exact = f64::from(row) * WINDOWED_EXTENT - expected;
        #[expect(
            clippy::float_cmp,
            reason = "fixed-list arithmetic promises exact logical offsets"
        )]
        if offset != exact {
            return Err(format!("row {row} at {position}: offset {offset}, not {exact}").into());
        }
    }
    // Painted coordinates snap to physical pixels; logical fixed offsets above
    // remain exact even when the expected centred coordinate is fractional.
    if (painted - expected).abs() > 0.51 {
        return Err(format!("row {row} at {position} painted at {painted}, not {expected}").into());
    }
    Ok(())
}

/// `list_scroll_index_fixed`, `list_scroll_index` and `list_scroll_index_sticky`:
/// golden-ratio `scroll_list` index jumps, each its own commit. `scroll_frame` is the
/// commit's frame; its one `list_range` is answered as JS would, and the answer's
/// `mount_frame` and the continuation frames until nothing is requested are the
/// settle (`settle_frames` counts the latter).
fn scroll_index(rows: u32, shape: ScrollShape) -> Result<(WindowedMetrics, ScrollCounters)> {
    let name = if shape.sticky {
        "list_scroll_index_sticky"
    } else if shape.measured {
        "list_scroll_index"
    } else {
        "list_scroll_index_fixed"
    };
    let mut metrics = WindowedMetrics::default();
    let mut counters = ScrollCounters::default();
    for sample in 0..WINDOWED_WINDOWS {
        let mut bench = scroll_bench(rows, shape)?;
        bench.keep = sample > 0;
        let list = bench.list(0)?.list;
        let viewport = f64::from(
            bench
                .window
                .painted_bounds(list)
                .ok_or("list not painted")?
                .height,
        );
        for jump in 1..=SCROLL_JUMPS {
            let row = jump_row(rows, jump)?;
            let position = jump_position(shape.positions, jump)?;
            bench.window.handle().submit(scroll_batch(
                list,
                index_target(row, position)?,
                Vec::new(),
            ))?;
            let _ = bench.window.take_scroll_work();
            let computed = bench
                .window
                .list_window(list)
                .ok_or("no list window")?
                .computations;
            let scroll = scroll_frame(&mut bench.window)?;
            bench.record(&mut metrics, "scroll_frame", scroll);
            let scroll_state = bench.window.list_scroll_state(list);
            if scroll_state.waiting || scroll_state.holding != shape.measured {
                return Err(format!("{name}: after the request's frame {scroll_state:?}").into());
            }
            let events = bench.window.take_events();
            let scroll_posts = range_posts(&events, list);
            let posts_before = bench.list(0)?.responder.stats().posts;
            bench
                .lists
                .first_mut()
                .ok_or("missing scripted list")?
                .responder
                .observe(&events);
            let answers_before = bench.list(0)?.responder.stats().answers;
            let settle_frames = scroll_settle(&mut bench, &mut metrics)?;
            let stats = bench.list(0)?.responder.stats();
            let work = bench.window.take_scroll_work();
            if bench.window.list_scroll_state(list).holding {
                return Err(format!("{name}: the hold outlived the settle").into());
            }
            check_landing(&mut bench, shape, row, position, viewport)?;
            let window = bench.window.list_window(list).ok_or("no list window")?;
            let chunks = bench
                .window
                .logical_chunks(list)
                .ok_or("not a windowed list")?;
            {
                let tree_bound = tree_bound(shape, chunks.capacity);
                let intent = IntentWork {
                    work,
                    measured: window.computations - computed,
                    settle_frames,
                    scroll_posts,
                    intent_posts: stats.posts - posts_before,
                    frames: 1 + settle_frames + (stats.answers - answers_before),
                };
                // A fixed list solves once; a measured hold re-solves after each
                // measurement pass, at most once per phase of a drawn frame.
                let solve_bound = if shape.measured { 8 * intent.frames } else { 1 };
                // Sticky placements walk no mounted index: windowed lists query
                // logical rows only.
                counters.record(
                    name,
                    &intent,
                    ScrollBounds {
                        tree_visits: tree_bound,
                        prefix_walks: 0,
                        solves: solve_bound,
                    },
                    1,
                )?;
                if !shape.sticky {
                    counters.chunks = counters.chunks.max(chunks.chunks);
                    counters.capacity = counters.capacity.max(chunks.capacity);
                }
            }
        }
        bench.finish(&mut metrics);
    }
    Ok((metrics, counters))
}

/// A lean mounted list's commits, its extent switched to `extent` in the creating op.
fn mounted_scroll_list(
    rows: usize,
    root: dekto_core::NodeId,
    extent: shapes::RowExtent,
    list_extent: dekto_core::ListExtent,
) -> Result<shapes::ScrollList> {
    let mut built = shapes::lean_list(rows, root, 0, &shapes::LeanRows::new(extent))?;
    let viewport = built.viewport;
    for batch in &mut built.batches {
        for op in &mut batch.ops {
            if let dekto_core::Op::Create {
                id,
                kind: dekto_core::Kind::View(props),
            } = op
                && *id == viewport
                && let Some(config) = props.list.as_mut()
            {
                config.extent = list_extent;
            }
        }
    }
    Ok(built)
}

/// Draws requested frames until none is requested; returns how many it drew.
fn drain_scroll_frames(window: &mut Headless) -> Result<usize> {
    let mut frames = 0;
    while window.next_frame() > 0 {
        scroll_frame_gate(window)?;
        frames += 1;
        if frames > HOLD_SETTLE_FRAMES {
            return Err("the list kept requesting frames (livelock)".into());
        }
    }
    Ok(frames)
}

fn mount_scroll_list(window: &mut Headless, built: &shapes::ScrollList) -> Result<f64> {
    for batch in &built.batches {
        window.handle().submit(batch.clone())?;
        window.apply_next()?;
    }
    drain_scroll_frames(window)?;
    let _ = window.take_events();
    Ok(f64::from(
        window
            .painted_bounds(built.viewport)
            .ok_or("list not painted")?
            .height,
    ))
}

/// `list_scroll_end_append`: a mounted measured list of 5,000 rows gets 1,000
/// commits, each one appended row plus `end`. `commit_frame` is the commit's frame;
/// `commit_total` adds its measurement continuation frames.
fn scroll_end_append() -> Result<(WindowedMetrics, ScrollCounters)> {
    let mut metrics = WindowedMetrics::default();
    let mut counters = ScrollCounters::default();
    let mut window = Headless::new()?;
    let built = mounted_scroll_list(
        END_ROWS,
        window.root(),
        shapes::varied_extent,
        dekto_core::ListExtent::Estimated(dekto_core::EstimatedItemExtent::new(WINDOWED_EXTENT)?),
    )?;
    let list = built.viewport;
    mount_scroll_list(&mut window, &built)?;
    let bottom = {
        let bounds = window.painted_bounds(list).ok_or("list not painted")?;
        bounds.y + bounds.height
    };
    for commit in 0..END_APPENDS {
        let index = END_ROWS + commit;
        let id = shapes::node(1 + index)?;
        let row = dekto_core::Op::Create {
            id,
            kind: dekto_core::Kind::View(dekto_core::Props {
                style: dekto_core::Style {
                    height: Some(dekto_core::Length::Points(dekto_core::NonNegative::new(
                        shapes::varied_extent(index),
                    )?)),
                    background: Some(dekto_core::Color::from([240, 242, 246, 255]).into()),
                    ..dekto_core::Style::default()
                }
                .into(),
                ..dekto_core::Props::default()
            }),
        };
        let append = dekto_core::Op::Append {
            parent: list,
            child: id,
        };
        window.handle().submit(scroll_batch(
            list,
            dekto_core::ScrollTarget::End,
            vec![row, append],
        ))?;
        let _ = window.take_scroll_work();
        let computed = window
            .list_window(list)
            .ok_or("no list window")?
            .computations;
        let start = Instant::now();
        let first = scroll_frame(&mut window)?;
        let settle_frames = drain_scroll_frames(&mut window)?;
        let total = start.elapsed();
        let work = window.take_scroll_work();
        if window.list_scroll_state(list).holding {
            return Err("list_scroll_end_append: the hold outlived the settle".into());
        }
        let appended = window
            .painted_bounds(id)
            .ok_or("appended row not painted")?;
        if (appended.y + appended.height - bottom).abs() > 0.01 {
            return Err(format!(
                "commit {commit}: appended row ends at {}, list at {bottom}",
                appended.y + appended.height
            )
            .into());
        }
        let events = window.take_events();
        let computations = window
            .list_window(list)
            .ok_or("no list window")?
            .computations;
        {
            if commit >= END_WARMUP {
                metrics.push("commit_frame", first);
                metrics.push("commit_total", total);
            }
            let intent = IntentWork {
                work,
                measured: computations - computed,
                settle_frames,
                scroll_posts: range_posts(&events, list),
                intent_posts: range_posts(&events, list),
                frames: 1 + settle_frames,
            };
            // `end` reads only the content length: no descent and no prefix walk.
            counters.record(
                "list_scroll_end_append",
                &intent,
                ScrollBounds {
                    tree_visits: 0,
                    prefix_walks: 0,
                    solves: 8 * intent.frames,
                },
                0,
            )?;
        }
    }
    Ok((metrics, counters))
}

/// `list_scroll_mounted`: golden-ratio index jumps over a 20,000-row mounted fixed
/// list. Each solve is one `logical_node` lookup plus one prefix walk, whatever the
/// sibling count, and the offset is exact.
fn scroll_mounted() -> Result<(WindowedMetrics, ScrollCounters)> {
    let mut metrics = WindowedMetrics::default();
    let mut counters = ScrollCounters::default();
    let rows = u32::try_from(MOUNTED_SCROLL_ROWS)?;
    for sample in 0..WINDOWED_WINDOWS {
        let mut window = Headless::new()?;
        let built = mounted_scroll_list(
            MOUNTED_SCROLL_ROWS,
            window.root(),
            shapes::uniform_extent,
            dekto_core::ListExtent::Fixed(dekto_core::ItemExtent::new(WINDOWED_EXTENT)?),
        )?;
        let list = built.viewport;
        let viewport = mount_scroll_list(&mut window, &built)?;
        for jump in 1..=SCROLL_JUMPS {
            let row = jump_row(rows, jump)?;
            let position = jump_position(&SCROLL_POSITIONS, jump)?;
            window
                .handle()
                .submit(scroll_batch(list, index_target(row, position)?, Vec::new()))?;
            let _ = window.take_scroll_work();
            let scroll = scroll_frame(&mut window)?;
            let settle_frames = drain_scroll_frames(&mut window)?;
            let work = window.take_scroll_work();
            let offset = window
                .precise_scroll_offset(list)
                .ok_or("list does not scroll")?
                .y;
            let exact = f64::from(row) * WINDOWED_EXTENT - position * (viewport - WINDOWED_EXTENT);
            #[expect(
                clippy::float_cmp,
                reason = "fixed-list arithmetic promises exact logical offsets"
            )]
            if offset != exact {
                return Err(
                    format!("row {row} at {position}: offset {offset}, not {exact}").into(),
                );
            }
            let events = window.take_events();
            {
                if sample > 0 {
                    metrics.push("scroll_frame", scroll);
                }
                let intent = IntentWork {
                    work,
                    measured: 0,
                    settle_frames,
                    scroll_posts: range_posts(&events, list),
                    intent_posts: range_posts(&events, list),
                    frames: 1 + settle_frames,
                };
                // No logical rows: no descent. One prefix walk ranks the target.
                counters.record(
                    "list_scroll_mounted",
                    &intent,
                    ScrollBounds {
                        tree_visits: 0,
                        prefix_walks: 1,
                        solves: 1,
                    },
                    0,
                )?;
            }
        }
    }
    Ok((metrics, counters))
}

/// `--list-scroll-only`: the SCROLL-DESIGN §6.3 shapes, beside the
/// `list_windowed_jump_fixed` wheel jumps they are compared with. Fails when any
/// counter exceeds its bound; timing is never asserted.
pub(crate) fn report_list_scroll() -> Result<()> {
    println!("text,nodes,shape,labels,metric,median_ms,p95_ms,samples");
    println!(
        "wcounters,rows,shape,posts,deliveries,answers,wheel_frames,placeholder_wheel_frames,placeholder_after_answer,continuation_frames,max_settle_frames,max_nodes,rows_created,evidence"
    );
    println!(
        "scounters,rows,shape,intents,max_solves,max_tree_visits,tree_visit_bound,max_prefix_walks,max_placements,max_rows_measured,max_settle_frames,max_scroll_frame_posts,max_intent_posts,chunks,capacity"
    );
    let only = std::env::var("DEKTO_SCROLL_SHAPE").ok();
    let wanted = |shape: &str| only.as_deref().is_none_or(|only| only == shape);
    let print = |rows: usize, shape: &str, metrics: &mut WindowedMetrics| -> Result<()> {
        for (metric, samples) in &mut metrics.times {
            print_row(
                format_args!("test,{rows},{shape},scroll,{metric}"),
                3,
                samples,
            )?;
        }
        Ok(())
    };
    let mut p95s = Vec::new();
    for rows in WINDOWED_ROWS {
        if wanted("list_windowed_jump_fixed") {
            print_windowed(
                rows,
                "list_windowed_jump_fixed",
                &mut windowed_jump(rows, false)?,
                &mut p95s,
            )?;
        }
        let shapes = [
            (
                "list_scroll_index_fixed",
                ScrollShape {
                    measured: false,
                    sticky: false,
                    positions: &SCROLL_POSITIONS,
                },
            ),
            (
                "list_scroll_index",
                ScrollShape {
                    measured: true,
                    sticky: false,
                    positions: &SCROLL_POSITIONS,
                },
            ),
            (
                "list_scroll_index_sticky",
                ScrollShape {
                    measured: false,
                    sticky: true,
                    positions: &STICKY_POSITIONS,
                },
            ),
        ];
        for (name, shape) in shapes {
            if wanted(name) {
                let (mut metrics, counters) = scroll_index(rows, shape)?;
                let rows = usize::try_from(rows)?;
                print(rows, name, &mut metrics)?;
                counters.print(rows, name);
            }
        }
    }
    if wanted("list_scroll_end_append") {
        let (mut metrics, counters) = scroll_end_append()?;
        print(END_ROWS, "list_scroll_end_append", &mut metrics)?;
        counters.print(END_ROWS, "list_scroll_end_append");
    }
    if wanted("list_scroll_mounted") {
        let (mut metrics, counters) = scroll_mounted()?;
        print(MOUNTED_SCROLL_ROWS, "list_scroll_mounted", &mut metrics)?;
        counters.print(MOUNTED_SCROLL_ROWS, "list_scroll_mounted");
    }
    Ok(())
}

/// SC5's responder checks each drawn frame rather than only cumulative work.
fn scroll_settle(bench: &mut WindowedBench, metrics: &mut WindowedMetrics) -> Result<usize> {
    let mut continuations = 0;
    let mut answers = 0;
    loop {
        let events = bench.window.take_events();
        let mut batches = Vec::new();
        for list in &mut bench.lists {
            if range_posts(&events, list.list) > 1 {
                return Err("more than one list_range per frame".into());
            }
            list.responder.observe(&events);
            if let Some(batch) = list.responder.answer()? {
                batches.push(batch);
            }
        }
        if !batches.is_empty() {
            for batch in batches {
                bench.window.handle().submit(batch)?;
                let elapsed = scroll_frame(&mut bench.window)?;
                bench.record(metrics, "mount_frame", elapsed);
                answers += 1;
                if answers > MAX_SETTLE_FRAMES {
                    return Err("responder did not settle".into());
                }
            }
            bench.count_nodes(metrics)?;
            continue;
        }
        let before = bench.window.frames();
        let start = Instant::now();
        if bench.window.next_frame() == 0 {
            return Ok(continuations);
        }
        let elapsed = start.elapsed();
        if bench.window.frames() != before + 1 {
            return Err("continuation must draw one frame".into());
        }
        scroll_frame_gate(&mut bench.window)?;
        continuations += 1;
        if continuations > HOLD_SETTLE_FRAMES {
            return Err("hold exceeded 16 continuation frames".into());
        }
        bench.record(metrics, "continuation_frame", elapsed);
    }
}
