//! The Mac's text-field frame (HUE-1) around a `TextInput` that declares `frame`, in GPUI's
//! scale-2 test window: its box, metrics and inks, what an app's own style keeps, and that
//! no state of the field moves it. Its focus ring is in `field_ring`.
use super::color_pairs::{flip, ring};
use super::support::{TestWindow, bounds, hsla};
use super::{fixtures::*, *};
use crate::selection_colors::{SelectionColors, StepperColors, TestReader, TextInks};
use dekto_core::{
    Accessibility, AccessibilityState, Align, Color, ColorScheme, EstimatedItemExtent, InputEnter,
    ListAxis, ListConfig, ListExtent, Multiline, Overlay, Patch, PropsPatch, TextInputPatch,
    TextInputProps,
};
use gpui::{Hsla, WindowAppearance};

const COLUMN: u64 = 65_536;
const FIELD: u64 = 65_537;
const BELOW: u64 = 65_538;

const RED: Color = Color {
    r: 255,
    g: 0,
    b: 0,
    a: 255,
};

/// A framed input with `value`, 200 points wide, after `configure`.
fn framed(node: u64, value: &str, configure: impl FnOnce(&mut TextInputProps)) -> Op {
    let mut input = TextInputProps {
        default_value: value.into(),
        frame: true,
        ..TextInputProps::default()
    };
    input.props.style = Style {
        width: Some(points(200.0)),
        ..Style::default()
    }
    .into();
    configure(&mut input);
    Op::Create {
        id: id(node),
        kind: Kind::TextInput(Box::new(input)),
    }
}

/// `field` at the top left of a window whose next row is `BELOW`, so a change of the
/// field's height moves it. Its palette follows the appearance, as the platform's does.
fn window(app: &mut TestAppContext, field: Op) -> Result<TestWindow, Box<dyn Error>> {
    app.update(|cx| {
        cx.set_global(TestReader(Rc::new(|_, appearance| {
            SelectionColors::FALLBACK.with_appearance(appearance)
        })));
    });
    TestWindow::new(
        app,
        vec![
            view(
                COLUMN,
                styled(Style {
                    align: Some(Align::Start),
                    ..Style::default()
                }),
            ),
            append(0, COLUMN),
            field,
            append(COLUMN, FIELD),
            view(BELOW, styled(sized(10.0, 10.0))),
            append(COLUMN, BELOW),
        ],
    )
}

fn patch_frame(frame: Patch<bool>) -> Vec<Op> {
    one_patch(
        FIELD,
        PropsPatch {
            input: Some(Box::new(TextInputPatch {
                frame,
                ..TextInputPatch::default()
            })),
            ..PropsPatch::default()
        },
    )
}

fn disabled(disabled: bool) -> Accessibility {
    Accessibility {
        state: AccessibilityState {
            disabled,
            ..AccessibilityState::default()
        },
        ..Accessibility::default()
    }
}

fn patch_disabled(value: bool) -> Vec<Op> {
    one_patch(
        FIELD,
        PropsPatch {
            accessibility: Some(Box::new(Patch::Set(disabled(value)))),
            ..PropsPatch::default()
        },
    )
}

fn input(window: &mut TestWindow) -> Result<crate::retained::PaintedInput, Box<dyn Error>> {
    window
        .read(|surface| surface.renderer.painted_input(id(FIELD)))
        .ok_or_else(|| "the field was not painted".into())
}

/// A line of text: its colour, and its origin and font size in logical points.
type Line = (Hsla, (f32, f32), f32);

/// The field's line of text.
fn line(window: &mut TestWindow) -> Result<Line, Box<dyn Error>> {
    let painted = input(window)?;
    Ok((
        painted.color,
        (painted.origin.x.into(), painted.origin.y.into()),
        painted.line.font_size.into(),
    ))
}

