//! Native application of `scroll_list` requests: exact fixed arithmetic, clamping,
//! sticky headers, windowed placeholders and range requests, measured holds, and the
//! intents a request supersedes. Every JS answer is a scripted commit.
#![expect(
    clippy::float_cmp,
    reason = "rows, viewports and alignments are whole or dyadic points, so float equality is exact by design"
)]
use super::{fixtures::*, *};
use crate::headless::ListScrollState;
use dekto_core::{
    DateMode, DateSegment, EstimatedItemExtent, IndexTarget, ItemExtent, ListAxis, ListConfig,
    ListExtent, ListMetadata, ListRowKind, ListRowMetadata, ListRowsRequest, ListRun, ListScroll,
    ListSplice, Overscan, Patch, PropsPatch, ScrollOffset, ScrollTarget, StepperProps,
};

/// A focusable node outside every list, created first.
const OUTSIDE: u64 = 65_536;
const LIST: u64 = 65_537;
const FIRST: u64 = 65_538;

/// No request waits for layout and no measured hold settles.
const IDLE: ListScrollState = ListScrollState {
    waiting: false,
    holding: false,
};

/// A request waits for the list's next layout.
const WAITING: ListScrollState = ListScrollState {
    waiting: true,
    holding: false,
};

/// A measured hold is settling.
const HOLDING: ListScrollState = ListScrollState {
    waiting: false,
    holding: true,
};

type Events = Rc<RefCell<Vec<Event>>>;

/// Shape of the list a test mounts: 200 points across, `viewport` points long.
struct Shape {
    count: u32,
    mounted: u32,
    windowed: bool,
    measured: bool,
    viewport: f64,
    /// Painted length of every mounted row in a measured list.
    height: f64,
    overscan: Option<f64>,
    headers: Vec<u32>,
    focusable: bool,
}

impl Shape {
    fn fixed(count: u32) -> Self {
        Self {
            count,
            mounted: count,
            windowed: false,
            measured: false,
            viewport: 100.0,
            height: 20.0,
            overscan: None,
            headers: Vec::new(),
            focusable: false,
        }
    }

    fn windowed(count: u32, mounted: u32) -> Self {
        Self {
            windowed: true,
            mounted,
            ..Self::fixed(count)
        }
    }

    fn measured(count: u32, height: f64, overscan: f64) -> Self {
        Self {
            measured: true,
            height,
            overscan: Some(overscan),
            ..Self::fixed(count)
        }
    }

    fn config(&self) -> Result<ListConfig, Box<dyn Error>> {
        let row_metadata = if self.headers.is_empty() {
            ListMetadata::default()
        } else {
            let entries = self
                .headers
                .iter()
                .map(|&row| ListRowMetadata::new(row, ListRowKind::Header, true))
                .collect::<Result<Vec<_>, _>>()?;
            ListMetadata::new(&entries)?
        };
        Ok(ListConfig {
            outline: false,
            reorder: false,
            selection: None,
            row_metadata,
            windowed: self.windowed,
            axis: ListAxis::Vertical,
            extent: if self.measured {
                ListExtent::Estimated(EstimatedItemExtent::new(20.0)?)
            } else {
                ListExtent::Fixed(ItemExtent::new(20.0)?)
            },
            overscan: self.overscan.map(Overscan::new).transpose()?,
            stick_to_end: false,
        })
    }

    fn ops(&self) -> Result<Vec<Op>, Box<dyn Error>> {
        let mut ops = vec![
            view(
                OUTSIDE,
                Props {
                    focusable: true.into(),
                    style: sized(10.0, 10.0).into(),
                    ..Props::default()
                },
            ),
            append(0, OUTSIDE),
            view(
                LIST,
                Props {
                    list: Some(Box::new(self.config()?)),
                    style: sized(200.0, self.viewport).into(),
                    ..Props::default()
                },
            ),
            append(0, LIST),
        ];
        for row in 0..u64::from(self.mounted) {
            ops.extend([
                view(
                    FIRST + row,
                    Props {
                        focusable: self.focusable.into(),
                        style: sized(200.0, self.height).into(),
                        ..Props::default()
                    },
                ),
                append(LIST, FIRST + row),
            ]);
        }
        if self.windowed {
            ops.push(rows(self.count, &[(0, self.mounted)], true)?);
        }
        Ok(ops)
    }
}

