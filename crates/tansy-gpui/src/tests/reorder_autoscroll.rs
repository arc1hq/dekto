//! Reorder-drag auto-scroll through the production element, on the fake executor
//! clock: the trigger band inside the viewport, speed by depth, nearest scroll
//! container first, every stop, windowed lists with no JS answer and the gap under a
//! still pointer. Offsets move only on animation frames, by executor time.
// An offset that must not move is compared exactly: any drift is the failure.
#![allow(clippy::float_cmp)]
use super::{fixtures::*, *};
use gpui::{Pixels, Point, VisualTestContext};
use std::time::Duration;
use tansy_core::{
    ItemExtent, ListAxis, ListConfig, ListExtent, ListRowsRequest, ListRun, ListSplice, Patch,
    PropsPatch, Scroll,
};

type View = gpui::Entity<Surface>;

/// The logical rows before and after a drag's gap.
type GapRows = (Option<u32>, Option<u32>);

// A batch must create IDs in increasing order: containers take the lower ones.
const OUTER: u64 = 65_536;
const LIST: u64 = 65_537;
/// Row `index` is node `ROW + index`.
const ROW: u64 = 70_000;
// Created after the rows.
const FILLER: u64 = 90_000;

/// Rows are 20 points in a 100-point viewport, so the band is 25 points deep
/// (a quarter of the viewport, under the 32-point cap): inner edges at 25 and 75.
const ROW_EXTENT: f64 = 20.0;
const BAND_TOP: f32 = 25.0;
const BAND_BOTTOM: f32 = 75.0;

fn row(index: u32) -> u64 {
    ROW + u64::from(index)
}

fn config(windowed: bool) -> Result<ListConfig, Box<dyn Error>> {
    Ok(ListConfig {
        outline: false,
        selection: None,
        reorder: true,
        row_metadata: tansy_core::ListMetadata::default(),
        windowed,
        axis: ListAxis::Vertical,
        extent: ListExtent::Fixed(ItemExtent::new(ROW_EXTENT)?),
        overscan: None,
    })
}

/// A `width` × `height` box that keeps its size in a column.
fn unshrunk(width: f64, height: f64) -> Result<Style, Box<dyn Error>> {
    Ok(Style {
        shrink: Some(NonNegative::new(0.0)?),
        ..sized(width, height)
    })
}

/// A 200 × 100 reorderable list of `rows` mounted rows appended to `parent`.
fn list(parent: u64, windowed: bool, rows: u32) -> Result<Vec<Op>, Box<dyn Error>> {
    let mut ops = vec![
        view(
            LIST,
            Props {
                list: Some(Box::new(config(windowed)?)),
                style: unshrunk(200.0, 100.0)?.into(),
                ..Props::default()
            },
        ),
        append(parent, LIST),
    ];
    for index in 0..rows {
        ops.push(view(row(index), styled(Style::default())));
        ops.push(append(LIST, row(index)));
    }
    Ok(ops)
}

/// A windowed declaration of `count` logical rows with the first `mounted` mounted.
fn declaration(count: u32, mounted: u32) -> Result<Op, Box<dyn Error>> {
    Ok(Op::ListRows(Box::new(ListRowsRequest::new(
        id(LIST),
        1,
        count,
        vec![ListRun {
            start: 0,
            count: mounted,
        }]
        .into(),
        vec![ListSplice {
            at: 0,
            remove: 0,
            insert: count,
        }]
        .into(),
    )?)))
}

/// A 100-point vertical `ScrollView` holding the list and 200 points after it.
fn nested(rows: u32) -> Result<Vec<Op>, Box<dyn Error>> {
    let mut ops = vec![view(
        OUTER,
        Props {
            scroll: Scroll::Vertical,
            style: unshrunk(200.0, 100.0)?.into(),
            ..Props::default()
        },
    )];
    ops.extend(list(OUTER, false, rows)?);
    ops.extend([
        view(FILLER, styled(unshrunk(10.0, 200.0)?)),
        append(OUTER, FILLER),
        append(0, OUTER),
    ]);
    Ok(ops)
}

struct Window {
    view: View,
    cx: VisualTestContext,
    events: Rc<RefCell<Vec<Event>>>,
}

