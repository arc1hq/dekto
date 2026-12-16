//! Native Slider paint, pointer drag and keys through the production element in
//! GPUI's scale-2 test window: quad geometry from core's live value, snapping during a
//! drag or a key step, and the events they post, in order, to the surface's real event
//! callback.
use super::color_pairs::{flip, notice};
use super::support::{TestWindow, logical, rgba8, test_window_harness};
use super::system_colors::{ACCENT, PURPLE, open_with_accent};
use super::{fixtures::*, *};
use crate::system_colors::SystemColors;
use crate::tests::support::bounds;
use dekto_core::{
    Color, ColorScheme, ColorValue, Edges, Overlay, Patch, PropsPatch, SliderPatch, SliderProps,
    SystemColor,
};
use gpui::Pixels;

const SLIDER: u64 = 65_536;

const OTHER: u64 = 65_537;

const PARENT: u64 = 65_538;

const TRACK: Color = Color {
    r: 255,
    g: 0,
    b: 0,
    a: 255,
};

const FILL: Color = Color {
    r: 0,
    g: 255,
    b: 0,
    a: 255,
};

const THUMB: Color = Color {
    r: 0,
    g: 0,
    b: 255,
    a: 255,
};

/// A 144 × 40 box with 10 points of padding: a 124 × 20 content box at (10, 10) of the
/// slider, so the thumb is 24 × 20 and its centre travels from x 22 to x 122.
fn padded() -> Result<Style, Box<dyn Error>> {
    let edge = NonNegative::new(10.0)?;
    Ok(Style {
        padding: Some(Edges {
            top: edge,
            right: edge,
            bottom: edge,
            left: edge,
        }),
        shrink: Some(NonNegative::new(0.0)?),
        ..sized(144.0, 40.0)
    })
}

/// A subscribed 0..=100 slider in steps of 10 with distinct part colours.
fn declaration(style: Style, value: f64) -> SliderProps {
    let mut props = SliderProps {
        max: 100.0,
        step: 10.0,
        default_value: Some(value),
        value_change: true,
        slide: true,
        track_color: Some(TRACK.into()),
        fill_color: Some(FILL.into()),
        thumb_color: Some(THUMB.into()),
        ..SliderProps::default()
    };
    *props.props.style = style;
    props
}

/// The thumb of `declaration(padded(), value)` at the window's top, one point to the right
/// for each of the 100 values.
fn thumb_at(value: f32) -> Bounds<Pixels> {
    bounds(10.0 + value, 10.0, 24.0, 20.0)
}

fn create(node: u64, props: SliderProps) -> Op {
    Op::Create {
        id: id(node),
        kind: Kind::Slider(Box::new(props)),
    }
}

fn patch(node: u64, slider: SliderPatch) -> Op {
    Op::Patch {
        id: id(node),
        props: PropsPatch {
            slider: Some(Box::new(slider)),
            ..PropsPatch::default()
        },
    }
}

fn hide(node: u64) -> Op {
    Op::Patch {
        id: id(node),
        props: PropsPatch {
            hidden: Patch::Set(true),
            ..PropsPatch::default()
        },
    }
}

struct Window {
    base: TestWindow,
}

test_window_harness!(Window);

impl Window {
    fn new(app: &mut TestAppContext, ops: Vec<Op>) -> Result<Self, Box<dyn Error>> {
        Ok(Self {
            base: TestWindow::new(app, ops)?,
        })
    }

    /// Every event delivered since the last call, labelled, without key events.
    fn adjusted(&mut self) -> Vec<String> {
        self.posted()
            .into_iter()
            .filter(|label| !label.starts_with("down:") && !label.starts_with("up:"))
            .collect()
    }

    /// Every event delivered since the last call, labelled.
    fn posted(&mut self) -> Vec<String> {
        self.events
            .take()
            .iter()
            .map(|event| match &event.kind {
                EventKind::ValueChange(change) => format!(
                    "value:{}={}@{}{}",
                    event.node.get(),
                    change.value(),
                    change.revision(),
                    if change.sync() { " sync" } else { "" }
                ),
                EventKind::SlideStart => format!("start:{}", event.node.get()),
                EventKind::SlideEnd => format!("end:{}", event.node.get()),
                EventKind::Focus => format!("focus:{}", event.node.get()),
                EventKind::Blur => format!("blur:{}", event.node.get()),
                EventKind::Press => format!("press:{}", event.node.get()),
                EventKind::KeyDown { key, .. } => {
                    format!("down:{}:{}", event.node.get(), key.as_str())
                }
                EventKind::KeyUp { key, .. } => format!("up:{}:{}", event.node.get(), key.as_str()),
                other => format!("{other:?}"),
            })
            .collect()
    }

    fn value(&mut self, node: u64) -> Option<f64> {
        self.read_with(|surface, cx| {
            surface
                .tree(cx)
                .slider_state(id(node))
                .map(dekto_core::SliderState::value)
        })
    }

    fn dragged(&mut self) -> Option<NodeId> {
        self.read(|surface| surface.renderer.dragged_slider())
    }

    /// The scene quads of the latest frame drawn in `color`, in logical points.
    fn quads(&mut self, color: Color) -> Vec<Bounds<Pixels>> {
        self.cx.update(|window, _| {
            let scale = window.scale_factor();
            window
                .painted_quads()
                .into_iter()
                .filter(|quad| {
                    quad.background
                        .as_solid()
                        .is_some_and(|solid| rgba8(solid) == color)
                })
                .map(|quad| logical(quad.bounds, scale))
                .collect()
        })
    }

    /// The shadows of the latest frame, in draw order.
    fn shadows(&mut self) -> Vec<gpui::Shadow> {
        self.cx
            .update(|window, _| window.rendered_scene().shadows.clone())
    }

    /// The focus rings of the latest frame: quads with a clear fill and a border in
    /// `color`, with their border width, in logical points. GPUI draws a ring with room
    /// inside as several strips that keep its bounds; each ring is listed once.
    fn rings(&mut self, color: Color) -> Vec<(Bounds<Pixels>, f32)> {
        self.cx.update(|window, _| {
            let scale = window.scale_factor();
            let mut rings: Vec<_> = window
                .painted_quads()
                .into_iter()
                .filter(|quad| {
                    rgba8(quad.border_color) == color
                        && quad
                            .background
                            .as_solid()
                            .is_some_and(|solid| solid.a == 0.0)
                })
                .map(|quad| {
                    (
                        logical(quad.bounds, scale),
                        quad.border_widths.top.0 / scale,
                    )
                })
                .collect();
            rings.dedup();
            rings
        })
    }
}