/// The corner radii and border widths of the quads painted over the field.
fn shape(window: &mut TestWindow) -> Vec<(f32, f32)> {
    let Some(bounds) = window.painted(FIELD) else {
        return Vec::new();
    };
    window.cx.update(|window, _| {
        let scale = window.scale_factor();
        let bounds = bounds.scale(scale);
        window
            .painted_quads()
            .into_iter()
            .filter(|quad| quad.bounds == bounds)
            .map(|quad| {
                (
                    quad.corner_radii.top_left.0 / scale,
                    quad.border_widths.top.0 / scale,
                )
            })
            .fold(Vec::new(), |mut found, quad| {
                if !found.contains(&quad) {
                    found.push(quad);
                }
                found
            })
    })
}

fn bezel(appearance: WindowAppearance) -> StepperColors {
    SelectionColors::FALLBACK
        .with_appearance(appearance)
        .stepper
}

const INK: f32 = 63.0 / 255.0;

/// The label ink at a disabled field's alpha.
fn greyed(ink: TextInks) -> Hsla {
    Hsla {
        a: INK,
        ..ink.label
    }
}

#[test]
fn an_unstyled_field_is_24_points_tall_with_the_macs_bezel_and_text() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = window(&mut app, framed(FIELD, "value", |_| {}))?;
    assert_eq!(window.painted(FIELD), Some(bounds(0.0, 0.0, 200.0, 24.0)));
    assert_eq!(window.painted(BELOW), Some(bounds(0.0, 24.0, 10.0, 10.0)));
    let bezel = bezel(WindowAppearance::Light);
    assert_eq!(window.fill(FIELD), Some(bezel.bezel));
    assert_eq!(ring(&mut window, FIELD), Some(bezel.bezel_border));
    assert_eq!(shape(&mut window), [(6.375, 0.0), (6.375, 1.0)]);
    assert_eq!(
        line(&mut window)?,
        (TextInks::LIGHT.label, (6.0, 4.0), 13.0)
    );
    Ok(())
}

#[test]
fn an_input_that_does_not_ask_for_the_frame_stays_bare() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = window(
        &mut app,
        framed(FIELD, "value", |input| input.frame = false),
    )?;
    // 14 points on a line of 1.2 times that.
    assert_eq!(window.painted(BELOW), Some(bounds(0.0, 17.0, 10.0, 10.0)));
    assert_eq!(shape(&mut window), []);
    assert_eq!(
        line(&mut window)?,
        (TextInks::LIGHT.label, (0.0, 0.0), 14.0)
    );
    Ok(())
}

#[test]
fn a_flip_of_the_appearance_repaints_the_frame_with_no_batch_and_no_layout() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = window(&mut app, framed(FIELD, "value", |_| {}))?;
    let writes = window.counters().layout_writes;
    for (scheme, appearance) in [
        (ColorScheme::Dark, WindowAppearance::Dark),
        (ColorScheme::Light, WindowAppearance::Light),
    ] {
        flip(&mut window, scheme);
        let bezel = bezel(appearance);
        assert_eq!(window.fill(FIELD), Some(bezel.bezel));
        assert_eq!(ring(&mut window, FIELD), Some(bezel.bezel_border));
    }
    assert_eq!(window.counters().layout_writes, writes);
    assert_eq!(window.painted(FIELD), Some(bounds(0.0, 0.0, 200.0, 24.0)));
    Ok(())
}

#[test]
fn a_patch_of_the_frame_alone_relays_and_repaints_the_field_both_ways() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = window(&mut app, framed(FIELD, "value", |_| {}))?;
    for (change, below, quads, origin) in [
        (Patch::Set(false), 17.0, 0, (0.0, 0.0)),
        (Patch::Set(true), 24.0, 2, (6.0, 4.0)),
        (Patch::Reset, 17.0, 0, (0.0, 0.0)),
    ] {
        window.commit(patch_frame(change))?;
        assert_eq!(window.painted(BELOW), Some(bounds(0.0, below, 10.0, 10.0)));
        assert_eq!(shape(&mut window).len(), quads);
        assert_eq!(line(&mut window)?.1, origin);
    }
    Ok(())
}

