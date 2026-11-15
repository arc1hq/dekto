use super::*;

#[::core::prelude::v1::test]
fn nested_utf8_runs_and_interest() -> TestResult {
    let mut tree = rooted_tree();
    for ops in fixtures::nested_utf8() {
        tree.apply(batch(ops))?;
    }
    let paragraph = paragraph(tree.get(id(65536)).ok_or("missing test paragraph")?);
    assert_eq!(paragraph.content, "é猫!");
    assert_eq!(
        paragraph.runs.iter().map(|run| run.len).collect::<Vec<_>>(),
        [2, 3, 1]
    );
    assert_eq!(paragraph.ranges, [0..2, 2..5, 5..6]);
    assert_eq!(paragraph.targets, [id(65536), id(65538), id(65536)]);
    assert_eq!(
        paragraph.runs.get(1).ok_or("missing run")?.font.weight,
        gpui::FontWeight::BOLD
    );
    assert_eq!(
        paragraph.runs.get(1).ok_or("missing run")?.color,
        gpui::red()
    );
    Ok(())
}

#[::core::prelude::v1::test]
fn paragraph_defaults_partial_styles_and_opacity() -> TestResult {
    let mut tree = rooted_tree();
    for ops in fixtures::span_styles() {
        tree.apply(batch(ops))?;
    }
    let paragraph = paragraph(tree.get(id(65536)).ok_or("paragraph missing")?);
    let colors: Vec<_> = paragraph.runs.iter().map(|run| run.color).collect();
    assert_eq!(
        colors,
        [gpui::black(), gpui::red().opacity(0.5), gpui::black()]
    );
    Ok(())
}

// Underlines expose text paint colors in GPUI's headless scene; glyph colors do not.
#[::core::prelude::v1::test]
fn ancestor_opacity_multiplies_text_paint() -> TestResult {
    let _probe = probe::enable();
    let mut app = TestAppContext::single();
    let (view, cx) = app.add_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    mount(cx, &view, fixtures::opacity_chain())?;
    cx.update(|window, cx| window.draw(cx).clear(cx));
    let mut colors: Vec<_> = cx
        .update(|window, _| window.painted_underlines())
        .iter()
        .map(|underline| (underline.bounds.origin.x.0, underline.color))
        .collect();
    colors.sort_by(|left, right| left.0.total_cmp(&right.0));
    assert_eq!(
        colors.iter().map(|(_, color)| *color).collect::<Vec<_>>(),
        [gpui::black().opacity(0.25), gpui::black().opacity(0.125)]
    );
    Ok(())
}

/// The gallery's list rows: a row with a long label and a short one. Text measured for
/// its min-content width reports the unwrapped line, as GPUI's text element does, so the
/// label's automatic minimum width (CSS `min-width: auto`) is the whole line: it cannot
/// shrink, although `shrink` defaults to one, and overflows its row. `min_width: 0`
/// removes that floor and the label wraps.
#[::core::prelude::v1::test]
fn a_row_label_wraps_only_without_its_min_content_floor() -> TestResult {
    use fixtures::{append, raw, styled, text, view};
    let long = "Row 0, edited, now long enough to wrap onto another line and push rows down";
    for (floor, expect_wrap) in [(None, false), (Some(points(0.0)), true)] {
        let mut app = TestAppContext::single();
        let (entity, cx) = app.add_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
        let label = tansy_core::Style {
            min_width: floor,
            ..Style::default()
        };
        mount(
            cx,
            &entity,
            vec![vec![
                view(
                    65536,
                    styled(Style {
                        direction: Some(tansy_core::Direction::Row),
                        justify: Some(tansy_core::Justify::SpaceBetween),
                        width: Some(points(200.0)),
                        ..Style::default()
                    }),
                ),
                text(65537, styled(label)),
                raw(65538, long),
                text(65539, Props::default()),
                raw(65540, "#1"),
                append(65537, 65538),
                append(65539, 65540),
                append(65536, 65537),
                append(65536, 65539),
                append(0, 65536),
            ]],
        )?;
        let row = painted(cx, &entity, id(65536)).ok_or("row")?;
        let label = painted(cx, &entity, id(65537)).ok_or("label")?;
        let lines = cx
            .update(|_, cx| entity.read(cx).renderer.painted_lines(id(65537)))
            .ok_or("label lines")?;
        let wrapped = lines
            .lines
            .iter()
            .any(|line| !line.wrap_boundaries.is_empty());
        assert_eq!(wrapped, expect_wrap, "min_width {floor:?}");
        assert_eq!(
            label.right() <= row.right(),
            expect_wrap,
            "min_width {floor:?}"
        );
    }
    Ok(())
}

