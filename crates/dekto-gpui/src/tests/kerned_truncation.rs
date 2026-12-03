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
use crate::retained::{Renderer, TruncationStats};
use dekto_core::{Align, Finite, Patch, PropsPatch};
use gpui::{
    DevicePixels, Font, FontId, FontMetrics, FontRun, GlyphId, LineLayout, NoopTextSystem,
    PlatformTextSystem, RenderGlyphParams, ShapedGlyph, ShapedRun, Size, TestDispatcher,
    TextRenderingMode, point,
};
use std::{borrow::Cow, num::NonZeroU16, sync::Arc};

/// `NoopTextSystem`'s units per em, which `Kerned` keeps.
const EM: f32 = 1000.0;

/// Advance in font units, before kerning: at the default 14 pt "D" is 10.5 pt, "…"
/// 11.2 pt, a thin "i" 0.7 pt and every other glyph 8.4 pt.
fn units(glyph: char) -> f32 {
    match glyph {
        'D' => 750.0,
        '…' => 800.0,
        'i' => 50.0,
        _ => 600.0,
    }
}

/// The kerning between `before` and `after`, in font units: "D…" sets 1.4 pt tighter
/// at 14 pt, so it shapes to 20.3 pt where its glyphs' advances sum to 21.7. "a…" sets
/// 2.8 pt looser, so "Dra…" shapes to 41.3 pt where its advances sum to 38.5. "i…" sets
/// 4.2 pt tighter, six thin "i"s' worth, so a cut ending in "i" fits up to six more
/// graphemes than its advances say.
fn kerning(before: char, after: char) -> f32 {
    match (before, after) {
        ('D', '…') => -100.0,
        ('a', '…') => 200.0,
        ('i', '…') => -300.0,
        _ => 0.0,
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
        resize(&mut window, width);
        assert_eq!(label(&mut window), expected, "column {width}");
    }
}

/// Sets the column's width to `width` and draws.
fn resize(window: &mut TestWindow, width: f64) {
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
}