#[test]
fn a_frame_and_an_accessibility_declaration_in_one_patch_both_apply() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = window(
        &mut app,
        framed(FIELD, "value", |input| input.frame = false),
    )?;
    let mut ops = patch_frame(Patch::Set(true));
    ops.extend(patch_disabled(true));
    window.commit(ops)?;
    assert_eq!(window.painted(FIELD), Some(bounds(0.0, 0.0, 200.0, 24.0)));
    assert_eq!(
        line(&mut window)?,
        (greyed(TextInks::LIGHT), (6.0, 4.0), 13.0)
    );
    Ok(())
}

#[test]
fn a_metric_the_app_sets_wins_and_the_rest_of_the_frame_stays() -> TestResult {
    let mut app = TestAppContext::single();
    // A size of its own keeps the line of 1.2 times it, and a tall field centres its line.
    for (style, height, text) in [
        (
            Style {
                padding: Some(dekto_core::Edges::all(number(10.0))),
                ..Style::default()
            },
            38.0,
            ((11.0, 11.0), 13.0),
        ),
        (
            Style {
                font_size: Some(number(20.0)),
                ..Style::default()
            },
            32.0,
            ((6.0, 4.0), 20.0),
        ),
        (
            Style {
                line_height: Some(number(30.0)),
                ..Style::default()
            },
            38.0,
            ((6.0, 4.0), 13.0),
        ),
        (
            Style {
                height: Some(points(60.0)),
                ..Style::default()
            },
            60.0,
            ((6.0, 22.0), 13.0),
        ),
    ] {
        let own = framed(FIELD, "value", |input| {
            let width = input.props.style.width;
            input.props.style = Style { width, ..style }.into();
        });
        let mut window = window(&mut app, own)?;
        let (_, origin, size) = line(&mut window)?;
        assert_eq!(window.painted(FIELD), Some(bounds(0.0, 0.0, 200.0, height)));
        assert_eq!((origin, size), text);
        assert_eq!(shape(&mut window), [(6.375, 0.0), (6.375, 1.0)]);
    }
    Ok(())
}

#[test]
fn a_disabled_field_keeps_its_frame_and_greys_its_text_until_it_is_enabled() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = window(&mut app, framed(FIELD, "value", |_| {}))?;
    let (bare, shown) = (shape(&mut window), window.fill(FIELD));
    let writes = window.counters().layout_writes;
    window.commit(patch_disabled(true))?;
    assert_eq!(line(&mut window)?.0, greyed(TextInks::LIGHT));
    assert_eq!((shape(&mut window), window.fill(FIELD)), (bare, shown));
    flip(&mut window, ColorScheme::Dark);
    assert_eq!(line(&mut window)?.0, greyed(TextInks::DARK));
    flip(&mut window, ColorScheme::Light);
    window.commit(patch_disabled(false))?;
    assert_eq!(line(&mut window)?.0, TextInks::LIGHT.label);
    assert_eq!(window.counters().layout_writes, writes);
    Ok(())
}

#[test]
fn a_disabled_fields_placeholder_is_grey_and_an_apps_own_colour_and_box_are_not() -> TestResult {
    let mut app = TestAppContext::single();
    let field = |value: &str, frame: bool, color: Option<Color>| {
        framed(FIELD, value, |input| {
            input.placeholder = "hint".into();
            input.frame = frame;
            input.props.accessibility = Some(Box::new(disabled(true)));
            input.props.style = Style {
                color: color.map(Into::into),
                ..Style::default()
            }
            .into();
        })
    };
    for (op, color) in [
        (field("", true, None), greyed(TextInks::LIGHT)),
        (field("value", true, Some(RED)), hsla(RED)),
        (field("value", false, None), TextInks::LIGHT.label),
        (field("", false, None), TextInks::LIGHT.placeholder),
    ] {
        assert_eq!(line(&mut window(&mut app, op)?)?.0, color);
    }
    Ok(())
}

