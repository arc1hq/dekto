//! Fixed sticky presentation through the production headless surface.
use crate::application::Surface;
use crate::tests::OpenActive;
use gpui::{Bounds, Modifiers, MouseButton, TestAppContext, point, px};
use std::{cell::RefCell, error::Error, rc::Rc};
use tansy_core::{
    Batch, Event, EventKind, Kind, Length, NodeId, NonNegative, Op, Props, Style, Tree,
};

type TestResult = Result<(), Box<dyn Error>>;

fn id(value: u64) -> NodeId {
    NodeId::new(value).unwrap_or_else(|error| unreachable!("test ID: {error}"))
}

fn points(value: f64) -> Length {
    Length::Points(
        NonNegative::new(value).unwrap_or_else(|error| unreachable!("test length: {error}")),
    )
}

fn view(value: u64, props: Props) -> Op {
    Op::Create {
        id: id(value),
        kind: Kind::View(props),
    }
}

fn append(parent: u64, child: u64) -> Op {
    Op::Append {
        parent: id(parent),
        child: id(child),
    }
}

fn surface(
    event: Rc<dyn Fn(Event)>,
    window: &mut gpui::Window,
    cx: &mut gpui::Context<Surface>,
) -> Surface {
    let mut tree = Tree::default();
    tree.add_root(id(0))
        .unwrap_or_else(|error| unreachable!("test root: {error}"));
    Surface::new(
        tree,
        id(0),
        crate::Options::default().background,
        event,
        window,
        cx,
    )
}

fn commit(
    cx: &mut gpui::VisualTestContext,
    entity: &gpui::Entity<Surface>,
    ops: Vec<Op>,
) -> Result<(), tansy_core::ApplyError> {
    cx.update(|_, cx| {
        entity.update(cx, |surface, cx| {
            surface.apply(
                Batch {
                    version: tansy_core::PROTOCOL_VERSION,
                    ops,
                },
                cx,
            )
        })
    })
}

fn painted(
    cx: &mut gpui::VisualTestContext,
    entity: &gpui::Entity<Surface>,
    node: NodeId,
) -> Option<Bounds<gpui::Pixels>> {
    cx.update(|_, cx| entity.read(cx).renderer.painted_bounds(node))
}
use tansy_core::{
    Color, ItemExtent, ListAxis, ListConfig, ListExtent, ListMetadata, ListRowKind,
    ListRowMetadata, ListRowsRequest, ListRun, Overscan,
};

const LIST: u64 = 65_536;
const FIRST: u64 = 65_537;

fn rows(
    axis: ListAxis,
    handlers: bool,
    windowed: bool,
    metadata: bool,
) -> Result<Vec<Op>, Box<dyn Error>> {
    let mut ops = vec![
        view(
            LIST,
            Props {
                list: Some(Box::new(ListConfig {
                    outline: false,
                    reorder: false,
                    selection: None,
                    axis,
                    extent: ListExtent::Fixed(ItemExtent::new(20.0)?),
                    overscan: Some(Overscan::new(0.0)?),
                    windowed,
                    row_metadata: if metadata {
                        ListMetadata::new(&[
                            ListRowMetadata::new(0, ListRowKind::Header, true)?,
                            ListRowMetadata::new(5, ListRowKind::Header, true)?,
                        ])?
                    } else {
                        ListMetadata::default()
                    },
                })),
                style: Style {
                    width: Some(points(100.0)),
                    height: Some(points(60.0)),
                    background: Some(Color::from([0, 0, 255, 255])),
                    ..Style::default()
                }
                .into(),
                ..Props::default()
            },
        ),
        append(0, LIST),
    ];
    for row in u64::from(windowed)..20 {
        ops.extend([
            view(
                FIRST + row,
                Props {
                    press: row != 0 || handlers,
                    style: Style {
                        background: Some(Color::from(if row == 0 {
                            [255, 0, 0, 255]
                        } else {
                            [0, 255, 0, 255]
                        })),
                        ..Style::default()
                    }
                    .into(),
                    ..Props::default()
                },
            ),
            append(LIST, FIRST + row),
        ]);
    }
    if windowed {
        ops.push(Op::ListRows(Box::new(ListRowsRequest::new(
            id(LIST),
            1,
            20,
            Box::new([ListRun {
                start: 1,
                count: 19,
            }]),
            Box::new([tansy_core::ListSplice {
                at: 0,
                remove: 0,
                insert: 20,
            }]),
        )?)));
    }
    Ok(ops)
}

fn wheel(cx: &mut gpui::VisualTestContext, distance: f32, horizontal: bool) {
    cx.simulate_event(gpui::ScrollEvent {
        position: point(px(10.0), px(10.0)),
        delta: gpui::ScrollDelta::Pixels(if horizontal {
            point(px(-distance), px(0.0))
        } else {
            point(px(0.0), px(-distance))
        }),
        ..Default::default()
    });
}

