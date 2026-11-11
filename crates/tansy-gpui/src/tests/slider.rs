//! Native Slider paint and pointer drag through the production element in GPUI's
//! scale-2 test window: quad geometry from core's live value, snapping during a drag,
//! and the events it posts, in order, to the surface's real event callback.
use super::{fixtures::*, *};
use gpui::{Pixels, VisualTestContext};
use tansy_core::{Color, Edges, Patch, PropsPatch, SliderPatch, SliderProps};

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

/// A 140 × 40 box with 10 points of padding: a 120 × 20 content box at (10, 10) of the
/// slider, so the thumb is 20 across and its centre travels from x 20 to x 120.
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
        ..sized(140.0, 40.0)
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
        track_color: Some(TRACK),
        fill_color: Some(FILL),
        thumb_color: Some(THUMB),
        ..SliderProps::default()
    };
    props.props.style = style;
    props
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
    entity: gpui::Entity<Surface>,
    cx: VisualTestContext,
    events: Rc<RefCell<Vec<Event>>>,
}

impl Window {
    fn new(app: &mut TestAppContext, ops: Vec<Op>) -> Result<Self, Box<dyn Error>> {
        let events: Rc<RefCell<Vec<Event>>> = Rc::default();
        let emitted = events.clone();
        let (entity, cx) = app.add_window_view(move |window, cx| {
            surface(
                Rc::new(move |event| emitted.borrow_mut().push(event)),
                window,
                cx,
            )
        });
        let mut cx = cx.clone();
        commit(&mut cx, &entity, ops)?;
        Ok(Self { entity, cx, events })
    }

    fn commit(&mut self, ops: Vec<Op>) -> Result<(), tansy_core::ApplyError> {
        commit(&mut self.cx, &self.entity, ops)
    }

    fn press(&mut self, x: f32, y: f32) {
        self.cx
            .simulate_mouse_down(point(px(x), px(y)), MouseButton::Left, Modifiers::default());
    }

    fn drag(&mut self, x: f32, y: f32) {
        self.cx
            .simulate_mouse_move(point(px(x), px(y)), MouseButton::Left, Modifiers::default());
    }

    fn release(&mut self, x: f32, y: f32) {
        self.cx
            .simulate_mouse_up(point(px(x), px(y)), MouseButton::Left, Modifiers::default());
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
                other => format!("{other:?}"),
            })
            .collect()
    }

    fn value(&mut self, node: u64) -> Option<f64> {
        self.cx.update(|_, cx| {
            self.entity
                .read(cx)
                .tree
                .slider_state(id(node))
                .map(tansy_core::SliderState::value)
        })
    }

    fn dragged(&mut self) -> Option<NodeId> {
        self.cx
            .update(|_, cx| self.entity.read(cx).renderer.dragged_slider())
    }

    fn frames(&mut self) -> u64 {
        self.cx
            .update(|_, cx| self.entity.read(cx).renderer.frames())
    }

    fn counters(&mut self) -> crate::retained::Counters {
        self.cx
            .update(|_, cx| self.entity.read(cx).renderer.counters())
    }

    /// The scene quads of the latest frame drawn in `color`, in logical points.
    fn quads(&mut self, color: Color) -> Vec<Bounds<Pixels>> {
        self.cx.update(|window, _| {
            let scale = window.scale_factor();
            window
                .painted_quads()
                .into_iter()
                .filter(|quad| {
                    quad.background.as_solid().is_some_and(|solid| {
                        let rgba = gpui::Rgba::from(solid);
                        // Channels are in 0..=1, so the rounded products fit in u8.
                        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                        let channel = |value: f32| (value * 255.0).round() as u8;
                        Color::from([
                            channel(rgba.r),
                            channel(rgba.g),
                            channel(rgba.b),
                            channel(rgba.a),
                        ]) == color
                    })
                })
                .map(|quad| {
                    Bounds::new(
                        point(
                            px(quad.bounds.origin.x.0 / scale),
                            px(quad.bounds.origin.y.0 / scale),
                        ),
                        size(
                            px(quad.bounds.size.width.0 / scale),
                            px(quad.bounds.size.height.0 / scale),
                        ),
                    )
                })
                .collect()
        })
    }
}

