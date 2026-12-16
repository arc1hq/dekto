//! List C acceptance: windowed lists end to end. The real React bundle runs in the
//! real engine on its own thread and the production renderer draws headless. The JS
//! thread is held inside a console call this test controls, never by a clock: while
//! it is held the window keeps scrolling over placeholders, and once it is released
//! the newest range request is the only one JS acts on.
use super::single_session;
use super::test_app;
use crate::{Outcome, session::Session};
use dekto_core::{Event, EventKind, Kind, ListRange, NodeId, NodeKind, NodeRef, Op, Tree};
use dekto_gpui::headless::Headless;
use dekto_js::Output;
use std::{
    cell::RefCell,
    collections::HashMap,
    error::Error,
    rc::Rc,
    sync::mpsc,
    time::{Duration, Instant},
};

type Result<T = ()> = std::result::Result<T, Box<dyn Error>>;

/// Failure watchdog for cross-thread deliveries; channels establish the ordering.
const WATCHDOG: Duration = Duration::from_secs(20);

/// Height of the list viewport in `windowed_list.js`.
const VIEWPORT: f64 = 200.0;

/// Rows `windowed_list.js` prepends when its edit button is pressed.
const PREPENDED: u32 = 5;

/// Measurement continuation frames one input may need before the list is quiet.
const MAX_CONTINUATIONS: usize = 64;

/// Request and answer rounds a healthy list needs to settle at rest.
const MAX_ROUNDS: usize = 16;

/// Background `windowed_list.js` gives a focus-visible row.
const ROW_FOCUS: dekto_core::Color = dekto_core::Color {
    r: 0x66,
    g: 0xcc,
    b: 0x99,
    a: 255,
};

/// After which commit `windowed_list.js` blocks the JS thread on its own.
#[derive(Clone, Copy)]
enum Stall {
    Never,
    OnMount,
    OnSelect,
}

/// What `windowed_list.js` reads from `globalThis.windowedTest`.
struct Config {
    count: u32,
    row_height: f64,
    measured: bool,
    initial: u32,
    stall: Stall,
    scroll_target: Option<u32>,
    stick_to_end: bool,
}

impl Config {
    fn fixed() -> Self {
        Self {
            count: 10_000,
            row_height: 20.0,
            measured: false,
            initial: 10,
            stall: Stall::Never,
            scroll_target: None,
            stick_to_end: false,
        }
    }

    fn prelude(&self) -> String {
        format!(
            "globalThis.windowedTest={{count:{},rowHeight:{},measured:{},initial:{},stall:\"{}\",scrollTarget:{},stickToEnd:{}}};",
            self.count,
            self.row_height,
            self.measured,
            self.initial,
            match self.stall {
                Stall::Never => "never",
                Stall::OnMount => "mount",
                Stall::OnSelect => "select",
            },
            self.scroll_target
                .map_or_else(|| "undefined".into(), |target| target.to_string()),
            self.stick_to_end
        )
    }
}

/// The `list_rows` declaration of one batch, which is what a range answer changes.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Rows {
    revision: u64,
    count: u32,
    runs: Vec<(u32, u32)>,
    spliced: bool,
}

impl Rows {
    fn of(batch: &dekto_core::Batch) -> Option<Self> {
        batch.ops.iter().find_map(|op| match op {
            Op::ListRows(request) => Some(Self {
                revision: request.revision(),
                count: request.count(),
                runs: request
                    .mounted()
                    .iter()
                    .map(|run| (run.start, run.count))
                    .collect(),
                spliced: !request.splices().is_empty(),
            }),
            _ => None,
        })
    }

    /// The single run a window `[start, end)` with no pin declares.
    fn window(range: ListRange) -> Vec<(u32, u32)> {
        vec![(range.start(), range.end() - range.start())]
    }
}

/// JS output in the order the JS thread produced it.
#[derive(Debug)]
enum Seen {
    /// A batch, already submitted to the native queue, and its `list_rows` op.
    Batch(Option<Rows>),
    /// A console line.
    Log(String),
}

/// The buttons and the list of `windowed_list.js`, found by structure.
#[derive(Clone, Copy)]
struct App {
    hold: NodeId,
    edit: NodeId,
    probe: NodeId,
    list: NodeId,
    select: NodeId,
}

