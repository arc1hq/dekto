//! Reordering list rows by pointer through the production element: arming on a press
//! in a reorderable row, the 4-point threshold, the insertion gap over fixed,
//! estimated and windowed rows (hidden rows and unmounted placeholders included), the
//! `reorder` event and its `to` convention, every cancel, the `drag` pin of range
//! requests and the frame a drag paints.
use super::{fixtures::*, *};
use gpui::{Hsla, Pixels, Point, ScrollDelta, ScrollEvent, VisualTestContext};
use tansy_core::{
    Color, EstimatedItemExtent, ItemExtent, Layer, ListAxis, ListConfig, ListExtent, ListRowKind,
    ListRowMetadata, ListRowsRequest, ListRun, ListSplice, ModalLayer, Patch, PopoverAlign,
    PopoverAnchor, PopoverInitialFocus, PopoverLayer, PopoverNavigation, PopoverSide, PropsPatch,
    Reorder, ReorderInput,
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
/// A filled box painted after the list, where the preview is dragged over it.
const COVER: u64 = 90_003;
const ANCHOR: u64 = 90_004;
const POPOVER: u64 = 90_005;
/// A half-transparent view around the list.
const WRAP: u64 = 90_006;
const MODAL: u64 = 90_007;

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
        outline: false,
        reorder: true,
        selection: None,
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
        let window = app.open_active_window(size(px(640.0), px(480.0)), move |window, cx| {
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
                    &mut surface.tree,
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
    assert!(
        previews(&window.quads()),
        "{cancel}: the drag paints its preview"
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
                    selection: None,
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
    assert!(!previews(&window.quads()), "{cancel}: the preview is gone");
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
    escape_in_modal(true, false)
}

fn escape_in_modal(dragging: bool, command: bool) -> TestResult {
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
    if dragging {
        window.drag(start + point(px(0.0), px(10.0)));
    }
    assert_eq!(window.probe().map(|(active, _)| active), Some(dragging));
    window.take();
    if command {
        window.cx.update(|_, cx| {
            window.view.update(cx, |surface, _| {
                for down in [true, false] {
                    surface.renderer.key(
                        &mut surface.tree,
                        ".",
                        tansy_core::Modifiers {
                            platform: true,
                            ..tansy_core::Modifiers::default()
                        },
                        down,
                        false,
                    );
                }
                for event in surface.renderer.focus_events() {
                    (surface.event)(event);
                }
            });
        });
        assert!(window.probe().is_some());
    } else {
        window.key("escape", true);
        window.key("escape", false);
        assert_eq!(window.probe(), None);
    }
    let events = window.take();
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
    if command {
        window.key("escape", true);
        window.key("escape", false);
        assert!(
            !window
                .take()
                .iter()
                .any(|event| event.kind == EventKind::RequestClose)
        );
    }
    // With no drag, Escape asks the modal to close again.
    window.key("escape", true);
    assert!(
        window
            .take()
            .iter()
            .any(|event| event.node == id(OUTER_LAYER) && event.kind == EventKind::RequestClose)
    );
    let end = window.list(95.0)?;
    window.drag(end);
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
    // The active selection colour (the fallback palette in tests), opaque.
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

/// The fill a row's preview paints: the row's own at 0.75 of its opacity.
fn preview_fill() -> Hsla {
    crate::style::color(FILL).opacity(0.75)
}

/// Whether the latest frame painted a row preview.
fn previews(quads: &[(Bounds<Pixels>, Option<Hsla>)]) -> bool {
    quads.iter().any(|(_, fill)| *fill == Some(preview_fill()))
}

/// The placeholder a source without layout previews as: the selection fill at 0.75.
fn placeholder_fill() -> Hsla {
    gpui::hsla(0.58, 0.9, 0.55, 0.35).opacity(0.75)
}

/// Every quad of the latest frame with its solid fill and scene draw order.
fn ordered_quads(window: &mut Window) -> Vec<(Bounds<Pixels>, Option<Hsla>, u32)> {
    window.cx.update(|window, _| {
        let scale = window.scale_factor();
        window
            .painted_quads()
            .into_iter()
            .map(|quad| {
                let logical = |value: gpui::ScaledPixels| px(value.0 / scale);
                (
                    Bounds {
                        origin: point(logical(quad.bounds.origin.x), logical(quad.bounds.origin.y)),
                        size: size(
                            logical(quad.bounds.size.width),
                            logical(quad.bounds.size.height),
                        ),
                    },
                    quad.background.as_solid(),
                    quad.order,
                )
            })
            .collect()
    })
}

const COVER_FILL: Color = Color {
    r: 200,
    g: 40,
    b: 40,
    a: 255,
};

/// `page` with every root child moved into `parent`, which `layer` creates (after the
/// page and a cover, since identities are created in increasing order), then a filled
/// 200 × 100 cover after them in `parent`, below the list.
fn page_in(parent: u64, layer: Vec<Op>, cover: bool) -> Result<Vec<Op>, Box<dyn Error>> {
    let mut ops = Vec::new();
    let mut moved = Vec::new();
    for op in page(config(false, fixed(20.0)?), 5, false, &Style::default())? {
        match op {
            Op::Append {
                parent: root,
                child,
            } if root == id(0) => moved.push(Op::Append {
                parent: id(parent),
                child,
            }),
            op => ops.push(op),
        }
    }
    if cover {
        ops.push(view(
            COVER,
            Props {
                style: Style {
                    background: Some(COVER_FILL),
                    ..sized(200.0, 100.0)
                }
                .into(),
                ..Props::default()
            },
        ));
    }
    ops.extend(layer);
    ops.extend(moved);
    if cover {
        ops.push(append(parent, COVER));
    }
    Ok(ops)
}

/// Grabs row 1 ten points into it, drags it over the cover's centre and checks the
/// preview: the row's box moved by the pointer's travel, at 0.75 opacity, drawn after
/// every quad it overlaps (the cover included), then gone after the drop.
fn preview_above_cover(mut window: Window) -> TestResult {
    let source = painted(&mut window.cx, &window.view, id(row(1))).ok_or("row not painted")?;
    let cover = painted(&mut window.cx, &window.view, id(COVER)).ok_or("cover not painted")?;
    let start = window.list(30.0)?;
    window.press(start);
    window.drag(start + point(px(0.0), px(4.0)));
    let end = cover.origin + point(px(60.0), px(50.0));
    window.drag(end);
    assert_eq!(window.probe().map(|(dragging, _)| dragging), Some(true));
    let expected = Bounds {
        origin: source.origin + (end - start),
        size: source.size,
    };
    let quads = ordered_quads(&mut window);
    let preview: Vec<_> = quads
        .iter()
        .filter(|(_, fill, _)| *fill == Some(preview_fill()))
        .collect();
    assert_eq!(preview.len(), 1, "{quads:?}");
    let &&(bounds, _, order) = preview.first().ok_or("no preview")?;
    assert_eq!(bounds, expected);
    let cover_fill = crate::style::color(COVER_FILL);
    let under = quads
        .iter()
        .find(|(_, fill, _)| *fill == Some(cover_fill))
        .ok_or("cover not drawn")?;
    assert!(under.0.intersects(&bounds));
    for (other, _, other_order) in &quads {
        if *other_order != order && other.intersects(&bounds) {
            assert!(
                *other_order < order,
                "{other:?} at {other_order} over the preview"
            );
        }
    }
    window.release(end);
    assert!(!previews(&window.quads()), "the drop ends the preview");
    Ok(())
}

#[test]
fn the_preview_follows_the_pointer_above_a_modal() -> TestResult {
    let ops = page_in(
        MODAL,
        vec![
            view(
                MODAL,
                Props {
                    view: Layer::Modal(ModalLayer::default()).into(),
                    ..Props::default()
                },
            ),
            append(0, MODAL),
        ],
        true,
    )?;
    preview_above_cover(Window::open(ops)?)
}

#[test]
fn the_preview_follows_the_pointer_above_a_popover() -> TestResult {
    let ops = page_in(
        POPOVER,
        vec![
            view(ANCHOR, styled(sized(20.0, 20.0))),
            append(0, ANCHOR),
            view(
                POPOVER,
                Props {
                    view: Layer::Popover(PopoverLayer {
                        anchor: PopoverAnchor::Node(id(ANCHOR)),
                        side: PopoverSide::Bottom,
                        align: PopoverAlign::Start,
                        offset: NonNegative::ZERO,
                        match_width: false,
                        navigation: PopoverNavigation::Tab,
                        initial_focus: PopoverInitialFocus::First,
                    })
                    .into(),
                    ..Props::default()
                },
            ),
            append(0, POPOVER),
        ],
        true,
    )?;
    preview_above_cover(Window::open(ops)?)
}

#[test]
fn the_preview_multiplies_ancestor_opacity() -> TestResult {
    let ops = page_in(
        WRAP,
        vec![
            view(
                WRAP,
                Props {
                    style: Style {
                        opacity: Some(tansy_core::Opacity::new(0.5)?),
                        ..Style::default()
                    }
                    .into(),
                    ..Props::default()
                },
            ),
            append(0, WRAP),
        ],
        false,
    )?;
    let mut window = Window::open(ops)?;
    let source = painted(&mut window.cx, &window.view, id(row(1))).ok_or("row not painted")?;
    let start = window.list(30.0)?;
    window.press(start);
    window.drag(start + point(px(0.0), px(4.0)));
    let end = window.list(150.0)?;
    window.drag(end);
    let fill = crate::style::color(FILL);
    let quads = window.quads();
    let preview = quads
        .iter()
        .find(|(bounds, _)| bounds.origin == source.origin + (end - start))
        .ok_or("no preview")?;
    // 0.75 of the row's accumulated opacity: its own 1 under the wrapper's 0.5.
    assert_eq!(preview.1, Some(fill.opacity(0.375)));
    window.release(end);
    Ok(())
}

#[test]
fn the_preview_records_no_regions() -> TestResult {
    let mut window = Window::fixed(5, true)?;
    let regions = window.read(|surface| surface.renderer.hit_regions());
    let start = window.list(30.0)?;
    window.press(start);
    window.drag(start + point(px(0.0), px(4.0)));
    // The preview covers row 3 under the pointer.
    let end = window.list(70.0)?;
    window.drag(end);
    assert!(previews(&window.quads()));
    assert_eq!(
        window.read(|surface| surface.renderer.hit_regions()),
        regions
    );
    // Hover resolves to the row under the preview, not to the preview's copy.
    let hovered = window.read(|surface| surface.renderer.hovered());
    assert_eq!(hovered.last(), Some(&id(row(3))), "{hovered:?}");
    assert!(!hovered.contains(&id(row(1))), "{hovered:?}");
    window.release(end);
    Ok(())
}

/// A 200 × 100 list of `rows` 20-point rows, row 1 grabbed and dragged 4 points, then
/// the list wheeled 400 points down under the still pointer.
fn dragged_out_of_window(
    list: ListConfig,
    rows: u32,
    mounted: Option<u32>,
) -> Result<Dragged, Box<dyn Error>> {
    let style = Style {
        height: Some(points(20.0)),
        ..Style::default()
    };
    let mut ops = page(list, mounted.unwrap_or(rows), false, &style)?;
    if let Some(mounted) = mounted {
        ops.push(declaration(rows, mounted, true)?);
    }
    let mut window = Window::open(ops)?;
    let source = painted(&mut window.cx, &window.view, id(row(1))).ok_or("row not painted")?;
    let start = window.list(30.0)?;
    window.press(start);
    let end = start + point(px(0.0), px(4.0));
    window.drag(end);
    wheel(&mut window, end, 400.0);
    assert_eq!(window.probe().map(|(dragging, _)| dragging), Some(true));
    let expected = Bounds {
        origin: source.origin + (end - start),
        size: source.size,
    };
    Ok(Dragged {
        window,
        end,
        expected,
    })
}

/// A drag `dragged_out_of_window` left running.
struct Dragged {
    window: Window,
    /// Where the pointer is held.
    end: Point<Pixels>,
    /// The source's painted box moved by the pointer's travel: where its preview goes.
    expected: Bounds<Pixels>,
}

#[test]
fn a_source_outside_the_layout_window_stays_realized_until_the_drag_ends() -> TestResult {
    for end_drag in ["drop", "escape"] {
        let Dragged {
            mut window,
            end,
            expected,
        } = dragged_out_of_window(config(false, fixed(20.0)?), 50, None)?;
        let realized = window.read(|surface| surface.renderer.list_window(id(LIST)));
        assert!(
            !realized.contains(&id(row(0))),
            "the window moved: {realized:?}"
        );
        assert!(realized.contains(&id(row(1))), "{end_drag}: {realized:?}");
        let quads = window.quads();
        assert!(
            quads
                .iter()
                .any(|quad| *quad == (expected, Some(preview_fill()))),
            "{end_drag}: {quads:?}"
        );
        match end_drag {
            "drop" => window.release(end),
            _ => window.key("escape", true),
        }
        assert_eq!(window.probe(), None);
        let realized = window.read(|surface| surface.renderer.list_window(id(LIST)));
        assert!(!realized.contains(&id(row(1))), "{end_drag}: {realized:?}");
        assert!(!previews(&window.quads()));
        if end_drag == "escape" {
            window.release(end);
        }
    }
    Ok(())
}

#[test]
fn an_estimated_source_outside_the_window_stays_realized_until_the_drag_ends() -> TestResult {
    let estimated = ListExtent::Estimated(EstimatedItemExtent::new(20.0)?);
    for (name, list, mounted) in [
        ("estimated", config(false, estimated), None),
        ("windowed", config(true, estimated), Some(64)),
    ] {
        for end_drag in ["drop", "escape"] {
            let Dragged {
                mut window,
                end,
                expected,
            } = dragged_out_of_window(list.clone(), 200, mounted)?;
            let realized = window.read(|surface| surface.renderer.list_window(id(LIST)));
            assert!(
                !realized.contains(&id(row(0))),
                "{name}: the window moved: {realized:?}"
            );
            assert!(
                realized.contains(&id(row(1))),
                "{name} {end_drag}: {realized:?}"
            );
            // The full preview of the measured row, not a placeholder.
            let quads = window.quads();
            assert!(
                quads
                    .iter()
                    .any(|quad| *quad == (expected, Some(preview_fill()))),
                "{name} {end_drag}: {quads:?}"
            );
            assert!(
                !quads
                    .iter()
                    .any(|(_, fill)| *fill == Some(placeholder_fill())),
                "{name} {end_drag}"
            );
            match end_drag {
                "drop" => window.release(end),
                _ => window.key("escape", true),
            }
            assert_eq!(window.probe(), None);
            let realized = window.read(|surface| surface.renderer.list_window(id(LIST)));
            assert!(
                !realized.contains(&id(row(1))),
                "{name} {end_drag}: released after the drag: {realized:?}"
            );
            assert!(!previews(&window.quads()), "{name} {end_drag}");
            if end_drag == "escape" {
                window.release(end);
            }
        }
    }
    Ok(())
}

#[test]
fn a_source_without_layout_previews_as_a_placeholder() -> TestResult {
    let estimated = ListExtent::Estimated(EstimatedItemExtent::new(20.0)?);
    for (name, list, mounted) in [
        ("estimated", config(false, estimated), None),
        ("windowed", config(true, estimated), Some(64)),
    ] {
        let Dragged {
            mut window,
            end,
            expected,
        } = dragged_out_of_window(list, 200, mounted)?;
        // A restyle outside the window takes the source's measurement and layout; it
        // is not remeasured there, so it has no layout to preview.
        window.commit(vec![patch(
            row(1),
            PropsPatch {
                style: Patch::Set(
                    Style {
                        background: Some(FILL),
                        height: Some(points(30.0)),
                        ..Style::default()
                    }
                    .into(),
                ),
                ..PropsPatch::default()
            },
        )])?;
        assert_eq!(window.probe().map(|(dragging, _)| dragging), Some(true));
        let realized = window.read(|surface| surface.renderer.list_window(id(LIST)));
        assert!(!realized.contains(&id(row(1))), "{name}: {realized:?}");
        let quads = window.quads();
        assert!(
            quads
                .iter()
                .any(|quad| *quad == (expected, Some(placeholder_fill()))),
            "{name}: {quads:?}"
        );
        assert!(!previews(&quads), "{name}");
        window.release(end);
        let quads = window.quads();
        assert!(
            !quads
                .iter()
                .any(|(_, fill)| *fill == Some(placeholder_fill())),
            "{name}: the drop ends the placeholder"
        );
    }
    Ok(())
}

#[test]
fn frames_record_the_preview_outside_the_frame_ops() -> TestResult {
    let mut window = Window::fixed(5, false)?;
    let quiet = window.read(|surface| surface.renderer.paint_op_count());
    let start = window.list(30.0)?;
    window.press(start);
    window.drag(start + point(px(0.0), px(4.0)));
    let end = window.list(55.0)?;
    window.drag(end);
    assert!(previews(&window.quads()));
    let (ops, quads) = window.read(|surface| surface.renderer.paint_op_count());
    // The frame itself gains only the gap's line; the preview records elsewhere.
    assert_eq!(quads, quiet.1 + 1);
    assert!(ops <= quiet.0 + 1, "{ops} ops against {}", quiet.0);
    window.release(end);
    assert_eq!(
        window.read(|surface| surface.renderer.paint_op_count()),
        quiet
    );
    Ok(())
}

#[test]
fn the_preview_leaves_the_source_in_place() -> TestResult {
    let mut window = Window::fixed(5, false)?;
    // An input narrower than the press's 50-point inset, so the press arms.
    window.commit(vec![
        Op::Create {
            id: id(INPUT),
            kind: Kind::TextInput(Box::new(tansy_core::TextInputProps {
                props: styled(sized(40.0, 20.0)),
                ..tansy_core::TextInputProps::default()
            })),
        },
        append(row(1), INPUT),
    ])?;
    let source = painted(&mut window.cx, &window.view, id(row(1))).ok_or("row not painted")?;
    let input = |window: &mut Window| {
        window.read(|surface| {
            surface
                .renderer
                .painted_input(id(INPUT))
                .map(|painted| painted.origin)
        })
    };
    let placed = input(&mut window).ok_or("input not painted")?;
    let start = window.list(30.0)?;
    window.press(start);
    window.drag(start + point(px(0.0), px(4.0)));
    let end = window.list(80.0)?;
    window.drag(end);
    assert!(previews(&window.quads()));
    // The frame's stamps and the input's one placement stay where the row is.
    assert_eq!(
        painted(&mut window.cx, &window.view, id(row(1))),
        Some(source)
    );
    assert_eq!(input(&mut window), Some(placed));
    window.release(end);
    Ok(())
}

#[test]
fn review_escape_cancels_an_armed_reorder() -> TestResult {
    let mut window = Window::fixed(5, true)?;
    let start = window.list(30.0)?;
    window.press(start);
    assert_eq!(window.probe(), Some((false, None)));
    window.key("escape", true);
    window.key("escape", false);
    let end = window.list(95.0)?;
    window.drag(end);
    window.release(end);
    let events = window.take();
    assert!(
        reorders(&events).is_empty(),
        "Escape must cancel before the threshold too: {events:?}"
    );
    Ok(())
}

#[test]
fn review_escape_cancels_an_armed_reorder_in_a_modal() -> TestResult {
    escape_in_modal(false, false)
}

#[test]
fn review_gap_follows_list_relocation_at_still_pointer() -> TestResult {
    let mut window = Window::fixed(5, false)?;
    let start = window.list(5.0)?;
    window.press(start);
    let end = window.list(55.0)?;
    window.drag(end);
    assert_eq!(window.probe(), Some((true, Some((Some(2), Some(3))))));
    window.commit(vec![patch(
        SPACER,
        PropsPatch {
            style: Patch::Set(sized(200.0, 120.0).into()),
            ..PropsPatch::default()
        },
    )])?;
    let relocated = painted(&mut window.cx, &window.view, id(LIST)).ok_or("list not painted")?;
    assert_eq!(
        relocated.origin.y,
        start.y + px(15.0),
        "the new list placement is already painted"
    );
    assert_eq!(
        window.probe(),
        Some((true, Some((Some(1), Some(2))))),
        "the list moved 20 points down under the still pointer"
    );
    let accent = gpui::hsla(0.58, 0.9, 0.55, 1.0);
    let lines: Vec<_> = window
        .quads()
        .into_iter()
        .filter(|(_, fill)| *fill == Some(accent))
        .map(|(bounds, _)| bounds)
        .collect();
    assert_eq!(
        lines,
        vec![Bounds {
            origin: relocated.origin + point(px(0.0), px(39.0)),
            size: size(px(200.0), px(2.0)),
        }]
    );
    window.release(end);
    let events = window.take();
    assert_eq!(
        reorders(&events),
        vec![(
            id(LIST),
            Reorder {
                row: id(row(0)),
                from: 0,
                to: 1,
                input: ReorderInput::Pointer
            }
        )]
    );
    Ok(())
}

mod pointer_selection {
    use super::*;
    use tansy_core::{SelectionConfig, SelectionHighlight, SelectionMode, SelectionRange};

    fn selectable(
        mode: SelectionMode,
        allow_empty: bool,
        reorder: bool,
    ) -> Result<Window, Box<dyn Error>> {
        let mut list = config(false, fixed(20.0)?);
        list.reorder = reorder;
        list.selection = Some(SelectionConfig {
            mode,
            allow_empty,
            highlight: SelectionHighlight::Native,
        });
        let mut ops = page(list, 4, false, &Style::default())?;
        ops.push(declaration(4, 4, true)?);
        Window::open(ops)
    }

    fn down(window: &mut Window, y: f32, modifiers: Modifiers, clicks: usize) -> TestResult {
        let position = window.list(y)?;
        window.cx.simulate_event(gpui::MouseDownEvent {
            position,
            modifiers,
            click_count: clicks,
            button: MouseButton::Left,
            ..gpui::MouseDownEvent::default()
        });
        Ok(())
    }

    fn click(window: &mut Window, index: u32, modifiers: Modifiers) -> TestResult {
        down(
            window,
            f32::from(u16::try_from(index)?) * 20.0 + 5.0,
            modifiers,
            1,
        )?;
        let at = window.list(f32::from(u16::try_from(index)?) * 20.0 + 5.0)?;
        window.release(at);
        Ok(())
    }

    fn selected(window: &mut Window) -> Vec<SelectionRange> {
        window.read(|surface| {
            surface
                .tree
                .list_selection(id(LIST))
                .unwrap_or_else(|| unreachable!("selectable test list"))
                .ranges()
                .to_vec()
        })
    }

    fn endpoints(window: &mut Window) -> (Option<u32>, Option<u32>) {
        window.read(|surface| {
            let selection = surface
                .tree
                .list_selection(id(LIST))
                .unwrap_or_else(|| unreachable!("selectable test list"));
            (selection.anchor(), selection.cursor())
        })
    }

    #[test]
    fn plain_command_shift_and_shrinking_in_both_modes() -> TestResult {
        for mode in [SelectionMode::Single, SelectionMode::Multiple] {
            let mut window = selectable(mode, true, false)?;
            click(&mut window, 1, Modifiers::default())?;
            assert_eq!(
                selected(&mut window),
                [SelectionRange { start: 1, count: 1 }]
            );
            click(
                &mut window,
                3,
                Modifiers {
                    platform: true,
                    ..Modifiers::default()
                },
            )?;
            let multiple = mode == SelectionMode::Multiple;
            assert_eq!(
                selected(&mut window),
                if multiple {
                    vec![
                        SelectionRange { start: 1, count: 1 },
                        SelectionRange { start: 3, count: 1 },
                    ]
                } else {
                    vec![SelectionRange { start: 3, count: 1 }]
                }
            );
            click(
                &mut window,
                0,
                Modifiers {
                    shift: true,
                    ..Modifiers::default()
                },
            )?;
            assert_eq!(
                selected(&mut window),
                [SelectionRange {
                    start: 0,
                    count: if multiple { 4 } else { 1 }
                }]
            );
            click(
                &mut window,
                2,
                Modifiers {
                    shift: true,
                    ..Modifiers::default()
                },
            )?;
            assert_eq!(
                selected(&mut window),
                if multiple {
                    vec![SelectionRange { start: 1, count: 3 }]
                } else {
                    vec![SelectionRange { start: 2, count: 1 }]
                }
            );
            assert_eq!(
                endpoints(&mut window),
                (Some(if multiple { 3 } else { 2 }), Some(2))
            );
        }
        Ok(())
    }

    #[test]
    fn no_anchor_shift_is_plain_and_command_toggles() -> TestResult {
        let mut window = selectable(SelectionMode::Multiple, true, false)?;
        click(
            &mut window,
            2,
            Modifiers {
                shift: true,
                ..Modifiers::default()
            },
        )?;
        assert_eq!(endpoints(&mut window), (Some(2), Some(2)));
        click(
            &mut window,
            2,
            Modifiers {
                platform: true,
                ..Modifiers::default()
            },
        )?;
        assert!(selected(&mut window).is_empty());
        Ok(())
    }

    #[test]
    fn empty_area_and_last_toggle_respect_policy() -> TestResult {
        for allow_empty in [false, true] {
            let mut window = selectable(SelectionMode::Multiple, allow_empty, false)?;
            click(&mut window, 0, Modifiers::default())?;
            click(
                &mut window,
                0,
                Modifiers {
                    platform: true,
                    ..Modifiers::default()
                },
            )?;
            assert_eq!(selected(&mut window).is_empty(), allow_empty);
            click(&mut window, 0, Modifiers::default())?;
            down(&mut window, 95.0, Modifiers::default(), 1)?;
            assert_eq!(selected(&mut window).is_empty(), allow_empty);
        }
        Ok(())
    }

    #[test]
    fn selected_multirow_collapses_on_release_but_drag_preserves_it() -> TestResult {
        for drag in [false, true] {
            let mut window = selectable(SelectionMode::Multiple, true, true)?;
            click(&mut window, 0, Modifiers::default())?;
            click(
                &mut window,
                1,
                Modifiers {
                    platform: true,
                    ..Modifiers::default()
                },
            )?;
            down(&mut window, 5.0, Modifiers::default(), 1)?;
            assert_eq!(
                selected(&mut window),
                [SelectionRange { start: 0, count: 2 }]
            );
            assert_eq!(window.probe(), Some((false, None)));
            let at = window.list(if drag { 55.0 } else { 5.0 })?;
            if drag {
                window.drag(at);
            }
            window.release(at);
            assert_eq!(
                selected(&mut window),
                [SelectionRange {
                    start: 0,
                    count: if drag { 2 } else { 1 }
                }]
            );
            assert_eq!(reorders(&window.take()).len(), usize::from(drag));
        }
        Ok(())
    }

    #[test]
    fn double_action_follows_snapshot_and_control_click_changes_nothing() -> TestResult {
        let mut window = selectable(SelectionMode::Multiple, true, false)?;
        down(&mut window, 25.0, Modifiers::default(), 2)?;
        let events = window.take();
        let selection = events
            .iter()
            .position(|event| matches!(event.kind, EventKind::SelectionChange(_)))
            .ok_or("no snapshot")?;
        let action = events
            .iter()
            .position(|event| matches!(event.kind, EventKind::RowAction(_)))
            .ok_or("no action")?;
        assert!(selection < action);
        assert!(
            matches!(events.get(action).map(|event| &event.kind), Some(EventKind::RowAction(tansy_core::RowAction { row: wrapper, index: 1 })) if *wrapper == id(row(1)))
        );
        down(
            &mut window,
            65.0,
            Modifiers {
                control: true,
                ..Modifiers::default()
            },
            2,
        )?;
        assert_eq!(
            selected(&mut window),
            [SelectionRange { start: 1, count: 1 }]
        );
        assert!(!window.take().iter().any(|event| matches!(
            event.kind,
            EventKind::RowAction(_) | EventKind::SelectionChange(_)
        )));
        Ok(())
    }

    #[test]
    fn control_roles_and_editing_controls_keep_their_presses() -> TestResult {
        use tansy_core::{Accessibility, AccessibilityRole};
        for role in [
            AccessibilityRole::Button,
            AccessibilityRole::Link,
            AccessibilityRole::CheckBox,
            AccessibilityRole::Switch,
            AccessibilityRole::Radio,
            AccessibilityRole::Tab,
            AccessibilityRole::ComboBox,
            AccessibilityRole::MenuItem,
            AccessibilityRole::MenuItemCheckBox,
            AccessibilityRole::MenuItemRadio,
        ] {
            let mut window = selectable(SelectionMode::Multiple, true, true)?;
            window.commit(vec![
                view(
                    INPUT,
                    Props {
                        press: true,
                        accessibility: Some(Box::new(Accessibility {
                            role: Some(role),
                            ..Accessibility::default()
                        })),
                        ..styled(sized(100.0, 20.0))
                    },
                ),
                append(row(1), INPUT),
            ])?;
            click(&mut window, 1, Modifiers::default())?;
            assert!(selected(&mut window).is_empty(), "{role:?}");
        }
        for kind in [
            Kind::TextInput(Box::default()),
            Kind::Slider(Box::default()),
            Kind::Text(Props {
                selectable: true,
                ..Props::default()
            }),
        ] {
            let mut window = selectable(SelectionMode::Multiple, true, true)?;
            let kind = match kind {
                Kind::TextInput(mut input) => {
                    input.props = Props {
                        focusable: true,
                        ..styled(sized(100.0, 20.0))
                    };
                    Kind::TextInput(input)
                }
                Kind::Slider(mut slider) => {
                    slider.props = Props {
                        focusable: true,
                        ..styled(sized(100.0, 20.0))
                    };
                    Kind::Slider(slider)
                }
                Kind::Text(mut props) => {
                    props.style = sized(100.0, 20.0).into();
                    Kind::Text(props)
                }
                _ => unreachable!(),
            };
            let label = format!("{kind:?}");
            let text = matches!(kind, Kind::Text(_));
            let mut ops = vec![
                Op::Create {
                    id: id(INPUT),
                    kind,
                },
                append(row(1), INPUT),
            ];
            if text {
                ops.extend([raw(ADDED, "selectable text"), append(INPUT, ADDED)]);
            }
            window.commit(ops)?;
            click(&mut window, 1, Modifiers::default())?;
            assert!(selected(&mut window).is_empty(), "{label}");
        }
        Ok(())
    }
    #[test]
    fn metadata_hidden_rows_placeholders_and_modal_never_become_cursor() -> TestResult {
        let mut window = selectable(SelectionMode::Multiple, true, false)?;
        let mut list = config(false, fixed(20.0)?);
        list.selection = Some(SelectionConfig {
            mode: SelectionMode::Multiple,
            allow_empty: true,
            highlight: SelectionHighlight::Native,
        });
        list.row_metadata = tansy_core::ListMetadata::new(&[
            ListRowMetadata::new(0, ListRowKind::Header, false)?,
            ListRowMetadata::new(3, ListRowKind::Decoration, false)?,
        ])?;
        window.commit(vec![patch(
            LIST,
            PropsPatch {
                list: Some(Box::new(Patch::Set(list))),
                ..PropsPatch::default()
            },
        )])?;
        for index in [0, 3] {
            click(&mut window, index, Modifiers::default())?;
            assert_eq!(endpoints(&mut window), (None, None));
        }
        window.commit(vec![patch(
            row(1),
            PropsPatch {
                hidden: Patch::Set(true),
                ..PropsPatch::default()
            },
        )])?;
        click(&mut window, 1, Modifiers::default())?;
        assert_ne!(endpoints(&mut window).1, Some(1));
        window.commit(vec![
            view(
                LAYER,
                Props {
                    view: Layer::Modal(ModalLayer::default()).into(),
                    ..Props::default()
                },
            ),
            append(0, LAYER),
        ])?;
        let before = endpoints(&mut window);
        down(&mut window, 25.0, Modifiers::default(), 2)?;
        assert_eq!(endpoints(&mut window), before);
        assert!(
            !window
                .take()
                .iter()
                .any(|event| matches!(event.kind, EventKind::RowAction(_)))
        );

        let mut list = config(true, fixed(20.0)?);
        list.selection = Some(SelectionConfig {
            mode: SelectionMode::Multiple,
            allow_empty: true,
            highlight: SelectionHighlight::Native,
        });
        let mut ops = page(list, 0, false, &Style::default())?;
        ops.push(Op::ListRows(Box::new(ListRowsRequest::new(
            id(LIST),
            1,
            100,
            Box::default(),
            Box::new([ListSplice {
                at: 0,
                remove: 0,
                insert: 100,
            }]),
        )?)));
        let mut window = Window::open(ops)?;
        down(&mut window, 25.0, Modifiers::default(), 2)?;
        assert_eq!(endpoints(&mut window), (None, None));
        assert!(
            !window
                .take()
                .iter()
                .any(|event| matches!(event.kind, EventKind::RowAction(_)))
        );
        Ok(())
    }

    #[test]
    fn batch_replies_and_row_resnap_are_delivered_without_js() -> TestResult {
        let mut window = selectable(SelectionMode::Multiple, true, false)?;
        window.commit(vec![Op::SetListSelection(Box::new(
            tansy_core::ListSelectionRequest::new(
                id(LIST),
                0,
                Box::new([SelectionRange { start: 2, count: 1 }]),
                Some(2),
                Some(2),
            )?,
        ))])?;
        let events = window.take();
        assert!(events.iter().any(|event| matches!(&event.kind, EventKind::SelectionChange(change) if change.sync && change.cursor == Some(2))));
        window.commit(vec![Op::ListRows(Box::new(ListRowsRequest::new(
            id(LIST),
            2,
            4,
            vec![ListRun { start: 0, count: 4 }].into_boxed_slice(),
            Box::new([ListSplice {
                at: 0,
                remove: 1,
                insert: 1,
            }]),
        )?))])?;
        assert!(window.take().iter().any(|event| matches!(&event.kind, EventKind::SelectionChange(change) if !change.sync && change.rows_revision == 2)));
        Ok(())
    }
    #[test]
    fn allow_empty_counts_visible_items_not_covering_headers_or_hidden_rows() -> TestResult {
        let mut window = selectable(SelectionMode::Multiple, false, false)?;
        let mut list = config(false, fixed(20.0)?);
        list.selection = Some(SelectionConfig {
            mode: SelectionMode::Multiple,
            allow_empty: false,
            highlight: SelectionHighlight::Native,
        });
        list.row_metadata =
            tansy_core::ListMetadata::new(&[ListRowMetadata::new(0, ListRowKind::Header, false)?])?;
        window.commit(vec![
            patch(
                LIST,
                PropsPatch {
                    list: Some(Box::new(Patch::Set(list))),
                    ..PropsPatch::default()
                },
            ),
            patch(
                row(2),
                PropsPatch {
                    hidden: Patch::Set(true),
                    ..PropsPatch::default()
                },
            ),
            Op::SetListSelection(Box::new(tansy_core::ListSelectionRequest::new(
                id(LIST),
                0,
                Box::new([SelectionRange { start: 0, count: 3 }]),
                Some(1),
                Some(1),
            )?)),
        ])?;
        click(
            &mut window,
            1,
            Modifiers {
                platform: true,
                ..Modifiers::default()
            },
        )?;
        assert_eq!(
            selected(&mut window),
            [SelectionRange { start: 0, count: 3 }]
        );
        Ok(())
    }

    #[test]
    fn geometry_only_row_press_focuses_the_selectable_list() -> TestResult {
        let mut window = selectable(SelectionMode::Multiple, true, false)?;
        let mut ops = vec![patch(
            LIST,
            PropsPatch {
                focusable: Patch::Set(true),
                ..PropsPatch::default()
            },
        )];
        for index in 0..4 {
            ops.push(patch(
                row(index),
                PropsPatch {
                    focusable: Patch::Set(false),
                    ..PropsPatch::default()
                },
            ));
        }
        window.commit(ops)?;
        let mut input = tansy_core::TextInputProps::default();
        *input.props.style = sized(100.0, 20.0);
        window.commit(vec![
            Op::Create {
                id: id(INPUT),
                kind: Kind::TextInput(Box::new(input)),
            },
            append(0, INPUT),
        ])?;
        let outside = painted(&mut window.cx, &window.view, id(INPUT))
            .ok_or("input not painted")?
            .center();
        window.press(outside);
        window.release(outside);
        assert_eq!(
            window.read(|surface| surface.renderer.focus_target()),
            Some(id(INPUT))
        );
        window.take();
        click(&mut window, 1, Modifiers::default())?;
        let events = window.take();
        let focus_events: Vec<_> = events
            .iter()
            .filter(|event| matches!(event.kind, EventKind::Blur | EventKind::Focus))
            .cloned()
            .collect();
        assert_eq!(
            focus_events,
            vec![
                Event {
                    node: id(INPUT),
                    kind: EventKind::Blur
                },
                Event {
                    node: id(LIST),
                    kind: EventKind::Focus
                }
            ]
        );
        let focused = events
            .iter()
            .position(|event| event.kind == EventKind::Focus)
            .ok_or("no list focus")?;
        let selection_event = events
            .iter()
            .position(|event| matches!(event.kind, EventKind::SelectionChange(_)))
            .ok_or("no selection snapshot")?;
        assert!(focused < selection_event);
        assert_eq!(endpoints(&mut window), (Some(1), Some(1)));
        window.key("down", true);
        window.key("down", false);
        assert_eq!(endpoints(&mut window), (Some(2), Some(2)));
        let blank = window.list(95.0)?;
        window.press(blank);
        window.release(blank);
        assert!(selected(&mut window).is_empty());
        assert_eq!(
            window.read(|surface| surface.renderer.focus_target()),
            Some(id(LIST))
        );
        window.commit(vec![patch(
            LIST,
            PropsPatch {
                focusable: Patch::Set(false),
                ..PropsPatch::default()
            },
        )])?;
        window.press(outside);
        window.release(outside);
        window.take();
        click(&mut window, 1, Modifiers::default())?;
        assert_eq!(
            window.read(|surface| surface.renderer.focus_target()),
            Some(id(INPUT))
        );
        assert!(
            !window
                .take()
                .iter()
                .any(|event| matches!(event.kind, EventKind::Blur | EventKind::Focus))
        );

        Ok(())
    }
    #[test]
    fn shift_replaces_a_now_hidden_anchor_instead_of_reusing_it() -> TestResult {
        let mut window = selectable(SelectionMode::Multiple, true, false)?;
        click(&mut window, 0, Modifiers::default())?;
        window.commit(vec![patch(
            row(0),
            PropsPatch {
                hidden: Patch::Set(true),
                ..PropsPatch::default()
            },
        )])?;
        click(
            &mut window,
            1,
            Modifiers {
                shift: true,
                ..Modifiers::default()
            },
        )?;
        assert_eq!(endpoints(&mut window), (Some(2), Some(2)));
        assert_eq!(
            selected(&mut window),
            [SelectionRange { start: 2, count: 1 }]
        );
        Ok(())
    }
    #[test]
    fn cancelling_a_started_drag_never_restores_deferred_collapse() -> TestResult {
        let mut window = selectable(SelectionMode::Multiple, true, true)?;
        click(&mut window, 0, Modifiers::default())?;
        click(
            &mut window,
            1,
            Modifiers {
                platform: true,
                ..Modifiers::default()
            },
        )?;
        down(&mut window, 5.0, Modifiers::default(), 1)?;
        let dragged = window.list(55.0)?;
        window.drag(dragged);
        assert!(window.probe().is_some_and(|(dragging, _)| dragging));
        window.key("escape", true);
        window.key("escape", false);
        assert_eq!(window.probe(), None);
        let original = window.list(5.0)?;
        window.release(original);
        assert_eq!(
            selected(&mut window),
            [SelectionRange { start: 0, count: 2 }]
        );
        assert!(reorders(&window.take()).is_empty());
        Ok(())
    }
}

mod keyboard_selection {
    use super::*;
    use tansy_core::{SelectionConfig, SelectionHighlight, SelectionMode, SelectionRange};

    fn open(
        mode: SelectionMode,
        axis: ListAxis,
        count: u32,
        mounted: u32,
    ) -> Result<Window, Box<dyn Error>> {
        let mut list = config(count != mounted, fixed(20.0)?);
        list.axis = axis;
        list.selection = Some(SelectionConfig {
            mode,
            allow_empty: true,
            highlight: SelectionHighlight::Native,
        });
        let mut ops = page(list, mounted, false, &Style::default())?;
        ops.push(declaration(count, mounted, true)?);
        ops.push(patch(
            LIST,
            PropsPatch {
                focusable: Patch::Set(true),
                ..PropsPatch::default()
            },
        ));
        let mut window = Window::open(ops)?;
        focus(&mut window, LIST);
        Ok(window)
    }

    fn focus(window: &mut Window, target: u64) {
        window.cx.update(|_, cx| {
            window.view.update(cx, |surface, _| {
                surface.renderer.budget_focus(&surface.tree, id(target));
                surface.renderer.focus_events();
            });
        });
    }

    fn key(window: &mut Window, name: &str, modifiers: Modifiers, repeat: bool) -> bool {
        window.cx.update(|_, cx| {
            window.view.update(cx, |surface, cx| {
                let consumed = surface.renderer.key_with_character(
                    &mut surface.tree,
                    &gpui::Keystroke {
                        key: name.to_owned(),
                        ..gpui::Keystroke::default()
                    },
                    tansy_core::Modifiers {
                        shift: modifiers.shift,
                        platform: modifiers.platform,
                        alt: modifiers.alt,
                        control: modifiers.control,
                        function: modifiers.function,
                    },
                    true,
                    repeat,
                );
                for event in surface.renderer.focus_events() {
                    (surface.event)(event);
                }
                cx.notify();
                consumed
            })
        })
    }

    fn state(window: &mut Window) -> (Vec<SelectionRange>, Option<u32>, Option<u32>) {
        window.read(|surface| {
            let selection = surface
                .tree
                .list_selection(id(LIST))
                .unwrap_or_else(|| unreachable!("test selection"));
            (
                selection.ranges().to_vec(),
                selection.anchor(),
                selection.cursor(),
            )
        })
    }

    #[test]
    fn entry_arrows_repeats_shift_shrink_and_horizontal_axis() -> TestResult {
        for axis in [ListAxis::Vertical, ListAxis::Horizontal] {
            let (next, previous, wrong) = if axis == ListAxis::Vertical {
                ("down", "up", "right")
            } else {
                ("right", "left", "down")
            };
            for mode in [SelectionMode::Single, SelectionMode::Multiple] {
                let mut window = open(mode, axis, 4, 4)?;
                assert!(!key(&mut window, wrong, Modifiers::default(), false));
                assert!(key(&mut window, previous, Modifiers::default(), false));
                assert_eq!(
                    state(&mut window),
                    (
                        vec![SelectionRange { start: 3, count: 1 }],
                        Some(3),
                        Some(3)
                    )
                );
                key(
                    &mut window,
                    previous,
                    Modifiers {
                        shift: true,
                        ..Modifiers::default()
                    },
                    true,
                );
                assert_eq!(
                    state(&mut window).0,
                    vec![SelectionRange {
                        start: 2,
                        count: if mode == SelectionMode::Multiple {
                            2
                        } else {
                            1
                        }
                    }]
                );
                key(
                    &mut window,
                    next,
                    Modifiers {
                        shift: true,
                        ..Modifiers::default()
                    },
                    true,
                );
                assert_eq!(
                    state(&mut window).0,
                    vec![SelectionRange { start: 3, count: 1 }]
                );
                key(&mut window, previous, Modifiers::default(), true);
                assert_eq!(state(&mut window).1, Some(2));
                assert_eq!(state(&mut window).2, Some(2));
                assert_eq!(
                    state(&mut window).0,
                    vec![SelectionRange { start: 2, count: 1 }]
                );
                let mut fresh = open(mode, axis, 4, 4)?;
                key(
                    &mut fresh,
                    next,
                    Modifiers {
                        shift: true,
                        ..Modifiers::default()
                    },
                    false,
                );
                assert_eq!(
                    state(&mut fresh),
                    (
                        vec![SelectionRange { start: 0, count: 1 }],
                        Some(0),
                        Some(0)
                    )
                );
            }
        }
        Ok(())
    }

    #[test]
    fn production_dispatch_changes_selection_and_delivers_key_up() -> TestResult {
        let mut window = open(SelectionMode::Multiple, ListAxis::Vertical, 4, 4)?;
        window.take();
        let keystroke = gpui::Keystroke {
            key: "down".to_owned(),
            ..gpui::Keystroke::default()
        };
        window.cx.simulate_event(gpui::KeyDownEvent {
            keystroke: keystroke.clone(),
            is_held: false,
            prefer_character_input: false,
        });
        window.cx.simulate_event(gpui::KeyUpEvent { keystroke });
        assert_eq!(state(&mut window).2, Some(0));
        let events = window.take();
        let kinds: Vec<_> = events
            .iter()
            .filter_map(|event| match event.kind {
                EventKind::KeyDown { .. } => Some("down"),
                EventKind::SelectionChange(_) => Some("selection"),
                EventKind::KeyUp { .. } => Some("up"),
                _ => None,
            })
            .collect();
        assert_eq!(kinds, ["down", "selection", "up"]);
        Ok(())
    }

    #[test]
    fn select_all_is_one_range_and_queue_needs_no_responder() -> TestResult {
        let mut window = open(SelectionMode::Multiple, ListAxis::Vertical, 100_000, 1)?;
        window.take();
        assert!(key(
            &mut window,
            "a",
            Modifiers {
                platform: true,
                ..Modifiers::default()
            },
            false
        ));
        assert_eq!(
            state(&mut window).0,
            vec![SelectionRange {
                start: 0,
                count: 100_000
            }]
        );
        let events = window.take();
        assert!(matches!(
            events.first().map(|event| &event.kind),
            Some(EventKind::KeyDown { .. })
        ));
        assert!(events.iter().any(|event| matches!(&event.kind, EventKind::SelectionChange(snapshot) if snapshot.ranges.as_ref() == [SelectionRange { start: 0, count: 100_000 }] && !snapshot.sync)));
        let mut single = open(SelectionMode::Single, ListAxis::Vertical, 4, 4)?;
        assert!(!key(
            &mut single,
            "a",
            Modifiers {
                platform: true,
                ..Modifiers::default()
            },
            false
        ));
        assert!(state(&mut single).0.is_empty());
        Ok(())
    }

    #[test]
    fn scroll_keys_leave_selection_unchanged_and_reveal_placeholder_requests_mount() -> TestResult {
        let mut window = open(SelectionMode::Multiple, ListAxis::Vertical, 100_000, 1)?;
        key(&mut window, "up", Modifiers::default(), false);
        window.cx.run_until_parked();
        assert_eq!(state(&mut window).2, Some(99_999));
        assert!(
            window.read(|surface| surface
                .renderer
                .logical_scroll_offset(id(LIST))
                .map_or(0.0, |offset| offset.y))
                > 1_999_000.0
        );
        assert!(window.take().iter().any(|event| matches!(&event.kind, EventKind::ListRange(range) if range.start() <= 99_999 && range.end() > 99_999)));
        let selected = state(&mut window);
        for name in ["home", "pagedown", "pageup", "end"] {
            let before = window.read(|surface| {
                surface
                    .renderer
                    .logical_scroll_offset(id(LIST))
                    .map_or(0.0, |offset| offset.y)
            });
            assert!(key(&mut window, name, Modifiers::default(), false));
            window.cx.run_until_parked();
            let after = window.read(|surface| {
                surface
                    .renderer
                    .logical_scroll_offset(id(LIST))
                    .map_or(0.0, |offset| offset.y)
            });
            assert!(
                if matches!(name, "home" | "pageup") {
                    after < before
                } else {
                    after > before
                },
                "{name}: {before} -> {after}"
            );
            assert_eq!(state(&mut window), selected);
        }
        Ok(())
    }

    #[test]
    fn descendants_and_option_reorder_keep_their_keys() -> TestResult {
        let mut window = open(SelectionMode::Multiple, ListAxis::Vertical, 4, 4)?;
        window.commit(vec![
            view(
                INPUT,
                Props {
                    focusable: true,
                    ..Props::default()
                },
            ),
            append(row(1), INPUT),
        ])?;
        focus(&mut window, INPUT);
        assert!(!key(&mut window, "down", Modifiers::default(), false));
        assert!(state(&mut window).0.is_empty());
        assert!(key(
            &mut window,
            "down",
            Modifiers {
                alt: true,
                ..Modifiers::default()
            },
            false
        ));
        assert_eq!(reorders(&window.take()).len(), 1);
        assert!(state(&mut window).0.is_empty());
        focus(&mut window, LIST);
        assert!(!key(
            &mut window,
            "down",
            Modifiers {
                alt: true,
                ..Modifiers::default()
            },
            false
        ));
        assert!(state(&mut window).0.is_empty());
        Ok(())
    }

    #[test]
    fn menus_take_precedence_over_list_selection() -> TestResult {
        let mut window = open(SelectionMode::Multiple, ListAxis::Vertical, 4, 4)?;
        let menu = PopoverLayer {
            anchor: PopoverAnchor::Point([tansy_core::Finite::new(0.0)?; 2]),
            side: PopoverSide::Bottom,
            align: PopoverAlign::Start,
            offset: NonNegative::ZERO,
            match_width: false,
            navigation: PopoverNavigation::Menu,
            initial_focus: PopoverInitialFocus::First,
        };
        window.commit(vec![
            view(
                POPOVER,
                Props {
                    view: Layer::Popover(menu).into(),
                    ..Props::default()
                },
            ),
            append(0, POPOVER),
            Op::Remove {
                parent: id(0),
                child: id(LIST),
            },
            append(POPOVER, LIST),
        ])?;
        focus(&mut window, LIST);
        assert!(key(&mut window, "down", Modifiers::default(), false));
        assert_eq!(
            window.read(|surface| surface.renderer.focus_state().0),
            Some(id(row(0)))
        );
        assert!(state(&mut window).0.is_empty());
        Ok(())
    }

    #[test]
    fn skips_hidden_headers_decorations_and_refreshes_visibility() -> TestResult {
        let mut window = open(SelectionMode::Multiple, ListAxis::Vertical, 6, 6)?;
        let mut list = config(false, fixed(20.0)?);
        list.selection = Some(SelectionConfig {
            mode: SelectionMode::Multiple,
            allow_empty: true,
            highlight: SelectionHighlight::Native,
        });
        list.row_metadata = tansy_core::ListMetadata::new(&[
            ListRowMetadata::new(0, ListRowKind::Header, false)?,
            ListRowMetadata::new(2, ListRowKind::Decoration, false)?,
        ])?;
        window.commit(vec![
            patch(
                LIST,
                PropsPatch {
                    list: Some(Box::new(Patch::Set(list))),
                    ..PropsPatch::default()
                },
            ),
            patch(
                row(1),
                PropsPatch {
                    hidden: Patch::Set(true),
                    ..PropsPatch::default()
                },
            ),
        ])?;
        key(&mut window, "down", Modifiers::default(), false);
        assert_eq!(state(&mut window).2, Some(3));
        window.commit(vec![patch(
            row(4),
            PropsPatch {
                hidden: Patch::Set(true),
                ..PropsPatch::default()
            },
        )])?;
        key(&mut window, "down", Modifiers::default(), true);
        assert_eq!(state(&mut window).2, Some(5));
        window.commit(vec![patch(
            row(4),
            PropsPatch {
                hidden: Patch::Set(false),
                ..PropsPatch::default()
            },
        )])?;
        key(&mut window, "up", Modifiers::default(), true);
        assert_eq!(state(&mut window).2, Some(4));
        Ok(())
    }
}

/// Input `INPUT` created in row `parent` with `props`.
fn input_in(parent: u64, props: tansy_core::TextInputProps) -> Vec<Op> {
    vec![
        Op::Create {
            id: id(INPUT),
            kind: Kind::TextInput(Box::new(props)),
        },
        append(parent, INPUT),
    ]
}

/// What the in-place input exposes that the preview must leave alone: its painted line
/// origin (single-line), its recorded content box and its input-method rectangle.
type InputGeometry = (
    Option<Point<Pixels>>,
    Option<Bounds<Pixels>>,
    Vec<Bounds<Pixels>>,
);

fn input_geometry(window: &mut Window) -> InputGeometry {
    let view = window.view.clone();
    window.cx.update(|gpui_window, cx| {
        view.update(cx, |surface, _| {
            let origin = surface
                .renderer
                .painted_input(id(INPUT))
                .map(|painted| painted.origin);
            let content = surface.renderer.input_content_bounds(id(INPUT));
            let offset = tansy_core::editing::Utf16Offset(1);
            let ime = surface.renderer.input_ime_bounds(
                &surface.tree,
                id(INPUT),
                offset..offset,
                gpui_window.text_system(),
                false,
            );
            (origin, content, ime)
        })
    })
}

fn preview_rows(window: &mut Window) -> Vec<(gpui::SharedString, Point<Pixels>, Hsla)> {
    window.read(|surface| surface.renderer.preview_input_rows())
}

#[test]
fn the_preview_draws_a_single_line_inputs_text_at_its_offset() -> TestResult {
    let mut window = Window::fixed(5, false)?;
    // Narrower than the press's 50-point inset, so the press arms.
    window.commit(input_in(
        row(1),
        tansy_core::TextInputProps {
            props: styled(sized(40.0, 20.0)),
            default_value: "hello".into(),
            ..tansy_core::TextInputProps::default()
        },
    ))?;
    let placed = input_geometry(&mut window);
    let painted = window
        .read(|surface| surface.renderer.painted_input(id(INPUT)))
        .ok_or("input not painted")?;
    let line = placed.0.ok_or("input not painted")?;
    assert!(
        !placed.2.is_empty(),
        "the input answers input-method queries"
    );
    let start = window.list(30.0)?;
    window.press(start);
    window.drag(start + point(px(0.0), px(4.0)));
    let end = window.list(50.0)? + point(px(30.0), px(0.0));
    window.drag(end);
    assert!(previews(&window.quads()));
    // The line the input shows, moved by the pointer's travel, at 0.75 of its opacity.
    assert_eq!(
        preview_rows(&mut window),
        [(
            "hello".into(),
            line + (end - start),
            painted.color.opacity(0.75)
        )]
    );
    // The input keeps its one placement: painting, content box and IME geometry.
    assert_eq!(input_geometry(&mut window), placed);
    window.release(end);
    assert!(preview_rows(&mut window).is_empty());
    assert_eq!(input_geometry(&mut window), placed);
    Ok(())
}

#[test]
fn the_preview_draws_a_multiline_inputs_rows_at_their_offset() -> TestResult {
    // Rows 80 points tall, so row 0 holds the whole three-row input.
    let mut window = Window::open(page(
        config(false, fixed(80.0)?),
        5,
        false,
        &Style::default(),
    )?)?;
    let mut props = tansy_core::TextInputProps {
        props: styled(sized(150.0, 60.0)),
        default_value: "first\nsecond\nthird".into(),
        multiline: Some(tansy_core::Multiline::new(
            tansy_core::InputEnter::Newline,
            1,
            None,
        )?),
        ..tansy_core::TextInputProps::default()
    };
    props.props.style.line_height = Some(NonNegative::new(20.0)?);
    window.commit(input_in(row(0), props))?;
    let placed = input_geometry(&mut window);
    let content = placed.1.ok_or("input not recorded")?;
    assert!(
        !placed.2.is_empty(),
        "the input answers input-method queries"
    );
    // Below the input, inside row 0; the end stays out of the auto-scroll bands.
    let start = window.list(70.0)?;
    window.press(start);
    window.drag(start + point(px(0.0), px(4.0)));
    let end = window.list(40.0)? + point(px(60.0), px(0.0));
    window.drag(end);
    assert!(previews(&window.quads()));
    let rows = preview_rows(&mut window);
    let texts: Vec<_> = rows.iter().map(|(text, _, _)| text.to_string()).collect();
    assert_eq!(texts, ["first", "second", "third"], "{rows:?}");
    // The preview's 0.75 over the unset value's label ink (v51).
    let ink = crate::selection_colors::TextInks::LIGHT.label.opacity(0.75);
    for (row, (_, origin, color)) in rows.iter().enumerate() {
        #[allow(clippy::cast_precision_loss)] // Three rows.
        let below = px(20.0 * row as f32);
        assert_eq!(
            *origin,
            content.origin + (end - start) + point(px(0.0), below),
            "row {row}"
        );
        assert_eq!(*color, ink, "row {row}");
    }
    assert_eq!(input_geometry(&mut window), placed);
    window.release(end);
    assert!(preview_rows(&mut window).is_empty());
    assert_eq!(input_geometry(&mut window), placed);
    Ok(())
}

/// The alpha of the quad the latest frame filled `bounds` with in the row's hue.
fn row_alpha(window: &mut Window, bounds: Bounds<Pixels>) -> Option<f32> {
    let fill = crate::style::color(FILL);
    window
        .quads()
        .into_iter()
        .filter(|(painted, _)| *painted == bounds)
        .find_map(|(_, painted)| {
            painted.filter(|color| (color.h, color.s, color.l) == (fill.h, fill.s, fill.l))
        })
        .map(|color| color.a)
}

#[test]
fn the_in_place_dim_multiplies_onto_an_animated_opacity() -> TestResult {
    let transition = |opacity: f64| -> Result<Style, Box<dyn Error>> {
        Ok(Style {
            background: Some(FILL),
            opacity: Some(tansy_core::Opacity::new(opacity)?),
            transition_duration: Some(tansy_core::TransitionDuration::new(1000.0)?),
            transition_easing: Some(tansy_core::TransitionEasing::Linear),
            ..Style::default()
        })
    };
    let mut window = Window::open(page(
        config(false, fixed(20.0)?),
        5,
        false,
        &transition(1.0)?,
    )?)?;
    let source = painted(&mut window.cx, &window.view, id(row(1))).ok_or("row not painted")?;
    let start = window.list(30.0)?;
    window.press(start);
    window.drag(start + point(px(0.0), px(4.0)));
    let end = window.list(50.0)? + point(px(60.0), px(0.0));
    window.drag(end);
    let close = |alpha: Option<f32>, expected: f32| {
        alpha.is_some_and(|alpha| (alpha - expected).abs() < 1e-4)
    };
    assert!(close(row_alpha(&mut window, source), 0.4));
    // Fade the dragged row to half opacity over a second, and look halfway through.
    window.commit(vec![patch(
        row(1),
        PropsPatch {
            style: Patch::Set(transition(0.5)?.into()),
            ..PropsPatch::default()
        },
    )])?;
    window
        .cx
        .background_executor
        .advance_clock(std::time::Duration::from_millis(500));
    window.cx.update(gpui::Window::simulate_next_frame);
    assert_eq!(window.probe().map(|(dragging, _)| dragging), Some(true));
    // The animation shows 0.75; in place the dim makes it 0.4 of that, and the
    // preview 0.75 of it.
    let in_place = row_alpha(&mut window, source);
    assert!(close(in_place, 0.4 * 0.75), "{in_place:?}");
    let preview = row_alpha(
        &mut window,
        Bounds {
            origin: source.origin + (end - start),
            size: source.size,
        },
    );
    assert!(close(preview, 0.75 * 0.75), "{preview:?}");
    // The tween kept its undimmed target: after the drop the row shows it undimmed.
    window.release(end);
    let after = row_alpha(&mut window, source);
    assert!(close(after, 0.75), "{after:?}");
    window
        .cx
        .background_executor
        .advance_clock(std::time::Duration::from_millis(500));
    window.cx.update(gpui::Window::simulate_next_frame);
    let settled = row_alpha(&mut window, source);
    assert!(close(settled, 0.5), "{settled:?}");
    Ok(())
}

#[test]
fn held_reorder_keeps_first_refusal_over_outline_disclosure() -> TestResult {
    use tansy_core::{SelectionConfig, SelectionHighlight, SelectionMode, SelectionRange};
    let outline = 100_000;
    let mut outline_config = config(true, fixed(20.0)?);
    outline_config.outline = true;
    outline_config.reorder = false;
    outline_config.selection = Some(SelectionConfig {
        mode: SelectionMode::Single,
        allow_empty: true,
        highlight: SelectionHighlight::Native,
    });
    let mut ops = page(config(false, fixed(20.0)?), 3, false, &Style::default())?;
    ops.extend([
        view(
            outline,
            Props {
                focusable: true,
                list: Some(Box::new(outline_config)),
                ..Props::default()
            },
        ),
        append(0, outline),
        Op::ListRows(Box::new(ListRowsRequest::new(
            id(outline),
            1,
            1,
            Box::default(),
            vec![tansy_core::ListSplice {
                at: 0,
                remove: 0,
                insert: 1,
            }]
            .into(),
        )?)),
    ]);
    let mut window = Window::open(ops)?;
    let start = window.list(5.0)?;
    window.press(start);
    assert!(window.read(|surface| surface.renderer.reorder_probe().is_some()));
    window.cx.update(|_, cx| {
        window.view.update(cx, |surface, _| {
            assert_eq!(
                surface.tree.select_rows(
                    id(outline),
                    vec![SelectionRange { start: 0, count: 1 }].into(),
                    Some(0),
                    Some(0)
                ),
                Ok(true)
            );
            surface.renderer.budget_focus(&surface.tree, id(outline));
        });
    });
    window.take();
    window.key("right", true);
    assert!(
        !window
            .take()
            .iter()
            .any(|event| matches!(event.kind, EventKind::Disclosure(_)))
    );
    Ok(())
}

#[test]
fn command_period_during_reorder_never_requests_layer_close() -> TestResult {
    escape_in_modal(true, true)?;
    escape_in_modal(false, true)
}
