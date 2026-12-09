//! tx-2: `font_numeric_spacing`. GPUI's test shaper gives every glyph one advance, so
//! widths come from `support::faces::FamilyAdvances`, whose system `1` is narrower than
//! its other digits until the font's features turn `tnum` on. The oracle cannot check
//! the mapping: both of its renderers build runs with the same `paragraph::styled`.
//! Contents like "110" keep every expected width off a whole pixel, where layout's
//! rounding up and the sum here could land a pixel apart.
use super::{
    fixtures::*,
    support::{
        TestWindow,
        faces::{self, ITALIC, MONOSPACE, SYSTEM, advance, tabular},
    },
    *,
};
use crate::fonts::SessionFonts;
use dekto_core::{
    FontFamily, FontNumericSpacing, FontStyle, Overlay, Patch, PropsPatch, TextInputProps,
};
use gpui::{FontFeatures, FontId, point};
use std::sync::Arc;

const COLUMN: u64 = 65536;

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

fn spacing(spacing: FontNumericSpacing) -> Style {
    Style {
        font_numeric_spacing: Some(spacing),
        ..Style::default()
    }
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

/// The faces of a painted paragraph's runs, adjacent repeats merged.
fn faces_of(window: &mut TestWindow, node: u64) -> Result<Vec<FontId>, Box<dyn Error>> {
    let painted = window
        .read(|surface| surface.renderer.painted_lines(id(node)))
        .ok_or("paragraph not painted")?;
    let mut fonts: Vec<FontId> = painted.lines[0]
        .unwrapped_layout
        .runs
        .iter()
        .map(|run| run.font_id)
        .collect();
    fonts.dedup();
    Ok(fonts)
}

#[::core::prelude::v1::test]
fn tabular_digits_widen_a_measured_paragraph_and_nested_spans_inherit_them() -> TestResult {
    let mut app = faces::app();
    let mut ops = column();
    let cases = [
        (65600, Style::default(), SYSTEM),
        (65602, spacing(FontNumericSpacing::Proportional), SYSTEM),
        (65604, spacing(FontNumericSpacing::Tabular), tabular(SYSTEM)),
        (
            65606,
            Style {
                font_style: Some(FontStyle::Italic),
                ..spacing(FontNumericSpacing::Tabular)
            },
            tabular(ITALIC),
        ),
        (
            65608,
            Style {
                font_family: Some(FontFamily::MONOSPACE),
                ..spacing(FontNumericSpacing::Tabular)
            },
            tabular(MONOSPACE),
        ),
    ];
    for (node, style, _) in &cases {
        ops.extend([
            text(*node, styled(style.clone())),
            raw(node + 1, "110"),
            append(*node, node + 1),
            append(COLUMN, *node),
        ]);
    }
    // A tabular paragraph "11"; a span that declares nothing and so inherits tabular
    // ("11"); a span back to proportional ("11") holding a span that inherits
    // proportional ("11"); then "11" tabular again.
    ops.extend([
        text(65610, styled(spacing(FontNumericSpacing::Tabular))),
        raw(65611, "11"),
        text(65612, Props::default()),
        raw(65613, "11"),
        text(65614, styled(spacing(FontNumericSpacing::Proportional))),
        raw(65615, "11"),
        text(65616, Props::default()),
        raw(65617, "11"),
        raw(65618, "11"),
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
        let expected = width("110", font);
        let actual = laid_out(&mut window, node)?;
        assert!(
            holds(actual, expected),
            "{node}: laid out {actual}, expected {expected}"
        );
    }
    // The fake's tabular digits are wider than its proportional "1", and the
    // monospace family's are as wide as they were.
    assert!(laid_out(&mut window, 65604)? > laid_out(&mut window, 65600)? + 1.0);
    assert!((width("110", tabular(MONOSPACE)) - width("110", MONOSPACE)).abs() < 1e-4);
    let expected =
        width("1111", tabular(SYSTEM)) + width("1111", SYSTEM) + width("11", tabular(SYSTEM));
    let actual = laid_out(&mut window, 65610)?;
    assert!(
        holds(actual, expected),
        "nested: laid out {actual}, expected {expected}"
    );
    assert_eq!(
        faces_of(&mut window, 65610)?,
        [tabular(SYSTEM), SYSTEM, tabular(SYSTEM)]
    );
    Ok(())
}

#[::core::prelude::v1::test]
fn a_patched_spacing_remeasures_the_paragraph_and_the_span_it_reaches() -> TestResult {
    let mut app = faces::app();
    let mut ops = column();
    ops.extend([
        text(65600, Props::default()),
        raw(65601, "11"),
        text(65602, Props::default()),
        raw(65603, "11"),
        append(65602, 65603),
        append(65600, 65601),
        append(65600, 65602),
        append(COLUMN, 65600),
    ]);
    let mut window = TestWindow::new(&mut app, ops)?;
    assert!(holds(laid_out(&mut window, 65600)?, width("1111", SYSTEM)));

    let patch = |node: u64, style: Style| Op::Patch {
        id: id(node),
        props: PropsPatch {
            style: Patch::Set(style.into()),
            ..PropsPatch::default()
        },
    };
    // The nested span alone turns tabular.
    let before = window.counters();
    window.commit(vec![patch(65602, spacing(FontNumericSpacing::Tabular))])?;
    let after = window.counters();
    assert!(
        after.measures > before.measures,
        "the span did not remeasure"
    );
    let expected = width("11", SYSTEM) + width("11", tabular(SYSTEM));
    let actual = laid_out(&mut window, 65600)?;
    assert!(
        holds(actual, expected),
        "span: laid out {actual}, expected {expected}"
    );

    // Then the root, which the span already matches.
    let before = window.counters();
    window.commit(vec![patch(65600, spacing(FontNumericSpacing::Tabular))])?;
    let after = window.counters();
    assert!(
        after.measures > before.measures,
        "the root did not remeasure"
    );
    let expected = width("1111", tabular(SYSTEM));
    let actual = laid_out(&mut window, 65600)?;
    assert!(
        holds(actual, expected),
        "root: laid out {actual}, expected {expected}"
    );
    assert_eq!(faces_of(&mut window, 65600)?, [tabular(SYSTEM)]);
    Ok(())
}

#[::core::prelude::v1::test]
fn a_spacing_hover_overlay_relays_the_paragraph_out_both_ways() -> TestResult {
    let mut app = faces::app();
    let mut ops = column();
    // A proportional paragraph that hovers tabular, and a tabular one that hovers back.
    let cases = [
        (
            65600,
            None,
            FontNumericSpacing::Tabular,
            SYSTEM,
            tabular(SYSTEM),
        ),
        (
            65602,
            Some(FontNumericSpacing::Tabular),
            FontNumericSpacing::Proportional,
            tabular(SYSTEM),
            SYSTEM,
        ),
    ];
    for (node, base, hover, _, _) in cases {
        let props = Props {
            hover_style: Overlay::new(spacing(hover)),
            ..styled(Style {
                font_numeric_spacing: base,
                ..Style::default()
            })
        };
        ops.extend([
            text(node, props),
            raw(node + 1, "1111"),
            append(node, node + 1),
            append(COLUMN, node),
        ]);
    }
    let mut window = TestWindow::new(&mut app, ops)?;
    for (node, _, _, idle, hovered) in cases {
        let expected = width("1111", idle);
        let actual = laid_out(&mut window, node)?;
        assert!(
            holds(actual, expected),
            "{node} idle: {actual}, expected {expected}"
        );
        let before = window.counters();
        // Near the start: a hover that narrows the line must keep the pointer over it.
        let bounds = window.bounds(node)?;
        window.hover(point(bounds.origin.x + px(2.0), bounds.center().y));
        let after = window.counters();
        assert!(
            after.measures > before.measures,
            "{node}: hover did not remeasure"
        );
        let expected = width("1111", hovered);
        let actual = laid_out(&mut window, node)?;
        assert!(
            holds(actual, expected),
            "{node} hovered: {actual}, expected {expected}"
        );
        assert_eq!(faces_of(&mut window, node)?, [hovered]);
    }
    Ok(())
}

#[::core::prelude::v1::test]
fn a_tabular_text_input_shapes_its_value_and_places_its_caret_with_tabular_digits() -> TestResult {
    let mut app = faces::app();
    let input = |node: u64, declared: Option<FontNumericSpacing>| {
        let mut props = TextInputProps::default();
        *props.props.style = Style {
            font_numeric_spacing: declared,
            ..sized(200.0, 24.0)
        };
        props.default_value = "110".into();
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
        (65601, Some(FontNumericSpacing::Proportional), SYSTEM),
        (65602, Some(FontNumericSpacing::Tabular), tabular(SYSTEM)),
    ];
    for (node, declared, _) in cases {
        ops.extend(input(node, declared));
    }
    let mut window = TestWindow::new(&mut app, ops)?;
    for (node, _, font) in cases {
        let expected = width("110", font);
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
    assert!(width("110", tabular(SYSTEM)) > width("110", SYSTEM) + 1.0);
    Ok(())
}

/// A spacing hover overlay on a measured row's label remeasures the row, as a face
/// overlay does.
#[::core::prelude::v1::test]
fn a_spacing_hover_overlay_on_a_measured_row_remeasures_it() -> TestResult {
    use super::list::{estimated_commit, measured_text_rows};
    // The first row's label, "short" at the row's top left.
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
            props.hover_style = Overlay::new(spacing(FontNumericSpacing::Tabular));
        }
    }
    estimated_commit(cx, &entity, ops, 40.0)?;
    let before = cx.update(|_, cx| entity.read(cx).renderer.measurement_counters());
    cx.simulate_mouse_move(point(px(4.0), px(4.0)), None, Modifiers::default());
    cx.run_until_parked();
    let after = cx.update(|_, cx| entity.read(cx).renderer.measurement_counters());
    assert_eq!(after.list_measurements - before.list_measurements, 1);
    Ok(())
}

/// Every tabular run shares one feature list, so cloning a run's font copies a pointer,
/// and every proportional run shares GPUI's default one.
#[::core::prelude::v1::test]
fn every_tabular_run_shares_one_feature_list() -> TestResult {
    let mut tree = rooted_tree();
    tree.apply(batch(vec![
        text(65536, styled(spacing(FontNumericSpacing::Tabular))),
        raw(65537, "12"),
        text(
            65538,
            styled(Style {
                font_style: Some(FontStyle::Italic),
                ..Style::default()
            }),
        ),
        raw(65539, "34"),
        text(65540, styled(spacing(FontNumericSpacing::Proportional))),
        raw(65541, "56"),
        raw(65542, "78"),
        append(65538, 65539),
        append(65540, 65541),
        append(65536, 65537),
        append(65536, 65538),
        append(65536, 65540),
        append(65536, 65542),
        append(0, 65536),
    ]))?;
    let built = paragraph(tree.get(id(65536)).ok_or("paragraph")?);
    let features: Vec<&FontFeatures> = built.runs.iter().map(|run| &run.font.features).collect();
    assert_eq!(features.len(), 4);
    assert_eq!(
        features[0].tag_value_list(),
        [("tnum".to_owned(), 1)].as_slice()
    );
    let shared = &style::font_of(
        &SessionFonts::default(),
        &spacing(FontNumericSpacing::Tabular),
    )
    .features;
    for tabular in [features[0], features[1], features[3]] {
        assert!(Arc::ptr_eq(&tabular.0, &shared.0), "{tabular:?}");
    }
    assert!(Arc::ptr_eq(&features[2].0, &FontFeatures::default().0));
    assert!(Arc::ptr_eq(
        &style::font_of(&SessionFonts::default(), &Style::default())
            .features
            .0,
        &FontFeatures::default().0
    ));
    Ok(())
}