impl Window {
    fn open(ops: Vec<Op>) -> Result<Self, Box<dyn Error>> {
        let events: Rc<RefCell<Vec<Event>>> = Rc::default();
        let emitted = events.clone();
        let mut app = TestAppContext::single();
        let window = app.open_window(size(px(640.0), px(480.0)), move |window, cx| {
            surface(
                Rc::new(move |event| emitted.borrow_mut().push(event)),
                window,
                cx,
            )
        });
        let view = window
            .root(&mut app)
            .unwrap_or_else(|_| unreachable!("new test window has a root"));
        let mut cx = VisualTestContext::from_window(window.into(), &app);
        cx.update(|window, _| window.activate_window());
        commit(&mut cx, &view, ops)?;
        events.borrow_mut().clear();
        Ok(Self { view, cx, events })
    }

    /// A list of `rows` mounted rows at the root.
    fn plain(rows: u32) -> Result<Self, Box<dyn Error>> {
        Self::open(list(0, false, rows)?)
    }

    /// The window point `y` points down the list's box, 50 points in.
    fn at(&mut self, y: f32) -> Result<Point<Pixels>, Box<dyn Error>> {
        let bounds = painted(&mut self.cx, &self.view, id(LIST)).ok_or("list not painted")?;
        Ok(bounds.origin + point(px(50.0), px(y)))
    }

    /// Presses row 1 and drags 4 points down, past the threshold.
    fn start(&mut self) -> Result<(), Box<dyn Error>> {
        let start = self.at(30.0)?;
        self.cx
            .simulate_mouse_down(start, MouseButton::Left, Modifiers::default());
        self.drag(start + point(px(0.0), px(4.0)));
        if !matches!(self.probe(), Some((true, _))) {
            return Err("the press did not become a drag".into());
        }
        Ok(())
    }

    /// A move with the primary button held.
    fn drag(&mut self, position: Point<Pixels>) {
        self.cx
            .simulate_mouse_move(position, Some(MouseButton::Left), Modifiers::default());
    }

    /// A held move to list point `y`.
    fn drag_to(&mut self, y: f32) -> Result<(), Box<dyn Error>> {
        let position = self.at(y)?;
        self.drag(position);
        Ok(())
    }

    fn release(&mut self, position: Point<Pixels>) {
        self.cx
            .simulate_mouse_up(position, MouseButton::Left, Modifiers::default());
    }

    /// Advances the executor clock, then delivers the animation frames requested so
    /// far and draws what they cause. Returns how many frame requests there were.
    fn step(&mut self, milliseconds: u64) -> usize {
        self.cx
            .executor()
            .advance_clock(Duration::from_millis(milliseconds));
        let requested = self.cx.update(gpui::Window::simulate_next_frame);
        self.cx.run_until_parked();
        requested
    }

    /// One redraw that no animation frame asked for.
    fn refresh(&mut self) {
        self.cx.update(|window, _| window.refresh());
        self.cx.run_until_parked();
    }

    fn commit(&mut self, ops: Vec<Op>) -> Result<(), tansy_core::ApplyError> {
        commit(&mut self.cx, &self.view, ops)
    }

    fn key(&mut self, name: &str) {
        self.cx.update(|_, cx| {
            self.view.update(cx, |surface, cx| {
                surface.renderer.key(
                    &mut surface.tree,
                    name,
                    tansy_core::Modifiers::default(),
                    true,
                    false,
                );
                let events = surface.renderer.focus_events();
                for event in events {
                    (surface.event)(event);
                }
                cx.notify();
            });
        });
    }

    fn read<T>(&mut self, read: impl FnOnce(&Surface) -> T) -> T {
        self.cx.update(|_, cx| read(self.view.read(cx)))
    }

    fn probe(&mut self) -> Option<(bool, Option<GapRows>)> {
        self.read(|surface| surface.renderer.reorder_probe())
    }

    fn gap(&mut self) -> Option<GapRows> {
        self.probe().and_then(|(_, gap)| gap)
    }

    fn offset(&mut self, node: u64) -> f64 {
        self.read(|surface| {
            surface
                .renderer
                .logical_scroll_offset(id(node))
                .map_or(f64::NAN, |offset| offset.y)
        })
    }