/// desk-9's tree at a Retina display's 2x: one segment of the shipped recipe (an auto
/// basis that grows and shrinks, no minimum, the 2 pt ring border and 4 pt of padding,
/// its label centred with 4 pt margins) in a row track that a 42.5 pt column stretches.
/// "Draft" is 44.1 pt whole, so the segment shrinks from its 65 pt basis to the column
/// and its label gets 22.5 pt of room: wide enough for the advances of "D…" (21.7 pt),
/// not for "Dr…" (30.1 pt). The label is laid out 21 pt wide and paints "D…", which drew
/// a bare "…" before tz-3.
#[::core::prelude::v1::test]
fn a_label_cut_inside_a_shrunk_segment_paints_the_cut_layout_measured() {
    // Core takes new node numbers in rising order, after the label's two.
    const TRACK: u64 = 65_539;
    const SEGMENT: u64 = 65_540;
    let mut app =
        TestAppContext::build_with_text_system(TestDispatcher::new(0), None, Arc::new(Kerned));
    let side = Finite::new(4.0).unwrap();
    let zero = Finite::new(0.0).unwrap();
    let mut props = styled(Style {
        margin: Some(super::support::margins([zero, side, zero, side])),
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
        justify: Some(dekto_core::Justify::Center),
        border_width: Some(dekto_core::Edges::all(border)),
        padding: Some(
            [
                NonNegative::new(1.5).unwrap(),
                NonNegative::new(4.0).unwrap(),
                NonNegative::new(1.5).unwrap(),
                NonNegative::new(4.0).unwrap(),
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
                    direction: Some(dekto_core::Direction::Row),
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

/// A window at `scale` whose `column` of `width` holds one one-line label of `source`,
/// shaped through `Kerned` and drawn once.
fn kerned_label(source: &str, width: f64, scale: f32) -> TestWindow {
    let mut app =
        TestAppContext::build_with_text_system(TestDispatcher::new(0), None, Arc::new(Kerned));
    let mut props = styled(Style::default());
    props.number_of_lines = Some(NonZeroU16::MIN);
    let mut window = TestWindow::open_scaled(&mut app, scale);
    window
        .commit(vec![
            view(BOX, styled(column(width))),
            text(LABEL, props),
            raw(LABEL + 1, source),
            append(LABEL, LABEL + 1),
            append(BOX, LABEL),
            append(0, BOX),
        ])
        .unwrap();
    window.draw();
    window
}

/// Every cut of "Draft" under `Kerned` at 14 pt with its shaped width, longest first.
/// "D…" and "Dra…" kern; the whole word is narrower than "Draf…".
const DRAFT_CUTS: [(&str, f32); 5] = [
    ("Draft", 44.1),
    ("Dra…", 41.3),
    ("Dr…", 30.1),
    ("D…", 20.3),
    ("…", 11.2),
];

/// What an exact search keeps of "Draft" in `room`: the longest cut whose shaped width
/// fits, or nothing when not even "…" does.
fn longest_fitting(room: f64) -> &'static str {
    DRAFT_CUTS
        .iter()
        .find(|(_, width)| f64::from(*width) <= room)
        .map_or("", |(cut, _)| cut)
}

/// tz-6: a one-line label laid out from scratch keeps the longest cut whose shaped width
/// fits its room, as one cut wider and dragged down to that room does (tz-3's
/// `Shaped::answers`). In every room from 50 pt down to 10 pt in half points (one device
/// pixel at a Retina display's 2x, to which layout rounds the column), "Draft" opened at
/// the room and "Draft" dragged down from 50 pt show the same cut, the longest that
/// fits, at the same width. Before tz-6 a fresh cut kept a cut only if its glyphs'
/// advances fit, so between "D…"'s shaped 20.3 pt and its advances' 21.7 pt (20.5 to
/// 21.5 pt here) a fresh label drew a bare "…" where the dragged one kept "D…". From
/// 39 to 41 pt the advances fit "Dra…" but its shaped width does not, and the cut
/// steps down to "Dr…".
#[::core::prelude::v1::test]
fn a_fresh_one_line_cut_keeps_the_longest_cut_whose_shaped_width_fits_as_a_dragged_one_does() {
    let mut dragged = kerned_label("Draft", 50.0, 2.0);
    for room in (20_u8..=100).rev().map(|half| f64::from(half) / 2.0) {
        let fresh = label(&mut kerned_label("Draft", room, 2.0));
        assert_eq!(fresh.displayed, longest_fitting(room), "fresh at {room}");
        resize(&mut dragged, room);
        assert_eq!(label(&mut dragged), fresh, "dragged down to {room}");
    }
}

/// Where and how often a fresh cut shapes, counted by the truncation shape counter, at a
/// Retina display's 2x. At 21 pt "Draft" shapes the ellipsis once for its advance, the
/// cut the advances choose ("…"), then the longer cuts "D…", which fits, and "Dr…",
/// which does not: four. A frame that changes nothing shapes nothing, nor does a
/// narrower width the cut still fits (20.5 pt), which the cut answers. A width "D…" does
/// not fit (20 pt) cuts afresh with the ellipsis advance kept: the advances' "…" and the
/// probe of "D…", two.
#[::core::prelude::v1::test]
fn a_one_line_label_shapes_longer_cuts_only_when_it_cuts_afresh() {
    Renderer::take_truncation_stats();
    let mut window = kerned_label("Draft", 21.0, 2.0);
    assert_eq!(label(&mut window).displayed, "D…");
    assert_eq!(
        Renderer::take_truncation_stats(),
        TruncationStats {
            shapes: 4,
            fallbacks: 0,
        }
    );
    window.redraw();
    assert_eq!(
        Renderer::take_truncation_stats(),
        TruncationStats::default()
    );
    resize(&mut window, 20.5);
    assert_eq!(label(&mut window).displayed, "D…");
    assert_eq!(
        Renderer::take_truncation_stats(),
        TruncationStats::default()
    );
    resize(&mut window, 20.0);
    assert_eq!(label(&mut window).displayed, "…");
    assert_eq!(
        Renderer::take_truncation_stats(),
        TruncationStats {
            shapes: 2,
            fallbacks: 0,
        }
    );
    window.redraw();
    assert_eq!(
        Renderer::take_truncation_stats(),
        TruncationStats::default()
    );
}

/// A fresh cut probes at most three longer cuts than its advances chose, so its shapings
/// stay bounded when a large kerning pair against the ellipsis lets many thin graphemes
/// more fit. "D" and thirty thin "i"s in 25 pt: the advances keep four "i"s (24.5 pt),
/// shaped widths would allow ten ("…" kerns 4.2 pt into an "i"), and the cut keeps seven
/// (22.4 pt) after three probes that all fit: five shapings with the ellipsis and the
/// advances' cut. Such a font can still leave a fresh cut short of the exact one.
#[::core::prelude::v1::test]
fn a_fresh_cut_probes_at_most_three_longer_cuts() {
    Renderer::take_truncation_stats();
    let source = format!("D{}", "i".repeat(30));
    let mut window = kerned_label(&source, 25.0, 1.0);
    assert_eq!(
        label(&mut window),
        Label {
            width: 23.0,
            displayed: format!("D{}…", "i".repeat(7)),
        }
    );
    assert_eq!(
        Renderer::take_truncation_stats(),
        TruncationStats {
            shapes: 5,
            fallbacks: 0,
        }
    );
}
