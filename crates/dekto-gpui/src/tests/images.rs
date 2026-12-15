//! Scene-level assertions against the production retained surface, without a loader.
use super::{fixtures::*, *};
use crate::retained::image::ReadyImage;
use dekto_core::{
    Color, ImageProps, ImageRequest, ImageRequestId, ImageSource, Opacity, Patch, PropsPatch,
    ResizeMode, Scroll,
};

fn image(node: u64, style: Style, mode: ResizeMode) -> Op {
    Op::Create {
        id: id(node),
        kind: Kind::Image(Box::new(ImageProps {
            props: styled(style),
            source: std::sync::Arc::new(ImageRequest {
                request: ImageRequestId::new(1).expect("test request"),
                value: ImageSource::Bundle("unused.png".into()),
            }),
            resize_mode: mode,
            load_start: false,
            load: false,
            error: false,
        })),
    }
}

fn ready(
    cx: &mut gpui::VisualTestContext,
    view: &gpui::Entity<Surface>,
    node: u64,
) -> std::sync::Arc<gpui::RenderImage> {
    let ready = ReadyImage::from_bgra(20, 10, vec![255; 800]).expect("test bitmap");
    let bitmap = ready.bitmap.clone();
    cx.update(|_, cx| {
        view.update(cx, |surface, cx| {
            assert!(surface.renderer.set_ready_image(id(node), ready));
            cx.notify();
        });
    });
    bitmap
}

fn decorated_image_style() -> Result<Style, Box<dyn Error>> {
    Ok(Style {
        background: Some(Color::from([255, 0, 0, 255]).into()),
        border_color: Some(Color::from([0, 0, 255, 255]).into()),
        border_width: Some(dekto_core::Edges::all(NonNegative::new(2.0)?)),
        border_radius: Some(dekto_core::Corners::all(NonNegative::new(8.0)?)),
        opacity: Some(Opacity::new(0.5)?),
        ..sized(104.0, 104.0)
    })
}

#[test]
fn ready_image_scene_geometry_radius_opacity_order_and_reuse() -> TestResult {
    for mode in [
        ResizeMode::Contain,
        ResizeMode::Cover,
        ResizeMode::Stretch,
        ResizeMode::Center,
    ] {
        let mut app = TestAppContext::single();
        let (view, cx) =
            app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
        let style = decorated_image_style()?;
        mount(
            cx,
            &view,
            vec![vec![
                fixtures::view(
                    65536,
                    styled(Style {
                        opacity: Some(Opacity::new(0.5)?),
                        ..sized(200.0, 200.0)
                    }),
                ),
                image(65537, style, mode),
                append(65536, 65537),
                append(0, 65536),
            ]],
        )?;
        cx.update(|window, _| assert!(window.rendered_scene().polychrome_sprites.is_empty()));
        cx.update(|window, _| window.set_scale_factor(1.0));
        let bitmap = ready(cx, &view, 65537);
        cx.update(|_, cx| assert!(view.read(cx).renderer.image_between_quad_runs(id(65537))));
        let first = cx.update(|window, _| assert_ready_scene(window, &bitmap, mode));
        cx.update(|_, cx| view.update(cx, |_, cx| cx.notify()));
        cx.update(|window, _| {
            assert_eq!(
                format!(
                    "{:?}",
                    window
                        .rendered_scene()
                        .polychrome_sprites
                        .first()
                        .expect("ready visible image")
                ),
                first
            );
            assert!(window.has_image_atlas_entry(&bitmap));
        });
        let logical = cx.update(|window, _| {
            window
                .rendered_scene()
                .polychrome_sprites
                .first()
                .map(|sprite| sprite.bounds)
        });
        cx.update(|window, _| window.set_scale_factor(2.0));
        cx.update(|window, _| {
            assert_eq!(
                window
                    .rendered_scene()
                    .polychrome_sprites
                    .first()
                    .map(|sprite| sprite.bounds),
                logical.map(|bounds| Bounds {
                    origin: bounds.origin.map(|value| value * 2.0),
                    size: bounds.size.map(|value| value * 2.0)
                })
            );
            assert!(window.has_image_atlas_entry(&bitmap));
        });
    }
    Ok(())
}

