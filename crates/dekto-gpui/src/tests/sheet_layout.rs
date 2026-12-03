//! Sheet panel layout, centred placement, backdrop and outside pointer (SH-3).
use crate::headless::Headless;
use crate::tests::{fixtures::*, *};
use dekto_core::{
    Color, Cursor, Edges, Finite, Layer, MarginEdge, Overlay, SheetLayer, SignedLength,
};
use std::{cell::RefCell, time::Duration};

const PAGE: u64 = 65_536;
const SHEET: u64 = 65_537;
const CHILD: u64 = 65_538;
const LABEL: u64 = 65_539;
const LABEL_TEXT: u64 = 65_540;
const LATE_SHEET: u64 = 65_541;

const RED: [u8; 4] = [255, 0, 0, 255];
const BLUE: [u8; 4] = [0, 0, 255, 255];

fn sheet(style: Style) -> Props {
    Props {
        view: Layer::Sheet(SheetLayer { open: true }).into(),
        style: style.into(),
        ..Props::default()
    }
}

fn percent(value: f64) -> Result<dekto_core::Length, Box<dyn Error>> {
    Ok(dekto_core::Length::Percent(NonNegative::new(value)?))
}

/// Applies `ops`, then lets any sheet entry they start finish and draws it.
fn apply(native: &mut Headless, ops: Vec<Op>) -> TestResult {
    native.handle().submit(batch(ops))?;
    native.apply_next()?;
    native.advance_clock(250);
    native.render_pass();
    Ok(())
}

/// Painted `(x, y, width, height)` of `node` in logical points.
fn placed(native: &mut Headless, node: u64) -> Result<(f32, f32, f32, f32), Box<dyn Error>> {
    let bounds = native
        .painted_bounds(id(node))
        .ok_or("node was not painted")?;
    Ok((bounds.x, bounds.y, bounds.width, bounds.height))
}

/// A 640 by 480 headless window holding one open sheet styled `style`.
fn window_with(style: Style) -> Result<Headless, Box<dyn Error>> {
    let mut native = Headless::new()?;
    apply(
        &mut native,
        vec![view(SHEET, sheet(style)), append(0, SHEET)],
    )?;
    Ok(native)
}

/// The content mask of the first blue fill in the latest scene, in device pixels.
fn blue_mask(native: &mut Headless) -> Option<gpui::Bounds<gpui::ScaledPixels>> {
    native.read_window(|window| {
        window
            .painted_quads()
            .into_iter()
            .find(|quad| quad.background == gpui::Hsla::from(gpui::rgb(0x0000_00ff)).into())
            .map(|quad| quad.content_mask.bounds)
    })
}

/// The 640 by 480 window minus the 20 point margins, in device pixels.
fn margin_box(native: &mut Headless) -> gpui::Bounds<gpui::ScaledPixels> {
    let scale = native.read_window(gpui::Window::scale_factor);
    gpui::Bounds {
        origin: gpui::point(gpui::px(20.0), gpui::px(20.0)),
        size: gpui::size(gpui::px(600.0), gpui::px(440.0)),
    }
    .scale(scale)
}

/// The headless window in device pixels.
fn device_window(native: &mut Headless) -> gpui::Size<f32> {
    let scale = native.read_window(gpui::Window::scale_factor);
    gpui::size(640.0 * scale, 480.0 * scale)
}

// Headless changes the window scale only under test-support.
#[cfg(feature = "test-support")]
#[test]
fn panel_is_centred_on_both_axes_and_rounded_to_device_pixels() -> TestResult {
    let mut native = window_with(sized(200.0, 100.0))?;
    assert_eq!(placed(&mut native, SHEET)?, (220.0, 190.0, 200.0, 100.0));
    // (640 - 201) / 2 = 219.5 and (480 - 101) / 2 = 189.5 round to whole pixels at 1x.
    let mut native = window_with(sized(201.0, 101.0))?;
    native.set_scale_factor(1.0)?;
    native.render_pass();
    assert_eq!(placed(&mut native, SHEET)?, (220.0, 190.0, 201.0, 101.0));
    // At 2x the same half point is a whole device pixel and is kept.
    native.set_scale_factor(2.0)?;
    native.render_pass();
    assert_eq!(placed(&mut native, SHEET)?, (219.5, 189.5, 201.0, 101.0));
    Ok(())
}