fn find(tree: &Tree) -> Option<App> {
    let column = tree.roots().next()?.children().next()?;
    let mut children = column.children().map(NodeRef::id);
    let (hold, edit, probe, list, select) = (
        children.next()?,
        children.next()?,
        children.next()?,
        children.next()?,
        children.next()?,
    );
    let listed = matches!(
        tree.get(list)?.kind(),
        NodeKind::Element(Kind::View(props)) if props.list.as_ref().is_some_and(|list| list.windowed)
    );
    listed.then_some(App {
        hold,
        edit,
        probe,
        list,
        select,
    })
}

/// A mounted row: its keyed wrapper and the focusable content `renderItem` returned.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Mounted {
    wrapper: NodeId,
    content: NodeId,
}

/// Mounted rows by the logical index their text shows, in O(mounted rows).
fn mounted(tree: &Tree, list: NodeId) -> HashMap<u32, Mounted> {
    let Some(list) = tree.get(list) else {
        return HashMap::new();
    };
    list.children()
        .filter_map(|wrapper| {
            let content = wrapper.children().next()?;
            let raw = content.children().next()?.children().next()?;
            let NodeKind::Element(Kind::Raw(label)) = raw.kind() else {
                return None;
            };
            Some((
                label.parse().ok()?,
                Mounted {
                    wrapper: wrapper.id(),
                    content: content.id(),
                },
            ))
        })
        .collect()
}

fn ranges(events: &[Event]) -> Vec<ListRange> {
    events
        .iter()
        .filter_map(|event| match event.kind {
            EventKind::ListRange(range) => Some(range),
            _ => None,
        })
        .collect()
}

/// A running session of `windowed_list.js` against a headless native window.
struct Harness {
    /// Declared first so it drops first: a test that fails while JS is held must
    /// release it before the session joins the JS thread.
    release: mpsc::Sender<()>,
    native: Headless,
    session: Rc<RefCell<Session>>,
    seen: mpsc::Receiver<Seen>,
    stalled: mpsc::Receiver<()>,
    /// Every native event posted so far, for order checks.
    events: Vec<Event>,
    /// Every console line JS logged so far, in order.
    logs: Vec<String>,
    app: Option<App>,
    /// The latest `list_rows` declaration native applied.
    committed: Option<Rows>,
}

impl Harness {
    fn start(config: &Config) -> Result<Self> {
        let source = format!(
            "{}{}",
            config.prelude(),
            test_app::bundle("windowed_list.js")?
        );
        let session = Rc::new(RefCell::new(single_session()));
        let events = session.clone();
        let native = Headless::with_events(move |event| events.borrow_mut().event(event))?;
        let (sender, seen) = mpsc::channel();
        let (entered, stalled) = mpsc::channel();
        let (release, resume) = mpsc::channel::<()>();
        let handler = session.borrow().output_handler(native.handle());
        let output = move |output: Output| {
            let entry = match &output {
                Output::Batch(batch) => Some(Seen::Batch(Rows::of(batch))),
                Output::Console { text, .. } => Some(Seen::Log(text.clone())),
                _ => None,
            };
            let stall = matches!(&entry, Some(Seen::Log(text)) if text == "stall");
            // Submit first, so a batch the test sees is already in the native queue.
            handler(output);
            // The receivers outlive the session, which joins this thread in `finish`.
            if let Some(entry) = entry {
                let _ = sender.send(entry);
            }
            if stall {
                let _ = entered.send(());
                // The JS thread waits here, in the middle of running the app's code.
                let _ = resume.recv();
            }
        };
        session.borrow_mut().start_with_output(
            dekto_js::Options {
                source,
                name: "windowed_list.js".into(),
                startup: dekto_core::Startup {
                    version: dekto_core::PROTOCOL_VERSION,
                    roots: vec![native.root()],
                    environment: crate::initial_environment(native.root(), 640.0, 480.0),
                    fonts: dekto_core::FontFamilies::default(),
                },
                limits: dekto_js::Limits::default(),
                updates: dekto_js::UpdateFeed::default(),
                modules: dekto_js::NativeModules::default(),
                http: dekto_js::NativeHttp::default(),
                sockets: dekto_js::NativeSockets::default(),
                files: dekto_js::NativeFiles::default(),
                storage: dekto_js::Options::memory_storage(),
                refresh: false,
            },
            native.handle(),
            output,
        );
        Ok(Self {
            release,
            native,
            session,
            seen,
            stalled,
            events: Vec::new(),
            logs: Vec::new(),
            app: None,
            committed: None,
        })
    }

