//! Reordering list rows by pointer through the production element: arming on a press
//! in a reorderable row, the 4-point threshold, the insertion gap over fixed,
//! estimated and windowed rows (hidden rows and unmounted placeholders included), the
//! `reorder` event and its `to` convention, every cancel, the `drag` pin of range
//! requests and the frame a drag paints.
use super::{fixtures::*, *};
use gpui::{Hsla, Pixels, Point, ScrollDelta, ScrollEvent, VisualTestContext};
use tansy_core::{
    Color, EstimatedItemExtent, ItemExtent, Layer, ListAxis, ListConfig, ListExtent, ListRowKind,
    ListRowMetadata, ListRowsRequest, ListRun, ListSplice, ModalLayer, Patch, PropsPatch, Reorder,
    ReorderInput,
};

type View = gpui::Entity<Surface>;

/// The logical rows before and after a drag's gap.
type GapRows = (Option<u32>, Option<u32>);

/// A modal created before the page, which then mounts inside it.
const OUTER_LAYER: u64 = 65_536;
const SPACER: u64 = 65_537;
const LIST: u64 = 65_538;
const AFTER: u64 = 65_539;
/// Row `index` is node `ROW + index`.
const ROW: u64 = 70_000;
// Created after the rows, so above them in ID order.
const LAYER: u64 = 90_000;
const INPUT: u64 = 90_001;
const ADDED: u64 = 90_002;

/// Fill of every row; the source paints it at 0.4 of its opacity while dragged.
const FILL: Color = Color {
    r: 52,
    g: 120,
    b: 246,
    a: 255,
};

fn row(index: u32) -> u64 {
    ROW + u64::from(index)
}

fn config(windowed: bool, extent: ListExtent) -> ListConfig {
    ListConfig {
        reorder: true,
        row_metadata: tansy_core::ListMetadata::default(),
        windowed,
        axis: ListAxis::Vertical,
        extent,
        overscan: None,
    }
}

fn fixed(extent: f64) -> Result<ListExtent, Box<dyn Error>> {
    Ok(ListExtent::Fixed(ItemExtent::new(extent)?))
}

/// A row: filled, pressable when `press`, focusable so Tab can leave it.
fn row_props(press: bool, style: &Style) -> Props {
    Props {
        press,
        focusable: true,
        style: Style {
            background: Some(FILL),
            ..style.clone()
        }
        .into(),
        ..Props::default()
    }
}

/// A 100-point spacer above a 200 × 100 reorderable list holding `rows` rows of
/// `style`, then a focusable box after it. A windowed list mounts no row itself.
fn page(
    list: ListConfig,
    rows: u32,
    press: bool,
    style: &Style,
) -> Result<Vec<Op>, Box<dyn Error>> {
    let mut ops = vec![
        view(SPACER, styled(sized(200.0, 100.0))),
        append(0, SPACER),
        view(
            LIST,
            Props {
                list: Some(Box::new(list)),
                style: Style {
                    shrink: Some(NonNegative::new(0.0)?),
                    ..sized(200.0, 100.0)
                }
                .into(),
                ..Props::default()
            },
        ),
        append(0, LIST),
        view(
            AFTER,
            Props {
                focusable: true,
                style: sized(20.0, 20.0).into(),
                ..Props::default()
            },
        ),
        append(0, AFTER),
    ];
    for index in 0..rows {
        ops.push(view(row(index), row_props(press, style)));
        ops.push(append(LIST, row(index)));
    }
    Ok(ops)
}

