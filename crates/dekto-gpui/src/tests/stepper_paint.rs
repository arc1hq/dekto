//! Native Stepper geometry and chrome through the production element in GPUI's test
//! window: intrinsic frame, device-rounded halves, the face, divider, chevrons, pressed
//! half and focus ring, and the work a value change or a plain tree costs.
use super::support::{TestWindow, logical, test_window_harness};
use super::{fixtures::*, *};
use crate::selection_colors::{SelectionColors, StepperColors, TestReader};
use crate::tests::support::bounds;
use dekto_core::{Edges, Opacity, Overflow, Overlay, Patch, PropsPatch, SliderProps, StepperProps};
use gpui::{Hsla, Pixels};
use std::cell::Cell;

/// Creation order is identity order: the parent, then any sibling, then the Stepper.
const PARENT: u64 = 65_536;

const OTHER: u64 = 65_537;

const STEPPER: u64 = 65_538;

/// Chrome of the palette every surface here starts with: the measured Light look.
const LIGHT: StepperColors = SelectionColors::FALLBACK.stepper;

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

    /// Solid-filled scene quads of the latest frame in `color`, in logical points.
    fn fills(&mut self, color: Hsla) -> Vec<Bounds<Pixels>> {
        self.cx.update(|window, _| {
            let scale = window.scale_factor();
            window
                .painted_quads()
                .into_iter()
                .filter(|quad| {
                    quad.background.as_solid() == Some(color) && quad.border_widths.top.0 == 0.0
                })
                .map(|quad| logical(quad.bounds, scale))
                .collect()
        })
    }

    fn records(&mut self) -> usize {
        self.read(|surface| surface.renderer.stepper_records())
    }

    fn divider(&mut self, node: u64) -> Option<Pixels> {
        self.read_with(|surface, cx| {
            surface
                .renderer
                .stepper_geometry(surface.tree(cx), id(node))
                .map(|(_, divider)| divider)
        })
    }

    /// Notifies the view so the next frame redraws it. Unlike [`TestWindow::redraw`]
    /// it neither refreshes the window nor settles the executor.
    fn redraw(&mut self) {
        let entity = self.entity.clone();
        self.cx
            .update(|_, cx| entity.update(cx, |_, cx| cx.notify()));
    }
}

/// An opaque grey whose sRGB channels are each `channel`, as the captures report it.
fn grey(channel: u8) -> Hsla {
    Hsla {
        h: 0.0,
        s: 0.0,
        l: f32::from(channel) / 255.0,
        a: 1.0,
    }
}

/// How far an Up chevron's path reaches above its half's centre, and a Down chevron's
/// below: the centre-line apex (2.25) plus the mitre of a 0.8-point half stroke on 45
/// degree arms (0.8 * sqrt 2).
const CHEVRON_REACH: f32 = 2.25 + 0.8 * std::f32::consts::SQRT_2;

/// How far a chevron's round caps reach on the other side of its half's centre: the
/// arm ends 2.75 from it plus the cap radius.
const CAP_REACH: f32 = 2.75 + 0.8;

/// Whether two logical lengths agree to well under a device pixel.
fn near(left: Pixels, right: f32) -> bool {
    (f32::from(left) - right).abs() < 1e-3
}

fn stepper(node: u64, props: StepperProps) -> Op {
    Op::Create {
        id: id(node),
        kind: Kind::Stepper(Box::new(props)),
    }
}

fn styled_stepper(style: Style) -> StepperProps {
    let mut props = StepperProps::default();
    *props.props.style = style;
    props
}

/// A View with 10 points of padding and no clip, so rings outside the frame stay inside
/// the window.
fn padded(extra: &Style) -> Result<Op, Box<dyn Error>> {
    let edge = NonNegative::new(10.0)?;
    Ok(view(
        PARENT,
        styled(Style {
            padding: Some(Edges {
                top: edge,
                right: edge,
                bottom: edge,
                left: edge,
            }),
            align: Some(dekto_core::Align::Start),
            ..extra.clone()
        }),
    ))
}

/// A Stepper at (10, 10) inside the padded parent.
fn mounted(app: &mut TestAppContext, props: StepperProps) -> Result<Window, Box<dyn Error>> {
    Window::new(
        app,
        vec![
            padded(&Style::default())?,
            stepper(STEPPER, props),
            append(PARENT, STEPPER),
            append(0, PARENT),
        ],
    )
}

