//! Fake-clock scene tests exercise the production surface with no JS engine.
use super::{fixtures::*, *};
use std::time::Duration;
use tansy_core::{ActivityIndicatorProps, Color, Patch, PropsPatch};

fn spinner(value: u64, props: Props) -> Op {
    Op::Create {
        id: id(value),
        kind: Kind::ActivityIndicator(Box::new(ActivityIndicatorProps {
            props,
            ..Default::default()
        })),
    }
}

fn spinner_props() -> Props {
    styled(Style {
        width: Some(points(20.0)),
        height: Some(points(20.0)),
        ..Default::default()
    })
}

fn vertices(cx: &mut gpui::VisualTestContext) -> Vec<(f32, f32)> {
    cx.update(|window, _| {
        let scale = window.scale_factor();
        window
            .rendered_scene()
            .paths
            .first()
            .unwrap_or_else(|| unreachable!("expected painted arc data"))
            .vertices
            .iter()
            .map(|vertex| {
                (
                    vertex.xy_position.x.0 / scale,
                    vertex.xy_position.y.0 / scale,
                )
            })
            .collect()
    })
}

fn next(cx: &mut gpui::VisualTestContext) -> usize {
    cx.update(gpui::Window::simulate_next_frame)
}

#[test]
fn native_loop_rotates_paths_without_restyle_or_layout_or_js() -> TestResult {
    let mut app = TestAppContext::single();
    let (view, cx) = app.add_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    commit(
        cx,
        &view,
        vec![spinner(65536, spinner_props()), append(0, 65536)],
    )?;
    let first = vertices(cx);
    let before = cx.update(|_, cx| view.read(cx).renderer.counters());
    cx.background_executor
        .advance_clock(Duration::from_millis(250));
    assert_eq!(next(cx), 1);
    let second = vertices(cx);
    assert_eq!(first.len(), second.len());
    for ((first_x, first_y), (second_x, second_y)) in first.iter().zip(&second) {
        assert!((second_x - (20.0 - first_y)).abs() < 0.001);
        assert!((second_y - first_x).abs() < 0.001);
    }
    let delta = cx.update(|_, cx| view.read(cx).renderer.counters()) - before;
    assert_eq!(delta.styled, 0);
    assert_eq!(delta.layout_writes, 0);
    assert_eq!(delta.measures, 0);
    assert_eq!(next(cx), 1);
    Ok(())
}

#[test]
fn reduce_motion_is_static_and_resumes_on_flag_change() -> TestResult {
    let mut app = TestAppContext::single();
    let (view, cx) = app.add_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    cx.update(|_, cx| cx.set_reduce_motion(true));
    commit(
        cx,
        &view,
        vec![spinner(65536, spinner_props()), append(0, 65536)],
    )?;
    let first = vertices(cx);
    assert_eq!(next(cx), 0);
    cx.background_executor
        .advance_clock(Duration::from_millis(250));
    cx.update(|window, _| window.refresh());
    assert_eq!(vertices(cx), first);
    assert_eq!(next(cx), 0);
    cx.update(|_, cx| cx.set_reduce_motion(false));
    assert_ne!(vertices(cx), first);
    assert_eq!(next(cx), 1);
    cx.update(|_, cx| cx.set_reduce_motion(true));
    next(cx); // One callback from the preceding animated frame may still be queued.
    assert_eq!(next(cx), 0);
    assert_eq!(vertices(cx), first);
    Ok(())
}

#[test]
fn stopped_hidden_detached_and_destroyed_indicators_go_idle() -> TestResult {
    let mut app = TestAppContext::single();
    let (view, cx) = app.add_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    commit(
        cx,
        &view,
        vec![spinner(65536, spinner_props()), append(0, 65536)],
    )?;
    for patch in [
        PropsPatch {
            animating: Patch::Set(false),
            ..Default::default()
        },
        PropsPatch {
            animating: Patch::Reset,
            hidden: Patch::Set(true),
            ..Default::default()
        },
    ] {
        commit(
            cx,
            &view,
            vec![Op::Patch {
                id: id(65536),
                props: patch,
            }],
        )?;
        next(cx);
        assert_eq!(next(cx), 0);
        cx.update(|window, _| assert!(window.rendered_scene().paths.is_empty()));
    }
    commit(
        cx,
        &view,
        vec![Op::Patch {
            id: id(65536),
            props: PropsPatch {
                hidden: Patch::Reset,
                ..Default::default()
            },
        }],
    )?;
    assert_eq!(next(cx), 1);
    commit(
        cx,
        &view,
        vec![Op::Remove {
            parent: id(0),
            child: id(65536),
        }],
    )?;
    next(cx);
    assert_eq!(next(cx), 0);
    commit(cx, &view, vec![append(0, 65536)])?;
    assert_eq!(next(cx), 1);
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
    next(cx);
    assert_eq!(next(cx), 0);
    Ok(())
}

