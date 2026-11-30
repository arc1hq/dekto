//! Tooltip shaping, placement and paint through the production surface: the box is
//! drawn after everything else in the frame, records no hit region and is shaped once per showing.
use super::{Key, MAX_ROWS, Palette, Shaped, drawn_copy, layout_box};
use crate::application::Surface;
use crate::tests::{OpenActive, fixtures::append, id, support::contrast};
use gpui::{
    Bounds, Hsla, Modifiers, Pixels, Point, Quad, ScaledPixels, TestAppContext, VisualTestContext,
    WindowAppearance, point, px, size,
};
use std::{rc::Rc, time::Duration};
use tansy_core::{
    Accessibility, AccessibilityText, Batch, Finite, Kind, Layer, Length, ModalLayer, NonNegative,
    Op, PROTOCOL_VERSION, Patch, PopoverAlign, PopoverAnchor, PopoverInitialFocus, PopoverLayer,
    PopoverNavigation, PopoverSide, Props, PropsPatch, Style, Tree,
};

type TestResult = Result<(), Box<dyn std::error::Error>>;

type View = gpui::Entity<Surface>;

const OWNER: u64 = 65536;

const BELOW: u64 = 65537;

const LAYER: u64 = 65538;

fn sized(width: f64, height: f64) -> Style {
    let points = |value| Length::Points(NonNegative::new(value).expect("test length"));
    Style {
        width: Some(points(width)),
        height: Some(points(height)),
        ..Style::default()
    }
}

fn declaration(text: &str) -> Result<Accessibility, tansy_core::ValueError> {
    Ok(Accessibility {
        tooltip: AccessibilityText::new(text.to_owned())?,
        ..Accessibility::default()
    })
}

fn owner(text: &str, width: f64, height: f64) -> Result<Props, tansy_core::ValueError> {
    Ok(Props {
        style: sized(width, height).into(),
        accessibility: Some(Box::new(declaration(text)?)),
        ..Props::default()
    })
}

fn create(node: u64, props: Props) -> Op {
    Op::Create {
        id: id(node),
        kind: Kind::View(props),
    }
}

fn set_text(text: &str) -> Result<Op, tansy_core::ValueError> {
    Ok(Op::Patch {
        id: id(OWNER),
        props: PropsPatch {
            accessibility: Some(Box::new(Patch::Set(declaration(text)?))),
            ..PropsPatch::default()
        },
    })
}

fn window() -> (VisualTestContext, View) {
    let mut app = TestAppContext::single();
    let window = app.open_active_window(size(px(640.0), px(480.0)), |window, cx| {
        let mut tree = Tree::default();
        tree.add_root(id(0)).expect("test root");
        Surface::new(
            tree,
            id(0),
            crate::Options::default().background,
            Rc::new(|_| {}),
            window,
            cx,
        )
    });
    let view = window.root(&mut app).expect("new test window has a root");
    (VisualTestContext::from_window(window.into(), &app), view)
}

fn commit(cx: &mut VisualTestContext, view: &View, ops: Vec<Op>) -> TestResult {
    cx.update(|_, cx| {
        view.update(cx, |view, cx| {
            view.apply(
                Batch {
                    version: PROTOCOL_VERSION,
                    ops,
                },
                cx,
            )
        })
    })?;
    Ok(())
}

fn move_to(cx: &mut VisualTestContext, x: f32, y: f32) {
    cx.simulate_mouse_move(point(px(x), px(y)), None, Modifiers::default());
}

fn advance(cx: &mut VisualTestContext, milliseconds: u64) {
    cx.background_executor
        .advance_clock(Duration::from_millis(milliseconds));
    while cx.background_executor.tick() {}
    cx.run_until_parked();
}

/// Draws one more frame of an unchanged tree.
fn redraw(cx: &mut VisualTestContext) {
    cx.update(|window, cx| {
        window.refresh();
        window.draw(cx).clear(cx);
    });
}