#[::core::prelude::v1::test]
fn opacity_patches_reuse_shapes_and_preserve_span_colours() -> TestResult {
    use fixtures::{append, raw, styled, text, view};
    use tansy_core::{Color, Opacity, Patch, PropsPatch};

    let _probe = probe::enable();
    let mut app = TestAppContext::single();
    let (entity, cx) = app.add_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    let parent_style = |alpha| -> Result<Style, Box<dyn Error>> {
        Ok(Style {
            opacity: Some(Opacity::new(alpha)?),
            ..Style::default()
        })
    };
    let span_style = |color| -> Result<Style, Box<dyn Error>> {
        Ok(Style {
            color: Some(Color::from(color)),
            opacity: Some(Opacity::new(0.5)?),
            ..Style::default()
        })
    };
    let patch = |node, style| Op::Patch {
        id: id(node),
        props: PropsPatch {
            style: Patch::Set(style),
            ..PropsPatch::default()
        },
    };
    commit(
        cx,
        &entity,
        vec![
            view(65536, styled(parent_style(1.0)?)),
            text(65537, styled(parent_style(0.5)?)),
            raw(65538, "a"),
            text(65539, styled(span_style([255, 0, 0, 128])?)),
            raw(65540, "猫"),
            text(65541, Props::default()),
            raw(65542, "sibling"),
            append(65539, 65540),
            append(65537, 65538),
            append(65537, 65539),
            append(65536, 65537),
            append(0, 65536),
            append(65541, 65542),
            append(0, 65541),
        ],
    )?;
    let before = cx.update(|_, cx| entity.read(cx).renderer.counters());
    for alpha in [0.75_f32, 0.25, 1.0, 0.5] {
        commit(
            cx,
            &entity,
            vec![patch(65536, (parent_style(f64::from(alpha))?).into())],
        )?;
        let underlines = cx.update(|window, _| window.painted_underlines());
        let colors: Vec<_> = underlines.iter().map(|underline| underline.color).collect();
        // The last paragraph is outside the opacity scope, proving scope restoration.
        assert_eq!(
            colors,
            [
                gpui::black().opacity(alpha * 0.5),
                gpui::red().opacity(128.0 / 255.0 * alpha * 0.25),
                gpui::black(),
            ]
        );
    }
    let work = cx.update(|_, cx| entity.read(cx).renderer.counters()) - before;
    assert_eq!(work.shapes, 0);
    assert_eq!(work.measures, 0);
    assert_eq!(work.layout_writes, 0);

    // Real colour changes still refresh decoration runs without measuring again.
    commit(
        cx,
        &entity,
        vec![patch(65539, (span_style([0, 0, 255, 128])?).into())],
    )?;
    let work = cx.update(|_, cx| entity.read(cx).renderer.counters()) - before;
    assert_eq!(work.shapes, 1);
    assert_eq!(work.measures, 0);
    let underlines = cx.update(|window, _| window.painted_underlines());
    assert_eq!(
        underlines.get(1).ok_or("span underline")?.color,
        gpui::blue().opacity(128.0 / 255.0 * 0.125)
    );
    Ok(())
}

#[::core::prelude::v1::test]
fn opaque_paragraphs_bypass_adapter_including_after_a_fade() -> TestResult {
    use fixtures::{append, raw, text};
    use tansy_core::{Opacity, Patch, PropsPatch};

    let _probe = probe::enable();
    let mut app = TestAppContext::single();
    let (entity, cx) = app.add_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    let scopes = probe::text_opacity_scopes();
    commit(
        cx,
        &entity,
        vec![
            text(65536, Props::default()),
            raw(65537, "opaque"),
            append(65536, 65537),
            append(0, 65536),
        ],
    )?;
    assert_eq!(probe::text_opacity_scopes(), scopes);
    let before = cx.update(|_, cx| entity.read(cx).renderer.counters());
    for alpha in [0.5_f32, 1.0, 0.25, 1.0] {
        let scopes = probe::text_opacity_scopes();
        let style = Style {
            opacity: Some(Opacity::new(f64::from(alpha))?),
            ..Style::default()
        };
        commit(
            cx,
            &entity,
            vec![Op::Patch {
                id: id(65536),
                props: PropsPatch {
                    style: Patch::Set(style.into()),
                    ..PropsPatch::default()
                },
            }],
        )?;
        assert_eq!(
            probe::text_opacity_scopes() - scopes,
            usize::from(alpha < 1.0)
        );
        let underlines = cx.update(|window, _| window.painted_underlines());
        assert_eq!(underlines.len(), 1);
        assert_eq!(
            underlines.first().ok_or("paragraph underline")?.color,
            gpui::black().opacity(alpha)
        );
        let scopes = probe::text_opacity_scopes();
        cx.update(|window, cx| window.draw(cx).clear(cx));
        assert_eq!(
            probe::text_opacity_scopes() - scopes,
            usize::from(alpha < 1.0)
        );
    }
    let work = cx.update(|_, cx| entity.read(cx).renderer.counters()) - before;
    assert_eq!(work.shapes, 0);
    assert_eq!(work.measures, 0);
    assert_eq!(work.layout_writes, 0);
    Ok(())
}

#[::core::prelude::v1::test]
fn paragraph_and_legacy_preserve_each_font_weight() -> TestResult {
    use fixtures::{append, raw, styled, text};
    for (weight, expected) in [
        (tansy_core::FontWeight::Normal, gpui::FontWeight::NORMAL),
        (tansy_core::FontWeight::Medium, gpui::FontWeight::MEDIUM),
        (tansy_core::FontWeight::Semibold, gpui::FontWeight::SEMIBOLD),
        (tansy_core::FontWeight::Bold, gpui::FontWeight::BOLD),
    ] {
        let style = Style {
            font_weight: Some(weight),
            ..Style::default()
        };
        assert_eq!(legacy::text(&style).font_weight, Some(expected));
        let mut tree = rooted_tree();
        tree.apply(batch(vec![
            text(65536, styled(style)),
            raw(65537, "weight"),
            append(65536, 65537),
            append(0, 65536),
        ]))?;
        let paragraph = paragraph(tree.get(id(65536)).ok_or("missing paragraph")?);
        assert_eq!(
            paragraph.runs.first().ok_or("missing run")?.font.weight,
            expected
        );
    }
    Ok(())
}