#[test]
fn scrolled_clipped_hidden_and_culled_images() -> TestResult {
    let mut app = TestAppContext::single();
    let (view, cx) = app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    mount(
        cx,
        &view,
        vec![vec![
            fixtures::view(
                65536,
                Props {
                    scroll: Scroll::Vertical,
                    ..styled(sized(50.0, 50.0))
                },
            ),
            image(
                65537,
                Style {
                    shrink: Some(NonNegative::new(0.0)?),
                    ..sized(100.0, 100.0)
                },
                ResizeMode::Stretch,
            ),
            image(
                65538,
                Style {
                    shrink: Some(NonNegative::new(0.0)?),
                    ..sized(100.0, 100.0)
                },
                ResizeMode::Stretch,
            ),
            append(65536, 65537),
            append(65536, 65538),
            append(0, 65536),
        ]],
    )?;
    let visible = ready(cx, &view, 65537);
    let culled = ready(cx, &view, 65538);
    cx.update(|window, _| {
        assert_eq!(window.rendered_scene().polychrome_sprites.len(), 1);
        assert!(!window.has_image_atlas_entry(&culled));
        let sprite = &window
            .rendered_scene()
            .polychrome_sprites
            .first()
            .expect("ready visible image");
        assert_eq!(
            sprite.content_mask.bounds.size,
            size(px(50.0), px(50.0)).scale(window.scale_factor())
        );
    });
    cx.simulate_event(gpui::ScrollEvent {
        position: point(px(10.0), px(10.0)),
        delta: gpui::ScrollDelta::Pixels(point(px(0.0), px(-30.0))),
        ..Default::default()
    });
    cx.update(|window, _| {
        let sprite = &window
            .rendered_scene()
            .polychrome_sprites
            .first()
            .expect("ready visible image");
        assert_eq!(
            sprite.bounds.origin.y,
            px(-30.0).scale(window.scale_factor())
        );
        assert!(window.has_image_atlas_entry(&visible));
    });
    commit(
        cx,
        &view,
        vec![Op::Patch {
            id: id(65536),
            props: PropsPatch {
                hidden: Patch::Set(true),
                ..PropsPatch::default()
            },
        }],
    )?;
    cx.update(|window, _| assert!(window.rendered_scene().polychrome_sprites.is_empty()));
    Ok(())
}

fn assert_ready_scene(
    window: &gpui::Window,
    bitmap: &gpui::RenderImage,
    mode: ResizeMode,
) -> String {
    let scale = window.scale_factor();
    let scene = window.rendered_scene();
    assert_eq!(scene.polychrome_sprites.len(), 1);
    let sprite = &scene
        .polychrome_sprites
        .first()
        .expect("one sprite asserted");
    let (x, y, width, height) = match mode {
        ResizeMode::Contain => (2.0, 27.0, 100.0, 50.0),
        ResizeMode::Cover | ResizeMode::Stretch => (2.0, 2.0, 100.0, 100.0),
        ResizeMode::Center => (42.0, 47.0, 20.0, 10.0),
    };
    assert_eq!(
        sprite.bounds,
        Bounds {
            origin: point(px(x), px(y)),
            size: size(px(width), px(height))
        }
        .scale(scale)
    );
    assert!((sprite.opacity - 0.25).abs() < f32::EPSILON);
    let radius = if mode == ResizeMode::Center { 5.0 } else { 6.0 };
    assert_eq!(
        sprite.corner_radii,
        gpui::Corners::all(px(radius)).scale(scale)
    );
    let box_bounds = Bounds {
        origin: point(px(0.0), px(0.0)),
        size: size(px(104.0), px(104.0)),
    }
    .scale(scale);
    let box_quads: Vec<_> = scene
        .quads
        .iter()
        .filter(|quad| quad.bounds == box_bounds)
        .collect();
    // GPUI splits a border into disjoint strips, which can share sprite order.
    assert!(
        box_quads
            .first()
            .is_some_and(|quad| quad.order < sprite.order)
    );
    assert!(
        box_quads
            .iter()
            .skip(1)
            .all(|quad| quad.order >= sprite.order)
    );
    assert!(box_quads.len() >= 2);
    assert!(window.has_image_atlas_entry(bitmap));
    format!("{sprite:?}")
}

