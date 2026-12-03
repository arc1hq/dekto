//! List C memory target: the JS heap a windowed List adds above the app's own data,
//! with the real React bundle in the real engine, after mounting a full request and
//! after scrolling through 10k, 30k and 100k rows of 10k- and 100k-row lists.
//!
//! Two measures, both from the engine's own allocation accounting, not RSS:
//!
//! - **Live** (gating): the bytes the engine has allocated once JS is quiescent and a
//!   full collection has run (`Handle::collected_heap`). That is what the app retains.
//! - **Peak** (report only): the smallest `Limits::memory_bytes` at which a scenario
//!   completes without the engine refusing an allocation (`StopReason::OutOfMemory`),
//!   garbage the collector has not reached yet included, to within the search
//!   resolution. Scrolling a 100k list peaks at about +17.7 MiB above app data (LC-12),
//!   past the target, because unmounted fibers form cycles that wait for the
//!   collector's growth threshold; the live heap stays inside it.
use super::*;
use dekto_core::{EventKind, Kind, ListRange, MAX_REQUEST_ROWS, NodeId, Op};
use rquickjs::qjs::JSMemoryUsage;

/// Bounds every wait: a regression must fail the test, never hang it.
const DEADLINE: Duration = Duration::from_secs(120);

/// Design target (List C §5): heap above app data at most 12 MiB.
const TARGET_BYTES: usize = 12 * 1024 * 1024;

/// Granularity of the heap-limit searches.
const RESOLUTION_BYTES: usize = 256 * 1024;

/// Search bounds; React, the renderer and 100k items fit well inside them.
const FLOOR_BYTES: usize = 2 * 1024 * 1024;
const CEILING_BYTES: usize = 128 * 1024 * 1024;

/// How many rows the requests have covered from the top at each measurement: one
/// full request is a mount, the rest are scrolls through that many rows.
const CHECKPOINTS: [u32; 4] = [MAX_REQUEST_ROWS, 10_000, 30_000, 100_000];

#[derive(Clone, Copy, Debug)]
enum Scenario {
    /// The items held in state, with no List: the app data baseline.
    Data,
    /// A windowed List over the items, answering requests for full windows that
    /// step from the top until they have covered this many rows: one window is a
    /// mount, the item count is a scroll through every row.
    Rows(u32),
}

/// Starts the test app over `count` items, as a List or (`Scenario::Data`) as the
/// bare data, under a heap limit of `memory_bytes`.
fn launch(
    bundle: &str,
    count: u32,
    scenario: Scenario,
    memory_bytes: usize,
) -> Result<(Handle, Receiver<Output>), Box<dyn StdError>> {
    let mode = if matches!(scenario, Scenario::Data) {
        "data"
    } else {
        "list"
    };
    let mut config = options(&format!(
        "globalThis.windowedHeap={{count:{count},mode:'{mode}'}};{bundle}"
    ));
    config.limits.memory_bytes = memory_bytes;
    config.startup.roots = vec![NodeId::new(0)?];
    let (sender, receiver) = mpsc::channel();
    let handle = spawn(config, move |output| {
        let _ = sender.send(output);
    })?;
    Ok((handle, receiver))
}

/// The engine heap after a full collection, once JS is quiescent.
pub(super) fn collected(handle: &Handle) -> Result<JSMemoryUsage, Box<dyn StdError>> {
    Ok(handle.collected_heap()?.recv_timeout(DEADLINE)?)
}

/// The live bytes of a collected heap, comparable with `Limits::memory_bytes`.
pub(super) fn live_bytes(usage: &JSMemoryUsage) -> Result<usize, Box<dyn StdError>> {
    Ok(usize::try_from(usage.malloc_size)?)
}

