//! `-- --sticky-focus-only` adds four alternating control/sticky rounds for
//! production key dispatch, adjacent Tab, forward/reverse gap waits and separate
//! mounting/landing frames, plus native accessibility Focus reveals. CSV counters
//! distinguish whole-frame selections from per-decision work (not isolated here).

use crate::bench::{Result, print_row};
use crate::frames::{frame, input_frame};
use crate::list_windowed::{MAX_SETTLE_FRAMES, WindowedMetrics};
use crate::sticky::{STICKY_ROUNDS, STICKY_ROWS, StickyShape};
use dekto_gpui::headless::Headless;
use std::time::{Duration, Instant};

#[cfg(test)]
mod tests;

/// Focus fixtures keep a distant header and a six-row reservoir in logical order.
/// Monotonic identities let mounting batches preserve every existing focus target.
struct FocusIdentity {
    row: dekto_core::NodeId,
    target: dekto_core::NodeId,
}

struct StickyFocusBench {
    window: Headless,
    shape: StickyShape,
    sticky: bool,
    header: u32,
    mounted: std::collections::BTreeSet<u32>,
    max_frame_selections: usize,
    max_key_frames: u64,
    identities: std::collections::BTreeMap<u32, FocusIdentity>,
    next_id: u64,
}

impl StickyFocusBench {
    fn list() -> Result<dekto_core::NodeId> {
        Ok(dekto_core::NodeId::new(65_536)?)
    }

    fn target(&self, row: u32) -> Result<dekto_core::NodeId> {
        Ok(self
            .identities
            .get(&row)
            .ok_or("missing focus fixture row")?
            .target)
    }

    fn allocate(&mut self) -> Result<dekto_core::NodeId> {
        self.next_id += 1;
        Ok(dekto_core::NodeId::new(self.next_id)?)
    }

    fn size(&self, main: f64, cross: f64) -> Result<dekto_core::Style> {
        use dekto_core::{Length, NonNegative, Style};
        let main = Length::Points(NonNegative::new(main)?);
        let cross = Length::Points(NonNegative::new(cross)?);
        Ok(Style {
            width: Some(if self.shape.horizontal { main } else { cross }),
            height: Some(if self.shape.horizontal { cross } else { main }),
            ..Style::default()
        })
    }

    fn new(shape: StickyShape, sticky: bool, boundary: bool) -> Result<Self> {
        use dekto_core::{Kind, Op, Props};
        let mut bench = Self {
            window: Headless::new()?,
            shape,
            sticky,
            header: (shape.rows / 2 / 100) * 100,
            mounted: std::collections::BTreeSet::new(),
            max_frame_selections: 0,
            max_key_frames: 0,
            identities: std::collections::BTreeMap::new(),
            next_id: 100_000,
        };
        let mut config = shape.config(sticky, &shape.headers())?;
        config.overscan = Some(dekto_core::Overscan::new(0.0)?);
        // Equal actual and estimated extents isolate focus from convergence; the
        // estimated backend still measures each newly admitted row through layout.
        config.extent = if shape.measured {
            dekto_core::ListExtent::Estimated(dekto_core::EstimatedItemExtent::new(20.0)?)
        } else {
            dekto_core::ListExtent::Fixed(dekto_core::ItemExtent::new(20.0)?)
        };
        let mut ops = vec![
            Op::Create {
                id: Self::list()?,
                kind: Kind::View(Props {
                    list: Some(Box::new(config)),
                    style: bench.size(100.0, 200.0)?.into(),
                    ..Props::default()
                }),
            },
            Op::Append {
                parent: bench.window.root(),
                child: Self::list()?,
            },
        ];
        let rows: Vec<_> = std::iter::once(bench.header)
            .chain(bench.header + 30..bench.header + 36)
            .chain((bench.header + 100..bench.header + 102).filter(|_| boundary))
            .collect();
        bench.add_rows(&rows, &mut ops)?;
        ops.push(bench.declaration(true)?);
        bench.commit(ops)?;
        bench.settle()?;
        bench.scroll_to(f64::from(bench.header + 30) * 20.0)?;
        bench.window.take_events();
        Ok(bench)
    }

