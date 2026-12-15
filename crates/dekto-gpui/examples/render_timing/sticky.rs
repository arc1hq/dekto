//! `-- --sticky-only` runs fixed/measured sectioned List C scripts at 10k/100k/1M
//! rows, 100/1k/10k headers, both backing scales and horizontal 10k controls.
//! Four rounds alternate metadata-free and sticky runs with identical scripted
//! reservoir pins. CSV includes median/p95 whole frames, isolated a11y publication,
//! selection comparisons, mounted/logical prefix queries, budgets and requests.
//! Gates fail on repeated identical requests, more than three reservoir runs,
//! more than 32 intrinsic computations or 512 admissions, logarithmic selection
//! work, or a stalled responder that does not answer exactly once on release.
//! Timings exclude GPU presentation and remain observational, with no timing gate.
//! `-- --sticky-extra-row` restricts this to ordinary vertical scale-1 shapes and
//! paints an equivalent absolute row in metadata-free controls. Measured controls
//! retain the initial 35pt height; subtree and quad counts match later headers.

use crate::bench::{Result, print_row};
use crate::frames::{frame, input_frame, scaled};
use crate::list_windowed::{
    MAX_SETTLE_FRAMES, WINDOWED_ROWS, WindowedBench, WindowedMetrics, windowed_extent,
};
use dekto_gpui::{headless::Headless, shapes};
use std::time::{Duration, Instant};

#[cfg(test)]
mod tests;

/// The logical row counts `--sticky-only` and `--sticky-focus-only` run. The test runs
/// one, which still holds the 5,000 leading markers and the 125,010pt jump of
/// `empty_sections` and is the count the horizontal shapes run at; the work gates
/// stay computed from the headers actually declared.
pub(crate) const STICKY_ROWS: &[u32] = scaled(&WINDOWED_ROWS, &[10_000]);

/// Rounds per shape; even and odd rounds run the metadata-free control and the sticky
/// list in opposite orders. The order only balances timing, so the test runs one.
pub(crate) const STICKY_ROUNDS: usize = scaled(4, 1);

/// One-point wheel steps over the pinned header, and the first `QUIET_WARMUP` of them,
/// which are not recorded.
const QUIET_STEPS: usize = scaled(32, 6);

const QUIET_WARMUP: usize = scaled(8, 2);

/// Five-point wheel steps of the boundary sweep from 1,900pt. The test count still
/// passes row 100, at 2,500pt fixed and about 2,430pt measured.
const BOUNDARY_STEPS: usize = scaled(160, 130);

/// Viewport-length wheel steps in each direction after the boundary sweep.
const FLINGS: usize = scaled(20, 4);

/// Viewport-length wheel steps of `stalled` while the responder is held.
const STALLED_STEPS: usize = scaled(24, 6);

/// Section prepends of `prepend`, section deletions of `delete_active` and header
/// corrections of `correction`, each settled before the next.
const PREPEND_EDITS: usize = scaled(12, 3);

const DELETE_EDITS: u64 = scaled(12, 3);

const CORRECTIONS: usize = scaled(12, 4);

/// One-point accessibility scroll samples per publication mode, and the first
/// `A11Y_WARMUP` of them, which are not recorded.
const A11Y_SAMPLES: usize = scaled(32, 6);

const A11Y_WARMUP: usize = scaled(8, 2);

/// Section scripts share the List C responder; the synthetic focus slot carries the
/// predecessor pin because these scripts never request keyboard focus.
#[derive(Clone, Copy, Debug)]
pub(crate) struct StickyShape {
    pub(crate) rows: u32,
    pub(crate) measured: bool,
    pub(crate) horizontal: bool,
    pub(crate) variant: &'static str,
    pub(crate) scale: u8,
}

impl StickyShape {
    pub(crate) fn headers(self) -> Vec<u32> {
        if self.variant == "empty_sections" {
            (0..5_000).chain((5_000..self.rows).step_by(100)).collect()
        } else {
            (0..self.rows).step_by(100).collect()
        }
    }