#[test]
fn a_read_only_field_has_the_same_frame_and_ink() -> TestResult {
    let mut app = TestAppContext::single();
    let mut editable = window(&mut app, framed(FIELD, "value", |_| {}))?;
    let mut read_only = window(
        &mut app,
        framed(FIELD, "value", |input| input.editable = false),
    )?;
    assert_eq!(line(&mut read_only)?, line(&mut editable)?);
    assert_eq!(shape(&mut read_only), shape(&mut editable));
    assert_eq!(read_only.fill(FIELD), editable.fill(FIELD));
    assert_eq!(read_only.painted(FIELD), editable.painted(FIELD));
    Ok(())
}

#[test]
fn an_overlay_changes_its_own_fields_of_the_frame_and_no_others() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = window(
        &mut app,
        framed(FIELD, "value", |input| {
            input.props.hover_style = Overlay::new(Style {
                border_color: Some(RED.into()),
                ..Style::default()
            });
        }),
    )?;
    let bezel = bezel(WindowAppearance::Light);
    window.hover((20.0, 10.0));
    assert_eq!(ring(&mut window, FIELD), Some(hsla(RED)));
    assert_eq!(window.fill(FIELD), Some(bezel.bezel));
    assert_eq!(shape(&mut window), [(6.375, 0.0), (6.375, 1.0)]);
    window.hover((20.0, 100.0));
    assert_eq!(ring(&mut window, FIELD), Some(bezel.bezel_border));
    Ok(())
}

#[test]
fn a_multiline_field_grows_inside_the_frame_with_its_lines() -> TestResult {
    let mut app = TestAppContext::single();
    let field = |value: &str| {
        framed(FIELD, value, |input| {
            input.multiline = Multiline::new(InputEnter::Newline, 1, Some(4)).ok();
        })
    };
    for (value, height) in [("a", 24.0), ("a\nb\nc", 56.0), ("a\nb\nc\nd\ne\nf", 72.0)] {
        let mut window = window(&mut app, field(value))?;
        assert_eq!(window.painted(FIELD), Some(bounds(0.0, 0.0, 200.0, height)));
        assert_eq!(shape(&mut window), [(6.375, 0.0), (6.375, 1.0)]);
        assert_eq!(
            window.fill(FIELD),
            Some(bezel(WindowAppearance::Light).bezel)
        );
    }
    Ok(())
}

#[test]
fn a_field_that_is_a_row_of_a_measured_list_is_as_tall_as_its_frame() -> TestResult {
    const LIST: u64 = 65_536;
    let mut app = TestAppContext::single();
    let list = Props {
        list: Some(Box::new(ListConfig {
            outline: false,
            row_metadata: dekto_core::ListMetadata::default(),
            reorder: false,
            selection: None,
            windowed: false,
            axis: ListAxis::Vertical,
            extent: ListExtent::Estimated(EstimatedItemExtent::new(40.0)?),
            overscan: None,
            stick_to_end: false,
        })),
        ..styled(sized(200.0, 100.0))
    };
    let mut window = TestWindow::new(
        &mut app,
        vec![
            view(LIST, list),
            framed(FIELD, "value", |input| {
                input.props.style = Style::default().into();
            }),
            append(LIST, FIELD),
            view(BELOW, styled(sized(10.0, 10.0))),
            append(LIST, BELOW),
            append(0, LIST),
        ],
    )?;
    assert_eq!(window.painted(FIELD), Some(bounds(0.0, 0.0, 200.0, 24.0)));
    window.commit(patch_frame(Patch::Reset))?;
    assert_eq!(window.painted(FIELD), Some(bounds(0.0, 0.0, 200.0, 17.0)));
    window.commit(patch_frame(Patch::Set(true)))?;
    assert_eq!(window.painted(FIELD), Some(bounds(0.0, 0.0, 200.0, 24.0)));
    Ok(())
}