#[test]
fn declared_width_min_and_max_are_honoured_under_the_window_cap() -> TestResult {
    let cases = [
        (sized(300.0, 100.0), (170.0, 190.0, 300.0, 100.0)),
        (
            Style {
                max_width: Some(points(250.0)),
                ..sized(300.0, 100.0)
            },
            (195.0, 190.0, 250.0, 100.0),
        ),
        (
            Style {
                min_width: Some(points(150.0)),
                ..sized(100.0, 100.0)
            },
            (245.0, 190.0, 150.0, 100.0),
        ),
        // A percentage maximum resolves against the window.
        (
            Style {
                max_width: Some(percent(50.0)?),
                ..sized(400.0, 100.0)
            },
            (160.0, 190.0, 320.0, 100.0),
        ),
        // A declared size larger than the window minus the margins is capped to it.
        (sized(2000.0, 2000.0), (20.0, 20.0, 600.0, 440.0)),
        // A declared maximum above the cap is capped too.
        (
            Style {
                max_width: Some(points(5000.0)),
                ..sized(2000.0, 100.0)
            },
            (20.0, 190.0, 600.0, 100.0),
        ),
    ];
    for (style, expected) in cases {
        let mut native = window_with(style)?;
        assert_eq!(placed(&mut native, SHEET)?, expected);
    }
    Ok(())
}

#[test]
fn content_larger_than_the_cap_is_capped_and_clipped() -> TestResult {
    let mut native = Headless::new()?;
    apply(
        &mut native,
        vec![
            view(SHEET, sheet(Style::default())),
            append(0, SHEET),
            view(
                CHILD,
                styled(Style {
                    shrink: Some(NonNegative::new(0.0)?),
                    background: Some(Color::from(BLUE)),
                    ..sized(100.0, 1000.0)
                }),
            ),
            append(SHEET, CHILD),
        ],
    )?;
    assert_eq!(placed(&mut native, SHEET)?, (270.0, 20.0, 100.0, 440.0));
    assert_eq!(placed(&mut native, CHILD)?, (270.0, 20.0, 100.0, 1000.0));
    // The child's fill is clipped to the window minus the margins.
    assert_eq!(blue_mask(&mut native), Some(margin_box(&mut native)));
    Ok(())
}

#[test]
fn oversize_minimum_clamps_to_the_margins_and_clips() -> TestResult {
    let mut native = window_with(Style {
        min_width: Some(points(700.0)),
        min_height: Some(points(500.0)),
        background: Some(Color::from(BLUE)),
        ..sized(100.0, 100.0)
    })?;
    assert_eq!(placed(&mut native, SHEET)?, (20.0, 20.0, 700.0, 500.0));
    assert_eq!(blue_mask(&mut native), Some(margin_box(&mut native)));
    Ok(())
}

#[test]
fn declared_margin_inset_and_position_are_ignored() -> TestResult {
    let inset = SignedLength::Points(Finite::new(100.0)?);
    for edge in [MarginEdge::from(Finite::new(50.0)?), MarginEdge::Auto] {
        let mut native = window_with(Style {
            margin: Some(Edges::from([edge; 4])),
            inset: Some(Edges {
                top: inset,
                right: SignedLength::Auto,
                bottom: SignedLength::Auto,
                left: inset,
            }),
            position: Some(dekto_core::Position::Relative),
            ..sized(200.0, 100.0)
        })?;
        assert_eq!(placed(&mut native, SHEET)?, (220.0, 190.0, 200.0, 100.0));
    }
    Ok(())
}