    fn declaration(&self, initial: bool) -> Result<dekto_core::Op> {
        use dekto_core::{ListRowsRequest, ListRun, ListSplice, Op};
        let mut runs: Vec<ListRun> = Vec::new();
        for &row in &self.mounted {
            if let Some(last) = runs.last_mut()
                && last.start + last.count == row
            {
                last.count += 1;
            } else {
                runs.push(ListRun {
                    start: row,
                    count: 1,
                });
            }
        }
        if runs.len() > 3 || self.mounted.len() > 512 {
            return Err("focus fixture exceeded reservoir bounds".into());
        }
        Ok(Op::ListRows(Box::new(ListRowsRequest::new(
            Self::list()?,
            1,
            self.shape.rows,
            runs.into(),
            if initial {
                vec![ListSplice {
                    at: 0,
                    remove: 0,
                    insert: self.shape.rows,
                }]
                .into()
            } else {
                Box::default()
            },
        )?)))
    }

    fn add_rows(&mut self, rows: &[u32], ops: &mut Vec<dekto_core::Op>) -> Result<()> {
        use dekto_core::{Kind, Op, Props};
        for &row in rows {
            if !self.mounted.insert(row) {
                continue;
            }
            let id = self.allocate()?;
            let target = if row.is_multiple_of(100) {
                self.allocate()?
            } else {
                id
            };
            self.identities
                .insert(row, FocusIdentity { row: id, target });
            let header = row.is_multiple_of(100);
            ops.push(Op::Create {
                id,
                kind: Kind::View(Props {
                    focusable: (!header).into(),
                    style: self.size(20.0, 200.0)?.into(),
                    ..Props::default()
                }),
            });
            if header {
                let button = target;
                ops.extend([
                    Op::Create {
                        id: button,
                        kind: Kind::View(Props {
                            focusable: true.into(),
                            style: self.size(10.0, 10.0)?.into(),
                            ..Props::default()
                        }),
                    },
                    Op::Append {
                        parent: id,
                        child: button,
                    },
                ]);
            }
            ops.push(match self.mounted.range(row + 1..).next() {
                Some(&next) => Op::Insert {
                    parent: Self::list()?,
                    child: id,
                    before: self
                        .identities
                        .get(&next)
                        .ok_or("missing next fixture row")?
                        .row,
                },
                None => Op::Append {
                    parent: Self::list()?,
                    child: id,
                },
            });
        }
        Ok(())
    }

    fn commit(&mut self, ops: Vec<dekto_core::Op>) -> Result<Duration> {
        self.window.handle().submit(dekto_core::Batch {
            version: dekto_core::PROTOCOL_VERSION,
            ops,
        })?;
        frame(&mut self.window)
    }

    fn settle(&mut self) -> Result<()> {
        for _ in 0..MAX_SETTLE_FRAMES {
            if self.window.next_frame() == 0 {
                return Ok(());
            }
        }
        Err("focus fixture did not settle".into())
    }

    fn offset(&mut self) -> Result<f64> {
        let offset = self
            .window
            .precise_scroll_offset(Self::list()?)
            .ok_or("no focus list offset")?;
        Ok(if self.shape.horizontal {
            offset.x
        } else {
            offset.y
        })
    }

    fn scroll_to(&mut self, offset: f64) -> Result<()> {
        let delta = offset - self.offset()?;
        #[expect(
            clippy::cast_possible_truncation,
            reason = "fixture offsets are exact integer points below 2^24"
        )]
        let delta = delta as f32;
        let horizontal = self.shape.horizontal;
        let list = Self::list()?;
        input_frame(&mut self.window, |window| {
            window.scroll_node(
                list,
                if horizontal { -delta } else { 0.0 },
                if horizontal { 0.0 } else { -delta },
            );
        })?;
        self.settle()
    }

    fn focus(&mut self, row: u32) -> Result<Duration> {
        let target = self.target(row)?;
        let before = self.window.frames();
        let selections = self.window.sticky_work().selections;
        let elapsed = self.window.timed_focus_reveal(target);
        if self.window.frames() <= before {
            return Err(
                format!("focus reveal drew {} frames", self.window.frames() - before).into(),
            );
        }
        let work = self.window.sticky_work();
        self.max_frame_selections = self.max_frame_selections.max(work.selections - selections);
        let events = self.window.take_events();
        if !events
            .iter()
            .any(|event| event.node == target && event.kind == dekto_core::EventKind::Focus)
        {
            return Err(format!("focus request did not land on row {row}: {events:?}").into());
        }
        Ok(elapsed)
    }

    fn key(&mut self, reverse: bool) -> Result<FocusKeySample> {
        let modifiers = dekto_core::Modifiers {
            shift: reverse,
            ..Default::default()
        };
        let before = self.window.frames();
        let start = Instant::now();
        let dispatch = self.window.timed_key_down("tab", modifiers);
        let whole = start.elapsed();
        if self.window.frames() <= before {
            return Err(format!("Tab drew {} frames", self.window.frames() - before).into());
        }
        self.max_key_frames = self.max_key_frames.max(self.window.frames() - before);
        Ok(FocusKeySample { dispatch, whole })
    }
}

