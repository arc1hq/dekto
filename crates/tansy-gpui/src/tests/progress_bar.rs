//! The two Views the JS `ProgressBar` emits (`packages/tansy/src/controls.ts`): a track
//! that declares one numeric `progressbar` semantic and an accessibility-hidden fill
//! sized by a percentage of the track. Nothing here is native `ProgressBar` state.
use super::{fixtures::*, *};
use gpui::accesskit::{Action, Role};
use tansy_core::{Accessibility, AccessibilityRole, AccessibilityValue, Color, Patch, PropsPatch};

const TRACK: u64 = 65_536;
const FILL: u64 = 65_537;
const FILL_COLOR: Color = Color {
    r: 0,
    g: 122,
    b: 255,
    a: 255,
};
const TRACK_COLOR: Color = Color {
    r: 217,
    g: 220,
    b: 225,
    a: 255,
};

fn percent(value: f64) -> Length {
    Length::Percent(
        NonNegative::new(value).unwrap_or_else(|error| unreachable!("test percent: {error}")),
    )
}

fn radius() -> Option<NonNegative> {
    NonNegative::new(2.0).ok()
}

/// The track's props for `fraction` at `width` by `height` points, as JS emits them.
fn track(fraction: f64, width: f64, height: f64) -> Props {
    let value = AccessibilityValue::new(None, Some(fraction), Some(0.0), Some(1.0))
        .unwrap_or_else(|error| unreachable!("test range: {error}"));
    Props {
        style: Style {
            border_radius: radius(),
            background: Some(TRACK_COLOR),
            ..sized(width, height)
        }
        .into(),
        accessibility: Some(Box::new(Accessibility {
            role: Some(AccessibilityRole::ProgressBar),
            value,
            ..Accessibility::default()
        })),
        ..Props::default()
    }
}

fn fill_style(fraction: f64) -> Style {
    Style {
        width: Some(percent(fraction * 100.0)),
        height: Some(percent(100.0)),
        shrink: NonNegative::new(0.0).ok(),
        border_radius: radius(),
        background: Some(FILL_COLOR),
        ..Style::default()
    }
}

fn fill(fraction: f64) -> Props {
    Props {
        style: fill_style(fraction).into(),
        accessibility: Some(Box::new(Accessibility {
            hidden: true,
            ..Accessibility::default()
        })),
        ..Props::default()
    }
}

fn bar(fraction: f64, width: f64, height: f64) -> Vec<Op> {
    vec![
        view(TRACK, track(fraction, width, height)),
        view(FILL, fill(fraction)),
        append(TRACK, FILL),
        append(0, TRACK),
    ]
}

/// Device-pixel bounds of every painted quad with `color` and a positive area.
fn quads_of(cx: &mut gpui::VisualTestContext, color: Color) -> Vec<Bounds<gpui::ScaledPixels>> {
    let expected = gpui::Hsla::from(gpui::Rgba {
        r: f32::from(color.r) / 255.0,
        g: f32::from(color.g) / 255.0,
        b: f32::from(color.b) / 255.0,
        a: f32::from(color.a) / 255.0,
    });
    cx.update(|window, _| {
        window
            .painted_quads()
            .into_iter()
            .filter(|quad| {
                quad.background.as_solid() == Some(expected)
                    && quad.bounds.size.width > gpui::ScaledPixels(0.0)
                    && quad.bounds.size.height > gpui::ScaledPixels(0.0)
            })
            .map(|quad| quad.bounds)
            .collect()
    })
}

fn node(
    cx: &mut gpui::VisualTestContext,
    view: &gpui::Entity<Surface>,
    node: u64,
) -> Option<gpui::accesskit::Node> {
    cx.update(|_, cx| {
        let surface = view.read(cx);
        surface
            .renderer
            .accessibility_node(&surface.tree, id(node), Bounds::default(), 1.0)
    })
}

fn next(cx: &mut gpui::VisualTestContext) -> usize {
    cx.update(gpui::Window::simulate_next_frame)
}

