//! A session's declared font families on the fake text system (FONTS-1): text in a
//! declared family shapes in the verified face the CSS rule picks for its weight and
//! slant, in paragraphs, overlays, `TextInput` and measured list rows; a family with no
//! verified face draws as `system`, so GPUI is never handed a name it has not verified;
//! and text laid out before the session's fonts arrive remeasures in them.
use super::{
    fixtures::*,
    support::{
        TestWindow,
        faces::{self, FaceFile, INTER, SYSTEM, advance, app_face, family, font_set},
    },
    *,
};
use crate::{
    fonts::{SessionFonts, register, register_within},
    overlay::Activity,
};
use dekto_core::{
    FontFamily, FontNumericSpacing, FontStyle, FontWeight, ListAxis, Overlay, Patch, PropsPatch,
    TextInputProps,
};
use gpui::{FontId, TestAppContext, VisualTestContext};

// `faces::mixed_and_inter` registers Inter first (family "Inter", byte order), so its
// faces are: Inter, the 400 upright of both families; Fira Mono, Mixed's 500 upright; EB
// Garamond, Mixed's 400 italic.
pub(super) const INTER_FACE: FontId = app_face(0);
pub(super) const FIRA_FACE: FontId = app_face(1);
pub(super) const GARAMOND_FACE: FontId = app_face(2);

/// A fake-text-system app and the fonts a session registers there from
/// `faces::mixed_and_inter`.
pub(super) fn app_with_fonts() -> (TestAppContext, SessionFonts) {
    let app = faces::app();
    let set = faces::mixed_and_inter();
    let registration = app.update(|cx| register(cx, &set));
    assert!(registration.warnings.is_empty());
    (app, registration.fonts)
}

/// Gives `entity`'s session `fonts`, as the runner does once it registers them, and draws.
pub(super) fn give(
    cx: &mut VisualTestContext,
    entity: &gpui::Entity<Surface>,
    fonts: &SessionFonts,
) {
    let fonts = fonts.clone();
    cx.update(|_, cx| {
        entity.update(cx, |surface, cx| {
            surface.core.update(cx, |core, _| core.fonts = fonts);
            cx.notify();
        });
    });
    cx.run_until_parked();
}

pub(super) fn declared(name: &str) -> FontFamily {
    FontFamily::Named(family(name))
}

pub(super) fn text_style(
    font_family: Option<FontFamily>,
    font_weight: Option<FontWeight>,
    font_style: Option<FontStyle>,
) -> Style {
    Style {
        font_family,
        font_weight,
        font_style,
        ..Style::default()
    }
}

/// A column that sizes each child to its content, so a paragraph's box is its text.
fn column() -> Vec<Op> {
    vec![
        view(
            65536,
            styled(Style {
                align: Some(dekto_core::Align::Start),
                ..Style::default()
            }),
        ),
        append(0, 65536),
    ]
}

/// Paragraph `node` with one raw child `node + 1` holding `content`, in the column.
fn paragraph_of(node: u64, props: Props, content: &str) -> Vec<Op> {
    vec![
        text(node, props),
        raw(node + 1, content),
        append(node, node + 1),
        append(65536, node),
    ]
}

/// The width `node` was laid out at and the width of the line it painted.
fn widths(window: &mut TestWindow, node: u64) -> Result<(f32, f32), Box<dyn Error>> {
    let laid_out = f32::from(window.bounds(node)?.size.width);
    let painted = window
        .read(|surface| surface.renderer.painted_lines(id(node)))
        .ok_or("paragraph not painted")?;
    let line = painted.lines.first().ok_or("no painted line")?;
    Ok((laid_out, f32::from(line.unwrapped_layout.width)))
}

/// Whether a paragraph laid out at `laid_out` and painted at `painted` shows a line of
/// `expected` width; layout rounds the line up to a whole pixel at the test's scale 1.
fn shows(laid_out: f32, painted: f32, expected: f32) -> bool {
    (laid_out - expected.ceil()).abs() < 0.01 && (painted - expected).abs() < 0.01
}

pub(super) fn width_in(face: FontId, content: &str) -> f32 {
    content.chars().map(|glyph| advance(face, glyph)).sum()
}

