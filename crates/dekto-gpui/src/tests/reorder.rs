//! Reordering list rows by pointer through the production element: arming on a press
//! in a reorderable row, the 4-point threshold, the insertion gap over fixed,
//! estimated and windowed rows (hidden rows and unmounted placeholders included), the
//! `reorder` event and its `to` convention, every cancel, the `drag` pin of range
//! requests and the frame a drag paints.
use super::support::ranges;
use super::support::{TestWindow, logical, test_window_harness};
use super::{fixtures::*, *};
use crate::retained::ReorderProbe;
use dekto_core::{
    Color, EstimatedItemExtent, ItemExtent, Layer, ListAxis, ListConfig, ListExtent, ListRowKind,
    ListRowMetadata, ListRowsRequest, ListRun, ListSplice, ModalLayer, Patch, PopoverAlign,
    PopoverAnchor, PopoverInitialFocus, PopoverLayer, PopoverNavigation, PopoverSide, PropsPatch,
    Reorder, ReorderInput,
};
use gpui::{Hsla, Pixels, Point, ScrollDelta, ScrollEvent};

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
        row_metadata: dekto_core::ListMetadata::default(),
        windowed,
        axis: ListAxis::Vertical,
        extent,
        overscan: None,
        stick_to_end: false,
    }
}

fn fixed(extent: f64) -> Result<ListExtent, Box<dyn Error>> {
    Ok(ListExtent::Fixed(ItemExtent::new(extent)?))
}