/// Shows the tooltip of a lone owner at `(x, y)` after the full delay.
fn shown_at(
    text: &str,
    width: f64,
    height: f64,
    x: f32,
    y: f32,
) -> Result<(VisualTestContext, View), Box<dyn std::error::Error>> {
    let (mut cx, view) = window();
    commit(
        &mut cx,
        &view,
        vec![view_op(text, width, height)?, append(0, OWNER)],
    )?;
    move_to(&mut cx, x, y);
    advance(&mut cx, 500);
    Ok((cx, view))
}

fn view_op(text: &str, width: f64, height: f64) -> Result<Op, tansy_core::ValueError> {
    Ok(create(OWNER, owner(text, width, height)?))
}

/// The tooltip's quad in the latest scene, in logical points, with its scene order.
fn tooltip_quad(cx: &mut VisualTestContext) -> Option<(Bounds<Pixels>, Quad)> {
    cx.update(|window, _| {
        let scale = window.scale_factor();
        let mut found = window.painted_quads().into_iter().filter(super::painted);
        let quad = found.next()?;
        assert!(found.next().is_none(), "one tooltip box per frame");
        let logical = |value: ScaledPixels| px(value.0 / scale);
        Some((
            Bounds {
                origin: point(logical(quad.bounds.origin.x), logical(quad.bounds.origin.y)),
                size: size(
                    logical(quad.bounds.size.width),
                    logical(quad.bounds.size.height),
                ),
            },
            quad,
        ))
    })
}

fn tooltip_box(cx: &mut VisualTestContext) -> Result<Bounds<Pixels>, Box<dyn std::error::Error>> {
    tooltip_quad(cx)
        .map(|(bounds, _)| bounds)
        .ok_or_else(|| "no tooltip box was painted".into())
}

fn shapes(cx: &mut VisualTestContext, view: &View) -> u64 {
    cx.update(|_, cx| view.read(cx).renderer.counters.shapes)
}

fn drawn_last(cx: &mut VisualTestContext, view: &View) -> bool {
    cx.update(|_, cx| view.read(cx).renderer.tooltip_drawn_last())
}

/// The memo's kept lines and rows, read from the shown tooltip.
fn memo_rows(cx: &mut VisualTestContext, view: &View) -> Option<(usize, usize)> {
    cx.update(|_, cx| {
        view.update(cx, |view, _| {
            let shown = view.renderer.tooltip.as_deref_mut()?.shown_mut()?;
            let shaped = shown.shaped.as_deref()?;
            let rows = shaped
                .lines
                .iter()
                .map(|line| line.wrap_boundaries().len() + 1)
                .sum();
            Some((shaped.lines.len(), rows))
        })
    })
}

#[test]
fn box_sits_bottom_start_below_the_frozen_pointer_point() -> TestResult {
    let (mut cx, view) = shown_at("Bold (⌘B)", 200.0, 100.0, 10.0, 10.0)?;
    let first = tooltip_box(&mut cx)?;
    assert_eq!(first.origin, point(px(10.0), px(28.0)));
    assert!(first.size.width > px(16.0) && first.size.height > px(8.0));
    assert!(drawn_last(&mut cx, &view));
    move_to(&mut cx, 150.0, 80.0);
    assert_eq!(
        cx.update(|_, cx| view
            .read(cx)
            .renderer
            .shown_tooltip()
            .map(|(owner, _)| owner)),
        Some(id(OWNER))
    );
    assert_eq!(
        tooltip_box(&mut cx)?,
        first,
        "the point is frozen at show time"
    );
    Ok(())
}

#[test]
fn a_one_line_box_is_as_tall_as_appkits_11_point_tooltip() -> TestResult {
    // desk-1 measured a real NSToolTip 19 pt tall, rim included; its font,
    // `NSFont.toolTipsFont(ofSize: 0)`, is 11 pt.
    assert_eq!(super::FONT_SIZE, px(11.0));
    let (mut cx, _) = shown_at("Bold (⌘B)", 200.0, 100.0, 10.0, 10.0)?;
    assert_eq!(tooltip_box(&mut cx)?.size.height, px(19.0));
    Ok(())
}