/// One slider per row of 40 points, at its minimum, middle and maximum.
#[test]
fn track_fill_and_thumb_follow_the_live_value() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = Window::new(
        &mut app,
        vec![
            create(SLIDER, declaration(padded()?, 0.0)),
            append(0, SLIDER),
            create(OTHER, declaration(padded()?, 50.0)),
            append(0, OTHER),
            create(PARENT, declaration(padded()?, 100.0)),
            append(0, PARENT),
        ],
    )?;
    // Every track is as wide as its content box, 6 thick and centred on it.
    assert_eq!(
        window.quads(TRACK),
        [
            bounds(10.0, 17.0, 124.0, 6.0),
            bounds(10.0, 57.0, 124.0, 6.0),
            bounds(10.0, 97.0, 124.0, 6.0),
        ]
    );
    // Each fills from the box's edge to the thumb's centre, under the thumb at the minimum.
    assert_eq!(
        window.quads(FILL),
        [
            bounds(10.0, 17.0, 12.0, 6.0),
            bounds(10.0, 57.0, 62.0, 6.0),
            bounds(10.0, 97.0, 112.0, 6.0),
        ]
    );
    // The thumb never leaves the content box, whose edges it meets at both ends.
    assert_eq!(
        window.quads(THUMB),
        [
            bounds(10.0, 10.0, 24.0, 20.0),
            bounds(60.0, 50.0, 24.0, 20.0),
            bounds(110.0, 90.0, 24.0, 20.0),
        ]
    );
    // The renderer's own geometry agrees with the scene.
    let parts = window.base.cx.update(|_, cx| {
        let surface = window.base.entity.read(cx);
        surface.renderer.slider_parts(surface.tree(cx), id(OTHER))
    });
    assert_eq!(
        parts.map(|parts| (parts.track, parts.fill, parts.thumb)),
        Some((
            bounds(10.0, 57.0, 124.0, 6.0),
            bounds(10.0, 57.0, 62.0, 6.0),
            bounds(60.0, 50.0, 24.0, 20.0),
        ))
    );
    // Every part is a capsule without a line: its corners are half its height.
    let shapes: Vec<(f32, f32)> = window.cx.update(|window, _| {
        let scale = window.scale_factor();
        window
            .painted_quads()
            .into_iter()
            .filter(|quad| {
                quad.background
                    .as_solid()
                    .is_some_and(|solid| [TRACK, FILL, THUMB].contains(&rgba8(solid)))
            })
            .map(|quad| {
                assert_eq!(quad.border_widths, gpui::Edges::default());
                (
                    quad.bounds.size.height.0 / scale,
                    quad.corner_radii.bottom_right.0 / scale,
                )
            })
            .collect()
    });
    assert_eq!(shapes.len(), 9);
    for (height, radius) in shapes {
        assert!((radius - height / 2.0).abs() < f32::EPSILON, "{radius}");
    }
    Ok(())
}

#[test]
fn the_thumb_clamps_to_the_content_width_and_the_track_to_its_height() -> TestResult {
    let mut app = TestAppContext::single();
    let rigid = |width, height| -> Result<Style, Box<dyn Error>> {
        Ok(Style {
            shrink: Some(NonNegative::new(0.0)?),
            ..sized(width, height)
        })
    };
    let mut window = Window::new(
        &mut app,
        vec![
            // Narrower than a thumb: the thumb is as wide as the box and cannot travel.
            create(SLIDER, declaration(rigid(12.0, 20.0)?, 50.0)),
            append(0, SLIDER),
            // Thinner than the track: track and thumb are both 2 points high.
            create(OTHER, declaration(rigid(102.0, 2.0)?, 50.0)),
            append(0, OTHER),
        ],
    )?;
    assert_eq!(
        window.quads(THUMB),
        [bounds(0.0, 0.0, 12.0, 20.0), bounds(48.0, 20.0, 6.0, 2.0)]
    );
    assert_eq!(
        window.quads(TRACK),
        [bounds(0.0, 7.0, 12.0, 6.0), bounds(0.0, 20.0, 102.0, 2.0)]
    );
    assert_eq!(
        window.quads(FILL),
        [bounds(0.0, 7.0, 6.0, 6.0), bounds(0.0, 20.0, 51.0, 2.0)]
    );
    // Nowhere to travel, so a press starts a slide and leaves the value.
    window.press((11.0, 10.0));
    window.release((11.0, 10.0));
    assert_eq!(window.posted(), ["focus:65536", "start:65536", "end:65536"]);
    assert_eq!(window.value(SLIDER), Some(50.0));
    Ok(())
}

/// hue-11's probe of `NSSlider`: the thumb's shadow is its edge. One per slider, over the
/// bar and under the thumb, cut by the clip in effect and faded with the slider.
#[test]
fn the_thumb_casts_one_shadow_over_the_bar_and_under_itself() -> TestResult {
    let mut app = TestAppContext::single();
    let mut faded = declaration(padded()?, 50.0);
    faded.props.style.opacity = Some(dekto_core::Opacity::new(0.5)?);
    let mut window = Window::new(
        &mut app,
        vec![
            view(
                SLIDER,
                Props {
                    style: Style {
                        overflow: Some(dekto_core::Overflow::Hidden),
                        ..sized(80.0, 60.0)
                    }
                    .into(),
                    ..Props::default()
                },
            ),
            append(0, SLIDER),
            create(OTHER, declaration(padded()?, 50.0)),
            append(SLIDER, OTHER),
            create(PARENT, faded),
            append(0, PARENT),
        ],
    )?;
    let scale = window.cx.update(|window, _| window.scale_factor());
    let [first, second] = window.shadows().try_into().expect("one shadow per slider");
    assert_eq!(logical(first.bounds, scale), bounds(60.0, 11.0, 24.0, 20.0));
    assert_eq!(
        logical(second.bounds, scale),
        bounds(60.0, 71.0, 24.0, 20.0)
    );
    for shadow in [&first, &second] {
        assert!((shadow.blur_radius.0 - 3.0 * scale).abs() < f32::EPSILON);
        assert!((shadow.corner_radii.top_left.0 - 10.0 * scale).abs() < f32::EPSILON);
    }
    let black = |a| Color {
        r: 0,
        g: 0,
        b: 0,
        a,
    };
    assert_eq!(rgba8(first.color), black(38));
    assert_eq!(rgba8(second.color), black(19));
    assert_eq!(
        logical(first.content_mask.bounds, scale),
        bounds(0.0, 0.0, 80.0, 60.0),
        "the parent's clip cuts it"
    );
    let order = |window: &mut Window, color: Color| {
        window.cx.update(|window, _| {
            let quads = window.painted_quads();
            let mut orders = quads.iter().filter(|quad| {
                quad.background
                    .as_solid()
                    .is_some_and(|solid| rgba8(solid) == color)
            });
            orders.next().expect("the part was painted").order
        })
    };
    // GPUI draws a shadow before every quad of its own order.
    assert!(first.order > order(&mut window, TRACK));
    assert!(first.order > order(&mut window, FILL));
    assert!(first.order <= order(&mut window, THUMB));
    // A slider that draws no thumb casts none.
    let mut app = TestAppContext::single();
    let mut empty = Window::new(
        &mut app,
        vec![
            create(SLIDER, declaration(sized(0.0, 0.0), 50.0)),
            append(0, SLIDER),
        ],
    )?;
    assert!(empty.shadows().is_empty());
    Ok(())
}