    fn app(&self) -> Result<App> {
        self.app.ok_or_else(|| "the app has not mounted".into())
    }

    /// The next JS output; console lines are also recorded in `logs`.
    fn next_seen(&mut self) -> Result<Seen> {
        let seen = self.seen.recv_timeout(WATCHDOG)?;
        if let Seen::Log(text) = &seen {
            self.logs.push(text.clone());
        }
        Ok(seen)
    }

    /// Waits for the next batch.
    fn next_batch(&mut self) -> Result<Option<Rows>> {
        loop {
            if let Seen::Batch(rows) = self.next_seen()? {
                return Ok(rows);
            }
        }
    }

    /// Native events posted since the previous call, and the range requests among them.
    fn posts(&mut self) -> Vec<ListRange> {
        let events = self.native.take_events();
        let posted = ranges(&events);
        self.events.extend(events);
        posted
    }

    /// Draws the measurement continuation frames the renderer asks for.
    fn quiesce(&mut self) -> Result {
        for _ in 0..MAX_CONTINUATIONS {
            if self.native.next_frame() == 0 {
                return Ok(());
            }
        }
        Err("the list kept asking for frames".into())
    }

    /// Applies one queued batch, `rows` being its declaration, then lets the list
    /// measure and returns the requests native posted after those frames.
    fn apply(&mut self, rows: Option<Rows>) -> Result<Vec<ListRange>> {
        self.native.apply_next()?;
        if self.app.is_none() {
            self.app = self.native.inspect(find);
        }
        if rows.is_some() {
            self.committed = rows;
        }
        self.quiesce()?;
        Ok(self.posts())
    }

    /// Answers requests with healthy JS until a frame posts none. The probe marks
    /// the end of each round: it is ordered after every request posted before it,
    /// so every answer to them arrives before its marker.
    fn settle(&mut self, mut posted: Vec<ListRange>) -> Result {
        for _ in 0..MAX_ROUNDS {
            if posted.is_empty() {
                return Ok(());
            }
            let batches = self.through_probe(false)?;
            posted.clear();
            for rows in batches {
                posted.extend(self.apply(rows)?);
            }
        }
        Err("the list did not settle".into())
    }

    /// Clicks the probe and returns the batches JS sent before logging its marker,
    /// releasing a held JS thread first when `held`.
    fn through_probe(&mut self, held: bool) -> Result<Vec<Option<Rows>>> {
        let probe = self.app()?.probe;
        assert!(self.native.click_node(probe), "probe not painted");
        // Nothing moved since the last frame, so the click's frame posts no request.
        assert!(self.posts().is_empty());
        if held {
            self.release.send(())?;
        }
        let mut batches = Vec::new();
        loop {
            match self.next_seen()? {
                Seen::Batch(rows) => batches.push(rows),
                Seen::Log(text) if text == "probe" => return Ok(batches),
                Seen::Log(_) => {}
            }
        }
    }

    /// Presses `button`, whose handler blocks JS, and returns once JS is inside it.
    fn hold(&mut self, button: NodeId) -> Result {
        assert!(self.native.click_node(button), "button not painted");
        self.stalled.recv_timeout(WATCHDOG)?;
        assert!(self.posts().is_empty());
        Ok(())
    }

    fn offset(&mut self) -> Result<f64> {
        let list = self.app()?.list;
        Ok(self
            .native
            .precise_scroll_offset(list)
            .ok_or("the list has no scroll state")?
            .y)
    }

    fn list_bounds(&mut self) -> Result<dekto_gpui::headless::PaintedBounds> {
        let list = self.app()?.list;
        Ok(self.native.painted_bounds(list).ok_or("list not painted")?)
    }

    /// Sends `steps` wheel events of `delta` points at the list and checks every one
    /// moves the offset. Returns the requests posted on the way.
    fn fling(&mut self, steps: usize, delta: f32) -> Result<Vec<ListRange>> {
        let center = self.list_bounds()?.center();
        let mut posted = Vec::new();
        for _ in 0..steps {
            let before = self.offset()?;
            self.native.scroll_at(center, 0.0, delta);
            self.quiesce()?;
            let after = self.offset()?;
            assert!(
                (after - before) * f64::from(-delta.signum()) > 0.0,
                "scrolling stopped at {before}"
            );
            posted.extend(self.posts());
        }
        Ok(posted)
    }