struct FocusKeySample {
    dispatch: Duration,
    whole: Duration,
}

fn sticky_focus_adjacent(
    bench: &mut StickyFocusBench,
    metrics: &mut WindowedMetrics,
) -> Result<()> {
    use dekto_core::EventKind;
    bench.focus(bench.header + 31)?;
    let sample = bench.key(false)?;
    metrics.push("adjacent_key", sample.whole);
    metrics.push("adjacent_dispatch", sample.dispatch);
    let target = bench.target(bench.header + 32)?;
    let events = bench.window.take_events();
    if !events
        .iter()
        .any(|event| event.node == target && event.kind == EventKind::Focus)
        || events
            .iter()
            .any(|event| matches!(event.kind, EventKind::ListRange(_)))
    {
        return Err(format!("adjacent Tab did not land without a request: {events:?}").into());
    }
    Ok(())
}

fn sticky_focus_gap(
    bench: &mut StickyFocusBench,
    reverse: bool,
    metrics: &mut WindowedMetrics,
) -> Result<()> {
    use dekto_core::EventKind;
    let source = if reverse {
        bench.header + 30
    } else {
        bench.header
    };
    let destination = if reverse { source - 1 } else { source + 1 };
    bench.focus(source)?;
    // Metadata-free focus naturally reveals the far pin. Restore the same scroll
    // geometry as sticky without changing focus before timing its gap traversal.
    if !reverse && !bench.sticky {
        bench.scroll_to(f64::from(bench.header + 30) * 20.0)?;
        bench.window.take_events();
    }
    let sample = bench.key(reverse)?;
    let label = if reverse {
        "reverse_gap_key"
    } else {
        "forward_gap_key"
    };
    metrics.push(label, sample.whole);
    metrics.push(
        if reverse {
            "reverse_gap_dispatch"
        } else {
            "forward_gap_dispatch"
        },
        sample.dispatch,
    );
    let events = bench.window.take_events();
    let ranges: Vec<_> = events
        .iter()
        .filter_map(|event| match event.kind {
            EventKind::ListRange(range) => Some(range),
            _ => None,
        })
        .collect();
    let [range] = ranges.as_slice() else {
        return Err(format!("gap must post exactly one request: {events:?}").into());
    };
    if range.start() > destination
        || range.end() <= destination
        || events
            .iter()
            .any(|event| matches!(event.kind, EventKind::Focus | EventKind::Blur))
    {
        return Err(format!("gap failed to wait for row {destination}: {events:?}").into());
    }
    sticky_focus_repeats(bench, source, reverse)?;
    let rows: Vec<_> = (range.start()..range.end()).collect();
    let mut ops = Vec::new();
    bench.add_rows(&rows, &mut ops)?;
    ops.push(bench.declaration(false)?);
    metrics.push(
        if reverse {
            "reverse_gap_landing"
        } else {
            "forward_gap_landing"
        },
        bench.commit(ops)?,
    );
    let landed = bench.window.take_events();
    let target = bench.target(destination)?;
    if !landed
        .iter()
        .any(|event| event.node == target && event.kind == EventKind::Focus)
        || landed
            .iter()
            .any(|event| matches!(event.kind, EventKind::ListRange(_)))
    {
        return Err(format!("mount did not land once without another range: {landed:?}").into());
    }
    bench.window.key(
        "tab",
        dekto_core::Modifiers {
            shift: reverse,
            ..Default::default()
        },
        false,
        false,
    );
    let source_id = bench.target(source)?;
    if !bench
        .window
        .take_events()
        .iter()
        .any(|event| event.node == source_id && matches!(event.kind, EventKind::KeyUp { .. }))
    {
        return Err("gap key-up lost original target".into());
    }
    metrics.stats.posts += 1;
    metrics.stats.answers += 1;
    Ok(())
}