#[test]
fn box_flips_above_near_the_bottom_edge_and_snaps_at_the_right_edge() -> TestResult {
    let (mut cx, _) = shown_at("near the bottom", 640.0, 480.0, 10.0, 470.0)?;
    let flipped = tooltip_box(&mut cx)?;
    assert_eq!(flipped.origin.x, px(10.0));
    assert_eq!(flipped.bottom(), px(470.0 - 18.0));
    let (mut cx, _) = shown_at("near the right edge", 640.0, 480.0, 635.0, 10.0)?;
    let snapped = tooltip_box(&mut cx)?;
    assert_eq!(snapped.right(), px(640.0));
    assert_eq!(snapped.origin.y, px(28.0));
    Ok(())
}

#[test]
fn box_larger_than_the_window_goes_top_left_and_a_zero_window_draws_nothing() -> TestResult {
    let long = "word ".repeat(400);
    let (mut cx, view) = shown_at(&long, 640.0, 480.0, 30.0, 20.0)?;
    cx.simulate_resize(size(px(120.0), px(60.0)));
    cx.run_until_parked();
    redraw(&mut cx);
    assert_eq!(
        tooltip_box(&mut cx)?,
        Bounds {
            origin: point(px(0.0), px(0.0)),
            size: size(px(120.0), px(60.0)),
        }
    );
    cx.simulate_resize(size(px(0.0), px(0.0)));
    cx.run_until_parked();
    redraw(&mut cx);
    assert!(tooltip_quad(&mut cx).is_none());
    assert!(!drawn_last(&mut cx, &view));
    Ok(())
}

#[test]
fn placement_arithmetic_rounds_to_device_pixels_and_survives_degenerate_windows() {
    let window = Bounds {
        origin: point(px(0.0), px(0.0)),
        size: size(px(640.0), px(480.0)),
    };
    let text = size(px(50.3), px(14.0));
    let placed = layout_box(text, point(px(10.3), px(20.2)), window, 2.0);
    assert_eq!(placed.origin, point(px(10.5), px(38.0)));
    assert_eq!(placed.size, size(px(66.5), px(20.0)));
    for empty in [
        Bounds::default(),
        Bounds {
            origin: point(px(5.0), px(5.0)),
            size: size(px(0.0), px(300.0)),
        },
    ] {
        let placed = layout_box(text, point(px(10.0), px(10.0)), empty, 1.0);
        assert_eq!(placed.size.width, px(0.0));
        assert!(f32::from(placed.origin.x).is_finite() && f32::from(placed.origin.y).is_finite());
    }
}

/// A layer root child holding the owner, so the box must outrank the layer's quads.
fn layered(layer: Layer) -> TestResult {
    let (mut cx, view) = window();
    commit(
        &mut cx,
        &view,
        vec![
            view_op("over the layer", 100.0, 40.0)?,
            create(
                BELOW,
                Props {
                    style: Style {
                        background: Some(tansy_core::Color::from([0, 0, 255, 255])),
                        ..sized(640.0, 480.0)
                    }
                    .into(),
                    ..Props::default()
                },
            ),
            append(0, BELOW),
            create(
                LAYER,
                Props {
                    view: layer.into(),
                    style: Style {
                        background: Some(tansy_core::Color::from([255, 0, 0, 255])),
                        ..sized(300.0, 300.0)
                    }
                    .into(),
                    ..Props::default()
                },
            ),
            append(LAYER, OWNER),
            append(0, LAYER),
        ],
    )?;
    let owner = cx
        .update(|_, cx| view.read(cx).renderer.painted_bounds(id(OWNER)))
        .ok_or("owner not painted")?;
    move_to(
        &mut cx,
        f32::from(owner.origin.x) + 5.0,
        f32::from(owner.origin.y) + 5.0,
    );
    advance(&mut cx, 500);
    assert!(drawn_last(&mut cx, &view));
    let (bounds, _) = tooltip_quad(&mut cx).ok_or("no tooltip box")?;
    // The scene sorts quads stably by order and draws equal orders (one layer) in
    // array order, so the box is on top when it follows every quad it overlaps.
    let (overlapped, after) = cx.update(|window, _| {
        let scaled = bounds.scale(window.scale_factor());
        let quads = window.painted_quads();
        let position = quads.iter().position(super::painted);
        let overlapping: Vec<_> = quads
            .iter()
            .enumerate()
            .filter(|(_, quad)| !super::painted(quad) && quad.bounds.intersects(&scaled))
            .map(|(index, _)| index)
            .collect();
        (
            overlapping.len(),
            position.is_some_and(|tooltip| overlapping.iter().all(|&index| index < tooltip)),
        )
    });
    assert!(
        overlapped >= 2,
        "the box overlaps the layer and the content below"
    );
    assert!(after, "the box is drawn after everything it overlaps");
    Ok(())
}