/// Runs `scenario` under `memory_bytes`. Returns false when the engine heap ran out.
fn fits(
    bundle: &str,
    count: u32,
    scenario: Scenario,
    memory_bytes: usize,
) -> Result<bool, Box<dyn StdError>> {
    let (handle, receiver) = launch(bundle, count, scenario, memory_bytes)?;
    let mut logged = Vec::new();
    let completed = drive(&handle, &receiver, &mut logged, count, scenario);
    // "idle" is logged inside a commit, and the turn that made it may still be running.
    // Shutting down then would interrupt it, so wait until JS is quiescent. The
    // collection this forces runs after the scenario's own work, so it cannot lower
    // the peak being searched; an answer that never comes means the runtime stopped.
    let settled = matches!(completed, Ok(true))
        && handle
            .collected_heap()
            .is_ok_and(|answer| answer.recv_timeout(DEADLINE).is_ok());
    handle.shutdown();
    handle.join()?;
    if !completed? {
        return Ok(false);
    }
    if !settled {
        // The rest of the turn ran out of heap: the scenario did not fit.
        if receiver
            .try_iter()
            .any(|output| matches!(output, Output::Stopped(StopReason::OutOfMemory { .. })))
        {
            return Ok(false);
        }
        return Err("the runtime stopped before JS was quiescent".into());
    }
    // React logs the engine's out-of-memory value on its way to the stop; a run
    // that completed must have logged only its marker.
    if logged != ["idle"] {
        return Err(format!("a completed run logged: {logged:?}").into());
    }
    // JS was idle, so it stopped only because it was shut down.
    let rest: Vec<_> = receiver.try_iter().collect();
    if !matches!(rest.as_slice(), [Output::Stopped(StopReason::Shutdown)]) {
        return Err(format!("unexpected output after completion: {rest:?}").into());
    }
    Ok(true)
}

/// The next batch, or `None` once the engine heap ran out. Console lines on the way
/// are collected in `logged`.
fn next_batch(
    receiver: &Receiver<Output>,
    logged: &mut Vec<String>,
) -> Result<Option<Batch>, Box<dyn StdError>> {
    loop {
        match receiver.recv_timeout(DEADLINE)? {
            Output::Batch(batch) => return Ok(Some(batch)),
            Output::Stopped(StopReason::OutOfMemory { .. }) => return Ok(None),
            Output::Console { text, .. } => logged.push(text),
            Output::Acknowledged(_) | Output::Ready => {}
            other => return Err(format!("unexpected output: {other:?}").into()),
        }
    }
}

fn drive(
    handle: &Handle,
    receiver: &Receiver<Output>,
    logged: &mut Vec<String>,
    count: u32,
    scenario: Scenario,
) -> Result<bool, Box<dyn StdError>> {
    let Some(first) = next_batch(receiver, logged)? else {
        return Ok(false);
    };
    let button = first
        .ops
        .iter()
        .find_map(|op| match op {
            Op::Create {
                id,
                kind: Kind::View(props),
            } if props.press => Some(*id),
            _ => None,
        })
        .ok_or("the first commit creates no button")?;
    if let Scenario::Rows(rows) = scenario {
        let mut scroll = Scroll::declared(&first, count)?;
        if !scroll.cover(handle, receiver, logged, rows)? {
            return Ok(false);
        }
    }
    handle.event(Event {
        node: button,
        kind: EventKind::Press,
    })?;
    loop {
        match receiver.recv_timeout(DEADLINE)? {
            Output::Console { text, .. } if text == "idle" => {
                logged.push(text);
                return Ok(true);
            }
            Output::Console { text, .. } => logged.push(text),
            Output::Stopped(StopReason::OutOfMemory { .. }) => return Ok(false),
            // The press re-renders the app; whether that changes a host node is
            // not what this test measures.
            Output::Batch(_) => {}
            other => return Err(format!("unexpected output before idle: {other:?}").into()),
        }
    }
}

/// Full-window requests from the top of a list, each posted after the previous one
/// was answered.
struct Scroll {
    list: NodeId,
    revision: u64,
    count: u32,
    /// Start of the next window to request; every row above it has been mounted.
    next: u32,
}

impl Scroll {
    /// Reads the list's identity and rows revision from its first commit.
    fn declared(first: &Batch, count: u32) -> Result<Self, Box<dyn StdError>> {
        let (list, revision) = first
            .ops
            .iter()
            .find_map(|op| match op {
                Op::ListRows(rows) => Some((rows.id(), rows.revision())),
                _ => None,
            })
            .ok_or("the first commit declares no rows")?;
        Ok(Self {
            list,
            revision,
            count,
            next: 0,
        })
    }