/// The windowed declaration: `count` logical rows, `mounted` of them from 0.
fn declaration(count: u32, mounted: u32, initial: bool) -> Result<Op, Box<dyn Error>> {
    Ok(Op::ListRows(Box::new(ListRowsRequest::new(
        id(LIST),
        1,
        count,
        vec![ListRun {
            start: 0,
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

fn patch(node: u64, props: PropsPatch) -> Op {
    Op::Patch {
        id: id(node),
        props,
    }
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

    /// A fixed 20-point list of `rows` mounted rows.
    fn fixed(rows: u32, press: bool) -> Result<Self, Box<dyn Error>> {
        Self::open(page(
            config(false, fixed(20.0)?),
            rows,
            press,
            &Style::default(),
        )?)
    }

    fn commit(&mut self, ops: Vec<Op>) -> Result<(), tansy_core::ApplyError> {
        commit(&mut self.cx, &self.view, ops)
    }

    /// The window point `y` points down the list's box, 50 points in.
    fn list(&mut self, y: f32) -> Result<Point<Pixels>, Box<dyn Error>> {
        let bounds = painted(&mut self.cx, &self.view, id(LIST)).ok_or("list not painted")?;
        Ok(bounds.origin + point(px(50.0), px(y)))
    }

    fn press(&mut self, position: Point<Pixels>) {
        self.cx
            .simulate_mouse_down(position, MouseButton::Left, Modifiers::default());
    }

    /// A move with the primary button held.
    fn drag(&mut self, position: Point<Pixels>) {
        self.cx
            .simulate_mouse_move(position, Some(MouseButton::Left), Modifiers::default());
    }

    fn release(&mut self, position: Point<Pixels>) {
        self.cx
            .simulate_mouse_up(position, MouseButton::Left, Modifiers::default());
    }

    /// Presses at list point `from`, drags 4 points down and on to `to`, releases
    /// there, and returns what the gesture posted.
    fn gesture(&mut self, from: f32, to: f32) -> Result<Vec<Event>, Box<dyn Error>> {
        self.take();
        let start = self.list(from)?;
        self.press(start);
        self.drag(start + point(px(0.0), px(4.0)));
        let end = self.list(to)?;
        self.drag(end);
        self.release(end);
        Ok(self.take())
    }

    fn key(&mut self, name: &str, down: bool) {
        self.cx.update(|_, cx| {
            self.view.update(cx, |surface, cx| {
                surface.renderer.key(
                    &surface.tree,
                    name,
                    tansy_core::Modifiers::default(),
                    down,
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

    /// `None` without a session; else whether it drags and the rows around its gap.
    fn probe(&mut self) -> Option<(bool, Option<GapRows>)> {
        self.read(|surface| surface.renderer.reorder_probe())
    }

    fn take(&mut self) -> Vec<Event> {
        std::mem::take(&mut *self.events.borrow_mut())
    }

    fn pressed(&mut self) -> Vec<NodeId> {
        self.read(|surface| surface.renderer.pressed())
    }

    /// Every quad of the latest frame with its solid fill, in logical points.
    fn quads(&mut self) -> Vec<(Bounds<Pixels>, Option<Hsla>)> {
        self.cx.update(|window, _| {
            let scale = window.scale_factor();
            window
                .painted_quads()
                .into_iter()
                .map(|quad| {
                    let logical = |value: gpui::ScaledPixels| px(value.0 / scale);
                    (
                        Bounds {
                            origin: point(
                                logical(quad.bounds.origin.x),
                                logical(quad.bounds.origin.y),
                            ),
                            size: size(
                                logical(quad.bounds.size.width),
                                logical(quad.bounds.size.height),
                            ),
                        },
                        quad.background.as_solid(),
                    )
                })
                .collect()
        })
    }
}

fn reorders(events: &[Event]) -> Vec<(NodeId, Reorder)> {
    events
        .iter()
        .filter_map(|event| match &event.kind {
            EventKind::Reorder(reorder) => Some((event.node, reorder.clone())),
            _ => None,
        })
        .collect()
}

fn presses(events: &[Event]) -> Vec<NodeId> {
    events
        .iter()
        .filter(|event| event.kind == EventKind::Press)
        .map(|event| event.node)
        .collect()
}

fn moved(source: u64, from: u32, to: u32) -> (NodeId, Reorder) {
    (
        id(LIST),
        Reorder {
            row: id(source),
            from,
            to,
            input: ReorderInput::Pointer,
        },
    )
}

#[test]
fn a_release_inside_the_threshold_is_an_ordinary_press() -> TestResult {
    let mut window = Window::fixed(5, true)?;
    let start = window.list(30.0)?;
    window.press(start);
    assert_eq!(window.probe(), Some((false, None)), "the press arms");
    assert_eq!(window.pressed().last(), Some(&id(row(1))));
    // 3.9 points diagonally: under the 4-point threshold.
    let near = start + point(px(2.4), px(3.0));
    window.drag(near);
    assert_eq!(window.probe(), Some((false, None)));
    assert_eq!(window.pressed().last(), Some(&id(row(1))));
    window.release(near);
    let events = window.take();
    assert_eq!(presses(&events), [id(row(1))]);
    assert!(reorders(&events).is_empty());
    assert_eq!(window.probe(), None);
    Ok(())
}

#[test]
fn past_the_threshold_the_press_becomes_a_drag_that_completes_no_press() -> TestResult {
    let mut window = Window::fixed(5, true)?;
    let start = window.list(30.0)?;
    window.press(start);
    window.drag(start + point(px(0.0), px(4.0)));
    assert_eq!(window.probe(), Some((true, Some((Some(1), Some(2))))));
    assert!(window.pressed().is_empty(), "the drag ended the press");
    // Dropped where it started: the order is unchanged, so nothing is posted.
    window.release(start);
    let events = window.take();
    assert!(presses(&events).is_empty());
    assert!(reorders(&events).is_empty());
    assert_eq!(window.probe(), None);
    Ok(())
}

#[test]
fn rows_without_regions_arm_through_list_geometry() -> TestResult {
    let mut window = Window::fixed(5, false)?;
    let events = window.gesture(30.0, 75.0)?;
    assert_eq!(reorders(&events), [moved(row(1), 1, 3)]);
    Ok(())
}

#[test]
fn gaps_follow_row_midpoints_and_clamp_at_the_ends() -> TestResult {
    let mut window = Window::fixed(5, false)?;
    // Row 1 (from 1) to: row 2's upper half (gap 1|2, unchanged), its lower half
    // (gap 2|3, to 2), row 0's upper half (gap |0, to 0), row 4's lower half (gap
    // 4|, to 4), above the list (clamped to its first gap) and below it (its last).
    for (to, expected) in [
        (45.0, None),
        (55.0, Some(2)),
        (5.0, Some(0)),
        (95.0, Some(4)),
        (-50.0, Some(0)),
        (150.0, Some(4)),
    ] {
        let events = window.gesture(30.0, to)?;
        let expected: Vec<_> = expected
            .map(|to| moved(row(1), 1, to))
            .into_iter()
            .collect();
        assert_eq!(reorders(&events), expected, "release at {to}");
    }
    // Row 3 moving up takes the index of the row it lands before.
    let events = window.gesture(70.0, 25.0)?;
    assert_eq!(reorders(&events), [moved(row(3), 3, 1)]);
    // Beside the list (outside its cross extent) there is no gap.
    window.take();
    let start = window.list(30.0)?;
    window.press(start);
    window.drag(start + point(px(0.0), px(4.0)));
    let beside = start + point(px(300.0), px(40.0));
    window.drag(beside);
    assert_eq!(window.probe(), Some((true, None)));
    window.release(beside);
    assert!(reorders(&window.take()).is_empty());
    Ok(())
}

#[test]
fn hidden_rows_never_bound_a_gap() -> TestResult {
    let mut window = Window::fixed(6, false)?;
    window.commit(vec![patch(
        row(2),
        PropsPatch {
            hidden: Patch::Set(true),
            ..PropsPatch::default()
        },
    )])?;
    // Visible rows 0, 1, 3, 4, 5 at 0, 20, 40, 60 and 80. Both halves around the gap
    // between rows 1 and 3 are one gap; moving down lands before hidden row 2,
    // moving up lands after it.
    for to in [35.0, 45.0] {
        let events = window.gesture(5.0, to)?;
        assert_eq!(reorders(&events), [moved(row(0), 0, 1)], "down to {to}");
        let events = window.gesture(65.0, to)?;
        assert_eq!(reorders(&events), [moved(row(4), 4, 3)], "up to {to}");
    }
    // Next to the source across hidden row 2, nothing changes.
    let events = window.gesture(45.0, 35.0)?;
    assert!(reorders(&events).is_empty());
    Ok(())
}

#[test]
fn estimated_rows_use_their_measured_extents() -> TestResult {
    let style = Style {
        height: Some(points(30.0)),
        ..Style::default()
    };
    let extent = ListExtent::Estimated(EstimatedItemExtent::new(10.0)?);
    let mut window = Window::open(page(config(false, extent), 3, false, &style)?)?;
    // Rows measure 30: row 2 spans 60 to 90.
    let events = window.gesture(5.0, 85.0)?;
    assert_eq!(reorders(&events), [moved(row(0), 0, 2)]);
    let events = window.gesture(5.0, 65.0)?;
    assert_eq!(reorders(&events), [moved(row(0), 0, 1)]);
    Ok(())
}

#[test]
fn placeholders_of_a_windowed_list_bound_gaps_with_no_js_answer() -> TestResult {
    // 100 logical rows; JS mounted rows 0 to 2 and never answers a range request.
    let mut ops = page(config(true, fixed(20.0)?), 3, false, &Style::default())?;
    ops.push(declaration(100, 3, true)?);
    let mut window = Window::open(ops)?;
    // Rows 3 and 4 are placeholders, yet the drop at row 4's lower half posts.
    let events = window.gesture(30.0, 95.0)?;
    assert_eq!(reorders(&events), [moved(row(1), 1, 4)]);
    // A press on a placeholder arms nothing.
    let placeholder = window.list(70.0)?;
    window.press(placeholder);
    assert_eq!(window.probe(), None);
    window.release(placeholder);
    Ok(())
}

#[test]
fn headers_and_decorations_are_never_sources() -> TestResult {
    let mut list = config(false, fixed(20.0)?);
    list.row_metadata = tansy_core::ListMetadata::new(&[
        ListRowMetadata::new(0, ListRowKind::Header, false)?,
        ListRowMetadata::new(3, ListRowKind::Decoration, false)?,
    ])?;
    let mut window = Window::open(page(list, 5, false, &Style::default())?)?;
    for header in [5.0, 65.0] {
        let at = window.list(header)?;
        window.press(at);
        assert_eq!(window.probe(), None, "row at {header}");
        let at = window.list(header)?;
        window.release(at);
    }
    let events = window.gesture(30.0, 95.0)?;
    assert_eq!(reorders(&events), [moved(row(1), 1, 4)]);
    Ok(())
}

#[test]
fn an_input_in_a_row_keeps_its_own_drag() -> TestResult {
    let mut window = Window::fixed(5, false)?;
    window.commit(vec![
        Op::Create {
            id: id(INPUT),
            kind: Kind::TextInput(Box::new(tansy_core::TextInputProps {
                props: Props {
                    focusable: true,
                    ..styled(sized(100.0, 20.0))
                },
                ..tansy_core::TextInputProps::default()
            })),
        },
        append(row(1), INPUT),
    ])?;
    let at = window.list(30.0)?;
    window.press(at);
    assert_eq!(window.probe(), None);
    Ok(())
}

/// A drag of row 1, cancelled by `cancel`, posts nothing and ends the session.
fn cancelled(cancel: &str) -> TestResult {
    let mut window = Window::fixed(5, false)?;
    let start = window.list(30.0)?;
    window.press(start);
    window.drag(start + point(px(0.0), px(4.0)));
    let end = window.list(95.0)?;
    window.drag(end);
    assert_eq!(
        window.probe(),
        Some((true, Some((Some(4), None)))),
        "{cancel}"
    );
    let hide = |node| {
        patch(
            node,
            PropsPatch {
                hidden: Patch::Set(true),
                ..PropsPatch::default()
            },
        )
    };
    match cancel {
        "escape" => window.key("escape", true),
        "deactivation" => window.cx.deactivate_window(),
        "destroy source" => window.commit(vec![
            Op::Remove {
                parent: id(LIST),
                child: id(row(1)),
            },
            Op::Destroy { id: id(row(1)) },
        ])?,
        "detach source" => window.commit(vec![Op::Remove {
            parent: id(LIST),
            child: id(row(1)),
        }])?,
        "hide source" => window.commit(vec![hide(row(1))])?,
        "hide list" => window.commit(vec![hide(LIST)])?,
        "destroy list" => window.commit(vec![
            Op::Remove {
                parent: id(0),
                child: id(LIST),
            },
            Op::Destroy { id: id(LIST) },
        ])?,
        "remove reorder" => window.commit(vec![patch(
            LIST,
            PropsPatch {
                list: Some(Box::new(Patch::Set(ListConfig {
                    reorder: false,
                    ..config(false, fixed(20.0)?)
                }))),
                ..PropsPatch::default()
            },
        )])?,
        "blocking layer" => window.commit(vec![
            view(
                LAYER,
                Props {
                    view: Layer::Modal(ModalLayer::default()).into(),
                    ..Props::default()
                },
            ),
            append(0, LAYER),
        ])?,
        "keyboard focus" => {
            window.key("tab", true);
            window.key("tab", false);
        }
        "secondary press" => {
            window
                .cx
                .simulate_mouse_down(end, MouseButton::Right, Modifiers::default());
            window
                .cx
                .simulate_mouse_up(end, MouseButton::Right, Modifiers::default());
        }
        _ => unreachable!("listed cancel"),
    }
    // Every cancel takes effect by the frame it causes, before the release.
    assert_eq!(window.probe(), None, "{cancel}");
    window.drag(end);
    window.release(end);
    let events = window.take();
    assert!(reorders(&events).is_empty(), "{cancel}: {events:?}");
    assert!(presses(&events).is_empty(), "{cancel}: {events:?}");
    Ok(())
}

#[test]
fn every_cancel_posts_nothing() -> TestResult {
    for cancel in [
        "escape",
        "deactivation",
        "destroy source",
        "detach source",
        "hide source",
        "hide list",
        "destroy list",
        "remove reorder",
        "blocking layer",
        "keyboard focus",
        "secondary press",
    ] {
        cancelled(cancel)?;
    }
    Ok(())
}

#[test]
fn escape_ends_a_drag_without_requesting_close_and_still_reaches_js() -> TestResult {
    // The list lives in a modal, so a plain Escape would ask it to close.
    let mut ops = vec![
        view(
            OUTER_LAYER,
            Props {
                view: Layer::Modal(ModalLayer::default()).into(),
                ..Props::default()
            },
        ),
        append(0, OUTER_LAYER),
    ];
    for op in page(config(false, fixed(20.0)?), 5, false, &Style::default())? {
        ops.push(match op {
            Op::Append { parent, child } if parent == id(0) => Op::Append {
                parent: id(OUTER_LAYER),
                child,
            },
            op => op,
        });
    }
    let mut window = Window::open(ops)?;
    let start = window.list(30.0)?;
    window.press(start);
    // Focus the source row, so the key events have a target.
    window.drag(start + point(px(0.0), px(10.0)));
    assert_eq!(window.probe().map(|(dragging, _)| dragging), Some(true));
    window.take();
    window.key("escape", true);
    window.key("escape", false);
    let events = window.take();
    assert_eq!(window.probe(), None);
    assert!(
        !events
            .iter()
            .any(|event| event.kind == EventKind::RequestClose),
        "{events:?}"
    );
    assert!(
        events.iter().any(
            |event| event.node == id(row(1)) && matches!(event.kind, EventKind::KeyDown { .. })
        )
    );
    assert!(
        events
            .iter()
            .any(|event| event.node == id(row(1)) && matches!(event.kind, EventKind::KeyUp { .. }))
    );
    // With no drag, Escape asks the modal to close again.
    window.key("escape", true);
    assert!(
        window
            .take()
            .iter()
            .any(|event| event.node == id(OUTER_LAYER) && event.kind == EventKind::RequestClose)
    );
    let end = window.list(95.0)?;
    window.release(end);
    assert!(reorders(&window.take()).is_empty());
    Ok(())
}

#[test]
fn the_source_is_tracked_across_an_insert_above_it() -> TestResult {
    let mut window = Window::fixed(5, false)?;
    let start = window.list(30.0)?;
    window.press(start);
    window.drag(start + point(px(0.0), px(4.0)));
    window.commit(vec![
        view(ADDED, row_props(false, &Style::default())),
        Op::Insert {
            parent: id(LIST),
            child: id(ADDED),
            before: id(row(0)),
        },
    ])?;
    // Row 1 is now at index 2; row 3 spans 80 to 100.
    let end = window.list(95.0)?;
    window.drag(end);
    window.release(end);
    assert_eq!(reorders(&window.take()), [moved(row(1), 2, 4)]);
    Ok(())
}

#[test]
fn a_drag_dims_its_source_and_marks_the_gap() -> TestResult {
    let mut window = Window::fixed(5, false)?;
    let list = painted(&mut window.cx, &window.view, id(LIST)).ok_or("list not painted")?;
    let source = painted(&mut window.cx, &window.view, id(row(1))).ok_or("row not painted")?;
    let fill = crate::style::color(FILL);
    let fill_of = |quads: &[(Bounds<Pixels>, Option<Hsla>)]| {
        quads
            .iter()
            .find(|(bounds, _)| *bounds == source)
            .and_then(|(_, fill)| *fill)
    };
    // The selection hue (`text::selection_color`), opaque.
    let accent = gpui::hsla(0.58, 0.9, 0.55, 1.0);
    let lines = |quads: &[(Bounds<Pixels>, Option<Hsla>)], accent: Hsla| {
        quads
            .iter()
            .filter(|(_, fill)| *fill == Some(accent))
            .map(|(bounds, _)| *bounds)
            .collect::<Vec<_>>()
    };
    let quads = window.quads();
    assert_eq!(fill_of(&quads), Some(fill));
    assert!(lines(&quads, accent).is_empty());
    let start = window.list(30.0)?;
    window.press(start);
    window.drag(start + point(px(0.0), px(4.0)));
    let end = window.list(55.0)?;
    window.drag(end);
    let quads = window.quads();
    assert_eq!(fill_of(&quads), Some(fill.opacity(0.4)));
    // The gap between rows 2 and 3, at 60 points: a 2-point line across the list.
    assert_eq!(
        lines(&quads, accent),
        [Bounds {
            origin: list.origin + point(px(0.0), px(59.0)),
            size: size(px(200.0), px(2.0)),
        }]
    );
    window.release(end);
    let quads = window.quads();
    assert_eq!(
        fill_of(&quads),
        Some(fill),
        "native never moves or dims the row"
    );
    assert!(lines(&quads, accent).is_empty());
    Ok(())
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

fn wheel(window: &mut Window, at: Point<Pixels>, down: f32) {
    window.cx.simulate_event(ScrollEvent {
        position: at,
        delta: ScrollDelta::Pixels(point(px(0.0), px(-down))),
        ..ScrollEvent::default()
    });
}

#[test]
fn a_dragged_source_outside_the_range_is_pinned_and_skips_the_travel_rule() -> TestResult {
    for drag in [false, true] {
        // One-point rows in a 200-point viewport fill the 512-row request cap, so a
        // range scrolled downward starts at the viewport's first row.
        let mut ops = vec![
            view(
                LIST,
                Props {
                    list: Some(Box::new(config(true, fixed(1.0)?))),
                    style: sized(200.0, 200.0).into(),
                    ..Props::default()
                },
            ),
            append(0, LIST),
        ];
        // Neither pressable nor focusable, so the press pins no focused row.
        for index in 0..300 {
            ops.push(view(row(index), styled(Style::default())));
            ops.push(append(LIST, row(index)));
        }
        ops.push(declaration(100_000, 300, true)?);
        let mut window = Window::open(ops)?;
        let list = painted(&mut window.cx, &window.view, id(LIST)).ok_or("list not painted")?;
        let start = list.origin + point(px(50.0), px(5.5));
        window.press(start);
        if drag {
            window.drag(start + point(px(0.0), px(4.0)));
            assert_eq!(window.probe().map(|(dragging, _)| dragging), Some(true));
        }
        window.take();
        // Ten points of travel, well under a viewport: row 5 leaves the range.
        wheel(&mut window, start, 10.0);
        let posted = ranges(&window.take());
        if drag {
            assert_eq!(posted.len(), 1, "{posted:?}");
            let range = posted.first().ok_or("no range")?;
            assert!(range.start() > 5, "{range:?}");
            assert_eq!(range.drag(), Some(5));
        } else {
            assert!(posted.is_empty(), "the travel rule holds: {posted:?}");
        }
        window.release(start);
    }
    Ok(())
}

/// Use the production GPUI listener, including propagation to editing controls.
fn option_arrow(window: &mut Window, key: &str) {
    let keystroke = gpui::Keystroke {
        key: key.to_owned(),
        modifiers: gpui::Modifiers {
            alt: true,
            ..Default::default()
        },
        ..Default::default()
    };
    window.cx.simulate_event(gpui::KeyDownEvent {
        keystroke: keystroke.clone(),
        is_held: false,
        prefer_character_input: false,
    });
    window.cx.simulate_event(gpui::KeyUpEvent { keystroke });
}

#[test]
fn keyboard_move_reveals_after_commit_once_and_pointer_session_blocks_it() -> TestResult {
    let mut window = Window::fixed(10, false)?;
    // A pointer focus inside row 4; cancel the armed pointer session before typing.
    let at = window.list(90.0)?;
    window.press(at);
    window.release(at);
    window.take();
    option_arrow(&mut window, "down");
    let events = window.take();
    assert_eq!(
        reorders(&events),
        [(
            id(LIST),
            Reorder {
                row: id(row(4)),
                from: 4,
                to: 5,
                input: ReorderInput::Keyboard,
            }
        )]
    );
    assert!(
        events
            .iter()
            .any(|event| matches!(event.kind, EventKind::KeyDown { .. }))
    );
    assert!(
        events
            .iter()
            .any(|event| matches!(event.kind, EventKind::KeyUp { .. }))
    );
    window.commit(vec![
        Op::Remove {
            parent: id(LIST),
            child: id(row(4)),
        },
        Op::Insert {
            parent: id(LIST),
            child: id(row(4)),
            before: id(row(6)),
        },
    ])?;
    let bounds =
        painted(&mut window.cx, &window.view, id(row(4))).ok_or("moved focus row not painted")?;
    let list = painted(&mut window.cx, &window.view, id(LIST)).ok_or("list not painted")?;
    assert!(bounds.bottom() <= list.bottom());
    let at = window.list(10.0)?;
    window.cx.simulate_event(ScrollEvent {
        position: at,
        delta: ScrollDelta::Pixels(point(px(0.0), px(100.0))),
        modifiers: Modifiers::default(),
        touch_phase: gpui::TouchPhase::Moved,
        ..ScrollEvent::default()
    });
    window.commit(vec![view(ADDED, Props::default()), append(0, ADDED)])?;
    let bounds = painted(&mut window.cx, &window.view, id(row(4)));
    assert!(bounds.is_none_or(|bounds| bounds.bottom() > list.bottom()));
    // An armed pointer gesture reserves reorder input until released.
    let at = window.list(30.0)?;
    window.press(at);
    window.take();
    option_arrow(&mut window, "down");
    assert!(reorders(&window.take()).is_empty());
    window.release(at);
    Ok(())
}