/// The outermost points of the box and the whole half of a thumb beside each end give the
/// bound itself, for a press and for a drag: the range's numbers have no exact binary form
/// and no step rounds them.
#[test]
fn a_press_and_a_drag_at_either_end_give_exactly_the_bounds() -> TestResult {
    const MIN: f64 = -3.7;
    const MAX: f64 = 12.3;
    const MIDDLE: f64 = 4.3;
    let mut app = TestAppContext::single();
    let mut continuous = declaration(padded()?, MIDDLE);
    continuous.min = MIN;
    continuous.max = MAX;
    continuous.step = 0.0;
    for (x, bound) in [
        (0.5, MIN),
        (10.5, MIN),
        (22.0, MIN),
        (122.0, MAX),
        (133.5, MAX),
        (143.5, MAX),
    ] {
        let mut window = Window::new(
            &mut app,
            vec![create(SLIDER, continuous.clone()), append(0, SLIDER)],
        )?;
        window.press((x, 20.0));
        assert_eq!(window.value(SLIDER), Some(bound), "a press at {x}");
        window.drag((72.0, 20.0));
        let middle = window.value(SLIDER).ok_or("the slider is live")?;
        assert!((middle - MIDDLE).abs() < 1e-9, "{middle}");
        window.drag((x, 20.0));
        assert_eq!(window.value(SLIDER), Some(bound), "a drag to {x}");
        window.release((x, 20.0));
    }
    // One point further in is no longer the bound.
    let mut window = Window::new(
        &mut app,
        vec![create(SLIDER, continuous), append(0, SLIDER)],
    )?;
    for x in [23.0, 121.0] {
        window.press((x, 20.0));
        window.release((x, 20.0));
        let value = window.value(SLIDER).ok_or("the slider is live")?;
        assert!(value > MIN && value < MAX, "{x}: {value}");
    }
    Ok(())
}

#[test]
fn part_colours_carry_the_accumulated_opacity() -> TestResult {
    let mut app = TestAppContext::single();
    let mut faded = declaration(padded()?, 50.0);
    faded.props.style.opacity = Some(dekto_core::Opacity::new(0.5)?);
    let mut window = Window::new(
        &mut app,
        vec![
            view(
                SLIDER,
                Props {
                    style: Style {
                        opacity: Some(dekto_core::Opacity::new(0.5)?),
                        ..Style::default()
                    }
                    .into(),
                    ..Props::default()
                },
            ),
            append(0, SLIDER),
            create(OTHER, faded),
            append(SLIDER, OTHER),
        ],
    )?;
    // Parent and slider each halve it: a quarter of the declared alpha.
    let quarter = |color: Color| Color { a: 64, ..color };
    assert_eq!(window.quads(TRACK), []);
    assert_eq!(window.quads(quarter(TRACK)).len(), 1);
    assert_eq!(window.quads(quarter(FILL)).len(), 1);
    assert_eq!(window.quads(quarter(THUMB)).len(), 1);
    Ok(())
}

#[test]
fn a_press_jumps_to_the_pointer_and_a_drag_posts_only_snapped_changes() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = Window::new(
        &mut app,
        vec![
            create(SLIDER, declaration(padded()?, 0.0)),
            append(0, SLIDER),
        ],
    )?;
    // x 45 is 23% along the travel: 23 snaps to 20. Focus moves first, then the drag
    // announces itself before its first value.
    window.press((45.0, 20.0));
    assert_eq!(
        window.posted(),
        ["focus:65536", "start:65536", "value:65536=20@1"]
    );
    assert_eq!(window.value(SLIDER), Some(20.0));
    assert_eq!(window.quads(THUMB), [thumb_at(20.0)]);
    // 26 snaps to 30; 27 snaps to 30 again and posts nothing; 54 snaps to 50.
    window.drag((48.0, 20.0));
    window.drag((49.0, 20.0));
    window.drag((76.0, 20.0));
    assert_eq!(window.posted(), ["value:65536=30@2", "value:65536=50@3"]);
    assert_eq!(window.quads(THUMB), [thumb_at(50.0)]);
    assert_eq!(window.quads(FILL), [bounds(10.0, 17.0, 62.0, 6.0)]);
    window.release((76.0, 20.0));
    assert_eq!(window.posted(), ["end:65536"]);
    assert_eq!(window.dragged(), None);
    // A move after release drags nothing.
    window.drag((120.0, 20.0));
    assert!(window.posted().is_empty());
    assert_eq!(window.value(SLIDER), Some(50.0));
    Ok(())
}

#[test]
fn a_drag_outside_the_slider_keeps_dragging_clamped_to_the_track_ends() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = Window::new(
        &mut app,
        vec![
            create(SLIDER, declaration(padded()?, 50.0)),
            append(0, SLIDER),
        ],
    )?;
    window.press((70.0, 20.0));
    assert_eq!(window.posted(), ["focus:65536", "start:65536"]);
    window.drag((-500.0, 900.0));
    assert_eq!(window.value(SLIDER), Some(0.0));
    window.drag((5_000.0, -40.0));
    assert_eq!(window.value(SLIDER), Some(100.0));
    assert_eq!(window.quads(THUMB), [thumb_at(100.0)]);
    window.release((5_000.0, -40.0));
    assert_eq!(
        window.posted(),
        ["value:65536=0@1", "value:65536=100@2", "end:65536"]
    );
    Ok(())
}

#[test]
fn a_disabled_slider_is_hit_but_never_moves_or_posts() -> TestResult {
    let mut app = TestAppContext::single();
    let mut props = declaration(padded()?, 50.0);
    props.disabled = true;
    // JS also clears `focusable` on a disabled slider; it still takes a region.
    props.props.focusable = false.into();
    let mut window = Window::new(&mut app, vec![create(SLIDER, props), append(0, SLIDER)])?;
    window
        .cx
        .simulate_mouse_move(point(px(70.0), px(20.0)), None, Modifiers::default());
    let hovered = window
        .base
        .cx
        .update(|_, cx| window.base.entity.read(cx).renderer.hovered());
    assert_eq!(hovered.last(), Some(&id(SLIDER)));
    window.press((20.0, 20.0));
    window.drag((120.0, 20.0));
    window.release((120.0, 20.0));
    assert!(window.posted().is_empty());
    assert_eq!(window.value(SLIDER), Some(50.0));
    assert_eq!(window.dragged(), None);
    Ok(())
}

#[test]
fn a_slider_disabled_mid_drag_stops_moving_and_still_ends_its_slide() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = Window::new(
        &mut app,
        vec![
            create(SLIDER, declaration(padded()?, 50.0)),
            append(0, SLIDER),
        ],
    )?;
    window.press((70.0, 20.0));
    window.commit(vec![patch(
        SLIDER,
        SliderPatch {
            disabled: Patch::Set(true),
            ..SliderPatch::default()
        },
    )])?;
    window.drag((120.0, 20.0));
    window.release((120.0, 20.0));
    assert_eq!(window.posted(), ["focus:65536", "start:65536", "end:65536"]);
    assert_eq!(window.value(SLIDER), Some(50.0));
    Ok(())
}