#[test]
fn auto_sides_take_the_native_frame_and_declared_sides_win() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = Window::new(
        &mut app,
        vec![
            padded(&Style::default())?,
            stepper(
                OTHER,
                styled_stepper(Style {
                    width: Some(points(44.0)),
                    ..Style::default()
                }),
            ),
            stepper(STEPPER, StepperProps::default()),
            append(PARENT, STEPPER),
            append(PARENT, OTHER),
            append(0, PARENT),
        ],
    )?;
    // A stretching column parent would make an auto-width leaf as wide as itself.
    assert_eq!(
        window.painted(STEPPER),
        Some(bounds(10.0, 10.0, 20.0, 26.0))
    );
    assert_eq!(window.painted(OTHER), Some(bounds(10.0, 36.0, 44.0, 26.0)));
    window.commit(vec![Op::Patch {
        id: id(OTHER),
        props: PropsPatch {
            style: Patch::Set(
                Style {
                    height: Some(points(30.0)),
                    ..Style::default()
                }
                .into(),
            ),
            ..PropsPatch::default()
        },
    }])?;
    assert_eq!(window.painted(OTHER), Some(bounds(10.0, 36.0, 20.0, 30.0)));
    Ok(())
}

#[test]
fn flex_pressure_never_shrinks_an_auto_stepper_below_its_native_frame() -> TestResult {
    let mut app = TestAppContext::single();
    // The padded column leaves 10 pt of height for two 26 pt steppers.
    let mut window = Window::new(
        &mut app,
        vec![
            padded(&Style {
                height: Some(points(30.0)),
                ..Style::default()
            })?,
            stepper(OTHER, StepperProps::default()),
            stepper(STEPPER, StepperProps::default()),
            append(PARENT, STEPPER),
            append(PARENT, OTHER),
            append(0, PARENT),
        ],
    )?;
    assert_eq!(
        window.painted(STEPPER),
        Some(bounds(10.0, 10.0, 20.0, 26.0))
    );
    assert_eq!(window.painted(OTHER), Some(bounds(10.0, 36.0, 20.0, 26.0)));
    Ok(())
}

#[test]
fn halves_and_divider_round_to_device_pixels_at_both_scales() -> TestResult {
    let mut app = TestAppContext::single();
    // An odd height puts the midpoint on a half point: 10 + 12.5.
    let mut window = mounted(&mut app, styled_stepper(sized(20.0, 25.0)))?;
    let face = window.fills(LIGHT.face);
    assert_eq!(face, [bounds(10.0, 10.0, 20.0, 25.0)]);
    // At 2x the divider is the exact midpoint and the 1 pt line straddles it.
    assert_eq!(window.divider(STEPPER), Some(px(22.5)));
    assert_eq!(window.fills(LIGHT.pressed), [bounds(13.0, 22.0, 14.0, 1.0)]);
    let paths = window.paths();
    let [
        RecordedPath {
            bounds: chevrons,
            color: ink,
            ..
        },
    ] = paths.as_slice()
    else {
        return Err(format!("one chevron path: {paths:?}").into());
    };
    assert_eq!(*ink, LIGHT.ink);
    // Arms reach 5 across from the centre line plus a 0.8 round cap: 11.6 wide, centred.
    // Half centres snap to device pixels, 16.25 to 16.5 and 28.75 to 29.
    assert!(near(chevrons.size.width, 11.6), "{chevrons:?}");
    assert!(near(chevrons.origin.x, 14.2), "{chevrons:?}");
    let up_centre = 16.5;
    let down_centre = 29.0;
    assert!(
        near(chevrons.origin.y, up_centre - CHEVRON_REACH),
        "{chevrons:?}"
    );
    assert!(
        near(chevrons.bottom(), down_centre + CHEVRON_REACH),
        "{chevrons:?}"
    );

    window.cx.update(|window, _| window.set_scale_factor(1.0));
    window.redraw();
    // At 1x the midpoint rounds down to whole points and the line sits below it.
    assert_eq!(window.divider(STEPPER), Some(px(23.0)));
    assert_eq!(window.fills(LIGHT.pressed), [bounds(13.0, 23.0, 14.0, 1.0)]);
    let paths = window.paths();
    let [
        RecordedPath {
            bounds: chevrons, ..
        },
    ] = paths.as_slice()
    else {
        return Err(format!("one chevron path: {paths:?}").into());
    };
    // Halves end at 23 now; centres snap to whole pixels: 16.5 rounds to 17, 29 stays.
    assert!(
        near(chevrons.origin.y, 17.0 - CHEVRON_REACH),
        "{chevrons:?}"
    );
    assert!(
        near(chevrons.bottom(), 29.0 + CHEVRON_REACH),
        "{chevrons:?}"
    );
    assert!(near(chevrons.origin.x, 14.2), "{chevrons:?}");
    Ok(())
}

