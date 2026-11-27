//! b6: `font_family: "monospace"` shapes with the macOS monospaced system font, in
//! measurement, layout and paint alike. GPUI's test shaper advances every glyph the
//! same in every font, so these tests shape through `FamilyAdvances`: its system face
//! is proportional and its monospace face is not, so a width that follows the declared
//! family proves the family reached GPUI on that path.
use super::{fixtures::*, support::TestWindow, *};
use crate::style::MONOSPACE_FAMILY;
use gpui::{
    DevicePixels, Font, FontId, FontMetrics, FontRun, GlyphId, LineLayout, NoopTextSystem,
    PlatformTextSystem, RenderGlyphParams, ShapedGlyph, ShapedRun, Size, TestDispatcher,
    TextRenderingMode, point,
};
use std::{borrow::Cow, sync::Arc};
use tansy_core::{FontFamily, Overlay, Patch, PropsPatch, TextInputProps};

/// `NoopTextSystem`'s units per em, which `FamilyAdvances` keeps.
const EM: f32 = 1000.0;

const SYSTEM: FontId = FontId(0);
const MONOSPACE: FontId = FontId(1);

/// Logical width of one glyph at the protocol's default 14 pt.
fn advance(font: FontId, glyph: char) -> f32 {
    14.0 * units(font, glyph) / EM
}

/// Advance in font units: proportional for the system face, one width
/// for every glyph of the monospace face.
fn units(font: FontId, glyph: char) -> f32 {
    match (font, glyph) {
        (MONOSPACE, _) => 600.0,
        (_, 'i') => 250.0,
        (_, 'W') => 950.0,
        _ => 600.0,
    }
}

/// A text system that tells the two families apart by the family name GPUI is given.
struct FamilyAdvances;

impl PlatformTextSystem for FamilyAdvances {
    fn add_fonts(&self, fonts: Vec<Cow<'static, [u8]>>) -> gpui::Result<()> {
        NoopTextSystem.add_fonts(fonts)
    }

    fn all_font_names(&self) -> Vec<String> {
        Vec::new()
    }

    fn font_id(&self, font: &Font) -> gpui::Result<FontId> {
        Ok(if font.family.as_ref() == MONOSPACE_FAMILY {
            MONOSPACE
        } else {
            SYSTEM
        })
    }

    fn font_metrics(&self, font: FontId) -> FontMetrics {
        NoopTextSystem.font_metrics(font)
    }

    fn typographic_bounds(&self, font: FontId, glyph: GlyphId) -> gpui::Result<Bounds<f32>> {
        NoopTextSystem.typographic_bounds(font, glyph)
    }

    fn advance(&self, font: FontId, glyph: GlyphId) -> gpui::Result<Size<f32>> {
        let glyph = char::from_u32(glyph.0).unwrap();
        Ok(size(units(font, glyph), 0.0))
    }

    fn glyph_for_char(&self, _font: FontId, glyph: char) -> Option<GlyphId> {
        Some(GlyphId(u32::from(glyph)))
    }

    fn glyph_raster_bounds(
        &self,
        params: &RenderGlyphParams,
    ) -> gpui::Result<Bounds<DevicePixels>> {
        NoopTextSystem.glyph_raster_bounds(params)
    }

    fn rasterize_glyph(
        &self,
        params: &RenderGlyphParams,
        raster_bounds: Bounds<DevicePixels>,
    ) -> gpui::Result<(Size<DevicePixels>, Vec<u8>)> {
        NoopTextSystem.rasterize_glyph(params, raster_bounds)
    }