#[test]
fn outside_pointer_takes_hover_and_press_without_events_or_focus_change() -> TestResult {
    let mut native = Headless::new()?;
    let control = Props {
        focusable: true,
        press: true,
        style: sized(80.0, 30.0).into(),
        ..Props::default()
    };
    let mut panel = sheet(Style {
        cursor: Some(Cursor::Pointer),
        ..sized(200.0, 100.0)
    });
    panel.focusable = true;
    panel.press = true;
    panel.hover_style = Overlay::new(Style {
        background: Some(Color::from(BLUE)),
        ..Style::default()
    });
    apply(
        &mut native,
        vec![
            view(PAGE, control.clone()),
            append(0, PAGE),
            view(SHEET, panel),
            append(0, SHEET),
            view(CHILD, control),
            append(SHEET, CHILD),
        ],
    )?;
    // The focusable layer takes initial focus; Tab moves it to the child.
    native.key("tab", dekto_core::Modifiers::default(), true, false);
    native.key("tab", dekto_core::Modifiers::default(), false, false);
    assert!(
        native
            .take_events()
            .iter()
            .any(|event| event.kind == EventKind::Focus && event.node == id(CHILD))
    );
    for outside in [(5.0, 5.0), (600.0, 450.0), (230.0, 300.0)] {
        native.move_pointer(outside);
        assert!(native.hovered().is_empty());
        assert_eq!(native.cursor(), Cursor::Default);
        native.press_down(outside);
        native.release(outside);
        let events = native.take_events();
        assert!(
            events.is_empty(),
            "outside press at {outside:?}: {events:?}"
        );
    }
    // Inside, the placed panel and its child take the pointer as usual.
    native.move_pointer((260.0, 205.0));
    assert!(native.hovered().contains(&id(CHILD)));
    assert_eq!(native.cursor(), Cursor::Pointer);
    native.press_down((260.0, 205.0));
    native.release((260.0, 205.0));
    assert!(
        native
            .take_events()
            .iter()
            .any(|event| event.kind == EventKind::Press && event.node == id(CHILD))
    );
    Ok(())
}

#[test]
fn context_press_outside_resolves_to_nothing() -> TestResult {
    let mut app = TestAppContext::single();
    let (view, cx) = app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    let mut panel = sheet(sized(200.0, 100.0));
    panel.context_menu = true;
    commit(
        cx,
        &view,
        vec![super::fixtures::view(SHEET, panel), append(0, SHEET)],
    )?;
    let centre = painted(cx, &view, id(SHEET))
        .ok_or("sheet not painted")?
        .center();
    let target = |cx: &mut gpui::VisualTestContext, at: gpui::Point<gpui::Pixels>| {
        cx.update(|_, cx| view.update(cx, |surface, _| surface.renderer.context_target_at(at)))
    };
    assert_eq!(target(cx, gpui::point(gpui::px(5.0), gpui::px(5.0))), None);
    assert_eq!(target(cx, centre), Some(id(SHEET)));
    Ok(())
}

/// The index of the first quad in `quads` whose fill is solid `color`.
fn quad_of(quads: &[gpui::Quad], color: [u8; 4]) -> Option<usize> {
    let [red, green, blue, alpha] = color;
    let rgba = gpui::Rgba {
        r: f32::from(red) / 255.0,
        g: f32::from(green) / 255.0,
        b: f32::from(blue) / 255.0,
        a: f32::from(alpha) / 255.0,
    };
    quads
        .iter()
        .position(|quad| quad.background == gpui::Hsla::from(rgba).into())
}

/// The index and alpha of the backdrop: the full-window grey wash.
#[expect(
    clippy::float_cmp,
    reason = "the wash's saturation is exactly zero and its bounds are whole device pixels"
)]
fn backdrop_of(quads: &[gpui::Quad], viewport: gpui::Size<f32>) -> Option<(usize, f32)> {
    quads.iter().enumerate().find_map(|(index, quad)| {
        let color = quad.background.as_solid()?;
        (color.s == 0.0
            && (color.l - 2.0 / 3.0).abs() < 1e-6
            && quad.bounds.size.width.0 == viewport.width
            && quad.bounds.size.height.0 == viewport.height)
            .then_some((index, color.a))
    })
}

