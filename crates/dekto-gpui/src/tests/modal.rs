//! Modal layout, stacking and native input use the production surface path.
use super::{fixtures::*, *};
use crate::headless::Headless;
use dekto_core::{Finite, Layer, ModalLayer, Overlay, Patch, PropsPatch};

fn layer(open: bool) -> Layer {
    Layer::Modal(ModalLayer {
        open,
        ..ModalLayer::default()
    })
}

fn modal() -> Props {
    Props {
        view: layer(true).into(),
        ..Props::default()
    }
}

fn set_open(open: bool) -> Op {
    Op::Patch {
        id: id(65536),
        props: PropsPatch {
            view: Patch::Set(layer(open)).into(),
            ..PropsPatch::default()
        },
    }
}

fn apply(native: &mut Headless, ops: Vec<Op>) -> TestResult {
    native.handle().submit(batch(ops))?;
    native.apply_next()?;
    Ok(())
}

fn clicks(native: &mut Headless, position: (f32, f32)) -> Vec<NodeId> {
    native.take_events();
    native.press_down(position);
    native.release(position);
    native
        .take_events()
        .into_iter()
        .filter(|event| event.kind == EventKind::Press)
        .map(|event| event.node)
        .collect()
}

#[test]
fn layer_fills_root_ignores_item_geometry_and_paints_above_later_siblings() -> TestResult {
    let mut native = Headless::new()?;
    let margin = Finite::new(31.0)?;
    let red = dekto_core::Color::from([255, 0, 0, 255]);
    let mut props = modal();
    props.style = Style {
        // Point and auto edges alike are stored without effect.
        margin: Some(dekto_core::Edges::from([
            margin.into(),
            dekto_core::MarginEdge::Auto,
            margin.into(),
            dekto_core::MarginEdge::Auto,
        ])),
        min_width: Some(points(9.0)),
        max_width: Some(points(11.0)),
        background: Some(red),
        ..sized(10.0, 12.0)
    }
    .into();
    apply(
        &mut native,
        vec![
            view(65536, props),
            append(0, 65536),
            view(
                65537,
                pressable(Style {
                    background: Some(dekto_core::Color::from([0, 0, 255, 255])),
                    ..sized(640.0, 480.0)
                }),
            ),
            append(0, 65537),
        ],
    )?;
    let bounds = native.painted_bounds(id(65536)).ok_or("layer not drawn")?;
    assert_eq!(
        (bounds.x, bounds.y, bounds.width, bounds.height),
        (0.0, 0.0, 640.0, 480.0)
    );
    let colours = native.read_window(|window| {
        window
            .painted_quads()
            .into_iter()
            .filter_map(|quad| quad.background.as_solid())
            .collect::<Vec<_>>()
    });
    assert_eq!(colours.last(), Some(&crate::style::color(red)));
    assert!(clicks(&mut native, (15.0, 15.0)).is_empty());
    assert!(clicks(&mut native, (600.0, 450.0)).is_empty());
    Ok(())
}

#[test]
fn descendants_work_and_later_layer_blocks_earlier_layer() -> TestResult {
    let mut native = Headless::new()?;
    apply(
        &mut native,
        vec![
            view(65536, modal()),
            append(0, 65536),
            view(65537, pressable(sized(100.0, 100.0))),
            append(65536, 65537),
        ],
    )?;
    assert_eq!(clicks(&mut native, (10.0, 10.0)), vec![id(65537)]);
    native.move_pointer((10.0, 10.0));
    assert!(native.hovered().contains(&id(65537)));
    apply(&mut native, vec![view(65538, modal()), append(0, 65538)])?;
    assert!(clicks(&mut native, (10.0, 10.0)).is_empty());
    assert!(!native.hovered().contains(&id(65537)));
    Ok(())
}

#[test]
fn opening_clears_background_hover_and_blocks_an_existing_press_release() -> TestResult {
    let mut native = Headless::new()?;
    let mut background = pressable(sized(640.0, 480.0));
    background.hover_style = Overlay::new(Style {
        background: Some(dekto_core::Color::from([1, 2, 3, 255])),
        ..Style::default()
    });
    apply(&mut native, vec![view(65536, background), append(0, 65536)])?;
    native.move_pointer((10.0, 10.0));
    native.press_down((10.0, 10.0));
    assert!(native.hovered().contains(&id(65536)));
    apply(&mut native, vec![view(65537, modal()), append(0, 65537)])?;
    assert!(!native.hovered().contains(&id(65536)));
    native.release((10.0, 10.0));
    assert!(
        !native
            .take_events()
            .iter()
            .any(|event| event.kind == EventKind::Press)
    );
    Ok(())
}

#[test]
fn hidden_and_closed_layers_neither_paint_nor_occlude_and_dismiss_rearms() -> TestResult {
    let mut native = Headless::new()?;
    let mut hidden = modal();
    hidden.hidden = true;
    apply(
        &mut native,
        vec![
            view(65536, hidden),
            append(0, 65536),
            view(65537, pressable(sized(640.0, 480.0))),
            append(0, 65537),
        ],
    )?;
    assert!(native.painted_bounds(id(65536)).is_none());
    assert_eq!(clicks(&mut native, (10.0, 10.0)), vec![id(65537)]);
    apply(
        &mut native,
        vec![Op::Patch {
            id: id(65536),
            props: PropsPatch {
                hidden: Patch::Set(false),
                ..PropsPatch::default()
            },
        }],
    )?;
    assert!(clicks(&mut native, (10.0, 10.0)).is_empty());
    for _ in 0..2 {
        native.take_events();
        apply(&mut native, vec![set_open(false)])?;
        assert_eq!(
            native
                .take_events()
                .iter()
                .filter(|event| event.kind == EventKind::Dismiss)
                .count(),
            1
        );
        assert!(native.painted_bounds(id(65536)).is_none());
        assert_eq!(clicks(&mut native, (10.0, 10.0)), vec![id(65537)]);
        apply(&mut native, vec![])?;
        assert!(
            !native
                .take_events()
                .iter()
                .any(|event| event.kind == EventKind::Dismiss)
        );
        apply(&mut native, vec![set_open(true)])?;
        assert!(native.painted_bounds(id(65536)).is_some());
        assert!(clicks(&mut native, (10.0, 10.0)).is_empty());
    }
    Ok(())
}