    fn layout_line(&self, text: &str, font_size: gpui::Pixels, runs: &[FontRun]) -> LineLayout {
        let metrics = NoopTextSystem.font_metrics(SYSTEM);
        let mut x = px(0.0);
        let mut start = 0;
        let mut shaped = Vec::new();
        for run in runs {
            let end = start + run.len;
            let mut glyphs = Vec::new();
            for (offset, glyph) in text[start..end].char_indices() {
                glyphs.push(ShapedGlyph {
                    id: GlyphId(u32::from(glyph)),
                    position: point(x, px(0.0)),
                    index: start + offset,
                    is_emoji: false,
                });
                x += font_size * (units(run.font_id, glyph) / EM);
            }
            shaped.push(ShapedRun {
                font_id: run.font_id,
                glyphs,
            });
            start = end;
        }
        LineLayout {
            font_size,
            width: x,
            ascent: font_size * (metrics.ascent / EM),
            descent: font_size * (metrics.descent / EM),
            runs: shaped,
            len: text.len(),
        }
    }

    fn recommended_rendering_mode(&self, font: FontId, size: gpui::Pixels) -> TextRenderingMode {
        NoopTextSystem.recommended_rendering_mode(font, size)
    }
}

fn app() -> TestAppContext {
    TestAppContext::build_with_text_system(TestDispatcher::new(0), None, Arc::new(FamilyAdvances))
}

/// A column that sizes each child to its content, so a paragraph's box is its text.
fn column() -> Op {
    view(
        65536,
        styled(Style {
            align: Some(tansy_core::Align::Start),
            ..Style::default()
        }),
    )
}

