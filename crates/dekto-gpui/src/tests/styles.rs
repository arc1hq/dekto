use super::{
    fixtures::{append, view},
    *,
};
use dekto_core::{Patch, PropsPatch, TransitionDuration, TransitionEasing};

#[::core::prelude::v1::test]
fn style_defaults_and_families() -> TestResult {
    let style = legacy::layout(&Style::default(), true);
    assert_eq!(style.flex_direction, Some(FlexDirection::Column));
    assert_eq!(style.align_items, Some(AlignItems::Stretch));
    assert_eq!(style.flex_shrink, Some(1.0));
    let number = NonNegative::new(12.0)?;
    let input = Style {
        direction: Some(dekto_core::Direction::Row),
        justify: Some(dekto_core::Justify::SpaceEvenly),
        align: Some(dekto_core::Align::End),
        flex_wrap: Some(dekto_core::FlexWrap::Wrap),
        align_content: Some(dekto_core::AlignContent::SpaceAround),
        align_self: Some(dekto_core::AlignSelf::Center),
        aspect_ratio: Some(dekto_core::AspectRatio::new(1.5)?),
        gap: Some(number),
        row_gap: Some(NonNegative::new(5.0)?),
        column_gap: None,
        padding: Some([number; 4].into()),
        margin: Some(super::support::margins([dekto_core::Finite::new(-2.0)?; 4])),
        width: Some(points(20.0)),
        height: Some(points(30.0)),
        min_width: Some(points(1.0)),
        min_height: Some(points(2.0)),
        max_width: Some(points(40.0)),
        max_height: Some(points(50.0)),
        grow: Some(number),
        shrink: Some(number),
        basis: Some(points(12.0)),
        background: Some([1, 2, 3, 255].into()),
        border_width: Some(dekto_core::Edges::all(number)),
        border_radius: Some(dekto_core::Corners::all(number)),
        border_color: Some([4, 5, 6, 255].into()),
        border_style: Some(dekto_core::BorderStyle::Dashed),
        opacity: Some(dekto_core::Opacity::new(0.5)?),
        color: Some([7, 8, 9, 255].into()),
        font_size: Some(number),
        font_weight: Some(dekto_core::FontWeight::Bold),
        font_family: Some(dekto_core::FontFamily::Monospace),
        font_style: Some(dekto_core::FontStyle::Italic),
        font_numeric_spacing: Some(dekto_core::FontNumericSpacing::Tabular),
        line_height: Some(number),
        text_align: Some(dekto_core::TextAlign::End),
        text_decoration_line: Some(dekto_core::TextDecorationLine::Underline),
        text_decoration_color: Some([1, 2, 3, 255].into()),
        overflow: None,
        cursor: None,
        shadow: None,
        transition_duration: None,
        transition_easing: None,
        position: None,
        inset: None,
    };
    let mapped = legacy::layout(&input, true);
    assert_eq!(mapped.flex_direction, Some(FlexDirection::Row));
    assert_eq!(mapped.flex_wrap, Some(gpui::FlexWrap::Wrap));
    assert_eq!(mapped.align_content, Some(gpui::AlignContent::SpaceAround));
    assert_eq!(mapped.align_self, Some(AlignItems::Center));
    assert_eq!(mapped.aspect_ratio, Some(1.5));
    assert_eq!(mapped.justify_content, Some(JustifyContent::SpaceEvenly));
    assert_eq!(mapped.align_items, Some(AlignItems::FlexEnd));
    // The row gap is the vertical one; the column gap falls back to `gap`.
    assert_eq!(mapped.gap.width, Some(px(12.0).into()));
    assert_eq!(mapped.gap.height, Some(px(5.0).into()));
    assert_eq!(mapped.padding.left, Some(px(12.0).into()));
    assert_eq!(mapped.margin.top, Some(px(-2.0).into()));
    assert_eq!(mapped.size.width, Some(px(20.0).into()));
    assert_eq!(mapped.min_size.height, Some(px(2.0).into()));
    assert_eq!(mapped.max_size.width, Some(px(40.0).into()));
    assert_eq!(mapped.flex_grow, Some(12.0));
    assert_eq!(mapped.flex_basis, Some(px(12.0).into()));
    assert_eq!(mapped.border_widths.left, Some(px(12.0).into()));
    assert_eq!(mapped.corner_radii.top_left, Some(px(12.0).into()));
    assert!(mapped.background.is_some());
    assert_eq!(
        mapped.border_color,
        Some(style::color([4, 5, 6, 255].into()))
    );
    assert_eq!(mapped.opacity, Some(0.5));
    let text = legacy::text(&input);
    assert_eq!(text.color, Some(style::color([7, 8, 9, 255].into())));
    assert_eq!(text.font_size, Some(px(12.0).into()));
    assert_eq!(text.font_weight, Some(gpui::FontWeight::BOLD));
    assert_eq!(text.font_style, Some(gpui::FontStyle::Italic));
    assert_eq!(
        text.font_features
            .as_ref()
            .map(gpui::FontFeatures::tag_value_list),
        Some([("tnum".to_owned(), 1)].as_slice())
    );
    assert_eq!(text.line_height, Some(px(12.0).into()));
    assert_eq!(text.text_align, Some(gpui::TextAlign::Right));
    assert!(style::number(dekto_core::MAX_MAGNITUDE).is_finite());
    Ok(())
}