#[test]
#[expect(
    clippy::float_cmp,
    reason = "the text origin is a whole device pixel, so equality is exact"
)]
fn scene_orders_page_backdrop_panel_background_and_panel_text() -> TestResult {
    let _probe = probe::enable();
    let mut native = Headless::new()?;
    apply(
        &mut native,
        vec![
            view(
                PAGE,
                styled(Style {
                    background: Some(Color::from(RED)),
                    ..sized(640.0, 480.0)
                }),
            ),
            append(0, PAGE),
            view(
                SHEET,
                sheet(Style {
                    background: Some(Color::from(BLUE)),
                    ..sized(200.0, 100.0)
                }),
            ),
            append(0, SHEET),
            text(LABEL, Props::default()),
            raw(LABEL_TEXT, "Title"),
            append(LABEL, LABEL_TEXT),
            append(SHEET, LABEL),
        ],
    )?;
    let (quads, underlines) =
        native.read_window(|window| (window.painted_quads(), window.painted_underlines()));
    let page = quad_of(&quads, RED).ok_or("page fill missing")?;
    let window = device_window(&mut native);
    let (backdrop, alpha) = backdrop_of(&quads, window).ok_or("backdrop missing")?;
    let panel = quad_of(&quads, BLUE).ok_or("panel fill missing")?;
    assert!((alpha - 0.6).abs() < 1e-6);
    // One quad run shares a draw order and draws in insertion order.
    assert!(page < backdrop && backdrop < panel);
    let page_order = quads.get(page).ok_or("page")?.order;
    let backdrop_order = quads.get(backdrop).ok_or("backdrop")?.order;
    let panel_order = quads.get(panel).ok_or("panel")?.order;
    assert!(page_order <= backdrop_order && backdrop_order <= panel_order);
    let label = underlines.first().ok_or("panel text missing")?;
    assert!(label.order > panel_order);
    // The text is drawn at the placed panel.
    assert_eq!(label.bounds.origin.x.0, window.width * 220.0 / 640.0);
    Ok(())
}

#[test]
fn closed_sheet_leaves_the_page_scene_exactly_as_without_one() -> TestResult {
    let page = || {
        vec![
            view(
                PAGE,
                styled(Style {
                    background: Some(Color::from(RED)),
                    ..sized(300.0, 200.0)
                }),
            ),
            append(0, PAGE),
            text(LABEL, Props::default()),
            raw(LABEL_TEXT, "Page"),
            append(LABEL, LABEL_TEXT),
            append(PAGE, LABEL),
        ]
    };
    let _probe = probe::enable();
    let scene = |native: &mut Headless| {
        native.render_pass();
        native.read_window(|window| {
            (
                format!("{:?}", window.painted_quads()),
                format!("{:?}", window.painted_underlines()),
            )
        })
    };
    let mut plain = Headless::new()?;
    apply(&mut plain, page())?;
    let mut with_sheet = Headless::new()?;
    let mut ops = page();
    ops.extend([
        view(
            LATE_SHEET,
            Props {
                view: Layer::Sheet(SheetLayer { open: false }).into(),
                style: Style {
                    background: Some(Color::from(BLUE)),
                    ..sized(200.0, 100.0)
                }
                .into(),
                ..Props::default()
            },
        ),
        append(0, LATE_SHEET),
    ]);
    apply(&mut with_sheet, ops)?;
    assert_eq!(scene(&mut with_sheet), scene(&mut plain));
    Ok(())
}

fn advance(cx: &mut gpui::VisualTestContext, milliseconds: u64) {
    cx.background_executor
        .advance_clock(Duration::from_millis(milliseconds));
    while cx.background_executor.tick() {}
}

fn frame(cx: &mut gpui::VisualTestContext) {
    cx.update(|window, _| window.refresh());
}