#[test]
fn overlay_color_opacity_and_content_clip_apply_to_arc() -> TestResult {
    let mut app = TestAppContext::single();
    let (view, cx) = app.add_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    let mut props = spinner_props();
    props.hover_style = Style {
        color: Some(Color::from([255, 0, 0, 255])),
        ..Default::default()
    }
    .into();
    props.press = true;
    props.pressed_style = Style {
        color: Some(Color::from([0, 0, 255, 255])),
        ..Default::default()
    }
    .into();
    props.style.opacity = Some(tansy_core::Opacity::new(0.5)?);
    commit(cx, &view, vec![spinner(65536, props), append(0, 65536)])?;
    cx.simulate_mouse_move(point(px(10.0), px(10.0)), None, Modifiers::default());
    cx.update(|window, _| {
        let path = window
            .rendered_scene()
            .paths
            .first()
            .unwrap_or_else(|| unreachable!("expected painted arc data"));
        let rgba = gpui::Rgba::from(
            path.color
                .as_solid()
                .unwrap_or_else(|| unreachable!("expected painted arc data")),
        );
        assert!((rgba.r - 1.0).abs() < 0.001);
        assert!(rgba.g < 0.001);
        assert!((rgba.a - 0.5).abs() < 0.001);
        assert_eq!(
            path.content_mask.bounds.size,
            size(px(20.0), px(20.0)).scale(window.scale_factor())
        );
    });
    let before = cx.update(|_, cx| view.read(cx).renderer.counters());
    cx.simulate_mouse_down(
        point(px(10.0), px(10.0)),
        MouseButton::Left,
        Modifiers::default(),
    );
    cx.update(|window, _| {
        let path = window
            .rendered_scene()
            .paths
            .first()
            .unwrap_or_else(|| unreachable!("pressed arc"));
        let rgba = gpui::Rgba::from(
            path.color
                .as_solid()
                .unwrap_or_else(|| unreachable!("solid arc")),
        );
        assert!(rgba.r < 0.001);
        assert!((rgba.b - 1.0).abs() < 0.001);
    });
    let delta = cx.update(|_, cx| view.read(cx).renderer.counters()) - before;
    assert_eq!(delta.layout_writes, 0);
    assert_eq!(delta.styled, 0);
    Ok(())
}

#[test]
fn scroll_and_list_culling_stop_demand_and_preserve_phase() -> TestResult {
    for virtualized in [false, true] {
        let mut app = TestAppContext::single();
        let (view, cx) = app.add_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
        let parent = Props {
            scroll: if virtualized {
                tansy_core::Scroll::None
            } else {
                tansy_core::Scroll::Vertical
            },
            list: if virtualized {
                Some(Box::new(tansy_core::ListConfig {
                    axis: tansy_core::ListAxis::Vertical,
                    extent: tansy_core::ListExtent::Fixed(tansy_core::ItemExtent::new(20.0)?),
                    overscan: Some(tansy_core::Overscan::new(0.0)?),
                }))
            } else {
                None
            },
            ..styled(Style {
                width: Some(points(20.0)),
                height: Some(points(20.0)),
                ..Default::default()
            })
        };
        let mut props = spinner_props();
        props.style.shrink = Some(NonNegative::new(0.0)?);
        let mut ops = vec![
            fixtures::view(65536, parent),
            append(0, 65536),
            fixtures::view(
                65537,
                styled(Style {
                    height: Some(points(20.0)),
                    shrink: Some(NonNegative::new(0.0)?),
                    ..Default::default()
                }),
            ),
            spinner(65538, props),
            append(65537, 65538),
            append(65536, 65537),
        ];
        for index in 0..4 {
            ops.extend([
                fixtures::view(
                    65539 + index,
                    styled(Style {
                        height: Some(points(20.0)),
                        shrink: Some(NonNegative::new(0.0)?),
                        ..Default::default()
                    }),
                ),
                append(65536, 65539 + index),
            ]);
        }
        commit(cx, &view, ops)?;
        let first = vertices(cx);
        assert_eq!(next(cx), 1);
        cx.simulate_event(gpui::ScrollEvent {
            position: point(px(10.0), px(10.0)),
            delta: gpui::ScrollDelta::Pixels(point(px(0.0), px(-60.0))),
            ..Default::default()
        });
        next(cx);
        assert_eq!(next(cx), 0, "virtualized={virtualized}");
        cx.update(|window, _| assert!(window.rendered_scene().paths.is_empty()));
        cx.background_executor
            .advance_clock(Duration::from_millis(250));
        cx.simulate_event(gpui::ScrollEvent {
            position: point(px(10.0), px(10.0)),
            delta: gpui::ScrollDelta::Pixels(point(px(0.0), px(60.0))),
            ..Default::default()
        });
        let second = vertices(cx);
        for ((first_x, first_y), (second_x, second_y)) in first.iter().zip(&second) {
            assert!((second_x - (20.0 - first_y)).abs() < 0.001);
            assert!((second_y - first_x).abs() < 0.001);
        }
        assert_eq!(next(cx), 1);
    }
    Ok(())
}