#[test]
fn box_is_drawn_after_a_modal_and_after_a_popover() -> TestResult {
    layered(Layer::Modal(ModalLayer::default()))?;
    layered(Layer::Popover(PopoverLayer {
        anchor: PopoverAnchor::Point([Finite::new(20.0)?, Finite::new(20.0)?]),
        side: PopoverSide::Bottom,
        align: PopoverAlign::Start,
        offset: NonNegative::ZERO,
        match_width: false,
        navigation: PopoverNavigation::Tab,
        initial_focus: PopoverInitialFocus::First,
    }))
}

#[test]
fn box_records_no_hit_region_so_its_area_hits_what_is_below() -> TestResult {
    let (mut cx, view) = window();
    commit(
        &mut cx,
        &view,
        vec![
            view_op("tip", 100.0, 40.0)?,
            append(0, OWNER),
            create(
                BELOW,
                Props {
                    style: sized(640.0, 440.0).into(),
                    hover_style: tansy_core::Overlay::new(Style {
                        background: Some(tansy_core::Color::from([0, 255, 0, 255])),
                        ..Style::default()
                    }),
                    ..Props::default()
                },
            ),
            append(0, BELOW),
        ],
    )?;
    move_to(&mut cx, 10.0, 10.0);
    let pending = cx.update(|_, cx| view.read(cx).renderer.hits.region_count());
    advance(&mut cx, 500);
    let tooltip = tooltip_box(&mut cx)?;
    let inside = Point {
        x: tooltip.origin.x + px(2.0),
        y: tooltip.bottom() - px(2.0),
    };
    assert!(inside.y > px(40.0), "the probe is over the lower sibling");
    let (regions, target) = cx.update(|_, cx| {
        view.update(cx, |view, _| {
            (
                view.renderer.hits.region_count(),
                view.renderer.hits.hover_target(inside),
            )
        })
    });
    assert_eq!(regions, pending);
    assert_eq!(target, Some(id(BELOW)));
    Ok(())
}

#[test]
fn a_shown_tooltip_is_shaped_once_over_a_hundred_frames() -> TestResult {
    let (mut cx, view) = window();
    commit(
        &mut cx,
        &view,
        vec![view_op("shaped once", 100.0, 40.0)?, append(0, OWNER)],
    )?;
    move_to(&mut cx, 10.0, 10.0);
    let before = shapes(&mut cx, &view);
    advance(&mut cx, 500);
    for _ in 0..100 {
        redraw(&mut cx);
    }
    assert_eq!(shapes(&mut cx, &view) - before, 1);
    assert!(drawn_last(&mut cx, &view));
    Ok(())
}