#[test]
fn a_slide_end_pairs_with_the_slide_start_the_drag_posted() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = Window::new(
        &mut app,
        vec![
            create(SLIDER, declaration(padded()?, 50.0)),
            append(0, SLIDER),
        ],
    )?;
    let slide = |subscribed| {
        patch(
            SLIDER,
            SliderPatch {
                slide: Patch::Set(subscribed),
                ..SliderPatch::default()
            },
        )
    };
    // Unsubscribing mid-drag still ends the slide it started.
    window.press((70.0, 20.0));
    window.commit(vec![slide(false)])?;
    window.release((70.0, 20.0));
    assert_eq!(window.posted(), ["focus:65536", "start:65536", "end:65536"]);
    // Subscribing mid-drag ends no slide that never started.
    window.press((70.0, 20.0));
    window.commit(vec![slide(true)])?;
    window.release((70.0, 20.0));
    assert!(window.posted().is_empty());
    Ok(())
}

#[test]
fn a_slider_destroyed_or_hidden_mid_drag_ends_the_drag_silently() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = Window::new(
        &mut app,
        vec![
            create(SLIDER, declaration(padded()?, 50.0)),
            append(0, SLIDER),
            create(OTHER, declaration(padded()?, 50.0)),
            append(0, OTHER),
        ],
    )?;
    window.press((70.0, 20.0));
    window.drag((90.0, 20.0));
    window.commit(vec![
        Op::Remove {
            parent: id(0),
            child: id(SLIDER),
        },
        Op::Destroy { id: id(SLIDER) },
    ])?;
    assert_eq!(window.dragged(), None);
    // The other slider moved up into its place and the press never reached it. A
    // destroyed focus target posts no blur.
    window.drag((120.0, 20.0));
    window.release((120.0, 20.0));
    assert_eq!(
        window.posted(),
        ["focus:65536", "start:65536", "value:65536=70@1"]
    );
    assert_eq!(window.value(OTHER), Some(50.0));

    window.press((70.0, 20.0));
    assert_eq!(window.dragged(), Some(id(OTHER)));
    window.commit(vec![hide(OTHER)])?;
    assert_eq!(window.dragged(), None);
    window.drag((120.0, 20.0));
    window.release((120.0, 20.0));
    assert_eq!(
        window.posted(),
        ["focus:65537", "start:65537", "blur:65537"]
    );
    assert_eq!(window.value(OTHER), Some(50.0));
    Ok(())
}

#[test]
fn a_drag_frame_repaints_without_layout_or_shaping() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = Window::new(
        &mut app,
        vec![
            create(SLIDER, declaration(padded()?, 0.0)),
            append(0, SLIDER),
        ],
    )?;
    window.press((20.0, 20.0));
    let before = window.counters();
    let frames = window.frames();
    window.drag((70.0, 20.0));
    let work = window.counters() - before;
    assert_eq!(
        window.frames(),
        frames + 1,
        "a changed value draws one frame"
    );
    assert_eq!(work.layout_writes, 0);
    assert_eq!(work.styled, 0);
    assert_eq!(work.shapes, 0);
    assert_eq!(work.paragraphs, 0);
    assert!(work.painted > 0);
    assert_eq!(window.quads(THUMB), [thumb_at(50.0)]);
    // A move that keeps the snapped value draws nothing.
    let frames = window.frames();
    window.drag((71.0, 20.0));
    assert_eq!(window.frames(), frames);
    Ok(())
}

#[test]
fn an_unsubscribed_slider_moves_and_posts_nothing() -> TestResult {
    let mut app = TestAppContext::single();
    let mut quiet = declaration(padded()?, 0.0);
    quiet.value_change = false;
    quiet.slide = false;
    quiet.props.focusable = false.into();
    let mut slides = declaration(padded()?, 0.0);
    slides.value_change = false;
    slides.props.focusable = false.into();
    let mut window = Window::new(
        &mut app,
        vec![
            create(SLIDER, quiet),
            append(0, SLIDER),
            create(OTHER, slides),
            append(0, OTHER),
        ],
    )?;
    window.press((20.0, 20.0));
    window.drag((70.0, 20.0));
    window.release((70.0, 20.0));
    assert!(window.posted().is_empty());
    assert_eq!(window.value(SLIDER), Some(50.0));
    // Subscribed to slide only: start and end, no values.
    window.press((20.0, 60.0));
    window.drag((120.0, 60.0));
    window.release((120.0, 60.0));
    assert_eq!(window.posted(), ["start:65537", "end:65537"]);
    assert_eq!(window.value(OTHER), Some(100.0));
    Ok(())
}

/// A 0..=100 slider in steps of 10 at `value`, focused by Tab, with its focus event
/// drained.
fn focused(app: &mut TestAppContext, props: SliderProps) -> Result<Window, Box<dyn Error>> {
    let mut window = Window::new(app, vec![create(SLIDER, props), append(0, SLIDER)])?;
    window.key("tab");
    assert_eq!(window.posted(), ["focus:65536"]);
    Ok(window)
}

#[test]
fn arrow_keys_step_and_reach_js_before_the_value_they_cause() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = focused(&mut app, declaration(padded()?, 50.0))?;
    window.key("right");
    assert_eq!(
        window.posted(),
        ["down:65536:right", "value:65536=60@1", "up:65536:right"]
    );
    // The thumb follows in the same frame.
    assert_eq!(window.quads(THUMB), [thumb_at(60.0)]);
    window.key("up");
    assert_eq!(window.adjusted(), ["value:65536=70@2"]);
    window.key("left");
    assert_eq!(window.adjusted(), ["value:65536=60@3"]);
    window.key("down");
    assert_eq!(window.adjusted(), ["value:65536=50@4"]);
    assert_eq!(window.value(SLIDER), Some(50.0));
    // A held key repeats its step.
    window.cx.simulate_event(gpui::KeyDownEvent {
        keystroke: gpui::Keystroke {
            key: "right".to_owned(),
            ..Default::default()
        },
        is_held: true,
        prefer_character_input: false,
    });
    assert_eq!(window.adjusted(), ["value:65536=60@5"]);
    Ok(())
}