#[test]
fn chrome_records_for_steppers_and_for_no_other_kind() -> TestResult {
    let mut app = TestAppContext::single();
    let mut slider_props = SliderProps {
        max: 10.0,
        ..SliderProps::default()
    };
    *slider_props.props.style = sized(100.0, 20.0);
    let mut window = Window::new(
        &mut app,
        vec![
            padded(&Style::default())?,
            Op::Create {
                id: id(OTHER),
                kind: Kind::Slider(Box::new(slider_props)),
            },
            append(PARENT, OTHER),
            append(0, PARENT),
        ],
    )?;
    window.redraw();
    assert_eq!(window.records(), 0);
    assert!(window.fills(LIGHT.face).is_empty());
    assert!(window.paths().is_empty());

    window.commit(vec![
        stepper(STEPPER, StepperProps::default()),
        append(PARENT, STEPPER),
    ])?;
    let before = window.records();
    assert!(before > 0);
    window.redraw();
    // One visit per frame for the one Stepper: the slider and views take none.
    assert_eq!(window.records(), before + 1);
    assert_eq!(window.fills(LIGHT.face), [bounds(10.0, 30.0, 20.0, 26.0)]);
    assert_eq!(window.fills(LIGHT.pressed), [bounds(13.0, 42.5, 14.0, 1.0)]);
    assert_eq!(window.paths().len(), 1);
    // No border: the ST-0 capture shows none, so the face is a plain rounded fill.
    let radius = window.cx.update(|window, _| {
        let scale = window.scale_factor();
        window
            .painted_quads()
            .into_iter()
            .filter(|quad| quad.background.as_solid() == Some(LIGHT.face))
            .map(|quad| {
                (
                    quad.corner_radii.top_left.0 / scale,
                    quad.border_widths.top.0,
                )
            })
            .collect::<Vec<_>>()
    });
    assert_eq!(radius, [(5.0, 0.0)]);
    Ok(())
}

#[test]
fn the_pressed_half_follows_the_held_accessor() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = mounted(
        &mut app,
        StepperProps {
            max: 1.0,
            wraps: false,
            ..StepperProps::default()
        },
    )?;
    let upper = bounds(10.0, 10.0, 20.0, 13.0);
    let lower = bounds(10.0, 23.0, 20.0, 13.0);
    // At a non-wrapping bound the divider takes the dimmed colour in the unavailable half:
    // at the maximum only its lower half point keeps the idle colour, at 0 its upper.
    let line_at_max = bounds(13.0, 23.0, 14.0, 0.5);
    let line_at_min = bounds(13.0, 22.5, 14.0, 0.5);
    window.press((20.0, 15.0));
    // 0 → 1 reaches the non-wrapping maximum: repeat stops, the half stays pressed.
    assert_eq!(window.stepper_value(STEPPER), Some(1.0));
    assert_eq!(window.fills(LIGHT.pressed), [upper]);
    // Leaving the half pauses the hold and shows the idle divider.
    window.drag((60.0, 15.0));
    assert_eq!(window.fills(LIGHT.pressed), [line_at_max]);
    window.drag((20.0, 12.0));
    assert_eq!(window.fills(LIGHT.pressed), [upper]);
    // Moving into the other half never changes direction: nothing shows pressed.
    window.drag((20.0, 30.0));
    assert_eq!(window.fills(LIGHT.pressed), [line_at_max]);
    window.release((20.0, 30.0));
    assert_eq!(window.fills(LIGHT.pressed), [line_at_max]);
    window.press((20.0, 30.0));
    assert_eq!(window.stepper_value(STEPPER), Some(0.0));
    assert_eq!(window.fills(LIGHT.pressed), [lower]);
    window.release((20.0, 30.0));
    assert_eq!(window.fills(LIGHT.pressed), [line_at_min]);
    Ok(())
}

#[test]
fn a_disabled_stepper_draws_lighter_opaque_colours_and_never_shows_pressed_or_ring() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = mounted(
        &mut app,
        StepperProps {
            disabled: true,
            ..StepperProps::default()
        },
    )?;
    // A lighter face, divider and ink, not the enabled colours at an alpha.
    assert!(window.fills(LIGHT.face).is_empty());
    assert_eq!(
        window.fills(LIGHT.disabled_face),
        [bounds(10.0, 10.0, 20.0, 26.0)]
    );
    assert_eq!(
        window.fills(LIGHT.disabled_divider),
        [bounds(13.0, 22.5, 14.0, 1.0)]
    );
    let paths = window.paths();
    assert_eq!(
        paths.iter().map(|path| path.color).collect::<Vec<_>>(),
        [LIGHT.disabled_ink]
    );
    window.press((20.0, 15.0));
    window.key("tab");
    assert_eq!(window.stepper_value(STEPPER), Some(0.0));
    assert!(window.fills(LIGHT.pressed).is_empty());
    assert!(window.rings(LIGHT.ring).is_empty());
    Ok(())
}