#[test]
fn image_only_patches_refresh_geometry_and_clear_superseded_bitmap() -> TestResult {
    let mut app = TestAppContext::single();
    let (view, cx) = app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    mount(
        cx,
        &view,
        vec![vec![
            image(65536, sized(100.0, 100.0), ResizeMode::Contain),
            append(0, 65536),
        ]],
    )?;
    ready(cx, &view, 65536);
    let patch = |image| Op::Patch {
        id: id(65536),
        props: PropsPatch {
            image: Some(Box::new(image)),
            ..PropsPatch::default()
        },
    };
    commit(
        cx,
        &view,
        vec![patch(dekto_core::ImagePatch {
            resize_mode: Patch::Set(ResizeMode::Stretch),
            ..Default::default()
        })],
    )?;
    cx.update(|window, _| {
        let sprite = window
            .rendered_scene()
            .polychrome_sprites
            .first()
            .expect("ready visible image");
        assert_eq!(
            sprite.bounds.size,
            size(px(100.0), px(100.0)).scale(window.scale_factor())
        );
    });
    commit(
        cx,
        &view,
        vec![patch(dekto_core::ImagePatch {
            source: Patch::Set(ImageRequest {
                request: ImageRequestId::new(2)?,
                value: ImageSource::Bundle("replacement.png".into()),
            }),
            ..Default::default()
        })],
    )?;
    cx.update(|window, _| assert!(window.rendered_scene().polychrome_sprites.is_empty()));
    // Readiness is independent of a core revision or a layout change.
    ready(cx, &view, 65536);
    cx.update(|window, _| assert_eq!(window.rendered_scene().polychrome_sprites.len(), 1));
    Ok(())
}

#[test]
fn image_list_rows_keep_focus_press_hover_and_culling() -> TestResult {
    use crate::headless::Headless;
    use dekto_core::{ItemExtent, ListAxis, ListConfig, Modifiers, Overlay, Overscan};
    let events = Rc::new(RefCell::new(Vec::new()));
    let recorded = events.clone();
    let mut native = Headless::with_events(move |event| recorded.borrow_mut().push(event))?;
    let red = Color::from([255, 0, 0, 255]);
    let blue = Color::from([0, 0, 255, 255]);
    let green = Color::from([0, 255, 0, 255]);
    let mut operations = vec![
        fixtures::view(
            65536,
            Props {
                list: Some(Box::new(ListConfig {
                    outline: false,
                    row_metadata: dekto_core::ListMetadata::default(),
                    reorder: false,
                    selection: None,
                    windowed: false,
                    axis: ListAxis::Vertical,
                    extent: dekto_core::ListExtent::Fixed(ItemExtent::new(40.0)?),
                    overscan: Some(Overscan::new(0.0)?),
                    stick_to_end: false,
                })),
                ..styled(sized(100.0, 40.0))
            },
        ),
        append(0, 65536),
    ];
    for node in 65537..65547 {
        let mut operation = image(node, sized(100.0, 40.0), ResizeMode::Contain);
        if let Op::Create {
            kind: Kind::Image(props),
            ..
        } = &mut operation
        {
            props.props.press = true;
            props.props.focusable = true.into();
            props.props.hover_style = Overlay::new(Style {
                background: Some(red.into()),
                ..Style::default()
            });
            props.props.pressed_style = Overlay::new(Style {
                background: Some(blue.into()),
                ..Style::default()
            });
            props.props.focus_style = Overlay::new(Style {
                background: Some(green.into()),
                ..Style::default()
            });
        } else {
            unreachable!("image fixture creates an Image");
        }
        operations.extend([operation, append(65536, node)]);
    }
    native.handle().submit(batch(operations))?;
    native.apply_next()?;
    native.render_pass();
    assert!(native.painted_bounds(id(65537)).is_some());
    assert!(native.painted_bounds(id(65546)).is_none());
    native.move_pointer((10.0, 10.0));
    assert_eq!(native.hovered(), vec![id(0), id(65536), id(65537)]);
    assert_eq!(native.painted_background(id(65537)), Some(red));
    native.press_down((10.0, 10.0));
    assert!(native.pressed().contains(&id(65537)));
    assert_eq!(native.painted_background(id(65537)), Some(blue));
    native.release((10.0, 10.0));
    native.exit_pointer();
    native.key("a", Modifiers::default(), true, false);
    assert_eq!(native.painted_background(id(65537)), Some(green));
    assert!(
        events
            .borrow()
            .iter()
            .any(|event| event.node == id(65537) && event.kind == EventKind::Focus)
    );
    assert!(
        events
            .borrow()
            .iter()
            .any(|event| event.node == id(65537) && event.kind == EventKind::Press)
    );
    assert!(native.scroll_node(id(65536), 0.0, -360.0));
    native.render_pass();
    assert!(native.painted_bounds(id(65537)).is_none());
    assert!(native.painted_bounds(id(65546)).is_some());
    assert!(native.click_node(id(65546)));
    assert!(
        events
            .borrow()
            .iter()
            .any(|event| event.node == id(65546) && event.kind == EventKind::Press)
    );
    Ok(())
}