fn viewport(cx: &mut gpui::VisualTestContext) -> gpui::Size<f32> {
    cx.update(|window, _| {
        let size = window.viewport_size();
        let scale = window.scale_factor();
        gpui::size(
            f32::from(size.width) * scale,
            f32::from(size.height) * scale,
        )
    })
}

#[test]
#[expect(
    clippy::float_cmp,
    reason = "the placed origin is a whole device pixel, so equality is exact"
)]
fn fade_frames_follow_the_sample_with_no_layout_or_restyle() -> TestResult {
    let mut app = TestAppContext::single();
    let events = Rc::new(RefCell::new(Vec::new()));
    let captured = events.clone();
    let (view, cx) = app.add_active_window_view(|window, cx| {
        surface(
            Rc::new(move |event| captured.borrow_mut().push(event.kind)),
            window,
            cx,
        )
    });
    commit(
        cx,
        &view,
        vec![
            super::fixtures::view(
                SHEET,
                sheet(Style {
                    background: Some(Color::from(BLUE)),
                    ..sized(200.0, 100.0)
                }),
            ),
            append(0, SHEET),
        ],
    )?;
    let window = viewport(cx);
    let quads = cx.update(|window, _| window.painted_quads());
    // The entry starts at its first drawn frame, where the backdrop is not drawn yet.
    assert!(backdrop_of(&quads, window).is_none());
    let placed_at = painted(cx, &view, id(SHEET)).ok_or("sheet not painted")?;
    let scale = cx.update(|window, _| window.scale_factor());
    assert_eq!(
        f32::from(placed_at.origin.x) * scale,
        ((window.width - 200.0 * scale) / 2.0).round()
    );
    let before = cx.update(|_, cx| view.read(cx).renderer.counters());
    let generation = cx.update(|_, cx| view.read(cx).renderer.layout_generation());
    for (elapsed, shown) in [(125, gpui::ease_out_quint()(0.5)), (125, 1.0)] {
        advance(cx, elapsed);
        frame(cx);
        let quads = cx.update(|window, _| window.painted_quads());
        let (_, alpha) = backdrop_of(&quads, window).ok_or("backdrop missing")?;
        assert!((alpha - 0.6 * shown).abs() < 1e-4, "{alpha} at {shown}");
        assert_eq!(painted(cx, &view, id(SHEET)), Some(placed_at));
    }
    assert_eq!(*events.borrow(), vec![EventKind::Show]);
    let delta = cx.update(|_, cx| view.read(cx).renderer.counters()) - before;
    assert_eq!(delta.styled, 0);
    assert_eq!(delta.layout_writes, 0);
    assert_eq!(
        cx.update(|_, cx| view.read(cx).renderer.layout_generation()),
        generation
    );
    Ok(())
}

#[test]
fn resize_replaces_and_recaps_in_the_same_frame_with_one_compute() -> TestResult {
    let mut app = TestAppContext::single();
    let (view, cx) = app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    commit(
        cx,
        &view,
        vec![
            super::fixtures::view(SHEET, sheet(sized(5000.0, 100.0))),
            append(0, SHEET),
        ],
    )?;
    cx.simulate_resize(gpui::size(gpui::px(640.0), gpui::px(480.0)));
    let generation = cx.update(|_, cx| view.read(cx).renderer.layout_generation());
    let frames = cx.update(|_, cx| view.read(cx).renderer.frames());
    cx.simulate_resize(gpui::size(gpui::px(800.0), gpui::px(600.0)));
    assert_eq!(
        cx.update(|_, cx| view.read(cx).renderer.frames()),
        frames + 1
    );
    assert_eq!(
        cx.update(|_, cx| view.read(cx).renderer.layout_generation()),
        generation + 1
    );
    let bounds = painted(cx, &view, id(SHEET)).ok_or("sheet not painted")?;
    assert_eq!(
        (
            f32::from(bounds.origin.x),
            f32::from(bounds.origin.y),
            f32::from(bounds.size.width),
            f32::from(bounds.size.height)
        ),
        (20.0, 250.0, 760.0, 100.0)
    );
    Ok(())
}