    /// Requests windows until they have covered the first `rows` rows (or every row).
    /// Returns false when the engine heap ran out.
    fn cover(
        &mut self,
        handle: &Handle,
        receiver: &Receiver<Output>,
        logged: &mut Vec<String>,
        rows: u32,
    ) -> Result<bool, Box<dyn StdError>> {
        let covered = rows.min(self.count);
        while self.next < covered {
            let start = self.next;
            let end = (start + MAX_REQUEST_ROWS).min(self.count);
            handle.event(Event {
                node: self.list,
                kind: EventKind::ListRange(ListRange::new(self.revision, start, end, None)?),
            })?;
            let Some(answer) = next_batch(receiver, logged)? else {
                return Ok(false);
            };
            // The answer mounts the requested rows; what else it keeps is measured.
            let answered = answer.ops.iter().any(|op| {
                matches!(op, Op::ListRows(rows)
                    if rows.mounted().iter().any(|run| run.start <= start && run.start + run.count >= end))
            });
            if !answered {
                return Err(format!("request {start}..{end} was not answered: {answer:?}").into());
            }
            self.next = end;
        }
        Ok(true)
    }
}

/// The live heap of `scenario` over `count` items: for `Scenario::Data` one
/// measurement after the first commit, for a List (`Scenario::Rows(through)`) one per
/// checkpoint up to `through` rows, all in one run that keeps scrolling from where the
/// previous checkpoint stopped.
fn live(
    bundle: &str,
    count: u32,
    scenario: Scenario,
) -> Result<Vec<(Scenario, JSMemoryUsage)>, Box<dyn StdError>> {
    let (handle, receiver) = launch(bundle, count, scenario, Limits::default().memory_bytes)?;
    let mut logged = Vec::new();
    let measured = (|| {
        let first = next_batch(&receiver, &mut logged)?.ok_or("out of memory at mount")?;
        let mut usages = Vec::new();
        if matches!(scenario, Scenario::Data) {
            usages.push((scenario, collected(&handle)?));
            return Ok(usages);
        }
        let through = match scenario {
            Scenario::Rows(through) => through.min(count),
            Scenario::Data => count,
        };
        let mut scroll = Scroll::declared(&first, count)?;
        for rows in CHECKPOINTS.into_iter().filter(|&rows| rows <= through) {
            if !scroll.cover(&handle, &receiver, &mut logged, rows)? {
                return Err(format!("out of memory before {rows} rows").into());
            }
            usages.push((Scenario::Rows(rows), collected(&handle)?));
        }
        Ok::<_, Box<dyn StdError>>(usages)
    })();
    handle.shutdown();
    handle.join()?;
    let usages = measured?;
    if !logged.is_empty() {
        return Err(format!("a live run logged: {logged:?}").into());
    }
    Ok(usages)
}

/// The smallest heap limit, to `RESOLUTION_BYTES`, at which `scenario` completes.
fn minimum(bundle: &str, count: u32, scenario: Scenario) -> Result<usize, Box<dyn StdError>> {
    let (mut low, mut high) = (FLOOR_BYTES, CEILING_BYTES);
    if fits(bundle, count, scenario, low)? {
        return Err(format!("{scenario:?} at {count} fits the search floor").into());
    }
    if !fits(bundle, count, scenario, high)? {
        return Err(format!("{scenario:?} at {count} exceeds the search ceiling").into());
    }
    while high - low > RESOLUTION_BYTES {
        let middle = low + (high - low) / 2;
        if fits(bundle, count, scenario, middle)? {
            high = middle;
        } else {
            low = middle;
        }
    }
    Ok(high)
}

#[allow(
    clippy::cast_precision_loss,
    reason = "heap sizes are far below 2^52 bytes, so the conversion for printing is exact"
)]
fn mebibytes(bytes: usize) -> f64 {
    bytes as f64 / (1024.0 * 1024.0)
}

/// The engine's object counts, for telling what a heap holds.
fn counts(usage: &JSMemoryUsage) -> String {
    format!(
        "objects {} (fast-array elements {}), strings {}, shapes {}, functions {}, \
         properties {}, atoms {}",
        usage.obj_count,
        usage.fast_array_elements,
        usage.str_count,
        usage.shape_count,
        usage.js_func_count,
        usage.prop_count,
        usage.atom_count,
    )
}