fn family(family: Option<FontFamily>) -> Style {
    Style {
        font_family: family,
        ..Style::default()
    }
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

/// The laid-out width of `node` and the width of the line it painted, which must agree.
fn widths(window: &mut TestWindow, node: u64) -> Result<(f32, f32), Box<dyn Error>> {
    let laid_out = f32::from(window.bounds(node)?.size.width);
    let painted = window
        .read(|surface| surface.renderer.painted_lines(id(node)))
        .ok_or("paragraph not painted")?;
    let line = painted.lines.first().ok_or("no painted line")?;
    Ok((laid_out, f32::from(line.unwrapped_layout.width)))
}

fn close(actual: f32, expected: f32) -> bool {
    (actual - expected).abs() < 0.01
}

/// Layout sizes a paragraph to its line width rounded up to a whole device pixel; the
/// test window's scale is 1.
fn laid_out_as(actual: f32, line: f32) -> bool {
    close(actual, line.ceil())
}

#[::core::prelude::v1::test]
fn monospace_text_measures_and_paints_one_advance_per_glyph() -> TestResult {
    let mut app = app();
    let mut ops = vec![column(), append(0, 65536)];
    let cases = [
        (65600, None, "iiii"),
        (65602, None, "WWWW"),
        (65604, Some(FontFamily::System), "WWWW"),
        (65606, Some(FontFamily::Monospace), "iiii"),
        (65608, Some(FontFamily::Monospace), "WWWW"),
    ];
    for (node, declared, content) in cases {
        ops.extend(paragraph_of(node, styled(family(declared)), content));
    }
    let mut window = TestWindow::new(&mut app, ops)?;
    for (node, declared, content) in cases {
        let font = if declared == Some(FontFamily::Monospace) {
            MONOSPACE
        } else {
            SYSTEM
        };
        let expected: f32 = content.chars().map(|glyph| advance(font, glyph)).sum();
        let (laid_out, painted) = widths(&mut window, node)?;
        assert!(
            laid_out_as(laid_out, expected),
            "{node}: laid out {laid_out}, expected {expected}"
        );
        assert!(
            close(painted, expected),
            "{node}: painted {painted}, expected {expected}"
        );
    }
    // The system face tells the glyphs apart; the monospace face does not.
    assert!(widths(&mut window, 65600)?.0 < widths(&mut window, 65602)?.0);
    assert!(close(
        widths(&mut window, 65606)?.0,
        widths(&mut window, 65608)?.0
    ));
    Ok(())
}

#[::core::prelude::v1::test]
fn a_monospace_span_shapes_only_its_own_run_and_nested_spans_inherit_it() -> TestResult {
    let mut app = app();
    // "ii" in the system face, then a monospace span holding a nested span that declares
    // nothing and so inherits monospace ("WW") and one that declares system ("ii"),
    // then "WW" back in the paragraph's system face.
    let mut window = TestWindow::new(
        &mut app,
        vec![
            column(),
            append(0, 65536),
            text(65600, Props::default()),
            raw(65601, "ii"),
            text(65602, styled(family(Some(FontFamily::Monospace)))),
            text(65603, Props::default()),
            raw(65604, "WW"),
            raw(65605, "WW"),
            text(65606, styled(family(Some(FontFamily::System)))),
            raw(65607, "ii"),
            append(65603, 65604),
            append(65602, 65603),
            append(65606, 65607),
            append(65602, 65606),
            append(65600, 65601),
            append(65600, 65602),
            append(65600, 65605),
            append(65536, 65600),
        ],
    )?;
    let expected =
        4.0 * advance(SYSTEM, 'i') + 2.0 * advance(MONOSPACE, 'W') + 2.0 * advance(SYSTEM, 'W');
    let (laid_out, painted) = widths(&mut window, 65600)?;
    assert!(
        laid_out_as(laid_out, expected),
        "laid out {laid_out}, expected {expected}"
    );
    assert!(
        close(painted, expected),
        "painted {painted}, expected {expected}"
    );
    let lines = window
        .read(|surface| surface.renderer.painted_lines(id(65600)))
        .ok_or("paragraph not painted")?;
    let mut runs: Vec<FontId> = lines.lines[0]
        .unwrapped_layout
        .runs
        .iter()
        .map(|run| run.font_id)
        .collect();
    // GPUI may join adjacent runs of one font; the explicit system span ends monospace.
    runs.dedup();
    assert_eq!(runs, [SYSTEM, MONOSPACE, SYSTEM]);
    Ok(())
}

#[::core::prelude::v1::test]
fn a_font_family_patch_or_hover_overlay_remeasures_the_paragraph() -> TestResult {
    let mut app = app();
    let mut ops = vec![column(), append(0, 65536)];
    ops.extend(paragraph_of(65600, Props::default(), "WWWW"));
    let hover = Props {
        hover_style: Overlay::new(family(Some(FontFamily::Monospace))),
        ..Props::default()
    };
    ops.extend(paragraph_of(65602, hover, "WWWW"));
    let mut window = TestWindow::new(&mut app, ops)?;
    let system = 4.0 * advance(SYSTEM, 'W');
    let monospace = 4.0 * advance(MONOSPACE, 'W');
    assert!(laid_out_as(widths(&mut window, 65600)?.0, system));
    assert!(laid_out_as(widths(&mut window, 65602)?.0, system));

    window.commit(vec![Op::Patch {
        id: id(65600),
        props: PropsPatch {
            style: Patch::Set(family(Some(FontFamily::Monospace)).into()),
            ..PropsPatch::default()
        },
    }])?;
    let (laid_out, painted) = widths(&mut window, 65600)?;
    assert!(
        laid_out_as(laid_out, monospace),
        "patched: laid out {laid_out}"
    );
    assert!(close(painted, monospace), "patched: painted {painted}");

    let hovered = window.bounds(65602)?;
    window.hover(hovered.center());
    let (laid_out, painted) = widths(&mut window, 65602)?;
    assert!(
        laid_out_as(laid_out, monospace),
        "hovered: laid out {laid_out}"
    );
    assert!(close(painted, monospace), "hovered: painted {painted}");
    Ok(())
}

#[::core::prelude::v1::test]
fn a_monospace_text_input_shapes_its_value_and_places_its_caret_in_monospace() -> TestResult {
    let mut app = app();
    let input = |node: u64, declared: Option<FontFamily>, value: &str| {
        let mut props = TextInputProps::default();
        *props.props.style = Style {
            font_family: declared,
            ..sized(200.0, 24.0)
        };
        props.default_value = value.into();
        vec![
            Op::Create {
                id: id(node),
                kind: Kind::TextInput(Box::new(props)),
            },
            append(65536, node),
        ]
    };
    let mut ops = vec![column(), append(0, 65536)];
    let cases = [
        (65600, None, "iiii"),
        (65601, None, "WWWW"),
        (65602, Some(FontFamily::Monospace), "iiii"),
        (65603, Some(FontFamily::Monospace), "WWWW"),
    ];
    for (node, declared, value) in cases {
        ops.extend(input(node, declared, value));
    }
    let mut window = TestWindow::new(&mut app, ops)?;
    for (node, declared, value) in cases {
        let font = if declared.is_some() {
            MONOSPACE
        } else {
            SYSTEM
        };
        let expected: f32 = value.chars().map(|glyph| advance(font, glyph)).sum();
        // A click past the value's end focuses the input with its caret after the value.
        let field = window.bounds(node)?;
        window.click((f32::from(field.right()) - 4.0, f32::from(field.center().y)));
        let painted = window
            .read(|surface| surface.renderer.painted_input(id(node)))
            .ok_or("input not painted")?;
        let width = f32::from(painted.line.width);
        assert!(
            close(width, expected),
            "{node}: shaped {width}, expected {expected}"
        );
        let caret = painted.caret.ok_or("no caret")?;
        let offset = f32::from(caret.origin.x - painted.origin.x);
        assert!(
            (offset - expected).abs() <= 1.0,
            "{node}: caret at {offset}, value ends at {expected}"
        );
    }
    Ok(())
}

/// Changing a list's family makes a row measured off the window stale, as changing its
/// font size does.
#[::core::prelude::v1::test]
fn a_list_s_inherited_family_change_remeasures_its_rows() -> TestResult {
    use super::list::{FIRST, LIST, estimated_commit, measured_text_rows, wheel};
    let mut app = TestAppContext::single();
    let (entity, cx) =
        app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    estimated_commit(cx, &entity, measured_text_rows()?, 40.0)?;
    // Measure a distant row, then scroll back so it is measured but off the window.
    wheel(cx, 2000.0, false);
    wheel(cx, -10_000.0, false);
    let measured = |cx: &mut gpui::VisualTestContext| {
        cx.update(|_, cx| {
            entity
                .read(cx)
                .renderer
                .measured_row(id(LIST), id(FIRST + 50))
        })
        .measured
    };
    assert!(measured(cx));
    commit(
        cx,
        &entity,
        vec![Op::Patch {
            id: id(LIST),
            props: PropsPatch {
                style: Patch::Set(
                    (Style {
                        font_family: Some(FontFamily::Monospace),
                        ..sized(100.0, 100.0)
                    })
                    .into(),
                ),
                ..PropsPatch::default()
            },
        }],
    )?;
    assert!(
        !measured(cx),
        "the family change left a row measured in the old family"
    );
    Ok(())
}

/// A hover overlay that sets a family on a measured row's label remeasures the row, as
/// a weight overlay does: the family changes the width of the row's text.
#[::core::prelude::v1::test]
fn a_family_hover_overlay_on_a_measured_row_remeasures_it() -> TestResult {
    use super::list::{estimated_commit, measured_text_rows};
    // The first row's label, "short" at the row's top left (a View's text keys reach
    // no text: Text inherits through nested Text only).
    const LABEL: u64 = 90_000;
    let mut app = TestAppContext::single();
    let (entity, cx) =
        app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    let mut ops = measured_text_rows()?;
    for op in &mut ops {
        if let Op::Create {
            id: node,
            kind: Kind::Text(props),
        } = op
            && *node == id(LABEL)
        {
            props.hover_style = Overlay::new(family(Some(FontFamily::Monospace)));
        }
    }
    estimated_commit(cx, &entity, ops, 40.0)?;
    let before = cx.update(|_, cx| entity.read(cx).renderer.measurement_counters());
    cx.simulate_mouse_move(point(px(4.0), px(4.0)), None, Modifiers::default());
    cx.run_until_parked();
    let after = cx.update(|_, cx| entity.read(cx).renderer.measurement_counters());
    assert_eq!(
        after.list_measurements - before.list_measurements,
        1,
        "hovering the row did not remeasure it"
    );
    Ok(())
}