fn sticky_focus_repeats(bench: &mut StickyFocusBench, source: u32, reverse: bool) -> Result<()> {
    use dekto_core::{EventKind, Modifiers};
    let modifiers = Modifiers {
        shift: reverse,
        ..Default::default()
    };
    for _ in 0..3 {
        let before = bench.window.frames();
        bench.window.key("tab", modifiers, true, true);
        let repeated = bench.window.take_events();
        let source_id = bench.target(source)?;
        if bench.window.frames() <= before
            || !repeated.iter().any(|event| {
                event.node == source_id && matches!(event.kind, EventKind::KeyDown { .. })
            })
            || repeated.iter().any(|event| {
                matches!(
                    event.kind,
                    EventKind::ListRange(_) | EventKind::Focus | EventKind::Blur
                )
            })
        {
            return Err(format!("repeat Tab did not stay consumed: {repeated:?}").into());
        }
    }
    Ok(())
}

fn sticky_focus_reveals(bench: &mut StickyFocusBench, metrics: &mut WindowedMetrics) -> Result<()> {
    bench.scroll_to(f64::from(bench.header + 31) * 20.0 + 10.0)?;
    bench.window.take_events();
    let elapsed = bench.focus(bench.header + 31)?;
    metrics.push("reveal_covered", elapsed);
    let expected = f64::from(bench.header + 31) * 20.0 - if bench.sticky { 20.0 } else { 0.0 };
    if (bench.offset()? - expected).abs() > 0.01 {
        return Err(format!(
            "covered reveal offset {}, expected {expected}",
            bench.offset()?
        )
        .into());
    }
    let elapsed = bench.focus(bench.header + 101)?;
    metrics.push("reveal_boundary", elapsed);
    let bounds = bench
        .window
        .painted_bounds(bench.target(bench.header + 101)?)
        .ok_or("boundary target was not painted")?;
    let start = if bench.shape.horizontal {
        bounds.x
    } else {
        bounds.y
    };
    let length = if bench.shape.horizontal {
        bounds.width
    } else {
        bounds.height
    };
    if start < 20.0 || start + length > 100.0 {
        return Err(format!("boundary reveal is outside usable viewport: {bounds:?}").into());
    }
    bench.scroll_to(f64::from(bench.header + 130) * 20.0)?;
    bench.window.take_events();
    let before = bench.offset()?;
    let elapsed = bench.focus(bench.header + 100)?;
    metrics.push("reveal_header", elapsed);
    if bench.sticky && (bench.offset()? - before).abs() > 0.01 {
        return Err("focus inside pinned header changed offset".into());
    }
    Ok(())
}

fn sticky_placeholder_reveal(bench: &mut StickyFocusBench) -> Result<Duration> {
    use dekto_core::EventKind;
    let row = bench.header + 10;
    if bench.mounted.contains(&row) {
        return Err("placeholder fixture unexpectedly mounted".into());
    }
    bench.window.take_events();
    let before = bench.window.frames();
    let elapsed = bench
        .window
        .timed_placeholder_reveal(StickyFocusBench::list()?, row);
    if bench.window.frames() <= before {
        return Err("placeholder ScrollIntoView drew no frame".into());
    }
    let expected = f64::from(row) * 20.0 - if bench.sticky { 20.0 } else { 0.0 };
    // The unmounted row has arithmetic geometry: this places its entire 20pt span
    // below the pinned 20pt header (at the viewport start for the plain control).
    if (bench.offset()? - expected).abs() > 0.01 {
        return Err(format!(
            "placeholder offset {}, expected {expected}",
            bench.offset()?
        )
        .into());
    }
    if bench.sticky {
        let bounds = bench
            .window
            .painted_bounds(bench.target(bench.header)?)
            .ok_or("placeholder reveal did not paint the pinned header descendant")?;
        let leading = if bench.shape.horizontal {
            bounds.x
        } else {
            bounds.y
        };
        if leading.abs() > 0.01 {
            return Err(format!("placeholder header was not pinned: {bounds:?}").into());
        }
    }
    let events = bench.window.take_events();
    let ranges: Vec<_> = events
        .iter()
        .filter_map(|event| match event.kind {
            EventKind::ListRange(range) => Some(range),
            _ => None,
        })
        .collect();
    let [range] = ranges.as_slice() else {
        return Err(format!("placeholder must post once: {events:?}").into());
    };
    if range.start() > row
        || range.end() <= row
        || events
            .iter()
            .any(|event| matches!(event.kind, EventKind::Focus | EventKind::Blur))
    {
        return Err(format!("placeholder request missed row or changed focus: {events:?}").into());
    }
    bench.settle()?;
    if bench
        .window
        .take_events()
        .iter()
        .any(|event| matches!(event.kind, EventKind::ListRange(_)))
    {
        return Err("placeholder repeated its request while unanswered".into());
    }
    Ok(elapsed)
}