/// The gate scrolls at most this far: the live figure is flat from 10k rows on (every
/// object count is equal at 10k and 30k), and the 100k scroll alone costs about 25 s of
/// debug-build check time. `windowed_list_full_scroll_live_heap` runs the whole scroll.
const GATE_ROWS: u32 = 30_000;

#[test]
fn windowed_lists_stay_within_the_live_heap_target_above_app_data() -> TestResult {
    live_gate(GATE_ROWS)
}

#[test]
#[ignore = "slow (about 30 s in debug): the gate's scroll extended to every row of 100k"]
fn windowed_list_full_scroll_live_heap() -> TestResult {
    live_gate(u32::MAX)
}

/// Asserts the live heap above app data stays within the target after mounting and at
/// every checkpoint up to `through` rows, for 10k and 100k items.
fn live_gate(through: u32) -> TestResult {
    let bundle = bundle_app(include_bytes!("windowed-heap.js"))?;
    for count in [10_000, 100_000] {
        let started = Instant::now();
        let data = live(&bundle, count, Scenario::Data)?;
        let [(_, data)] = data.as_slice() else {
            return Err(format!("the data scenario measured {} times", data.len()).into());
        };
        let data_bytes = live_bytes(data)?;
        eprintln!(
            "{count} items: app data live {:.2} MiB; {}",
            mebibytes(data_bytes),
            counts(data)
        );
        let list = live(&bundle, count, Scenario::Rows(through))?;
        for (scenario, usage) in &list {
            let bytes = live_bytes(usage)?;
            let above = bytes.saturating_sub(data_bytes);
            eprintln!(
                "{count} items, {scenario:?}: live {:.2} MiB (+{:.2}); {}",
                mebibytes(bytes),
                mebibytes(above),
                counts(usage)
            );
            assert!(
                above <= TARGET_BYTES,
                "{count} items, {scenario:?}: live heap {:.2} MiB above {:.2} MiB of app data, \
                 target {} MiB",
                mebibytes(above),
                mebibytes(data_bytes),
                mebibytes(TARGET_BYTES)
            );
        }
        eprintln!(
            "{count} items: measured in {:.1} s",
            started.elapsed().as_secs_f64()
        );
    }
    Ok(())
}

#[test]
#[ignore = "measurement for reports: binary-searches every scenario's peak (about four minutes)"]
fn windowed_list_peak_heap_numbers() -> TestResult {
    let bundle = bundle_app(include_bytes!("windowed-heap.js"))?;
    for count in [10_000, 100_000] {
        let data = minimum(&bundle, count, Scenario::Data)?;
        eprintln!("{count} items: app data peak {:.2} MiB", mebibytes(data));
        for rows in CHECKPOINTS {
            if rows > count {
                continue;
            }
            let peak = minimum(&bundle, count, Scenario::Rows(rows))?;
            eprintln!(
                "{count} items: rows 0..{rows} requested, peak {:.2} MiB (+{:.2})",
                mebibytes(peak),
                mebibytes(peak.saturating_sub(data)),
            );
        }
    }
    Ok(())
}

/// Runs a plain script and returns its collected heap, taken once JS is quiescent.
fn collected_after(source: &str) -> Result<JSMemoryUsage, Box<dyn StdError>> {
    let (sender, receiver) = mpsc::channel();
    let handle = spawn(options(source), move |output| {
        let _ = sender.send(output);
    })?;
    let measured = (|| {
        loop {
            match receiver.recv_timeout(DEADLINE)? {
                Output::Ready => break,
                Output::Stopped(reason) => return Err(format!("stopped: {reason:?}").into()),
                _ => {}
            }
        }
        collected(&handle)
    })();
    handle.shutdown();
    handle.join()?;
    measured
}

/// Objects the scripts below allocate: several MiB, far above the engine's noise.
const OBJECTS: &str = "Array.from({ length: 100000 }, (_, i) => ({ i }))";