#[test]
fn page_keys_round_a_tenth_of_the_range_to_whole_steps_and_home_end_reach_the_ends() -> TestResult {
    let mut app = TestAppContext::single();
    // A tenth of 0..=100 is 10/3 steps of 3, which rounds to 3 steps: 9.
    let mut thirds = declaration(padded()?, 0.0);
    thirds.step = 3.0;
    let mut window = focused(&mut app, thirds)?;
    window.key("pageup");
    window.key("pageup");
    window.key("pagedown");
    assert_eq!(
        window.adjusted(),
        ["value:65536=9@1", "value:65536=18@2", "value:65536=9@3"]
    );
    // The top step at or below an off-step max is 99; Home returns to min.
    window.key("end");
    window.key("home");
    assert_eq!(window.adjusted(), ["value:65536=99@4", "value:65536=0@5"]);
    // A step wider than a tenth of the range still pages by one step.
    let mut app = TestAppContext::single();
    let mut wide = declaration(padded()?, 0.0);
    wide.step = 30.0;
    let mut window = focused(&mut app, wide)?;
    window.key("pageup");
    window.key("end");
    window.key("pagedown");
    assert_eq!(
        window.adjusted(),
        ["value:65536=30@1", "value:65536=90@2", "value:65536=60@3"]
    );
    Ok(())
}

#[test]
fn a_continuous_slider_steps_by_a_hundredth_and_pages_by_a_tenth_of_its_range() -> TestResult {
    let mut app = TestAppContext::single();
    let mut continuous = declaration(padded()?, 10.0);
    continuous.min = -50.0;
    continuous.max = 50.0;
    continuous.step = 0.0;
    let mut window = focused(&mut app, continuous)?;
    window.key("right");
    window.key("pageup");
    window.key("left");
    window.key("pagedown");
    assert_eq!(
        window.adjusted(),
        [
            "value:65536=11@1",
            "value:65536=21@2",
            "value:65536=20@3",
            "value:65536=10@4"
        ]
    );
    window.key("home");
    window.key("end");
    assert_eq!(window.adjusted(), ["value:65536=-50@5", "value:65536=50@6"]);
    Ok(())
}

#[test]
fn keys_at_a_bound_post_nothing_and_never_post_slide_events() -> TestResult {
    let mut app = TestAppContext::single();
    // The slider subscribes to `slide`, and full event lists show keys never post it.
    let mut window = focused(&mut app, declaration(padded()?, 100.0))?;
    for name in ["right", "up", "pageup", "end"] {
        window.key(name);
        assert_eq!(
            window.posted(),
            [format!("down:65536:{name}"), format!("up:65536:{name}")],
            "{name}"
        );
    }
    assert_eq!(window.value(SLIDER), Some(100.0));
    window.key("home");
    assert_eq!(window.adjusted(), ["value:65536=0@1"]);
    for name in ["left", "down", "pagedown", "home"] {
        window.key(name);
        assert!(window.adjusted().is_empty(), "{name}");
    }
    assert_eq!(window.value(SLIDER), Some(0.0));
    Ok(())
}

#[test]
fn a_key_frame_repaints_without_layout_or_shaping() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = focused(&mut app, declaration(padded()?, 0.0))?;
    let before = window.counters();
    window.key("end");
    let work = window.counters() - before;
    assert_eq!(work.layout_writes, 0);
    assert_eq!(work.styled, 0);
    assert_eq!(work.shapes, 0);
    assert!(work.painted > 0);
    assert_eq!(window.quads(THUMB), [thumb_at(100.0)]);
    Ok(())
}

#[test]
fn shortcuts_disabled_and_unsubscribed_sliders_and_other_targets_post_no_value() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = focused(&mut app, declaration(padded()?, 50.0))?;
    let mut shortcuts = Vec::new();
    for modifiers in [
        Modifiers::command(),
        Modifiers::control(),
        Modifiers::alt(),
        Modifiers::function(),
    ] {
        window.key_with("right", modifiers);
        shortcuts.extend(window.adjusted());
    }
    assert!(shortcuts.is_empty());
    // Shift does not change what an arrow does.
    window.key_with("right", Modifiers::shift());
    assert_eq!(window.adjusted(), ["value:65536=60@1"]);
    assert_eq!(window.value(SLIDER), Some(60.0));
    // A disabled slider that JS left focusable still refuses every key.
    window.commit(vec![patch(
        SLIDER,
        SliderPatch {
            disabled: Patch::Set(true),
            ..SliderPatch::default()
        },
    )])?;
    for name in ["right", "left", "pageup", "pagedown", "home", "end"] {
        window.key(name);
    }
    assert_eq!(
        window
            .posted()
            .iter()
            .filter(|label| label.starts_with("down:"))
            .count(),
        6,
        "key events still reach JS"
    );
    assert_eq!(window.value(SLIDER), Some(60.0));
    // Unsubscribed: the value moves and nothing is posted for it.
    window.commit(vec![patch(
        SLIDER,
        SliderPatch {
            disabled: Patch::Set(false),
            value_change: Patch::Set(false),
            ..SliderPatch::default()
        },
    )])?;
    window.key("right");
    assert!(window.adjusted().is_empty());
    assert_eq!(window.value(SLIDER), Some(70.0));
    // Arrows on a focused node that is not a slider change no slider.
    let mut other = Window::new(
        &mut app,
        vec![
            create(SLIDER, declaration(padded()?, 50.0)),
            append(0, SLIDER),
            view(
                OTHER,
                Props {
                    focusable: true.into(),
                    style: (sized(10.0, 10.0)).into(),
                    ..Props::default()
                },
            ),
            append(0, OTHER),
        ],
    )?;
    other.key("tab");
    other.key("tab");
    other.posted();
    other.key("right");
    assert_eq!(other.adjusted(), Vec::<String>::new());
    assert_eq!(other.value(SLIDER), Some(50.0));
    Ok(())
}

#[test]
fn space_and_enter_never_press_a_pressable_slider() -> TestResult {
    let mut app = TestAppContext::single();
    let mut pressable = declaration(padded()?, 50.0);
    pressable.props.press = true;
    let mut window = focused(&mut app, pressable)?;
    window.key("enter");
    window.key("space");
    assert_eq!(
        window.posted(),
        [
            "down:65536:enter",
            "up:65536:enter",
            "down:65536:space",
            "up:65536:space"
        ]
    );
    assert_eq!(window.value(SLIDER), Some(50.0));
    Ok(())
}

#[test]
fn controlled_unsubscribed_slider_posts_native_changes_and_sync_replies() -> TestResult {
    let mut app = TestAppContext::single();
    let mut props = declaration(padded()?, 0.0);
    props.default_value = None;
    props.value = Some(0.0);
    props.value_change = false;
    props.slide = false;
    let mut window = Window::new(&mut app, vec![create(SLIDER, props), append(0, SLIDER)])?;
    assert!(window.posted().is_empty());
    window.press((70.0, 20.0));
    assert_eq!(window.posted(), ["focus:65536", "value:65536=50@1"]);
    window.drag((120.0, 20.0));
    assert_eq!(window.posted(), ["value:65536=100@2"]);
    let request = |revision, value| -> Result<Op, dekto_core::ValueError> {
        Ok(Op::SetSliderValue(Box::new(
            dekto_core::SliderValueRequest::new(id(SLIDER), revision, value)?,
        )))
    };
    assert_eq!(window.dragged(), Some(id(SLIDER)));
    window.commit(vec![request(1, 0.0)?])?;
    assert_eq!(window.posted(), ["value:65536=100@2 sync"]);
    window.commit(vec![request(2, 44.0)?])?;
    assert_eq!(window.posted(), ["value:65536=40@3 sync"]);
    window.commit(vec![request(3, 40.0)?])?;
    assert!(window.posted().is_empty());
    window.release((120.0, 20.0));
    assert!(window.posted().is_empty());
    window.commit(vec![patch(
        SLIDER,
        SliderPatch {
            max: Patch::Set(30.0),
            ..SliderPatch::default()
        },
    )])?;
    assert_eq!(window.posted(), ["value:65536=30@4"]);
    // Keys (SL3) share the posting path: a controlled slider posts them unsubscribed.
    window.key("left");
    assert_eq!(
        window.posted(),
        ["down:65536:left", "value:65536=20@5", "up:65536:left"]
    );
    window.commit(vec![request(5, 10.0)?, hide(SLIDER)])?;
    assert_eq!(window.posted(), ["value:65536=10@6 sync", "blur:65536"]);
    Ok(())
}