fn bounds(x: f32, y: f32, width: f32, height: f32) -> Bounds<Pixels> {
    Bounds::new(point(px(x), px(y)), size(px(width), px(height)))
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
    // Every track runs from x 20 to x 120, 4 thick, centred on its content box.
    assert_eq!(
        window.quads(TRACK),
        [
            bounds(20.0, 18.0, 100.0, 4.0),
            bounds(20.0, 58.0, 100.0, 4.0),
            bounds(20.0, 98.0, 100.0, 4.0),
        ]
    );
    // The minimum draws no fill; the others fill to the thumb centre.
    assert_eq!(
        window.quads(FILL),
        [
            bounds(20.0, 58.0, 50.0, 4.0),
            bounds(20.0, 98.0, 100.0, 4.0)
        ]
    );
    // The thumb never leaves the content box.
    assert_eq!(
        window.quads(THUMB),
        [
            bounds(10.0, 10.0, 20.0, 20.0),
            bounds(60.0, 50.0, 20.0, 20.0),
            bounds(110.0, 90.0, 20.0, 20.0),
        ]
    );
    // The renderer's own geometry agrees with the scene.
    let parts = window.cx.update(|_, cx| {
        let surface = window.entity.read(cx);
        surface.renderer.slider_parts(&surface.tree, id(OTHER))
    });
    assert_eq!(
        parts.map(|parts| (parts.track, parts.fill, parts.thumb)),
        Some((
            bounds(20.0, 58.0, 100.0, 4.0),
            bounds(20.0, 58.0, 50.0, 4.0),
            bounds(60.0, 50.0, 20.0, 20.0),
        ))
    );
    Ok(())
}

#[test]
fn the_thumb_diameter_clamps_to_the_content_width_and_the_track_to_the_thumb() -> TestResult {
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
            // Narrower than tall: a 12-point thumb and a track of no length.
            create(SLIDER, declaration(rigid(12.0, 20.0)?, 50.0)),
            append(0, SLIDER),
            // Thinner than the track: track and thumb are both 2 points.
            create(OTHER, declaration(rigid(102.0, 2.0)?, 50.0)),
            append(0, OTHER),
        ],
    )?;
    assert_eq!(
        window.quads(THUMB),
        [bounds(0.0, 4.0, 12.0, 12.0), bounds(50.0, 20.0, 2.0, 2.0)]
    );
    // The first slider's track has no length, so the scene drops it and its fill.
    assert_eq!(window.quads(TRACK), [bounds(1.0, 20.0, 100.0, 2.0)]);
    assert_eq!(window.quads(FILL), [bounds(1.0, 20.0, 50.0, 2.0)]);
    Ok(())
}