#[test]
fn the_collected_heap_counts_what_is_retained_and_not_garbage() -> TestResult {
    let empty = live_bytes(&collected_after("")?)?;
    let kept = live_bytes(&collected_after(&format!("globalThis.kept = {OBJECTS};"))?)?;
    // A self-referencing array is a cycle: reference counting never frees it, and
    // nothing allocates after the script to trigger the collector, so it is still
    // allocated unless the measurement collected it.
    let garbage = live_bytes(&collected_after(&format!(
        "let garbage = {OBJECTS}; garbage.push(garbage); garbage = undefined;"
    ))?)?;
    eprintln!(
        "empty {:.2} MiB, kept {:.2} MiB, garbage {:.2} MiB",
        mebibytes(empty),
        mebibytes(kept),
        mebibytes(garbage)
    );
    assert!(
        kept >= empty + 4 * 1024 * 1024,
        "retained objects not counted: {kept} vs {empty}"
    );
    assert!(
        garbage < empty + 256 * 1024,
        "garbage counted: {garbage} vs {empty}"
    );
    Ok(())
}

#[test]
fn the_collected_heap_waits_for_scheduled_work() -> TestResult {
    let empty = live_bytes(&collected_after("")?)?;
    // The request reaches JS while the timer is still pending; the answer must
    // include what the timer retains.
    let later = live_bytes(&collected_after(&format!(
        "setTimeout(() => {{ globalThis.kept = {OBJECTS}; }}, 50);"
    ))?)?;
    assert!(
        later >= empty + 4 * 1024 * 1024,
        "measured before the timer ran: {later} vs {empty}"
    );
    Ok(())
}

/// The heap answered for a script whose only work is a timer, `delay` from start,
/// that allocates [`OBJECTS`]. The scripted clock jumps straight to each timer, so the
/// answer depends on the rule alone, never on how long anything took.
fn collected_with_timer(delay: Duration) -> Result<usize, Box<dyn StdError>> {
    let (reply, answer) = mpsc::sync_channel(1);
    let source = format!(
        "setTimeout(() => {{ globalThis.kept = {OBJECTS}; }}, {});",
        delay.as_millis()
    );
    // Queued before the run: the request is waiting when JS first parks.
    manual(&source, vec![Step::Heap(reply)])?;
    live_bytes(&answer.try_recv()?)
}

#[test]
fn a_timer_at_the_horizon_does_not_hold_back_the_collected_heap() -> TestResult {
    let empty = live_bytes(&collected_after("")?)?;
    // DateCalendar's midnight timer is this kind: hours off, and no work until then.
    let far = collected_with_timer(crate::runtime::HEAP_REQUEST_HORIZON)?;
    assert!(
        far < empty + 256 * 1024,
        "the answer waited for a far-off timer: {far} vs {empty}"
    );
    Ok(())
}

#[test]
fn a_timer_just_inside_the_horizon_still_holds_back_the_collected_heap() -> TestResult {
    let empty = live_bytes(&collected_after("")?)?;
    let inside = crate::runtime::HEAP_REQUEST_HORIZON
        .checked_sub(Duration::from_millis(1))
        .ok_or("the horizon is shorter than a millisecond")?;
    let near = collected_with_timer(inside)?;
    assert!(
        near >= empty + 4 * 1024 * 1024,
        "measured before a near timer ran: {near} vs {empty}"
    );
    Ok(())
}

/// The section prefix/metadata allowance is separate from the bounded reservoir.
const SECTION_TARGET_BYTES: usize = 4 * 1024 * 1024;

/// Allocator/last-window variation allowed when N grows with H held constant.
const RETENTION_MARGIN_BYTES: usize = 256 * 1024;

#[derive(Clone, Copy, Debug)]
struct SectionCase {
    items: u32,
    sections: u32,
    measured: bool,
}

#[derive(Debug)]
struct SectionSample {
    checkpoint: String,
    above_data: usize,
}