    fn revision(&mut self) -> u64 {
        self.native.inspect(Tree::revision)
    }

    fn mounted(&mut self) -> Result<HashMap<u32, Mounted>> {
        let list = self.app()?.list;
        Ok(self.native.inspect(|tree| mounted(tree, list)))
    }

    /// Points spread over the viewport, in window coordinates.
    fn probes(&mut self) -> Result<Vec<(f32, f32)>> {
        let bounds = self.list_bounds()?;
        Ok([0.05_f32, 0.5, 0.95]
            .into_iter()
            .map(|fraction| {
                (
                    bounds.x + bounds.width / 2.0,
                    bounds.y + bounds.height * fraction,
                )
            })
            .collect())
    }

    /// The viewport shows only placeholders: no mounted row is painted and the
    /// pointer hovers no row anywhere over it (each row hovers when hit).
    fn assert_placeholders(&mut self) -> Result {
        let rows = self.mounted()?;
        for row in rows.values() {
            assert!(
                self.native.painted_bounds(row.wrapper).is_none(),
                "a mounted row is still painted"
            );
        }
        for point in self.probes()? {
            self.native.move_pointer(point);
            let hovered = self.native.hovered();
            assert!(
                !rows.values().any(|row| hovered.contains(&row.content)),
                "a row is hit at {point:?}: {hovered:?}"
            );
        }
        self.native.exit_pointer();
        assert!(self.posts().is_empty());
        Ok(())
    }

    /// Every logical row the viewport shows is a mounted, painted row at its exact
    /// place, and pointer hits land on rows.
    fn assert_viewport_mounted(&mut self, row_height: f64) -> Result {
        let offset = self.offset()?;
        let top = f64::from(self.list_bounds()?.y);
        let rows = self.mounted()?;
        let first = (offset / row_height).floor();
        let last = ((offset + VIEWPORT) / row_height).ceil();
        let mut index = first;
        while index < last {
            #[expect(
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                reason = "the indices are small positive integers here"
            )]
            let logical = index as u32;
            let row = rows
                .get(&logical)
                .ok_or_else(|| format!("viewport row {logical} is not mounted"))?;
            let bounds = self
                .native
                .painted_bounds(row.wrapper)
                .ok_or_else(|| format!("viewport row {logical} is not painted"))?;
            let expected = top + index * row_height - offset;
            assert!(
                (f64::from(bounds.y) - expected).abs() < 0.01,
                "row {logical} at {} instead of {expected}",
                bounds.y
            );
            index += 1.0;
        }
        for point in self.probes()? {
            self.native.move_pointer(point);
            let hovered = self.native.hovered();
            assert!(
                rows.values().any(|row| hovered.contains(&row.content)),
                "no row under {point:?}: {hovered:?}"
            );
        }
        self.native.exit_pointer();
        // Hover changes post nothing; a request here would be a new round.
        let _ = self.posts();
        Ok(())
    }

    /// Shuts the session down; it must have seen no runtime or renderer failure.
    fn finish(self) {
        assert_eq!(self.session.borrow_mut().finish(Ok(())), Outcome::Success);
    }
}

/// Starts `config`, applies the first commit and settles the initial reservoir.
fn settled(config: &Config) -> Result<Harness> {
    let mut harness = Harness::start(config)?;
    let rows = harness.next_batch()?;
    let posted = harness.apply(rows)?;
    harness.settle(posted)?;
    Ok(harness)
}