#[test]
fn clipping_and_rehover_do_not_request_for_unpainted_arcs_or_duplicate_frames() -> TestResult {
    let mut app = TestAppContext::single();
    let (view, cx) = app.add_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    cx.simulate_mouse_move(point(px(10.0), px(10.0)), None, Modifiers::default());
    let mut props = spinner_props();
    props.hover_style = Style {
        color: Some(Color::from([255, 0, 0, 255])),
        ..Default::default()
    }
    .into();
    commit(
        cx,
        &view,
        vec![
            spinner(65536, props),
            spinner(65537, spinner_props()),
            append(0, 65536),
            append(0, 65537),
        ],
    )?;
    let work = cx.update(|_, cx| view.read(cx).renderer.counters());
    assert!(
        work.painted >= 6,
        "stationary-pointer rehover records twice"
    );
    assert_eq!(
        next(cx),
        1,
        "two spinners and two records still request once"
    );
    commit(
        cx,
        &view,
        vec![
            Op::Remove {
                parent: id(0),
                child: id(65536),
            },
            Op::Remove {
                parent: id(0),
                child: id(65537),
            },
            fixtures::view(
                65538,
                styled(Style {
                    width: Some(points(20.0)),
                    height: Some(points(0.0)),
                    overflow: Some(tansy_core::Overflow::Hidden),
                    ..Default::default()
                }),
            ),
            append(0, 65538),
            append(65538, 65536),
        ],
    )?;
    next(cx);
    assert_eq!(next(cx), 0);
    cx.update(|window, _| assert!(window.rendered_scene().paths.is_empty()));
    Ok(())
}

#[test]
fn default_gray_is_not_inherited_and_arc_uses_content_box() -> TestResult {
    let mut app = TestAppContext::single();
    let (view, cx) = app.add_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    let parent = styled(Style {
        color: Some(Color::from([255, 0, 0, 255])),
        opacity: Some(tansy_core::Opacity::new(0.5)?),
        ..Default::default()
    });
    let props = styled(Style {
        width: Some(points(40.0)),
        height: Some(points(40.0)),
        border_width: Some(NonNegative::new(2.0)?),
        padding: Some([NonNegative::new(8.0)?; 4].into()),
        ..Default::default()
    });
    commit(
        cx,
        &view,
        vec![
            fixtures::view(65536, parent),
            spinner(65537, props),
            append(0, 65536),
            append(65536, 65537),
        ],
    )?;
    cx.update(|window, _| {
        let path = window
            .rendered_scene()
            .paths
            .first()
            .unwrap_or_else(|| unreachable!("arc"));
        let rgba = gpui::Rgba::from(
            path.color
                .as_solid()
                .unwrap_or_else(|| unreachable!("solid")),
        );
        assert!((rgba.r - 0.6).abs() < 0.001);
        assert!((rgba.g - 0.6).abs() < 0.001);
        assert!((rgba.b - 0.6).abs() < 0.001);
        assert!((rgba.a - 0.5).abs() < 0.001);
        assert_eq!(
            path.content_mask.bounds,
            Bounds::new(point(px(10.0), px(10.0)), size(px(20.0), px(20.0)))
                .scale(window.scale_factor())
        );
    });
    Ok(())
}
