//! Tab traversal and focus reveal in lists with sticky headers: windowed gaps beside
//! a distant pinned header, and reveals that reserve the pinned header's length.
// Rows, headers and offsets are whole points, so float equality is exact by design.
#![allow(clippy::float_cmp)]
use super::{fixtures::*, *};
use std::collections::{BTreeSet, HashMap};
use tansy_core::{
    EstimatedItemExtent, ItemExtent, ListAxis, ListConfig, ListExtent, ListMetadata, ListRowKind,
    ListRowMetadata, ListRowsRequest, ListRun, ListSplice, Overscan,
};

const LIST: u64 = 65_536;
const AFTER: u64 = 65_537;

/// Node identities allocated in creation order, as core requires, by logical row.
#[derive(Default)]
struct Ids {
    next: u64,
    rows: HashMap<u32, u64>,
    buttons: HashMap<u32, u64>,
}

impl Ids {
    fn allocate(&mut self) -> u64 {
        self.next += 1;
        100_000 + self.next
    }

    fn row(&self, row: u32) -> NodeId {
        id(*self
            .rows
            .get(&row)
            .unwrap_or_else(|| unreachable!("row {row} was mounted")))
    }

    fn button(&self, row: u32) -> NodeId {
        id(*self
            .buttons
            .get(&row)
            .unwrap_or_else(|| unreachable!("header {row} was mounted")))
    }
}

/// A focus destination by logical row: an ordinary row or a header's button.
#[derive(Clone, Copy)]
enum Target {
    Row(u32),
    Button(u32),
}

impl Target {
    fn node(self, ids: &Ids) -> NodeId {
        match self {
            Self::Row(row) => ids.row(row),
            Self::Button(row) => ids.button(row),
        }
    }
}

fn headers(rows: &[u32]) -> Result<ListMetadata, Box<dyn Error>> {
    if rows.is_empty() {
        return Ok(ListMetadata::default());
    }
    let entries = rows
        .iter()
        .map(|&row| ListRowMetadata::new(row, ListRowKind::Header, true))
        .collect::<Result<Vec<_>, _>>()?;
    Ok(ListMetadata::new(&entries)?)
}

struct Shape {
    count: u32,
    horizontal: bool,
    windowed: bool,
    /// Viewport length along the main axis; the cross axis is 200 points.
    viewport: f64,
    /// A fixed 20-point extent, or an estimated list of 20 points.
    measured: bool,
    header_rows: Vec<u32>,
    /// Main-axis length of each header row in a measured list.
    header_extent: f64,
}

impl Shape {
    fn fixed(count: u32, header_rows: &[u32]) -> Self {
        Self {
            count,
            horizontal: false,
            windowed: false,
            viewport: 100.0,
            measured: false,
            header_rows: header_rows.to_vec(),
            header_extent: 20.0,
        }
    }

    fn config(&self) -> Result<ListConfig, Box<dyn Error>> {
        Ok(ListConfig {
            row_metadata: headers(&self.header_rows)?,
            windowed: self.windowed,
            axis: if self.horizontal {
                ListAxis::Horizontal
            } else {
                ListAxis::Vertical
            },
            extent: if self.measured {
                ListExtent::Estimated(EstimatedItemExtent::new(20.0)?)
            } else {
                ListExtent::Fixed(ItemExtent::new(20.0)?)
            },
            overscan: Some(Overscan::new(0.0)?),
        })
    }

    fn header(&self, row: u32) -> bool {
        self.header_rows.contains(&row)
    }

    /// Main-then-cross size in physical axes.
    fn size(&self, main: f64, cross: f64) -> Style {
        if self.horizontal {
            sized(main, cross)
        } else {
            sized(cross, main)
        }
    }