    pub(crate) fn config(self, sticky: bool, headers: &[u32]) -> Result<dekto_core::ListConfig> {
        use dekto_core::{ListAxis, ListConfig, ListRowKind, ListRowMetadata};
        let mut config = ListConfig {
            outline: false,
            reorder: false,
            selection: None,
            windowed: true,
            axis: if self.horizontal {
                ListAxis::Horizontal
            } else {
                ListAxis::Vertical
            },
            extent: if self.measured {
                dekto_core::ListExtent::Estimated(dekto_core::EstimatedItemExtent::new(25.0)?)
            } else {
                dekto_core::ListExtent::Fixed(dekto_core::ItemExtent::new(
                    if self.variant == "tall_header" {
                        900.0
                    } else {
                        25.0
                    },
                )?)
            },
            overscan: None,
            row_metadata: dekto_core::ListMetadata::default(),
            stick_to_end: false,
        };
        if sticky {
            let entries = headers
                .iter()
                .map(|&row| ListRowMetadata::new(row, ListRowKind::Header, true))
                .collect::<std::result::Result<Vec<_>, _>>()?;
            config.row_metadata = dekto_core::ListMetadata::new(&entries)?;
        }
        Ok(config)
    }
}

struct StickyBench {
    bench: WindowedBench,
    shape: StickyShape,
    sticky: bool,
    headers: Vec<u32>,
    previous_request: Option<dekto_core::ListRange>,
    mounted_runs: usize,
    mounted_rows: usize,
    mounted_logical: std::collections::BTreeMap<u32, dekto_core::NodeId>,
    max_realized: usize,
    max_admitted: usize,
    max_comparisons: usize,
    max_computations: usize,
    prefix_start: usize,
    selection_start: usize,
    logical_prefix_start: usize,
}

impl StickyBench {
    fn new(shape: StickyShape, sticky: bool) -> Result<Self> {
        let mut window = Headless::new()?;
        window.set_scale_factor(f32::from(shape.scale))?;
        let mut lists = shapes::windowed_lists(
            shape.rows,
            1,
            window.root(),
            usize::from(
                !sticky && std::env::args().any(|argument| argument == "--sticky-extra-row"),
            ),
            windowed_extent(shape.measured),
        )?;
        let list = lists.first_mut().ok_or("missing scripted list")?;
        let headers = shape.headers();
        for op in &mut list.batch.ops {
            if let dekto_core::Op::Create {
                kind: dekto_core::Kind::View(props),
                ..
            } = op
            {
                props.list = Some(Box::new(shape.config(sticky, &headers)?));
            }
        }
        if !sticky && std::env::args().any(|argument| argument == "--sticky-extra-row") {
            add_sticky_probe_row(&mut list.batch, window.root(), shape)?;
        }
        let work = window.sticky_work();
        window.handle().submit(list.batch.clone())?;
        frame(&mut window)?;
        let mut result = Self {
            bench: WindowedBench {
                window,
                lists,
                keep: true,
            },
            shape,
            sticky,
            headers,
            previous_request: None,
            mounted_runs: 0,
            mounted_rows: 0,
            mounted_logical: std::collections::BTreeMap::new(),
            max_realized: 0,
            max_admitted: 0,
            max_comparisons: 0,
            max_computations: 0,
            prefix_start: work.prefix_walks,
            selection_start: work.selections,
            logical_prefix_start: work.logical_prefix_queries,
        };
        result.settle(&mut WindowedMetrics::default())?;
        Ok(result)
    }

    fn gates(&mut self) -> Result<()> {
        let work = self.bench.window.sticky_work();
        let logarithm = (self.headers.len() + 1).next_power_of_two().ilog2() as usize;
        // Two partition_point calls, each at most ceil(log2(H + 1)) + 1.
        if work.max_comparisons > 2 * logarithm + 2 || work.computations > 32 || work.admitted > 512
        {
            return Err(format!(
                "sticky work gate failed: {work:?}, H={}",
                self.headers.len()
            )
            .into());
        }
        self.max_comparisons = self.max_comparisons.max(work.max_comparisons);
        self.max_admitted = self.max_admitted.max(work.admitted);
        self.max_computations = self.max_computations.max(work.computations);
        let id = self.bench.list(0)?.list;
        if let Some(window) = self.bench.window.list_window(id) {
            if window.realized > 512 {
                return Err("sticky realization exceeded 512 rows".into());
            }
            self.max_realized = self.max_realized.max(window.realized);
        }
        Ok(())
    }

