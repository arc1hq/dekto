use super::*;

#[::core::prelude::v1::test]
fn nested_utf8_runs_and_interest() -> TestResult {
    let mut surface = surface(Rc::new(|_| {}));
    for ops in fixtures::nested_utf8() {
        surface.tree.apply(batch(ops))?;
    }
    let paragraph = paragraph(
        surface
            .tree
            .get(id(65536))
            .ok_or("missing test paragraph")?,
    );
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
    let mut surface = surface(Rc::new(|_| {}));
    for ops in fixtures::span_styles() {
        surface.tree.apply(batch(ops))?;
    }
    let paragraph = paragraph(surface.tree.get(id(65536)).ok_or("paragraph missing")?);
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
    let (view, cx) = app.add_window_view(|_, _| surface(Rc::new(|_| {})));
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
        let (entity, cx) = app.add_window_view(|_, _| surface(Rc::new(|_| {})));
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
