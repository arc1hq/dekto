//! tx-1: `font_style` and the text decoration fields, with the oracle's probe off, so
//! every stroke here is a declared one. The oracle cannot check these: both of its
//! renderers build runs with the same `paragraph::styled`, and its probe drops declared
//! strokes. Widths come from `support::faces::FamilyAdvances`, whose italic faces are
//! wider than their upright ones.
use super::{
    fixtures::*,
    support::{
        TestWindow,
        faces::{self, ITALIC, MONOSPACE_ITALIC, SYSTEM, advance},
        logical,
    },
    *,
};
use dekto_core::{
    Color, FontFamily, FontStyle, Opacity, Overlay, Patch, PropsPatch, TextDecorationLine,
    TextInputProps,
};
use gpui::{FontId, Hsla, point};

const COLUMN: u64 = 65536;
const BLACK: [u8; 4] = [0, 0, 0, 255];
const RED: [u8; 4] = [255, 0, 0, 255];
const BLUE: [u8; 4] = [0, 0, 255, 255];

/// A column that sizes each child to its content, so a paragraph's box is its text.
fn column() -> Vec<Op> {
    vec![
        view(
            COLUMN,
            styled(Style {
                align: Some(dekto_core::Align::Start),
                ..Style::default()
            }),
        ),
        append(0, COLUMN),
    ]
}

fn ink(rgba: [u8; 4]) -> Hsla {
    style::color(Color::from(rgba))
}

fn line(line: TextDecorationLine) -> Style {
    Style {
        text_decoration_line: Some(line),
        ..Style::default()
    }
}

fn face(face: FontStyle) -> Style {
    Style {
        font_style: Some(face),
        ..Style::default()
    }
}

/// One painted stroke, relative to its paragraph's box.
#[derive(Debug, Clone, Copy)]
struct Stroke {
    left: f32,
    width: f32,
    /// The wrapped row the stroke is drawn on, from zero.
    row: f32,
    color: Hsla,
}

impl Stroke {
    fn right(&self) -> f32 {
        self.left + self.width
    }
}

/// A paragraph's painted strokes: underlines sit `underline_y_offset` below their row's
/// top, strikethroughs higher.
#[derive(Debug, Default)]
struct Strokes {
    under: Vec<Stroke>,
    through: Vec<Stroke>,
}

fn strokes(window: &mut TestWindow, node: u64) -> Result<Strokes, Box<dyn Error>> {
    let painted = window
        .read(|surface| surface.renderer.painted_lines(id(node)))
        .ok_or("paragraph not painted")?;
    let layout = &painted
        .lines
        .first()
        .ok_or("no painted line")?
        .unwrapped_layout;
    let line_height = f32::from(painted.line_height);
    let under_offset = f32::from(gpui::underline_y_offset(
        painted.line_height,
        layout.ascent,
        layout.descent,
    ));
    let bounds = painted.bounds;
    let (painted, scale) = window
        .cx
        .update(|window, _| (window.painted_underlines(), window.scale_factor()));
    let mut strokes = Strokes::default();
    for stroke in painted {
        let origin = logical(stroke.bounds, scale);
        let left = f32::from(origin.origin.x - bounds.origin.x);
        let top = f32::from(origin.origin.y - bounds.origin.y);
        if top < 0.0 || top > f32::from(bounds.size.height) {
            continue;
        }
        let row = (top / line_height).floor();
        let entry = Stroke {
            left,
            width: f32::from(origin.size.width),
            row,
            color: stroke.color,
        };
        if (top - row * line_height - under_offset).abs() <= 1.0 {
            strokes.under.push(entry);
        } else {
            strokes.through.push(entry);
        }
    }
    for list in [&mut strokes.under, &mut strokes.through] {
        list.sort_by(|a, b| (a.row, a.left).partial_cmp(&(b.row, b.left)).unwrap());
    }
    Ok(strokes)
}

/// Whether a stroke starts at `left` and spans `width`, within GPUI's snapping of both
/// to whole device pixels (a stroke's start and its width each round once).
fn spans(stroke: &Stroke, left: f32, width: f32) -> bool {
    (stroke.left - left).abs() <= 1.0 && (stroke.width - width).abs() <= 1.0
}

fn width(content: &str, font: FontId) -> f32 {
    content.chars().map(|glyph| advance(font, glyph)).sum()
}