#[test]
fn text_and_scale_changes_reshape_once_each() -> TestResult {
    let (mut cx, view) = shown_at("short", 100.0, 40.0, 10.0, 10.0)?;
    let narrow = tooltip_box(&mut cx)?;
    let before = shapes(&mut cx, &view);
    commit(
        &mut cx,
        &view,
        vec![set_text("a much longer tooltip text")?],
    )?;
    for _ in 0..10 {
        redraw(&mut cx);
    }
    assert_eq!(shapes(&mut cx, &view) - before, 1);
    let wide = tooltip_box(&mut cx)?;
    assert!(wide.size.width > narrow.size.width);
    assert_eq!(
        wide.origin, narrow.origin,
        "a text change keeps the frozen point"
    );
    assert_eq!(
        cx.update(|window, _| window.scale_factor()).to_bits(),
        2.0_f32.to_bits()
    );
    cx.simulate_scale_factor_change(1.0);
    cx.run_until_parked();
    for _ in 0..10 {
        redraw(&mut cx);
    }
    assert_eq!(shapes(&mut cx, &view) - before, 2);
    assert!(tooltip_quad(&mut cx).is_some());
    Ok(())
}

/// The first line of the shown tooltip's memo.
fn memo_text(cx: &mut VisualTestContext, view: &View) -> Option<String> {
    cx.update(|_, cx| {
        view.update(cx, |view, _| {
            let shown = view.renderer.tooltip.as_deref_mut()?.shown_mut()?;
            shown
                .shaped
                .as_deref()?
                .lines
                .first()
                .map(|line| line.text.to_string())
        })
    })
}

#[test]
fn a_text_change_reshapes_on_the_next_frame_even_at_a_reused_address() -> TestResult {
    let (mut cx, view) = shown_at("first", 100.0, 40.0, 10.0, 10.0)?;
    assert_eq!(memo_text(&mut cx, &view), Some("first".to_owned()));
    let before = shapes(&mut cx, &view);
    cx.update(|_, cx| {
        view.update(cx, |view, cx| {
            view.apply(
                Batch {
                    version: PROTOCOL_VERSION,
                    ops: vec![set_text("other")?],
                },
                cx,
            )?;
            // Before any paint, make the old shaping's key match the new text exactly,
            // as if the allocator had reused the freed address: same owner, length and
            // scale, and now the same address.
            let content =
                super::text_of(&view.tree, id(OWNER)).ok_or("the owner keeps its tooltip text")?;
            let shown = view
                .renderer
                .tooltip
                .as_deref_mut()
                .and_then(super::super::interaction::Tooltip::shown_mut)
                .ok_or("the same owner stays shown across a text change")?;
            let shaped = shown
                .shaped
                .as_deref_mut()
                .ok_or("the commit leaves the old shaping for the next paint")?;
            assert_eq!(shaped.key.length, content.len());
            shaped.key.address = content.as_ptr().addr();
            Ok::<_, Box<dyn std::error::Error>>(())
        })
    })?;
    redraw(&mut cx);
    assert_eq!(
        shapes(&mut cx, &view) - before,
        1,
        "a matching key on a stale memo is still a miss"
    );
    assert_eq!(memo_text(&mut cx, &view), Some("other".to_owned()));
    assert!(drawn_last(&mut cx, &view));
    for _ in 0..10 {
        redraw(&mut cx);
    }
    assert_eq!(
        shapes(&mut cx, &view) - before,
        1,
        "the replacing paint clears the stale mark"
    );
    Ok(())
}

#[test]
fn hostile_texts_stay_within_twenty_rows_and_are_shaped_once() -> TestResult {
    let long = "x".repeat(tansy_core::MAX_ACCESSIBILITY_TEXT_BYTES);
    let words = "ab ".repeat(tansy_core::MAX_ACCESSIBILITY_TEXT_BYTES / 3);
    let newlines = format!("a{}", "\n".repeat(4_000));
    for text in [long, words, newlines] {
        let (mut cx, view) = window();
        commit(
            &mut cx,
            &view,
            vec![view_op(&text, 640.0, 480.0)?, append(0, OWNER)],
        )?;
        move_to(&mut cx, 10.0, 10.0);
        let before = shapes(&mut cx, &view);
        advance(&mut cx, 500);
        for _ in 0..100 {
            redraw(&mut cx);
        }
        assert_eq!(shapes(&mut cx, &view) - before, 1);
        let (lines, rows) = memo_rows(&mut cx, &view).ok_or("no memo")?;
        assert!(
            lines <= MAX_ROWS && rows <= 2 * MAX_ROWS,
            "{lines} lines, {rows} rows"
        );
        let tooltip = tooltip_box(&mut cx)?;
        assert!(tooltip.size.width <= px(300.0 + 16.0));
        let line_height = cx.update(|window, _| {
            px(
                crate::retained::layout::device(super::LINE_HEIGHT, window.scale_factor())
                    / window.scale_factor(),
            )
        });
        assert!(tooltip.size.height <= line_height * MAX_ROWS + px(8.0) + px(1.0));
    }
    Ok(())
}

