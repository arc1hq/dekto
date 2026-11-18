//! Fake-clock scene tests exercise the production surface with no JS engine.
use super::{fixtures::*, *};
use std::time::Duration;
use tansy_core::{
    ActivityIndicatorProps, Color, Opacity, Patch, PropsPatch, TransitionDuration, TransitionEasing,
};

/// Alpha of the label ink unset text paints in, in the test window's Light appearance.
const LABEL_ALPHA: f32 = crate::selection_colors::TextInks::LIGHT.label.a;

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
    let (view, cx) = app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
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
    let (view, cx) = app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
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
fn platform_motion_is_read_at_startup_and_activation_and_stops_frames() -> TestResult {
    let mut app = TestAppContext::single();
    let (view, cx) = app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    let setting = Rc::new(std::cell::Cell::new(Some(true)));
    let reads = Rc::new(std::cell::Cell::new(0));
    let captured_setting = setting.clone();
    let captured_reads = reads.clone();
    cx.update(|_, cx| {
        view.update(cx, |surface, cx| {
            surface.follow_motion(
                crate::motion::Preference::new(move || {
                    captured_reads.set(captured_reads.get() + 1);
                    captured_setting.get()
                }),
                cx,
            );
        });
        assert!(cx.reduce_motion());
    });
    assert_eq!(reads.get(), 1);
    commit(
        cx,
        &view,
        vec![spinner(65536, spinner_props()), append(0, 65536)],
    )?;
    let static_arc = vertices(cx);
    assert_eq!(next(cx), 0);

    // Deactivation never reads AppKit; the next activation observes the new value.
    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();
    let before = reads.get();
    cx.deactivate_window();
    assert_eq!(reads.get(), before);
    setting.set(Some(false));
    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();
    assert_eq!(reads.get(), before + 1);
    cx.update(|_, cx| assert!(!cx.reduce_motion()));
    assert_eq!(next(cx), 1);

    cx.deactivate_window();
    setting.set(Some(true));
    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();
    cx.update(|_, cx| assert!(cx.reduce_motion()));
    next(cx); // Drain the one callback queued before the setting changed.
    assert_eq!(next(cx), 0);
    assert_eq!(vertices(cx), static_arc);

    // An unsupported platform leaves even an explicitly enabled flag alone.
    cx.deactivate_window();
    setting.set(None);
    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();
    cx.update(|_, cx| assert!(cx.reduce_motion()));
    Ok(())
}

#[test]
fn activation_motion_preference_snaps_in_flight_and_later_transitions() -> TestResult {
    let mut app = TestAppContext::single();
    let (view, cx) = app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    let setting = Rc::new(std::cell::Cell::new(false));
    let captured_setting = setting.clone();
    cx.update(|window, cx| {
        view.update(cx, |surface, cx| {
            surface.follow_motion(
                crate::motion::Preference::new(move || Some(captured_setting.get())),
                cx,
            );
        });
        window.activate_window();
    });
    cx.run_until_parked();
    let target = |left, color| Style {
        background: Some(Color::from(color)),
        ..moving([0.0, 0.0, 0.0, left])
    };
    commit(
        cx,
        &view,
        vec![
            fixtures::view(65536, styled(target(0.0, RED))),
            append(0, 65536),
        ],
    )?;
    commit(cx, &view, vec![restyle(65536, target(40.0, BLUE))])?;
    advance(cx, 75);
    next(cx);
    assert_eq!(origin(cx, &view, 65536), (20.0, 0.0));
    assert_rgba(background(cx, &view, 65536), [0.5, 0.0, 0.5, 1.0]);

    cx.deactivate_window();
    setting.set(true);
    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();
    next(cx); // Drain the callback queued before activation changed the preference.
    assert_eq!(origin(cx, &view, 65536), (40.0, 0.0));
    assert_rgba(background(cx, &view, 65536), [0.0, 0.0, 1.0, 1.0]);
    assert_eq!(next(cx), 0);

    commit(cx, &view, vec![restyle(65536, target(0.0, RED))])?;
    assert_eq!(origin(cx, &view, 65536), (0.0, 0.0));
    assert_rgba(background(cx, &view, 65536), [1.0, 0.0, 0.0, 1.0]);
    assert_eq!(next(cx), 0);

    cx.deactivate_window();
    setting.set(false);
    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();
    commit(cx, &view, vec![restyle(65536, target(40.0, BLUE))])?;
    advance(cx, 75);
    next(cx);
    assert_eq!(origin(cx, &view, 65536), (20.0, 0.0));
    assert_rgba(background(cx, &view, 65536), [0.5, 0.0, 0.5, 1.0]);
    assert_eq!(next(cx), 1);
    Ok(())
}