#[test]
fn failed_bitmap_paints_only_box_until_replaced() -> TestResult {
    use crate::retained::image::ImageError;
    let mut app = TestAppContext::single();
    let (view, cx) = app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    mount(
        cx,
        &view,
        vec![vec![
            image(65536, decorated_image_style()?, ResizeMode::Contain),
            append(0, 65536),
        ]],
    )?;
    let bitmap = ReadyImage::from_bgra(20, 10, vec![255; 800])?;
    cx.update(|_, cx| {
        view.update(cx, |surface, cx| {
            assert!(surface.renderer.set_ready_image(id(65536), bitmap.clone()));
            cx.notify();
        });
    });
    cx.update(|_, cx| {
        view.update(cx, |surface, cx| {
            surface.renderer.fail_image_paint(id(65536));
            cx.notify();
        });
    });
    for _ in 0..3 {
        cx.update(|window, cx| {
            assert_eq!(
                view.read(cx).renderer.image_error(id(65536)),
                Some(&ImageError::Paint)
            );
            assert!(window.rendered_scene().polychrome_sprites.is_empty());
            assert!(!window.rendered_scene().quads.is_empty());
            view.update(cx, |surface, cx| {
                assert!(surface.renderer.set_ready_image(id(65536), bitmap.clone()));
                cx.notify();
            });
        });
    }
    ready(cx, &view, 65536);
    cx.update(|window, cx| {
        assert_eq!(view.read(cx).renderer.image_error(id(65536)), None);
        assert_eq!(window.rendered_scene().polychrome_sprites.len(), 1);
    });
    Ok(())
}

fn indicator_box_scene(window: &gpui::Window) -> String {
    let mut quads = window.rendered_scene().quads.clone();
    // Inserting the arc splits the box's quad run and changes scene orders.
    for quad in &mut quads {
        quad.order = gpui::DrawOrder::default();
    }
    format!("{quads:?}")
}

fn assert_indicator_order(window: &gpui::Window) {
    let scene = window.rendered_scene();
    let path = scene.paths.first().expect("indicator arc");
    assert!(
        scene
            .quads
            .get(1)
            .is_some_and(|quad| quad.order < path.order)
    );
    assert!(
        scene
            .quads
            .iter()
            .skip(2)
            .all(|quad| quad.order > path.order)
    );
}