    fn autoscrolling(&mut self) -> bool {
        self.read(|surface| surface.renderer.reorder_autoscrolling())
    }

    fn steps(&mut self) -> Option<usize> {
        self.read(|surface| surface.renderer.reorder_autoscroll_steps())
    }

    fn take(&mut self) -> Vec<Event> {
        std::mem::take(&mut *self.events.borrow_mut())
    }
}

/// Expected offset change for `depth` points into the band over `milliseconds`.
fn travelled(depth: f64, milliseconds: u64) -> f64 {
    #[allow(clippy::cast_precision_loss)] // A few hundred milliseconds are exact.
    let seconds = milliseconds as f64 / 1_000.0;
    (depth * 10.0).clamp(40.0, 2_400.0) * seconds
}

fn close(actual: f64, expected: f64) -> bool {
    (actual - expected).abs() < 1.0e-3
}

fn ranges(events: &[Event]) -> Vec<tansy_core::ListRange> {
    events
        .iter()
        .filter_map(|event| match event.kind {
            EventKind::ListRange(range) => Some(range),
            _ => None,
        })
        .collect()
}

#[test]
fn a_still_pointer_in_the_band_inside_the_list_scrolls_and_the_gap_follows() -> TestResult {
    let mut window = Window::plain(20)?;
    window.start()?;
    // 10 points into the bottom band, still inside the list: 100 points per second.
    let pointer = window.at(BAND_BOTTOM + 10.0)?;
    window.drag(pointer);
    assert!(window.autoscrolling());
    // Content point 85: the upper half of row 4.
    assert_eq!(window.gap(), Some((Some(3), Some(4))));
    // The frame the move drew starts the clock and moves nothing.
    assert_eq!(window.offset(LIST), 0.0);
    let mut expected = [
        (Some(4), Some(5)), // content 95, row 4's lower half
        (Some(4), Some(5)), // content 105, row 5's upper half
        (Some(5), Some(6)), // content 115
        (Some(5), Some(6)), // content 125
        (Some(6), Some(7)), // content 135
    ]
    .into_iter();
    for step in 1..=5 {
        assert_eq!(window.step(100), 1, "one animation frame per frame");
        let offset = window.offset(LIST);
        assert!(
            close(offset, travelled(10.0, 100) * f64::from(step)),
            "{offset}"
        );
        // The gap moved with the content under the still pointer, in the same frame.
        let gap = expected.next().ok_or("expected gaps")?;
        assert_eq!(window.gap(), Some((gap.0, gap.1)), "step {step}");
    }
    // A long stall moves one capped step.
    let before = window.offset(LIST);
    window.step(5_000);
    assert!(close(window.offset(LIST) - before, travelled(10.0, 100)));
    // The drop lands at the gap autoscroll reached, from the still pointer.
    let gap = window.gap().ok_or("no gap")?;
    window.release(pointer);
    let posted: Vec<_> = window
        .take()
        .into_iter()
        .filter_map(|event| match event.kind {
            EventKind::Reorder(reorder) => Some((reorder.from, reorder.to)),
            _ => None,
        })
        .collect();
    assert_eq!(posted, [(1, gap.0.ok_or("gap before a row")?)]);
    Ok(())
}

#[test]
fn speed_grows_with_depth_into_the_band() -> TestResult {
    for (depth, top) in [(1.0, false), (5.0, false), (20.0, false), (20.0, true)] {
        let mut window = Window::plain(40)?;
        window.start()?;
        if top {
            // Scroll down first so the top band can move back up.
            window.drag_to(99.0)?;
            for _ in 0..4 {
                window.step(100);
            }
        }
        let y = if top {
            BAND_TOP - depth
        } else {
            BAND_BOTTOM + depth
        };
        window.drag_to(y)?;
        window.step(16);
        let before = window.offset(LIST);
        window.step(100);
        let moved = window.offset(LIST) - before;
        let expected = travelled(f64::from(depth), 100);
        let signed = if top { -expected } else { expected };
        assert!(close(moved, signed), "depth {depth}, top {top}: {moved}");
    }
    // Deeper is faster: 1 point is held at the 40-point floor, 5 and 20 are not.
    assert!(travelled(1.0, 100) < travelled(5.0, 100));
    assert!(travelled(5.0, 100) < travelled(20.0, 100));
    Ok(())
}

