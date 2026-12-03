//! Per-side border widths, per-corner radii and dashed borders (v63) through the
//! production element: the quads GPUI records, the content box Taffy lays out inside
//! each side, and an overlay that changes one side.
use super::support::{TestWindow, rgba8};
use super::{fixtures::*, *};
use dekto_core::{BorderStyle, Color, Corners, Edges, Overlay};
use gpui::{Hsla, ScaledPixels};

const BOX: u64 = 65_536;

const CHILD: u64 = 65_537;

const INK: Color = Color {
    r: 255,
    g: 0,
    b: 0,
    a: 255,
};

/// Not the window's own white fill, so the box's fill quad is the only one in it.
const FILL: Color = Color {
    r: 200,
    g: 220,
    b: 255,
    a: 255,
};

fn number(value: f64) -> NonNegative {
    NonNegative::new(value).expect("test number")
}

fn widths(values: [f64; 4]) -> Edges<NonNegative> {
    values.map(number).into()
}

fn radii(values: [f64; 4]) -> Corners<NonNegative> {
    Corners::from(values.map(number))
}

/// A filled, bordered 100 × 40 box at the window's origin holding a child that grows
/// to fill its content box.
fn scene(style: &Style, hover: Style) -> Vec<Op> {
    let mut base = Style {
        background: Some(FILL),
        border_color: Some(INK),
        ..sized(100.0, 40.0)
    };
    base.overlay(style);
    vec![
        view(
            BOX,
            Props {
                style: base.into(),
                hover_style: Overlay::new(hover),
                ..Props::default()
            },
        ),
        view(
            CHILD,
            styled(Style {
                grow: Some(number(1.0)),
                ..Style::default()
            }),
        ),
        append(BOX, CHILD),
        append(0, BOX),
    ]
}

/// What one recorded quad draws, in device pixels: GPUI splits a fill-less quad into
/// edge strips that keep its bounds, so each distinct quad is listed once.
#[derive(Debug, PartialEq)]
struct Drawn {
    background: Hsla,
    border: Color,
    widths: gpui::Edges<ScaledPixels>,
    radii: gpui::Corners<ScaledPixels>,
    style: gpui::BorderStyle,
}

fn drawn(window: &mut TestWindow) -> Vec<Drawn> {
    window.cx.update(|window, _| {
        window
            .painted_quads()
            .into_iter()
            .map(|quad| Drawn {
                background: quad.background.as_solid().unwrap_or_default(),
                border: rgba8(quad.border_color),
                widths: quad.border_widths,
                radii: quad.corner_radii,
                style: quad.border_style,
            })
            .fold(Vec::new(), |mut found, quad| {
                if !found.contains(&quad) {
                    found.push(quad);
                }
                found
            })
    })
}

/// The quad stroked in `INK`, which must be the only one.
fn border(window: &mut TestWindow) -> Drawn {
    let mut strokes: Vec<Drawn> = drawn(window)
        .into_iter()
        .filter(|quad| quad.border == INK)
        .collect();
    assert_eq!(strokes.len(), 1, "{strokes:?}");
    strokes.remove(0)
}

/// The box's fill quad, which must be the only one in `FILL`.
fn fill(window: &mut TestWindow) -> Drawn {
    let fill = crate::style::color(FILL);
    let mut fills: Vec<Drawn> = drawn(window)
        .into_iter()
        .filter(|quad| quad.background == fill)
        .collect();
    assert_eq!(fills.len(), 1, "{fills:?}");
    fills.remove(0)
}

fn device(window: &mut TestWindow, values: [f32; 4]) -> [ScaledPixels; 4] {
    let scale = window.cx.update(|window, _| window.scale_factor());
    values.map(|value| ScaledPixels(value * scale))
}

fn edges([top, right, bottom, left]: [ScaledPixels; 4]) -> gpui::Edges<ScaledPixels> {
    gpui::Edges {
        top,
        right,
        bottom,
        left,
    }
}

fn corners(
    [top_left, top_right, bottom_right, bottom_left]: [ScaledPixels; 4],
) -> gpui::Corners<ScaledPixels> {
    gpui::Corners {
        top_left,
        top_right,
        bottom_right,
        bottom_left,
    }
}

#[test]
fn a_bottom_only_border_strokes_one_side_and_shares_the_fill_corners() -> TestResult {
    let mut app = TestAppContext::single();
    let style = Style {
        border_width: Some(widths([0.0, 0.0, 3.0, 0.0])),
        border_radius: Some(radii([8.0, 8.0, 0.0, 0.0])),
        ..Style::default()
    };
    let mut window = TestWindow::new(&mut app, scene(&style, Style::default()))?;
    let stroke = border(&mut window);
    assert_eq!(
        stroke.widths,
        edges(device(&mut window, [0.0, 0.0, 3.0, 0.0]))
    );
    let rounded = corners(device(&mut window, [8.0, 8.0, 0.0, 0.0]));
    assert_eq!(stroke.radii, rounded);
    assert_eq!(stroke.style, gpui::BorderStyle::Solid);
    let fill = fill(&mut window);
    assert_eq!(fill.radii, rounded);
    assert_eq!(fill.widths, gpui::Edges::default());
    Ok(())
}