#[test]
fn part_colours_carry_the_accumulated_opacity() -> TestResult {
    let mut app = TestAppContext::single();
    let mut faded = declaration(padded()?, 50.0);
    faded.props.style.opacity = Some(tansy_core::Opacity::new(0.5)?);
    let mut window = Window::new(
        &mut app,
        vec![
            view(
                SLIDER,
                Props {
                    style: Style {
                        opacity: Some(tansy_core::Opacity::new(0.5)?),
                        ..Style::default()
                    },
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
    // x 43 is 23% along the track: 23 snaps to 20. Focus moves first, then the drag
    // announces itself before its first value.
    window.press(43.0, 20.0);
    assert_eq!(
        window.posted(),
        ["focus:65536", "start:65536", "value:65536=20@1"]
    );
    assert_eq!(window.value(SLIDER), Some(20.0));
    assert_eq!(window.quads(THUMB), [bounds(30.0, 10.0, 20.0, 20.0)]);
    // 26 snaps to 30; 27 snaps to 30 again and posts nothing; 54 snaps to 50.
    window.drag(46.0, 20.0);
    window.drag(47.0, 20.0);
    window.drag(74.0, 20.0);
    assert_eq!(window.posted(), ["value:65536=30@2", "value:65536=50@3"]);
    assert_eq!(window.quads(THUMB), [bounds(60.0, 10.0, 20.0, 20.0)]);
    assert_eq!(window.quads(FILL), [bounds(20.0, 18.0, 50.0, 4.0)]);
    window.release(74.0, 20.0);
    assert_eq!(window.posted(), ["end:65536"]);
    assert_eq!(window.dragged(), None);
    // A move after release drags nothing.
    window.drag(120.0, 20.0);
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
    window.press(70.0, 20.0);
    assert_eq!(window.posted(), ["focus:65536", "start:65536"]);
    window.drag(-500.0, 900.0);
    assert_eq!(window.value(SLIDER), Some(0.0));
    window.drag(5_000.0, -40.0);
    assert_eq!(window.value(SLIDER), Some(100.0));
    assert_eq!(window.quads(THUMB), [bounds(110.0, 10.0, 20.0, 20.0)]);
    window.release(5_000.0, -40.0);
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
    props.props.focusable = false;
    let mut window = Window::new(&mut app, vec![create(SLIDER, props), append(0, SLIDER)])?;
    window
        .cx
        .simulate_mouse_move(point(px(70.0), px(20.0)), None, Modifiers::default());
    let hovered = window
        .cx
        .update(|_, cx| window.entity.read(cx).renderer.hovered());
    assert_eq!(hovered.last(), Some(&id(SLIDER)));
    window.press(20.0, 20.0);
    window.drag(120.0, 20.0);
    window.release(120.0, 20.0);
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
    window.press(70.0, 20.0);
    window.commit(vec![patch(
        SLIDER,
        SliderPatch {
            disabled: Patch::Set(true),
            ..SliderPatch::default()
        },
    )])?;
    window.drag(120.0, 20.0);
    window.release(120.0, 20.0);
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
    window.press(70.0, 20.0);
    window.commit(vec![slide(false)])?;
    window.release(70.0, 20.0);
    assert_eq!(window.posted(), ["focus:65536", "start:65536", "end:65536"]);
    // Subscribing mid-drag ends no slide that never started.
    window.press(70.0, 20.0);
    window.commit(vec![slide(true)])?;
    window.release(70.0, 20.0);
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
    window.press(70.0, 20.0);
    window.drag(90.0, 20.0);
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
    window.drag(120.0, 20.0);
    window.release(120.0, 20.0);
    assert_eq!(
        window.posted(),
        ["focus:65536", "start:65536", "value:65536=70@1"]
    );
    assert_eq!(window.value(OTHER), Some(50.0));

    window.press(70.0, 20.0);
    assert_eq!(window.dragged(), Some(id(OTHER)));
    window.commit(vec![hide(OTHER)])?;
    assert_eq!(window.dragged(), None);
    window.drag(120.0, 20.0);
    window.release(120.0, 20.0);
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
    window.press(20.0, 20.0);
    let before = window.counters();
    let frames = window.frames();
    window.drag(70.0, 20.0);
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
    assert_eq!(window.quads(THUMB), [bounds(60.0, 10.0, 20.0, 20.0)]);
    // A move that keeps the snapped value draws nothing.
    let frames = window.frames();
    window.drag(71.0, 20.0);
    assert_eq!(window.frames(), frames);
    Ok(())
}

#[test]
fn an_unsubscribed_slider_moves_and_posts_nothing() -> TestResult {
    let mut app = TestAppContext::single();
    let mut quiet = declaration(padded()?, 0.0);
    quiet.value_change = false;
    quiet.slide = false;
    quiet.props.focusable = false;
    let mut slides = declaration(padded()?, 0.0);
    slides.value_change = false;
    slides.props.focusable = false;
    let mut window = Window::new(
        &mut app,
        vec![
            create(SLIDER, quiet),
            append(0, SLIDER),
            create(OTHER, slides),
            append(0, OTHER),
        ],
    )?;
    window.press(20.0, 20.0);
    window.drag(70.0, 20.0);
    window.release(70.0, 20.0);
    assert!(window.posted().is_empty());
    assert_eq!(window.value(SLIDER), Some(50.0));
    // Subscribed to slide only: start and end, no values.
    window.press(20.0, 60.0);
    window.drag(120.0, 60.0);
    window.release(120.0, 60.0);
    assert_eq!(window.posted(), ["start:65537", "end:65537"]);
    assert_eq!(window.value(OTHER), Some(100.0));
    Ok(())
}
