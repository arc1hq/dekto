//! Popover placement and invalidation through the production surface.
use crate::headless::Headless;
use crate::tests::{
    OpenActive,
    fixtures::{append, view},
    id, points,
};
use dekto_core::{
    Batch, EventKind, Finite, Kind, Layer, Length, NonNegative, Op, Patch, PopoverAlign,
    PopoverAnchor, PopoverInitialFocus, PopoverLayer, PopoverNavigation, PopoverSide, Props,
    PropsPatch, Style,
};
use gpui::{Bounds, point, px, size};

type TestResult = Result<(), Box<dyn std::error::Error>>;

fn sized(width: f64, height: f64) -> Style {
    Style {
        width: Some(points(width)),
        height: Some(points(height)),
        ..Style::default()
    }
}

fn declaration(anchor: PopoverAnchor) -> PopoverLayer {
    PopoverLayer {
        anchor,
        side: PopoverSide::Bottom,
        align: PopoverAlign::Start,
        offset: NonNegative::ZERO,
        match_width: false,
        navigation: PopoverNavigation::Tab,
        initial_focus: PopoverInitialFocus::First,
    }
}

fn apply(native: &mut Headless, ops: Vec<Op>) -> TestResult {
    native.handle().submit(Batch {
        version: dekto_core::PROTOCOL_VERSION,
        ops,
    })?;
    native.apply_next()?;
    Ok(())
}

fn menu(declaration: PopoverLayer) -> Props {
    Props {
        view: Layer::Popover(declaration).into(),
        style: sized(100.0, 80.0).into(),
        ..Props::default()
    }
}

fn rect(x: f32, y: f32, width: f32, height: f32) -> Bounds<gpui::Pixels> {
    Bounds {
        origin: point(px(x), px(y)),
        size: size(px(width), px(height)),
    }
}

fn pointer_background() -> Props {
    Props {
        press: true,
        focusable: true.into(),
        style: sized(640.0, 480.0).into(),
        hover_style: Style {
            cursor: Some(dekto_core::Cursor::Pointer),
            ..Style::default()
        }
        .into(),
        pressed_style: Style {
            background: Some(dekto_core::Color::from([255, 0, 0, 255]).into()),
            ..Style::default()
        }
        .into(),
        ..Props::default()
    }
}

fn navigation_ops(navigation: PopoverNavigation) -> Vec<Op> {
    let mut config = declaration(PopoverAnchor::Point(
        [Finite::new(0.0).unwrap_or_else(|error| unreachable!("fixture point: {error}")); 2],
    ));
    config.navigation = navigation;
    if navigation == PopoverNavigation::None {
        config.initial_focus = dekto_core::PopoverInitialFocus::Checked;
    }
    let mut layer = menu(config);
    layer.focusable = true.into();
    let mut ops = vec![view(70000, layer), append(0, 70000)];
    for index in 1..=4 {
        ops.extend([
            view(
                70000 + index,
                Props {
                    focusable: (index != 2).into(),
                    hidden: index == 3,
                    press: true,
                    focus_style: Style {
                        background: Some(dekto_core::Color::from([0, 180, 0, 255]).into()),
                        ..Style::default()
                    }
                    .into(),
                    style: sized(100.0, 20.0).into(),
                    ..Props::default()
                },
            ),
            append(70000, 70000 + index),
        ]);
    }
    ops.extend([
        view(
            70005,
            Props {
                focusable: true.into(),
                ..Props::default()
            },
        ),
        append(70003, 70005),
    ]);
    ops
}

fn type_ahead_fixture(
    navigation: PopoverNavigation,
) -> Result<
    (
        dekto_core::Tree,
        super::super::Renderer,
        gpui::TestAppContext,
    ),
    Box<dyn std::error::Error>,
> {
    let mut tree = dekto_core::Tree::default();
    tree.add_root(id(0))?;
    let mut renderer = super::super::Renderer::new(&tree, id(0));
    let app = gpui::TestAppContext::single();
    app.update(|cx| renderer.prepare_modal_commit(cx));
    let mut ops = navigation_ops(navigation);
    for (node, label) in [
        (70001, "Save"),
        (70002, "Secret"),
        (70003, "Sales"),
        (70004, "Save as"),
    ] {
        ops.push(Op::Patch {
            id: id(node),
            props: PropsPatch {
                accessibility: Some(Box::new(Patch::Set(dekto_core::Accessibility {
                    label: dekto_core::AccessibilityText::new(label.to_owned())?,
                    ..dekto_core::Accessibility::default()
                }))),
                ..PropsPatch::default()
            },
        });
    }
    let changes = tree.apply(Batch {
        version: dekto_core::PROTOCOL_VERSION,
        ops,
    })?;
    renderer.apply(&tree, &changes);
    Ok((tree, renderer, app))
}

#[path = "popover/menu_regressions.rs"]
mod menu_regressions;

#[path = "popover/placement.rs"]
mod placement;

#[path = "popover/blocking.rs"]
mod blocking;

#[path = "popover/menu.rs"]
mod menu;

#[path = "popover/layers.rs"]
mod layers;

#[path = "popover/passive.rs"]
mod passive;