/// The laid-out width of `node`.
fn laid_out(window: &mut TestWindow, node: u64) -> Result<f32, Box<dyn Error>> {
    Ok(f32::from(window.bounds(node)?.size.width))
}

/// Whether a box laid out `actual` wide holds a line `line` wide: layout rounds a line's
/// width up to a whole pixel.
fn holds(actual: f32, line: f32) -> bool {
    actual >= line - 0.01 && actual < line + 1.0
}

#[::core::prelude::v1::test]
fn italic_widens_a_measured_paragraph_and_nested_spans_inherit_it() -> TestResult {
    let mut app = faces::app();
    let mut ops = column();
    let cases = [
        (65600, Style::default(), SYSTEM),
        (65602, face(FontStyle::Normal), SYSTEM),
        (65604, face(FontStyle::Italic), ITALIC),
        (
            65606,
            Style {
                font_family: Some(FontFamily::MONOSPACE),
                ..face(FontStyle::Italic)
            },
            MONOSPACE_ITALIC,
        ),
    ];
    for (node, style, _) in &cases {
        ops.extend([
            text(*node, styled(style.clone())),
            raw(node + 1, "WWii"),
            append(*node, node + 1),
            append(COLUMN, *node),
        ]);
    }
    // An italic paragraph "ii"; a span that declares nothing and so inherits italic
    // ("WW"); a span back to normal ("WW") holding a span that inherits normal ("ii");
    // then "ii" in italic again.
    ops.extend([
        text(65610, styled(face(FontStyle::Italic))),
        raw(65611, "ii"),
        text(65612, Props::default()),
        raw(65613, "WW"),
        text(65614, styled(face(FontStyle::Normal))),
        raw(65615, "WW"),
        text(65616, Props::default()),
        raw(65617, "ii"),
        raw(65618, "ii"),
        append(65612, 65613),
        append(65616, 65617),
        append(65614, 65615),
        append(65614, 65616),
        append(65610, 65611),
        append(65610, 65612),
        append(65610, 65614),
        append(65610, 65618),
        append(COLUMN, 65610),
    ]);
    let mut window = TestWindow::new(&mut app, ops)?;
    for (node, _, font) in cases {
        let expected = width("WWii", font);
        let actual = laid_out(&mut window, node)?;
        assert!(
            holds(actual, expected),
            "{node}: laid out {actual}, expected {expected}"
        );
    }
    assert!(laid_out(&mut window, 65604)? > laid_out(&mut window, 65600)?);
    let expected = width("iiWWii", ITALIC) + width("WWii", SYSTEM);
    let actual = laid_out(&mut window, 65610)?;
    assert!(
        holds(actual, expected),
        "nested: laid out {actual}, expected {expected}"
    );
    let painted = window
        .read(|surface| surface.renderer.painted_lines(id(65610)))
        .ok_or("paragraph not painted")?;
    let mut fonts: Vec<FontId> = painted.lines[0]
        .unwrapped_layout
        .runs
        .iter()
        .map(|run| run.font_id)
        .collect();
    fonts.dedup();
    assert_eq!(fonts, [ITALIC, SYSTEM, ITALIC]);
    Ok(())
}

/// "WW" in black, a red span "WW", then "WW" in black, all under one declaration.
fn three_runs(root: &Style) -> Vec<Op> {
    let mut ops = column();
    ops.extend([
        text(
            65600,
            styled(Style {
                color: Some(BLACK.into()),
                ..root.clone()
            }),
        ),
        raw(65601, "WW"),
        text(
            65602,
            styled(Style {
                color: Some(RED.into()),
                ..Style::default()
            }),
        ),
        raw(65603, "WW"),
        raw(65604, "WW"),
        append(65602, 65603),
        append(65600, 65601),
        append(65600, 65602),
        append(65600, 65604),
        append(COLUMN, 65600),
    ]);
    ops
}