#[test]
fn line_clamp_alone_does_not_bound_hard_lines() {
    let (mut cx, _) = window();
    let text = format!("a{}", "\n".repeat(4_000));
    let lines = cx.update(|window, _| {
        window
            .text_system()
            .shape_text(
                text.into(),
                px(12.0),
                &[gpui::TextRun {
                    len: 4_001,
                    ..gpui::TextRun::default()
                }],
                Some(px(300.0)),
                Some(MAX_ROWS),
            )
            .map(|lines| lines.len())
    });
    assert_eq!(
        lines.ok(),
        Some(4_001),
        "GPUI shapes every hard line despite the clamp"
    );
}

#[test]
fn the_drawn_copy_ends_before_the_twentieth_newline() {
    assert_eq!(drawn_copy("plain"), "plain");
    let nineteen = "a\n".repeat(19);
    assert_eq!(drawn_copy(&nineteen), nineteen);
    let many = "a\n".repeat(30);
    let drawn = drawn_copy(&many);
    assert_eq!(drawn.matches('\n').count(), MAX_ROWS - 1);
    assert_eq!(drawn.split('\n').count(), MAX_ROWS);
    assert_eq!(drawn_copy(&"\n".repeat(4_000)).len(), MAX_ROWS - 1);
}

#[test]
fn a_shaping_failure_draws_nothing_and_is_not_retried_per_frame() -> TestResult {
    let (mut cx, view) = shown_at("fails", 100.0, 40.0, 10.0, 10.0)?;
    assert!(tooltip_quad(&mut cx).is_some());
    cx.update(|_, cx| {
        view.update(cx, |view, _| {
            if let Some(shown) = view
                .renderer
                .tooltip
                .as_deref_mut()
                .and_then(super::super::interaction::Tooltip::shown_mut)
                && let Some(shaped) = shown.shaped.as_deref()
            {
                let key: Key = shaped.key;
                *shown.shaped = Some(Box::new(Shaped::new(key, "fails", None, px(14.0))));
            }
        });
    });
    let before = shapes(&mut cx, &view);
    for _ in 0..10 {
        redraw(&mut cx);
    }
    assert!(tooltip_quad(&mut cx).is_none());
    assert!(!drawn_last(&mut cx, &view));
    assert_eq!(shapes(&mut cx, &view), before);
    assert_eq!(
        cx.update(|_, cx| view
            .read(cx)
            .renderer
            .shown_tooltip()
            .map(|(owner, _)| owner)),
        Some(id(OWNER)),
        "the tooltip stays shown, with an empty box that is not drawn"
    );
    Ok(())
}

#[test]
fn redraw_tooltip_deadline_draws_without_input() -> TestResult {
    let (mut cx, view) = window();
    commit(
        &mut cx,
        &view,
        vec![view_op("Delayed", 100.0, 40.0)?, append(0, OWNER)],
    )?;
    move_to(&mut cx, 10.0, 10.0);
    let before = cx.update(|_, cx| view.read(cx).renderer.frames());
    advance(&mut cx, 499);
    assert_eq!(cx.update(|_, cx| view.read(cx).renderer.frames()), before);
    advance(&mut cx, 1);
    assert_eq!(
        cx.update(|_, cx| view.read(cx).renderer.frames()),
        before + 1
    );
    assert!(tooltip_quad(&mut cx).is_some());
    Ok(())
}