/// A row: filled, pressable when `press`, focusable so Tab can leave it.
fn row_props(press: bool, style: &Style) -> Props {
    Props {
        press,
        focusable: true.into(),
        style: Style {
            background: Some(FILL.into()),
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
                focusable: true.into(),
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

struct Window {
    base: TestWindow,
}

test_window_harness!(Window);

impl Window {
    fn open(ops: Vec<Op>) -> Result<Self, Box<dyn Error>> {
        Ok(Self {
            base: TestWindow::committed(ops)?,
        })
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

    /// The window point `y` points down the list's box, 50 points in.
    fn list(&mut self, y: f32) -> Result<Point<Pixels>, Box<dyn Error>> {
        let bounds = self.painted(LIST).ok_or("list not painted")?;
        Ok(bounds.origin + point(px(50.0), px(y)))
    }

    /// Presses at list point `from`, drags 4 points down and on to `to`, releases
    /// there, and returns what the gesture posted.
    fn gesture(&mut self, from: f32, to: f32) -> Result<Vec<Event>, Box<dyn Error>> {
        self.take_events();
        let start = self.list(from)?;
        self.press(start);
        self.drag(start + point(px(0.0), px(4.0)));
        let end = self.list(to)?;
        self.drag(end);
        self.release(end);
        Ok(self.take_events())
    }

    /// One key down or up through the renderer's key path, posting the focus events it
    /// causes. Unlike [`TestWindow::key`] it bypasses GPUI's key dispatch.
    fn key(&mut self, name: &str, down: bool) {
        self.base.cx.update(|_, cx| {
            self.base.entity.update(cx, |surface, cx| {
                surface.lease(cx, |renderer, core, _| {
                    renderer.key(
                        &mut core.tree,
                        name,
                        dekto_core::Modifiers::default(),
                        down,
                        false,
                    )
                });
                let events = surface.renderer.focus_events();
                for event in events {
                    (surface.core.read(cx).event)(event);
                }
                cx.notify();
            });
        });
    }

    /// `None` without a session; else whether it drags and the rows around its gap.
    fn probe(&mut self) -> Option<ReorderProbe> {
        self.read(|surface| surface.renderer.reorder_probe())
    }

    /// Every quad of the latest frame with its solid fill, in logical points.
    fn quads(&mut self) -> Vec<(Bounds<Pixels>, Option<Hsla>)> {
        self.cx.update(|window, _| {
            let scale = window.scale_factor();
            window
                .painted_quads()
                .into_iter()
                .map(|quad| (logical(quad.bounds, scale), quad.background.as_solid()))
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
    assert_eq!(window.probe(), Some(ReorderProbe::ARMED), "the press arms");
    assert_eq!(window.pressed().last(), Some(&id(row(1))));
    // 3.9 points diagonally: under the 4-point threshold.
    let near = start + point(px(2.4), px(3.0));
    window.drag(near);
    assert_eq!(window.probe(), Some(ReorderProbe::ARMED));
    assert_eq!(window.pressed().last(), Some(&id(row(1))));
    window.release(near);
    let events = window.take_events();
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
    assert_eq!(window.probe(), Some(ReorderProbe::drag(Some(1), Some(2))));
    assert!(window.pressed().is_empty(), "the drag ended the press");
    // Dropped where it started: the order is unchanged, so nothing is posted.
    window.release(start);
    let events = window.take_events();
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
    window.take_events();
    let start = window.list(30.0)?;
    window.press(start);
    window.drag(start + point(px(0.0), px(4.0)));
    let beside = start + point(px(300.0), px(40.0));
    window.drag(beside);
    let probe = window.probe().ok_or("a running drag")?;
    assert!(probe.dragging && probe.gap.is_none(), "{probe:?}");
    window.release(beside);
    assert!(reorders(&window.take_events()).is_empty());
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
    list.row_metadata = dekto_core::ListMetadata::new(&[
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
            kind: Kind::TextInput(Box::new(dekto_core::TextInputProps {
                props: Props {
                    focusable: true.into(),
                    ..styled(sized(100.0, 20.0))
                },
                ..dekto_core::TextInputProps::default()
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
        Some(ReorderProbe::drag(Some(4), None)),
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
    let events = window.take_events();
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
    assert_eq!(window.probe().map(|probe| probe.dragging), Some(dragging));
    window.take_events();
    if command {
        window.base.cx.update(|_, cx| {
            window.base.entity.update(cx, |surface, cx| {
                for down in [true, false] {
                    surface.lease(cx, |renderer, core, _| {
                        renderer.key(
                            &mut core.tree,
                            ".",
                            dekto_core::Modifiers {
                                platform: true,
                                ..dekto_core::Modifiers::default()
                            },
                            down,
                            false,
                        )
                    });
                }
                for event in surface.renderer.focus_events() {
                    (surface.core.read(cx).event)(event);
                }
            });
        });
        assert!(window.probe().is_some());
    } else {
        window.key("escape", true);
        window.key("escape", false);
        assert_eq!(window.probe(), None);
    }
    let events = window.take_events();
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
                .take_events()
                .iter()
                .any(|event| event.kind == EventKind::RequestClose)
        );
    }
    // With no drag, Escape asks the modal to close again.
    window.key("escape", true);
    assert!(
        window
            .take_events()
            .iter()
            .any(|event| event.node == id(OUTER_LAYER) && event.kind == EventKind::RequestClose)
    );
    let end = window.list(95.0)?;
    window.drag(end);
    window.release(end);
    assert!(reorders(&window.take_events()).is_empty());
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
    assert_eq!(reorders(&window.take_events()), [moved(row(1), 2, 4)]);
    Ok(())
}

#[test]
fn a_drag_dims_its_source_and_marks_the_gap() -> TestResult {
    let mut window = Window::fixed(5, false)?;
    let list =
        painted(&mut window.base.cx, &window.base.entity, id(LIST)).ok_or("list not painted")?;
    let source =
        painted(&mut window.base.cx, &window.base.entity, id(row(1))).ok_or("row not painted")?;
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
        // One-point rows in a 200-point viewport fill the 512-row request cap, so a range
        // scrolled downward starts half a viewport before the viewport's first row.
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
        let list = painted(&mut window.base.cx, &window.base.entity, id(LIST))
            .ok_or("list not painted")?;
        let start = list.origin + point(px(50.0), px(5.5));
        window.press(start);
        if drag {
            window.drag(start + point(px(0.0), px(4.0)));
            assert_eq!(window.probe().map(|probe| probe.dragging), Some(true));
        }
        window.take_events();
        // Less travel than a viewport, and row 5 leaves the range.
        wheel(&mut window, start, 150.0);
        let posted = ranges(&window.take_events());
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
    window.take_events();
    option_arrow(&mut window, "down");
    let events = window.take_events();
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
    let bounds = painted(&mut window.base.cx, &window.base.entity, id(row(4)))
        .ok_or("moved focus row not painted")?;
    let list =
        painted(&mut window.base.cx, &window.base.entity, id(LIST)).ok_or("list not painted")?;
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
    let bounds = painted(&mut window.base.cx, &window.base.entity, id(row(4)));
    assert!(bounds.is_none_or(|bounds| bounds.bottom() > list.bottom()));
    // An armed pointer gesture reserves reorder input until released.
    let at = window.list(30.0)?;
    window.press(at);
    window.take_events();
    option_arrow(&mut window, "down");
    assert!(reorders(&window.take_events()).is_empty());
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

#[test]
fn review_escape_cancels_an_armed_reorder() -> TestResult {
    let mut window = Window::fixed(5, true)?;
    let start = window.list(30.0)?;
    window.press(start);
    assert_eq!(window.probe(), Some(ReorderProbe::ARMED));
    window.key("escape", true);
    window.key("escape", false);
    let end = window.list(95.0)?;
    window.drag(end);
    window.release(end);
    let events = window.take_events();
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
    assert_eq!(window.probe(), Some(ReorderProbe::drag(Some(2), Some(3))));
    window.commit(vec![patch(
        SPACER,
        PropsPatch {
            style: Patch::Set(sized(200.0, 120.0).into()),
            ..PropsPatch::default()
        },
    )])?;
    let relocated =
        painted(&mut window.base.cx, &window.base.entity, id(LIST)).ok_or("list not painted")?;
    assert_eq!(
        relocated.origin.y,
        start.y + px(15.0),
        "the new list placement is already painted"
    );
    assert_eq!(
        window.probe(),
        Some(ReorderProbe::drag(Some(1), Some(2))),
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
    let events = window.take_events();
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

#[test]
fn held_reorder_keeps_first_refusal_over_outline_disclosure() -> TestResult {
    use dekto_core::{SelectionConfig, SelectionHighlight, SelectionMode, SelectionRange};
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
                focusable: true.into(),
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
            vec![dekto_core::ListSplice {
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
    window.base.cx.update(|_, cx| {
        window.base.entity.update(cx, |surface, cx| {
            assert_eq!(
                surface.core.update(cx, |core, _| core.tree.select_rows(
                    id(outline),
                    vec![SelectionRange { start: 0, count: 1 }].into(),
                    Some(0),
                    Some(0)
                )),
                Ok(true)
            );
            surface.renderer.budget_focus(surface.tree(cx), id(outline));
        });
    });
    window.take_events();
    window.key("right", true);
    assert!(
        !window
            .take_events()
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

mod keyboard_selection;

mod pointer_selection;

mod preview;