#[::core::prelude::v1::test]
fn colourless_strokes_paint_one_per_run_segment_in_the_run_colour() -> TestResult {
    let mut app = faces::app();
    let mut window = TestWindow::new(
        &mut app,
        three_runs(&line(TextDecorationLine::UnderlineLineThrough)),
    )?;
    let drawn = strokes(&mut window, 65600)?;
    let run = width("WW", SYSTEM);
    for list in [&drawn.under, &drawn.through] {
        assert_eq!(list.len(), 3, "{drawn:?}");
        for (index, (stroke, color)) in list.iter().zip([BLACK, RED, BLACK]).enumerate() {
            let left = run * f32::from(u8::try_from(index)?);
            assert!(spans(stroke, left, run), "{index}: {stroke:?}");
            assert_eq!(stroke.color, ink(color), "{index}");
        }
    }
    let single = |declared: TextDecorationLine| -> Result<(usize, usize), Box<dyn Error>> {
        let mut app = faces::app();
        let mut window = TestWindow::new(&mut app, three_runs(&line(declared)))?;
        let drawn = strokes(&mut window, 65600)?;
        Ok((drawn.under.len(), drawn.through.len()))
    };
    assert_eq!(single(TextDecorationLine::Underline)?, (3, 0));
    assert_eq!(single(TextDecorationLine::LineThrough)?, (0, 3));
    assert_eq!(single(TextDecorationLine::None)?, (0, 0));
    Ok(())
}

#[::core::prelude::v1::test]
fn equal_explicit_colours_merge_and_take_span_and_ancestor_opacity() -> TestResult {
    let mut app = faces::app();
    let blue = Style {
        text_decoration_color: Some(BLUE.into()),
        ..line(TextDecorationLine::Underline)
    };
    let mut window = TestWindow::new(&mut app, three_runs(&blue))?;
    let merged = strokes(&mut window, 65600)?;
    assert_eq!(merged.under.len(), 1, "{merged:?}");
    assert!(spans(&merged.under[0], 0.0, width("WWWWWW", SYSTEM)));
    assert_eq!(merged.under[0].color, ink(BLUE));

    // A half-transparent span strokes at half alpha, so it no longer merges; a
    // half-transparent ancestor halves every stroke, as it does the glyphs.
    let half = || Opacity::new(0.5).unwrap();
    let mut ops = vec![
        view(
            COLUMN,
            styled(Style {
                align: Some(dekto_core::Align::Start),
                opacity: Some(half()),
                ..Style::default()
            }),
        ),
        append(0, COLUMN),
    ];
    ops.extend(three_runs(&blue).into_iter().skip(2).map(|op| match op {
        Op::Create {
            id: node,
            kind: Kind::Text(mut props),
        } if node == id(65602) => {
            props.style.opacity = Some(half());
            Op::Create {
                id: node,
                kind: Kind::Text(props),
            }
        }
        op => op,
    }));
    let mut app = faces::app();
    let mut window = TestWindow::new(&mut app, ops)?;
    let faded = strokes(&mut window, 65600)?;
    let alphas: Vec<f32> = faded.under.iter().map(|stroke| stroke.color.a).collect();
    assert_eq!(alphas, [0.5, 0.25, 0.5], "{faded:?}");
    for stroke in &faded.under {
        assert_eq!(
            Hsla {
                a: 1.0,
                ..stroke.color
            },
            ink(BLUE)
        );
    }
    Ok(())
}

#[::core::prelude::v1::test]
fn a_hover_underline_or_a_patched_line_repaints_without_remeasuring() -> TestResult {
    let mut app = faces::app();
    let mut ops = column();
    let hover = Props {
        hover_style: Overlay::new(line(TextDecorationLine::Underline)),
        ..Props::default()
    };
    ops.extend([
        text(65600, hover),
        raw(65601, "WWWW"),
        append(65600, 65601),
        append(COLUMN, 65600),
        text(65602, Props::default()),
        raw(65603, "WW"),
        text(65604, Props::default()),
        raw(65605, "WW"),
        append(65604, 65605),
        append(65602, 65603),
        append(65602, 65604),
        append(COLUMN, 65602),
    ]);
    let mut window = TestWindow::new(&mut app, ops)?;
    assert!(strokes(&mut window, 65600)?.under.is_empty());

    let before = window.counters();
    let hovered = window.bounds(65600)?;
    window.hover(hovered.center());
    let after = window.counters();
    let under = strokes(&mut window, 65600)?.under;
    assert_eq!(under.len(), 1, "hover drew no underline");
    assert!(spans(&under[0], 0.0, width("WWWW", SYSTEM)));
    assert!(
        after.paragraphs > before.paragraphs,
        "hover rebuilt nothing"
    );
    assert_eq!(after.measures, before.measures, "hover remeasured");
    assert_eq!(
        after.layout_writes, before.layout_writes,
        "hover relaid out"
    );

    // A plain patch of a nested span's line is a repaint too.
    let before = window.counters();
    window.commit(vec![Op::Patch {
        id: id(65604),
        props: PropsPatch {
            style: Patch::Set(line(TextDecorationLine::LineThrough).into()),
            ..PropsPatch::default()
        },
    }])?;
    let after = window.counters();
    let patched = strokes(&mut window, 65602)?;
    assert_eq!(patched.through.len(), 1, "{patched:?}");
    assert!(spans(
        &patched.through[0],
        width("WW", SYSTEM),
        width("WW", SYSTEM)
    ));
    assert_eq!(after.measures, before.measures, "the patch remeasured");
    assert_eq!(
        after.layout_writes, before.layout_writes,
        "the patch relaid out"
    );
    Ok(())
}