    /// Creates row `row`: an ordinary row is focusable itself; a header is not, and
    /// holds one focusable button instead.
    fn row_ops(&self, row: u32, ids: &mut Ids) -> Vec<Op> {
        let node = ids.allocate();
        ids.rows.insert(row, node);
        let extent = if self.header(row) {
            self.header_extent
        } else {
            20.0
        };
        let style = if self.measured {
            self.size(extent, 200.0)
        } else {
            Style::default()
        };
        if self.header(row) {
            let button = ids.allocate();
            ids.buttons.insert(row, button);
            vec![
                view(node, styled(style)),
                view(
                    button,
                    Props {
                        focusable: true,
                        style: self.size(10.0, 10.0).into(),
                        ..Props::default()
                    },
                ),
                append(node, button),
            ]
        } else {
            vec![view(
                node,
                Props {
                    focusable: true,
                    style: style.into(),
                    ..Props::default()
                },
            )]
        }
    }

    /// The list, its rows `mounted`, and a focusable node after it.
    fn ops(&self, mounted: &BTreeSet<u32>, ids: &mut Ids) -> Result<Vec<Op>, Box<dyn Error>> {
        let mut ops = vec![
            view(
                LIST,
                Props {
                    list: Some(Box::new(self.config()?)),
                    style: self.size(self.viewport, 200.0).into(),
                    ..Props::default()
                },
            ),
            append(0, LIST),
            view(
                AFTER,
                Props {
                    focusable: true,
                    style: sized(10.0, 10.0).into(),
                    ..Props::default()
                },
            ),
            append(0, AFTER),
        ];
        for &row in mounted {
            ops.extend(self.row_ops(row, ids));
            ops.push(Op::Append {
                parent: id(LIST),
                child: ids.row(row),
            });
        }
        if self.windowed {
            ops.push(declaration(self.count, mounted, true)?);
        }
        Ok(ops)
    }
}

fn runs(mounted: &BTreeSet<u32>) -> Vec<ListRun> {
    let mut runs: Vec<ListRun> = Vec::new();
    for &row in mounted {
        match runs.last_mut() {
            Some(run) if run.start + run.count == row => run.count += 1,
            _ => runs.push(ListRun {
                start: row,
                count: 1,
            }),
        }
    }
    runs
}

fn declaration(count: u32, mounted: &BTreeSet<u32>, initial: bool) -> Result<Op, Box<dyn Error>> {
    Ok(Op::ListRows(Box::new(ListRowsRequest::new(
        id(LIST),
        1,
        count,
        runs(mounted).into(),
        if initial {
            vec![ListSplice {
                at: 0,
                remove: 0,
                insert: count,
            }]
            .into()
        } else {
            Box::default()
        },
    )?)))
}

/// What JS does for a range request: mounts `added` in logical order, keeping the
/// rows already mounted, in one batch with the new declaration.
fn remount(
    harness: &mut Harness<'_>,
    added: impl IntoIterator<Item = u32>,
) -> Result<Vec<Op>, Box<dyn Error>> {
    let Harness {
        shape,
        mounted,
        ids,
        ..
    } = harness;
    let mut ops = Vec::new();
    for row in added {
        if !mounted.insert(row) {
            continue;
        }
        ops.extend(shape.row_ops(row, ids));
        let child = ids.row(row);
        ops.push(match mounted.range(row + 1..).next() {
            Some(&before) => Op::Insert {
                parent: id(LIST),
                child,
                before: ids.row(before),
            },
            None => Op::Append {
                parent: id(LIST),
                child,
            },
        });
    }
    ops.push(declaration(shape.count, mounted, false)?);
    Ok(ops)
}

type Recorded = Rc<RefCell<Vec<Event>>>;

/// One surface, the events it delivered, and the list rows mounted in it.
struct Harness<'app> {
    cx: &'app mut gpui::VisualTestContext,
    entity: gpui::Entity<Surface>,
    events: Recorded,
    shape: Shape,
    mounted: BTreeSet<u32>,
    ids: Ids,
}