/// Logical bounds of the tooltip boxes in the latest scene painted in `palette`'s fill
/// and border.
fn boxes_in(cx: &mut VisualTestContext, palette: Palette) -> Vec<Bounds<Pixels>> {
    let colors = palette.colors();
    cx.update(|window, _| {
        let scale = window.scale_factor();
        window
            .painted_quads()
            .iter()
            .filter(|quad| {
                quad.background.as_solid() == Some(colors.background)
                    && quad.border_color == colors.border
                    && quad.corner_radii.top_left > ScaledPixels(0.0)
            })
            .map(|quad| {
                let logical = |value: ScaledPixels| px(value.0 / scale);
                Bounds {
                    origin: point(logical(quad.bounds.origin.x), logical(quad.bounds.origin.y)),
                    size: size(
                        logical(quad.bounds.size.width),
                        logical(quad.bounds.size.height),
                    ),
                }
            })
            .collect()
    })
}

/// The palette the shown tooltip's lines were shaped in: its ink.
fn memo_palette(cx: &mut VisualTestContext, view: &View) -> Option<Palette> {
    cx.update(|_, cx| {
        view.read(cx)
            .renderer
            .tooltip
            .as_deref()?
            .shown_shape()
            .map(|shaped| shaped.key.palette)
    })
}

/// sRGB channels and alpha in 8-bit levels, rounded, as bits: a pin reads like the
/// probe that measured it.
fn levels(color: Hsla) -> [u32; 4] {
    let rgba = gpui::Rgba::from(color);
    [rgba.r, rgba.g, rgba.b, rgba.a].map(|channel| (channel * 255.0).round().to_bits())
}

fn bits(levels: [f32; 4]) -> [u32; 4] {
    levels.map(f32::to_bits)
}

#[test]
fn the_palette_follows_the_window_appearance_and_light_takes_the_appkit_fill() {
    assert_eq!(Palette::of(WindowAppearance::Light), Palette::Light);
    assert_eq!(Palette::of(WindowAppearance::VibrantLight), Palette::Light);
    assert_eq!(Palette::of(WindowAppearance::Dark), Palette::Dark);
    assert_eq!(Palette::of(WindowAppearance::VibrantDark), Palette::Dark);
    // Light: AppKit's NSToolTip fill as desk-1 measured it on screen (233), its 191 rim
    // and the flat 70 its glyph stems reach on that fill (desk-3), about 7.8:1.
    let light = Palette::Light.colors();
    assert_eq!(levels(light.background), bits([233.0, 233.0, 233.0, 255.0]));
    assert_eq!(levels(light.border), bits([191.0, 191.0, 191.0, 255.0]));
    assert_eq!(levels(light.text), bits([70.0, 70.0, 70.0, 255.0]));
    let ratio = contrast(light.text, light.background);
    // WCAG AA for body text.
    assert!(ratio >= 4.5, "Light: {ratio}");
    assert!((7.7..7.9).contains(&ratio), "Light: {ratio}");
    // Dark: the `.toolTip` material over the Dark window colour, the Dark separator and
    // the flat 233 AppKit's Dark glyph stems reach (desk-4), about 12.3:1.
    let dark = Palette::Dark.colors();
    assert_eq!(levels(dark.background), bits([39.0, 39.0, 39.0, 255.0]));
    assert_eq!(levels(dark.border), bits([255.0, 255.0, 255.0, 25.0]));
    assert_eq!(levels(dark.text), bits([233.0, 233.0, 233.0, 255.0]));
    let ratio = contrast(dark.text, dark.background);
    assert!(ratio >= 4.5, "Dark: {ratio}");
    assert!((12.2..12.4).contains(&ratio), "Dark: {ratio}");
}

/// Records `appearance` on the renderer as the appearance lane would, without the
/// surface's redraw request; the caller draws.
fn record_appearance(cx: &mut VisualTestContext, view: &View, appearance: WindowAppearance) {
    cx.update(|_, cx| {
        view.update(cx, |view, _| {
            view.renderer.set_tooltip_appearance(appearance)
        });
    });
}