#[test]
fn the_band_does_not_reach_the_middle_of_the_list() -> TestResult {
    let mut window = Window::plain(20)?;
    window.start()?;
    // One point short of the band's inner edge on each side.
    for y in [BAND_TOP + 1.0, BAND_BOTTOM - 1.0] {
        window.drag_to(y)?;
        assert!(!window.autoscrolling(), "{y}");
        window.step(100);
        assert_eq!(window.step(100), 0, "no frame requested at {y}");
        assert_eq!(window.offset(LIST), 0.0);
    }
    assert_eq!(window.steps(), Some(0));
    Ok(())
}

#[test]
fn nested_scroll_containers_scroll_nearest_first() -> TestResult {
    // Six rows: the list can move 20 points before its outer ScrollView takes over.
    let mut window = Window::open(nested(6)?)?;
    window.start()?;
    // 20 points deep: 200 points a second, 10 points a 50 ms frame.
    window.drag_to(BAND_BOTTOM + 20.0)?;
    window.step(50);
    assert!(close(window.offset(LIST), 10.0), "{}", window.offset(LIST));
    assert_eq!(window.offset(OUTER), 0.0, "the list moves first");
    window.step(50);
    assert!(close(window.offset(LIST), 20.0));
    assert_eq!(window.offset(OUTER), 0.0);
    // The list is at its extent: the outer container takes the axis.
    window.step(50);
    assert!(close(window.offset(LIST), 20.0));
    assert!(window.offset(OUTER) > 0.0);
    assert!(window.autoscrolling());
    Ok(())
}

#[test]
fn autoscroll_stops_on_leaving_the_band_release_and_the_extent() -> TestResult {
    let mut window = Window::plain(20)?;
    window.start()?;
    let pointer = window.at(BAND_BOTTOM + 20.0)?;
    window.drag(pointer);
    window.step(100);
    let moved = window.offset(LIST);
    assert!(moved > 0.0);

    // Leaving the band inwards.
    window.drag_to(50.0)?;
    assert!(!window.autoscrolling());
    let steps = window.steps();
    // The frame requested before the move still runs, and requests no other.
    window.step(100);
    assert_eq!(window.step(100), 0, "no frame is requested after leaving");
    window.refresh();
    assert_eq!(window.offset(LIST), moved);
    assert_eq!(window.steps(), steps, "no step after leaving");

    // Back in the band, it restarts; a release ends it.
    window.drag(pointer);
    assert!(window.autoscrolling());
    window.step(100);
    let moved = window.offset(LIST);
    window.release(pointer);
    assert_eq!(window.probe(), None);
    window.step(100);
    assert_eq!(window.step(100), 0, "no frame is requested after release");
    window.refresh();
    assert_eq!(window.offset(LIST), moved);

    // The extent: 300 points of travel at the 2,400-point cap, then nothing to move.
    window.start()?;
    window.drag_to(400.0)?;
    let mut frames = 0;
    while window.step(100) > 0 {
        frames += 1;
        assert!(frames < 10, "autoscroll did not stop at the extent");
    }
    assert_eq!(window.offset(LIST), 300.0);
    assert!(!window.autoscrolling());
    assert_eq!(window.probe().map(|(dragging, _)| dragging), Some(true));
    // At the extent the gap is the last one, from the clamped pointer.
    assert_eq!(window.gap(), Some((Some(19), None)));
    Ok(())
}