fn open(
    app: &mut TestAppContext,
    shape: Shape,
    mounted: BTreeSet<u32>,
) -> Result<Harness<'_>, Box<dyn Error>> {
    let events: Recorded = Rc::new(RefCell::new(Vec::new()));
    let recorded = events.clone();
    let (entity, cx) = app.add_window_view(|window, cx| {
        surface(
            Rc::new(move |event| recorded.borrow_mut().push(event)),
            window,
            cx,
        )
    });
    let mut ids = Ids::default();
    commit(cx, &entity, shape.ops(&mounted, &mut ids)?)?;
    Ok(Harness {
        cx,
        entity,
        events,
        shape,
        mounted,
        ids,
    })
}

fn tab(
    cx: &mut gpui::VisualTestContext,
    entity: &gpui::Entity<Surface>,
    reverse: bool,
    down: bool,
    repeat: bool,
) -> Vec<Event> {
    cx.update(|_, cx| {
        entity.update(cx, |surface, cx| {
            surface.renderer.key(
                &surface.tree,
                "tab",
                tansy_core::Modifiers {
                    shift: reverse,
                    ..Default::default()
                },
                down,
                repeat,
            );
            cx.notify();
            surface.renderer.focus_events()
        })
    })
}

fn focus(cx: &mut gpui::VisualTestContext, entity: &gpui::Entity<Surface>, target: NodeId) {
    cx.update(|_, cx| {
        entity.update(cx, |surface, cx| {
            surface.renderer.budget_focus(&surface.tree, target);
            cx.notify();
        });
    });
}

fn target(cx: &mut gpui::VisualTestContext, entity: &gpui::Entity<Surface>) -> Option<NodeId> {
    cx.update(|_, cx| entity.read(cx).renderer.focus_state().0)
}

fn offset(
    cx: &mut gpui::VisualTestContext,
    entity: &gpui::Entity<Surface>,
    horizontal: bool,
) -> f64 {
    let offset = cx
        .update(|_, cx| entity.read(cx).renderer.logical_scroll_offset(id(LIST)))
        .unwrap_or_else(|| unreachable!("test list scrolls"));
    if horizontal { offset.x } else { offset.y }
}

/// Scrolls the list by `distance` logical points with a wheel over its first row.
fn wheel(cx: &mut gpui::VisualTestContext, distance: f32, horizontal: bool) {
    let delta = if horizontal {
        point(px(-distance), px(0.0))
    } else {
        point(px(0.0), px(-distance))
    };
    cx.simulate_event(gpui::ScrollEvent {
        position: point(px(5.0), px(5.0)),
        delta: gpui::ScrollDelta::Pixels(delta),
        ..Default::default()
    });
}

fn settle(cx: &mut gpui::VisualTestContext) {
    for _ in 0..64 {
        if cx.update(gpui::Window::simulate_next_frame) == 0 {
            return;
        }
        cx.run_until_parked();
    }
    unreachable!("measurement frames must settle");
}

/// The logical range requested since `events` was last cleared, if any.
fn requested(events: &Recorded) -> Option<(u32, u32)> {
    events
        .borrow()
        .iter()
        .rev()
        .find_map(|event| match event.kind {
            EventKind::ListRange(range) => Some((range.start(), range.end())),
            _ => None,
        })
}

/// A windowed fixed list scrolled to row 80, with the pinned header 50 mounted far
/// from the reservoir 80..85: rows 51..79 are an unmounted gap between them.
fn distant_pin(app: &mut TestAppContext) -> Result<Harness<'_>, Box<dyn Error>> {
    let mut shape = Shape::fixed(100, &[0, 50]);
    shape.windowed = true;
    let mounted = std::iter::once(50).chain(80..85).collect();
    let harness = open(app, shape, mounted)?;
    wheel(harness.cx, 1_600.0, false);
    assert_eq!(offset(harness.cx, &harness.entity, false), 1_600.0);
    Ok(harness)
}