/// Holds JS, flings far past the mounted rows, and releases. Returns the newest
/// request native posted while JS was held and JS's one answer, which is queued but
/// not yet applied.
fn fling_while_held(harness: &mut Harness) -> Result<(ListRange, Rows)> {
    let app = harness.app()?;
    harness.hold(app.hold)?;
    let revision = harness.revision();
    let nodes = harness.native.inspect(|tree| tree.nodes().count());
    let start = Instant::now();
    let posted = harness.fling(30, -1_000.0)?;
    eprintln!(
        "30 wheel frames while JS was held: {:.1} ms, {} requests posted",
        start.elapsed().as_secs_f64() * 1000.0,
        posted.len()
    );
    // Requests kept coming as the fling travelled, each a different window.
    assert!(posted.len() >= 2, "{posted:?}");
    for pair in posted.windows(2) {
        if let [older, newer] = pair {
            assert!(newer.start() > older.start(), "{posted:?}");
        }
    }
    let committed = harness.committed.clone().ok_or("no declaration")?;
    assert!(
        posted
            .iter()
            .all(|range| range.revision() == committed.revision)
    );
    let newest = *posted.last().ok_or("no request")?;
    harness.assert_placeholders()?;
    // None of this reached JS: no commit was sent, applied or pending.
    assert_eq!(harness.revision(), revision);
    assert_eq!(harness.native.inspect(|tree| tree.nodes().count()), nodes);
    // The only output since the hold is its own console line.
    assert!(
        harness
            .seen
            .try_iter()
            .all(|seen| matches!(&seen, Seen::Log(text) if text == "stall"))
    );
    assert!(harness.native.apply_next().is_err());
    // Released, JS acts on one request: the newest. The probe was clicked while JS
    // was held, so it is ordered after every request posted during the fling.
    let batches = harness.through_probe(true)?;
    let expected = Rows {
        revision: committed.revision,
        count: committed.count,
        runs: Rows::window(newest),
        spliced: false,
    };
    assert_eq!(batches, vec![Some(expected.clone())]);
    Ok((newest, expected))
}

#[test]
fn a_held_js_thread_scrolls_over_placeholders_and_answers_only_the_newest_request() -> Result {
    let started = Instant::now();
    let config = Config::fixed();
    let mut harness = settled(&config)?;
    let initial = harness.mounted()?.len();
    assert!(initial > usize::try_from(config.initial)?, "{initial} rows");
    assert!(initial < 100, "{initial} rows");
    harness.assert_viewport_mounted(config.row_height)?;
    let (_, answer) = fling_while_held(&mut harness)?;
    let posted = harness.apply(Some(answer))?;
    harness.assert_viewport_mounted(config.row_height)?;
    harness.settle(posted)?;
    harness.assert_viewport_mounted(config.row_height)?;
    harness.finish();
    eprintln!(
        "held fling: {:.0} ms",
        started.elapsed().as_secs_f64() * 1000.0
    );
    Ok(())
}

#[test]
fn a_data_edit_in_flight_drops_the_stale_request_and_native_requests_again() -> Result {
    let started = Instant::now();
    let config = Config::fixed();
    let mut harness = settled(&config)?;
    let app = harness.app()?;
    let before = harness.committed.clone().ok_or("no declaration")?;
    // JS is held inside the edit button's handler, before it edits the data.
    harness.hold(app.edit)?;
    let posted = harness.fling(4, -1_000.0)?;
    let stale = *posted.last().ok_or("no request while held")?;
    assert_eq!(stale.revision(), before.revision);
    // Released, the handler commits the prepend (revision + 1) before JS reads the
    // request, which then names an old revision and produces nothing.
    let batches = harness.through_probe(true)?;
    let edit = Rows {
        revision: before.revision + 1,
        count: before.count + PREPENDED,
        runs: before
            .runs
            .iter()
            .map(|&(start, count)| (start + PREPENDED, count))
            .collect(),
        spliced: true,
    };
    assert_ne!(edit.runs, Rows::window(stale));
    assert_eq!(batches, vec![Some(edit.clone())]);
    // Native requests again, against the new revision, and JS answers that.
    let reposted = harness.apply(Some(edit))?;
    let fresh = *reposted.last().ok_or("native did not request again")?;
    assert_eq!(fresh.revision(), before.revision + 1);
    let answer = harness.next_batch()?;
    assert_eq!(
        answer
            .as_ref()
            .map(|rows| (rows.revision, rows.runs.clone())),
        Some((before.revision + 1, Rows::window(fresh)))
    );
    let posted = harness.apply(answer)?;
    harness.assert_viewport_mounted(config.row_height)?;
    harness.settle(posted)?;
    harness.assert_viewport_mounted(config.row_height)?;
    harness.finish();
    eprintln!(
        "edit in flight: {:.0} ms",
        started.elapsed().as_secs_f64() * 1000.0
    );
    Ok(())
}