    fn answer(&mut self, metrics: &mut WindowedMetrics) -> Result<bool> {
        use dekto_core::{EventKind, ListRange, Op};
        let mut events = self.bench.window.take_events();
        for event in &mut events {
            if let EventKind::ListRange(range) = event.kind
                && event.node == self.bench.list(0)?.list
            {
                if self.previous_request == Some(range) {
                    return Err(format!("identical consecutive native request: {range:?}").into());
                }
                self.previous_request = Some(range);
                // Keep identical reservoir work in the control, including the pin.
                let predecessor = self.headers.partition_point(|&row| row <= range.start());
                let pin = predecessor
                    .checked_sub(1)
                    .and_then(|index| self.headers.get(index))
                    .copied();
                event.kind = EventKind::ListRange(ListRange::new(
                    range.revision(),
                    range.start(),
                    range.end(),
                    pin,
                )?);
            }
        }
        let list = self.bench.lists.first_mut().ok_or("missing list")?;
        list.responder.observe(&events);
        let Some(mut batch) = list.responder.answer()? else {
            return Ok(false);
        };
        let runs = batch
            .ops
            .iter()
            .find_map(|op| match op {
                Op::ListRows(rows) => Some(rows.mounted()),
                _ => None,
            })
            .ok_or("answer has no row declaration")?;
        if runs.len() > 3 {
            return Err("section reservoir exceeded three runs".into());
        }
        self.mounted_runs = self.mounted_runs.max(runs.len());
        let logical: Vec<_> = runs
            .iter()
            .flat_map(|run| run.start..run.start + run.count)
            .collect();
        self.mounted_rows = self.mounted_rows.max(logical.len());
        let identities: std::collections::HashMap<_, _> =
            list.responder.mounted().zip(logical).collect();
        self.mounted_logical = identities.iter().map(|(&id, &row)| (row, id)).collect();
        self.decorate_answer(&mut batch, &identities)?;
        self.bench.window.handle().submit(batch)?;
        let sample = frame(&mut self.bench.window)?;
        metrics.push("mount_frame", sample);
        self.gates()?;
        Ok(true)
    }

    fn decorate_answer(
        &self,
        batch: &mut dekto_core::Batch,
        identities: &std::collections::HashMap<dekto_core::NodeId, u32>,
    ) -> Result<()> {
        use dekto_core::Op;
        let mut nested = Vec::new();
        for op in &mut batch.ops {
            if let Op::Create {
                id,
                kind: dekto_core::Kind::View(props),
            } = op
            {
                let row = *identities
                    .get(id)
                    .ok_or("created row has no logical index")?;
                let header = self.headers.binary_search(&row).is_ok();
                let extent = if self.shape.measured && header {
                    if self.shape.variant == "zero_header" {
                        0.0
                    } else if self.shape.variant == "tall_header" {
                        900.0
                    } else {
                        35.0 + f64::from(row % 3) * 13.0
                    }
                } else if self.shape.measured {
                    shapes::varied_extent(usize::try_from(row)?)
                } else if self.shape.variant == "tall_header" {
                    900.0
                } else {
                    25.0
                };
                props.style = dekto_core::Style {
                    width: self
                        .shape
                        .horizontal
                        .then(|| {
                            dekto_core::NonNegative::new(extent).map(dekto_core::Length::Points)
                        })
                        .transpose()?,
                    height: (!self.shape.horizontal)
                        .then(|| {
                            dekto_core::NonNegative::new(extent).map(dekto_core::Length::Points)
                        })
                        .transpose()?,
                    background: Some(dekto_core::Color::from([220, 230, 245, 255]).into()),
                    ..dekto_core::Style::default()
                }
                .into();
                props.hidden = header && self.shape.variant == "hidden_header";
                if header && row == 100 && self.shape.variant == "nested" {
                    props.list = Some(Box::new(
                        StickyShape {
                            rows: 100,
                            ..self.shape
                        }
                        .config(self.sticky, &[0])?,
                    ));
                    nested.push(Op::ListRows(Box::new(dekto_core::ListRowsRequest::new(
                        *id,
                        1,
                        100,
                        Box::new([]),
                        Box::new([dekto_core::ListSplice {
                            at: 0,
                            remove: 0,
                            insert: 100,
                        }]),
                    )?)));
                }
            }
        }
        batch.ops.extend(nested);
        Ok(())
    }