impl Harness<'_> {
    fn tab(&mut self, reverse: bool, down: bool, repeat: bool) -> Vec<Event> {
        tab(self.cx, &self.entity, reverse, down, repeat)
    }

    fn focus(&mut self, node: NodeId) {
        focus(self.cx, &self.entity, node);
    }

    fn target(&mut self) -> Option<NodeId> {
        target(self.cx, &self.entity)
    }

    fn offset(&mut self) -> f64 {
        offset(self.cx, &self.entity, self.shape.horizontal)
    }

    /// Mounts `rows` the way JS answers a range request, in one batch.
    fn mount(&mut self, rows: impl IntoIterator<Item = u32>) -> TestResult {
        let ops = remount(self, rows)?;
        commit(self.cx, &self.entity, ops)?;
        Ok(())
    }
}

fn key_event(events: &[Event], node: NodeId, up: bool) -> bool {
    events.iter().any(|event| {
        event.node == node
            && if up {
                matches!(event.kind, EventKind::KeyUp { .. })
            } else {
                matches!(event.kind, EventKind::KeyDown { .. })
            }
    })
}

#[::core::prelude::v1::test]
fn tab_from_a_distant_pinned_header_waits_on_the_next_logical_row() -> TestResult {
    let mut app = TestAppContext::single();
    let mut harness = distant_pin(&mut app)?;
    let button = harness.ids.button(50);
    harness.focus(button);
    // Focusing inside the pinned header keeps it pinned instead of scrolling to 1000.
    assert_eq!(harness.offset(), 1_600.0);
    harness.events.borrow_mut().clear();
    let down = harness.tab(false, true, false);
    // Waits on row 51 instead of jumping over the gap to the reservoir's row 80.
    assert_eq!(harness.target(), Some(button));
    assert!(!down.iter().any(|event| event.kind == EventKind::Blur));
    let (start, end) = requested(&harness.events).ok_or("the gap destination is requested")?;
    assert!(
        start <= 51 && end > 51,
        "request {start}..{end} holds row 51"
    );
    // The placeholder reveal leaves row 51 just below the pinned header 50.
    assert_eq!(harness.offset(), 51.0 * 20.0 - 20.0);
    // Held Tab repeats are consumed without advancing or queueing another row.
    for _ in 0..3 {
        let held = harness.tab(false, true, true);
        assert!(key_event(&held, button, false));
    }
    assert_eq!(harness.target(), Some(button));
    harness.mount([51])?;
    assert_eq!(harness.target(), Some(harness.ids.row(51)));
    let up = harness.tab(false, false, false);
    assert!(
        key_event(&up, button, true),
        "key-up goes to the node that received the key-down"
    );
    Ok(())
}

#[::core::prelude::v1::test]
fn shift_tab_from_the_reservoir_waits_instead_of_entering_the_distant_header() -> TestResult {
    let mut app = TestAppContext::single();
    let mut harness = distant_pin(&mut app)?;
    let first = harness.ids.row(80);
    harness.focus(first);
    harness.events.borrow_mut().clear();
    harness.tab(true, true, false);
    assert_eq!(harness.target(), Some(first));
    let (start, end) = requested(&harness.events).ok_or("the gap destination is requested")?;
    assert!(
        start <= 79 && end > 79,
        "request {start}..{end} holds row 79"
    );
    // Row 79 starts above the usable edge below header 50; it is aligned under it.
    assert_eq!(harness.offset(), 79.0 * 20.0 - 20.0);
    let held = harness.tab(true, true, true);
    assert!(key_event(&held, first, false));
    harness.mount([79])?;
    assert_eq!(harness.target(), Some(harness.ids.row(79)));
    let up = harness.tab(true, false, false);
    assert!(key_event(&up, first, true));
    Ok(())
}