/// A `list_rows` declaration of `count` rows with mounted `runs`; `initial` inserts
/// every row.
fn rows(count: u32, runs: &[(u32, u32)], initial: bool) -> Result<Op, Box<dyn Error>> {
    Ok(Op::ListRows(Box::new(ListRowsRequest::new(
        id(LIST),
        1,
        count,
        runs.iter()
            .map(|&(start, count)| ListRun { start, count })
            .collect(),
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

fn to_index(row: u32, view_position: f64, view_offset: f64) -> Result<Op, Box<dyn Error>> {
    Ok(Op::ScrollList(ListScroll {
        id: id(LIST),
        target: ScrollTarget::Index(IndexTarget::new(row, view_position, view_offset)?),
        animated: false,
    }))
}

fn to_offset(offset: f64) -> Result<Op, Box<dyn Error>> {
    Ok(Op::ScrollList(ListScroll {
        id: id(LIST),
        target: ScrollTarget::Offset(ScrollOffset::new(offset)?),
        animated: false,
    }))
}

fn to_end() -> Op {
    Op::ScrollList(ListScroll {
        id: id(LIST),
        target: ScrollTarget::End,
        animated: false,
    })
}

fn open<'app>(
    app: &'app mut TestAppContext,
    shape: &Shape,
) -> Result<
    (
        gpui::Entity<Surface>,
        &'app mut gpui::VisualTestContext,
        Events,
    ),
    Box<dyn Error>,
> {
    let events: Events = Rc::default();
    let recorded = events.clone();
    let (entity, cx) = app.add_active_window_view(|window, cx| {
        surface(
            Rc::new(move |event| recorded.borrow_mut().push(event)),
            window,
            cx,
        )
    });
    commit(cx, &entity, shape.ops()?)?;
    settle(cx)?;
    Ok((entity, cx, events))
}

/// Draws continuation frames until none is requested; returns how many it drew.
fn settle(cx: &mut gpui::VisualTestContext) -> Result<usize, Box<dyn Error>> {
    for frames in 0..64 {
        if cx.update(gpui::Window::simulate_next_frame) == 0 {
            return Ok(frames);
        }
        cx.run_until_parked();
    }
    Err("measurement frames must settle".into())
}

fn offset(cx: &mut gpui::VisualTestContext, entity: &gpui::Entity<Surface>) -> f32 {
    let offset = cx
        .update(|_, cx| entity.read(cx).renderer.scroll_offset(id(LIST)))
        .expect("test list scrolls");
    f32::from(offset.y)
}

/// Whether a request waits for layout, and whether a measured hold is settling.
fn state(cx: &mut gpui::VisualTestContext, entity: &gpui::Entity<Surface>) -> ListScrollState {
    cx.update(|_, cx| entity.read(cx).renderer.list_scroll_state(id(LIST)))
}

/// Painted top of row node `FIRST + row`, relative to the list's top at y = 10.
fn top(cx: &mut gpui::VisualTestContext, entity: &gpui::Entity<Surface>, row: u64) -> Option<f32> {
    painted(cx, entity, id(FIRST + row)).map(|bounds| f32::from(bounds.top()) - 10.0)
}

fn focus_changes(events: &Events) -> usize {
    events
        .borrow()
        .iter()
        .filter(|event| matches!(event.kind, EventKind::Focus | EventKind::Blur))
        .count()
}

fn ranges(events: &Events) -> Vec<dekto_core::ListRange> {
    events
        .borrow()
        .iter()
        .filter_map(|event| match event.kind {
            EventKind::ListRange(range) => Some(range),
            _ => None,
        })
        .collect()
}

fn hidden(value: bool) -> Op {
    Op::Patch {
        id: id(LIST),
        props: PropsPatch {
            hidden: Patch::Set(value),
            ..PropsPatch::default()
        },
    }
}

#[::core::prelude::v1::test]
fn fixed_index_alignment_is_exact_and_clamps_at_both_ends() -> TestResult {
    for windowed in [false, true] {
        let mut app = TestAppContext::single();
        let shape = if windowed {
            Shape::windowed(100, 10)
        } else {
            Shape::fixed(100)
        };
        let (entity, cx, _) = open(&mut app, &shape)?;
        // Rows are 20 points in a 100-point viewport: row 50 starts at 1,000.
        for (row, position, shift, expected) in [
            (50, 0.0, 0.0, 1_000.0),
            (50, 0.5, 0.0, 960.0),
            (50, 1.0, 0.0, 920.0),
            (50, 0.0, 10.0, 990.0),
            (50, 0.0, -10.0, 1_010.0),
            (50, 0.5, -8.0, 968.0),
            // The end clamps: the maximum is 2,000 - 100.
            (99, 0.0, 0.0, 1_900.0),
            (98, 0.0, -500.0, 1_900.0),
            // The start clamps at zero.
            (0, 1.0, 0.0, 0.0),
            (1, 0.0, 30.0, 0.0),
        ] {
            commit(cx, &entity, vec![to_index(row, position, shift)?])?;
            assert_eq!(
                offset(cx, &entity),
                expected,
                "row {row} at {position} shifted {shift}, windowed {windowed}"
            );
            assert_eq!(state(cx, &entity), IDLE, "fixed lists never hold");
        }
    }
    Ok(())
}

#[::core::prelude::v1::test]
fn offset_and_end_requests_clamp_into_the_content() -> TestResult {
    let mut app = TestAppContext::single();
    let (entity, cx, _) = open(&mut app, &Shape::fixed(100))?;
    commit(cx, &entity, vec![to_offset(500.0)?])?;
    assert_eq!(offset(cx, &entity), 500.0);
    commit(cx, &entity, vec![to_offset(1e12)?])?;
    assert_eq!(offset(cx, &entity), 1_900.0);
    commit(cx, &entity, vec![to_offset(0.0)?])?;
    assert_eq!(offset(cx, &entity), 0.0);
    commit(cx, &entity, vec![to_end()])?;
    assert_eq!(offset(cx, &entity), 1_900.0);
    Ok(())
}

#[::core::prelude::v1::test]
fn end_in_the_same_batch_as_an_append_reaches_the_new_end() -> TestResult {
    for windowed in [false, true] {
        let mut app = TestAppContext::single();
        let shape = if windowed {
            Shape::windowed(100, 100)
        } else {
            Shape::fixed(100)
        };
        let (entity, cx, _) = open(&mut app, &shape)?;
        let mut ops = Vec::new();
        for row in 100..105 {
            ops.extend([
                view(FIRST + row, styled(sized(200.0, 20.0))),
                append(LIST, FIRST + row),
            ]);
        }
        if windowed {
            ops.push(Op::ListRows(Box::new(ListRowsRequest::new(
                id(LIST),
                2,
                105,
                vec![ListRun {
                    start: 0,
                    count: 105,
                }]
                .into(),
                vec![ListSplice {
                    at: 100,
                    remove: 0,
                    insert: 5,
                }]
                .into(),
            )?)));
        }
        // The request precedes the rows it scrolls to; core checks the final tree.
        ops.insert(0, to_end());
        commit(cx, &entity, ops)?;
        assert_eq!(offset(cx, &entity), 105.0 * 20.0 - 100.0);
        assert_eq!(top(cx, &entity, 104), Some(80.0));
    }
    Ok(())
}

#[::core::prelude::v1::test]
fn a_hidden_target_row_aligns_where_it_would_be() -> TestResult {
    let mut app = TestAppContext::single();
    let (entity, cx, _) = open(&mut app, &Shape::fixed(100))?;
    commit(
        cx,
        &entity,
        vec![Op::Patch {
            id: id(FIRST + 10),
            props: PropsPatch {
                hidden: Patch::Set(true),
                ..PropsPatch::default()
            },
        }],
    )?;
    commit(cx, &entity, vec![to_index(10, 0.0, 0.0)?])?;
    // Row 11 is the tenth shown row, so the hidden row 10 has no extent at 200.
    assert_eq!(offset(cx, &entity), 200.0);
    assert_eq!(top(cx, &entity, 11), Some(0.0));
    commit(cx, &entity, vec![to_index(10, 0.5, 0.0)?])?;
    assert_eq!(offset(cx, &entity), 150.0);
    Ok(())
}

#[::core::prelude::v1::test]
fn a_hidden_list_keeps_the_latest_request_until_it_is_shown() -> TestResult {
    let mut app = TestAppContext::single();
    let (entity, cx, _) = open(&mut app, &Shape::fixed(100))?;
    commit(cx, &entity, vec![hidden(true)])?;
    commit(cx, &entity, vec![to_index(20, 0.0, 0.0)?])?;
    commit(cx, &entity, vec![to_index(30, 0.0, 0.0)?])?;
    settle(cx)?;
    assert_eq!(state(cx, &entity), WAITING, "a hidden list waits");
    commit(cx, &entity, vec![hidden(false)])?;
    assert_eq!(state(cx, &entity), IDLE);
    assert_eq!(offset(cx, &entity), 600.0, "the latest request wins");
    Ok(())
}

#[::core::prelude::v1::test]
fn a_destroyed_lists_waiting_request_is_dropped() -> TestResult {
    let mut app = TestAppContext::single();
    let (entity, cx, _) = open(&mut app, &Shape::fixed(10))?;
    commit(cx, &entity, vec![hidden(true)])?;
    commit(cx, &entity, vec![to_index(5, 0.0, 0.0)?])?;
    assert_eq!(state(cx, &entity), WAITING);
    commit(
        cx,
        &entity,
        vec![
            Op::Remove {
                parent: id(0),
                child: id(LIST),
            },
            Op::Destroy { id: id(LIST) },
        ],
    )?;
    assert_eq!(state(cx, &entity), IDLE);
    Ok(())
}

#[::core::prelude::v1::test]
fn a_request_replaces_the_keyed_anchor_of_its_own_commit() -> TestResult {
    let mut app = TestAppContext::single();
    let (entity, cx, _) = open(&mut app, &Shape::fixed(100))?;
    wheel(cx, 200.0);
    assert_eq!(offset(cx, &entity), 200.0);
    let prepend = vec![
        view(FIRST + 500, styled(sized(200.0, 20.0))),
        Op::Insert {
            parent: id(LIST),
            child: id(FIRST + 500),
            before: id(FIRST),
        },
    ];
    // Control: the anchor alone keeps row 10 still by moving the offset by one row.
    commit(cx, &entity, prepend)?;
    assert_eq!(offset(cx, &entity), 220.0);
    let mut prepend = vec![
        view(FIRST + 501, styled(sized(200.0, 20.0))),
        Op::Insert {
            parent: id(LIST),
            child: id(FIRST + 501),
            before: id(FIRST + 500),
        },
    ];
    prepend.push(to_index(50, 0.0, 0.0)?);
    commit(cx, &entity, prepend)?;
    // Row 50 of the final list (node 48) is what ends up at the leading edge.
    assert_eq!(offset(cx, &entity), 1_000.0);
    assert_eq!(top(cx, &entity, 48), Some(0.0));
    Ok(())
}

/// Applies `ops` and then runs `then` in the same update, before the frame is drawn.
fn commit_then(
    cx: &mut gpui::VisualTestContext,
    entity: &gpui::Entity<Surface>,
    before: impl FnOnce(&mut Surface, &mut gpui::App),
    ops: Vec<Op>,
    after: impl FnOnce(&mut Surface, &mut gpui::App),
) -> Result<(), dekto_core::ApplyError> {
    cx.update(|_, cx| {
        entity.update(cx, |surface, cx| {
            before(surface, cx);
            let applied = surface.apply(batch(ops), cx);
            after(surface, cx);
            cx.notify();
            applied
        })
    })
}

fn tab(surface: &mut Surface, cx: &mut gpui::App) {
    surface.lease(cx, |renderer, core, _| {
        renderer.key(
            &mut core.tree,
            "tab",
            dekto_core::Modifiers::default(),
            true,
            false,
        );
    });
}

#[::core::prelude::v1::test]
fn a_request_cancels_a_pending_reveal_in_its_list_but_a_later_tab_wins() -> TestResult {
    let mut app = TestAppContext::single();
    let shape = Shape {
        focusable: true,
        ..Shape::fixed(100)
    };
    let (entity, cx, events) = open(&mut app, &shape)?;
    // A reveal of row 80 is pending when the request's commit applies.
    commit_then(
        cx,
        &entity,
        |surface, cx| {
            surface
                .renderer
                .budget_focus(surface.tree(cx), id(FIRST + 80));
        },
        vec![to_index(10, 0.0, 0.0)?],
        |_, _| {},
    )?;
    assert_eq!(offset(cx, &entity), 200.0, "the request wins");
    let focused = cx.update(|_, cx| entity.read(cx).renderer.focus_state().target);
    assert_eq!(focused, Some(id(FIRST + 80)), "focus does not move");
    events.borrow_mut().clear();
    // Tab after the commit, before its frame, starts a newer reveal: it wins.
    commit_then(cx, &entity, |_, _| {}, vec![to_index(10, 0.0, 0.0)?], tab)?;
    let focused = cx.update(|_, cx| entity.read(cx).renderer.focus_state().target);
    assert_eq!(focused, Some(id(FIRST + 81)));
    // Row 81 ends at 1,640: the reveal aligns its end with the viewport's.
    assert_eq!(offset(cx, &entity), 1_540.0);
    Ok(())
}

#[::core::prelude::v1::test]
fn a_request_never_moves_focus_or_posts_focus_events() -> TestResult {
    for windowed in [false, true] {
        let mut app = TestAppContext::single();
        let shape = Shape {
            focusable: true,
            ..if windowed {
                Shape::windowed(1_000, 10)
            } else {
                Shape::fixed(100)
            }
        };
        let (entity, cx, events) = open(&mut app, &shape)?;
        cx.update(|_, cx| {
            entity.update(cx, |surface, cx| {
                surface
                    .renderer
                    .budget_focus(surface.tree(cx), id(FIRST + 2));
                cx.notify();
            });
        });
        settle(cx)?;
        events.borrow_mut().clear();
        commit(cx, &entity, vec![to_index(90, 0.5, 0.0)?])?;
        settle(cx)?;
        commit(cx, &entity, vec![to_end()])?;
        settle(cx)?;
        assert_eq!(focus_changes(&events), 0);
        let FocusState { target, .. } = cx.update(|_, cx| entity.read(cx).renderer.focus_state());
        assert_eq!(target, Some(id(FIRST + 2)), "windowed {windowed}");
    }
    Ok(())
}

#[::core::prelude::v1::test]
fn a_request_cancels_a_tab_waiting_on_its_list() -> TestResult {
    let mut app = TestAppContext::single();
    let shape = Shape {
        focusable: true,
        ..Shape::windowed(1_000, 5)
    };
    let (entity, cx, events) = open(&mut app, &shape)?;
    cx.update(|_, cx| {
        entity.update(cx, |surface, cx| {
            surface
                .renderer
                .budget_focus(surface.tree(cx), id(FIRST + 4));
            cx.notify();
        });
    });
    // Tab from the last mounted row waits on logical row 5.
    cx.update(|_, cx| entity.update(cx, |surface, cx| tab(surface, cx)));
    settle(cx)?;
    events.borrow_mut().clear();
    commit(cx, &entity, vec![to_index(500, 0.0, 0.0)?])?;
    assert_eq!(offset(cx, &entity), 10_000.0);
    // JS answers the old wait: mounting row 5 no longer completes the Tab.
    commit(
        cx,
        &entity,
        vec![
            view(
                FIRST + 5,
                Props {
                    focusable: true.into(),
                    ..Props::default()
                },
            ),
            append(LIST, FIRST + 5),
            rows(1_000, &[(0, 6)], false)?,
        ],
    )?;
    settle(cx)?;
    let FocusState { target, .. } = cx.update(|_, cx| entity.read(cx).renderer.focus_state());
    assert_eq!(target, Some(id(FIRST + 4)));
    assert_eq!(offset(cx, &entity), 10_000.0, "nothing scrolls back");
    assert_eq!(focus_changes(&events), 0);
    Ok(())
}

/// A `focus` op is newer than a Tab that still waits for its row, so mounting the row
/// later moves nothing. A refused one leaves the Tab waiting.
#[::core::prelude::v1::test]
fn a_focus_request_replaces_a_waiting_tab() -> TestResult {
    // Whether the request also comes with the row the Tab waits for.
    for (request, with_row, expected) in [
        (focus(OUTSIDE, true), false, OUTSIDE),
        (focus(OUTSIDE, true), true, OUTSIDE),
        // The element that has focus already.
        (focus(FIRST + 4, true), true, FIRST + 4),
        (focus(LIST, true), false, FIRST + 5),
        (focus(LIST, true), true, FIRST + 5),
    ] {
        let mut app = TestAppContext::single();
        let shape = Shape {
            focusable: true,
            ..Shape::windowed(1_000, 5)
        };
        let (entity, cx, events) = open(&mut app, &shape)?;
        commit(cx, &entity, vec![focus(FIRST + 4, true)])?;
        cx.update(|_, cx| entity.update(cx, |surface, cx| tab(surface, cx)));
        settle(cx)?;
        events.borrow_mut().clear();
        let mut mount = vec![
            view(
                FIRST + 5,
                Props {
                    focusable: true.into(),
                    ..Props::default()
                },
            ),
            append(LIST, FIRST + 5),
            rows(1_000, &[(0, 6)], false)?,
        ];
        if with_row {
            mount.push(request);
        } else {
            commit(cx, &entity, vec![request])?;
        }
        commit(cx, &entity, mount)?;
        settle(cx)?;
        let FocusState { target, .. } = cx.update(|_, cx| entity.read(cx).renderer.focus_state());
        assert_eq!(target, Some(id(expected)), "with the row: {with_row}");
        let pair = if expected == FIRST + 4 { 0 } else { 2 };
        assert_eq!(focus_changes(&events), pair, "one pair at most");
    }
    Ok(())
}

/// A Shift-Tab enters a date field at its last segment. One that still waits for a row
/// when a request focuses the field does not count as that entry.
#[::core::prelude::v1::test]
fn a_focus_request_enters_a_date_field_at_its_first_segment_while_a_shift_tab_waits() -> TestResult
{
    const DATE: u64 = FIRST + 5;
    let mut app = TestAppContext::single();
    let shape = Shape {
        focusable: true,
        ..Shape::windowed(1_000, 5)
    };
    let (entity, cx, _) = open(&mut app, &shape)?;
    let date = StepperProps {
        date: Some(Box::new(DateMode { arrows: true })),
        min: f64::from(dekto_core::MIN_DAY),
        max: f64::from(dekto_core::MAX_DAY),
        default_value: Some(0.0),
        ..StepperProps::default()
    };
    commit(
        cx,
        &entity,
        vec![
            Op::Create {
                id: id(DATE),
                kind: Kind::Stepper(Box::new(date)),
            },
            append(0, DATE),
            // The mounted nodes now stand for rows 10 to 14.
            rows(1_000, &[(10, 5)], false)?,
            focus(FIRST, true),
        ],
    )?;
    let shift = dekto_core::Modifiers {
        shift: true,
        ..dekto_core::Modifiers::default()
    };
    cx.update(|_, cx| {
        entity.update(cx, |surface, cx| {
            surface.lease(cx, |renderer, core, _| {
                renderer.key(&mut core.tree, "tab", shift, true, false);
            });
        });
    });
    let FocusState { target, .. } = cx.update(|_, cx| entity.read(cx).renderer.focus_state());
    assert_eq!(target, Some(id(FIRST)), "row 9 is not mounted");
    commit(cx, &entity, vec![focus(DATE, true)])?;
    let (state, cursor) = cx.update(|_, cx| {
        let renderer = &entity.read(cx).renderer;
        (renderer.focus_state(), renderer.date_cursor(id(DATE)))
    });
    assert_eq!(state.target, Some(id(DATE)));
    assert_eq!(
        cursor.map(|cursor| cursor.segment),
        Some(DateSegment::Month)
    );
    Ok(())
}

/// A settling programmatic scroll goes on when focus moves by program outside its list,
/// and ends when the list itself has to reveal the target.
#[::core::prelude::v1::test]
fn only_a_focus_request_inside_the_list_ends_its_measured_hold() -> TestResult {
    let shape = Shape {
        focusable: true,
        ..Shape::measured(2_000, 30.0, 1_000.0)
    };
    for (name, ops, after) in [
        ("outside", vec![focus(OUTSIDE, true)], HOLDING),
        (
            "outside and away again",
            vec![focus(OUTSIDE, true), focus(OUTSIDE, false)],
            HOLDING,
        ),
        ("refused", vec![focus(LIST, true)], HOLDING),
        ("inside", vec![focus(FIRST + 3, true)], IDLE),
    ] {
        let mut app = TestAppContext::single();
        let (entity, cx, _) = open(&mut app, &shape)?;
        commit(cx, &entity, vec![to_end()])?;
        assert_eq!(state(cx, &entity), HOLDING, "{name}");
        let mut observed = IDLE;
        commit_then(
            cx,
            &entity,
            |_, _| {},
            ops,
            |surface, _| observed = surface.renderer.list_scroll_state(id(LIST)),
        )?;
        assert_eq!(observed, after, "{name}");
        settle(cx)?;
        if after == HOLDING {
            assert_eq!(top(cx, &entity, 1_999), Some(70.0), "{name}: at the end");
        } else {
            let top = top(cx, &entity, 3).ok_or("the focused row is in view")?;
            assert!((0.0..=70.0).contains(&top), "{name}: {top}");
        }
    }

    // Blurring the element that has focus ends no hold either.
    let mut app = TestAppContext::single();
    let (entity, cx, _) = open(&mut app, &shape)?;
    commit(cx, &entity, vec![focus(OUTSIDE, true)])?;
    commit(cx, &entity, vec![to_end()])?;
    commit_then(
        cx,
        &entity,
        |_, _| {},
        vec![focus(OUTSIDE, false)],
        |surface, _| {
            assert_eq!(surface.renderer.list_scroll_state(id(LIST)), HOLDING);
            assert_eq!(surface.renderer.focus_state().target, None);
        },
    )?;
    Ok(())
}

/// A commit that scrolls a list and focuses one of its rows ends with that row in view,
/// whether the list knows its extents or measures them.
#[::core::prelude::v1::test]
fn a_requested_focus_wins_over_a_scroll_of_its_list_in_the_same_commit() -> TestResult {
    for measured in [false, true] {
        for focus_first in [false, true] {
            let mut app = TestAppContext::single();
            let shape = if measured {
                Shape::measured(2_000, 30.0, 1_000.0)
            } else {
                Shape::fixed(2_000)
            };
            let shape = Shape {
                focusable: true,
                ..shape
            };
            let (entity, cx, _) = open(&mut app, &shape)?;
            let mut ops = vec![to_end(), focus(FIRST + 3, true)];
            if focus_first {
                ops.reverse();
            }
            commit(cx, &entity, ops)?;
            settle(cx)?;
            let case = format!("measured: {measured}, focus first: {focus_first}");
            let row = top(cx, &entity, 3).ok_or_else(|| format!("{case}: out of view"))?;
            assert!((0.0..=70.0).contains(&row), "{case}: {row}");
        }
    }
    Ok(())
}

/// Focus that comes back to a row without a request, here from a modal the commit closes,
/// leaves the hold of a scroll in the same commit alone.
#[::core::prelude::v1::test]
fn focus_without_a_request_leaves_the_hold_of_a_scroll_in_its_commit() -> TestResult {
    const MODAL: u64 = 90_000;
    let mut app = TestAppContext::single();
    let shape = Shape {
        focusable: true,
        ..Shape::measured(2_000, 30.0, 1_000.0)
    };
    let (entity, cx, _) = open(&mut app, &shape)?;
    commit(cx, &entity, vec![focus(FIRST + 3, true)])?;
    let focused = |cx: &mut gpui::VisualTestContext| {
        cx.update(|_, cx| entity.read(cx).renderer.focus_state().target)
    };
    commit(
        cx,
        &entity,
        vec![
            view(MODAL, modal(true)),
            view(MODAL + 1, control()),
            append(MODAL, MODAL + 1),
            append(0, MODAL),
        ],
    )?;
    assert_eq!(focused(cx), Some(id(MODAL + 1)));
    commit(cx, &entity, vec![remove(0, MODAL), to_end()])?;
    assert_eq!(focused(cx), Some(id(FIRST + 3)));
    assert_eq!(state(cx, &entity), HOLDING);
    Ok(())
}

#[::core::prelude::v1::test]
fn sticky_alignment_keeps_the_target_clear_of_its_pinned_header() -> TestResult {
    let work = || crate::retained::Renderer::last_scroll_work().placements;
    for windowed in [false, true] {
        let mut app = TestAppContext::single();
        let shape = Shape {
            headers: (0..10).map(|section| section * 10).collect(),
            ..if windowed {
                Shape::windowed(100, 100)
            } else {
                Shape::fixed(100)
            }
        };
        let (entity, cx, _) = open(&mut app, &shape)?;
        for (row, position, expected) in [
            // An item at 0 starts below its section's 20-point header.
            (15, 0.0, 280.0),
            // Centred, the header pinned at 260 ends at 280, above row 15 at 300.
            (15, 0.5, 260.0),
            // At 0.1 the natural 292 puts row 15 under the header: align below it.
            (15, 0.1, 280.0),
            // A header target aligns its own start.
            (10, 0.0, 200.0),
            (10, 0.5, 160.0),
            // The first section's header pins at zero.
            (1, 0.0, 0.0),
        ] {
            commit(cx, &entity, vec![to_index(row, position, 0.0)?])?;
            assert_eq!(
                offset(cx, &entity),
                expected,
                "row {row} at {position}, windowed {windowed}"
            );
            assert!(work() <= 3, "{} placement evaluations", work());
        }
        // View offset applies after alignment and can push the row under the header.
        commit(cx, &entity, vec![to_index(15, 0.0, -10.0)?])?;
        assert_eq!(offset(cx, &entity), 290.0);
    }
    Ok(())
}

#[::core::prelude::v1::test]
fn a_viewport_filling_header_keeps_the_natural_alignment() -> TestResult {
    let mut app = TestAppContext::single();
    let shape = Shape {
        headers: vec![0, 10],
        viewport: 20.0,
        ..Shape::fixed(20)
    };
    let (entity, cx, _) = open(&mut app, &shape)?;
    commit(cx, &entity, vec![to_index(15, 0.0, 0.0)?])?;
    assert_eq!(offset(cx, &entity), 300.0);
    assert!(crate::retained::Renderer::last_scroll_work().placements <= 3);
    Ok(())
}

#[::core::prelude::v1::test]
fn a_million_row_fixed_windowed_request_is_logarithmic() -> TestResult {
    let mut costs = Vec::new();
    for count in [1_000, 1_000_000] {
        let mut app = TestAppContext::single();
        let (entity, cx, _) = open(&mut app, &Shape::windowed(count, 10))?;
        let target = count / 2 + 7;
        commit(cx, &entity, vec![to_index(target, 0.5, 0.0)?])?;
        assert_eq!(
            f64::from(offset(cx, &entity)),
            f64::from(target) * 20.0 - 40.0
        );
        let work = crate::retained::Renderer::last_scroll_work();
        assert_eq!(work.prefix_walks, 0, "no mounted-index walk");
        assert_eq!(work.placements, 0);
        costs.push(work.chunk_steps);
    }
    // One uniform chunk run: the 1M-row request costs what the 1k-row one does, and
    // both stay within 2 * ceil(log2 C) + 4 for the handful of chunks a mounted
    // run splits the rows into.
    assert_eq!(costs.first(), costs.last(), "{costs:?}");
    assert!(costs.iter().all(|&steps| steps <= 2 * 3 + 4), "{costs:?}");
    Ok(())
}

#[::core::prelude::v1::test]
fn an_unmounted_target_shows_placeholders_and_posts_one_range_in_that_frame() -> TestResult {
    let mut app = TestAppContext::single();
    let (entity, cx, events) = open(&mut app, &Shape::windowed(1_000_000, 10))?;
    events.borrow_mut().clear();
    commit(cx, &entity, vec![to_index(500_000, 0.0, 0.0)?])?;
    assert_eq!(offset(cx, &entity), 10_000_000.0);
    let posted = ranges(&events);
    assert_eq!(posted.len(), 1, "{posted:?}");
    let range = posted.first().ok_or("one range")?;
    assert!(
        range.start() <= 500_000 && range.end() > 500_004,
        "{range:?}"
    );
    // The viewport shows placeholders: no mounted row is painted.
    assert!((0..10).all(|row| top(cx, &entity, row).is_none()));
    // JS answers in a later commit; fixed rows mount where they belong.
    let mut answer = Vec::new();
    for row in 0..10 {
        answer.push(Op::Remove {
            parent: id(LIST),
            child: id(FIRST + row),
        });
        answer.push(Op::Destroy {
            id: id(FIRST + row),
        });
    }
    for row in 0..10 {
        answer.extend([
            view(FIRST + 1_000 + row, styled(sized(200.0, 20.0))),
            append(LIST, FIRST + 1_000 + row),
        ]);
    }
    answer.push(rows(1_000_000, &[(499_998, 10)], false)?);
    commit(cx, &entity, answer)?;
    assert_eq!(offset(cx, &entity), 10_000_000.0);
    assert_eq!(top(cx, &entity, 1_002), Some(0.0));
    Ok(())
}

#[::core::prelude::v1::test]
fn a_request_posts_its_range_without_travel_hysteresis() -> TestResult {
    let mut app = TestAppContext::single();
    let (entity, cx, events) = open(&mut app, &Shape::windowed(1_000, 5))?;
    assert!(!ranges(&events).is_empty(), "the first frame requests rows");
    events.borrow_mut().clear();
    // Control: a 60-point wheel move is under a viewport of travel and posts nothing.
    wheel(cx, 60.0);
    assert_eq!(offset(cx, &entity), 60.0);
    assert!(ranges(&events).is_empty());
    commit(cx, &entity, vec![to_offset(0.0)?])?;
    events.borrow_mut().clear();
    // The same 60 points by request post the new window at once.
    commit(cx, &entity, vec![to_offset(60.0)?])?;
    assert_eq!(offset(cx, &entity), 60.0);
    assert_eq!(ranges(&events).len(), 1);
    Ok(())
}

/// Row `FIRST + row` measures 30 points instead of its 20-point estimate.
fn measured_target_is_centred(
    cx: &mut gpui::VisualTestContext,
    entity: &gpui::Entity<Surface>,
    row: u64,
) {
    // Centred in 100 points, a 30-point row starts 35 points down.
    assert_eq!(top(cx, entity, row), Some(35.0));
}

#[::core::prelude::v1::test]
fn a_measured_hold_keeps_a_centred_row_centred_and_settles() -> TestResult {
    let mut app = TestAppContext::single();
    let (entity, cx, _) = open(&mut app, &Shape::measured(2_000, 30.0, 1_000.0))?;
    commit(cx, &entity, vec![to_index(1_000, 0.5, 0.0)?])?;
    assert_eq!(state(cx, &entity), HOLDING, "the hold outlives one frame");
    measured_target_is_centred(cx, &entity, 1_000);
    let frames = settle(cx)?;
    assert!(frames <= 16, "{frames} continuation frames");
    assert_eq!(state(cx, &entity), IDLE, "a settled hold ends");
    measured_target_is_centred(cx, &entity, 1_000);
    Ok(())
}

#[::core::prelude::v1::test]
fn a_target_measured_in_the_last_phase_corrects_for_its_own_extent() -> TestResult {
    // No overscan: the whole window is measured in the frame's final phase, so only
    // the re-solve after layout can account for the target's own 30-point extent.
    for (position, expected) in [(0.5, 35.0), (1.0, 70.0)] {
        let mut app = TestAppContext::single();
        let (entity, cx, _) = open(&mut app, &Shape::measured(2_000, 30.0, 0.0))?;
        commit(cx, &entity, vec![to_index(1_000, position, 0.0)?])?;
        assert_eq!(top(cx, &entity, 1_000), Some(expected), "at {position}");
        settle(cx)?;
        assert_eq!(top(cx, &entity, 1_000), Some(expected), "at {position}");
        assert_eq!(state(cx, &entity), IDLE);
    }
    Ok(())
}

#[::core::prelude::v1::test]
fn a_measured_end_request_keeps_the_end_through_corrections() -> TestResult {
    let mut app = TestAppContext::single();
    let (entity, cx, _) = open(&mut app, &Shape::measured(2_000, 30.0, 1_000.0))?;
    commit(cx, &entity, vec![to_end()])?;
    settle(cx)?;
    assert_eq!(state(cx, &entity), IDLE);
    assert_eq!(top(cx, &entity, 1_999), Some(70.0));
    Ok(())
}

#[::core::prelude::v1::test]
fn user_input_newer_requests_and_splices_end_a_measured_hold() -> TestResult {
    type End = fn(&mut gpui::VisualTestContext, &gpui::Entity<Surface>) -> TestResult;
    let endings: [(&str, End); 4] = [
        ("wheel", |cx, _| {
            wheel(cx, 5.0);
            Ok(())
        }),
        ("press", |cx, _| {
            cx.simulate_mouse_down(
                point(px(50.0), px(50.0)),
                gpui::MouseButton::Left,
                Modifiers::default(),
            );
            Ok(())
        }),
        ("newer request", |cx, entity| {
            commit(cx, entity, vec![to_offset(100.0)?])?;
            Ok(())
        }),
        ("splice", |cx, entity| {
            commit(
                cx,
                entity,
                vec![
                    view(FIRST + 5_000, styled(sized(200.0, 30.0))),
                    Op::Insert {
                        parent: id(LIST),
                        child: id(FIRST + 5_000),
                        before: id(FIRST),
                    },
                ],
            )?;
            Ok(())
        }),
    ];
    for (name, end) in endings {
        let mut app = TestAppContext::single();
        let (entity, cx, _) = open(&mut app, &Shape::measured(2_000, 30.0, 1_000.0))?;
        commit(cx, &entity, vec![to_index(1_000, 0.5, 0.0)?])?;
        assert_eq!(state(cx, &entity), HOLDING, "{name}");
        end(cx, &entity)?;
        assert_eq!(state(cx, &entity), IDLE, "{name} ends the hold");
        settle(cx)?;
    }
    Ok(())
}

#[::core::prelude::v1::test]
fn a_windowed_hold_waits_for_its_row_and_survives_a_mount_only_commit() -> TestResult {
    let mut app = TestAppContext::single();
    let shape = Shape {
        windowed: true,
        mounted: 10,
        ..Shape::measured(1_000, 30.0, 100.0)
    };
    let (entity, cx, events) = open(&mut app, &shape)?;
    events.borrow_mut().clear();
    commit(cx, &entity, vec![to_index(500, 0.5, 0.0)?])?;
    settle(cx)?;
    // Remembered and estimated rows before the target, centred with its estimate.
    let extent = |cx: &mut gpui::VisualTestContext, row: u32| {
        cx.update(|_, cx| entity.read(cx).renderer.logical_row(id(LIST), row))
            .map_or(0.0, |row| row.extent)
    };
    let start: f64 = (0..500).map(|row| extent(cx, row)).sum();
    assert!(start > 10_000.0, "some leading rows measured 30 points");
    assert_eq!(extent(cx, 500), 20.0);
    assert_eq!(f64::from(offset(cx, &entity)), start - 40.0);
    assert_eq!(
        state(cx, &entity),
        HOLDING,
        "the hold waits for JS without asking for frames"
    );
    let posted = ranges(&events);
    let range = posted.first().ok_or("a range request")?;
    assert!(range.start() <= 500 && range.end() > 500);
    // JS mounts rows 495..=505 only: same revision, no splices.
    let mut answer = Vec::new();
    for row in 0..10 {
        answer.push(Op::Remove {
            parent: id(LIST),
            child: id(FIRST + row),
        });
        answer.push(Op::Destroy {
            id: id(FIRST + row),
        });
    }
    for row in 495..506 {
        answer.extend([
            view(FIRST + row, styled(sized(200.0, 30.0))),
            append(LIST, FIRST + row),
        ]);
    }
    answer.push(rows(1_000, &[(495, 11)], false)?);
    let mut kept = false;
    commit_then(
        cx,
        &entity,
        |_, _| {},
        answer,
        |surface, _| {
            kept = surface.renderer.list_scroll_state(id(LIST)).holding;
        },
    )?;
    assert!(kept, "a mount-only commit keeps the hold");
    let frames = settle(cx)?;
    assert!(frames <= 16, "{frames} continuation frames");
    assert_eq!(state(cx, &entity), IDLE);
    measured_target_is_centred(cx, &entity, 500);
    Ok(())
}

#[::core::prelude::v1::test]
fn a_scroll_only_commit_republishes_accessibility() -> TestResult {
    let mut app = TestAppContext::single();
    let (entity, cx, _) = open(&mut app, &Shape::fixed(100))?;
    let snapshot = |cx: &mut gpui::VisualTestContext| {
        cx.update(|window, cx| {
            entity.update(cx, |surface, cx| {
                let before = surface.renderer.counters().a11y_builds;
                let update = surface.renderer.accessibility_update(
                    surface.tree(cx),
                    Bounds::default(),
                    window.scale_factor(),
                );
                (surface.renderer.counters().a11y_builds - before, update)
            })
        })
    };
    let row = gpui::accesskit::NodeId(FIRST + 60);
    let (_, update) = snapshot(cx);
    assert!(!update.nodes.iter().any(|(node, _)| *node == row));
    assert_eq!(snapshot(cx).0, 0, "a quiet frame reuses the snapshot");
    commit(cx, &entity, vec![to_index(60, 0.0, 0.0)?])?;
    let (_, update) = snapshot(cx);
    assert!(update.nodes.iter().any(|(node, _)| *node == row));
    assert!(
        !update
            .nodes
            .iter()
            .any(|(node, _)| *node == gpui::accesskit::NodeId(FIRST + 2)),
        "rows scrolled away are no longer published"
    );
    Ok(())
}

#[::core::prelude::v1::test]
fn held_scroll_target_gets_destination_measurement_priority() -> TestResult {
    let mut app = TestAppContext::single();
    let shape = Shape {
        viewport: 2_000.0,
        ..Shape::measured(4_000, 30.0, 0.0)
    };
    let (entity, cx, _) = open(&mut app, &shape)?;
    commit(cx, &entity, vec![to_index(2_000, 0.5, 0.0)?])?;
    let computations = cx.update(|_, cx| entity.read(cx).renderer.row_work().rows);
    assert_eq!(
        computations.first(),
        Some(&id(FIRST + 2_000)),
        "the held destination must get the focus-destination phase, before anchors and viewport rows"
    );
    Ok(())
}

#[::core::prelude::v1::test]
fn last_phase_measurement_finishes_alignment_before_releasing_hold() -> TestResult {
    let mut app = TestAppContext::single();
    let (entity, cx, _) = open(&mut app, &Shape::measured(2_000, 30.0, 100.0))?;
    // This target lies in overscan, whose measurement is the last layout phase.
    commit(cx, &entity, vec![to_index(1_000, 0.5, -100.0)?])?;
    settle(cx)?;
    let first = offset(cx, &entity);
    assert_eq!(state(cx, &entity), IDLE);
    commit(cx, &entity, vec![to_index(1_000, 0.5, -100.0)?])?;
    settle(cx)?;
    assert_eq!(
        offset(cx, &entity),
        first,
        "repeating a settled command against unchanged geometry must not repair its alignment"
    );
    Ok(())
}

#[::core::prelude::v1::test]
fn held_destination_priority_covers_windowed_and_sticky_lists() -> TestResult {
    for windowed in [false, true] {
        for sticky in [false, true] {
            let mut app = TestAppContext::single();
            let shape = Shape {
                windowed,
                viewport: 2_000.0,
                headers: if sticky { vec![0, 1_900] } else { Vec::new() },
                ..Shape::measured(4_000, 30.0, 0.0)
            };
            let (entity, cx, _) = open(&mut app, &shape)?;
            commit(cx, &entity, vec![to_index(2_000, 0.5, 0.0)?])?;
            let RowWork {
                rows: computations,
                admitted,
            } = cx.update(|_, cx| entity.read(cx).renderer.row_work());
            assert_eq!(
                computations.first(),
                Some(&id(FIRST + 2_000)),
                "windowed {windowed}, sticky {sticky}"
            );
            assert!(computations.len() <= 32);
            assert!(admitted <= 512);
            settle(cx)?;
            assert_eq!(state(cx, &entity), IDLE);
        }
    }
    Ok(())
}

#[::core::prelude::v1::test]
fn measured_alignment_settles_exactly_at_both_positions_and_the_last_row() -> TestResult {
    for windowed in [false, true] {
        for sticky in [false, true] {
            for position in [0.0, 1.0] {
                for row in [1_000, 1_999] {
                    let mut app = TestAppContext::single();
                    let shape = Shape {
                        windowed,
                        headers: if sticky { vec![0, 990] } else { Vec::new() },
                        ..Shape::measured(2_000, 30.0, 100.0)
                    };
                    let (entity, cx, _) = open(&mut app, &shape)?;
                    // Keep the destination in overscan, including the final row,
                    // without letting an end clamp conceal alignment corrections.
                    let view_offset = if row == 1_999 { 100.0 } else { -100.0 };
                    commit(cx, &entity, vec![to_index(row, position, view_offset)?])?;
                    settle(cx)?;
                    let first = offset(cx, &entity);
                    assert_eq!(state(cx, &entity), IDLE);
                    commit(cx, &entity, vec![to_index(row, position, view_offset)?])?;
                    settle(cx)?;
                    assert_eq!(
                        offset(cx, &entity),
                        first,
                        "windowed {windowed}, sticky {sticky}, position {position}, row {row}"
                    );
                }
            }
        }
    }
    Ok(())
}

/// Where the header of the section in view is painted, and where the next one leaves it: at the
/// top, or pushed up from there. `None` if the next header of `every` rows is not in view.
fn pin(
    cx: &mut gpui::VisualTestContext,
    entity: &gpui::Entity<Surface>,
    (count, every): (u64, u64),
    height: f32,
) -> Option<(Option<f32>, f32)> {
    let (next, below) = (1..count / every).find_map(|section| {
        let below = top(cx, entity, section * every).filter(|&top| top > 0.0)?;
        Some((section * every, below))
    })?;
    Some((top(cx, entity, next - every), (below - height).min(0.0)))
}

/// A request finds that the rows it goes to are longer or shorter than it took them to be, and
/// moves the list once more in the same frame. The header of the section in view is pinned for
/// where that leaves it.
#[::core::prelude::v1::test]
fn a_header_is_pinned_where_a_corrected_request_ends() -> TestResult {
    const ROWS: u32 = 1_100;
    const EVERY: u32 = 10;
    for windowed in [false, true] {
        for height in [12.0_f32, 30.0, 45.0] {
            let mut app = TestAppContext::single();
            let shape = Shape {
                windowed,
                headers: (0..ROWS / EVERY).map(|section| section * EVERY).collect(),
                ..Shape::measured(ROWS, f64::from(height), 100.0)
            };
            let (entity, cx, _) = open(&mut app, &shape)?;
            let mut pushed = 0;
            // Each goes to a section that no request before it has measured, and they to each
            // row of one at each position. The second of each two finds the row that it goes to
            // changed, among others that are as they were.
            for (request, position) in [0.0, 0.5, 1.0].into_iter().cycle().take(30).enumerate() {
                let row = 40 + 33 * u32::try_from(request)?;
                let grown = super::scroll_requests::resize(
                    FIRST + u64::from(row),
                    200.0,
                    f64::from(height) + 25.0,
                );
                let changed = (row % EVERY != 0).then_some(grown);
                for resize in [None, changed] {
                    let mut ops: Vec<_> = resize.into_iter().collect();
                    let context = format!("{windowed}, {height}, {row} at {position}, {ops:?}");
                    ops.push(to_index(row, position, 0.0)?);
                    commit(cx, &entity, ops)?;
                    let mut rests = false;
                    while !rests {
                        let pin = pin(cx, &entity, (ROWS.into(), EVERY.into()), height);
                        rests = cx.update(gpui::Window::simulate_next_frame) == 0;
                        // One that the request took the list to is drawn once it is measured.
                        if let Some((painted, expected)) = pin
                            && (rests || painted.is_some())
                        {
                            assert_eq!(painted, Some(expected), "{context}");
                            pushed += u32::from(expected < 0.0);
                        }
                        cx.run_until_parked();
                    }
                }
            }
            assert!(pushed > 1, "windowed {windowed}, {height}: {pushed}");
        }
    }
    Ok(())
}

#[::core::prelude::v1::test]
fn a_scrolled_reverse_sort_keeps_offset_and_paints_its_new_window() -> TestResult {
    for headers in [vec![], vec![500]] {
        let mut app = TestAppContext::single();
        let mut shape = Shape::windowed(100_000, 40);
        shape.headers = headers;
        let (entity, cx, _) = open(&mut app, &shape)?;
        commit(cx, &entity, vec![to_offset(10_000.0)?])?;
        let mount = rows(100_000, &[(500, 40)], false)?;
        commit(cx, &entity, vec![mount])?;
        assert_eq!(offset(cx, &entity), 10_000.0);
        assert_eq!(top(cx, &entity, 0), Some(0.0));

        let mut sorted = Vec::new();
        for row in 0..40 {
            sorted.extend([
                Op::Remove {
                    parent: id(LIST),
                    child: id(FIRST + row),
                },
                Op::Destroy {
                    id: id(FIRST + row),
                },
            ]);
        }
        // Allocate in ascending identity order, as the protocol requires, then
        // attach sorted[500..540) in the reverse permutation's order.
        for row in 0..40 {
            sorted.push(view(FIRST + 99_460 + row, styled(sized(200.0, 20.0))));
        }
        for row in 0..40 {
            sorted.push(append(LIST, FIRST + 99_499 - row));
        }
        sorted.push(Op::ListRows(Box::new(ListRowsRequest::new(
            id(LIST),
            2,
            100_000,
            vec![ListRun {
                start: 500,
                count: 40,
            }]
            .into(),
            vec![ListSplice {
                at: 0,
                remove: 100_000,
                insert: 100_000,
            }]
            .into(),
        )?)));
        commit(cx, &entity, sorted)?;
        assert_eq!(offset(cx, &entity), 10_000.0);
        // All five viewport slots paint their sorted row, leaving no placeholder.
        for row in 0..5 {
            assert_eq!(
                top(cx, &entity, 99_999 - (500 + row)),
                Some(f32::from(u16::try_from(row)?) * 20.0)
            );
        }
    }
    Ok(())
}