#[test]
fn each_corner_is_clamped_to_half_the_shorter_side_on_its_own() -> TestResult {
    let mut app = TestAppContext::single();
    let style = Style {
        border_width: Some(widths([1.0; 4])),
        border_radius: Some(radii([100.0, 4.0, 0.0, 30.0])),
        ..Style::default()
    };
    let mut window = TestWindow::new(&mut app, scene(&style, Style::default()))?;
    let clamped = corners(device(&mut window, [20.0, 4.0, 0.0, 20.0]));
    assert_eq!(border(&mut window).radii, clamped);
    assert_eq!(fill(&mut window).radii, clamped);
    Ok(())
}

#[test]
fn a_dashed_border_reaches_the_stroke_and_the_fill_as_gpui_div_draws_them() -> TestResult {
    let mut app = TestAppContext::single();
    let style = Style {
        border_width: Some(widths([2.0, 1.0, 2.0, 1.0])),
        border_style: Some(BorderStyle::Dashed),
        ..Style::default()
    };
    let mut window = TestWindow::new(&mut app, scene(&style, Style::default()))?;
    let stroke = border(&mut window);
    assert_eq!(stroke.style, gpui::BorderStyle::Dashed);
    assert_eq!(
        stroke.widths,
        edges(device(&mut window, [2.0, 1.0, 2.0, 1.0]))
    );
    assert_eq!(fill(&mut window).style, gpui::BorderStyle::Dashed);
    // Back to solid: a paint-only patch.
    window.commit(vec![Op::Patch {
        id: id(BOX),
        props: dekto_core::PropsPatch {
            style: dekto_core::Patch::Set(
                Style {
                    background: Some(FILL),
                    border_color: Some(INK),
                    border_width: Some(widths([2.0, 1.0, 2.0, 1.0])),
                    border_style: Some(BorderStyle::Solid),
                    ..sized(100.0, 40.0)
                }
                .into(),
            ),
            ..dekto_core::PropsPatch::default()
        },
    }])?;
    assert_eq!(border(&mut window).style, gpui::BorderStyle::Solid);
    Ok(())
}

#[test]
fn four_zero_sides_draw_no_stroke_and_one_wide_side_does() -> TestResult {
    let mut app = TestAppContext::single();
    let zero = Style {
        border_width: Some(widths([0.0; 4])),
        ..Style::default()
    };
    let mut window = TestWindow::new(&mut app, scene(&zero, Style::default()))?;
    assert!(
        drawn(&mut window).iter().all(|quad| quad.border != INK),
        "no side is wide, so no stroke"
    );
    let mut app = TestAppContext::single();
    let left = Style {
        border_width: Some(widths([0.0, 0.0, 0.0, 0.5])),
        ..Style::default()
    };
    let mut window = TestWindow::new(&mut app, scene(&left, Style::default()))?;
    assert_eq!(
        border(&mut window).widths,
        edges(device(&mut window, [0.0, 0.0, 0.0, 0.5]))
    );
    Ok(())
}

#[test]
fn each_side_insets_the_content_box_by_its_own_width() -> TestResult {
    let mut app = TestAppContext::single();
    let style = Style {
        border_width: Some(widths([1.0, 2.0, 3.0, 4.0])),
        ..Style::default()
    };
    let mut window = TestWindow::new(&mut app, scene(&style, Style::default()))?;
    let outer = window.bounds(BOX)?;
    let inner = window.bounds(CHILD)?;
    assert_eq!(inner.origin.x - outer.origin.x, px(4.0));
    assert_eq!(inner.origin.y - outer.origin.y, px(1.0));
    assert_eq!(inner.size.width, px(100.0 - 4.0 - 2.0));
    assert_eq!(inner.size.height, px(40.0 - 1.0 - 3.0));
    Ok(())
}

#[test]
fn an_overlay_side_lays_the_box_out_again_while_hovered() -> TestResult {
    let mut app = TestAppContext::single();
    let style = Style {
        border_width: Some(Edges::all(number(1.0))),
        ..Style::default()
    };
    // What JS sends for `hoverStyle: { borderBottomWidth: 2 }` over `borderWidth: 1`.
    let hover = Style {
        border_width: Some(widths([1.0, 1.0, 2.0, 1.0])),
        ..Style::default()
    };
    let mut window = TestWindow::new(&mut app, scene(&style, hover))?;
    assert_eq!(window.bounds(CHILD)?.size.height, px(38.0));
    window.hover((50.0, 20.0));
    assert_eq!(window.bounds(CHILD)?.size.height, px(37.0));
    assert_eq!(
        border(&mut window).widths,
        edges(device(&mut window, [1.0, 1.0, 2.0, 1.0]))
    );
    window.hover((300.0, 300.0));
    assert_eq!(window.bounds(CHILD)?.size.height, px(38.0));
    Ok(())
}

#[test]
fn an_overlay_that_sets_only_the_style_repaints_the_stroke_dashed() -> TestResult {
    let mut app = TestAppContext::single();
    let style = Style {
        border_width: Some(widths([2.0; 4])),
        ..Style::default()
    };
    let hover = Style {
        border_style: Some(BorderStyle::Dashed),
        ..Style::default()
    };
    let mut window = TestWindow::new(&mut app, scene(&style, hover))?;
    assert_eq!(border(&mut window).style, gpui::BorderStyle::Solid);
    window.hover((50.0, 20.0));
    assert_eq!(border(&mut window).style, gpui::BorderStyle::Dashed);
    window.hover((300.0, 300.0));
    assert_eq!(border(&mut window).style, gpui::BorderStyle::Solid);
    Ok(())
}
