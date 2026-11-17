//! Selection-drag autoscroll and list cases through the production surface, on the
//! fake executor clock: offsets move only on animation frames, by executor time, and
//! nothing runs or is requested per frame once no drag autoscrolls.
// An offset that must not move is compared exactly: any drift is the failure.
#![allow(clippy::float_cmp)]
use super::{fixtures::*, *};
use gpui::{MouseDownEvent, Pixels, VisualTestContext};
use std::{ops::Range, time::Duration};
use tansy_core::{
    ItemExtent, ListAxis, ListConfig, ListExtent, ListMetadata, ListRowKind, ListRowMetadata,
    ListRowsRequest, ListRun, ListSplice, Overscan, Scroll,
};

// A batch must create IDs in increasing order: containers take the lower ones.
const OUTER: u64 = 65_536;
const VIEWPORT: u64 = 65_537;
const CONTENT: u64 = 65_538;
const LIST: u64 = 65_539;
const FIRST_ROW: u64 = 65_540;
const OWNER: u64 = 70_000;
const RAW: u64 = 70_001;
const FILLER: u64 = 70_002;
/// Rows a JS answer mounts, after every ID the first batch created.
const RESPONSE_ROW: u64 = 70_100;

type Events = Rc<RefCell<Vec<Event>>>;

struct Harness {
    entity: gpui::Entity<Surface>,
    cx: VisualTestContext,
    events: Events,
}

impl Harness {
    fn new(ops: Vec<Op>) -> Result<Self, Box<dyn Error>> {
        let events: Events = Rc::default();
        let recorded = events.clone();
        let mut app = TestAppContext::single();
        let (entity, cx) = app.add_active_window_view(move |window, cx| {
            surface(
                Rc::new(move |event| recorded.borrow_mut().push(event)),
                window,
                cx,
            )
        });
        let mut harness = Self {
            entity,
            cx: cx.clone(),
            events,
        };
        harness.commit(ops)?;
        Ok(harness)
    }

    fn commit(&mut self, ops: Vec<Op>) -> Result<(), tansy_core::ApplyError> {
        commit(&mut self.cx, &self.entity, ops)
    }

    fn painted(&mut self, node: u64) -> Result<Bounds<Pixels>, Box<dyn Error>> {
        painted(&mut self.cx, &self.entity, id(node))
            .ok_or_else(|| format!("node {node} was not painted").into())
    }

    /// Presses the owner's first boundary.
    fn press_owner(&mut self) -> Result<(), Box<dyn Error>> {
        let leaf = self.painted(OWNER)?;
        self.press(point(leaf.left() + px(0.5), leaf.top() + px(2.0)));
        Ok(())
    }

    fn press(&mut self, position: gpui::Point<Pixels>) {
        self.cx.simulate_event(MouseDownEvent {
            position,
            click_count: 1,
            button: MouseButton::Left,
            modifiers: Modifiers::default(),
            first_mouse: false,
        });
    }

    fn drag(&mut self, position: gpui::Point<Pixels>) {
        self.cx
            .simulate_mouse_move(position, Some(MouseButton::Left), Modifiers::default());
    }