#[test]
fn tab_at_the_mounted_edge_waits_for_the_next_row_and_focuses_it_once_mounted() -> Result {
    let started = Instant::now();
    let config = Config {
        initial: 5,
        stall: Stall::OnMount,
        ..Config::fixed()
    };
    let mut harness = Harness::start(&config)?;
    let rows = harness.next_batch()?;
    let mut posted = harness.apply(rows)?;
    // JS is held right after mounting, so the first request waits unanswered.
    harness.stalled.recv_timeout(WATCHDOG)?;
    let mounted = harness.mounted()?;
    assert_eq!(mounted.len(), 5);
    let last = *mounted.get(&4).ok_or("row 4 is not mounted")?;
    assert!(harness.native.click_node(last.content));
    // Hover would outrank the focus overlay this test reads.
    harness.native.exit_pointer();
    harness
        .native
        .key("tab", dekto_core::Modifiers::default(), true, false);
    posted.extend(harness.posts());
    // The traversal waits at the edge: row 4 keeps focus (now focus-visible), no
    // blur is sent, and a request covers row 5.
    assert_eq!(
        harness.native.painted_background(last.content),
        Some(ROW_FOCUS)
    );
    assert!(
        !harness
            .events
            .iter()
            .any(|event| event.kind == EventKind::Blur)
    );
    assert!(
        harness
            .events
            .iter()
            .any(|event| event.node == last.content
                && matches!(event.kind, EventKind::KeyDown { .. }))
    );
    assert!(
        posted
            .iter()
            .any(|range| range.start() <= 5 && range.end() > 5),
        "{posted:?}"
    );
    assert!(!harness.mounted()?.contains_key(&5));
    // Released, JS answers; the commit that mounts row 5 completes the Tab.
    harness.release.send(())?;
    let answer = harness.next_batch()?;
    harness.apply(answer)?;
    let next = *harness.mounted()?.get(&5).ok_or("row 5 was not mounted")?;
    assert_eq!(
        harness.native.painted_background(next.content),
        Some(ROW_FOCUS)
    );
    assert_ne!(
        harness.native.painted_background(last.content),
        Some(ROW_FOCUS)
    );
    harness
        .native
        .key("tab", dekto_core::Modifiers::default(), false, false);
    let _ = harness.posts();
    assert!(
        harness.events.iter().any(
            |event| event.node == last.content && matches!(event.kind, EventKind::KeyUp { .. })
        )
    );
    while harness.logs.last().map(String::as_str) != Some("up:4:tab") {
        harness.next_seen()?;
    }
    // Key-down, then the mount moves focus, then key-up reaches the key-down target.
    assert_eq!(
        harness.logs,
        [
            "stall",
            "focus:4",
            "down:4:tab",
            "blur:4",
            "focus:5",
            "up:4:tab"
        ]
    );
    harness.finish();
    eprintln!(
        "tab at the edge: {:.0} ms",
        started.elapsed().as_secs_f64() * 1000.0
    );
    Ok(())
}

#[test]
fn a_measured_windowed_list_remounts_rows_at_their_remembered_extents() -> Result {
    let started = Instant::now();
    let config = Config {
        measured: true,
        row_height: 30.0,
        ..Config::fixed()
    };
    let mut harness = settled(&config)?;
    let app = harness.app()?;
    let center = harness.list_bounds()?.center();
    // Rows 10 onwards at the top, measured at 30 points against a 20-point estimate.
    harness.native.scroll_at(center, 0.0, -300.0);
    harness.quiesce()?;
    let posted = harness.posts();
    harness.settle(posted)?;
    let offset = harness.offset()?;
    assert!((offset - 300.0).abs() < 0.01, "{offset}");
    harness.assert_viewport_mounted(config.row_height)?;
    let (_, answer) = fling_while_held(&mut harness)?;
    let posted = harness.apply(Some(answer))?;
    harness.settle(posted)?;
    assert!(
        !harness.mounted()?.contains_key(&10),
        "row 10 stayed mounted"
    );
    // Back to the same offset with JS held: the rows there are placeholders, laid
    // out at the extents measured before they unmounted.
    harness.hold(app.hold)?;
    harness.native.scroll_at(center, 0.0, 10_000_000.0);
    harness.quiesce()?;
    assert!(harness.offset()?.abs() < 0.01);
    harness.native.scroll_at(center, 0.0, -300.0);
    harness.quiesce()?;
    let back = harness.offset()?;
    assert!((back - offset).abs() < 0.01, "{back}");
    let posted = harness.posts();
    assert!(
        posted.last().is_some_and(|range| range.start() <= 10),
        "{posted:?}"
    );
    harness.assert_placeholders()?;
    let batches = harness.through_probe(true)?;
    let [answer] =
        <[Option<Rows>; 1]>::try_from(batches).map_err(|batches| format!("{batches:?}"))?;
    // Remounting and remeasuring them moves nothing.
    let posted = harness.apply(answer)?;
    assert!((harness.offset()? - back).abs() < 0.01);
    harness.assert_viewport_mounted(config.row_height)?;
    harness.settle(posted)?;
    assert!((harness.offset()? - back).abs() < 0.01);
    harness.assert_viewport_mounted(config.row_height)?;
    harness.finish();
    eprintln!(
        "measured remount: {:.0} ms",
        started.elapsed().as_secs_f64() * 1000.0
    );
    Ok(())
}