#[::core::prelude::v1::test]
fn a_declared_span_shapes_its_run_in_the_face_the_css_rule_picks() -> TestResult {
    let (mut app, fonts) = app_with_fonts();
    let mut window = TestWindow::open(&mut app);
    give(&mut window.cx, &window.entity, &fonts);
    // "ii" in the system face, then Mixed at normal, semibold and italic: the regular,
    // the nearest lighter weight (500 for 600) and the italic face.
    let mut ops = column();
    ops.extend([
        text(65600, Props::default()),
        raw(65601, "ii"),
        text(
            65602,
            styled(text_style(Some(declared("Mixed")), None, None)),
        ),
        raw(65603, "mm"),
        text(
            65604,
            styled(text_style(
                Some(declared("Mixed")),
                Some(FontWeight::Semibold),
                None,
            )),
        ),
        raw(65605, "mm"),
        text(
            65606,
            styled(text_style(
                Some(declared("Mixed")),
                None,
                Some(FontStyle::Italic),
            )),
        ),
        // Declares nothing, so it inherits Mixed italic from its parent span.
        text(65607, Props::default()),
        raw(65608, "mm"),
        append(65607, 65608),
        append(65606, 65607),
        append(65602, 65603),
        append(65604, 65605),
        append(65600, 65601),
        append(65600, 65602),
        append(65600, 65604),
        append(65600, 65606),
        append(65536, 65600),
    ]);
    window.commit(ops)?;
    let lines = window
        .read(|surface| surface.renderer.painted_lines(id(65600)))
        .ok_or("paragraph not painted")?;
    let runs: Vec<FontId> = lines.lines[0]
        .unwrapped_layout
        .runs
        .iter()
        .map(|run| run.font_id)
        .collect();
    assert_eq!(runs, [SYSTEM, INTER_FACE, FIRA_FACE, GARAMOND_FACE]);
    let expected = width_in(SYSTEM, "ii")
        + width_in(INTER_FACE, "mm")
        + width_in(FIRA_FACE, "mm")
        + width_in(GARAMOND_FACE, "mm");
    let (laid_out, painted) = widths(&mut window, 65600)?;
    assert!(
        shows(laid_out, painted, expected),
        "laid out {laid_out}, painted {painted}, expected {expected}"
    );
    Ok(())
}

#[::core::prelude::v1::test]
fn a_declared_face_takes_its_own_weight_and_slant_and_the_declared_digits() -> TestResult {
    let (_app, fonts) = app_with_fonts();
    let mut tree = rooted_tree();
    tree.apply(batch(vec![
        text(
            65536,
            styled(Style {
                font_numeric_spacing: Some(FontNumericSpacing::Tabular),
                ..text_style(Some(declared("Inter")), Some(FontWeight::Bold), None)
            }),
        ),
        raw(65537, "12"),
        append(65536, 65537),
        append(0, 65536),
    ]))?;
    let built = crate::paragraph::styled(
        tree.get(id(65536)).ok_or("paragraph")?,
        &fonts,
        crate::selection_colors::TextInks::LIGHT.label,
        &crate::system_colors::SystemColors::measured(dekto_core::ColorScheme::Light),
        |_| Activity::IDLE,
    );
    let font = &built.runs[0].font;
    // Inter has only its regular face, which draws bold too: no synthetic bold.
    assert_eq!(font, &{
        let mut face = fonts.font(family("Inter"), None, None).unwrap().clone();
        face.features = crate::style::font_of(
            &SessionFonts::default(),
            &Style {
                font_numeric_spacing: Some(FontNumericSpacing::Tabular),
                ..Style::default()
            },
        )
        .features;
        face
    });
    assert!(font.family.starts_with("DektoFace-"), "{font:?}");
    assert_eq!(font.weight, gpui::FontWeight(400.0));
    assert_eq!(
        font.features.tag_value_list(),
        [("tnum".to_owned(), 1)].as_slice()
    );
    Ok(())
}

#[::core::prelude::v1::test]
fn a_family_with_no_verified_face_draws_as_system_and_gpui_never_sees_its_name() -> TestResult {
    let mut app = faces::app();
    // A zero-byte process limit refuses Lora's only face, so Lora has none.
    let set = font_set(&[FaceFile {
        family: "Lora",
        file: "Lora-Regular.ttf",
        bytes: INTER,
    }]);
    let registration = app.update(|cx| register_within(cx, &set, 0));
    assert_eq!(registration.warnings.len(), 1);
    let fonts = registration.fonts;
    let requested = |font_family| Style {
        font_numeric_spacing: Some(FontNumericSpacing::Tabular),
        ..text_style(
            font_family,
            Some(FontWeight::Semibold),
            Some(FontStyle::Italic),
        )
    };
    let system = crate::style::font_of(&fonts, &requested(Some(FontFamily::SYSTEM)));
    // Lora is declared with no face; Roboto is not declared at all.
    for name in ["Lora", "Roboto"] {
        let font = crate::style::font_of(&fonts, &requested(Some(declared(name))));
        assert_eq!(font, system, "{name}");
        assert!(!font.family.starts_with("DektoFace-"), "{name}: {font:?}");
        assert_ne!(font.family.as_ref(), name);
    }
    // In a window, the paragraph measures and paints in the system face.
    let mut window = TestWindow::open(&mut app);
    give(&mut window.cx, &window.entity, &fonts);
    let mut ops = column();
    ops.extend(paragraph_of(
        65600,
        styled(text_style(Some(declared("Lora")), None, None)),
        "mm",
    ));
    window.commit(ops)?;
    let (laid_out, painted) = widths(&mut window, 65600)?;
    let expected = width_in(SYSTEM, "mm");
    assert!(
        shows(laid_out, painted, expected),
        "laid out {laid_out}, painted {painted}, expected {expected}"
    );
    Ok(())
}