    fn release(&mut self, position: gpui::Point<Pixels>) {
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

    fn range(&mut self) -> Option<Range<usize>> {
        self.cx.update(|_, cx| {
            self.entity
                .read(cx)
                .renderer
                .selected_text()
                .map(|(_, range, _)| range)
        })
    }

    fn offset(&mut self, node: u64) -> f64 {
        self.cx.update(|_, cx| {
            self.entity
                .read(cx)
                .renderer
                .logical_scroll_offset(id(node))
                .map_or(f64::NAN, |offset| offset.y)
        })
    }

    fn steps(&mut self) -> Option<usize> {
        self.cx
            .update(|_, cx| self.entity.read(cx).renderer.autoscroll_steps())
    }

    fn autoscrolling(&mut self) -> bool {
        self.cx
            .update(|_, cx| self.entity.read(cx).renderer.text_autoscrolling())
    }
}

fn number(value: f64) -> NonNegative {
    NonNegative::new(value).unwrap_or_else(|error| unreachable!("test number: {error}"))
}

/// Fifty hard lines, far taller than any viewport here.
fn lines() -> String {
    (0..50)
        .map(|index| format!("line {index}"))
        .collect::<Vec<_>>()
        .join("\n")
}

fn selectable(content: &str) -> [Op; 3] {
    [
        text(
            OWNER,
            Props {
                selectable: true,
                ..Props::default()
            },
        ),
        raw(RAW, content),
        append(OWNER, RAW),
    ]
}

fn scroll_view(node: u64, height: f64) -> Op {
    view(
        node,
        Props {
            scroll: Scroll::Vertical,
            style: Style {
                width: Some(points(200.0)),
                height: Some(points(height)),
                shrink: Some(number(0.0)),
                ..Style::default()
            }
            .into(),
            ..Props::default()
        },
    )
}

fn unshrunk() -> Props {
    styled(Style {
        shrink: Some(number(0.0)),
        ..Style::default()
    })
}

/// A 60-point vertical `ScrollView` holding the owner.
fn scrolled(content: &str) -> Vec<Op> {
    let mut ops = vec![scroll_view(VIEWPORT, 60.0), view(CONTENT, unshrunk())];
    ops.extend(selectable(content));
    ops.extend([
        append(CONTENT, OWNER),
        append(VIEWPORT, CONTENT),
        append(0, VIEWPORT),
    ]);
    ops
}

/// A 100-point outer `ScrollView` holding the 60-point one and 200 points after it.
fn nested(content: &str) -> Vec<Op> {
    let mut ops = vec![
        scroll_view(OUTER, 100.0),
        scroll_view(VIEWPORT, 60.0),
        view(CONTENT, unshrunk()),
    ];
    ops.extend(selectable(content));
    ops.extend([
        view(
            FILLER,
            styled(Style {
                shrink: Some(number(0.0)),
                ..sized(10.0, 200.0)
            }),
        ),
        append(CONTENT, OWNER),
        append(VIEWPORT, CONTENT),
        append(OUTER, VIEWPORT),
        append(OUTER, FILLER),
        append(0, OUTER),
    ]);
    ops
}

/// Points below the bottom of `node`'s painted box.
fn below(
    harness: &mut Harness,
    node: u64,
    distance: f32,
) -> Result<gpui::Point<Pixels>, Box<dyn Error>> {
    let bounds = harness.painted(node)?;
    Ok(point(
        bounds.left() + px(5.0),
        bounds.bottom() + px(distance),
    ))
}

/// Expected offset change for `overshoot` points over `milliseconds`, before the cap.
fn travelled(overshoot: f64, milliseconds: u64) -> f64 {
    #[allow(clippy::cast_precision_loss)] // A few hundred milliseconds are exact.
    let seconds = milliseconds as f64 / 1_000.0;
    (overshoot * 10.0).clamp(40.0, 2_400.0) * seconds
}

fn close(actual: f64, expected: f64) -> bool {
    (actual - expected).abs() < 1.0e-3
}

#[test]
fn drag_below_a_scroll_view_scrolls_while_the_pointer_is_still_and_the_head_follows() -> TestResult
{
    let content = lines();
    let mut harness = Harness::new(scrolled(&content))?;
    harness.press_owner()?;
    let pointer = below(&mut harness, VIEWPORT, 20.0)?;
    harness.drag(pointer);
    assert!(harness.autoscrolling());
    // The frame the move drew starts the clock and moves nothing.
    assert_eq!(harness.offset(VIEWPORT), 0.0);
    let first = harness.range().ok_or("no selection")?;
    let mut previous = first.clone();
    for step in 1..=4 {
        assert_eq!(harness.step(50), 1, "one animation frame per frame");
        let offset = harness.offset(VIEWPORT);
        assert!(
            close(offset, travelled(20.0, 50) * f64::from(step)),
            "{offset}"
        );
        let range = harness.range().ok_or("no selection")?;
        assert_eq!(range.start, 0);
        assert!(range.end >= previous.end, "{range:?} after {previous:?}");
        previous = range;
    }
    // 40 points of travel is more than two rows of content under the pointer.
    assert!(previous.end > first.end, "{previous:?} after {first:?}");
    // The head is exactly where a drag to the still pointer resolves now.
    harness.drag(pointer);
    assert_eq!(harness.range(), Some(previous.clone()));
    // A long stall moves at most one capped step.
    let before = harness.offset(VIEWPORT);
    harness.step(5_000);
    assert!(close(
        harness.offset(VIEWPORT) - before,
        travelled(20.0, 100)
    ));
    // No JS participates in the whole gesture.
    assert!(harness.events.borrow().is_empty());
    Ok(())
}

#[test]
fn autoscroll_stops_on_release_and_on_reentry() -> TestResult {
    let content = lines();
    let mut harness = Harness::new(scrolled(&content))?;
    harness.press_owner()?;
    let pointer = below(&mut harness, VIEWPORT, 30.0)?;
    harness.drag(pointer);
    harness.step(50);
    let moved = harness.offset(VIEWPORT);
    assert!(moved > 0.0);
    harness.release(pointer);
    assert!(!harness.autoscrolling());
    let steps = harness.steps();
    harness.step(50);
    assert_eq!(harness.step(50), 0, "no frame is requested after release");
    harness.refresh();
    assert_eq!(harness.offset(VIEWPORT), moved);
    assert_eq!(harness.steps(), steps, "no autoscroll work after release");
    let kept = harness.range();
    assert!(kept.as_ref().is_some_and(|range| !range.is_empty()));

    // Re-entry: the pointer comes back inside the viewport with the button held.
    let viewport = harness.painted(VIEWPORT)?;
    harness.press(point(viewport.left() + px(0.5), viewport.top() + px(2.0)));
    harness.drag(pointer);
    harness.step(50);
    let moved = harness.offset(VIEWPORT);
    let viewport = harness.painted(VIEWPORT)?;
    harness.drag(point(
        viewport.left() + px(5.0),
        viewport.bottom() - px(5.0),
    ));
    assert!(!harness.autoscrolling());
    harness.step(50);
    assert_eq!(harness.step(50), 0);
    assert_eq!(harness.offset(VIEWPORT), moved);
    // Leaving again restarts it.
    harness.drag(pointer);
    assert!(harness.autoscrolling());
    harness.step(50);
    assert!(harness.offset(VIEWPORT) > moved);
    Ok(())
}

#[test]
fn autoscroll_stops_at_the_extent_and_selects_to_the_end() -> TestResult {
    let content = lines();
    let mut harness = Harness::new(scrolled(&content))?;
    harness.press_owner()?;
    let pointer = below(&mut harness, VIEWPORT, 400.0)?;
    harness.drag(pointer);
    let mut frames = 0;
    while harness.step(100) > 0 {
        frames += 1;
        assert!(frames < 100, "autoscroll never reached the extent");
    }
    let owner = harness.painted(OWNER)?;
    let viewport = harness.painted(VIEWPORT)?;
    // The content's end sits at the viewport's bottom.
    assert!((f32::from(owner.bottom()) - f32::from(viewport.bottom())).abs() < 1.0e-3);
    assert!(!harness.autoscrolling());
    assert_eq!(harness.range(), Some(0..content.len()));
    let steps = harness.steps();
    harness.step(100);
    harness.refresh();
    assert_eq!(harness.steps(), steps);
    // Upwards past the top scrolls back, then stops at zero.
    let viewport = harness.painted(VIEWPORT)?;
    harness.drag(point(viewport.left() + px(5.0), viewport.top() - px(400.0)));
    assert!(harness.autoscrolling());
    while harness.step(100) > 0 {}
    assert_eq!(harness.offset(VIEWPORT), 0.0);
    assert_eq!(harness.range(), Some(0..0));
    Ok(())
}

#[test]
fn clearing_the_selection_stops_autoscroll() -> TestResult {
    let content = lines();
    let mut harness = Harness::new(scrolled(&content))?;
    harness.press_owner()?;
    let pointer = below(&mut harness, VIEWPORT, 30.0)?;
    harness.drag(pointer);
    harness.step(50);
    let moved = harness.offset(VIEWPORT);
    // A content change clears the selection and ends the drag in that commit.
    // As long as before, so the offset need not clamp.
    harness.commit(vec![Op::Text {
        id: id(RAW),
        text: content.replace("line", "LINE"),
    }])?;
    assert_eq!(harness.range(), None);
    harness.step(50);
    assert_eq!(harness.step(50), 0);
    assert_eq!(harness.offset(VIEWPORT), moved);
    // Later moves with the button still held do nothing until a new press.
    harness.drag(pointer);
    assert_eq!(harness.range(), None);
    assert_eq!(harness.step(50), 0);
    Ok(())
}

#[test]
fn nested_scroll_ancestors_move_the_nearest_first() -> TestResult {
    let content = lines();
    let mut harness = Harness::new(nested(&content))?;
    harness.press_owner()?;
    let pointer = below(&mut harness, OUTER, 40.0)?;
    harness.drag(pointer);
    let mut inner_done = false;
    let mut frames = 0;
    while harness.step(100) > 0 {
        frames += 1;
        assert!(frames < 200, "autoscroll never stopped");
        let inner = harness.offset(VIEWPORT);
        let outer = harness.offset(OUTER);
        if outer > 0.0 {
            // The outer container moves only once the inner one is at its extent.
            inner_done = true;
        }
        if !inner_done {
            assert!(inner > 0.0 && outer == 0.0, "{inner} {outer}");
        }
    }
    assert!(inner_done, "the outer container never moved");
    let outer = harness.painted(OUTER)?;
    let filler = harness.painted(FILLER)?;
    assert!((f32::from(filler.bottom()) - f32::from(outer.bottom())).abs() < 1.0e-3);
    assert_eq!(harness.range(), Some(0..content.len()));
    Ok(())
}

#[test]
fn no_autoscroll_work_per_frame_without_an_autoscrolling_drag() -> TestResult {
    let content = lines();
    let mut harness = Harness::new(scrolled(&content))?;
    // No selection at all: frames do nothing and request nothing.
    for _ in 0..4 {
        harness.refresh();
        assert_eq!(harness.step(50), 0);
    }
    // A drag that stays inside the viewport selects without autoscroll.
    harness.press_owner()?;
    let viewport = harness.painted(VIEWPORT)?;
    harness.drag(point(
        viewport.left() + px(40.0),
        viewport.bottom() - px(5.0),
    ));
    assert!(harness.range().is_some_and(|range| !range.is_empty()));
    for _ in 0..4 {
        harness.refresh();
        assert_eq!(harness.step(50), 0);
    }
    assert_eq!(harness.steps(), Some(0));
    assert_eq!(harness.offset(VIEWPORT), 0.0);
    // Outside a non-scrolling parent nothing can move: no autoscroll either.
    let mut rooted = Harness::new({
        let mut ops = selectable(&content).to_vec();
        ops.push(append(0, OWNER));
        ops
    })?;
    rooted.press_owner()?;
    rooted.drag(point(px(5.0), px(10_000.0)));
    assert_eq!(rooted.range(), Some(0..content.len()));
    assert!(!rooted.autoscrolling());
    assert_eq!(rooted.step(50), 0);
    assert_eq!(rooted.steps(), Some(0));
    Ok(())
}

fn list(windowed: bool, headers: &[u32]) -> Result<ListConfig, Box<dyn Error>> {
    let entries = headers
        .iter()
        .map(|&row| ListRowMetadata::new(row, ListRowKind::Header, true))
        .collect::<Result<Vec<_>, _>>()?;
    Ok(ListConfig {
        outline: false,
        axis: ListAxis::Vertical,
        extent: ListExtent::Fixed(ItemExtent::new(20.0)?),
        overscan: Some(Overscan::new(0.0)?),
        windowed,
        reorder: false,
        selection: None,
        row_metadata: if entries.is_empty() {
            ListMetadata::default()
        } else {
            ListMetadata::new(&entries)?
        },
    })
}

fn rows(count: u32, start: u32, mounted: u32, initial: bool) -> Result<Op, Box<dyn Error>> {
    Ok(Op::ListRows(Box::new(ListRowsRequest::new(
        id(LIST),
        1,
        count,
        vec![ListRun {
            start,
            count: mounted,
        }]
        .into(),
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

/// A 100-point list of 20-point rows; the owner's Text is row 0's child.
fn listed(config: ListConfig, mounted: u64, count: Option<u32>) -> Result<Vec<Op>, Box<dyn Error>> {
    let mut ops = vec![
        view(
            LIST,
            Props {
                list: Some(Box::new(config)),
                style: sized(200.0, 100.0).into(),
                ..Props::default()
            },
        ),
        append(0, LIST),
    ];
    for row in 0..mounted {
        ops.extend([
            view(FIRST_ROW + row, styled(sized(200.0, 20.0))),
            append(LIST, FIRST_ROW + row),
        ]);
    }
    ops.extend(selectable("row zero"));
    ops.push(append(FIRST_ROW, OWNER));
    if let Some(count) = count {
        ops.push(rows(count, 0, u32::try_from(mounted)?, true)?);
    }
    Ok(ops)
}

#[test]
fn unmounting_the_selected_windowed_row_clears_and_stops_autoscroll() -> TestResult {
    let mut harness = Harness::new(listed(list(true, &[])?, 10, Some(1_000))?)?;
    harness.press_owner()?;
    let pointer = below(&mut harness, LIST, 50.0)?;
    harness.drag(pointer);
    assert_eq!(harness.range(), Some(0.."row zero".len()));
    assert!(harness.autoscrolling());
    for _ in 0..4 {
        harness.step(100);
    }
    // The list moved natively under the still pointer, without waiting on JS.
    assert!(harness.offset(LIST) > 100.0);
    assert!(harness.autoscrolling());
    // JS answers the range request the scroll posted: it unmounts rows 0..10.
    let posted = harness
        .events
        .borrow()
        .iter()
        .filter(|event| matches!(event.kind, EventKind::ListRange(_)))
        .count();
    assert!(posted >= 1);
    let mut answer = Vec::new();
    for row in 0..10 {
        answer.extend([
            Op::Remove {
                parent: id(LIST),
                child: id(FIRST_ROW + row),
            },
            Op::Destroy {
                id: id(FIRST_ROW + row),
            },
        ]);
    }
    for row in 0..10 {
        answer.extend([
            view(RESPONSE_ROW + row, styled(sized(200.0, 20.0))),
            append(LIST, RESPONSE_ROW + row),
        ]);
    }
    answer.push(rows(1_000, 20, 10, false)?);
    harness.commit(answer)?;
    assert_eq!(harness.range(), None);
    assert!(!harness.autoscrolling());
    let offset = harness.offset(LIST);
    harness.step(100);
    assert_eq!(harness.step(100), 0);
    assert_eq!(harness.offset(LIST), offset);
    Ok(())
}

#[test]
fn a_pinned_sticky_header_selects_its_own_text_while_the_list_autoscrolls() -> TestResult {
    let mut harness = Harness::new(listed(list(false, &[0])?, 20, None)?)?;
    let pinned = harness.painted(OWNER)?;
    harness.press_owner()?;
    let pointer = below(&mut harness, LIST, 50.0)?;
    harness.drag(pointer);
    assert!(harness.autoscrolling());
    for _ in 0..3 {
        harness.step(100);
    }
    assert!(harness.offset(LIST) > 0.0);
    // The header stays pinned at the list top, and its own text is the selection.
    assert_eq!(harness.painted(OWNER)?, pinned);
    assert_eq!(harness.range(), Some(0.."row zero".len()));
    harness.release(pointer);
    assert!(!harness.autoscrolling());
    // A fresh press on the pinned header, not on the row scrolled under it, selects.
    harness.press_owner()?;
    let list = harness.painted(LIST)?;
    harness.drag(point(list.right() - px(5.0), pinned.top() + px(2.0)));
    assert_eq!(harness.range(), Some(0.."row zero".len()));
    assert!(!harness.autoscrolling());
    // Beyond the side of a list that only scrolls vertically: nothing can move.
    harness.drag(point(list.right() + px(20.0), pinned.top() + px(2.0)));
    assert!(!harness.autoscrolling());
    // The frame requested before the release is the last one.
    harness.step(100);
    assert_eq!(harness.step(100), 0);
    Ok(())
}