    fn settle(&mut self, metrics: &mut WindowedMetrics) -> Result<()> {
        for _ in 0..MAX_SETTLE_FRAMES {
            if self.answer(metrics)? {
                continue;
            }
            let start = Instant::now();
            if self.bench.window.next_frame() == 0 {
                return Ok(());
            }
            metrics.push("continuation_frame", start.elapsed());
            metrics.continuation_frames += 1;
            self.gates()?;
        }
        Err("sticky script did not settle".into())
    }

    fn wheel(&mut self, delta: f32) -> Result<Duration> {
        let id = self.bench.list(0)?.list;
        let horizontal = self.shape.horizontal;
        let elapsed = input_frame(&mut self.bench.window, |window| {
            window.scroll_node(
                id,
                if horizontal { -delta } else { 0.0 },
                if horizontal { 0.0 } else { -delta },
            );
        })?;
        self.gates()?;
        Ok(elapsed)
    }

    fn run(&mut self) -> Result<WindowedMetrics> {
        let mut metrics = WindowedMetrics::default();
        self.wheel(if self.shape.variant == "empty_sections" {
            125_010.0
        } else {
            1_900.0
        })?;
        self.settle(&mut WindowedMetrics::default())?;
        for step in 0..QUIET_STEPS {
            let delta = if step % 2 == 0 { 1.0 } else { -1.0 };
            let sample = self.wheel(delta)?;
            if step >= QUIET_WARMUP {
                metrics.push("quiet_pinned", sample);
            }
            self.settle(&mut metrics)?;
        }
        // Fixed mode crosses row 100 at 2,500pt. Measured mode exercises the
        // corresponding estimated boundary and its corrections during the sweep.
        if self.shape.variant == "tall_header" && self.shape.measured {
            self.wheel(1_000.0)?;
            self.settle(&mut metrics)?;
        }
        if self.shape.variant == "empty_sections" {
            self.wheel(1_900.0)?;
            self.settle(&mut metrics)?;
        }
        for _ in 0..BOUNDARY_STEPS {
            let sample = self.wheel(5.0)?;
            metrics.push("boundary_step", sample);
            self.settle(&mut metrics)?;
        }
        for direction in [1.0, -1.0] {
            for _ in 0..FLINGS {
                let sample = self.wheel(direction * 480.0)?;
                metrics.push(
                    if direction > 0.0 {
                        "forward_fling"
                    } else {
                        "reverse_fling"
                    },
                    sample,
                );
                self.settle(&mut metrics)?;
            }
        }
        if self.shape.variant == "stalled" {
            self.stalled(&mut metrics)?;
        }
        if self.shape.variant == "prepend" {
            self.prepend(&mut metrics)?;
        }
        if self.shape.variant == "correction" && self.shape.measured {
            self.correct_header(&mut metrics)?;
        }
        if self.shape.variant == "delete_active" {
            self.delete_sections(&mut metrics)?;
        }
        let work = self.bench.window.sticky_work();
        let list = self.bench.list(0)?;
        let edit_posts = metrics.stats.posts;
        metrics.stats = list.responder.stats();
        metrics.stats.posts += edit_posts;
        let remembered = self
            .bench
            .window
            .list_remembered_bytes(list.list)
            .ok_or("no remembered state")?;
        metrics.extra = format!(
            "H={} sticky={} selections={} max_comparisons={} prefix_walks={} logical_prefix_queries={} realized={} admitted={} computations={} runs={} mounted={} requests={} remembered_bytes={remembered}",
            self.headers.len(),
            self.sticky,
            work.selections - self.selection_start,
            self.max_comparisons,
            work.prefix_walks - self.prefix_start,
            work.logical_prefix_queries - self.logical_prefix_start,
            self.max_realized,
            self.max_admitted,
            self.max_computations,
            self.mounted_runs,
            self.mounted_rows,
            metrics.stats.posts
        );
        Ok(metrics)
    }