#[test]
fn fill_spans_its_fraction_of_the_track_at_each_scale() -> TestResult {
    for scale in [1.0_f32, 2.0] {
        for (fraction, width, height) in [
            (0.0_f32, 160.0_f32, 4.0_f32),
            (0.4, 160.0, 4.0),
            (1.0, 160.0, 4.0),
            (0.25, 240.0, 6.0),
        ] {
            let mut app = TestAppContext::single();
            let (view, cx) =
                app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
            cx.update(|window, _| window.set_scale_factor(scale));
            commit(
                cx,
                &view,
                bar(f64::from(fraction), f64::from(width), f64::from(height)),
            )?;
            let &[track] = quads_of(cx, TRACK_COLOR).as_slice() else {
                return Err(format!("one track quad at {fraction}, {scale}x").into());
            };
            let device = |points: f32| gpui::ScaledPixels(points * scale);
            assert_eq!(track.size.width, device(width));
            assert_eq!(track.size.height, device(height));
            let fills = quads_of(cx, FILL_COLOR);
            if fraction > 0.0 {
                let &[filled] = fills.as_slice() else {
                    return Err(format!("one fill quad at {fraction}, {scale}x: {fills:?}").into());
                };
                assert_eq!(filled.origin, track.origin);
                assert_eq!(filled.size.width, device(width * fraction));
                assert_eq!(filled.size.height, track.size.height);
            } else {
                assert!(fills.is_empty(), "an empty bar paints no fill: {fills:?}");
            }
            // A static bar has no native animation, so no further frame is requested.
            assert_eq!(next(cx), 0);
        }
    }
    Ok(())
}

#[test]
fn one_read_only_numeric_progress_semantic_and_no_fill_node() -> TestResult {
    let mut app = TestAppContext::single();
    let (view, cx) = app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    commit(cx, &view, bar(0.4, 160.0, 4.0))?;
    let published = node(cx, &view, TRACK).ok_or("track is published")?;
    assert_eq!(published.role(), Role::ProgressIndicator);
    assert_eq!(published.numeric_value(), Some(0.4));
    assert_eq!(published.min_numeric_value(), Some(0.0));
    assert_eq!(published.max_numeric_value(), Some(1.0));
    assert_eq!(published.value(), None);
    for action in [
        Action::Click,
        Action::Focus,
        Action::SetValue,
        Action::Increment,
        Action::Decrement,
    ] {
        assert!(!published.supports_action(action), "{action:?}");
    }
    assert!(node(cx, &view, FILL).is_none());
    // A progress update is two patches in one batch: the fill width and the value.
    let value = AccessibilityValue::new(None, Some(1.0), Some(0.0), Some(1.0))?;
    commit(
        cx,
        &view,
        vec![
            Op::Patch {
                id: id(FILL),
                props: PropsPatch {
                    style: Patch::Set(fill_style(1.0).into()),
                    ..PropsPatch::default()
                },
            },
            Op::Patch {
                id: id(TRACK),
                props: PropsPatch {
                    accessibility: Some(Box::new(Patch::Set(Accessibility {
                        role: Some(AccessibilityRole::ProgressBar),
                        value,
                        ..Accessibility::default()
                    }))),
                    ..PropsPatch::default()
                },
            },
        ],
    )?;
    let updated = node(cx, &view, TRACK).ok_or("track is published")?;
    assert_eq!(updated.numeric_value(), Some(1.0));
    let (&[track], &[filled]) = (
        quads_of(cx, TRACK_COLOR).as_slice(),
        quads_of(cx, FILL_COLOR).as_slice(),
    ) else {
        return Err("one track quad and one fill quad".into());
    };
    assert_eq!(filled.size, track.size);
    assert_eq!(next(cx), 0);
    Ok(())
}

#[test]
fn hidden_bar_paints_and_publishes_nothing() -> TestResult {
    let mut app = TestAppContext::single();
    let (entity, cx) =
        app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    let mut hidden = track(0.4, 160.0, 4.0);
    hidden.hidden = true;
    commit(
        cx,
        &entity,
        vec![
            view(TRACK, hidden),
            view(FILL, fill(0.4)),
            append(TRACK, FILL),
            append(0, TRACK),
        ],
    )?;
    assert!(quads_of(cx, TRACK_COLOR).is_empty());
    assert!(quads_of(cx, FILL_COLOR).is_empty());
    assert!(node(cx, &entity, TRACK).is_none());
    Ok(())
}