#[test]
fn the_ring_shows_only_for_keyboard_visible_focus() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = mounted(&mut app, StepperProps::default())?;
    assert!(window.rings(LIGHT.ring).is_empty());
    window.press((20.0, 15.0));
    window.release((20.0, 15.0));
    // Pointer focus alone draws no ring.
    assert!(window.rings(LIGHT.ring).is_empty());
    window.key("tab");
    window.key("tab");
    // 3 points outside the frame and half a point over the face's edge, with the face's
    // corner radius grown by the outset.
    assert_eq!(
        window.rings(LIGHT.ring),
        [(bounds(7.0, 7.0, 26.0, 32.0), 3.5, 8.0)]
    );
    Ok(())
}

#[test]
fn a_declared_focus_style_replaces_the_ring() -> TestResult {
    let mut app = TestAppContext::single();
    let mut props = StepperProps::default();
    props.props.focus_style = Overlay::new(Style {
        opacity: Some(Opacity::new(0.5)?),
        ..Style::default()
    });
    let mut window = mounted(&mut app, props)?;
    window.key("tab");
    assert!(window.rings(LIGHT.ring).is_empty());
    // The overlay applies instead.
    assert_eq!(
        window.fills(LIGHT.face.opacity(0.5)),
        [bounds(10.0, 10.0, 20.0, 26.0)]
    );
    Ok(())
}

#[test]
fn inherited_opacity_and_ancestor_clips_apply_to_every_part() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = Window::new(
        &mut app,
        vec![
            padded(&Style {
                opacity: Some(Opacity::new(0.5)?),
                ..Style::default()
            })?,
            view(
                OTHER,
                styled(Style {
                    overflow: Some(Overflow::Hidden),
                    shrink: Some(NonNegative::ZERO),
                    ..sized(40.0, 10.0)
                }),
            ),
            append(PARENT, OTHER),
            stepper(STEPPER, StepperProps::default()),
            append(OTHER, STEPPER),
            append(0, PARENT),
        ],
    )?;
    // The face keeps its 26-point native frame (flex never shrinks it); the scene clips
    // it to the parent's 10-point padding box.
    assert_eq!(
        window.fills(LIGHT.face.opacity(0.5)),
        [bounds(10.0, 10.0, 20.0, 26.0)]
    );
    // The clip moves nothing: the halves split at the middle of the whole face, which lies
    // below what shows of it, so no line does.
    assert_eq!(window.divider(STEPPER), Some(px(23.0)));
    assert_eq!(window.fills(LIGHT.pressed.opacity(0.5)), []);
    let paths = window.paths();
    let [
        RecordedPath {
            clip, color: ink, ..
        },
    ] = paths.as_slice()
    else {
        return Err(format!("one chevron path: {paths:?}").into());
    };
    assert_eq!(*clip, bounds(10.0, 10.0, 40.0, 10.0));
    assert_eq!(*ink, LIGHT.ink.opacity(0.5));
    Ok(())
}

/// The top of a Stepper that is partly cut off, and the part of the window that shows it.
struct Cut {
    name: &'static str,
    /// The top edge of the 26-point face.
    top: f32,
    /// What its parent or the window leaves of it, from top to bottom.
    shown: std::ops::Range<f32>,
    ops: Vec<Op>,
}

impl Cut {
    /// A Stepper whose face starts `shift` points below the top of a scroll box `height`
    /// points high at (10, 10).
    fn by_scroll_box(name: &'static str, height: f32, shift: f32) -> Result<Self, Box<dyn Error>> {
        let zero = dekto_core::Finite::new(0.0)?;
        let face = styled_stepper(Style {
            margin: Some(super::support::margins([
                dekto_core::Finite::new(f64::from(shift))?,
                zero,
                zero,
                zero,
            ])),
            ..Style::default()
        });
        let scroller = Props {
            style: Style {
                shrink: Some(NonNegative::ZERO),
                align: Some(dekto_core::Align::Start),
                ..sized(40.0, f64::from(height))
            }
            .into(),
            scroll: dekto_core::Scroll::Vertical,
            ..Props::default()
        };
        let top = 10.0 + shift;
        Ok(Self {
            name,
            top,
            shown: top.max(10.0)..(top + 26.0).min(10.0 + height),
            ops: vec![
                padded(&Style::default())?,
                view(OTHER, scroller),
                append(PARENT, OTHER),
                stepper(STEPPER, face),
                append(OTHER, STEPPER),
                append(0, PARENT),
            ],
        })
    }