/// Tabs until focus reaches `last`, mounting each requested range as JS would, and
/// returns every node focused on the way, in order.
fn walk(
    harness: &mut Harness<'_>,
    reverse: bool,
    last: Target,
) -> Result<Vec<NodeId>, Box<dyn Error>> {
    let mut visited = Vec::new();
    for _ in 0..4 * harness.shape.count {
        let before = harness.target();
        if harness.mounted.contains(&match last {
            Target::Row(row) | Target::Button(row) => row,
        }) && before == Some(last.node(&harness.ids))
        {
            return Ok(visited);
        }
        harness.events.borrow_mut().clear();
        harness.tab(reverse, true, false);
        harness.tab(reverse, false, false);
        if harness.target() == before {
            let (start, end) =
                requested(&harness.events).ok_or("a waiting Tab requests its row")?;
            harness.mount(start..end)?;
        }
        let now = harness.target().ok_or("traversal keeps a focus target")?;
        if Some(now) != before {
            visited.push(now);
        }
    }
    Err("traversal did not reach the last row".into())
}

#[::core::prelude::v1::test]
fn each_header_is_visited_once_in_logical_order_both_directions() -> TestResult {
    let mut shape = Shape::fixed(40, &[0, 10, 20, 30]);
    shape.windowed = true;
    let mut app = TestAppContext::single();
    // Header 10 is the far pin of the reservoir 15..21.
    let mut harness = open(&mut app, shape, std::iter::once(10).chain(15..21).collect())?;
    wheel(harness.cx, 300.0, false);
    harness.focus(harness.ids.button(10));
    let forward = walk(&mut harness, false, Target::Row(39))?;
    let logical = |harness: &Harness<'_>, rows: &mut dyn Iterator<Item = u32>| {
        rows.map(|row| {
            if harness.shape.header(row) {
                Target::Button(row)
            } else {
                Target::Row(row)
            }
            .node(&harness.ids)
        })
        .collect::<Vec<_>>()
    };
    assert_eq!(forward, logical(&harness, &mut (11..40)));
    let backward = walk(&mut harness, true, Target::Button(0))?;
    assert_eq!(backward, logical(&harness, &mut (0..39).rev()));
    Ok(())
}

/// Mounts every row of `shape`, scrolls it by `scroll` and focuses `focused`;
/// returns the settled offset and whether focus stayed on `focused`. Measured rows
/// are all measured first, so prefixes are exact before the scroll.
fn reveal(shape: Shape, scroll: f32, focused: Target) -> Result<(f64, bool), Box<dyn Error>> {
    let mut app = TestAppContext::single();
    let horizontal = shape.horizontal;
    let measured = shape.measured;
    let count = shape.count;
    let mut harness = open(&mut app, shape, (0..count).collect())?;
    settle(harness.cx);
    if measured {
        for _ in 0..count * 2 {
            wheel(harness.cx, 50.0, horizontal);
            settle(harness.cx);
        }
        wheel(harness.cx, -100_000.0, horizontal);
        settle(harness.cx);
    }
    wheel(harness.cx, scroll, horizontal);
    settle(harness.cx);
    assert_eq!(harness.offset(), f64::from(scroll), "test scroll");
    let node = focused.node(&harness.ids);
    harness.focus(node);
    settle(harness.cx);
    Ok((harness.offset(), harness.target() == Some(node)))
}

fn shape(count: u32, header_rows: &[u32], horizontal: bool, windowed: bool) -> Shape {
    let mut shape = Shape::fixed(count, header_rows);
    shape.horizontal = horizontal;
    shape.windowed = windowed;
    shape
}

#[::core::prelude::v1::test]
fn a_row_under_the_pinned_header_is_revealed_below_it_in_every_mode_and_axis() -> TestResult {
    for horizontal in [false, true] {
        for windowed in [false, true] {
            let case = format!("horizontal={horizontal} windowed={windowed}");
            // At 300 header 10 pins over [300, 320), exactly where row 15 lies.
            let list = shape(20, &[0, 10], horizontal, windowed);
            assert_eq!(
                reveal(list, 300.0, Target::Row(15))?,
                (280.0, true),
                "{case}"
            );
            // A row already fully below the header does not move the list.
            let list = shape(20, &[0, 10], horizontal, windowed);
            assert_eq!(
                reveal(list, 300.0, Target::Row(17))?,
                (300.0, true),
                "{case}"
            );
        }
    }
    Ok(())
}