fn click(cx: &mut gpui::VisualTestContext) {
    let position = point(px(10.0), px(10.0));
    cx.simulate_mouse_down(position, MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_up(position, MouseButton::Left, Modifiers::default());
}

fn red_quads(cx: &mut gpui::VisualTestContext) -> Vec<String> {
    cx.update(|window, _| window.painted_quads())
        .iter()
        .filter(|quad| quad.background == gpui::Hsla::from(gpui::rgb(0x00ff_0000)).into())
        .map(|quad| format!("{:?}", quad.bounds))
        .collect()
}

#[test]
fn pinned_once_pushed_and_scaled_both_axes() -> TestResult {
    for horizontal in [false, true] {
        for scale in [1.0, 2.0] {
            let mut app = TestAppContext::single();
            let (entity, cx) =
                app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
            cx.update(|window, _| window.set_scale_factor(scale));
            commit(
                cx,
                &entity,
                rows(
                    if horizontal {
                        ListAxis::Horizontal
                    } else {
                        ListAxis::Vertical
                    },
                    true,
                    false,
                    true,
                )?,
            )?;
            assert_eq!(red_quads(cx).len(), 1, "natural header paints once");
            wheel(cx, 40.0, horizontal);
            let bounds = painted(cx, &entity, id(FIRST)).ok_or("pin missing")?;
            assert_eq!(
                if horizontal {
                    bounds.left()
                } else {
                    bounds.top()
                },
                px(0.0)
            );
            assert_eq!(red_quads(cx).len(), 1);
            wheel(cx, 50.0, horizontal);
            let bounds = painted(cx, &entity, id(FIRST)).ok_or("pushed pin missing")?;
            assert_eq!(
                if horizontal {
                    bounds.left()
                } else {
                    bounds.top()
                },
                px(-10.0)
            );
            assert_eq!(red_quads(cx).len(), 1);
        }
    }
    Ok(())
}

#[test]
fn pin_occludes_rows_and_preserves_wheel_and_press_identity() -> TestResult {
    for handlers in [false, true] {
        let events = Rc::new(RefCell::new(Vec::new()));
        let sink = Rc::clone(&events);
        let mut app = TestAppContext::single();
        let (entity, cx) = app.add_active_window_view(|window, cx| {
            surface(
                Rc::new(move |event| sink.borrow_mut().push(event)),
                window,
                cx,
            )
        });
        commit(
            cx,
            &entity,
            rows(ListAxis::Vertical, handlers, false, true)?,
        )?;
        wheel(cx, 40.0, false);
        click(cx);
        let presses: Vec<_> = events
            .borrow()
            .iter()
            .filter(|event| event.kind == EventKind::Press)
            .map(|event| event.node)
            .collect();
        assert_eq!(
            presses,
            if handlers {
                vec![id(FIRST)]
            } else {
                Vec::new()
            }
        );
        wheel(cx, 10.0, false);
        assert_eq!(
            painted(cx, &entity, id(FIRST + 3))
                .ok_or("row missing")?
                .top(),
            px(10.0)
        );
        events.borrow_mut().clear();
        cx.simulate_mouse_down(
            point(px(10.0), px(30.0)),
            MouseButton::Left,
            Modifiers::default(),
        );
        wheel(cx, 20.0, false);
        cx.simulate_mouse_up(
            point(px(10.0), px(10.0)),
            MouseButton::Left,
            Modifiers::default(),
        );
        assert!(
            events
                .borrow()
                .iter()
                .all(|event| event.kind != EventKind::Press)
        );
    }
    Ok(())
}

#[test]
fn unmounted_header_is_inert_list_background_placeholder() -> TestResult {
    let mut app = TestAppContext::single();
    let (entity, cx) =
        app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    commit(cx, &entity, rows(ListAxis::Vertical, false, true, true)?)?;
    wheel(cx, 40.0, false);
    assert!(painted(cx, &entity, id(FIRST)).is_none());
    let blue = cx
        .update(|window, _| window.painted_quads())
        .iter()
        .filter(|quad| quad.background == gpui::Hsla::from(gpui::rgb(0x0000_00ff)).into())
        .count();
    assert_eq!(blue, 2, "list background and occupied placeholder");
    assert_eq!(
        cx.update(|_, cx| entity.update(cx, |surface, _| surface
            .renderer
            .hits
            .press(point(px(10.0), px(10.0))))),
        None
    );
    Ok(())
}

#[test]
fn nested_list_clip_contains_overlay_and_its_hits() -> TestResult {
    let mut app = TestAppContext::single();
    let (entity, cx) =
        app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    let mut ops = rows(ListAxis::Vertical, true, false, true)?;
    ops.retain(
        |op| !matches!(op, Op::Append { parent, child } if *parent == id(0) && *child == id(LIST)),
    );
    ops.extend([
        view(
            300_000,
            Props {
                list: Some(Box::new(ListConfig {
                    outline: false,
                    axis: ListAxis::Vertical,
                    extent: ListExtent::Fixed(ItemExtent::new(40.0)?),
                    overscan: Some(Overscan::new(0.0)?),
                    reorder: false,
                    selection: None,
                    windowed: false,
                    row_metadata: ListMetadata::default(),
                })),
                style: Style {
                    width: Some(points(40.0)),
                    height: Some(points(40.0)),
                    overflow: Some(tansy_core::Overflow::Hidden),
                    ..Style::default()
                }
                .into(),
                ..Props::default()
            },
        ),
        append(0, 300_000),
        append(300_000, LIST),
    ]);
    commit(cx, &entity, ops)?;
    wheel(cx, 40.0, false);
    let scale = cx.update(|window, _| window.scale_factor());
    let quads = cx.update(|window, _| window.painted_quads());
    let red = quads
        .iter()
        .find(|quad| quad.background == gpui::Hsla::from(gpui::rgb(0x00ff_0000)).into())
        .ok_or("red pin missing")?;
    assert_eq!(red.content_mask.bounds.size.width, px(40.0).scale(scale));
    let outside = cx.update(|_, cx| {
        entity.update(cx, |surface, _| {
            surface.renderer.hits.press(point(px(50.0), px(10.0)))
        })
    });
    assert_eq!(outside, None);
    Ok(())
}

#[test]
fn input_descendant_uses_the_pinned_frame_for_caret_and_ime() -> TestResult {
    for scale in [1.0, 2.0] {
        let mut app = TestAppContext::single();
        let (entity, cx) =
            app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
        cx.update(|window, _| window.set_scale_factor(scale));
        let mut ops = rows(ListAxis::Vertical, true, false, true)?;
        let mut input = tansy_core::TextInputProps {
            default_value: "header".into(),
            ..tansy_core::TextInputProps::default()
        };
        *input.props.style = Style {
            width: Some(points(80.0)),
            height: Some(points(20.0)),
            ..Style::default()
        };
        ops.extend([
            Op::Create {
                id: id(300_000),
                kind: Kind::TextInput(Box::new(input)),
            },
            append(FIRST, 300_000),
        ]);
        commit(cx, &entity, ops)?;
        wheel(cx, 40.0, false);
        click(cx);
        let frame = cx
            .update(|_, cx| entity.read(cx).renderer.painted_input(id(300_000)))
            .ok_or("input not realized in header")?;
        assert!(frame.origin.y >= px(0.0));
        assert_eq!(frame.clip.top(), px(0.0));
        let caret = frame.caret.ok_or("input did not gain focus")?;
        let reported = cx.update(|_, cx| {
            let surface = entity.read(cx);
            surface
                .renderer
                .input_caret_bounds(&surface.tree, id(300_000))
        });
        assert_eq!(reported, Some(caret));
        let ime = cx.update(|window, cx| {
            entity.update(cx, |surface, _| {
                let offset = tansy_core::editing::Utf16Offset(0);
                surface.renderer.input_ime_bounds(
                    &surface.tree,
                    id(300_000),
                    offset..offset,
                    window.text_system(),
                    false,
                )
            })
        });
        assert_eq!(ime.len(), 1);
        assert!(
            ime.iter()
                .all(|bounds| bounds.top() >= px(0.0) && bounds.bottom() <= px(20.0))
        );
    }
    Ok(())
}

#[test]
fn plain_list_scene_is_identical_with_inactive_metadata() -> TestResult {
    let mut app = TestAppContext::single();
    let (entity, cx) =
        app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    let ops = rows(ListAxis::Vertical, false, false, false)?;
    let mut config = ops
        .iter()
        .find_map(|op| match op {
            Op::Create {
                kind: Kind::View(props),
                ..
            } => props.list.clone(),
            _ => None,
        })
        .ok_or("list config missing")?;
    commit(cx, &entity, ops)?;
    wheel(cx, 40.0, false);
    let before = cx.update(|window, _| format!("{:?}", window.painted_quads()));
    config.row_metadata =
        ListMetadata::new(&[ListRowMetadata::new(0, ListRowKind::Header, false)?])?;
    commit(
        cx,
        &entity,
        vec![Op::Patch {
            id: id(LIST),
            props: tansy_core::PropsPatch {
                list: Some(Box::new(tansy_core::Patch::Set(*config))),
                ..tansy_core::PropsPatch::default()
            },
        }],
    )?;
    assert_eq!(
        before,
        cx.update(|window, _| format!("{:?}", window.painted_quads()))
    );
    Ok(())
}

#[test]
fn wheel_over_pin_ignores_nested_scroller_in_underlying_row() -> TestResult {
    let mut app = TestAppContext::single();
    let (entity, cx) =
        app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    let mut ops = rows(ListAxis::Vertical, true, false, true)?;
    ops.extend([
        view(
            300_000,
            Props {
                list: Some(Box::new(ListConfig {
                    outline: false,
                    axis: ListAxis::Vertical,
                    extent: ListExtent::Fixed(ItemExtent::new(20.0)?),
                    overscan: Some(Overscan::new(0.0)?),
                    reorder: false,
                    selection: None,
                    windowed: false,
                    row_metadata: ListMetadata::default(),
                })),
                style: Style {
                    width: Some(points(100.0)),
                    height: Some(points(20.0)),
                    ..Style::default()
                }
                .into(),
                ..Props::default()
            },
        ),
        append(FIRST + 2, 300_000),
    ]);
    for row in 0..10 {
        ops.extend([
            view(300_001 + row, Props::default()),
            append(300_000, 300_001 + row),
        ]);
    }
    commit(cx, &entity, ops)?;
    wheel(cx, 40.0, false);
    wheel(cx, 10.0, false);
    assert_eq!(
        painted(cx, &entity, id(FIRST + 3))
            .ok_or("row missing")?
            .top(),
        px(10.0)
    );
    Ok(())
}

#[test]
fn modal_stays_above_sticky_paint_and_hits() -> TestResult {
    let mut app = TestAppContext::single();
    let (entity, cx) =
        app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    commit(cx, &entity, rows(ListAxis::Vertical, true, false, true)?)?;
    wheel(cx, 40.0, false);
    commit(
        cx,
        &entity,
        vec![
            view(
                300_000,
                Props {
                    view: tansy_core::Layer::Modal(tansy_core::ModalLayer {
                        open: true,
                        ..tansy_core::ModalLayer::default()
                    })
                    .into(),
                    press: true,
                    style: Style {
                        background: Some(Color::from([255, 255, 0, 255])),
                        ..Style::default()
                    }
                    .into(),
                    ..Props::default()
                },
            ),
            append(0, 300_000),
        ],
    )?;
    let hit = cx.update(|_, cx| {
        entity.update(cx, |surface, _| {
            surface.renderer.hits.press(point(px(10.0), px(10.0)))
        })
    });
    assert_eq!(hit, Some(id(300_000)));
    let quads = cx.update(|window, _| window.painted_quads());
    let red = quads
        .iter()
        .position(|quad| quad.background == gpui::Hsla::from(gpui::rgb(0x00ff_0000)).into())
        .ok_or("pin absent")?;
    let yellow = quads
        .iter()
        .position(|quad| quad.background == gpui::Hsla::from(gpui::rgb(0x00ff_ff00)).into())
        .ok_or("modal absent")?;
    assert!(red < yellow);
    Ok(())
}

/// A List of 20-point rows inside a centred sheet: rows and a pinned header paint and
/// take presses at the placed position, and the wheel there scrolls the list.
#[test]
// The placed origin is a whole device pixel, so equality is exact.
#[allow(clippy::float_cmp)]
fn list_and_sticky_header_inside_a_sheet_paint_and_hit_at_the_placed_position() -> TestResult {
    const SHEET: u64 = 500_000;
    for metadata in [false, true] {
        let mut app = TestAppContext::single();
        let (entity, cx) =
            app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
        let mut ops = rows(ListAxis::Vertical, true, false, metadata)?;
        ops.retain(|op| !matches!(op, Op::Append { parent, child } if *parent == id(0) && *child == id(LIST)));
        ops.extend([
            view(
                SHEET,
                Props {
                    view: tansy_core::Layer::Sheet(tansy_core::SheetLayer { open: true }).into(),
                    ..Props::default()
                },
            ),
            append(0, SHEET),
            append(SHEET, LIST),
        ]);
        commit(cx, &entity, ops)?;
        cx.background_executor
            .advance_clock(std::time::Duration::from_millis(250));
        cx.update(|window, _| window.refresh());
        let (viewport, scale) =
            cx.update(|window, _| (window.viewport_size(), window.scale_factor()));
        let list = painted(cx, &entity, id(LIST)).ok_or("list not painted")?;
        let centred = |window: gpui::Pixels, extent: f32| {
            ((f32::from(window) * scale - extent * scale) / 2.0).round() / scale
        };
        assert_eq!(f32::from(list.origin.x), centred(viewport.width, 100.0));
        assert_eq!(f32::from(list.origin.y), centred(viewport.height, 60.0));
        assert_eq!(painted(cx, &entity, id(SHEET)), Some(list));
        // The second row paints one row below the placed top and takes the press there.
        let second = painted(cx, &entity, id(FIRST + 1)).ok_or("row not painted")?;
        assert_eq!(
            second.origin,
            point(list.origin.x, list.origin.y + px(20.0))
        );
        let inside = point(list.origin.x + px(10.0), list.origin.y + px(30.0));
        assert_eq!(press_target(cx, &entity, inside), Some(id(FIRST + 1)));
        cx.simulate_event(gpui::ScrollEvent {
            position: point(list.origin.x + px(10.0), list.origin.y + px(10.0)),
            delta: gpui::ScrollDelta::Pixels(point(px(0.0), px(-40.0))),
            ..Default::default()
        });
        let top = point(list.origin.x + px(10.0), list.origin.y + px(5.0));
        if metadata {
            // Pinned at the placed list's top, above the rows scrolled under it.
            let header = painted(cx, &entity, id(FIRST)).ok_or("header not painted")?;
            assert_eq!(header.origin, list.origin);
            assert_eq!(press_target(cx, &entity, top), Some(id(FIRST)));
        } else {
            let third = painted(cx, &entity, id(FIRST + 2)).ok_or("row not painted")?;
            assert_eq!(third.origin, list.origin);
            assert_eq!(press_target(cx, &entity, top), Some(id(FIRST + 2)));
        }
    }
    Ok(())
}

#[test]
fn header_text_and_image_use_the_translated_subtree_once() -> TestResult {
    let mut app = TestAppContext::single();
    let (entity, cx) =
        app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    let mut ops = rows(ListAxis::Vertical, true, false, true)?;
    let absolute = Style {
        position: Some(tansy_core::Position::Absolute),
        width: Some(points(20.0)),
        height: Some(points(20.0)),
        ..Style::default()
    };
    ops.extend([
        Op::Create {
            id: id(300_000),
            kind: Kind::Text(Props {
                style: absolute.clone().into(),
                ..Props::default()
            }),
        },
        Op::Create {
            id: id(300_001),
            kind: Kind::Raw("title".into()),
        },
        append(300_000, 300_001),
        append(FIRST, 300_000),
        Op::Create {
            id: id(300_002),
            kind: Kind::Image(Box::new(tansy_core::ImageProps {
                props: Props {
                    style: Style {
                        background: Some(Color::from([0, 0, 255, 255])),
                        border_color: Some(Color::from([0, 0, 255, 255])),
                        border_width: Some(NonNegative::new(1.0)?),
                        ..absolute
                    }
                    .into(),
                    ..Props::default()
                },
                source: std::sync::Arc::new(tansy_core::ImageRequest {
                    request: tansy_core::ImageRequestId::new(1)?,
                    value: tansy_core::ImageSource::Bundle("unused.png".into()),
                }),
                resize_mode: tansy_core::ResizeMode::Stretch,
                load_start: false,
                load: false,
                error: false,
            })),
        },
        append(FIRST, 300_002),
    ]);
    commit(cx, &entity, ops)?;
    let ready = crate::retained::image::ReadyImage::from_bgra(2, 2, vec![255; 16])?;
    cx.update(|_, cx| {
        entity.update(cx, |surface, cx| {
            assert!(surface.renderer.set_ready_image(id(300_002), ready));
            cx.notify();
        });
    });
    wheel(cx, 40.0, false);
    assert_eq!(
        painted(cx, &entity, id(300_000))
            .ok_or("title absent")?
            .top(),
        px(0.0)
    );
    assert_eq!(
        painted(cx, &entity, id(300_002))
            .ok_or("image absent")?
            .top(),
        px(0.0)
    );
    assert!(cx.update(|_, cx| {
        entity
            .read(cx)
            .renderer
            .image_between_quad_runs(id(300_002))
    }));
    assert_eq!(
        cx.update(|window, _| window.rendered_scene().polychrome_sprites.len()),
        1
    );
    Ok(())
}

#[test]
fn stationary_hover_moves_from_row_to_pin_after_scroll() -> TestResult {
    let mut app = TestAppContext::single();
    let (entity, cx) =
        app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    let mut ops = rows(ListAxis::Vertical, true, false, true)?;
    for op in &mut ops {
        if let Op::Create {
            kind: Kind::View(props),
            ..
        } = op
            && let Some(config) = props.list.as_mut()
        {
            config.row_metadata =
                ListMetadata::new(&[ListRowMetadata::new(3, ListRowKind::Header, true)?])?;
        }
    }
    commit(cx, &entity, ops)?;
    cx.simulate_mouse_move(point(px(10.0), px(10.0)), None, Modifiers::default());
    assert_eq!(
        cx.update(|_, cx| entity.read(cx).renderer.hovered()).last(),
        Some(&id(FIRST))
    );
    wheel(cx, 80.0, false);
    assert_eq!(
        cx.update(|_, cx| entity.read(cx).renderer.hovered()).last(),
        Some(&id(FIRST + 3))
    );
    Ok(())
}

#[test]
fn sticky_state_keeps_paint_traversal_records_compact() {
    // These are the pre-sticky record sizes: list-only state must not tax every node.
    assert_eq!(size_of::<super::Context>(), 28);
    assert_eq!(size_of::<super::Visit>(), 40);
}

// Measured (estimated-extent) lists take the same overlay path (SEC-7M). Geometry, in
// logical points along the main axis: header 0 spans 0..30, rows 1-4 are 20 each, header
// 5 spans 110..140 and later rows are 20 each, so every expectation is a whole point.
const ESTIMATE: f64 = 20.0;
const MEASURED_COUNT: u32 = 200;
const MEASURED_MOUNTED: u32 = 20;
const PIN_COLOR: u32 = 0x00ff_0000;
const SUCCESSOR_COLOR: u32 = 0x00ff_00ff;
const ROW_COLOR: u32 = 0x0000_ff00;
const LIST_COLOR: u32 = 0x0000_00ff;
const LATE_HEADER: u64 = 300_000;
const NESTED: u64 = 400_000;

fn color(rgb: u32) -> Color {
    let [_, red, green, blue] = rgb.to_be_bytes();
    Color::from([red, green, blue, 255])
}

/// One measured list declaration.
#[derive(Clone, Copy)]
struct Measured {
    axis: ListAxis,
    windowed: bool,
    /// Row 0 is mounted; otherwise a windowed list starts its runs at row 1.
    header: bool,
    /// Header 0 declares a press handler (the occlusion must not depend on it).
    handlers: bool,
    /// Headers 0 and 5 are declared with this sticky flag; `None` declares no metadata.
    sticky: Option<bool>,
}

impl Measured {
    const fn new(horizontal: bool, windowed: bool) -> Self {
        Self {
            axis: if horizontal {
                ListAxis::Horizontal
            } else {
                ListAxis::Vertical
            },
            windowed,
            header: true,
            handlers: true,
            sticky: Some(true),
        }
    }

    fn horizontal(self) -> bool {
        self.axis == ListAxis::Horizontal
    }

    fn config(self) -> Result<ListConfig, Box<dyn Error>> {
        Ok(ListConfig {
            outline: false,
            reorder: false,
            selection: None,
            axis: self.axis,
            extent: ListExtent::Estimated(tansy_core::EstimatedItemExtent::new(ESTIMATE)?),
            overscan: Some(Overscan::new(0.0)?),
            windowed: self.windowed,
            row_metadata: match self.sticky {
                Some(sticky) => ListMetadata::new(&[
                    ListRowMetadata::new(0, ListRowKind::Header, sticky)?,
                    ListRowMetadata::new(5, ListRowKind::Header, sticky)?,
                ])?,
                None => ListMetadata::default(),
            },
        })
    }

    /// Main-axis style for a row of `extent` points; the cross axis stretches.
    fn extent(self, extent: f64) -> Style {
        let length = Some(points(extent));
        Style {
            width: if self.horizontal() { length } else { None },
            height: if self.horizontal() { None } else { length },
            ..Style::default()
        }
    }

    fn row(self, row: u32) -> Op {
        self.row_as(FIRST + u64::from(row), row)
    }

    /// Row `row`'s declaration under node `node`, for late mounts that need a fresh ID.
    fn row_as(self, node: u64, row: u32) -> Op {
        let (extent, rgb) = match row {
            0 => (30.0, PIN_COLOR),
            5 => (30.0, SUCCESSOR_COLOR),
            _ => (20.0, ROW_COLOR),
        };
        view(
            node,
            Props {
                press: row != 0 || self.handlers,
                style: Style {
                    background: Some(color(rgb)),
                    ..self.extent(extent)
                }
                .into(),
                ..Props::default()
            },
        )
    }

    const fn first_mounted(self) -> u32 {
        if self.header { 0 } else { 1 }
    }

    fn runs(self) -> Box<[ListRun]> {
        Box::new([ListRun {
            start: self.first_mounted(),
            count: MEASURED_MOUNTED - self.first_mounted(),
        }])
    }

    fn ops(self) -> Result<Vec<Op>, Box<dyn Error>> {
        let mut ops = vec![
            view(
                LIST,
                Props {
                    list: Some(Box::new(self.config()?)),
                    style: Style {
                        width: Some(points(100.0)),
                        height: Some(points(60.0)),
                        background: Some(color(LIST_COLOR)),
                        ..Style::default()
                    }
                    .into(),
                    ..Props::default()
                },
            ),
            append(0, LIST),
        ];
        for row in self.first_mounted()..MEASURED_MOUNTED {
            ops.extend([self.row(row), append(LIST, FIRST + u64::from(row))]);
        }
        if self.windowed {
            ops.push(Op::ListRows(Box::new(ListRowsRequest::new(
                id(LIST),
                1,
                MEASURED_COUNT,
                self.runs(),
                Box::new([tansy_core::ListSplice {
                    at: 0,
                    remove: 0,
                    insert: MEASURED_COUNT,
                }]),
            )?)));
        }
        Ok(ops)
    }

    /// A window point `main` points along the list axis, 10 points across it.
    fn at(self, main: f32) -> gpui::Point<gpui::Pixels> {
        if self.horizontal() {
            point(px(main), px(10.0))
        } else {
            point(px(10.0), px(main))
        }
    }

    fn main(self, bounds: Bounds<gpui::Pixels>) -> gpui::Pixels {
        if self.horizontal() {
            bounds.left()
        } else {
            bounds.top()
        }
    }

    fn main_size<T: Clone + std::fmt::Debug + Default + PartialEq>(self, bounds: &Bounds<T>) -> T {
        if self.horizontal() {
            bounds.size.width.clone()
        } else {
            bounds.size.height.clone()
        }
    }

    fn wheel(self, cx: &mut gpui::VisualTestContext, distance: f32) {
        // Main 20 is inside the pin, and inside row 2 once the list is scrolled by 40.
        cx.simulate_event(gpui::ScrollEvent {
            position: self.at(20.0),
            delta: gpui::ScrollDelta::Pixels(if self.horizontal() {
                point(px(-distance), px(0.0))
            } else {
                point(px(0.0), px(-distance))
            }),
            ..Default::default()
        });
    }
}

/// Draws frames until no measurement continuation is pending; bounded so a
/// regression that never converges fails instead of hanging.
fn settle(cx: &mut gpui::VisualTestContext, entity: &gpui::Entity<Surface>) -> TestResult {
    for _ in 0..8 {
        if !cx.update(|_, cx| entity.read(cx).renderer.measurement_pending) {
            return Ok(());
        }
        cx.update(|window, _| window.refresh());
    }
    Err("measurement did not converge".into())
}

/// The visible (content-mask clipped) rectangle of every quad painted in `color`.
fn quads(cx: &mut gpui::VisualTestContext, color: u32) -> Vec<Bounds<gpui::ScaledPixels>> {
    cx.update(|window, _| window.painted_quads())
        .iter()
        .filter(|quad| quad.background == gpui::Hsla::from(gpui::rgb(color)).into())
        .map(|quad| quad.bounds.intersect(&quad.content_mask.bounds))
        .collect()
}

/// Mounts `declaration` at `scale`, settles measurement, then runs `test`.
fn with_measured(
    declaration: Measured,
    scale: f32,
    events: &Rc<RefCell<Vec<Event>>>,
    test: impl FnOnce(&mut gpui::VisualTestContext, &gpui::Entity<Surface>) -> TestResult,
) -> TestResult {
    let sink = Rc::clone(events);
    let mut app = TestAppContext::single();
    let (entity, cx) = app.add_active_window_view(|window, cx| {
        surface(
            Rc::new(move |event| sink.borrow_mut().push(event)),
            window,
            cx,
        )
    });
    cx.update(|window, _| window.set_scale_factor(scale));
    commit(cx, &entity, declaration.ops()?)?;
    settle(cx, &entity)?;
    test(cx, &entity)
}

fn axes_and_modes() -> impl Iterator<Item = Measured> {
    [false, true].into_iter().flat_map(|horizontal| {
        [false, true]
            .into_iter()
            .map(move |windowed| Measured::new(horizontal, windowed))
    })
}

/// The list's occupied rectangle at the leading edge, `main` points deep.
fn leading(declaration: Measured, main: f32, scale: f32) -> Bounds<gpui::ScaledPixels> {
    let size = if declaration.horizontal() {
        gpui::size(px(main), px(60.0))
    } else {
        gpui::size(px(100.0), px(main))
    };
    Bounds::new(point(px(0.0), px(0.0)), size).scale(scale)
}

fn press_target(
    cx: &mut gpui::VisualTestContext,
    entity: &gpui::Entity<Surface>,
    at: gpui::Point<gpui::Pixels>,
) -> Option<NodeId> {
    cx.update(|_, cx| entity.update(cx, |surface, _| surface.renderer.hits.press(at)))
}

#[test]
fn measured_pin_paints_once_at_origin_and_is_pushed_both_axes_and_modes() -> TestResult {
    for declaration in axes_and_modes() {
        for scale in [1.0, 2.0] {
            let events = Rc::new(RefCell::new(Vec::new()));
            with_measured(declaration, scale, &events, |cx, entity| {
                let header = px(30.0).scale(scale);
                assert_eq!(quads(cx, PIN_COLOR).len(), 1, "natural header paints once");
                // The natural header is still partly visible (-10..20); only the pin paints.
                declaration.wheel(cx, 10.0);
                let pin = painted(cx, entity, id(FIRST)).ok_or("pin missing")?;
                assert_eq!(declaration.main(pin), px(0.0));
                assert_eq!(declaration.main_size(&pin), px(30.0));
                assert_eq!(
                    quads(cx, PIN_COLOR)
                        .iter()
                        .map(|quad| declaration.main_size(quad))
                        .collect::<Vec<_>>(),
                    vec![header],
                    "natural row visible beneath the pin still paints once"
                );
                declaration.wheel(cx, 30.0);
                let pin = painted(cx, entity, id(FIRST)).ok_or("pin missing at 40")?;
                assert_eq!(declaration.main(pin), px(0.0));
                assert_eq!(quads(cx, PIN_COLOR).len(), 1);
                // Header 5 starts at 110; at offset 90 it sits at 20 and pushes the pin to -10.
                declaration.wheel(cx, 50.0);
                let pushed = painted(cx, entity, id(FIRST)).ok_or("pushed pin missing")?;
                assert_eq!(declaration.main(pushed), px(-10.0));
                assert_eq!(quads(cx, PIN_COLOR).len(), 1);
                let successor = painted(cx, entity, id(FIRST + 5)).ok_or("successor missing")?;
                assert_eq!(declaration.main(successor), px(20.0));
                declaration.wheel(cx, 30.0);
                let next = painted(cx, entity, id(FIRST + 5)).ok_or("next pin missing")?;
                assert_eq!(declaration.main(next), px(0.0));
                assert_eq!(quads(cx, SUCCESSOR_COLOR).len(), 1);
                assert!(
                    quads(cx, PIN_COLOR).is_empty(),
                    "previous header left the view"
                );
                Ok(())
            })?;
        }
    }
    Ok(())
}

#[test]
fn measured_unready_pin_is_inert_placeholder_of_estimated_or_remembered_extent() -> TestResult {
    for horizontal in [false, true] {
        for remembered in [false, true] {
            for scale in [1.0, 2.0] {
                let declaration = Measured {
                    header: remembered,
                    ..Measured::new(horizontal, true)
                };
                let events = Rc::new(RefCell::new(Vec::new()));
                with_measured(declaration, scale, &events, |cx, entity| {
                    if remembered {
                        // Header 0 was measured at 30; the reservoir now drops it.
                        commit(
                            cx,
                            entity,
                            vec![
                                Op::Remove {
                                    parent: id(LIST),
                                    child: id(FIRST),
                                },
                                Op::Destroy { id: id(FIRST) },
                                Op::ListRows(Box::new(ListRowsRequest::new(
                                    id(LIST),
                                    1,
                                    MEASURED_COUNT,
                                    Measured {
                                        header: false,
                                        ..declaration
                                    }
                                    .runs(),
                                    Box::new([]),
                                )?)),
                            ],
                        )?;
                        settle(cx, entity)?;
                    }
                    declaration.wheel(cx, 40.0);
                    assert!(painted(cx, entity, id(FIRST)).is_none());
                    let occupied = if remembered { 30.0 } else { 20.0 };
                    let blue = quads(cx, LIST_COLOR);
                    assert_eq!(blue.len(), 2, "list background and occupied placeholder");
                    assert!(
                        blue.contains(&leading(declaration, occupied, scale)),
                        "placeholder fills the occupied extent: {blue:?}"
                    );
                    for main in [1.0, 10.0, occupied - 1.0] {
                        assert_eq!(press_target(cx, entity, declaration.at(main)), None);
                    }
                    assert!(
                        press_target(cx, entity, declaration.at(occupied + 1.0)).is_some(),
                        "rows below the placeholder still take hits"
                    );
                    Ok(())
                })?;
            }
        }
    }
    Ok(())
}

#[test]
fn measured_pin_paints_corrected_extent_in_the_commit_frame() -> TestResult {
    for declaration in axes_and_modes() {
        let events = Rc::new(RefCell::new(Vec::new()));
        with_measured(declaration, 1.0, &events, |cx, entity| {
            declaration.wheel(cx, 40.0);
            commit(
                cx,
                entity,
                vec![Op::Patch {
                    id: id(FIRST),
                    props: tansy_core::PropsPatch {
                        style: tansy_core::Patch::Set(
                            Style {
                                background: Some(color(PIN_COLOR)),
                                ..declaration.extent(45.0)
                            }
                            .into(),
                        ),
                        ..tansy_core::PropsPatch::default()
                    },
                }],
            )?;
            let pin = painted(cx, entity, id(FIRST)).ok_or("pin missing")?;
            assert_eq!(declaration.main(pin), px(0.0));
            assert_eq!(declaration.main_size(&pin), px(45.0));
            assert_eq!(
                quads(cx, PIN_COLOR),
                vec![leading(declaration, 45.0, 1.0)],
                "corrected extent paints in the commit's frame"
            );
            Ok(())
        })?;
    }
    for horizontal in [false, true] {
        let declaration = Measured {
            header: false,
            ..Measured::new(horizontal, true)
        };
        let events = Rc::new(RefCell::new(Vec::new()));
        with_measured(declaration, 1.0, &events, |cx, entity| {
            declaration.wheel(cx, 40.0);
            assert!(quads(cx, LIST_COLOR).contains(&leading(declaration, 20.0, 1.0)));
            commit(
                cx,
                entity,
                vec![
                    declaration.row_as(LATE_HEADER, 0),
                    Op::Insert {
                        parent: id(LIST),
                        child: id(LATE_HEADER),
                        before: id(FIRST + 1),
                    },
                    Op::ListRows(Box::new(ListRowsRequest::new(
                        id(LIST),
                        1,
                        MEASURED_COUNT,
                        Measured {
                            header: true,
                            ..declaration
                        }
                        .runs(),
                        Box::new([]),
                    )?)),
                ],
            )?;
            // First measurement happens in the commit's frame: the 20-point estimate is
            // replaced before paint, and the placeholder is gone.
            for frame in ["commit frame", "settled"] {
                let pin = painted(cx, entity, id(LATE_HEADER)).ok_or("measured pin missing")?;
                assert_eq!(declaration.main(pin), px(0.0), "{frame}");
                assert_eq!(declaration.main_size(&pin), px(30.0), "{frame}");
                assert_eq!(
                    quads(cx, PIN_COLOR),
                    vec![leading(declaration, 30.0, 1.0)],
                    "{frame}"
                );
                assert_eq!(
                    quads(cx, LIST_COLOR).len(),
                    1,
                    "{frame}: placeholder replaced"
                );
                settle(cx, entity)?;
            }
            Ok(())
        })?;
    }
    Ok(())
}

/// A scrollable fixed list filling row `parent`, with more content than it shows.
fn nested_scroller(declaration: Measured, parent: u64) -> Result<Vec<Op>, Box<dyn Error>> {
    let mut ops = vec![
        view(
            NESTED,
            Props {
                list: Some(Box::new(ListConfig {
                    outline: false,
                    axis: declaration.axis,
                    extent: ListExtent::Fixed(ItemExtent::new(20.0)?),
                    overscan: Some(Overscan::new(0.0)?),
                    reorder: false,
                    selection: None,
                    windowed: false,
                    row_metadata: ListMetadata::default(),
                })),
                style: Style {
                    width: Some(points(if declaration.horizontal() {
                        20.0
                    } else {
                        100.0
                    })),
                    height: Some(points(if declaration.horizontal() { 60.0 } else { 20.0 })),
                    ..Style::default()
                }
                .into(),
                ..Props::default()
            },
        ),
        append(parent, NESTED),
    ];
    for row in 1..=10 {
        ops.extend([
            view(NESTED + row, Props::default()),
            append(NESTED, NESTED + row),
        ]);
    }
    Ok(ops)
}

#[test]
fn measured_pin_occludes_rows_wheel_scrolls_and_press_does_not_complete_beneath() -> TestResult {
    for base in axes_and_modes() {
        for handlers in [false, true] {
            let declaration = Measured { handlers, ..base };
            let events = Rc::new(RefCell::new(Vec::new()));
            with_measured(declaration, 1.0, &events, |cx, entity| {
                // Row 2 holds its own scroller; wheel over the pin must still reach the list.
                commit(cx, entity, nested_scroller(declaration, FIRST + 2)?)?;
                settle(cx, entity)?;
                let presses = |events: &Rc<RefCell<Vec<Event>>>| -> Vec<NodeId> {
                    events
                        .borrow()
                        .iter()
                        .filter(|event| event.kind == EventKind::Press)
                        .map(|event| event.node)
                        .collect()
                };
                declaration.wheel(cx, 40.0);
                // Row 2 lies naturally beneath the pin at 10..30.
                let at = declaration.at(10.0);
                cx.simulate_mouse_down(at, MouseButton::Left, Modifiers::default());
                cx.simulate_mouse_up(at, MouseButton::Left, Modifiers::default());
                assert_eq!(
                    presses(&events),
                    if handlers {
                        vec![id(FIRST)]
                    } else {
                        Vec::new()
                    }
                );
                declaration.wheel(cx, 10.0);
                let row = painted(cx, entity, id(FIRST + 3)).ok_or("row 3 missing")?;
                assert_eq!(
                    declaration.main(row),
                    px(20.0),
                    "wheel over the pin scrolls"
                );
                events.borrow_mut().clear();
                // Row 4 spans 40..60, then scrolls to 20..40, partly under the 0..30 pin.
                cx.simulate_mouse_down(
                    declaration.at(45.0),
                    MouseButton::Left,
                    Modifiers::default(),
                );
                declaration.wheel(cx, 20.0);
                let row = painted(cx, entity, id(FIRST + 4)).ok_or("row 4 missing")?;
                assert_eq!(declaration.main(row), px(20.0));
                cx.simulate_mouse_up(
                    declaration.at(25.0),
                    MouseButton::Left,
                    Modifiers::default(),
                );
                assert_eq!(presses(&events), Vec::new(), "release under the pin");
                cx.simulate_mouse_down(
                    declaration.at(35.0),
                    MouseButton::Left,
                    Modifiers::default(),
                );
                cx.simulate_mouse_up(
                    declaration.at(35.0),
                    MouseButton::Left,
                    Modifiers::default(),
                );
                assert_eq!(
                    presses(&events),
                    vec![id(FIRST + 4)],
                    "uncovered row presses"
                );
                Ok(())
            })?;
        }
    }
    Ok(())
}

#[test]
fn measured_list_without_metadata_paints_identically() -> TestResult {
    for base in axes_and_modes() {
        let declaration = Measured {
            sticky: None,
            ..base
        };
        let events = Rc::new(RefCell::new(Vec::new()));
        with_measured(declaration, 2.0, &events, |cx, entity| {
            declaration.wheel(cx, 40.0);
            let scene = |cx: &mut gpui::VisualTestContext| {
                cx.update(|window, _| format!("{:?}", window.painted_quads()))
            };
            let before = scene(cx);
            let target = press_target(cx, entity, declaration.at(10.0));
            assert!(target.is_some());
            commit(
                cx,
                entity,
                vec![Op::Patch {
                    id: id(LIST),
                    props: tansy_core::PropsPatch {
                        list: Some(Box::new(tansy_core::Patch::Set(
                            Measured {
                                sticky: Some(false),
                                ..declaration
                            }
                            .config()?,
                        ))),
                        ..tansy_core::PropsPatch::default()
                    },
                }],
            )?;
            settle(cx, entity)?;
            assert_eq!(before, scene(cx));
            assert_eq!(target, press_target(cx, entity, declaration.at(10.0)));
            Ok(())
        })?;
    }
    Ok(())
}