/// The 2-point ring just outside `thumb_at(50.0)`, with its border width.
fn ring_at_half() -> (Bounds<Pixels>, f32) {
    (bounds(58.0, 8.0, 28.0, 24.0), 2.0)
}

/// A slider at 50 followed by a focusable 10 × 10 view, so Tab can move focus away.
fn slider_then_view(props: SliderProps) -> Vec<Op> {
    vec![
        create(SLIDER, props),
        append(0, SLIDER),
        view(
            OTHER,
            Props {
                focusable: true.into(),
                style: (sized(10.0, 10.0)).into(),
                ..Props::default()
            },
        ),
        append(0, OTHER),
    ]
}

#[test]
fn tab_focus_rings_the_thumb_in_the_fill_colour_and_blur_removes_it() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = Window::new(&mut app, slider_then_view(declaration(padded()?, 50.0)))?;
    assert_eq!(window.rings(FILL), []);
    let unfocused = (window.quads(TRACK), window.quads(FILL), window.quads(THUMB));
    window.key("tab");
    assert_eq!(window.posted(), ["focus:65536"]);
    // Outside the thumb, which keeps its geometry, as do the track and the fill.
    assert_eq!(window.rings(FILL), [ring_at_half()]);
    assert_eq!(
        (window.quads(TRACK), window.quads(FILL), window.quads(THUMB)),
        unfocused
    );
    assert_eq!(window.quads(THUMB), [thumb_at(50.0)]);
    // The ring follows the thumb in the frame a key moves it.
    window.key("right");
    assert_eq!(window.adjusted(), ["value:65536=60@1"]);
    let (ring, width) = ring_at_half();
    assert_eq!(
        window.rings(FILL),
        [(
            Bounds::new(point(ring.origin.x + px(10.0), ring.origin.y), ring.size),
            width
        )]
    );
    // Tab to the next node blurs the slider and removes the ring.
    window.key("tab");
    assert_eq!(
        window.adjusted(),
        ["blur:65536", "focus:65537"],
        "focus moved on"
    );
    assert_eq!(window.rings(FILL), []);
    Ok(())
}

#[test]
fn the_ring_uses_the_default_fill_colour_and_carries_the_opacity() -> TestResult {
    let mut app = TestAppContext::single();
    let mut faded = declaration(padded()?, 50.0);
    faded.fill_color = None;
    faded.props.style.opacity = Some(dekto_core::Opacity::new(0.5)?);
    let mut window = focused(&mut app, faded)?;
    let accent = rgba8(SystemColors::measured(ColorScheme::Light).get(SystemColor::Accent));
    let half = Color { a: 128, ..accent };
    assert_eq!(window.rings(half), [ring_at_half()]);
    assert_eq!(window.rings(accent), []);
    Ok(())
}

#[test]
fn a_flip_and_a_new_accent_redraw_the_parts_with_no_batch_no_event_and_no_layout() -> TestResult {
    let mut app = TestAppContext::single();
    let (base, accent) = open_with_accent(&mut app);
    let mut window = Window { base };
    let mut slider = declaration(padded()?, 50.0);
    slider.track_color = Some(ColorValue::Pair {
        light: TRACK,
        dark: THUMB,
    });
    slider.fill_color = None;
    slider.thumb_color = Some(ColorValue::System(SystemColor::Destructive));
    window.commit(vec![create(SLIDER, slider), append(0, SLIDER)])?;
    window.take_events();
    let parts = |window: &mut Window, scheme, accent: Option<Color>| {
        let system = SystemColors::measured(scheme);
        let track = match scheme {
            ColorScheme::Light => TRACK,
            ColorScheme::Dark => THUMB,
        };
        let fill = accent.unwrap_or(rgba8(system.get(SystemColor::Accent)));
        let thumb = rgba8(system.get(SystemColor::Destructive));
        assert_eq!(window.quads(track).len(), 1, "track in {scheme:?}");
        assert_eq!(window.quads(fill).len(), 1, "fill in {scheme:?}");
        assert_eq!(window.quads(thumb).len(), 1, "thumb in {scheme:?}");
    };
    parts(&mut window, ColorScheme::Light, None);

    let before = window.counters();
    flip(&mut window, ColorScheme::Dark);
    parts(&mut window, ColorScheme::Dark, None);
    // A slider that declares no fill draws the person's accent.
    accent.set(Some(PURPLE));
    notice(&mut window);
    parts(&mut window, ColorScheme::Dark, Some(PURPLE));
    let work = window.counters() - before;
    assert_eq!(work.styled, 0);
    assert_eq!(work.layout_writes, 0);
    assert_eq!(work.measures, 0);
    assert!(window.take_events().is_empty(), "JS is told nothing");

    // The same name, declared: a patch from nothing to it changes no pixel.
    let patched = patch(
        SLIDER,
        SliderPatch {
            fill_color: Patch::Set(ACCENT),
            ..SliderPatch::default()
        },
    );
    window.commit(vec![patched])?;
    parts(&mut window, ColorScheme::Dark, Some(PURPLE));
    Ok(())
}

/// Grey 170, which `NSProgressIndicator` fills its bar with in a window that is not key: the
/// fill of an inactive or a disabled slider over an app's own track.
const GREY: Color = Color {
    r: 170,
    g: 170,
    b: 170,
    a: 255,
};