    fn stalled(&mut self, metrics: &mut WindowedMetrics) -> Result<()> {
        self.bench
            .lists
            .first_mut()
            .ok_or("missing list")?
            .responder
            .hold(true);
        for _ in 0..STALLED_STEPS {
            metrics.push("stalled_frame", self.wheel(480.0)?);
            self.answer(metrics)?;
        }
        let responder = &mut self
            .bench
            .lists
            .first_mut()
            .ok_or("missing list")?
            .responder;
        let before = responder.stats().answers;
        if !responder.pending() {
            return Err("held responder has no newest request".into());
        }
        responder.hold(false);
        self.settle(metrics)?;
        let after = self.bench.list(0)?.responder.stats().answers;
        if after != before + 1 {
            return Err("newest held range was not answered exactly once".into());
        }
        Ok(())
    }

    fn prepend(&mut self, metrics: &mut WindowedMetrics) -> Result<()> {
        for _ in 0..PREPEND_EDITS {
            let list = self.bench.lists.first_mut().ok_or("missing list")?;
            let mut batch = list.responder.prepend(100)?;
            self.headers.iter_mut().for_each(|row| *row += 100);
            self.headers.insert(0, 0);
            batch.ops.push(sticky_config_patch(
                list.list,
                self.shape.config(self.sticky, &self.headers)?,
            ));
            self.bench.window.handle().submit(batch)?;
            metrics.push("prepend_frame", frame(&mut self.bench.window)?);
            self.gates()?;
            self.settle(metrics)?;
        }
        Ok(())
    }

    fn return_to_first_section(&mut self, metrics: &mut WindowedMetrics) -> Result<()> {
        let list = self.bench.list(0)?.list;
        let offset = self
            .bench
            .window
            .scroll_offset(list)
            .ok_or("list has no offset")?
            .y;
        self.wheel(200.0 - offset)?;
        self.settle(metrics)
    }