#[::core::prelude::v1::test]
fn a_reveal_across_a_section_boundary_uses_the_header_at_the_proposed_offset() -> TestResult {
    for horizontal in [false, true] {
        for windowed in [false, true] {
            let case = format!("horizontal={horizontal} windowed={windowed}");
            // No header applies at offset 0 (rows 0..5 precede the first one). Row 12
            // in section 5 ends past the 30-point viewport; aligning its end would put
            // it under header 5, pinned at that proposed offset, so it aligns below it.
            let mut short = shape(20, &[5, 15], horizontal, windowed);
            short.viewport = 30.0;
            assert_eq!(reveal(short, 0.0, Target::Row(12))?.0, 220.0, "{case}");
            // Upward from section 15 lands below header 5, the proposed offset's header.
            let mut short = shape(20, &[5, 15], horizontal, windowed);
            short.viewport = 30.0;
            assert_eq!(reveal(short, 330.0, Target::Row(7))?.0, 120.0, "{case}");
        }
    }
    Ok(())
}

#[::core::prelude::v1::test]
fn a_target_inside_the_pinned_header_does_not_scroll_it_back() -> TestResult {
    for horizontal in [false, true] {
        for windowed in [false, true] {
            // Header 10's natural start is 200; it is pinned at 300.
            let list = shape(20, &[0, 10], horizontal, windowed);
            assert_eq!(
                reveal(list, 300.0, Target::Button(10))?,
                (300.0, true),
                "horizontal={horizontal} windowed={windowed}"
            );
        }
    }
    Ok(())
}

#[::core::prelude::v1::test]
fn measured_reveal_reserves_the_corrected_header_extent() -> TestResult {
    for horizontal in [false, true] {
        for windowed in [false, true] {
            let mut measured = shape(20, &[0, 10], horizontal, windowed);
            measured.measured = true;
            measured.header_extent = 40.0;
            // Header 10 measures 40 (estimated 20): it starts at 40 + 9 * 20 = 220,
            // row 13 at 260 + 2 * 20 = 300, under the header pinned over [300, 340).
            assert_eq!(
                reveal(measured, 300.0, Target::Row(13))?,
                (260.0, true),
                "horizontal={horizontal} windowed={windowed}"
            );
        }
    }
    Ok(())
}

#[::core::prelude::v1::test]
fn a_header_filling_the_viewport_keeps_focus_and_aligns_the_target_naturally() -> TestResult {
    for windowed in [false, true] {
        let mut tall = shape(30, &[0, 10], false, windowed);
        tall.measured = true;
        tall.header_extent = 120.0;
        // Header 10 starts at 120 + 9 * 20 = 300 and covers the whole 100-point
        // viewport once pinned at 500; row 16 starts at 420 + 5 * 20 = 520.
        assert_eq!(
            reveal(tall, 500.0, Target::Row(16))?,
            (520.0, true),
            "windowed={windowed}"
        );
    }
    Ok(())
}

#[::core::prelude::v1::test]
fn a_list_without_metadata_reveals_exactly_as_before() -> TestResult {
    for windowed in [false, true] {
        // Under no header, row 15 at the leading edge is already in view.
        let list = shape(20, &[], false, windowed);
        assert_eq!(reveal(list, 300.0, Target::Row(15))?, (300.0, true));
        // Above: align the start. Below: align the end.
        let list = shape(20, &[], false, windowed);
        assert_eq!(reveal(list, 300.0, Target::Row(12))?.0, 240.0);
        let list = shape(20, &[], false, windowed);
        assert_eq!(reveal(list, 0.0, Target::Row(9))?.0, 100.0);
    }
    Ok(())
}