#[test]
fn the_fill_is_grey_in_a_window_that_is_not_key_with_no_batch_no_event_and_no_layout() -> TestResult
{
    let mut app = TestAppContext::single();
    let accent = rgba8(SystemColors::measured(ColorScheme::Light).get(SystemColor::Accent));
    for (declared, own) in [(Some(FILL.into()), FILL), (None, accent)] {
        let mut slider = declaration(padded()?, 50.0);
        slider.fill_color = declared;
        let mut window = Window::new(&mut app, slider_then_view(slider))?;
        window.key("tab");
        assert_eq!(window.rings(own), [ring_at_half()]);
        window.take_events();
        let key = window.quads(own);
        assert_eq!(key.len(), 1);
        assert_eq!(window.quads(GREY), []);
        let others = (window.quads(TRACK), window.quads(THUMB));

        let before = window.counters();
        window.cx.deactivate_window();
        window.cx.run_until_parked();
        assert_eq!(window.quads(GREY), key);
        assert_eq!(window.quads(own), []);
        // The ring goes with the key window, in neither colour.
        assert_eq!((window.rings(own), window.rings(GREY)), (vec![], vec![]));
        assert_eq!((window.quads(TRACK), window.quads(THUMB)), others);
        assert_eq!(window.shadows().len(), 1);

        window.activate();
        assert_eq!(window.quads(own), key);
        assert_eq!(window.quads(GREY), []);
        let work = window.counters() - before;
        assert_eq!(work.layout_writes, 0);
        assert_eq!(work.measures, 0);
        assert!(window.take_events().is_empty(), "JS is told nothing");
    }
    Ok(())
}

/// Black in Light and white in Dark at `alpha`, `NSSlider`'s inks.
fn ink(scheme: ColorScheme, alpha: u8) -> Color {
    let level = match scheme {
        ColorScheme::Light => 0,
        ColorScheme::Dark => 255,
    };
    Color {
        r: level,
        g: level,
        b: level,
        a: alpha,
    }
}

/// What `color` composites to over a grey `ground`.
fn over(color: Color, ground: f32) -> f32 {
    let alpha = f32::from(color.a) / 255.0;
    f32::from(color.r) * alpha + ground * (1.0 - alpha)
}

/// hue-5d's and hue-10's offscreen probes of `NSSlider`: its track is ink at 25/255, 230 on
/// white and 52 on the dark window's 30, key and not key. The fill is the accent, and 36/255
/// more of the same ink over the track in a window that is not key: 197 and 81.
#[test]
fn an_undeclared_track_and_its_inactive_fill_are_the_ink_of_the_appearance() -> TestResult {
    let mut app = TestAppContext::single();
    let (base, _accent) = open_with_accent(&mut app);
    let mut window = Window { base };
    let mut slider = declaration(padded()?, 50.0);
    slider.track_color = None;
    window.commit(vec![create(SLIDER, slider), append(0, SLIDER)])?;
    for (scheme, ground, track_level, fill_level) in [
        (ColorScheme::Light, 255.0, 230.0, 197.0),
        (ColorScheme::Dark, 30.0, 52.0, 81.0),
    ] {
        flip(&mut window, scheme);
        let (track, grey) = (ink(scheme, 25), ink(scheme, 36));
        let drawn_track = window.quads(track);
        let drawn_fill = window.quads(FILL);
        assert_eq!((drawn_track.len(), drawn_fill.len()), (1, 1), "{scheme:?}");
        assert_eq!(window.quads(grey), []);
        let on_window = over(track, ground);
        assert!((on_window - track_level).abs() < 1.0, "track {on_window}");
        let filled = over(grey, on_window);
        assert!((filled - fill_level).abs() < 1.0, "fill {filled}");

        window.cx.deactivate_window();
        window.cx.run_until_parked();
        assert_eq!(window.quads(track), drawn_track);
        assert_eq!(window.quads(grey), drawn_fill);
        assert_eq!(window.quads(FILL), []);
        window.activate();
    }
    Ok(())
}

/// hue-11's offscreen probe of `NSSlider` disabled in a key window: the fill is 37/255 of ink
/// in all, 218 on white, whatever `trackFillColor` says. The window's key state changes
/// nothing here, and the track and the thumb with its shadow are those of an enabled one.
#[test]
fn a_disabled_sliders_fill_is_a_faint_grey_whatever_its_tint() -> TestResult {
    for declared in [Some(FILL.into()), None] {
        let mut app = TestAppContext::single();
        let (base, _accent) = open_with_accent(&mut app);
        let mut window = Window { base };
        let mut slider = declaration(padded()?, 50.0);
        slider.track_color = None;
        slider.fill_color = declared;
        window.commit(vec![create(SLIDER, slider), append(0, SLIDER)])?;
        for (scheme, ground, level) in [
            (ColorScheme::Light, 255.0, 218.0),
            (ColorScheme::Dark, 30.0, 63.0),
        ] {
            flip(&mut window, scheme);
            let accent = rgba8(SystemColors::measured(scheme).get(SystemColor::Accent));
            let own = declared.map_or(accent, |_| FILL);
            let (track, grey) = (ink(scheme, 25), ink(scheme, 13));
            let filled = window.quads(own);
            assert_eq!(filled.len(), 1, "{scheme:?}");
            let others = |window: &mut Window| {
                let shadows: Vec<_> = window.shadows().iter().map(|cast| cast.bounds).collect();
                (window.quads(track), window.quads(THUMB), shadows)
            };
            let enabled = others(&mut window);
            assert_eq!(enabled.2.len(), 1);
            let disable = |disabled| {
                patch(
                    SLIDER,
                    SliderPatch {
                        disabled: Patch::Set(disabled),
                        ..SliderPatch::default()
                    },
                )
            };
            window.commit(vec![disable(true)])?;
            let total = over(grey, over(track, ground));
            assert!((total - level).abs() < 1.0, "fill {total}");
            for key in [true, false] {
                if !key {
                    window.cx.deactivate_window();
                    window.cx.run_until_parked();
                }
                assert_eq!(window.quads(grey), filled, "{scheme:?} key: {key}");
                assert_eq!(window.quads(own), []);
                assert_eq!(others(&mut window), enabled);
            }
            window.activate();
            window.commit(vec![disable(false)])?;
            assert_eq!(window.quads(own), filled);
            assert_eq!(window.quads(grey), []);
        }
    }
    // Over a track of the app's own the ink could be lost, so the grey is opaque.
    let mut app = TestAppContext::single();
    let mut slider = declaration(padded()?, 50.0);
    slider.disabled = true;
    let mut window = Window::new(&mut app, vec![create(SLIDER, slider), append(0, SLIDER)])?;
    assert_eq!(window.quads(GREY), [bounds(10.0, 17.0, 62.0, 6.0)]);
    assert_eq!(window.quads(FILL), []);
    Ok(())
}

#[test]
fn click_focus_shows_no_ring_until_a_key_makes_it_visible() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = Window::new(&mut app, slider_then_view(declaration(padded()?, 50.0)))?;
    // A press on the thumb focuses the slider without moving its value.
    window.press((70.0, 20.0));
    window.release((70.0, 20.0));
    assert_eq!(window.posted(), ["focus:65536", "start:65536", "end:65536"]);
    assert_eq!(window.rings(FILL), []);
    assert_eq!(window.quads(THUMB), [thumb_at(50.0)]);
    // Any key on a pointer-focused node makes its focus visible, as for every node.
    window.key("left");
    assert_eq!(window.adjusted(), ["value:65536=40@1"]);
    let (ring, width) = ring_at_half();
    assert_eq!(
        window.rings(FILL),
        [(
            Bounds::new(point(ring.origin.x - px(10.0), ring.origin.y), ring.size),
            width
        )]
    );
    // A click elsewhere moves pointer focus away and the ring goes with it.
    window.press((5.0, 45.0));
    window.release((5.0, 45.0));
    assert_eq!(window.adjusted(), ["blur:65536", "focus:65537"]);
    assert_eq!(window.rings(FILL), []);
    Ok(())
}