#[::core::prelude::v1::test]
fn extreme_numeric_styles_draw_finitely() -> TestResult {
    for font in [0.0, dekto_core::MAX_MAGNITUDE] {
        for negative in [false, true] {
            let mut app = TestAppContext::single();
            let (view, cx) =
                app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
            mount(cx, &view, fixtures::extreme(font, negative))?;
            let bounds = painted(cx, &view, id(65537)).ok_or("missing bounds")?;
            assert!(f32::from(bounds.size.width).is_finite());
            assert!(f32::from(bounds.size.height).is_finite());
            assert!(f32::from(bounds.origin.x).is_finite());
            assert!(f32::from(bounds.origin.y).is_finite());
        }
    }
    assert_eq!(
        style::number(dekto_core::MAX_MAGNITUDE).to_bits(),
        16_777_216.0_f32.to_bits()
    );
    assert_eq!(
        style::number(-dekto_core::MAX_MAGNITUDE).to_bits(),
        (-16_777_216.0_f32).to_bits()
    );
    Ok(())
}

#[::core::prelude::v1::test]
fn extreme_percent_chain_at_depth_limit_stays_finite() -> TestResult {
    std::thread::Builder::new()
        .stack_size(REQUIRED_STACK_BYTES)
        .spawn(|| assert!(extreme_percent_chain().is_ok()))?
        .join()
        .map_err(|_| "layout panicked")?;
    Ok(())
}

fn extreme_percent_chain() -> TestResult {
    let mut app = TestAppContext::single();
    let (view, cx) = app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    mount(cx, &view, fixtures::percent_chain())?;
    let bounds = painted(cx, &view, id(65791)).ok_or("missing deepest view")?;
    assert!(f32::from(bounds.size.width).is_finite());
    assert!(f32::from(bounds.size.height).is_finite());
    assert!(f32::from(bounds.origin.x).is_finite());
    assert!(f32::from(bounds.origin.y).is_finite());
    Ok(())
}

#[::core::prelude::v1::test]
fn ordinary_large_geometry_and_percentages_are_preserved() -> TestResult {
    let input = Style {
        width: Some(Length::Percent(NonNegative::new(300.0)?)),
        height: Some(points(20_000.0)),
        ..Default::default()
    };
    let (bounded, growth) = style::bounded_percentages(&input, 1.0);
    assert_eq!(bounded, input);
    assert_eq!(growth.to_bits(), 3.0_f64.to_bits());
    let layout = legacy::layout(&bounded, true);
    assert_eq!(layout.size.width, Some(gpui::relative(3.0).into()));
    assert_eq!(layout.size.height, Some(px(20_000.0).into()));
    Ok(())
}

#[::core::prelude::v1::test]
fn transition_only_style_patches_do_no_layout_work() -> TestResult {
    let mut app = TestAppContext::single();
    let (entity, cx) =
        app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    commit(
        cx,
        &entity,
        vec![view(65536, Props::default()), append(0, 65536)],
    )?;
    let counters =
        |cx: &mut gpui::VisualTestContext| cx.update(|_, cx| entity.read(cx).renderer.counters());
    let transition = Style {
        transition_duration: Some(TransitionDuration::new(150.0)?),
        transition_easing: Some(TransitionEasing::EaseOut),
        ..Style::default()
    };
    assert_eq!(
        crate::overlay::reach(&transition),
        crate::overlay::Reach::default()
    );
    for (index, props) in [
        PropsPatch {
            style: Patch::Set(transition.clone().into()),
            ..PropsPatch::default()
        },
        PropsPatch {
            hover_style: Patch::Set(transition.clone().into()),
            ..PropsPatch::default()
        },
        PropsPatch {
            focus_style: Patch::Set(transition.clone().into()),
            ..PropsPatch::default()
        },
        PropsPatch {
            pressed_style: Patch::Set(transition.into()),
            ..PropsPatch::default()
        },
    ]
    .into_iter()
    .enumerate()
    {
        let before = counters(cx);
        commit(
            cx,
            &entity,
            vec![Op::Patch {
                id: id(65536),
                props,
            }],
        )?;
        let work = counters(cx) - before;
        assert_eq!(
            (
                work.layout_writes,
                work.measures,
                work.shapes,
                work.paragraphs
            ),
            (0, 0, 0, 0),
            "patch {index}: {work:?}"
        );
    }
    Ok(())
}

#[::core::prelude::v1::test]
fn the_element_renderer_draws_a_shadow_as_a_box_shadow_unless_it_is_transparent() -> TestResult {
    let shadow = dekto_core::Shadow {
        color: [0, 0, 0, 77].into(),
        offset_x: dekto_core::ShadowOffset::new(-2.0)?,
        offset_y: dekto_core::ShadowOffset::new(3.0)?,
        blur: dekto_core::ShadowBlur::new(6.0)?,
    };
    let shadowed = Style {
        shadow: Some(shadow),
        ..Style::default()
    };
    assert_eq!(
        legacy::layout(&shadowed, true).box_shadow,
        Some(vec![gpui::BoxShadow {
            color: crate::style::color([0, 0, 0, 77].into()),
            offset: gpui::point(px(-2.0), px(3.0)),
            blur_radius: px(6.0),
            spread_radius: px(0.0),
            inset: false,
        }])
    );
    // A transparent shadow draws nothing in either renderer.
    let transparent = Style {
        shadow: Some(dekto_core::Shadow {
            color: [0, 0, 0, 0].into(),
            ..shadow
        }),
        ..Style::default()
    };
    assert_eq!(
        legacy::layout(&transparent, true).box_shadow,
        Some(Vec::new())
    );
    assert_eq!(
        legacy::layout(&Style::default(), true).box_shadow,
        Some(Vec::new())
    );
    Ok(())
}