    /// One whose last `hidden` points lie below the bottom edge of a window `height` high.
    fn by_window(name: &'static str, height: f32, hidden: f32) -> Result<Self, Box<dyn Error>> {
        let top = height - 26.0 + hidden;
        let spacer = Style {
            shrink: Some(NonNegative::ZERO),
            ..sized(10.0, f64::from(top - 10.0))
        };
        Ok(Self {
            name,
            top,
            shown: top..height,
            ops: vec![
                padded(&Style::default())?,
                view(OTHER, styled(spacer)),
                append(PARENT, OTHER),
                stepper(STEPPER, StepperProps::default()),
                append(PARENT, STEPPER),
                append(0, PARENT),
            ],
        })
    }
}

/// A 640 by 480 window with each cut a person can scroll or size a Stepper into.
fn cuts() -> Result<[Cut; 5], Box<dyn Error>> {
    Ok([
        Cut::by_scroll_box("below its middle", 20.0, 0.0)?,
        Cut::by_scroll_box("above its middle", 26.0, -8.0)?,
        Cut::by_scroll_box("to its Up half", 10.0, 0.0)?,
        Cut::by_scroll_box("to its Down half", 26.0, -16.0)?,
        Cut::by_window("by the window's edge", 480.0, 9.0)?,
    ])
}

fn cut_window(ops: Vec<Op>) -> Result<Window, Box<dyn Error>> {
    Ok(Window {
        base: TestWindow::committed(ops)?,
    })
}

#[test]
fn a_cut_stepper_draws_every_part_where_the_whole_one_does() -> TestResult {
    for Cut {
        name,
        top,
        shown,
        ops,
    } in cuts()?
    {
        let mut window = cut_window(ops)?;
        assert_eq!(
            window.fills(LIGHT.face),
            [bounds(10.0, top, 20.0, 26.0)],
            "{name}"
        );
        assert_eq!(window.divider(STEPPER), Some(px(top + 13.0)), "{name}");
        // GPUI records no quad that its clip hides.
        let line = shown
            .contains(&(top + 13.0))
            .then(|| bounds(13.0, top + 12.5, 14.0, 1.0));
        assert_eq!(
            window.fills(LIGHT.pressed),
            line.into_iter().collect::<Vec<_>>(),
            "{name}"
        );
        let paths = window.paths();
        let [
            RecordedPath {
                bounds: chevrons,
                clip,
                ..
            },
        ] = paths.as_slice()
        else {
            return Err(format!("{name}: one chevron path: {paths:?}").into());
        };
        // The halves' centres, 6.5 and 19.5 down the face.
        assert!(
            near(chevrons.origin.y, top + 6.5 - CHEVRON_REACH)
                && near(chevrons.bottom(), top + 19.5 + CHEVRON_REACH),
            "{name}: {chevrons:?}"
        );
        // Only what shows of them is drawn.
        assert!(
            near(clip.origin.y.max(px(top)), shown.start)
                && near(clip.bottom().min(px(top + 26.0)), shown.end),
            "{name}: {clip:?}"
        );
    }
    Ok(())
}

#[test]
fn a_press_on_a_cut_stepper_does_what_is_drawn_there() -> TestResult {
    let mut pressed = 0;
    for cut in cuts()? {
        let name = cut.name;
        let middle = cut.top + 13.0;
        // Just inside each edge of what shows, and on both sides of the line if it does.
        for y in [
            cut.shown.start + 0.5,
            middle - 0.5,
            middle + 0.5,
            cut.shown.end - 0.5,
        ] {
            if !cut.shown.contains(&y) {
                continue;
            }
            let mut window = cut_window(cut.ops.clone())?;
            window.press((20.0, y));
            let (value, half) = if y < middle {
                (1.0, cut.top)
            } else {
                // One below 0, which wraps in the default range.
                (59.0, middle)
            };
            assert_eq!(window.stepper_value(STEPPER), Some(value), "{name}, at {y}");
            assert_eq!(
                window.fills(LIGHT.pressed),
                [bounds(10.0, half, 20.0, 13.0)],
                "{name}, at {y}"
            );
            pressed += 1;
        }
    }
    // Four in each cut that shows both halves, two in each that shows one.
    assert_eq!(pressed, 16);
    Ok(())
}

#[test]
fn a_stepper_without_area_paints_nothing() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = mounted(&mut app, styled_stepper(sized(0.0, 26.0)))?;
    assert!(window.records() > 0);
    assert!(window.fills(LIGHT.face).is_empty());
    assert!(window.fills(LIGHT.pressed).is_empty());
    assert!(window.paths().is_empty());
    window.key("tab");
    assert!(window.rings(LIGHT.ring).is_empty());
    Ok(())
}