#[test]
fn appearance_switch_repaints_open_sheet_without_input() -> TestResult {
    use crate::selection_colors::{SelectionColors, TestReader};
    use gpui::WindowAppearance;
    let mut app = TestAppContext::single();
    let palette = Rc::new(std::cell::Cell::new(SelectionColors::FALLBACK));
    let read = palette.clone();
    app.update(|cx| cx.set_global(TestReader(Rc::new(move |_, _| read.get()))));
    let (entity, cx) =
        app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    cx.update(|_, cx| cx.set_reduce_motion(true));
    commit(
        cx,
        &entity,
        vec![view(SHEET, sheet(sized(100.0, 100.0))), append(0, SHEET)],
    )?;
    let fills = |cx: &mut gpui::VisualTestContext| {
        cx.update(|window, _| {
            window
                .painted_quads()
                .into_iter()
                .filter_map(|quad| quad.background.as_solid())
                .collect::<Vec<_>>()
        })
    };
    assert!(fills(cx).contains(&SelectionColors::FALLBACK.sheet_backdrop));
    let dark = SelectionColors::FALLBACK.with_appearance(WindowAppearance::Dark);
    let rgba = gpui::Rgba::from(dark.sheet_backdrop);
    assert_eq!((rgba.r, rgba.g, rgba.b, rgba.a), (0.0, 0.0, 0.0, 0.55));
    palette.set(dark);
    let before = cx.update(|_, cx| entity.read(cx).renderer.frames());
    // Same callback as observe_window_appearance; the pinned test window cannot
    // dispatch its private platform appearance callback from another crate.
    cx.update(|window, cx| {
        entity.update(cx, |surface, cx| {
            surface.refresh_selection_colors(window, cx);
        });
    });
    assert_eq!(
        cx.update(|_, cx| entity.read(cx).renderer.frames()),
        before + 1
    );
    assert!(fills(cx).contains(&dark.sheet_backdrop));
    assert!(!fills(cx).contains(&SelectionColors::FALLBACK.sheet_backdrop));
    Ok(())
}

#[test]
fn tall_scroller_shrinks_keeps_actions_inside_panel_and_scrolls() -> TestResult {
    let mut native = Headless::new()?;
    let fixed = |height| Style {
        shrink: Some(NonNegative::ZERO),
        ..sized(200.0, height)
    };
    apply(
        &mut native,
        vec![
            view(
                SHEET,
                sheet(Style {
                    width: Some(points(200.0)),
                    ..Style::default()
                }),
            ),
            append(0, SHEET),
            view(CHILD, styled(fixed(40.0))),
            append(SHEET, CHILD),
            view(
                LABEL,
                Props {
                    scroll: dekto_core::Scroll::Vertical,
                    style: Style {
                        shrink: Some(NonNegative::new(1.0)?),
                        ..Style::default()
                    }
                    .into(),
                    ..Props::default()
                },
            ),
            append(SHEET, LABEL),
            view(LABEL_TEXT, styled(fixed(1200.0))),
            append(LABEL, LABEL_TEXT),
            view(LATE_SHEET, styled(fixed(40.0))),
            append(SHEET, LATE_SHEET),
        ],
    )?;
    let panel = native.painted_bounds(id(SHEET)).ok_or("panel")?;
    let actions = native.painted_bounds(id(LATE_SHEET)).ok_or("actions")?;
    assert_eq!(panel.height.to_bits(), 440.0_f32.to_bits());
    assert!(actions.y + actions.height <= panel.y + panel.height);
    assert_eq!(
        placed(&mut native, LABEL_TEXT)?.3.to_bits(),
        1200.0_f32.to_bits()
    );
    assert!(native.scroll_node(id(LABEL), 0.0, -100.0));
    assert!(
        native
            .scroll_offset(id(LABEL))
            .is_some_and(|offset| offset.y > 0.0)
    );
    assert_eq!(native.painted_bounds(id(LATE_SHEET)), Some(actions));
    Ok(())
}