#[test]
fn modal_blocks_scrollview_and_list_wheel_but_allows_its_own_scroll() -> TestResult {
    for list in [false, true] {
        let mut native = Headless::new()?;
        let shape = if list {
            crate::shapes::list(100, native.root(), 0)?
        } else {
            crate::shapes::scroll_list(100, native.root(), 0)?
        };
        for batch in shape.batches {
            native.handle().submit(batch)?;
            native.apply_next()?;
        }
        let before = native.scroll_offset(shape.viewport);
        apply(&mut native, vec![view(70000, modal()), append(0, 70000)])?;
        native.scroll_at((10.0, 10.0), 0.0, -40.0);
        assert_eq!(native.scroll_offset(shape.viewport), before);
        let mut scroll = styled(sized(200.0, 100.0));
        scroll.scroll = dekto_core::Scroll::Vertical;
        apply(
            &mut native,
            vec![
                view(70001, scroll),
                append(70000, 70001),
                view(
                    70002,
                    styled(Style {
                        shrink: Some(NonNegative::new(0.0)?),
                        ..sized(200.0, 1000.0)
                    }),
                ),
                append(70001, 70002),
            ],
        )?;
        native.scroll_at((10.0, 10.0), 0.0, -40.0);
        assert!(
            native
                .scroll_offset(id(70001))
                .is_some_and(|offset| offset.y != 0.0)
        );
        assert_eq!(native.scroll_offset(shape.viewport), before);
    }
    Ok(())
}

#[test]
fn lifecycle_events_follow_net_commits_and_show_only_after_paint() -> TestResult {
    let mut native = Headless::new()?;
    let mut closed = modal();
    closed.layer = Some(Box::new(layer(false)));
    apply(&mut native, vec![view(65536, closed), append(0, 65536)])?;
    assert!(native.take_events().is_empty());
    apply(&mut native, vec![set_open(true)])?;
    assert_eq!(
        native
            .take_events()
            .iter()
            .map(|event| &event.kind)
            .collect::<Vec<_>>(),
        vec![&EventKind::Show]
    );
    native.render_pass();
    assert!(native.take_events().is_empty());
    apply(&mut native, vec![set_open(false), set_open(true)])?;
    assert!(native.take_events().is_empty());
    // No frame is needed to produce dismiss: inspect the queue immediately after apply.
    let mut tree = rooted_tree();
    let changes = tree.apply(batch(vec![view(65536, modal()), append(0, 65536)]))?;
    let mut renderer = crate::retained::Renderer::new(&tree, id(0));
    renderer.apply(&tree, &changes);
    let changes = tree.apply(batch(vec![set_open(false)]))?;
    renderer.apply(&tree, &changes);
    assert_eq!(
        renderer.focus_events(),
        vec![Event {
            node: id(65536),
            kind: EventKind::Dismiss
        }]
    );
    Ok(())
}

#[test]
fn adding_and_removing_layer_declaration_updates_order_and_layout() -> TestResult {
    let mut native = Headless::new()?;
    apply(
        &mut native,
        vec![
            view(65536, pressable(sized(40.0, 40.0))),
            append(0, 65536),
            view(65537, pressable(sized(40.0, 40.0))),
            append(0, 65537),
        ],
    )?;
    apply(&mut native, vec![set_open(true)])?;
    assert_eq!(clicks(&mut native, (10.0, 10.0)), vec![id(65536)]);
    apply(
        &mut native,
        vec![Op::Patch {
            id: id(65536),
            props: PropsPatch {
                view: Patch::Reset.into(),
                ..PropsPatch::default()
            },
        }],
    )?;
    let bounds = native.painted_bounds(id(65536)).ok_or("view missing")?;
    assert_eq!((bounds.width, bounds.height), (40.0, 40.0));
    assert_eq!(clicks(&mut native, (10.0, 50.0)), vec![id(65537)]);
    Ok(())
}

#[test]
fn ignored_layer_percentage_sizes_do_not_clamp_descendants() -> TestResult {
    let mut native = Headless::new()?;
    let mut props = modal();
    props.style = Style {
        width: Some(Length::Percent(NonNegative::new(
            dekto_core::MAX_MAGNITUDE,
        )?)),
        basis: Some(points(8.0)),
        grow: Some(NonNegative::new(100.0)?),
        shrink: Some(NonNegative::new(100.0)?),
        ..Style::default()
    }
    .into();
    apply(
        &mut native,
        vec![
            view(65536, props),
            append(0, 65536),
            view(
                65537,
                styled(Style {
                    width: Some(Length::Percent(NonNegative::new(20_000.0)?)),
                    height: Some(points(10.0)),
                    ..Style::default()
                }),
            ),
            append(65536, 65537),
        ],
    )?;
    let layer_bounds = native.painted_bounds(id(65536)).ok_or("layer missing")?;
    let child_bounds = native.painted_bounds(id(65537)).ok_or("child missing")?;
    assert_eq!((layer_bounds.width, child_bounds.width), (640.0, 128_000.0));
    Ok(())
}

#[path = "sheet_input.rs"]
mod sheet_input;