#[test]
fn a_native_value_change_repaints_without_layout_or_restyle() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = mounted(&mut app, StepperProps::default())?;
    window.key("tab");
    let (frames, before) = (window.frames(), window.counters());
    window.key("up");
    assert_eq!(window.stepper_value(STEPPER), Some(1.0));
    assert!(window.frames() > frames);
    let work = window.counters() - before;
    assert_eq!(work.styled, 0);
    assert_eq!(work.layout_writes, 0);
    assert_eq!(work.measures, 0);
    assert_eq!(work.shapes, 0);
    assert_eq!(window.paths().len(), 1);
    Ok(())
}

#[test]
fn an_appearance_switch_recolours_without_other_input() -> TestResult {
    let mut app = TestAppContext::single();
    let palette = Rc::new(Cell::new(SelectionColors::FALLBACK));
    let read = palette.clone();
    app.update(|cx| cx.set_global(TestReader(Rc::new(move |_, _| read.get()))));
    let mut window = mounted(&mut app, StepperProps::default())?;
    assert_eq!(window.fills(LIGHT.face).len(), 1);
    let dark = SelectionColors::FALLBACK.with_appearance(gpui::WindowAppearance::Dark);
    assert_ne!(dark.stepper.face, LIGHT.face);
    assert_eq!(dark.stepper.ring, LIGHT.ring);
    palette.set(dark);
    let frames = window.frames();
    // Same callback as observe_window_appearance, which the test window cannot fire.
    window.base.cx.update(|gpui_window, cx| {
        window.base.entity.update(cx, |surface, cx| {
            surface.refresh_selection_colors(gpui_window, cx);
        });
    });
    assert_eq!(window.frames(), frames + 1);
    assert!(window.fills(LIGHT.face).is_empty());
    assert_eq!(
        window.fills(dark.stepper.face),
        [bounds(10.0, 10.0, 20.0, 26.0)]
    );
    let paths = window.paths();
    assert_eq!(
        paths.iter().map(|path| path.color).collect::<Vec<_>>(),
        [dark.stepper.ink]
    );
    Ok(())
}

#[test]
fn a_plain_tree_records_no_stepper_work_and_no_extra_ops() -> TestResult {
    let mut app = TestAppContext::single();
    let coloured = |shade: u8| {
        styled(Style {
            background: Some(
                dekto_core::Color {
                    r: shade,
                    g: 0,
                    b: 0,
                    a: 255,
                }
                .into(),
            ),
            ..sized(30.0, 10.0)
        })
    };
    let mut window = Window::new(
        &mut app,
        vec![
            view(PARENT, coloured(10)),
            append(0, PARENT),
            view(OTHER, coloured(20)),
            append(PARENT, OTHER),
            view(STEPPER, coloured(30)),
            append(PARENT, STEPPER),
        ],
    )?;
    let before = window.counters();
    window.redraw();
    let work = window.counters() - before;
    assert_eq!(work.painted, 4);
    // The window fill and three backgrounds in one quad run; nothing else.
    assert_eq!(
        window.read(|surface| surface.renderer.paint_op_count()),
        PaintOps { ops: 1, quads: 4 }
    );
    assert_eq!(window.records(), 0);
    assert!(window.paths().is_empty());
    Ok(())
}

#[test]
fn enabled_and_disabled_chrome_use_the_measured_colours_in_each_appearance() -> TestResult {
    let mut app = TestAppContext::single();
    let dark = SelectionColors::FALLBACK.with_appearance(gpui::WindowAppearance::Dark);
    // Raw 2x samples, face / divider / ink: ST-0 for enabled, ST-7 for disabled.
    for (palette, enabled, disabled) in [
        (SelectionColors::FALLBACK, [236, 213, 36], [245, 221, 182]),
        (dark, [47, 67, 223], [38, 59, 92]),
    ] {
        app.update(|cx| cx.set_global(TestReader(Rc::new(move |_, _| palette))));
        let mut window = Window::new(
            &mut app,
            vec![
                padded(&Style::default())?,
                stepper(OTHER, StepperProps::default()),
                stepper(
                    STEPPER,
                    StepperProps {
                        disabled: true,
                        ..StepperProps::default()
                    },
                ),
                append(PARENT, OTHER),
                append(PARENT, STEPPER),
                append(0, PARENT),
            ],
        )?;
        let [face, divider, ink] = enabled.map(grey);
        assert_eq!(window.fills(face), [bounds(10.0, 10.0, 20.0, 26.0)]);
        assert_eq!(window.fills(divider), [bounds(13.0, 22.5, 14.0, 1.0)]);
        let [disabled_face, disabled_divider, disabled_ink] = disabled.map(grey);
        assert_eq!(
            window.fills(disabled_face),
            [bounds(10.0, 36.0, 20.0, 26.0)]
        );
        assert_eq!(
            window.fills(disabled_divider),
            [bounds(13.0, 48.5, 14.0, 1.0)]
        );
        let paths = window.paths();
        assert_eq!(
            paths.iter().map(|path| path.color).collect::<Vec<_>>(),
            [ink, disabled_ink]
        );
    }
    Ok(())
}

