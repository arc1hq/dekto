use super::*;
use crate::retained::{Renderer, TruncationStats};

/// The ink of text that declares no colour in the test window's Light appearance (v51).
const LABEL: gpui::Hsla = crate::selection_colors::TextInks::LIGHT.label;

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
    assert_eq!(colors, [LABEL, gpui::red().opacity(0.5), LABEL]);
    Ok(())
}

// Underlines expose text paint colors in GPUI's headless scene; glyph colors do not.
#[::core::prelude::v1::test]
fn ancestor_opacity_multiplies_text_paint() -> TestResult {
    let _probe = probe::enable();
    let mut app = TestAppContext::single();
    let (view, cx) = app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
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
        [LABEL.opacity(0.25), LABEL.opacity(0.125)]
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
        let (entity, cx) =
            app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
        let label = dekto_core::Style {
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
                        direction: Some(dekto_core::Direction::Row),
                        justify: Some(dekto_core::Justify::SpaceBetween),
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
    use dekto_core::{Color, Opacity, Patch, PropsPatch};
    use fixtures::{append, raw, styled, text, view};

    let _probe = probe::enable();
    let mut app = TestAppContext::single();
    let (entity, cx) =
        app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    let parent_style = |alpha| -> Result<Style, Box<dyn Error>> {
        Ok(Style {
            opacity: Some(Opacity::new(alpha)?),
            ..Style::default()
        })
    };
    let span_style = |color| -> Result<Style, Box<dyn Error>> {
        Ok(Style {
            color: Some(Color::from(color).into()),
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
                LABEL.opacity(alpha * 0.5),
                gpui::red().opacity(128.0 / 255.0 * alpha * 0.25),
                LABEL,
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
    use dekto_core::{Opacity, Patch, PropsPatch};
    use fixtures::{append, raw, text};

    let _probe = probe::enable();
    let mut app = TestAppContext::single();
    let (entity, cx) =
        app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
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
            LABEL.opacity(alpha)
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
        (dekto_core::FontWeight::Normal, gpui::FontWeight::NORMAL),
        (dekto_core::FontWeight::Medium, gpui::FontWeight::MEDIUM),
        (dekto_core::FontWeight::Semibold, gpui::FontWeight::SEMIBOLD),
        (dekto_core::FontWeight::Bold, gpui::FontWeight::BOLD),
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

/// The production element measures and paints the cached native display while AX
/// continues to expose the unmodified source. Redraws must not enter shaping again.
#[::core::prelude::v1::test]
fn text_line_limits_shape_modes_resize_and_accessibility() -> TestResult {
    use dekto_core::{EllipsizeMode, NonNegative, Patch, PropsPatch};
    use fixtures::{append, raw, text};
    let source = "01234567890123456789";
    for (mode, expected) in [
        (EllipsizeMode::Tail, "012…"),
        (EllipsizeMode::Head, "…789"),
        (EllipsizeMode::Middle, "01…9"),
        (EllipsizeMode::Clip, "0123"),
    ] {
        let mut app = TestAppContext::single();
        let (entity, cx) =
            app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
        let style = |width| -> Result<Style, Box<dyn Error>> {
            Ok(Style {
                width: Some(points(width)),
                font_size: Some(NonNegative::new(20.0)?),
                line_height: Some(NonNegative::new(24.0)?),
                ..Style::default()
            })
        };
        let mut props = Props {
            style: style(50.0)?.into(),
            ..Props::default()
        };
        props.number_of_lines = std::num::NonZeroU16::new(1);
        props.ellipsize_mode = mode;
        Renderer::take_truncation_stats();
        commit(
            cx,
            &entity,
            vec![
                text(65536, props),
                raw(65537, source),
                append(65536, 65537),
                append(0, 65536),
            ],
        )?;
        let TruncationStats { shapes, fallbacks } = Renderer::take_truncation_stats();
        // The advances' cut and the probe of the next longer one (tz-6), plus the
        // ellipsis for its advance where there is one.
        assert_eq!(shapes, if mode == EllipsizeMode::Clip { 2 } else { 3 });
        assert_eq!(fallbacks, 0);
        let frame = cx
            .update(|_, cx| entity.read(cx).renderer.painted_lines(id(65536)))
            .ok_or("text frame")?;
        let content = cx
            .update(|_, cx| entity.read(cx).renderer.displayed_text(id(65536)))
            .ok_or("display text")?;
        assert_eq!(content.as_str(), expected, "{mode:?}");
        assert_eq!(frame.bounds.size.height, px(24.0));
        let ax = cx
            .update(|window, cx| {
                let surface = entity.read(cx);
                surface.renderer.accessibility_node(
                    surface.tree(cx),
                    id(65536),
                    Bounds::new(point(px(0.0), px(0.0)), window.viewport_size()),
                    window.scale_factor(),
                )
            })
            .ok_or("AX text")?;
        assert_eq!(ax.value(), Some(source));
        let before = cx.update(|_, cx| entity.read(cx).renderer.counters());
        cx.update(|window, cx| window.draw(cx).clear(cx));
        assert_eq!(
            (cx.update(|_, cx| entity.read(cx).renderer.counters()) - before).shapes,
            0
        );
        for (width, full) in [(30.0, false), (500.0, true), (50.0, false)] {
            let before = cx.update(|_, cx| entity.read(cx).renderer.counters());
            commit(
                cx,
                &entity,
                vec![Op::Patch {
                    id: id(65536),
                    props: PropsPatch {
                        style: Patch::Set(style(width)?.into()),
                        ..PropsPatch::default()
                    },
                }],
            )?;
            let frame = cx
                .update(|_, cx| entity.read(cx).renderer.painted_lines(id(65536)))
                .ok_or("resized frame")?;
            let content = cx
                .update(|_, cx| entity.read(cx).renderer.displayed_text(id(65536)))
                .ok_or("resized display text")?;
            assert_eq!(content.as_str() == source, full, "{mode:?}, {width}");
            assert_eq!(frame.bounds.size.height, px(24.0));
            let work = cx.update(|_, cx| entity.read(cx).renderer.counters()) - before;
            assert_eq!(work.shapes, 1, "{mode:?}, width {width}");
        }
    }
    Ok(())
}

#[::core::prelude::v1::test]
fn text_line_limits_wrap_spans_nested_inertness_and_selectable_fallback() -> TestResult {
    use dekto_core::{EllipsizeMode, NonNegative};
    use fixtures::{append, raw, text};
    let _probe = probe::enable();
    for (limit, selectable) in [(1, false), (1, true), (2, false)] {
        for mode in [
            EllipsizeMode::Tail,
            EllipsizeMode::Head,
            EllipsizeMode::Middle,
        ] {
            let mut app = TestAppContext::single();
            let (entity, cx) =
                app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
            let mut props = Props {
                selectable,
                style: Style {
                    width: Some(points(90.0)),
                    font_size: Some(NonNegative::new(20.0)?),
                    line_height: Some(NonNegative::new(24.0)?),
                    ..Style::default()
                }
                .into(),
                ..Props::default()
            };
            props.number_of_lines = std::num::NonZeroU16::new(limit);
            props.ellipsize_mode = mode;
            let mut span = Props {
                view: dekto_core::ViewDeclarations {
                    number_of_lines: std::num::NonZeroU16::new(1),
                    ellipsize_mode: EllipsizeMode::Clip,
                    ..dekto_core::ViewDeclarations::default()
                }
                .into(),
                ..Props::default()
            };
            span.style.color = Some(dekto_core::Color::from([255, 0, 0, 255]).into());
            span.style.font_weight = Some(dekto_core::FontWeight::Bold);
            commit(
                cx,
                &entity,
                vec![
                    text(65536, props),
                    raw(65537, "012"),
                    text(65538, span),
                    raw(65539, "345678901234567890123456789"),
                    append(65538, 65539),
                    append(65536, 65537),
                    append(65536, 65538),
                    append(0, 65536),
                ],
            )?;
            let frame = cx
                .update(|_, cx| entity.read(cx).renderer.painted_lines(id(65536)))
                .ok_or("span frame")?;
            assert_eq!(frame.bounds.size.height, px(24.0 * f32::from(limit)));
            let content = cx
                .update(|_, cx| entity.read(cx).renderer.displayed_text(id(65536)))
                .ok_or("span display text")?;
            assert!(content.contains('…'));
            if selectable || limit > 1 || mode == EllipsizeMode::Tail {
                assert!(content.starts_with("012"), "{content:?}");
                assert!(content.ends_with('…'));
            }
            assert_truncated_colors(cx, !selectable && limit == 1 && mode == EllipsizeMode::Head);
            if selectable {
                let leaf = frame.bounds;
                cx.simulate_mouse_down(
                    point(leaf.left(), leaf.top() + px(2.0)),
                    MouseButton::Left,
                    Modifiers::default(),
                );
                cx.simulate_mouse_move(
                    point(leaf.right() + px(30.0), leaf.top() + px(2.0)),
                    Some(MouseButton::Left),
                    Modifiers::default(),
                );
                let selected = cx
                    .update(|_, cx| entity.read(cx).renderer.selected_text())
                    .ok_or("selection")?;
                let visible = content.strip_suffix('…').ok_or("tail")?;
                assert_eq!(selected.1, 0..visible.len());
                cx.simulate_mouse_up(
                    point(leaf.right(), leaf.top() + px(2.0)),
                    MouseButton::Left,
                    Modifiers::default(),
                );
                assert_copy_and_select_all(cx, visible, "012345678901234567890123456789");
            }
        }
    }
    Ok(())
}

#[::core::prelude::v1::test]
fn text_line_limit_patches_remeasure_and_reset_to_full_display() -> TestResult {
    use dekto_core::{NonNegative, Patch, PropsPatch, ViewPatch};
    use fixtures::{append, raw, text};
    let mut app = TestAppContext::single();
    let (entity, cx) =
        app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    let props = Props {
        style: Style {
            width: Some(points(50.0)),
            font_size: Some(NonNegative::new(20.0)?),
            line_height: Some(NonNegative::new(24.0)?),
            ..Style::default()
        }
        .into(),
        ..Props::default()
    };
    let source = "01234567890123456789";
    commit(
        cx,
        &entity,
        vec![
            text(65536, props),
            raw(65537, source),
            append(65536, 65537),
            append(0, 65536),
        ],
    )?;
    let original = painted(cx, &entity, id(65536)).ok_or("uncapped text")?;
    for (update, height, full) in [
        (
            Patch::Set(std::num::NonZeroU16::new(1).ok_or("one line")?),
            24.0,
            false,
        ),
        (
            Patch::Set(std::num::NonZeroU16::new(2).ok_or("two lines")?),
            48.0,
            false,
        ),
        (Patch::Reset, f32::from(original.size.height), true),
    ] {
        commit(
            cx,
            &entity,
            vec![Op::Patch {
                id: id(65536),
                props: PropsPatch {
                    view: ViewPatch {
                        number_of_lines: update,
                        ..ViewPatch::default()
                    }
                    .into(),
                    ..PropsPatch::default()
                },
            }],
        )?;
        let frame = cx
            .update(|_, cx| entity.read(cx).renderer.painted_lines(id(65536)))
            .ok_or("patched text")?;
        assert_eq!(frame.bounds.size.height, px(height));
        let content = cx
            .update(|_, cx| entity.read(cx).renderer.displayed_text(id(65536)))
            .ok_or("patched display text")?;
        assert_eq!(content.as_str() == source, full);
    }
    Ok(())
}

fn assert_copy_and_select_all(cx: &mut gpui::VisualTestContext, visible: &str, source: &str) {
    cx.dispatch_action(crate::app_menu::Copy);
    let copied = cx.update(|_, cx| cx.read_from_clipboard().and_then(|item| item.text()));
    assert_eq!(copied.as_deref(), Some(visible));
    cx.dispatch_action(crate::app_menu::SelectAll);
    cx.dispatch_action(crate::app_menu::Copy);
    let copied = cx.update(|_, cx| cx.read_from_clipboard().and_then(|item| item.text()));
    assert_eq!(copied.as_deref(), Some(source));
}

fn assert_truncated_colors(cx: &mut gpui::VisualTestContext, head: bool) {
    let colors: Vec<_> = cx
        .update(|window, _| window.painted_underlines())
        .iter()
        .map(|underline| underline.color)
        .collect();
    assert!(colors.contains(&gpui::red()));
    if head {
        assert!(colors.iter().all(|color| *color == gpui::red()));
    } else {
        assert!(colors.contains(&LABEL));
    }
}

#[::core::prelude::v1::test]
fn text_line_limit_keeps_full_max_content_width() -> TestResult {
    use dekto_core::NonNegative;
    use fixtures::{append, raw, text, view};
    let mut full_width = None;
    for limit in [None, std::num::NonZeroU16::new(1)] {
        let mut app = TestAppContext::single();
        let (entity, cx) =
            app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
        let mut props = Props {
            style: Style {
                font_size: Some(NonNegative::new(20.0)?),
                line_height: Some(NonNegative::new(24.0)?),
                ..Style::default()
            }
            .into(),
            ..Props::default()
        };
        props.number_of_lines = limit;
        commit(
            cx,
            &entity,
            vec![
                view(
                    65536,
                    Props {
                        style: Style {
                            width: Some(points(90.0)),
                            direction: Some(dekto_core::Direction::Row),
                            ..Style::default()
                        }
                        .into(),
                        ..Props::default()
                    },
                ),
                text(65537, props),
                raw(65538, "0\n1234567890123456789"),
                append(65537, 65538),
                append(65536, 65537),
                append(0, 65536),
            ],
        )?;
        let leaf = painted(cx, &entity, id(65537)).ok_or("intrinsic text")?;
        // The automatic min-content floor is the full max-content width, even
        // when the widest hard line lies beyond the displayed line limit.
        assert!(leaf.size.width > px(90.0));
        if let Some(expected) = full_width {
            assert_eq!(leaf.size.width, expected);
        } else {
            full_width = Some(leaf.size.width);
        }
        assert_eq!(
            leaf.size.height,
            px(if limit.is_some() { 24.0 } else { 48.0 })
        );
    }
    Ok(())
}

/// Width sweeps exercise the production memo, mixed fonts and Unicode against
/// the old shaping search, while counting real native shaping calls separately.
#[::core::prelude::v1::test]
fn text_truncation_fast_path_matches_search_and_bounds_shapes() -> TestResult {
    use dekto_core::{EllipsizeMode, NonNegative, Patch, PropsPatch};
    use fixtures::{append, raw, text};
    for source in [
        "0123456789012345678901234567890123456789",
        "ae\u{301}👨‍👩‍👧🇯🇵\r\nxyz01234567890123456789",
        "office affine AVATAR Toffee 01234567890123456789",
    ] {
        for mode in [
            EllipsizeMode::Tail,
            EllipsizeMode::Head,
            EllipsizeMode::Middle,
            EllipsizeMode::Clip,
        ] {
            let mut app = TestAppContext::single();
            let (entity, cx) =
                app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
            let style = |width| -> Result<Style, Box<dyn Error>> {
                Ok(Style {
                    width: Some(points(width)),
                    font_size: Some(NonNegative::new(20.0)?),
                    ..Style::default()
                })
            };
            let mut props = Props {
                style: style(20.0)?.into(),
                ..Props::default()
            };
            props.number_of_lines = std::num::NonZeroU16::new(1);
            props.ellipsize_mode = mode;
            let mut span = Props::default();
            span.style.font_weight = Some(dekto_core::FontWeight::Semibold);
            span.style.color = Some(dekto_core::Color::from([255, 0, 0, 255]).into());
            Renderer::take_truncation_stats();
            commit(
                cx,
                &entity,
                vec![
                    text(65536, props),
                    raw(65537, source),
                    text(65538, span),
                    raw(65539, "012"),
                    append(65538, 65539),
                    append(65536, 65538),
                    append(65536, 65537),
                    append(0, 65536),
                ],
            )?;
            let mut fast_total = 0;
            let mut old_total = 0;
            let mut fallback_total = 0;
            Renderer::take_truncation_stats();
            for step in 0_u8..20 {
                let width = 21.0 + f32::from(step) * 4.0;
                commit(
                    cx,
                    &entity,
                    vec![Op::Patch {
                        id: id(65536),
                        props: PropsPatch {
                            style: Patch::Set(style(f64::from(width))?.into()),
                            ..PropsPatch::default()
                        },
                    }],
                )?;
                let TruncationStats { shapes, fallbacks } = Renderer::take_truncation_stats();
                // The advances' cut, the probe of the next longer one (tz-6), which this
                // font's unkerned glyphs never fit, and an ellipsis on a font's first use.
                assert!(shapes <= 3, "{mode:?}, {source:?}, {width}: {shapes}");
                fast_total += shapes;
                fallback_total += fallbacks;
                cx.update(|window, cx| {
                    entity.read(cx).renderer.assert_truncation_oracle(
                        id(65536),
                        px(width),
                        window.text_system(),
                    )
                })
                .ok_or("truncated display")?;
                old_total += Renderer::take_truncation_stats().shapes + 2; // TX-1 also shaped source and final display.
                cx.update(|window, cx| window.draw(cx).clear(cx));
                assert_eq!(
                    Renderer::take_truncation_stats(),
                    TruncationStats::default()
                );
            }
            assert_eq!(fallback_total, 0);
            eprintln!(
                "TX2 {mode:?} {source:?}: 20 widths TX1={old_total} TX2={fast_total}, fallbacks={fallback_total}"
            );
        }
    }
    Ok(())
}

#[::core::prelude::v1::test]
fn text_truncation_fast_path_fallback_is_counted() -> TestResult {
    use fixtures::{append, raw, text};
    let mut app = TestAppContext::single();
    let (entity, cx) =
        app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    let mut props = Props {
        style: Style {
            width: Some(points(40.0)),
            ..Style::default()
        }
        .into(),
        ..Props::default()
    };
    props.number_of_lines = std::num::NonZeroU16::new(1);
    Renderer::take_truncation_stats();
    Renderer::force_truncation_fallback(true);
    let result = commit(
        cx,
        &entity,
        vec![
            text(65536, props),
            raw(65537, "012345678901234567890123456789"),
            append(65536, 65537),
            append(0, 65536),
        ],
    );
    Renderer::force_truncation_fallback(false);
    result?;
    let TruncationStats { shapes, fallbacks } = Renderer::take_truncation_stats();
    assert_eq!(fallbacks, 1);
    assert!(shapes > 2);
    cx.update(|window, cx| {
        entity
            .read(cx)
            .renderer
            .assert_truncation_oracle(id(65536), px(40.0), window.text_system())
    })
    .ok_or("fallback display")?;
    Ok(())
}

/// Truncation state is one box that exists exactly while `number_of_lines` is set, so
/// paragraphs without a cap never allocate it, not even when a width change reshapes
/// them, and a capped paragraph allocates it once across width changes.
#[::core::prelude::v1::test]
fn text_without_line_limit_allocates_no_truncation_state() -> TestResult {
    use dekto_core::{NonNegative, Patch, PropsPatch, ViewPatch};
    use fixtures::{append, raw, text};
    let mut app = TestAppContext::single();
    let (entity, cx) =
        app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    let style = |width| -> Result<Style, Box<dyn Error>> {
        Ok(Style {
            width: Some(points(width)),
            font_size: Some(NonNegative::new(20.0)?),
            line_height: Some(NonNegative::new(24.0)?),
            ..Style::default()
        })
    };
    let resize = |width| -> Result<Op, Box<dyn Error>> {
        Ok(Op::Patch {
            id: id(65536),
            props: PropsPatch {
                style: Patch::Set(style(width)?.into()),
                ..PropsPatch::default()
            },
        })
    };
    let state = |cx: &mut gpui::VisualTestContext| {
        cx.update(|_, cx| entity.read(cx).renderer.has_truncation_state(id(65536)))
            .ok_or("paragraph state")
    };
    let shapes = |cx: &mut gpui::VisualTestContext| {
        cx.update(|_, cx| entity.read(cx).renderer.counters().shapes)
    };
    Renderer::take_truncation_allocations();
    commit(
        cx,
        &entity,
        vec![
            text(
                65536,
                Props {
                    style: style(400.0)?.into(),
                    ..Props::default()
                },
            ),
            raw(65537, "0123456789 0123456789 0123456789"),
            append(65536, 65537),
            append(0, 65536),
        ],
    )?;
    let before = shapes(cx);
    commit(cx, &entity, vec![resize(60.0)?])?;
    assert!(shapes(cx) > before, "the narrower width reshapes");
    let wrapped = painted(cx, &entity, id(65536)).ok_or("wrapped text")?;
    assert!(wrapped.size.height > px(24.0), "the narrower width wraps");
    assert!(!state(cx)?);
    assert_eq!(Renderer::take_truncation_allocations(), 0);

    let cap = |limit| Op::Patch {
        id: id(65536),
        props: PropsPatch {
            view: ViewPatch {
                number_of_lines: limit,
                ..ViewPatch::default()
            }
            .into(),
            ..PropsPatch::default()
        },
    };
    commit(
        cx,
        &entity,
        vec![cap(Patch::Set(
            std::num::NonZeroU16::new(2).ok_or("two lines")?,
        ))],
    )?;
    assert!(state(cx)?);
    commit(cx, &entity, vec![resize(50.0)?])?;
    commit(cx, &entity, vec![resize(400.0)?])?;
    assert_eq!(Renderer::take_truncation_allocations(), 1);
    commit(cx, &entity, vec![cap(Patch::Reset)])?;
    assert!(!state(cx)?);
    commit(cx, &entity, vec![resize(60.0)?])?;
    assert_eq!(Renderer::take_truncation_allocations(), 0);
    Ok(())
}