#[test]
fn a_declared_focus_style_replaces_the_ring() -> TestResult {
    const HIGHLIGHT: Color = Color {
        r: 255,
        g: 255,
        b: 0,
        a: 255,
    };
    let mut app = TestAppContext::single();
    let mut styled = declaration(padded()?, 50.0);
    styled.props.focus_style = Overlay::new(Style {
        background: Some(HIGHLIGHT.into()),
        ..Style::default()
    });
    let mut window = focused(&mut app, styled)?;
    assert_eq!(window.quads(HIGHLIGHT), [bounds(0.0, 0.0, 144.0, 40.0)]);
    assert_eq!(window.rings(FILL), []);
    assert_eq!(window.quads(THUMB), [thumb_at(50.0)]);
    Ok(())
}

#[test]
fn disabled_hidden_and_empty_sliders_never_show_the_ring() -> TestResult {
    let mut app = TestAppContext::single();
    // As JS declares it: not focusable, so Tab skips it to the view.
    let mut disabled = declaration(padded()?, 50.0);
    disabled.disabled = true;
    disabled.props.focusable = false.into();
    let mut window = Window::new(&mut app, slider_then_view(disabled))?;
    window.key("tab");
    assert_eq!(window.posted(), ["focus:65537"]);
    assert_eq!(window.rings(FILL), []);
    // A raw bundle may leave a disabled slider focusable; it still draws no ring, and
    // the ring returns once the slider is enabled while focused.
    let mut window = focused(&mut app, declaration(padded()?, 50.0))?;
    assert_eq!(window.rings(FILL), [ring_at_half()]);
    window.commit(vec![patch(
        SLIDER,
        SliderPatch {
            disabled: Patch::Set(true),
            ..SliderPatch::default()
        },
    )])?;
    assert_eq!(window.rings(FILL), []);
    window.commit(vec![patch(
        SLIDER,
        SliderPatch {
            disabled: Patch::Set(false),
            ..SliderPatch::default()
        },
    )])?;
    assert_eq!(window.rings(FILL), [ring_at_half()]);
    // A slider whose box has no area draws no thumb and so no ring.
    let mut window = focused(&mut app, declaration(sized(0.0, 0.0), 50.0))?;
    assert_eq!(window.quads(THUMB), []);
    assert_eq!(window.rings(FILL), []);
    // Hiding the focused slider blurs it and paints neither.
    let mut window = focused(&mut app, declaration(padded()?, 50.0))?;
    window.commit(vec![hide(SLIDER)])?;
    assert_eq!(window.posted(), ["blur:65536"]);
    assert_eq!(window.rings(FILL), []);
    Ok(())
}

#[test]
fn deactivation_hides_the_ring_and_activation_restores_it() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = focused(&mut app, declaration(padded()?, 50.0))?;
    // The test platform starts with no active window; deactivation needs one.
    window.cx.update(|window, _| window.activate_window());
    window.cx.run_until_parked();
    assert_eq!(window.rings(FILL), [ring_at_half()]);
    window.cx.deactivate_window();
    window.cx.run_until_parked();
    assert_eq!(window.rings(FILL), []);
    window.cx.update(|window, _| window.activate_window());
    window.cx.run_until_parked();
    assert_eq!(window.rings(FILL), [ring_at_half()]);
    assert!(window.posted().is_empty(), "no events for activation");
    Ok(())
}

#[test]
fn menu_slider_keeps_value_keys_and_navigation_never_adjusts_destination() -> TestResult {
    use dekto_core::{
        Finite, Layer, PopoverAlign, PopoverAnchor, PopoverInitialFocus, PopoverLayer,
        PopoverNavigation, PopoverSide,
    };
    for navigation in [PopoverNavigation::Menu, PopoverNavigation::Tab] {
        let mut app = TestAppContext::single();
        let mut window = Window::new(&mut app, vec![])?;
        // Establish keyboard modality before opening the menu.
        window.key("enter");
        let mut other = declaration(sized(200.0, 30.0), 50.0);
        other.props.accessibility = Some(Box::new(dekto_core::Accessibility {
            label: dekto_core::AccessibilityText::new("alpha".into())?,
            ..dekto_core::Accessibility::default()
        }));
        window.commit(vec![
            Op::Create {
                id: id(SLIDER),
                kind: Kind::Slider(Box::new(declaration(sized(200.0, 30.0), 50.0))),
            },
            Op::Create {
                id: id(OTHER),
                kind: Kind::Slider(Box::new(other)),
            },
            view(
                PARENT,
                Props {
                    style: sized(220.0, 100.0).into(),
                    view: Layer::Popover(PopoverLayer {
                        anchor: PopoverAnchor::Point([Finite::new(0.0)?; 2]),
                        side: PopoverSide::Bottom,
                        align: PopoverAlign::Start,
                        offset: NonNegative::ZERO,
                        match_width: false,
                        navigation,
                        initial_focus: PopoverInitialFocus::First,
                    })
                    .into(),
                    ..Props::default()
                },
            ),
            append(PARENT, SLIDER),
            append(PARENT, OTHER),
            append(0, PARENT),
        ])?;
        window.posted();
        window.key("a");
        assert!(
            !window
                .posted()
                .iter()
                .any(|label| label.starts_with("focus:"))
        );
        for (key, expected) in [
            ("right", 60.0),
            ("left", 50.0),
            ("home", 0.0),
            ("end", 100.0),
            ("pagedown", 90.0),
            ("pageup", 100.0),
        ] {
            window.key(key);
            assert_eq!(window.value(SLIDER), Some(expected), "{key}");
            assert_eq!(window.value(OTHER), Some(50.0));
            assert!(
                !window
                    .posted()
                    .iter()
                    .any(|label| label.starts_with("focus:") || label.starts_with("blur:")),
                "{key}"
            );
        }
        window.key("down");
        if navigation == PopoverNavigation::Menu {
            assert_eq!(window.value(SLIDER), Some(100.0));
            assert_eq!(window.value(OTHER), Some(50.0));
            assert!(window.posted().contains(&format!("focus:{OTHER}")));
            window.key("up");
            assert_eq!(window.value(SLIDER), Some(100.0));
            assert_eq!(window.value(OTHER), Some(50.0));
            assert!(window.posted().contains(&format!("focus:{SLIDER}")));
        } else {
            assert_eq!(window.value(SLIDER), Some(90.0));
            assert_eq!(window.value(OTHER), Some(50.0));
            assert!(
                !window
                    .posted()
                    .iter()
                    .any(|label| label.starts_with("focus:"))
            );
        }
    }
    Ok(())
}