/// A non-wrapping 0…10 Stepper whose live value starts at `value`.
fn bounded(value: f64, wraps: bool) -> StepperProps {
    StepperProps {
        max: 10.0,
        wraps,
        default_value: Some(value),
        ..StepperProps::default()
    }
}

/// Inks of the latest frame's chevron paths, in paint order.
fn inks(window: &mut Window) -> Vec<Hsla> {
    window.paths().into_iter().map(|path| path.color).collect()
}

#[test]
fn a_non_wrapping_bound_dims_the_half_that_cannot_act() -> TestResult {
    let mut app = TestAppContext::single();
    let upper = bounds(10.0, 10.0, 20.0, 13.0);
    let lower = bounds(10.0, 23.0, 20.0, 13.0);
    let line_above = bounds(13.0, 22.5, 14.0, 0.5);
    let line_below = bounds(13.0, 23.0, 14.0, 0.5);

    // At the minimum Down cannot act: its half, its side of the divider and its chevron
    // take the disabled colours, and the two chevrons become two paths.
    let mut window = mounted(&mut app, bounded(0.0, false))?;
    assert_eq!(window.fills(LIGHT.face), [upper]);
    assert_eq!(window.fills(LIGHT.disabled_face), [lower]);
    assert_eq!(window.fills(LIGHT.pressed), [line_above]);
    assert_eq!(window.fills(LIGHT.disabled_divider), [line_below]);
    let paths = window.paths();
    let [
        RecordedPath {
            bounds: up,
            color: up_ink,
            ..
        },
        RecordedPath {
            bounds: down,
            color: down_ink,
            ..
        },
    ] = paths.as_slice()
    else {
        return Err(format!("two chevron paths: {paths:?}").into());
    };
    assert_eq!((*up_ink, *down_ink), (LIGHT.ink, LIGHT.disabled_ink));
    // Each path is one chevron centred in its half (16.5 and 29.5): the apex mitre on the
    // pointing side and the round caps on the other.
    assert!(near(up.origin.y, 16.5 - CHEVRON_REACH), "{up:?}");
    assert!(near(up.bottom(), 16.5 + CAP_REACH), "{up:?}");
    assert!(near(down.origin.y, 29.5 - CAP_REACH), "{down:?}");
    assert!(near(down.bottom(), 29.5 + CHEVRON_REACH), "{down:?}");
    assert!(near(up.size.width, 11.6) && near(down.size.width, 11.6));

    // At the maximum the reverse.
    let mut window = mounted(&mut app, bounded(10.0, false))?;
    assert_eq!(window.fills(LIGHT.disabled_face), [upper]);
    assert_eq!(window.fills(LIGHT.face), [lower]);
    assert_eq!(window.fills(LIGHT.disabled_divider), [line_above]);
    assert_eq!(window.fills(LIGHT.pressed), [line_below]);
    assert_eq!(inks(&mut window), [LIGHT.disabled_ink, LIGHT.ink]);

    // Inside the range, and at either bound of a wrapping Stepper, nothing dims and both
    // chevrons stay one path.
    for (value, wraps) in [(5.0, false), (0.0, true), (10.0, true)] {
        let mut window = mounted(&mut app, bounded(value, wraps))?;
        assert_eq!(
            window.fills(LIGHT.face),
            [bounds(10.0, 10.0, 20.0, 26.0)],
            "{value} {wraps}"
        );
        assert!(window.fills(LIGHT.disabled_face).is_empty());
        assert!(window.fills(LIGHT.disabled_divider).is_empty());
        assert_eq!(inks(&mut window), [LIGHT.ink], "{value} {wraps}");
    }
    Ok(())
}