fn sticky_reveal_gate(window: &Headless) -> Result<usize> {
    let work = window.sticky_reveal_work();
    if work.decisions == 0 || work.maximum > 3 {
        return Err(format!(
            "reveal decisions={} max placements={}",
            work.decisions, work.maximum
        )
        .into());
    }
    Ok(work.maximum)
}

fn sticky_focus_samples(shape: StickyShape, sticky: bool) -> Result<WindowedMetrics> {
    let mut kept = WindowedMetrics::default();
    let mut max_selections = 0;
    let mut max_key_frames = 0;
    let mut max_reveal_placements = 0;
    let mut max_placeholder_placements = 0;
    for sample in 0..16 {
        let mut metrics = WindowedMetrics::default();
        let mut bench = StickyFocusBench::new(shape, sticky, false)?;
        sticky_focus_adjacent(&mut bench, &mut metrics)?;
        max_key_frames = max_key_frames.max(bench.max_key_frames);
        max_reveal_placements = max_reveal_placements.max(sticky_reveal_gate(&bench.window)?);
        // Independent surfaces prevent a previous gap answer from filling this gap.
        for reverse in [false, true] {
            let mut bench = StickyFocusBench::new(shape, sticky, false)?;
            sticky_focus_gap(&mut bench, reverse, &mut metrics)?;
            max_key_frames = max_key_frames.max(bench.max_key_frames);
            max_reveal_placements = max_reveal_placements.max(sticky_reveal_gate(&bench.window)?);
        }
        let mut bench = StickyFocusBench::new(shape, sticky, true)?;
        sticky_focus_reveals(&mut bench, &mut metrics)?;
        max_selections = max_selections.max(bench.max_frame_selections);
        max_reveal_placements = max_reveal_placements.max(sticky_reveal_gate(&bench.window)?);
        let mut bench = StickyFocusBench::new(shape, sticky, false)?;
        // Reset setup's high-water mark to isolate the placeholder decision.
        let _ = bench.window.sticky_reveal_work();
        metrics.push("reveal_placeholder", sticky_placeholder_reveal(&mut bench)?);
        max_placeholder_placements =
            max_placeholder_placements.max(sticky_reveal_gate(&bench.window)?);
        if sample >= 4 {
            for (metric, values) in metrics.times {
                for value in values {
                    kept.push(metric, value);
                }
            }
            kept.stats.posts += metrics.stats.posts;
            kept.stats.answers += metrics.stats.answers;
        }
    }
    if sticky && (max_reveal_placements == 0 || max_placeholder_placements == 0) {
        return Err("sticky probes did not evaluate a placement".into());
    }
    kept.extra = format!(
        "requests={} answers={} consumed_repeats={} max_reveal_frame_selections={max_selections} max_key_frames={max_key_frames} max_reveal_decision_placements={max_reveal_placements} max_placeholder_decision_placements={max_placeholder_placements} placeholder_requests=12",
        kept.stats.posts,
        kept.stats.answers,
        kept.stats.answers * 3
    );
    Ok(kept)
}

pub(crate) fn report_sticky_focus() -> Result<()> {
    println!("focus,round,rows,measured,horizontal,sticky,metric,median_ms,p95_ms,samples");
    for &rows in STICKY_ROWS {
        for measured in [false, true] {
            for horizontal in [false, true] {
                if horizontal && rows != 10_000 {
                    continue;
                }
                let shape = StickyShape {
                    rows,
                    measured,
                    horizontal,
                    variant: "ordinary",
                    scale: 1,
                };
                for round in 0..STICKY_ROUNDS {
                    let load = std::process::Command::new("sysctl")
                        .args(["-n", "vm.loadavg"])
                        .output()?;
                    if !load.status.success() {
                        return Err("sysctl vm.loadavg failed".into());
                    }
                    println!(
                        "focus_load,{round},{rows},{measured},{horizontal},{}",
                        String::from_utf8(load.stdout)?.trim()
                    );
                    for sticky in if round % 2 == 0 {
                        [false, true]
                    } else {
                        [true, false]
                    } {
                        let mut metrics = sticky_focus_samples(shape, sticky)?;
                        for (metric, samples) in &mut metrics.times {
                            print_row(
                                format_args!(
                                    "focus,{round},{rows},{measured},{horizontal},{sticky},{metric}"
                                ),
                                6,
                                samples,
                            )?;
                        }
                        println!(
                            "focus_counters,{round},{rows},{measured},{horizontal},{sticky},{}",
                            metrics.extra
                        );
                    }
                }
            }
        }
    }
    Ok(())
}