#[test]
fn a_shown_tooltip_follows_each_flip_and_reshapes_once_in_the_new_ink() -> TestResult {
    let (mut cx, view) = shown_at("Bold (⌘B)", 200.0, 100.0, 10.0, 10.0)?;
    let first = tooltip_box(&mut cx)?;
    assert_eq!(boxes_in(&mut cx, Palette::Light), [first]);
    assert_eq!(boxes_in(&mut cx, Palette::Dark), []);
    assert_eq!(memo_palette(&mut cx, &view), Some(Palette::Light));
    let mut expected_shapes = shapes(&mut cx, &view);
    for (appearance, palette, other) in [
        (WindowAppearance::Dark, Palette::Dark, Palette::Light),
        (
            WindowAppearance::VibrantLight,
            Palette::Light,
            Palette::Dark,
        ),
        (WindowAppearance::VibrantDark, Palette::Dark, Palette::Light),
        (WindowAppearance::Light, Palette::Light, Palette::Dark),
    ] {
        record_appearance(&mut cx, &view, appearance);
        redraw(&mut cx);
        expected_shapes += 1;
        assert_eq!(shapes(&mut cx, &view), expected_shapes, "{appearance:?}");
        assert_eq!(memo_palette(&mut cx, &view), Some(palette));
        // The same box at the frozen point, in the new colours only.
        assert_eq!(boxes_in(&mut cx, palette), [first], "{appearance:?}");
        assert_eq!(boxes_in(&mut cx, other), [], "{appearance:?}");
        assert!(drawn_last(&mut cx, &view));
        for _ in 0..10 {
            redraw(&mut cx);
        }
        assert_eq!(
            shapes(&mut cx, &view),
            expected_shapes,
            "one shaping per flip"
        );
    }
    Ok(())
}

/// `Appearance.setColorScheme`'s main-thread step recolours a shown tooltip, as a
/// system switch does.
#[test]
fn a_forced_appearance_recolours_a_shown_tooltip() -> TestResult {
    let (mut cx, view) = shown_at("Bold (⌘B)", 200.0, 100.0, 10.0, 10.0)?;
    let first = tooltip_box(&mut cx)?;
    let window = cx
        .update(|window, _| window.window_handle())
        .downcast::<Surface>()
        .expect("a surface window");
    cx.cx.update(|cx| {
        crate::appearance::apply(window, Some(tansy_core::ColorScheme::Dark), cx);
    });
    redraw(&mut cx);
    assert_eq!(boxes_in(&mut cx, Palette::Dark), [first]);
    assert_eq!(boxes_in(&mut cx, Palette::Light), []);
    assert_eq!(memo_palette(&mut cx, &view), Some(Palette::Dark));
    Ok(())
}

#[test]
fn the_appearance_lane_records_the_window_palette_and_redraws_for_it() -> TestResult {
    let (mut cx, view) = shown_at("Bold (⌘B)", 200.0, 100.0, 10.0, 10.0)?;
    let first = tooltip_box(&mut cx)?;
    record_appearance(&mut cx, &view, WindowAppearance::Dark);
    redraw(&mut cx);
    assert_eq!(boxes_in(&mut cx, Palette::Dark), [first]);
    let refresh = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| {
            view.update(cx, |surface, cx| {
                surface.refresh_selection_colors(window, cx);
            });
        });
        cx.run_until_parked();
    };
    let frames = |cx: &mut VisualTestContext| cx.update(|_, cx| view.read(cx).renderer.frames());
    let before = frames(&mut cx);
    // The test window is Light: the lane records it and asks for the frame that shows it.
    refresh(&mut cx);
    assert_eq!(frames(&mut cx), before + 1);
    assert_eq!(boxes_in(&mut cx, Palette::Light), [first]);
    assert_eq!(boxes_in(&mut cx, Palette::Dark), []);
    assert_eq!(memo_palette(&mut cx, &view), Some(Palette::Light));
    // Nothing changed: no frame.
    refresh(&mut cx);
    assert_eq!(frames(&mut cx), before + 1);
    Ok(())
}