#[test]
fn a_held_repeat_dims_the_arrow_on_the_frame_it_reaches_the_bound() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = mounted(
        &mut app,
        StepperProps {
            max: 2.0,
            wraps: false,
            ..StepperProps::default()
        },
    )?;
    assert_eq!(inks(&mut window), [LIGHT.ink, LIGHT.disabled_ink]);
    window.press((20.0, 15.0));
    assert_eq!(window.stepper_value(STEPPER), Some(1.0));
    assert_eq!(inks(&mut window), [LIGHT.ink]);
    let frames = window.frames();
    // The repeat timer is the only input: its step to the maximum draws the dimmed Up
    // half in the frame it requests, under the held half's pressed fill.
    window
        .cx
        .executor()
        .advance_clock(std::time::Duration::from_millis(500));
    window.cx.run_until_parked();
    assert_eq!(window.stepper_value(STEPPER), Some(2.0));
    assert_eq!(window.frames(), frames + 1);
    assert_eq!(inks(&mut window), [LIGHT.disabled_ink, LIGHT.ink]);
    assert_eq!(
        window.fills(LIGHT.disabled_face),
        [bounds(10.0, 10.0, 20.0, 13.0)]
    );
    assert_eq!(
        window.fills(LIGHT.pressed),
        [bounds(10.0, 10.0, 20.0, 13.0)]
    );
    window.release((20.0, 15.0));
    assert_eq!(inks(&mut window), [LIGHT.disabled_ink, LIGHT.ink]);
    Ok(())
}

#[test]
fn a_js_value_request_across_a_bound_flips_the_dim_in_its_commit() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = mounted(
        &mut app,
        StepperProps {
            max: 10.0,
            wraps: false,
            value: Some(5.0),
            ..StepperProps::default()
        },
    )?;
    assert_eq!(inks(&mut window), [LIGHT.ink]);
    for (value, expected) in [
        (10.0, vec![LIGHT.disabled_ink, LIGHT.ink]),
        (0.0, vec![LIGHT.ink, LIGHT.disabled_ink]),
        (5.0, vec![LIGHT.ink]),
    ] {
        let revision = window
            .read_with(|surface, cx| {
                surface
                    .tree(cx)
                    .stepper_state(id(STEPPER))
                    .map(dekto_core::StepperState::revision)
            })
            .ok_or("stepper state")?;
        window.commit(vec![Op::SetStepperValue(Box::new(
            dekto_core::StepperValueRequest::new(id(STEPPER), revision, value)?,
        ))])?;
        assert_eq!(window.stepper_value(STEPPER), Some(value));
        assert_eq!(inks(&mut window), expected, "{value}");
    }
    Ok(())
}

#[test]
fn an_inactive_window_greys_enabled_chevrons_and_activation_restores_them() -> TestResult {
    let mut app = TestAppContext::single();
    // At the minimum, so Down shows the disabled ink and Up the enabled one.
    let mut window = mounted(&mut app, bounded(0.0, false))?;
    window
        .cx
        .update(|gpui_window, _| gpui_window.activate_window());
    window.cx.run_until_parked();
    assert_eq!(inks(&mut window), [LIGHT.ink, LIGHT.disabled_ink]);
    // C3-3: the offscreen probe drew `NSStepper`'s chevrons 118 in the state where
    // `NSDatePicker`'s are 118, as the on-screen inactive capture has them. The
    // activation change alone repaints, with no commit; the disabled ink stays.
    window.cx.deactivate_window();
    window.cx.run_until_parked();
    assert_eq!(inks(&mut window), [LIGHT.inactive_ink, LIGHT.disabled_ink]);
    assert_eq!(LIGHT.inactive_ink, grey(118));
    // The face and divider keep their colours.
    assert_eq!(window.fills(LIGHT.face), [bounds(10.0, 10.0, 20.0, 13.0)]);
    window
        .cx
        .update(|gpui_window, _| gpui_window.activate_window());
    window.cx.run_until_parked();
    assert_eq!(inks(&mut window), [LIGHT.ink, LIGHT.disabled_ink]);
    Ok(())
}

#[test]
fn a_dark_inactive_window_greys_enabled_chevrons_to_161() -> TestResult {
    let mut app = TestAppContext::single();
    let dark = SelectionColors::FALLBACK.with_appearance(gpui::WindowAppearance::Dark);
    app.update(|cx| cx.set_global(TestReader(Rc::new(move |_, _| dark))));
    let mut window = mounted(&mut app, bounded(0.0, false))?;
    window
        .cx
        .update(|gpui_window, _| gpui_window.activate_window());
    window.cx.run_until_parked();
    assert_eq!(inks(&mut window), [grey(223), dark.stepper.disabled_ink]);
    // CUA-4 C4-1: on screen `NSStepper` at both sizes goes 223 → 161 in Dark when its
    // window resigns key; the disabled ink stays.
    window.cx.deactivate_window();
    window.cx.run_until_parked();
    assert_eq!(inks(&mut window), [grey(161), dark.stepper.disabled_ink]);
    window
        .cx
        .update(|gpui_window, _| gpui_window.activate_window());
    window.cx.run_until_parked();
    assert_eq!(inks(&mut window), [grey(223), dark.stepper.disabled_ink]);
    Ok(())
}