fn section_live(
    bundle: &str,
    case: SectionCase,
    data_only: bool,
    through: u32,
) -> Result<Vec<SectionSample>, Box<dyn StdError>> {
    let SectionCase {
        items,
        sections,
        measured,
    } = case;
    let mode = if data_only { "data" } else { "list" };
    let mut config = options(&format!(
        "globalThis.sectionedHeap={{count:{items},sections:{sections},measured:{measured},mode:'{mode}'}};{bundle}"
    ));
    // One million app-owned item objects plus React's transient garbage must fit;
    // the live-over-data gate below remains independent of this peak allowance.
    config.limits.memory_bytes = 512 * 1024 * 1024;
    config.startup.roots = vec![NodeId::new(0)?];
    let (sender, receiver) = mpsc::channel();
    let handle = spawn(config, move |output| {
        let _ = sender.send(output);
    })?;
    let mut logged = Vec::new();
    let measured_samples =
        (|| {
            let first = next_batch(&receiver, &mut logged)?.ok_or("out of memory at mount")?;
            let initial = collected(&handle)?;
            // A callback-free React root can itself become garbage; then subtracting
            // that baseline would incorrectly charge the app's N objects to the list.
            assert!(
                initial.obj_count >= i64::from(items),
                "app data was collected"
            );
            eprintln!(
                "SECTION BASE {case:?} data_only={data_only} bytes={} {}",
                live_bytes(&initial)?,
                counts(&initial)
            );
            let mut samples = vec![SectionSample {
                checkpoint: "initial".into(),
                above_data: live_bytes(&initial)?,
            }];
            if data_only {
                return Ok(samples);
            }
            let count = items + sections;
            let config = first
                .ops
                .iter()
                .find_map(|op| match op {
                    Op::Create {
                        kind: Kind::View(props),
                        ..
                    } => props.list.as_deref(),
                    _ => None,
                })
                .ok_or("SectionList did not declare a list config")?;
            assert!(config.windowed);
            assert_eq!(
                config.row_metadata.entries().len(),
                usize::try_from(sections)?
            );
            assert!(config.row_metadata.entries().iter().all(|entry| {
                entry.kind() == dekto_core::ListRowKind::Header && entry.sticky()
            }));
            let mut scroll = Scroll::declared(&first, count)?;
            assert!(
                first
                    .ops
                    .iter()
                    .any(|op| matches!(op, Op::ListRows(rows) if rows.count() == count))
            );
            for rows in CHECKPOINTS.into_iter().chain([count]) {
                if rows > through.min(count) {
                    continue;
                }
                assert!(scroll.cover(&handle, &receiver, &mut logged, rows)?);
                samples.push(SectionSample {
                    checkpoint: format!("through-{rows}"),
                    above_data: live_bytes(&collected(&handle)?)?,
                });
            }
            // Distant seeks exercise eviction and sticky predecessor pins independently
            // of the sequential prefix; the return must release the distant reservoir.
            for (checkpoint, start) in [("far", count - MAX_REQUEST_ROWS), ("back", 0)] {
                scroll.next = start;
                assert!(scroll.cover(&handle, &receiver, &mut logged, start + MAX_REQUEST_ROWS)?);
                samples.push(SectionSample {
                    checkpoint: checkpoint.into(),
                    above_data: live_bytes(&collected(&handle)?)?,
                });
            }
            Ok::<_, Box<dyn StdError>>(samples)
        })();
    handle.shutdown();
    handle.join()?;
    assert!(logged.is_empty(), "SectionList logged: {logged:?}");
    measured_samples
}

fn section_above_data(
    bundle: &str,
    case: SectionCase,
    through: u32,
) -> Result<Vec<SectionSample>, Box<dyn StdError>> {
    let baseline = section_live(bundle, case, true, through)?;
    let [baseline] = baseline.as_slice() else {
        return Err("expected one section data baseline".into());
    };
    let mut samples = section_live(bundle, case, false, through)?;
    for sample in &mut samples {
        sample.above_data = sample.above_data.saturating_sub(baseline.above_data);
    }
    Ok(samples)
}

