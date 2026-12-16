//! The Views the JS `ProgressBar` emits (`packages/dekto/src/controls.ts`): a track that
//! declares one numeric `progressbar` semantic, its half-point edge, and an
//! accessibility-hidden part, sized by a percentage of the track, that clips the fill in it.
//! Nothing here is native `ProgressBar` state.
use super::{fixtures::*, *};
use dekto_core::{Accessibility, AccessibilityRole, AccessibilityValue, Color, Patch, PropsPatch};
use gpui::accesskit::{Action, Role};

const TRACK: u64 = 65_536;
const EDGE: u64 = 65_537;
const SHOWN: u64 = 65_538;
const FILL: u64 = 65_539;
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

const EDGE_COLOR: Color = Color {
    r: 10,
    g: 20,
    b: 30,
    a: 255,
};

fn percent(value: f64) -> Length {
    Length::Percent(NonNegative::new(value).expect("test percent"))
}

fn radius() -> Option<dekto_core::Corners<NonNegative>> {
    NonNegative::new(4.0).ok().map(dekto_core::Corners::all)
}

/// The track's props for `fraction` at `width` by `height` points, as JS emits them.
fn track(fraction: f64, width: f64, height: f64) -> Props {
    let value =
        AccessibilityValue::new(None, Some(fraction), Some(0.0), Some(1.0)).expect("test range");
    Props {
        style: Style {
            border_radius: radius(),
            background: Some(TRACK_COLOR.into()),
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

fn hidden_from_accessibility(style: Style) -> Props {
    Props {
        style: style.into(),
        accessibility: Some(Box::new(Accessibility {
            hidden: true,
            ..Accessibility::default()
        })),
        ..Props::default()
    }
}

fn edge_style() -> Style {
    Style {
        position: Some(dekto_core::Position::Absolute),
        inset: Some(dekto_core::Edges::all(dekto_core::SignedLength::Points(
            dekto_core::Finite::new(0.0).expect("zero is finite"),
        ))),
        border_width: NonNegative::new(0.5).ok().map(dekto_core::Edges::all),
        border_color: Some(EDGE_COLOR.into()),
        border_radius: radius(),
        ..Style::default()
    }
}

fn shown_style(fraction: f64) -> Style {
    Style {
        width: Some(percent(fraction * 100.0)),
        min_width: Some(points(4.0)),
        height: Some(percent(100.0)),
        shrink: NonNegative::new(0.0).ok(),
        overflow: Some(dekto_core::Overflow::Hidden),
        ..Style::default()
    }
}

fn fill_style() -> Style {
    Style {
        min_width: Some(points(8.0)),
        height: Some(percent(100.0)),
        border_radius: radius(),
        background: Some(FILL_COLOR.into()),
        ..Style::default()
    }
}

fn parts(fraction: f64) -> Vec<Op> {
    vec![
        view(EDGE, hidden_from_accessibility(edge_style())),
        append(TRACK, EDGE),
        view(SHOWN, hidden_from_accessibility(shown_style(fraction))),
        append(TRACK, SHOWN),
        view(FILL, styled(fill_style())),
        append(SHOWN, FILL),
    ]
}

fn bar(fraction: f64, width: f64, height: f64) -> Vec<Op> {
    let mut ops = vec![view(TRACK, track(fraction, width, height))];
    ops.extend(parts(fraction));
    ops.push(append(0, TRACK));
    ops
}

/// Every painted quad filled with `color`, with a positive area.
fn quads_of(cx: &mut gpui::VisualTestContext, color: Color) -> Vec<gpui::Quad> {
    cx.update(|window, _| {
        window
            .painted_quads()
            .into_iter()
            .filter(|quad| {
                quad.background.as_solid() == Some(crate::style::color(color))
                    && quad.bounds.size.width > gpui::ScaledPixels(0.0)
                    && quad.bounds.size.height > gpui::ScaledPixels(0.0)
            })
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
            .accessibility_node(surface.tree(cx), id(node), Bounds::default(), 1.0)
    })
}

/// hue-12's probe of `NSProgressIndicator`: from 0 to 5 % of its 160 points it draws the same
/// 4 points of fill, and a longer fill is a capsule of its own. Either begins as the bar does,
/// with the round end of 4 points, so nothing sticks out of the bar.
#[test]
fn fill_spans_its_fraction_of_the_track_at_each_scale() -> TestResult {
    for scale in [1.0_f32, 2.0] {
        // The fraction, the bar's width, and the widths of what shows and of the fill in it.
        for (fraction, width, shown, filled) in [
            (0.0_f32, 160.0_f32, 4.0_f32, 8.0_f32),
            (0.01, 160.0, 4.0, 8.0),
            (0.04, 150.0, 6.0, 8.0),
            (0.05, 160.0, 8.0, 8.0),
            (0.4, 160.0, 64.0, 64.0),
            (1.0, 160.0, 160.0, 160.0),
            (0.25, 240.0, 60.0, 60.0),
        ] {
            let mut app = TestAppContext::single();
            let (view, cx) =
                app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
            cx.update(|window, _| window.set_scale_factor(scale));
            commit(cx, &view, bar(f64::from(fraction), f64::from(width), 8.0))?;
            let device = |width: f32, height: f32| {
                let points = |value: f32| gpui::ScaledPixels(value * scale);
                Bounds::new(
                    point(points(0.0), points(0.0)),
                    size(points(width), points(height)),
                )
            };
            let [track] = &quads_of(cx, TRACK_COLOR)[..] else {
                return Err(format!("one track quad at {fraction}, {scale}x").into());
            };
            assert_eq!(track.bounds, device(width, 8.0));
            let [fill] = &quads_of(cx, FILL_COLOR)[..] else {
                return Err(format!("one fill quad at {fraction}, {scale}x").into());
            };
            assert_eq!(fill.bounds, device(filled, 8.0), "{fraction}, {scale}x");
            assert_eq!(
                fill.content_mask.bounds,
                device(shown, 8.0),
                "{fraction}, {scale}x"
            );
            assert_eq!(fill.corner_radii, track.corner_radii);
            assert_eq!(fill.corner_radii.top_left, gpui::ScaledPixels(4.0 * scale));
            // A static bar has no native animation, so no further frame is requested.
            assert_eq!(next(cx), 0);
        }
    }
    Ok(())
}

/// `NSProgressIndicator` strokes the empty part alone: its fill covers the edge.
#[test]
fn a_hairline_edge_follows_the_bars_shape_under_the_fill() -> TestResult {
    for scale in [1.0_f32, 2.0] {
        let mut app = TestAppContext::single();
        let (view, cx) =
            app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
        cx.update(|window, _| window.set_scale_factor(scale));
        commit(cx, &view, bar(0.4, 160.0, 8.0))?;
        let quads = cx.update(|window, _| window.painted_quads());
        let at = |color: Color| {
            quads
                .iter()
                .position(|quad| quad.background.as_solid() == Some(crate::style::color(color)))
        };
        let track = at(TRACK_COLOR).ok_or("the track is painted")?;
        let fill = at(FILL_COLOR).ok_or("the fill is painted")?;
        let edge = quads
            .iter()
            .rposition(|quad| quad.border_color == crate::style::color(EDGE_COLOR))
            .ok_or("the edge is painted")?;
        // Quads of one order are drawn as they were painted.
        assert!(track < edge && edge < fill, "{track} {edge} {fill}");
        assert!(quads[edge].order <= quads[fill].order);
        // Half a point is one device pixel at 2x and, as no line is thinner, at 1x too.
        assert_eq!(
            quads[edge].border_widths,
            gpui::Edges::all(gpui::ScaledPixels(1.0))
        );
        assert_eq!(quads[edge].bounds, quads[track].bounds);
        assert_eq!(quads[edge].corner_radii, quads[track].corner_radii);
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
    for part in [EDGE, SHOWN, FILL] {
        assert!(node(cx, &view, part).is_none(), "{part}");
    }
    // A progress update is two patches in one batch: the fill's part and the value.
    let value = AccessibilityValue::new(None, Some(1.0), Some(0.0), Some(1.0))?;
    commit(
        cx,
        &view,
        vec![
            Op::Patch {
                id: id(SHOWN),
                props: PropsPatch {
                    style: Patch::Set(shown_style(1.0).into()),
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
    let ([track], [filled]) = (
        &quads_of(cx, TRACK_COLOR)[..],
        &quads_of(cx, FILL_COLOR)[..],
    ) else {
        return Err("one track quad and one fill quad".into());
    };
    assert_eq!(filled.bounds, track.bounds);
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
    let mut ops = vec![view(TRACK, hidden)];
    ops.extend(parts(0.4));
    ops.push(append(0, TRACK));
    commit(cx, &entity, ops)?;
    assert!(quads_of(cx, TRACK_COLOR).is_empty());
    assert!(quads_of(cx, FILL_COLOR).is_empty());
    assert!(node(cx, &entity, TRACK).is_none());
    Ok(())
}