#[expect(
    clippy::float_cmp,
    reason = "fixed lists guarantee an exact logical offset, even past f32 precision"
)]
#[test]
fn a_list_ref_jump_mounts_row_500000_of_one_million_at_the_exact_offset() -> Result {
    let config = Config {
        count: 1_000_000,
        scroll_target: Some(500_000),
        ..Config::fixed()
    };
    let mut harness = settled(&config)?;
    let app = harness.app()?;
    assert!(!harness.mounted()?.contains_key(&500_000));
    assert!(harness.native.click_node(app.hold));
    let command = harness.next_batch()?;
    // The ref emits a scroll-only commit; no row declaration changes yet.
    assert_eq!(command, None);
    let posted = harness.apply(command)?;
    assert_eq!(harness.offset()?, 10_000_000.0);
    assert_eq!(posted.len(), 1);
    let request = *posted.first().ok_or("no range request after jump")?;
    assert!(request.start() <= 500_000 && request.end() > 500_000);
    harness.assert_placeholders()?;
    harness.settle(posted)?;
    assert_eq!(harness.offset()?, 10_000_000.0);
    let mounted = harness.mounted()?;
    assert!(mounted.contains_key(&500_000));
    assert!(!mounted.contains_key(&0));
    let declared = harness.committed.as_ref().ok_or("no row declaration")?;
    assert_eq!(declared.runs, Rows::window(request));
    assert_eq!(
        mounted.len(),
        usize::try_from(request.end() - request.start())?
    );
    assert!(
        mounted
            .keys()
            .all(|row| *row >= request.start() && *row < request.end())
    );
    harness.assert_viewport_mounted(config.row_height)?;
    harness.finish();
    Ok(())
}

/// Wheels the list by each of `steps`, in points towards its end, and lets JS answer after
/// each, or only after the last if it is `held`.
fn travel(harness: &mut Harness, steps: &[f32], held: bool) -> Result {
    let center = harness.list_bounds()?.center();
    if held {
        let button = harness.app()?.hold;
        harness.hold(button)?;
    }
    for step in steps {
        harness.native.scroll_at(center, 0.0, -step);
        harness.quiesce()?;
        let posted = harness.posts();
        if !held {
            harness.settle(posted)?;
        }
    }
    if held {
        for rows in harness.through_probe(true)? {
            let posted = harness.apply(rows)?;
            harness.settle(posted)?;
        }
    }
    Ok(())
}

/// The list shows its last rows, each at its place, up to the bottom of the viewport.
fn assert_end_mounted(harness: &mut Harness, config: &Config) -> Result {
    let bounds = harness.list_bounds()?;
    let (top, rows) = (f64::from(bounds.y), harness.mounted()?);
    let mut bottom = top + f64::from(bounds.height);
    for row in (0..config.count).rev() {
        if bottom <= top {
            break;
        }
        let mounted = rows
            .get(&row)
            .ok_or_else(|| format!("viewport row {row} is not mounted"))?;
        let painted = harness
            .native
            .painted_bounds(mounted.wrapper)
            .ok_or_else(|| format!("viewport row {row} is not painted"))?;
        bottom -= config.row_height;
        assert!(
            (f64::from(painted.y) - bottom).abs() < 0.01,
            "row {row} at {} instead of {bottom}",
            painted.y
        );
    }
    Ok(())
}

