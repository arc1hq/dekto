//! Native Slider paint, pointer drag and keys through the production element in
//! GPUI's scale-2 test window: quad geometry from core's live value, snapping during a
//! drag or a key step, and the events they post, in order, to the surface's real event
//! callback.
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

    /// One key press and release with `modifiers` through GPUI's dispatch to the
    /// surface's key listeners.
    fn key_with(&mut self, name: &str, modifiers: Modifiers) {
        let keystroke = gpui::Keystroke {
            key: name.to_owned(),
            modifiers,
            ..Default::default()
        };
        self.cx.simulate_event(gpui::KeyDownEvent {
            keystroke: keystroke.clone(),
            is_held: false,
            prefer_character_input: false,
        });
        self.cx.simulate_event(gpui::KeyUpEvent { keystroke });
    }

    fn key(&mut self, name: &str) {
        self.key_with(name, Modifiers::default());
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
    // The thumb follows in the same frame: 60% of the 100-point travel from x 20.
    assert_eq!(window.quads(THUMB), [bounds(70.0, 10.0, 20.0, 20.0)]);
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
    assert_eq!(window.quads(THUMB), [bounds(110.0, 10.0, 20.0, 20.0)]);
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
                    focusable: true,
                    style: sized(10.0, 10.0),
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
    window.press(70.0, 20.0);
    assert_eq!(window.posted(), ["focus:65536", "value:65536=50@1"]);
    window.drag(120.0, 20.0);
    assert_eq!(window.posted(), ["value:65536=100@2"]);
    let request = |revision, value| -> Result<Op, tansy_core::ValueError> {
        Ok(Op::SetSliderValue(Box::new(
            tansy_core::SliderValueRequest::new(id(SLIDER), revision, value)?,
        )))
    };
    assert_eq!(window.dragged(), Some(id(SLIDER)));
    window.commit(vec![request(1, 0.0)?])?;
    assert_eq!(window.posted(), ["value:65536=100@2 sync"]);
    window.commit(vec![request(2, 44.0)?])?;
    assert_eq!(window.posted(), ["value:65536=40@3 sync"]);
    window.commit(vec![request(3, 40.0)?])?;
    assert!(window.posted().is_empty());
    window.release(120.0, 20.0);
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