#[::core::prelude::v1::test]
fn a_declared_family_overlay_or_patch_remeasures_the_paragraph() -> TestResult {
    let (mut app, fonts) = app_with_fonts();
    let mut window = TestWindow::open(&mut app);
    give(&mut window.cx, &window.entity, &fonts);
    let mut ops = column();
    ops.extend(paragraph_of(65600, Props::default(), "mmmm"));
    let hover = Props {
        hover_style: Overlay::new(text_style(Some(declared("Inter")), None, None)),
        ..Props::default()
    };
    ops.extend(paragraph_of(65602, hover, "mmmm"));
    window.commit(ops)?;
    let system = width_in(SYSTEM, "mmmm");
    let (laid_out, painted) = widths(&mut window, 65600)?;
    assert!(shows(laid_out, painted, system));

    window.commit(vec![Op::Patch {
        id: id(65600),
        props: PropsPatch {
            style: Patch::Set(
                text_style(Some(declared("Mixed")), Some(FontWeight::Medium), None).into(),
            ),
            ..PropsPatch::default()
        },
    }])?;
    let (laid_out, painted) = widths(&mut window, 65600)?;
    let fira = width_in(FIRA_FACE, "mmmm");
    assert!(
        shows(laid_out, painted, fira),
        "patched: laid out {laid_out}, painted {painted}, expected {fira}"
    );

    let hovered = window.bounds(65602)?;
    window.hover(hovered.center());
    let (laid_out, painted) = widths(&mut window, 65602)?;
    let inter = width_in(INTER_FACE, "mmmm");
    assert!(
        shows(laid_out, painted, inter),
        "hovered: laid out {laid_out}, painted {painted}, expected {inter}"
    );
    Ok(())
}

#[::core::prelude::v1::test]
fn a_text_input_in_a_declared_family_shapes_its_value_and_caret_in_its_face() -> TestResult {
    let (mut app, fonts) = app_with_fonts();
    let mut window = TestWindow::open(&mut app);
    give(&mut window.cx, &window.entity, &fonts);
    let mut props = TextInputProps::default();
    *props.props.style = Style {
        font_family: Some(declared("Mixed")),
        font_style: Some(FontStyle::Italic),
        ..sized(200.0, 24.0)
    };
    props.default_value = "mmmm".into();
    let mut ops = column();
    ops.extend([
        Op::Create {
            id: id(65600),
            kind: Kind::TextInput(Box::new(props)),
        },
        append(65536, 65600),
    ]);
    window.commit(ops)?;
    let field = window.bounds(65600)?;
    window.click((f32::from(field.right()) - 4.0, f32::from(field.center().y)));
    let painted = window
        .read(|surface| surface.renderer.painted_input(id(65600)))
        .ok_or("input not painted")?;
    let expected = width_in(GARAMOND_FACE, "mmmm");
    let width = f32::from(painted.line.width);
    assert!(
        (width - expected).abs() < 0.01,
        "shaped {width}, expected {expected}"
    );
    assert_eq!(
        painted.line.runs.first().map(|run| run.font_id),
        Some(GARAMOND_FACE)
    );
    let caret = painted.caret.ok_or("no caret")?;
    let offset = f32::from(caret.origin.x - painted.origin.x);
    assert!(
        (offset - expected).abs() <= 1.0,
        "caret at {offset}, value ends at {expected}"
    );
    Ok(())
}

#[::core::prelude::v1::test]
fn text_laid_out_before_the_session_fonts_arrive_remeasures_in_them() -> TestResult {
    let (mut app, fonts) = app_with_fonts();
    let mut window = TestWindow::open(&mut app);
    let mut ops = column();
    ops.extend(paragraph_of(
        65600,
        styled(text_style(Some(declared("Inter")), None, None)),
        "mmmm",
    ));
    window.commit(ops)?;
    let (laid_out, painted) = widths(&mut window, 65600)?;
    assert!(shows(laid_out, painted, width_in(SYSTEM, "mmmm")));

    give(&mut window.cx, &window.entity, &fonts);
    let (laid_out, painted) = widths(&mut window, 65600)?;
    let inter = width_in(INTER_FACE, "mmmm");
    assert!(
        shows(laid_out, painted, inter),
        "laid out {laid_out}, painted {painted}, expected {inter}"
    );

    // The same fonts again, as every frame of a running session sees them, rebuild no
    // text; nor does a session that declares nothing, in a renderer that has none.
    let before = window.counters();
    give(&mut window.cx, &window.entity, &fonts);
    window.redraw();
    assert_eq!(window.counters().paragraphs, before.paragraphs);
    let mut plain = TestWindow::open(&mut app);
    let mut ops = column();
    ops.extend(paragraph_of(65600, Props::default(), "mmmm"));
    plain.commit(ops)?;
    let before = plain.counters();
    give(&mut plain.cx, &plain.entity, &SessionFonts::default());
    plain.redraw();
    assert_eq!(plain.counters().paragraphs, before.paragraphs);
    Ok(())
}