#[test]
fn activity_indicator_retains_its_styled_leaf_box() -> TestResult {
    let mut app = TestAppContext::single();
    let (view, cx) = app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    commit(
        cx,
        &view,
        vec![
            fixtures::view(65536, styled(decorated_image_style()?)),
            append(0, 65536),
        ],
    )?;
    let expected = cx.update(|window, _| indicator_box_scene(window));
    commit(
        cx,
        &view,
        vec![
            Op::Remove {
                parent: id(0),
                child: id(65536),
            },
            Op::Destroy { id: id(65536) },
        ],
    )?;
    commit(
        cx,
        &view,
        vec![
            Op::Create {
                id: id(65537),
                kind: Kind::ActivityIndicator(Box::new(dekto_core::ActivityIndicatorProps {
                    props: styled(decorated_image_style()?),
                    ..Default::default()
                })),
            },
            append(0, 65537),
        ],
    )?;
    cx.update(|window, _| {
        let scene = window.rendered_scene();
        // GPUI may split borders into strips; compare with the identical View box.
        assert_eq!(indicator_box_scene(window), expected);
        assert_indicator_order(window);
        assert!(scene.polychrome_sprites.is_empty());
        assert_eq!(scene.paths.len(), 1);
        let background = scene.quads.get(1).expect("indicator background");
        assert_eq!(
            background.bounds.size,
            size(px(104.0), px(104.0)).scale(window.scale_factor())
        );
    });
    commit(
        cx,
        &view,
        vec![Op::Patch {
            id: id(65537),
            props: PropsPatch {
                animating: Patch::Set(false),
                ..Default::default()
            },
        }],
    )?;
    cx.update(|window, _| assert_eq!(indicator_box_scene(window), expected));
    commit(
        cx,
        &view,
        vec![Op::Patch {
            id: id(65537),
            props: PropsPatch {
                hidden: Patch::Set(true),
                ..Default::default()
            },
        }],
    )?;
    cx.update(|window, _| assert_eq!(window.rendered_scene().quads.len(), 1));
    // With no declared size, the empty leaf has no intrinsic height to paint.
    commit(
        cx,
        &view,
        vec![Op::Patch {
            id: id(65537),
            props: PropsPatch {
                hidden: Patch::Reset,
                style: Patch::Set(
                    (Style {
                        background: Some(Color::from([255, 0, 0, 255]).into()),
                        ..Default::default()
                    })
                    .into(),
                ),
                ..Default::default()
            },
        }],
    )?;
    cx.update(|window, _| assert_eq!(window.rendered_scene().quads.len(), 1));
    Ok(())
}

#[test]
fn each_image_corner_is_its_radius_less_the_wider_side_meeting_there() -> TestResult {
    let mut app = TestAppContext::single();
    let (view, cx) = app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    let number = |value: f64| NonNegative::new(value);
    let style = Style {
        border_color: Some(Color::from([0, 0, 255, 255]).into()),
        border_width: Some([number(1.0)?, number(2.0)?, number(3.0)?, number(4.0)?].into()),
        border_radius: Some(dekto_core::Corners::from([
            number(10.0)?,
            number(10.0)?,
            number(2.0)?,
            number(0.0)?,
        ])),
        ..sized(104.0, 104.0)
    };
    mount(
        cx,
        &view,
        vec![vec![
            image(65536, style, ResizeMode::Stretch),
            append(0, 65536),
        ]],
    )?;
    ready(cx, &view, 65536);
    cx.update(|window, _| {
        let scale = window.scale_factor();
        let scene = window.rendered_scene();
        let sprite = scene
            .polychrome_sprites
            .first()
            .expect("ready visible image");
        // Top left 10 - max(1, 4), top right 10 - max(1, 2), bottom right 2 - max(3, 2)
        // and bottom left 0 - max(3, 4), each at least zero.
        assert_eq!(
            sprite.corner_radii,
            gpui::Corners {
                top_left: px(6.0),
                top_right: px(8.0),
                bottom_right: px(0.0),
                bottom_left: px(0.0),
            }
            .scale(scale)
        );
        // The bitmap fills the content box inside each side's own width.
        assert_eq!(
            sprite.bounds,
            Bounds {
                origin: point(px(4.0), px(1.0)),
                size: size(px(98.0), px(100.0)),
            }
            .scale(scale)
        );
    });
    Ok(())
}