/// lst-7. The stop on the way back is where the request of that place nearly reaches the
/// start: what is left to ask for is less than a viewport of rows, and no travel is due.
#[test]
fn a_list_scrolled_away_from_its_start_and_back_has_its_first_rows() -> Result {
    for measured in [false, true] {
        for held in [false, true] {
            let config = Config {
                measured,
                ..Config::fixed()
            };
            let mut harness = settled(&config)?;
            travel(&mut harness, &[3_000.0], false)?;
            assert!(!harness.mounted()?.contains_key(&0));
            travel(&mut harness, &[-2_300.0, -700.0], held)?;
            harness.assert_viewport_mounted(config.row_height)?;
            harness.finish();
        }
    }
    Ok(())
}

/// lst-7, as a conversation is read: its rows are measured, it opens at its end, and the
/// reader looks up what was said and comes back.
#[test]
fn a_conversation_scrolled_up_and_back_has_its_last_rows() -> Result {
    for held in [false, true] {
        let config = Config {
            count: 1_000,
            row_height: 30.0,
            measured: true,
            stick_to_end: true,
            ..Config::fixed()
        };
        let mut harness = settled(&config)?;
        assert_end_mounted(&mut harness, &config)?;
        // A step shorter than the viewport leaves no row of them unmeasured.
        travel(&mut harness, &[-150.0; 20], false)?;
        let last = config.count - 1;
        assert!(!harness.mounted()?.contains_key(&last));
        travel(&mut harness, &[2_300.0, 700.0], held)?;
        assert_end_mounted(&mut harness, &config)?;
        harness.finish();
    }
    Ok(())
}

/// lst-8. A list of the same rows that starts another selection, or none, shows what it did:
/// its nodes stay, and native asks for nothing.
#[expect(
    clippy::float_cmp,
    reason = "a list that nothing moves keeps its offset to the bit"
)]
#[test]
fn a_list_given_another_selection_mode_stays_where_it_is() -> Result {
    for measured in [false, true] {
        let config = Config {
            measured,
            ..Config::fixed()
        };
        let mut harness = settled(&config)?;
        let app = harness.app()?;
        travel(&mut harness, &[1_500.0, 1_510.0], false)?;
        let (offset, rows) = (harness.offset()?, harness.mounted()?);
        for mode in ["multiple", "single", "none", "multiple", "none again"] {
            if mode == "none again" {
                // "single" comes between, and is not looked at twice.
                assert!(harness.native.click_node(app.select));
                let batch = harness.next_batch()?;
                harness.apply(batch)?;
            }
            assert!(harness.native.click_node(app.select));
            let batch = harness.next_batch()?;
            assert_eq!(harness.apply(batch)?, [], "{mode}, measured {measured}");
            assert_eq!(harness.offset()?, offset, "{mode}, measured {measured}");
            assert_eq!(harness.mounted()?, rows, "{mode}, measured {measured}");
            harness.assert_viewport_mounted(config.row_height)?;
        }
        harness.finish();
    }
    Ok(())
}

/// lst-8. A list that starts another selection loses the request JS has not read, so native
/// posts it again.
#[test]
fn a_request_dropped_by_another_selection_mode_is_posted_again() -> Result {
    for measured in [false, true] {
        let config = Config {
            measured,
            stall: Stall::OnSelect,
            ..Config::fixed()
        };
        let mut harness = settled(&config)?;
        let app = harness.app()?;
        for mode in ["multiple", "single", "none"] {
            // JS is held once it has sent the mode, before it reads what is posted next.
            assert!(harness.native.click_node(app.select));
            let batch = harness.next_batch()?;
            harness.stalled.recv_timeout(WATCHDOG)?;
            assert!(!harness.fling(4, -1_000.0)?.is_empty(), "{mode}");
            if mode != "multiple" {
                // As the session does for a batch that ends a selection.
                harness.session.borrow_mut().retired(&[app.list]);
            }
            let posted = harness.apply(batch)?;
            assert_eq!(posted.is_empty(), mode == "multiple", "{mode}");
            harness.release.send(())?;
            let posted = match posted {
                posted if posted.is_empty() => {
                    let answer = harness.next_batch()?;
                    harness.apply(answer)?
                }
                posted => posted,
            };
            harness.settle(posted)?;
            harness.assert_viewport_mounted(config.row_height)?;
        }
        harness.finish();
    }
    Ok(())
}