    /// Deletes the active section while keeping the remaining reservoir mapped.
    /// Replies stay stalled during this edit sequence, exposing native placeholders.
    fn delete_sections(&mut self, metrics: &mut WindowedMetrics) -> Result<()> {
        use dekto_core::{
            Batch, EventKind, ListRowsRequest, ListRun, ListSplice, Op, PROTOCOL_VERSION,
        };
        let id = self.bench.list(0)?.list;
        self.return_to_first_section(metrics)?;
        let mut count = self.shape.rows;
        for edit in 0..DELETE_EDITS {
            let position = 0;
            let first = *self.headers.first().ok_or("no active marker")?;
            let end = self.headers.get(position + 1).copied().unwrap_or(count);
            let removed = end - first;
            let mut ops = Vec::new();
            let mut kept = std::collections::BTreeMap::new();
            for (&row, &node) in &self.mounted_logical {
                if (first..end).contains(&row) {
                    ops.extend([
                        Op::Remove {
                            parent: id,
                            child: node,
                        },
                        Op::Destroy { id: node },
                    ]);
                } else {
                    kept.insert(if row >= end { row - removed } else { row }, node);
                }
            }
            self.mounted_logical = kept;
            self.headers.remove(position);
            for row in &mut self.headers {
                if *row >= end {
                    *row -= removed;
                }
            }
            count -= removed;
            let mut runs: Vec<ListRun> = Vec::new();
            for &row in self.mounted_logical.keys() {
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
            ops.push(Op::ListRows(Box::new(ListRowsRequest::new(
                id,
                edit + 2,
                count,
                runs.into_boxed_slice(),
                Box::new([ListSplice {
                    at: first,
                    remove: removed,
                    insert: 0,
                }]),
            )?)));
            ops.push(sticky_config_patch(
                id,
                self.shape.config(self.sticky, &self.headers)?,
            ));
            self.bench.window.handle().submit(Batch {
                version: PROTOCOL_VERSION,
                ops,
            })?;
            metrics.push("delete_active_frame", frame(&mut self.bench.window)?);
            self.gates()?;
            let mut settled = false;
            for _ in 0..MAX_SETTLE_FRAMES {
                for event in self.bench.window.take_events() {
                    if event.node == id
                        && let EventKind::ListRange(range) = event.kind
                    {
                        if self.previous_request == Some(range) {
                            return Err("delete repeated a native range".into());
                        }
                        self.previous_request = Some(range);
                        metrics.stats.posts += 1;
                    }
                }
                if self.bench.window.next_frame() == 0 {
                    settled = true;
                    break;
                }
                metrics.continuation_frames += 1;
                self.gates()?;
            }
            if !settled {
                return Err("deleted section did not settle".into());
            }
        }
        Ok(())
    }

    fn correct_header(&mut self, metrics: &mut WindowedMetrics) -> Result<()> {
        use dekto_core::{Op, Patch, PropsPatch};
        self.return_to_first_section(metrics)?;
        for step in 0..CORRECTIONS {
            let id = *self
                .mounted_logical
                .get(&0)
                .ok_or("no mounted active section-zero header")?;
            let extent =
                dekto_core::Length::Points(dekto_core::NonNegative::new(if step % 2 == 0 {
                    90.0
                } else {
                    45.0
                })?);
            let style = dekto_core::Style {
                height: (!self.shape.horizontal).then_some(extent),
                width: self.shape.horizontal.then_some(extent),
                ..dekto_core::Style::default()
            };
            self.bench.window.handle().submit(dekto_core::Batch {
                version: dekto_core::PROTOCOL_VERSION,
                ops: vec![Op::Patch {
                    id,
                    props: PropsPatch {
                        style: Patch::Set(style.into()),
                        ..PropsPatch::default()
                    },
                }],
            })?;
            metrics.push("correction_frame", frame(&mut self.bench.window)?);
            self.gates()?;
            self.settle(metrics)?;
        }
        Ok(())
    }
}

fn sticky_config_patch(id: dekto_core::NodeId, config: dekto_core::ListConfig) -> dekto_core::Op {
    dekto_core::Op::Patch {
        id,
        props: dekto_core::PropsPatch {
            list: Some(Box::new(dekto_core::Patch::Set(config))),
            ..dekto_core::PropsPatch::default()
        },
    }
}

/// Adds the same one-node colored subtree as a ready header, independently of
/// metadata. This isolates painting an extra row from native sticky bookkeeping.
/// Measured controls use the initial 35pt header; later headers vary 35–61pt but
/// retain exactly the same subtree and quad count.
fn add_sticky_probe_row(
    batch: &mut dekto_core::Batch,
    root: dekto_core::NodeId,
    shape: StickyShape,
) -> Result<()> {
    use dekto_core::{Edges, Kind, Length, NonNegative, Op, Position, Props, SignedLength, Style};
    let id = shapes::node(0)?;
    let extent = Length::Points(NonNegative::new(if shape.measured { 35.0 } else { 25.0 })?);
    let cross = Length::Percent(NonNegative::new(100.0)?);
    let zero = SignedLength::Points(dekto_core::Finite::new(0.0)?);
    batch.ops.insert(
        0,
        Op::Create {
            id,
            kind: Kind::View(Props {
                style: Style {
                    position: Some(Position::Absolute),
                    inset: Some(Edges {
                        top: zero,
                        left: zero,
                        right: SignedLength::Auto,
                        bottom: SignedLength::Auto,
                    }),
                    width: Some(if shape.horizontal { extent } else { cross }),
                    height: Some(if shape.horizontal { cross } else { extent }),
                    background: Some(dekto_core::Color::from([220, 230, 245, 255]).into()),
                    ..Style::default()
                }
                .into(),
                ..Props::default()
            }),
        },
    );
    batch.ops.push(Op::Append {
        parent: root,
        child: id,
    });
    Ok(())
}

pub(crate) fn report_sticky_lists() -> Result<()> {
    let extra_row = std::env::args().any(|argument| argument == "--sticky-extra-row");
    println!(
        "sticky,round,rows,measured,horizontal,scale,shape,enabled,metric,median_ms,p95_ms,samples"
    );
    for &rows in STICKY_ROWS {
        for measured in [false, true] {
            for horizontal in [false, true] {
                if horizontal && rows != 10_000 {
                    continue;
                }
                for variant in [
                    "ordinary",
                    "tall_header",
                    "hidden_header",
                    "zero_header",
                    "empty_sections",
                    "stalled",
                    "prepend",
                    "correction",
                    "nested",
                    "delete_active",
                ] {
                    if extra_row && (variant != "ordinary" || horizontal) {
                        continue;
                    }
                    if horizontal && variant != "ordinary" {
                        continue;
                    }
                    if matches!(variant, "correction" | "zero_header") && !measured {
                        continue;
                    }
                    for scale in [1, 2] {
                        if extra_row && scale != 1 {
                            continue;
                        }
                        let shape = StickyShape {
                            rows,
                            measured,
                            horizontal,
                            variant,
                            scale,
                        };
                        for round in 0..STICKY_ROUNDS {
                            let load = std::process::Command::new("sysctl")
                                .args(["-n", "vm.loadavg"])
                                .output()?;
                            if !load.status.success() {
                                return Err("sysctl vm.loadavg failed".into());
                            }
                            println!(
                                "sticky_load,{round},{rows},{measured},{horizontal},{scale},{variant},{}",
                                String::from_utf8(load.stdout)?.trim()
                            );
                            for sticky in if round % 2 == 0 {
                                [false, true]
                            } else {
                                [true, false]
                            } {
                                if variant == "ordinary" && !horizontal && scale == 2 {
                                    sticky_accessibility(shape, sticky, round)?;
                                }
                                let mut bench = StickyBench::new(shape, sticky)?;
                                let mut metrics = bench.run()?;
                                for (metric, values) in &mut metrics.times {
                                    if values.len() < 2 {
                                        continue;
                                    }
                                    print_row(
                                        format_args!(
                                            "sticky,{round},{rows},{measured},{horizontal},{scale},{variant},{sticky},{metric}"
                                        ),
                                        6,
                                        values,
                                    )?;
                                }
                                println!(
                                    "sticky_counters,{round},{rows},{measured},{horizontal},{scale},{variant},{sticky},continuations={} {}",
                                    metrics.continuation_frames, metrics.extra
                                );
                            }
                        }
                    }
                }
            }
        }
    }
    Ok(())
}

/// Publication is isolated after a drawn frame, as in the existing a11y shapes.
/// It measures a mounted off-window pin and a bounded reservoir, not adapter work.
fn sticky_accessibility(shape: StickyShape, sticky: bool, round: usize) -> Result<()> {
    use dekto_core::{Event, EventKind, ListRange};
    let mut harness = shapes::AccessibilityHarness::new()?;
    let root = dekto_core::NodeId::new(0)?;
    let mut lists =
        shapes::windowed_lists(shape.rows, 1, root, 0, windowed_extent(shape.measured))?;
    let list = lists.first_mut().ok_or("missing a11y list")?;
    let headers = shape.headers();
    for op in &mut list.batch.ops {
        if let dekto_core::Op::Create {
            kind: dekto_core::Kind::View(props),
            ..
        } = op
        {
            props.list = Some(Box::new(shape.config(sticky, &headers)?));
        }
    }
    harness.apply(list.batch.clone())?;
    list.responder.observe(&[Event {
        node: list.list,
        kind: EventKind::ListRange(ListRange::new(1, 50, 100, Some(0))?),
    }]);
    harness.apply(list.responder.answer()?.ok_or("no a11y reservoir answer")?)?;
    if !harness.scroll(-1_500.0) {
        return Err("a11y setup did not scroll".into());
    }
    for active in [false, true] {
        let mut samples = Vec::new();
        let mut nodes = 0;
        for sample in 0..A11Y_SAMPLES {
            if !harness.scroll(if sample % 2 == 0 { -1.0 } else { 1.0 }) {
                return Err("a11y sample did not scroll".into());
            }
            let publication = harness.publish(active);
            if !active && publication.builds != 0 {
                return Err("inactive a11y built a snapshot".into());
            }
            nodes = nodes.max(publication.nodes);
            if sample >= A11Y_WARMUP {
                samples.push(publication.build + publication.emit);
            }
        }
        print_row(
            format_args!(
                "sticky,{round},{},{},{},2,a11y_{active},{sticky},publication",
                shape.rows, shape.measured, shape.horizontal
            ),
            6,
            &mut samples,
        )?;
        println!(
            "sticky_a11y_nodes,{round},{},{},{sticky},{active},{nodes}",
            shape.rows, shape.measured
        );
    }
    Ok(())
}