#[::core::prelude::v1::test]
fn an_italic_hover_remeasures() -> TestResult {
    let mut app = faces::app();
    let mut ops = column();
    let hover = Props {
        hover_style: Overlay::new(face(FontStyle::Italic)),
        ..Props::default()
    };
    ops.extend([
        text(65600, hover),
        raw(65601, "WWWW"),
        append(65600, 65601),
        append(COLUMN, 65600),
    ]);
    let mut window = TestWindow::new(&mut app, ops)?;
    let before = window.counters();
    let hovered = window.bounds(65600)?;
    window.hover(hovered.center());
    let after = window.counters();
    assert!(after.measures > before.measures, "italic did not remeasure");
    let expected = width("WWWW", ITALIC);
    let actual = laid_out(&mut window, 65600)?;
    assert!(
        holds(actual, expected),
        "hovered: laid out {actual}, expected {expected}"
    );
    Ok(())
}

#[::core::prelude::v1::test]
fn a_wrapped_underlined_run_strokes_each_row() -> TestResult {
    let mut app = faces::app();
    let mut ops = column();
    ops.extend([
        text(
            65600,
            styled(Style {
                width: Some(points(40.0)),
                ..line(TextDecorationLine::Underline)
            }),
        ),
        raw(65601, "WW WW WW"),
        append(65600, 65601),
        append(COLUMN, 65600),
    ]);
    let mut window = TestWindow::new(&mut app, ops)?;
    let under = strokes(&mut window, 65600)?.under;
    let rows: Vec<f32> = under.iter().map(|stroke| stroke.row).collect();
    assert_eq!(rows, [0.0, 1.0, 2.0], "{under:?}");
    for stroke in &under {
        assert!((stroke.left).abs() <= 1.0, "{stroke:?}");
        assert!(stroke.width >= width("WW", SYSTEM) - 1.0, "{stroke:?}");
    }
    Ok(())
}

#[::core::prelude::v1::test]
fn an_ellipsis_keeps_its_run_s_underline() -> TestResult {
    let mut app = faces::app();
    let mut props = styled(Style {
        width: Some(points(40.0)),
        ..line(TextDecorationLine::Underline)
    });
    props.number_of_lines = Some(std::num::NonZeroU16::MIN);
    props.ellipsize_mode = dekto_core::EllipsizeMode::Tail;
    let mut ops = column();
    ops.extend([
        text(65600, props),
        raw(65601, "WWWWWWWW"),
        append(65600, 65601),
        append(COLUMN, 65600),
    ]);
    let mut window = TestWindow::new(&mut app, ops)?;
    let painted = window
        .read(|surface| surface.renderer.painted_lines(id(65600)))
        .ok_or("paragraph not painted")?;
    let layout = &painted.lines[0].unwrapped_layout;
    let last = layout
        .runs
        .iter()
        .flat_map(|run| &run.glyphs)
        .last()
        .ok_or("no glyphs")?;
    assert_eq!(last.id, gpui::GlyphId(u32::from('…')), "not truncated");
    let shown = f32::from(layout.width);
    assert!(shown < width("WWWWWWWW", SYSTEM));
    let under = strokes(&mut window, 65600)?.under;
    assert_eq!(under.len(), 1, "{under:?}");
    assert!(spans(&under[0], 0.0, shown), "{under:?} for {shown}");
    assert!(under[0].right() > f32::from(last.position.x), "{under:?}");
    Ok(())
}

