//! Fixed sticky presentation through the production headless surface.
use crate::application::Surface;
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
                app.add_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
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
        let (entity, cx) = app.add_window_view(|window, cx| {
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
    let (entity, cx) = app.add_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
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
    let (entity, cx) = app.add_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    let mut ops = rows(ListAxis::Vertical, true, false, true)?;
    ops.retain(
        |op| !matches!(op, Op::Append { parent, child } if *parent == id(0) && *child == id(LIST)),
    );
    ops.extend([
        view(
            300_000,
            Props {
                list: Some(Box::new(ListConfig {
                    axis: ListAxis::Vertical,
                    extent: ListExtent::Fixed(ItemExtent::new(40.0)?),
                    overscan: Some(Overscan::new(0.0)?),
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
        let (entity, cx) = app.add_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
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
    let (entity, cx) = app.add_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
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
    let (entity, cx) = app.add_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    let mut ops = rows(ListAxis::Vertical, true, false, true)?;
    ops.extend([
        view(
            300_000,
            Props {
                list: Some(Box::new(ListConfig {
                    axis: ListAxis::Vertical,
                    extent: ListExtent::Fixed(ItemExtent::new(20.0)?),
                    overscan: Some(Overscan::new(0.0)?),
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
    let (entity, cx) = app.add_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    commit(cx, &entity, rows(ListAxis::Vertical, true, false, true)?)?;
    wheel(cx, 40.0, false);
    commit(
        cx,
        &entity,
        vec![
            view(
                300_000,
                Props {
                    layer: Some(Box::new(tansy_core::Layer::Modal(tansy_core::ModalLayer {
                        open: true,
                        ..tansy_core::ModalLayer::default()
                    }))),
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

#[test]
fn header_text_and_image_use_the_translated_subtree_once() -> TestResult {
    let mut app = TestAppContext::single();
    let (entity, cx) = app.add_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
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
    let (entity, cx) = app.add_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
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
