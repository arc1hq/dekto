//! tz-3: a one-line label cut to fit the width layout offers it paints the cut it was
//! measured with. A real font kerns across the cut ("D" then "…" sets tighter than the
//! two glyphs' advances), so the advance estimate that picks a cut is wider than the cut
//! once shaped. Layout sizes the label to the shaped cut rounded up to a whole point,
//! which can be narrower than that estimate; re-cutting at the label's own width then
//! keeps one grapheme fewer than the cut layout measured (desk-9 saw the selected
//! "Draft" tab drawn as a bare "…" in 21.5 pt of room, where CoreText sets "D…" in
//! 20.5). GPUI's test shaper advances every glyph alike, so `Kerned` stands in for the
//! real font.
use super::{fixtures::*, support::TestWindow, *};
use gpui::{
    DevicePixels, Font, FontId, FontMetrics, FontRun, GlyphId, LineLayout, NoopTextSystem,
    PlatformTextSystem, RenderGlyphParams, ShapedGlyph, ShapedRun, Size, TestDispatcher,
    TextRenderingMode, point,
};
use std::{borrow::Cow, num::NonZeroU16, sync::Arc};
use tansy_core::{Align, Finite, Patch, PropsPatch};

/// `NoopTextSystem`'s units per em, which `Kerned` keeps.
const EM: f32 = 1000.0;

/// Advance in font units, before kerning: at the default 14 pt "D" is 10.5 pt, "…"
/// 11.2 pt and every other glyph 8.4 pt.
fn units(glyph: char) -> f32 {
    match glyph {
        'D' => 750.0,
        '…' => 800.0,
        _ => 600.0,
    }
}

/// The kerning between `before` and `after`, in font units: "D…" sets 1.4 pt tighter
/// at 14 pt, so it shapes to 20.3 pt where its glyphs' advances sum to 21.7.
fn kerning(before: char, after: char) -> f32 {
    if (before, after) == ('D', '…') {
        -100.0
    } else {
        0.0
    }
}

/// A text system whose `layout_line` applies one kerning pair that `advance`, which
/// GPUI's line wrapper and the cut estimate read, does not.
struct Kerned;

impl PlatformTextSystem for Kerned {
    fn add_fonts(&self, fonts: Vec<Cow<'static, [u8]>>) -> gpui::Result<()> {
        NoopTextSystem.add_fonts(fonts)
    }

    fn all_font_names(&self) -> Vec<String> {
        Vec::new()
    }

    fn font_id(&self, _font: &Font) -> gpui::Result<FontId> {
        Ok(FontId(0))
    }

    fn font_metrics(&self, font: FontId) -> FontMetrics {
        NoopTextSystem.font_metrics(font)
    }

    fn typographic_bounds(&self, font: FontId, glyph: GlyphId) -> gpui::Result<Bounds<f32>> {
        NoopTextSystem.typographic_bounds(font, glyph)
    }