#[::core::prelude::v1::test]
fn a_nested_none_cancels_the_enclosing_line_and_its_children_inherit_it() -> TestResult {
    let mut app = faces::app();
    let mut ops = column();
    // "WW", then a span declaring none holding "ii" and a nested span that declares
    // nothing ("ii"), then "WW": only the outer runs are underlined. A further nested
    // span under the none declares underline again and strokes in the root's colour.
    ops.extend([
        text(
            65600,
            styled(Style {
                text_decoration_color: Some(BLUE.into()),
                ..line(TextDecorationLine::Underline)
            }),
        ),
        raw(65601, "WW"),
        text(65602, styled(line(TextDecorationLine::None))),
        raw(65603, "ii"),
        text(65604, Props::default()),
        raw(65605, "ii"),
        text(65606, styled(line(TextDecorationLine::Underline))),
        raw(65607, "W"),
        raw(65608, "WW"),
        append(65604, 65605),
        append(65606, 65607),
        append(65602, 65603),
        append(65602, 65604),
        append(65602, 65606),
        append(65600, 65601),
        append(65600, 65602),
        append(65600, 65608),
        append(COLUMN, 65600),
    ]);
    let mut window = TestWindow::new(&mut app, ops)?;
    let under = strokes(&mut window, 65600)?.under;
    let ww = width("WW", SYSTEM);
    let gap = width("iiii", SYSTEM);
    // The re-declared "W" and the trailing "WW" share colour and line, so they merge.
    assert_eq!(under.len(), 2, "{under:?}");
    assert!(spans(&under[0], 0.0, ww), "{under:?}");
    assert!(
        spans(&under[1], ww + gap, width("WWW", SYSTEM)),
        "{under:?}"
    );
    assert!(under.iter().all(|stroke| stroke.color == ink(BLUE)));
    Ok(())
}

#[::core::prelude::v1::test]
fn an_italic_text_input_shapes_its_value_and_places_its_caret_in_italic() -> TestResult {
    let mut app = faces::app();
    let input = |node: u64, declared: Option<FontStyle>| {
        let mut props = TextInputProps::default();
        *props.props.style = Style {
            font_style: declared,
            ..sized(200.0, 24.0)
        };
        props.default_value = "WWii".into();
        vec![
            Op::Create {
                id: id(node),
                kind: Kind::TextInput(Box::new(props)),
            },
            append(COLUMN, node),
        ]
    };
    let mut ops = column();
    let cases = [
        (65600, None, SYSTEM),
        (65601, Some(FontStyle::Normal), SYSTEM),
        (65602, Some(FontStyle::Italic), ITALIC),
    ];
    for (node, declared, _) in cases {
        ops.extend(input(node, declared));
    }
    let mut window = TestWindow::new(&mut app, ops)?;
    for (node, _, font) in cases {
        let expected = width("WWii", font);
        // A click past the value's end focuses the input with its caret after the value.
        let field = window.bounds(node)?;
        window.click((f32::from(field.right()) - 4.0, f32::from(field.center().y)));
        let painted = window
            .read(|surface| surface.renderer.painted_input(id(node)))
            .ok_or("input not painted")?;
        let shaped = f32::from(painted.line.width);
        assert!(
            (shaped - expected).abs() < 0.01,
            "{node}: shaped {shaped}, expected {expected}"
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

/// An italic hover overlay on a measured row's label remeasures the row, as a family
/// overlay does; an underline overlay repaints it without remeasuring.
#[::core::prelude::v1::test]
fn an_italic_hover_overlay_on_a_measured_row_remeasures_it_and_an_underline_does_not() -> TestResult
{
    use super::list::{estimated_commit, measured_text_rows};
    // The first row's label, "short" at the row's top left.
    const LABEL: u64 = 90_000;
    for (overlay, remeasures) in [
        (face(FontStyle::Italic), 1),
        (line(TextDecorationLine::Underline), 0),
    ] {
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
                props.hover_style = Overlay::new(overlay.clone());
            }
        }
        estimated_commit(cx, &entity, ops, 40.0)?;
        let before = cx.update(|_, cx| entity.read(cx).renderer.measurement_counters());
        cx.simulate_mouse_move(point(px(4.0), px(4.0)), None, Modifiers::default());
        cx.run_until_parked();
        let after = cx.update(|_, cx| entity.read(cx).renderer.measurement_counters());
        assert_eq!(
            after.list_measurements - before.list_measurements,
            remeasures,
            "{overlay:?}"
        );
    }
    Ok(())
}