#[test]
fn every_cancel_stops_autoscroll() -> TestResult {
    for cancel in [
        "escape",
        "deactivation",
        "secondary press",
        "hide list",
        "destroy source",
    ] {
        let mut window = Window::plain(20)?;
        window.start()?;
        let pointer = window.at(BAND_BOTTOM + 20.0)?;
        window.drag(pointer);
        window.step(100);
        assert!(window.autoscrolling(), "{cancel}");
        let moved = window.offset(LIST);
        // Time passes before the cancel, so a frame that stepped the cancelled drag
        // (the one a cancelling commit draws) would move the list.
        window
            .cx
            .executor()
            .advance_clock(Duration::from_millis(100));
        match cancel {
            "escape" => window.key("escape"),
            "deactivation" => window.cx.deactivate_window(),
            "secondary press" => {
                window
                    .cx
                    .simulate_mouse_down(pointer, MouseButton::Right, Modifiers::default());
                window
                    .cx
                    .simulate_mouse_up(pointer, MouseButton::Right, Modifiers::default());
            }
            "hide list" => window.commit(vec![Op::Patch {
                id: id(LIST),
                props: PropsPatch {
                    hidden: Patch::Set(true),
                    ..PropsPatch::default()
                },
            }])?,
            "destroy source" => window.commit(vec![
                Op::Remove {
                    parent: id(LIST),
                    child: id(row(1)),
                },
                Op::Destroy { id: id(row(1)) },
            ])?,
            _ => unreachable!("listed cancel"),
        }
        assert_eq!(window.probe(), None, "{cancel}");
        // Removing a row above the viewport moves the offset by the list's anchoring.
        let moved = if cancel == "destroy source" {
            window.offset(LIST)
        } else {
            moved
        };
        assert_eq!(window.offset(LIST), moved, "{cancel}");
        // At most the frame already requested runs, and it steps nothing.
        window.step(100);
        assert_eq!(window.step(100), 0, "{cancel}: no frame is requested");
        assert_eq!(window.offset(LIST), moved, "{cancel}");
    }
    Ok(())
}

#[test]
fn a_windowed_list_posts_coalesced_pinned_ranges_and_keeps_placeholders() -> TestResult {
    let mut ops = list(0, true, 20)?;
    ops.push(declaration(100_000, 20)?);
    let mut window = Window::open(ops)?;
    window.start()?;
    // 20 points into the band: 200 points a second, 20 points a 100 ms frame.
    window.drag_to(BAND_BOTTOM + 20.0)?;
    window.take();
    let frames: u32 = 60;
    for _ in 0..frames {
        assert_eq!(
            window.step(100),
            1,
            "JS never answers, and frames keep coming"
        );
    }
    // Every frame moved by time alone: 1,200 points, far past the 400 points of
    // mounted rows, so the space of unmounted rows stayed as placeholders.
    let offset = window.offset(LIST);
    assert!(
        close(offset, travelled(20.0, 100) * f64::from(frames)),
        "{offset}"
    );
    // The gap is found among placeholders: content 1,295 is row 64's lower half.
    assert_eq!(window.gap(), Some((Some(64), Some(65))));
    let posted = ranges(&window.take());
    assert!(!posted.is_empty(), "the list asked for rows");
    assert!(
        posted.len() * 4 <= usize::try_from(frames)?,
        "range requests are coalesced, not one a frame: {}",
        posted.len()
    );
    for range in &posted {
        // A request whose range leaves the source out pins it.
        let pinned = (range.start() > 1).then_some(1);
        assert_eq!(range.drag(), pinned, "{range:?}");
    }
    assert!(posted.iter().any(|range| range.drag() == Some(1)));
    Ok(())
}

#[test]
fn no_drag_means_no_autoscroll_steps_or_frames() -> TestResult {
    let mut window = Window::plain(20)?;
    let pointer = window.at(BAND_BOTTOM + 20.0)?;
    // Hovering in the band, and a press in it that never passes the threshold.
    window
        .cx
        .simulate_mouse_move(pointer, None, Modifiers::default());
    assert_eq!(window.step(100), 0);
    window
        .cx
        .simulate_mouse_down(pointer, MouseButton::Left, Modifiers::default());
    assert_eq!(window.probe(), Some((false, None)), "armed");
    window.drag(pointer + point(px(0.0), px(1.0)));
    assert_eq!(window.steps(), None, "an armed press has no autoscroll");
    assert!(!window.autoscrolling());
    assert_eq!(window.step(100), 0);
    window.refresh();
    window.release(pointer);
    window.refresh();
    assert_eq!(window.step(100), 0);
    assert_eq!(window.offset(LIST), 0.0);
    // A selection never started either.
    assert_eq!(
        window.read(|surface| surface.renderer.autoscroll_steps()),
        None
    );
    Ok(())
}