    fn advance(&self, _font: FontId, glyph: GlyphId) -> gpui::Result<Size<f32>> {
        let glyph = char::from_u32(glyph.0).unwrap();
        Ok(size(units(glyph), 0.0))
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
        let metrics = NoopTextSystem.font_metrics(FontId(0));
        let scale = font_size / EM;
        let mut x = px(0.0);
        let mut start = 0;
        let mut previous = None;
        let mut shaped = Vec::new();
        for run in runs {
            let end = start + run.len;
            let mut glyphs = Vec::new();
            for (offset, glyph) in text[start..end].char_indices() {
                if let Some(before) = previous {
                    x += scale * kerning(before, glyph);
                }
                glyphs.push(ShapedGlyph {
                    id: GlyphId(u32::from(glyph)),
                    position: point(x, px(0.0)),
                    index: start + offset,
                    is_emoji: false,
                });
                x += scale * units(glyph);
                previous = Some(glyph);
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

const BOX: u64 = 65_536;

const LABEL: u64 = 65_537;

/// A column `width` wide that centres its children, as a segment centres its label, so
/// the label's width is its text's, measured against the column's.
fn column(width: f64) -> Style {
    Style {
        width: Some(points(width)),
        align: Some(Align::Center),
        ..Style::default()
    }
}

/// What one frame laid out and painted for the label.
#[derive(Debug, PartialEq)]
struct Label {
    /// The label's laid-out width, in points.
    width: f32,
    displayed: String,
}

fn label(window: &mut TestWindow) -> Label {
    let width = f32::from(window.bounds(LABEL).unwrap().size.width);
    let displayed = window
        .read(|surface| surface.renderer.displayed_text(id(LABEL)))
        .unwrap();
    Label { width, displayed }
}

/// "Draft" in a 22 pt column: the advances of "D…" (21.7 pt) fit, so layout cuts the
/// label there and sizes it to the shaped cut's 20.3 pt rounded up to 21 pt. Painting at
/// 21 pt, narrower than the estimate, drew a bare "…" before tz-3; the label now paints
/// the "D…" it was measured with. A column narrower than the shaped cut (20 pt) cuts
/// again, to the ellipsis alone, and a wider one (31 pt) keeps more ("Dr…", 30.1 pt).
#[::core::prelude::v1::test]
fn a_one_line_label_paints_the_cut_layout_measured_although_kerning_narrows_it() {
    let mut app =
        TestAppContext::build_with_text_system(TestDispatcher::new(0), None, Arc::new(Kerned));
    let mut props = styled(Style::default());
    props.number_of_lines = Some(NonZeroU16::MIN);
    let mut window = TestWindow::new(
        &mut app,
        vec![
            view(BOX, styled(column(22.0))),
            text(LABEL, props),
            raw(LABEL + 1, "Draft"),
            append(LABEL, LABEL + 1),
            append(BOX, LABEL),
            append(0, BOX),
        ],
    )
    .unwrap();
    window.draw();
    assert_eq!(
        label(&mut window),
        Label {
            width: 21.0,
            displayed: "D…".into(),
        }
    );
    for (width, expected) in [
        (
            20.0,
            Label {
                width: 12.0,
                displayed: "…".into(),
            },
        ),
        (
            31.0,
            Label {
                width: 31.0,
                displayed: "Dr…".into(),
            },
        ),
    ] {
        window
            .commit(vec![Op::Patch {
                id: id(BOX),
                props: PropsPatch {
                    style: Patch::Set(column(width).into()),
                    ..PropsPatch::default()
                },
            }])
            .unwrap();
        window.draw();
        assert_eq!(label(&mut window), expected, "column {width}");
    }
}

/// desk-9's tree at a Retina display's 2x: one segment of the shipped recipe (an auto
/// basis that grows and shrinks, no minimum, the 2 pt ring border, its label centred
/// with 8 pt margins) in a row track that a 42.5 pt column stretches. "Draft" is 44.1 pt
/// whole, so the segment shrinks from its 65 pt basis to the column and its label gets
/// 22.5 pt of room: wide enough for the advances of "D…" (21.7 pt), not for "Dr…"
/// (30.1 pt). The label is laid out 21 pt wide and paints "D…", which drew a bare "…"
/// before tz-3.
#[::core::prelude::v1::test]
fn a_label_cut_inside_a_shrunk_segment_paints_the_cut_layout_measured() {
    // Core takes new node numbers in rising order, after the label's two.
    const TRACK: u64 = 65_539;
    const SEGMENT: u64 = 65_540;
    let mut app =
        TestAppContext::build_with_text_system(TestDispatcher::new(0), None, Arc::new(Kerned));
    let side = Finite::new(8.0).unwrap();
    let zero = Finite::new(0.0).unwrap();
    let mut props = styled(Style {
        margin: Some([zero, side, zero, side].into()),
        ..Style::default()
    });
    props.number_of_lines = Some(NonZeroU16::MIN);
    let border = NonNegative::new(2.0).unwrap();
    let segment = Style {
        grow: Some(NonNegative::new(1.0).unwrap()),
        shrink: Some(NonNegative::new(1.0).unwrap()),
        basis: Some(Length::Auto),
        min_width: Some(points(0.0)),
        align: Some(Align::Center),
        justify: Some(tansy_core::Justify::Center),
        border_width: Some(border),
        padding: Some(
            [
                NonNegative::new(1.5).unwrap(),
                NonNegative::new(0.0).unwrap(),
                NonNegative::new(1.5).unwrap(),
                NonNegative::new(0.0).unwrap(),
            ]
            .into(),
        ),
        ..Style::default()
    };
    let mut window = TestWindow::open_scaled(&mut app, 2.0);
    window
        .commit(vec![
            view(
                BOX,
                styled(Style {
                    width: Some(points(42.5)),
                    ..Style::default()
                }),
            ),
            text(LABEL, props),
            raw(LABEL + 1, "Draft"),
            view(
                TRACK,
                styled(Style {
                    direction: Some(tansy_core::Direction::Row),
                    ..Style::default()
                }),
            ),
            view(SEGMENT, styled(segment)),
            append(LABEL, LABEL + 1),
            append(SEGMENT, LABEL),
            append(TRACK, SEGMENT),
            append(BOX, TRACK),
            append(0, BOX),
        ])
        .unwrap();
    window.draw();
    let room = window.bounds(SEGMENT).unwrap().size.width - px(20.0);
    assert!((f32::from(room) - 22.5).abs() < f32::EPSILON, "{room:?}");
    assert_eq!(
        label(&mut window),
        Label {
            width: 21.0,
            displayed: "D…".into(),
        }
    );
}