fn section_gate(items: u32, sections: u32, through: u32) -> TestResult {
    let bundle = bundle_app(include_bytes!("sectioned-heap.js"))?;
    let mut failures = Vec::new();
    for measured in [false, true] {
        let started = Instant::now();
        let control = section_above_data(
            &bundle,
            SectionCase {
                items,
                sections: 1,
                measured,
            },
            through,
        )?;
        let sectioned = section_above_data(
            &bundle,
            SectionCase {
                items,
                sections,
                measured,
            },
            through,
        )?;
        assert_eq!(control.len(), sectioned.len());
        for (control, sample) in control.iter().zip(&sectioned) {
            // The final sequential checkpoint has H extra headers; match by order,
            // since equal item counts have slightly different logical row counts.
            let metadata = sample.above_data.saturating_sub(control.above_data);
            eprintln!(
                "SECTION items={items} sections={sections} measured={measured} checkpoint={} live_over_data={} list_part={} section_addition={metadata}",
                sample.checkpoint, sample.above_data, control.above_data
            );
            if control.above_data > TARGET_BYTES || metadata > SECTION_TARGET_BYTES {
                failures.push(format!(
                    "{items}/{sections} measured={measured}: {sample:?}, control {control:?}"
                ));
            }
        }
        eprintln!(
            "SECTION runtime items={items} sections={sections} measured={measured}: {:.2}s",
            started.elapsed().as_secs_f64()
        );
    }
    if !failures.is_empty() {
        return Err(format!("SectionList heap targets exceeded: {failures:?}").into());
    }
    Ok(())
}

#[test]
fn windowed_section_lists_stay_within_the_live_heap_targets() -> TestResult {
    section_gate(10_000, 100, GATE_ROWS)
}

#[test]
#[ignore = "release acceptance measurement: 100k-row scrolls at 100k/1M plus fixed-H retention comparison"]
fn windowed_section_lists_million_item_live_heap() -> TestResult {
    // Collect every checkpoint even when a target fails, so the acceptance report
    // includes both sizing modes and the independent N-retention investigation.
    let mut failures = Vec::new();
    for (items, sections) in [(100_000, 1_000), (1_000_000, 10_000)] {
        if let Err(error) = section_gate(items, sections, 100_000) {
            failures.push(error.to_string());
        }
    }
    let bundle = bundle_app(include_bytes!("sectioned-heap.js"))?;
    for measured in [false, true] {
        let smaller = section_above_data(
            &bundle,
            SectionCase {
                items: 100_000,
                sections: 1_000,
                measured,
            },
            GATE_ROWS,
        )?;
        let larger = section_above_data(
            &bundle,
            SectionCase {
                items: 1_000_000,
                sections: 1_000,
                measured,
            },
            GATE_ROWS,
        )?;
        assert_eq!(smaller.len(), larger.len());
        for (smaller, larger) in smaller.iter().zip(&larger) {
            let growth = larger.above_data.saturating_sub(smaller.above_data);
            eprintln!(
                "RETENTION measured={measured} checkpoint={} 100k={} 1M={} growth={growth}",
                larger.checkpoint, smaller.above_data, larger.above_data
            );
            if growth > RETENTION_MARGIN_BYTES {
                failures.push(format!("N-dependent retention: {smaller:?} vs {larger:?}"));
            }
        }
    }
    assert!(
        failures.is_empty(),
        "SectionList acceptance failures: {failures:?}"
    );
    Ok(())
}

/// Reuses the live-heap harness to time window churn over a million-row source.
#[test]
#[ignore = "release-only observational million-row List window churn"]
fn integer_key_windowed_quickjs_benchmark() -> TestResult {
    let bundle = bundle_app(include_bytes!("windowed-heap.js"))?;
    for sample in 0..5 {
        let (handle, receiver) = launch(
            &bundle,
            1_000_000,
            Scenario::Rows(100_000),
            Limits::development().memory_bytes,
        )?;
        let result = (|| -> TestResult {
            let mut logged = Vec::new();
            let first = next_batch(&receiver, &mut logged)?.ok_or("out of memory at mount")?;
            let mut scroll = Scroll::declared(&first, 1_000_000)?;
            let started = Instant::now();
            if !scroll.cover(&handle, &receiver, &mut logged, 100_000)? {
                return Err("out of memory during scroll".into());
            }
            eprintln!(
                "million-row List sample={sample} through=100000 ms={:.3}",
                started.elapsed().as_secs_f64() * 1000.0
            );
            assert!(logged.is_empty(), "{logged:?}");
            Ok(())
        })();
        handle.shutdown();
        handle.join()?;
        result?;
    }
    Ok(())
}