/// A measured row's wrapped text in a declared family measures in that face: the
/// paragraph row and the multiline input row that fit one line in the system face take
/// two in Inter's wider glyphs once the fonts arrive.
#[::core::prelude::v1::test]
fn a_measured_row_in_a_declared_family_measures_in_its_face() -> TestResult {
    use super::list::{FIRST, LIST, config, estimated_commit};
    // Created after the label, so its id is above the label text's.
    const SECOND: u64 = 90_002;
    let (mut app, fonts) = app_with_fonts();
    let (entity, cx) =
        app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    let label = Props {
        style: text_style(Some(declared("Inter")), None, None).into(),
        ..Props::default()
    };
    let mut field = TextInputProps {
        multiline: Some(dekto_core::Multiline::new(
            dekto_core::InputEnter::Newline,
            1,
            None,
        )?),
        default_value: "iiiii iiiii iiiii iiiii".into(),
        ..TextInputProps::default()
    };
    *field.props.style = Style {
        font_family: Some(declared("Inter")),
        line_height: Some(dekto_core::NonNegative::new(20.0)?),
        ..Style::default()
    };
    // 24 glyphs: 84 points in the system face, 235.2 in Inter, so they wrap in a 200
    // point row only in Inter.
    let ops = vec![
        view(
            LIST,
            Props {
                list: Some(config(ListAxis::Vertical, 20.0, Some(0.0))?),
                style: sized(200.0, 100.0).into(),
                ..Props::default()
            },
        ),
        append(0, LIST),
        view(FIRST, Props::default()),
        append(LIST, FIRST),
        text(90_000, label),
        raw(90_001, "iiiii iiiii iiiii iiiii"),
        append(90_000, 90_001),
        append(FIRST, 90_000),
        view(SECOND, Props::default()),
        append(LIST, SECOND),
        Op::Create {
            id: id(90_003),
            kind: Kind::TextInput(Box::new(field)),
        },
        append(SECOND, 90_003),
    ];
    estimated_commit(cx, &entity, ops, 40.0)?;
    let row = |cx: &mut VisualTestContext, row: u64| {
        cx.update(|_, cx| entity.read(cx).renderer.measured_row(id(LIST), id(row)))
    };
    let system = [row(cx, FIRST), row(cx, SECOND)];
    give(cx, &entity, &fonts);
    let inter = [row(cx, FIRST), row(cx, SECOND)];
    for (system, inter) in system.iter().zip(&inter) {
        assert!(system.measured && inter.measured);
        assert!(
            inter.extent > 1.5 * system.extent,
            "one line {}, wrapped {}",
            system.extent,
            inter.extent
        );
    }
    Ok(())
}

/// A multiline input's height counts the rows its font wraps to, so the fonts arriving
/// remeasure it: the value that fits one row in the system face takes two in Inter.
#[::core::prelude::v1::test]
fn a_multiline_input_rewraps_in_its_declared_family_when_the_fonts_arrive() -> TestResult {
    let (mut app, fonts) = app_with_fonts();
    let mut window = TestWindow::open(&mut app);
    let mut props = TextInputProps {
        multiline: Some(dekto_core::Multiline::new(
            dekto_core::InputEnter::Newline,
            1,
            None,
        )?),
        default_value: "iiiii iiiii iiiii iiiii".into(),
        ..TextInputProps::default()
    };
    *props.props.style = Style {
        font_family: Some(declared("Inter")),
        width: Some(points(200.0)),
        line_height: Some(dekto_core::NonNegative::new(20.0)?),
        ..Style::default()
    };
    let mut ops = column();
    ops.extend([
        Op::Create {
            id: id(65600),
            kind: Kind::TextInput(Box::new(props)),
        },
        append(65536, 65600),
    ]);
    window.commit(ops)?;
    let one_row = f32::from(window.bounds(65600)?.size.height);
    give(&mut window.cx, &window.entity, &fonts);
    let wrapped = f32::from(window.bounds(65600)?.size.height);
    assert!(
        wrapped > 1.5 * one_row,
        "one row {one_row}, in Inter {wrapped}"
    );
    Ok(())
}