#[test]
fn stopped_hidden_detached_and_destroyed_indicators_go_idle() -> TestResult {
    let mut app = TestAppContext::single();
    let (view, cx) = app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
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
    let (view, cx) = app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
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
        let (view, cx) =
            app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
        let parent = Props {
            scroll: if virtualized {
                tansy_core::Scroll::None
            } else {
                tansy_core::Scroll::Vertical
            },
            list: if virtualized {
                Some(Box::new(tansy_core::ListConfig {
                    outline: false,
                    row_metadata: tansy_core::ListMetadata::default(),
                    reorder: false,
                    selection: None,
                    windowed: false,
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
    let (view, cx) = app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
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
    let (view, cx) = app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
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

const RED: [u8; 4] = [255, 0, 0, 255];
const GREEN: [u8; 4] = [0, 255, 0, 255];
const BLUE: [u8; 4] = [0, 0, 255, 255];

/// A 40-point square with `background`, transitioning over `milliseconds`.
fn fading(background: [u8; 4], milliseconds: f64, easing: TransitionEasing) -> Style {
    Style {
        width: Some(points(40.0)),
        height: Some(points(40.0)),
        shrink: Some(NonNegative::new(0.0).unwrap_or_else(|_| unreachable!("valid"))),
        background: Some(Color::from(background)),
        transition_duration: Some(
            TransitionDuration::new(milliseconds).unwrap_or_else(|_| unreachable!("valid")),
        ),
        transition_easing: Some(easing),
        ..Default::default()
    }
}

fn restyle(node: u64, style: Style) -> Op {
    Op::Patch {
        id: id(node),
        props: PropsPatch {
            style: Patch::Set(style.into()),
            ..Default::default()
        },
    }
}

/// The colours of `node`'s background quad and border quad in the latest frame.
fn quads(
    cx: &mut gpui::VisualTestContext,
    view: &gpui::Entity<Surface>,
    node: u64,
) -> (Option<gpui::Rgba>, Option<gpui::Rgba>) {
    let bounds = painted(cx, view, id(node));
    cx.update(|window, _| {
        let Some(bounds) = bounds.map(|bounds| bounds.scale(window.scale_factor())) else {
            return (None, None);
        };
        let quads: Vec<_> = window
            .painted_quads()
            .into_iter()
            .filter(|quad| quad.bounds == bounds)
            .collect();
        let background = quads
            .iter()
            .find(|quad| quad.border_widths == gpui::Edges::default())
            .and_then(|quad| quad.background.as_solid())
            .map(gpui::Rgba::from);
        let border = quads
            .iter()
            .find(|quad| quad.border_widths != gpui::Edges::default())
            .map(|quad| gpui::Rgba::from(quad.border_color));
        (background, border)
    })
}

fn background(
    cx: &mut gpui::VisualTestContext,
    view: &gpui::Entity<Surface>,
    node: u64,
) -> gpui::Rgba {
    quads(cx, view, node)
        .0
        .unwrap_or_else(|| unreachable!("expected a painted background"))
}

#[track_caller]
fn assert_rgba(actual: gpui::Rgba, expected: [f32; 4]) {
    let channels = [actual.r, actual.g, actual.b, actual.a];
    for (channel, wanted) in channels.iter().zip(expected) {
        assert!(
            (channel - wanted).abs() < 0.01,
            "painted {channels:?}, expected {expected:?}"
        );
    }
}

fn counters(
    cx: &mut gpui::VisualTestContext,
    view: &gpui::Entity<Surface>,
) -> crate::retained::Counters {
    cx.update(|_, cx| view.read(cx).renderer.counters())
}

fn advance(cx: &mut gpui::VisualTestContext, milliseconds: u64) {
    cx.background_executor
        .advance_clock(Duration::from_millis(milliseconds));
}

#[test]
fn background_steps_from_start_to_target_on_a_js_free_surface() -> TestResult {
    let mut app = TestAppContext::single();
    let (view, cx) = app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    commit(
        cx,
        &view,
        vec![
            fixtures::view(65536, styled(fading(RED, 150.0, TransitionEasing::Linear))),
            append(0, 65536),
        ],
    )?;
    assert_eq!(next(cx), 0, "a static tree requests nothing");
    commit(
        cx,
        &view,
        vec![restyle(
            65536,
            fading(BLUE, 150.0, TransitionEasing::Linear),
        )],
    )?;
    assert_rgba(background(cx, &view, 65536), [1.0, 0.0, 0.0, 1.0]);
    let before = counters(cx, &view);
    advance(cx, 75);
    assert_eq!(next(cx), 1);
    assert_rgba(background(cx, &view, 65536), [0.5, 0.0, 0.5, 1.0]);
    advance(cx, 75);
    assert_eq!(next(cx), 1);
    assert_rgba(background(cx, &view, 65536), [0.0, 0.0, 1.0, 1.0]);
    let work = counters(cx, &view) - before;
    assert_eq!(work.styled, 0);
    assert_eq!(work.layout_writes, 0);
    assert_eq!(work.measures, 0);
    assert_eq!(work.shapes, 0);
    assert_eq!(work.paragraphs, 0);
    assert_eq!(
        work.painted, 4,
        "two frames repaint the root and the square only"
    );
    assert_eq!(next(cx), 0, "an ended transition requests nothing");
    Ok(())
}

#[test]
fn border_color_and_opacity_ease_without_reshaping_text() -> TestResult {
    let _probe = probe::enable();
    let mut app = TestAppContext::single();
    let (view, cx) = app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    let style = |border: [u8; 4], opacity: f64| -> Result<Style, Box<dyn Error>> {
        Ok(Style {
            border_width: Some(NonNegative::new(4.0)?),
            border_color: Some(Color::from(border)),
            opacity: Some(Opacity::new(opacity)?),
            ..fading([255, 255, 255, 255], 150.0, TransitionEasing::EaseIn)
        })
    };
    commit(
        cx,
        &view,
        vec![
            fixtures::view(65536, styled(style(RED, 1.0)?)),
            append(0, 65536),
            text(65537, Props::default()),
            raw(65538, "fades"),
            append(65537, 65538),
            append(65536, 65537),
        ],
    )?;
    commit(cx, &view, vec![restyle(65536, style(GREEN, 0.2)?)])?;
    let before = counters(cx, &view);
    advance(cx, 75);
    assert_eq!(next(cx), 1);
    // GPUI's quadratic ease-in at half time is a quarter of the way.
    let (fill, border) = quads(cx, &view, 65536);
    let fill = fill.unwrap_or_else(|| unreachable!("background"));
    let border = border.unwrap_or_else(|| unreachable!("border"));
    assert_rgba(fill, [1.0, 1.0, 1.0, 0.8]);
    assert_rgba(border, [0.75, 0.25, 0.0, 0.8]);
    let underlines = cx.update(|window, _| window.painted_underlines());
    assert_eq!(underlines.len(), 2);
    assert!(
        underlines
            .iter()
            .all(|line| (line.color.a - 0.8 * LABEL_ALPHA).abs() < 0.001)
    );
    let work = counters(cx, &view) - before;
    assert_eq!(work.shapes, 0);
    assert_eq!(work.measures, 0);
    assert_eq!(work.paragraphs, 0);
    assert_eq!(work.layout_writes, 0);
    advance(cx, 75);
    assert_eq!(next(cx), 1);
    let (fill, border) = quads(cx, &view, 65536);
    assert_rgba(
        fill.unwrap_or_else(|| unreachable!("background")),
        [1.0, 1.0, 1.0, 0.2],
    );
    assert_rgba(
        border.unwrap_or_else(|| unreachable!("border")),
        [0.0, 1.0, 0.0, 0.2],
    );
    let underlines = cx.update(|window, _| window.painted_underlines());
    assert_eq!(underlines.len(), 2);
    assert!(
        underlines
            .iter()
            .all(|line| (line.color.a - 0.2 * LABEL_ALPHA).abs() < 0.001)
    );
    assert_eq!((counters(cx, &view) - before).shapes, 0);
    assert_eq!(next(cx), 0);
    Ok(())
}

#[test]
fn colors_interpolate_premultiplied_from_and_to_no_background() -> TestResult {
    let mut app = TestAppContext::single();
    let (view, cx) = app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    let clear = Style {
        background: None,
        ..fading(RED, 100.0, TransitionEasing::Linear)
    };
    commit(
        cx,
        &view,
        vec![
            fixtures::view(65536, styled(clear.clone())),
            append(0, 65536),
        ],
    )?;
    commit(
        cx,
        &view,
        vec![restyle(
            65536,
            fading([0, 0, 255, 128], 100.0, TransitionEasing::Linear),
        )],
    )?;
    assert_eq!(quads(cx, &view, 65536).0, None, "starts with no background");
    advance(cx, 50);
    next(cx);
    // Premultiplied: no colour darkens nothing; the hue stays blue as alpha rises.
    assert_rgba(background(cx, &view, 65536), [0.0, 0.0, 1.0, 0.25]);
    advance(cx, 50);
    next(cx);
    commit(cx, &view, vec![restyle(65536, clear)])?;
    advance(cx, 50);
    next(cx);
    assert_rgba(background(cx, &view, 65536), [0.0, 0.0, 1.0, 0.25]);
    advance(cx, 50);
    next(cx);
    assert_eq!(quads(cx, &view, 65536).0, None);
    assert_eq!(next(cx), 0);
    commit(
        cx,
        &view,
        vec![restyle(65536, fading(RED, 100.0, TransitionEasing::Linear))],
    )?;
    advance(cx, 100);
    next(cx);
    assert_rgba(background(cx, &view, 65536), [1.0, 0.0, 0.0, 1.0]);
    commit(
        cx,
        &view,
        vec![restyle(
            65536,
            fading([0, 0, 255, 0], 100.0, TransitionEasing::Linear),
        )],
    )?;
    advance(cx, 50);
    next(cx);
    // A transparent target contributes no hue: red fades out rather than turning purple.
    assert_rgba(background(cx, &view, 65536), [1.0, 0.0, 0.0, 0.5]);
    Ok(())
}

#[test]
fn hover_fades_in_with_overlay_timing_and_out_with_base_timing() -> TestResult {
    let mut app = TestAppContext::single();
    let (view, cx) = app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    let mut props = styled(fading(RED, 200.0, TransitionEasing::Linear));
    props.hover_style = Style {
        background: Some(Color::from(BLUE)),
        transition_duration: Some(TransitionDuration::new(100.0)?),
        ..Default::default()
    }
    .into();
    commit(
        cx,
        &view,
        vec![fixtures::view(65536, props), append(0, 65536)],
    )?;
    cx.simulate_mouse_move(point(px(10.0), px(10.0)), None, Modifiers::default());
    assert_rgba(background(cx, &view, 65536), [1.0, 0.0, 0.0, 1.0]);
    advance(cx, 50);
    assert_eq!(next(cx), 1);
    assert_rgba(background(cx, &view, 65536), [0.5, 0.0, 0.5, 1.0]);
    advance(cx, 50);
    assert_eq!(next(cx), 1);
    assert_rgba(background(cx, &view, 65536), [0.0, 0.0, 1.0, 1.0]);
    assert_eq!(next(cx), 0);
    cx.simulate_mouse_move(point(px(300.0), px(300.0)), None, Modifiers::default());
    assert_rgba(background(cx, &view, 65536), [0.0, 0.0, 1.0, 1.0]);
    advance(cx, 50);
    assert_eq!(next(cx), 1);
    assert_rgba(background(cx, &view, 65536), [0.25, 0.0, 0.75, 1.0]);
    advance(cx, 150);
    assert_eq!(next(cx), 1);
    assert_rgba(background(cx, &view, 65536), [1.0, 0.0, 0.0, 1.0]);
    assert_eq!(next(cx), 0);
    Ok(())
}

#[test]
fn interrupted_transition_continues_from_the_displayed_value() -> TestResult {
    let mut app = TestAppContext::single();
    let (view, cx) = app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    commit(
        cx,
        &view,
        vec![
            fixtures::view(65536, styled(fading(RED, 200.0, TransitionEasing::Linear))),
            append(0, 65536),
        ],
    )?;
    commit(
        cx,
        &view,
        vec![restyle(
            65536,
            fading(BLUE, 200.0, TransitionEasing::Linear),
        )],
    )?;
    advance(cx, 100);
    next(cx);
    assert_rgba(background(cx, &view, 65536), [0.5, 0.0, 0.5, 1.0]);
    commit(
        cx,
        &view,
        vec![restyle(
            65536,
            fading(GREEN, 200.0, TransitionEasing::Linear),
        )],
    )?;
    assert_rgba(background(cx, &view, 65536), [0.5, 0.0, 0.5, 1.0]);
    advance(cx, 100);
    next(cx);
    assert_rgba(background(cx, &view, 65536), [0.25, 0.5, 0.25, 1.0]);
    advance(cx, 100);
    next(cx);
    assert_rgba(background(cx, &view, 65536), [0.0, 1.0, 0.0, 1.0]);
    next(cx);
    assert_eq!(next(cx), 0);
    Ok(())
}

#[test]
fn created_revealed_and_realized_nodes_show_their_style_at_once() -> TestResult {
    let mut app = TestAppContext::single();
    let (view, cx) = app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    let mut hidden = styled(fading(RED, 150.0, TransitionEasing::Linear));
    hidden.hidden = true;
    commit(
        cx,
        &view,
        vec![
            fixtures::view(65536, styled(fading(RED, 150.0, TransitionEasing::Linear))),
            append(0, 65536),
            fixtures::view(65537, hidden),
            append(0, 65537),
        ],
    )?;
    assert_rgba(background(cx, &view, 65536), [1.0, 0.0, 0.0, 1.0]);
    assert_eq!(next(cx), 0, "creation does not fade in from no background");
    commit(
        cx,
        &view,
        vec![Op::Patch {
            id: id(65537),
            props: PropsPatch {
                hidden: Patch::Reset,
                style: Patch::Set((fading(BLUE, 150.0, TransitionEasing::Linear)).into()),
                ..Default::default()
            },
        }],
    )?;
    assert_rgba(background(cx, &view, 65537), [0.0, 0.0, 1.0, 1.0]);
    assert_eq!(
        next(cx),
        0,
        "revealing does not transition from the hidden style"
    );

    let mut app = TestAppContext::single();
    let (view, cx) = app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    let list = Props {
        list: Some(Box::new(tansy_core::ListConfig {
            outline: false,
            row_metadata: tansy_core::ListMetadata::default(),
            reorder: false,
            selection: None,
            windowed: false,
            axis: tansy_core::ListAxis::Vertical,
            extent: tansy_core::ListExtent::Fixed(tansy_core::ItemExtent::new(40.0)?),
            overscan: Some(tansy_core::Overscan::new(0.0)?),
        })),
        ..styled(Style {
            width: Some(points(40.0)),
            height: Some(points(40.0)),
            ..Default::default()
        })
    };
    let mut ops = vec![fixtures::view(65536, list), append(0, 65536)];
    for row in 0..4 {
        ops.extend([
            fixtures::view(
                65537 + row,
                styled(fading(RED, 150.0, TransitionEasing::Linear)),
            ),
            append(65536, 65537 + row),
        ]);
    }
    commit(cx, &view, ops)?;
    assert_eq!(
        painted(cx, &view, id(65540)),
        None,
        "row 3 starts unrealized"
    );
    cx.simulate_event(gpui::ScrollEvent {
        position: point(px(10.0), px(10.0)),
        delta: gpui::ScrollDelta::Pixels(point(px(0.0), px(-120.0))),
        ..Default::default()
    });
    assert_rgba(background(cx, &view, 65540), [1.0, 0.0, 0.0, 1.0]);
    assert_eq!(next(cx), 0, "a newly realized row does not fade in");
    Ok(())
}

#[test]
fn zero_duration_reset_and_hiding_snap_to_the_target() -> TestResult {
    for case in 0..3 {
        let mut app = TestAppContext::single();
        let (view, cx) =
            app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
        commit(
            cx,
            &view,
            vec![
                fixtures::view(65536, styled(fading(RED, 150.0, TransitionEasing::Linear))),
                append(0, 65536),
            ],
        )?;
        commit(
            cx,
            &view,
            vec![restyle(
                65536,
                fading(BLUE, 150.0, TransitionEasing::Linear),
            )],
        )?;
        advance(cx, 75);
        next(cx);
        assert_rgba(background(cx, &view, 65536), [0.5, 0.0, 0.5, 1.0]);
        let patch = match case {
            0 => restyle(65536, fading(BLUE, 0.0, TransitionEasing::Linear)),
            1 => restyle(
                65536,
                Style {
                    transition_duration: None,
                    ..fading(BLUE, 150.0, TransitionEasing::Linear)
                },
            ),
            _ => Op::Patch {
                id: id(65536),
                props: PropsPatch {
                    hidden: Patch::Set(true),
                    ..Default::default()
                },
            },
        };
        commit(cx, &view, vec![patch])?;
        if case == 2 {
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
        }
        assert_rgba(background(cx, &view, 65536), [0.0, 0.0, 1.0, 1.0]);
        next(cx); // The mid-flight frame's request.
        assert_eq!(next(cx), 0, "case {case}");
    }
    Ok(())
}

#[test]
fn reduce_motion_snaps_transitions_without_frame_requests() -> TestResult {
    let mut app = TestAppContext::single();
    let (view, cx) = app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    cx.update(|_, cx| cx.set_reduce_motion(true));
    commit(
        cx,
        &view,
        vec![
            fixtures::view(65536, styled(fading(RED, 150.0, TransitionEasing::Linear))),
            append(0, 65536),
        ],
    )?;
    commit(
        cx,
        &view,
        vec![restyle(
            65536,
            fading(BLUE, 150.0, TransitionEasing::Linear),
        )],
    )?;
    assert_rgba(background(cx, &view, 65536), [0.0, 0.0, 1.0, 1.0]);
    assert_eq!(next(cx), 0);
    Ok(())
}

#[test]
fn rehover_starts_transitions_once_per_frame_and_not_for_new_nodes() -> TestResult {
    let mut app = TestAppContext::single();
    let (view, cx) = app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    cx.simulate_mouse_move(point(px(10.0), px(10.0)), None, Modifiers::default());
    let mut hovered = styled(fading(RED, 100.0, TransitionEasing::Linear));
    hovered.hover_style = Style {
        background: Some(Color::from(BLUE)),
        ..Default::default()
    }
    .into();
    commit(
        cx,
        &view,
        vec![
            fixtures::view(65536, hovered),
            append(0, 65536),
            fixtures::view(65537, styled(fading(RED, 100.0, TransitionEasing::Linear))),
            append(0, 65537),
        ],
    )?;
    assert!(counters(cx, &view).painted >= 6, "rehover recorded twice");
    assert_rgba(background(cx, &view, 65536), [0.0, 0.0, 1.0, 1.0]);
    assert_eq!(
        next(cx),
        0,
        "a node created under the pointer shows its hover style at once"
    );
    // A spacer pushes the hovered square from under the stationary pointer: nothing
    // animated at prepaint, and this frame's rehover starts the fade out.
    let before = counters(cx, &view);
    commit(
        cx,
        &view,
        vec![
            fixtures::view(
                65538,
                styled(Style {
                    height: Some(points(40.0)),
                    shrink: Some(NonNegative::new(0.0)?),
                    ..Default::default()
                }),
            ),
            Op::Insert {
                parent: id(0),
                child: id(65538),
                before: id(65536),
            },
        ],
    )?;
    let work = counters(cx, &view) - before;
    assert_eq!(work.painted, 8, "two recordings of four nodes");
    assert_rgba(background(cx, &view, 65536), [0.0, 0.0, 1.0, 1.0]);
    assert_eq!(next(cx), 1);
    advance(cx, 50);
    assert_eq!(next(cx), 1);
    assert_rgba(background(cx, &view, 65536), [0.5, 0.0, 0.5, 1.0]);
    advance(cx, 50);
    assert_eq!(next(cx), 1);
    assert_eq!(next(cx), 0);
    commit(
        cx,
        &view,
        vec![
            restyle(65536, fading(GREEN, 100.0, TransitionEasing::Linear)),
            restyle(65537, fading(GREEN, 100.0, TransitionEasing::Linear)),
        ],
    )?;
    for _ in 0..3 {
        advance(cx, 25);
        assert_eq!(next(cx), 1, "two transitions request one frame per frame");
    }
    assert_rgba(background(cx, &view, 65536), [0.25, 0.75, 0.0, 1.0]);
    assert_rgba(background(cx, &view, 65537), [0.25, 0.75, 0.0, 1.0]);
    advance(cx, 25);
    assert_eq!(next(cx), 1);
    assert_eq!(next(cx), 0);
    Ok(())
}

fn moving(edges: [f64; 4]) -> Style {
    Style {
        margin: Some(
            edges
                .map(|value| {
                    tansy_core::Finite::new(value)
                        .unwrap_or_else(|_| unreachable!("valid point margin"))
                })
                .into(),
        ),
        ..fading(RED, 150.0, TransitionEasing::Linear)
    }
}

fn origin(cx: &mut gpui::VisualTestContext, view: &gpui::Entity<Surface>, node: u64) -> (f32, f32) {
    let bounds = painted(cx, view, id(node)).unwrap_or_else(|| unreachable!("visible test node"));
    (bounds.origin.x.into(), bounds.origin.y.into())
}

#[test]
fn margins_without_transition_do_no_animation_margin_work() -> TestResult {
    let mut app = TestAppContext::single();
    let (view, cx) = app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    let instant = |left| Style {
        transition_duration: None,
        ..moving([0.0, 0.0, 0.0, left])
    };
    commit(
        cx,
        &view,
        vec![
            fixtures::view(65536, styled(instant(20.0))),
            append(0, 65536),
        ],
    )?;
    for left in [40.0, 10.0, 0.0, 30.0] {
        commit(cx, &view, vec![restyle(65536, instant(left))])?;
        assert_eq!(origin(cx, &view, 65536), (crate::style::number(left), 0.0));
        assert_eq!(next(cx), 0);
    }
    cx.update(|_, cx| {
        let renderer = &view.read(cx).renderer;
        assert_eq!(renderer.margin_work(), 0);
    });
    Ok(())
}

#[test]
fn adding_duration_with_margin_change_starts_at_before_change_margin() -> TestResult {
    for scale in [1.0, 1.25, 2.0] {
        let mut app = TestAppContext::single();
        let (view, cx) =
            app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
        cx.update(|window, _| window.set_scale_factor(scale));
        commit(
            cx,
            &view,
            vec![
                fixtures::view(
                    65536,
                    styled(Style {
                        transition_duration: None,
                        ..moving([0.0, 0.0, 0.0, 20.0])
                    }),
                ),
                append(0, 65536),
            ],
        )?;
        commit(
            cx,
            &view,
            vec![restyle(65536, moving([0.0, 0.0, 0.0, 60.0]))],
        )?;
        assert_eq!(origin(cx, &view, 65536), (20.0, 0.0));
        advance(cx, 75);
        assert_eq!(next(cx), 1);
        assert_eq!(origin(cx, &view, 65536), (40.0, 0.0));
        // A paint-only change must keep the margin's original target and clock.
        let mut recolored = moving([0.0, 0.0, 0.0, 60.0]);
        recolored.background = Some(Color::from(BLUE));
        commit(cx, &view, vec![restyle(65536, recolored)])?;
        advance(cx, 75);
        next(cx);
        assert_eq!(origin(cx, &view, 65536), (60.0, 0.0));
        advance(cx, 75);
        next(cx);
        assert_eq!(next(cx), 0);
    }
    Ok(())
}

#[test]
fn unchanged_fractional_margin_does_not_start_layout_motion_on_recolor() -> TestResult {
    let mut app = TestAppContext::single();
    let (view, cx) = app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    cx.update(|window, _| window.set_scale_factor(1.25));
    let style = moving([0.0, 0.0, 0.0, 20.4]);
    commit(
        cx,
        &view,
        vec![
            fixtures::view(65536, styled(style.clone())),
            append(0, 65536),
        ],
    )?;
    let mut recolored = style;
    recolored.background = Some(Color::from(BLUE));
    commit(cx, &view, vec![restyle(65536, recolored)])?;
    let before = counters(cx, &view);
    advance(cx, 75);
    next(cx);
    let work = counters(cx, &view) - before;
    assert_eq!(work.styled, 0);
    assert_eq!(work.layout_writes, 0);
    advance(cx, 75);
    next(cx);
    assert_eq!(next(cx), 0);
    Ok(())
}

#[test]
fn margin_frames_move_hits_reflow_siblings_and_restyle_only_the_leaf() -> TestResult {
    let mut app = TestAppContext::single();
    let (view, cx) = app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    let mut props = styled(moving([0.0; 4]));
    props.press = true;
    commit(
        cx,
        &view,
        vec![
            fixtures::view(65536, props),
            append(0, 65536),
            fixtures::view(65537, styled(moving([0.0; 4]))),
            append(0, 65537),
        ],
    )?;
    assert_eq!(next(cx), 0);
    commit(
        cx,
        &view,
        vec![restyle(65536, moving([20.0, 10.0, 30.0, 40.0]))],
    )?;
    assert_eq!(origin(cx, &view, 65536), (0.0, 0.0));
    assert_eq!(origin(cx, &view, 65537), (0.0, 40.0));
    for (expected, sibling_y) in [((20.0, 10.0), 65.0), ((40.0, 20.0), 90.0)] {
        let before = counters(cx, &view);
        advance(cx, 75);
        assert_eq!(next(cx), 1);
        assert_eq!(origin(cx, &view, 65536), expected);
        assert_eq!(origin(cx, &view, 65537), (0.0, sibling_y));
        let work = counters(cx, &view) - before;
        assert_eq!(work.styled, 1);
        assert_eq!(work.layout_writes, 1);
        assert_eq!(work.measures, 0);
        assert_eq!(work.shapes, 0);
        cx.update(|_, cx| {
            let renderer = &view.read(cx).renderer;
            assert!(
                renderer
                    .hit_regions_at(point(px(expected.0 + 1.0), px(expected.1 + 1.0)))
                    .contains(&id(65536))
            );
            assert!(
                !renderer
                    .hit_regions_at(point(px(1.0), px(1.0)))
                    .contains(&id(65536))
            );
        });
    }
    assert_eq!(next(cx), 0);
    Ok(())
}

#[test]
fn interrupted_margin_continues_from_displayed_edges_and_reduce_motion_snaps() -> TestResult {
    let mut app = TestAppContext::single();
    let (view, cx) = app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    commit(
        cx,
        &view,
        vec![
            fixtures::view(65536, styled(moving([0.0; 4]))),
            append(0, 65536),
        ],
    )?;
    commit(
        cx,
        &view,
        vec![restyle(65536, moving([0.0, 0.0, 0.0, 40.0]))],
    )?;
    advance(cx, 75);
    next(cx);
    assert_eq!(origin(cx, &view, 65536), (20.0, 0.0));
    commit(cx, &view, vec![restyle(65536, moving([0.0; 4]))])?;
    assert_eq!(origin(cx, &view, 65536), (20.0, 0.0));
    advance(cx, 75);
    next(cx);
    assert_eq!(origin(cx, &view, 65536), (10.0, 0.0));
    cx.update(|_, cx| cx.set_reduce_motion(true));
    next(cx);
    assert_eq!(origin(cx, &view, 65536), (0.0, 0.0));
    assert_eq!(next(cx), 0);
    Ok(())
}

#[test]
fn margin_in_measured_rows_snaps_but_fixed_rows_animate() -> TestResult {
    for measured in [false, true] {
        let mut app = TestAppContext::single();
        let (view, cx) =
            app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
        let list = Props {
            list: Some(Box::new(tansy_core::ListConfig {
                outline: false,
                row_metadata: tansy_core::ListMetadata::default(),
                reorder: false,
                selection: None,
                windowed: false,
                axis: tansy_core::ListAxis::Vertical,
                extent: if measured {
                    tansy_core::ListExtent::Estimated(tansy_core::EstimatedItemExtent::new(80.0)?)
                } else {
                    tansy_core::ListExtent::Fixed(tansy_core::ItemExtent::new(80.0)?)
                },
                overscan: Some(tansy_core::Overscan::new(0.0)?),
            })),
            ..styled(Style {
                width: Some(points(100.0)),
                height: Some(points(80.0)),
                ..Default::default()
            })
        };
        commit(
            cx,
            &view,
            vec![
                fixtures::view(65536, list),
                append(0, 65536),
                fixtures::view(65537, Props::default()),
                append(65536, 65537),
                fixtures::view(65538, styled(moving([0.0; 4]))),
                append(65537, 65538),
            ],
        )?;
        commit(
            cx,
            &view,
            vec![restyle(65538, moving([0.0, 0.0, 0.0, 40.0]))],
        )?;
        assert_eq!(
            origin(cx, &view, 65538),
            (if measured { 40.0 } else { 0.0 }, 0.0)
        );
        advance(cx, 75);
        next(cx);
        assert_eq!(
            origin(cx, &view, 65538),
            (if measured { 40.0 } else { 20.0 }, 0.0)
        );
        advance(cx, 75);
        next(cx);
        assert_eq!(origin(cx, &view, 65538), (40.0, 0.0));
        assert_eq!(next(cx), 0);
        if !measured {
            commit(cx, &view, vec![restyle(65538, moving([0.0; 4]))])?;
            advance(cx, 75);
            next(cx);
            assert_eq!(origin(cx, &view, 65538), (20.0, 0.0));
            commit(
                cx,
                &view,
                vec![Op::Patch {
                    id: id(65536),
                    props: PropsPatch {
                        list: Some(Box::new(Patch::Set(tansy_core::ListConfig {
                            outline: false,
                            row_metadata: tansy_core::ListMetadata::default(),
                            reorder: false,
                            selection: None,
                            windowed: false,
                            axis: tansy_core::ListAxis::Vertical,
                            extent: tansy_core::ListExtent::Estimated(
                                tansy_core::EstimatedItemExtent::new(80.0)?,
                            ),
                            overscan: Some(tansy_core::Overscan::new(0.0)?),
                        }))),
                        ..Default::default()
                    },
                }],
            )?;
            assert_eq!(origin(cx, &view, 65538), (0.0, 0.0));
            next(cx);
            assert_eq!(
                next(cx),
                0,
                "switching to measured mode cancels in-flight layout motion"
            );
        }
    }
    Ok(())
}

#[test]
fn margin_zero_duration_and_undrawn_nodes_restore_target_layout() -> TestResult {
    for hide in [false, true] {
        let mut app = TestAppContext::single();
        let (view, cx) =
            app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
        commit(
            cx,
            &view,
            vec![
                fixtures::view(65536, styled(moving([0.0; 4]))),
                append(0, 65536),
            ],
        )?;
        commit(
            cx,
            &view,
            vec![restyle(65536, moving([0.0, 0.0, 0.0, 40.0]))],
        )?;
        advance(cx, 75);
        next(cx);
        assert_eq!(origin(cx, &view, 65536), (20.0, 0.0));
        if hide {
            commit(
                cx,
                &view,
                vec![Op::Patch {
                    id: id(65536),
                    props: PropsPatch {
                        hidden: Patch::Set(true),
                        ..Default::default()
                    },
                }],
            )?;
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
        } else {
            commit(
                cx,
                &view,
                vec![restyle(
                    65536,
                    Style {
                        transition_duration: None,
                        ..moving([0.0, 0.0, 0.0, 40.0])
                    },
                )],
            )?;
        }
        assert_eq!(origin(cx, &view, 65536), (40.0, 0.0));
        next(cx);
        assert_eq!(next(cx), 0);
    }
    Ok(())
}

#[test]
fn switch_declared_motion_reverses_twice_from_the_displayed_thumb() -> TestResult {
    let mut fields = include_str!("switch-motion.txt").split_whitespace();
    let duration: f64 = fields.next().ok_or("missing duration")?.parse()?;
    assert_eq!(fields.next(), Some("ease_out"));
    let off: f64 = fields.next().ok_or("missing off margin")?.parse()?;
    let on: f64 = fields.next().ok_or("missing on margin")?.parse()?;
    let timing = TransitionDuration::new(duration)?;
    let padding = NonNegative::new(2.0)?;
    for reduced in [false, true] {
        let mut app = TestAppContext::single();
        let (view, cx) =
            app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
        cx.update(|_, cx| cx.set_reduce_motion(reduced));
        let thumb = |left| Style {
            width: Some(points(20.0)),
            height: Some(points(20.0)),
            transition_duration: Some(timing),
            transition_easing: Some(TransitionEasing::EaseOut),
            ..moving([0.0, 0.0, 0.0, left])
        };
        let track = |value| Style {
            width: Some(points(40.0)),
            height: Some(points(24.0)),
            padding: Some([padding; 4].into()),
            ..fading(
                if value {
                    [37, 99, 235, 255]
                } else {
                    [201, 204, 209, 255]
                },
                duration,
                TransitionEasing::EaseOut,
            )
        };
        commit(
            cx,
            &view,
            vec![
                fixtures::view(65536, styled(track(false))),
                append(0, 65536),
                fixtures::view(65537, styled(thumb(off))),
                append(65536, 65537),
            ],
        )?;
        let mut displayed = 2.0;
        for value in [true, false, true] {
            let target = if value { 18.0 } else { 2.0 };
            let before = origin(cx, &view, 65537).0;
            commit(
                cx,
                &view,
                vec![
                    restyle(65536, track(value)),
                    restyle(65537, thumb(if value { on } else { off })),
                ],
            )?;
            assert!(
                (origin(cx, &view, 65537).0 - if reduced { target } else { before }).abs() < 0.01
            );
            advance(cx, 75);
            next(cx);
            displayed = if reduced {
                target
            } else {
                displayed + (target - displayed) * 0.96875
            };
            // Final raster bounds are rounded to device pixels.
            assert!((origin(cx, &view, 65537).0 - displayed).abs() <= 0.51);
        }
        advance(cx, 150);
        next(cx);
        assert!((origin(cx, &view, 65537).0 - 18.0).abs() < 0.01);
        assert_rgba(
            background(cx, &view, 65536),
            [37.0 / 255.0, 99.0 / 255.0, 235.0 / 255.0, 1.0],
        );
        assert_eq!(next(cx), 0);
    }
    Ok(())
}

#[test]
fn margin_hover_uses_after_change_timing_and_new_nodes_snap() -> TestResult {
    let mut app = TestAppContext::single();
    let (view, cx) = app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    let mut props = styled(moving([0.0; 4]));
    props.hover_style = Style {
        margin: moving([0.0, 0.0, 0.0, 20.0]).margin,
        transition_duration: Some(TransitionDuration::new(100.0)?),
        ..Default::default()
    }
    .into();
    commit(
        cx,
        &view,
        vec![fixtures::view(65536, props.clone()), append(0, 65536)],
    )?;
    cx.simulate_mouse_move(point(px(30.0), px(20.0)), None, Modifiers::default());
    advance(cx, 50);
    next(cx);
    assert_eq!(origin(cx, &view, 65536), (10.0, 0.0));
    advance(cx, 50);
    next(cx);
    assert_eq!(origin(cx, &view, 65536), (20.0, 0.0));
    cx.simulate_mouse_move(point(px(300.0), px(300.0)), None, Modifiers::default());
    advance(cx, 75);
    next(cx);
    assert_eq!(origin(cx, &view, 65536), (10.0, 0.0));
    advance(cx, 75);
    next(cx);
    assert_eq!(origin(cx, &view, 65536), (0.0, 0.0));
    assert_eq!(next(cx), 0);
    let mut app = TestAppContext::single();
    let (view, cx) = app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    cx.simulate_mouse_move(point(px(30.0), px(20.0)), None, Modifiers::default());
    commit(
        cx,
        &view,
        vec![fixtures::view(65536, props), append(0, 65536)],
    )?;
    assert_eq!(origin(cx, &view, 65536), (20.0, 0.0));
    assert_eq!(next(cx), 0);
    Ok(())
}
