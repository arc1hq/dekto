//! The drag preview: it follows the pointer above modals and popovers, multiplies
//! ancestor opacity, records no regions, keeps an off-window source realised and draws
//! input text at its offset.
use super::*;
use crate::tests::secure_input::BULLET;

/// The placeholder a source without layout previews as: the selection fill at 0.75.
fn placeholder_fill() -> Hsla {
    gpui::hsla(0.58, 0.9, 0.55, 0.35).opacity(0.75)
}

/// Every quad of the latest frame with its solid fill and scene draw order.
fn ordered_quads(window: &mut Window) -> Vec<(Bounds<Pixels>, Option<Hsla>, u32)> {
    window.cx.update(|window, _| {
        let scale = window.scale_factor();
        window
            .painted_quads()
            .into_iter()
            .map(|quad| {
                let logical = |value: gpui::ScaledPixels| px(value.0 / scale);
                (
                    Bounds {
                        origin: point(logical(quad.bounds.origin.x), logical(quad.bounds.origin.y)),
                        size: size(
                            logical(quad.bounds.size.width),
                            logical(quad.bounds.size.height),
                        ),
                    },
                    quad.background.as_solid(),
                    quad.order,
                )
            })
            .collect()
    })
}

const COVER_FILL: Color = Color {
    r: 200,
    g: 40,
    b: 40,
    a: 255,
};

/// `page` with every root child moved into `parent`, which `layer` creates (after the
/// page and a cover, since identities are created in increasing order), then a filled
/// 200 × 100 cover after them in `parent`, below the list.
fn page_in(parent: u64, layer: Vec<Op>, cover: bool) -> Result<Vec<Op>, Box<dyn Error>> {
    let mut ops = Vec::new();
    let mut moved = Vec::new();
    for op in page(config(false, fixed(20.0)?), 5, false, &Style::default())? {
        match op {
            Op::Append {
                parent: root,
                child,
            } if root == id(0) => moved.push(Op::Append {
                parent: id(parent),
                child,
            }),
            op => ops.push(op),
        }
    }
    if cover {
        ops.push(view(
            COVER,
            Props {
                style: Style {
                    background: Some(COVER_FILL.into()),
                    ..sized(200.0, 100.0)
                }
                .into(),
                ..Props::default()
            },
        ));
    }
    ops.extend(layer);
    ops.extend(moved);
    if cover {
        ops.push(append(parent, COVER));
    }
    Ok(ops)
}

/// Grabs row 1 ten points into it, drags it over the cover's centre and checks the
/// preview: the row's box moved by the pointer's travel, at 0.75 opacity, drawn after
/// every quad it overlaps (the cover included), then gone after the drop.
fn preview_above_cover(mut window: Window) -> TestResult {
    let source =
        painted(&mut window.base.cx, &window.base.entity, id(row(1))).ok_or("row not painted")?;
    let cover =
        painted(&mut window.base.cx, &window.base.entity, id(COVER)).ok_or("cover not painted")?;
    let start = window.list(30.0)?;
    window.press(start);
    window.drag(start + point(px(0.0), px(4.0)));
    let end = cover.origin + point(px(60.0), px(50.0));
    window.drag(end);
    assert_eq!(window.probe().map(|probe| probe.dragging), Some(true));
    let expected = Bounds {
        origin: source.origin + (end - start),
        size: source.size,
    };
    let quads = ordered_quads(&mut window);
    let preview: Vec<_> = quads
        .iter()
        .filter(|(_, fill, _)| *fill == Some(preview_fill()))
        .collect();
    assert_eq!(preview.len(), 1, "{quads:?}");
    let &&(bounds, _, order) = preview.first().ok_or("no preview")?;
    assert_eq!(bounds, expected);
    let cover_fill = crate::style::color(COVER_FILL);
    let under = quads
        .iter()
        .find(|(_, fill, _)| *fill == Some(cover_fill))
        .ok_or("cover not drawn")?;
    assert!(under.0.intersects(&bounds));
    for (other, _, other_order) in &quads {
        if *other_order != order && other.intersects(&bounds) {
            assert!(
                *other_order < order,
                "{other:?} at {other_order} over the preview"
            );
        }
    }
    window.release(end);
    assert!(!previews(&window.quads()), "the drop ends the preview");
    Ok(())
}

#[test]
fn the_preview_follows_the_pointer_above_a_modal() -> TestResult {
    let ops = page_in(
        MODAL,
        vec![
            view(
                MODAL,
                Props {
                    view: Layer::Modal(ModalLayer::default()).into(),
                    ..Props::default()
                },
            ),
            append(0, MODAL),
        ],
        true,
    )?;
    preview_above_cover(Window::open(ops)?)
}

#[test]
fn the_preview_follows_the_pointer_above_a_popover() -> TestResult {
    let ops = page_in(
        POPOVER,
        vec![
            view(ANCHOR, styled(sized(20.0, 20.0))),
            append(0, ANCHOR),
            view(
                POPOVER,
                Props {
                    view: Layer::Popover(PopoverLayer {
                        anchor: PopoverAnchor::Node(id(ANCHOR)),
                        side: PopoverSide::Bottom,
                        align: PopoverAlign::Start,
                        offset: NonNegative::ZERO,
                        match_width: false,
                        navigation: PopoverNavigation::Tab,
                        initial_focus: PopoverInitialFocus::First,
                    })
                    .into(),
                    ..Props::default()
                },
            ),
            append(0, POPOVER),
        ],
        true,
    )?;
    preview_above_cover(Window::open(ops)?)
}

#[test]
fn the_preview_multiplies_ancestor_opacity() -> TestResult {
    let ops = page_in(
        WRAP,
        vec![
            view(
                WRAP,
                Props {
                    style: Style {
                        opacity: Some(dekto_core::Opacity::new(0.5)?),
                        ..Style::default()
                    }
                    .into(),
                    ..Props::default()
                },
            ),
            append(0, WRAP),
        ],
        false,
    )?;
    let mut window = Window::open(ops)?;
    let source =
        painted(&mut window.base.cx, &window.base.entity, id(row(1))).ok_or("row not painted")?;
    let start = window.list(30.0)?;
    window.press(start);
    window.drag(start + point(px(0.0), px(4.0)));
    let end = window.list(150.0)?;
    window.drag(end);
    let fill = crate::style::color(FILL);
    let quads = window.quads();
    let preview = quads
        .iter()
        .find(|(bounds, _)| bounds.origin == source.origin + (end - start))
        .ok_or("no preview")?;
    // 0.75 of the row's accumulated opacity: its own 1 under the wrapper's 0.5.
    assert_eq!(preview.1, Some(fill.opacity(0.375)));
    window.release(end);
    Ok(())
}

#[test]
fn the_preview_records_no_regions() -> TestResult {
    let mut window = Window::fixed(5, true)?;
    let regions = window.read(|surface| surface.renderer.hit_regions());
    let start = window.list(30.0)?;
    window.press(start);
    window.drag(start + point(px(0.0), px(4.0)));
    // The preview covers row 3 under the pointer.
    let end = window.list(70.0)?;
    window.drag(end);
    assert!(previews(&window.quads()));
    assert_eq!(
        window.read(|surface| surface.renderer.hit_regions()),
        regions
    );
    // Hover resolves to the row under the preview, not to the preview's copy.
    let hovered = window.read(|surface| surface.renderer.hovered());
    assert_eq!(hovered.last(), Some(&id(row(3))), "{hovered:?}");
    assert!(!hovered.contains(&id(row(1))), "{hovered:?}");
    window.release(end);
    Ok(())
}

/// A 200 × 100 list of `rows` 20-point rows, row 1 grabbed and dragged 4 points, then
/// the list wheeled 400 points down under the still pointer.
fn dragged_out_of_window(
    list: ListConfig,
    rows: u32,
    mounted: Option<u32>,
) -> Result<Dragged, Box<dyn Error>> {
    let style = Style {
        height: Some(points(20.0)),
        ..Style::default()
    };
    let mut ops = page(list, mounted.unwrap_or(rows), false, &style)?;
    if let Some(mounted) = mounted {
        ops.push(declaration(rows, mounted, true)?);
    }
    let mut window = Window::open(ops)?;
    let source =
        painted(&mut window.base.cx, &window.base.entity, id(row(1))).ok_or("row not painted")?;
    let start = window.list(30.0)?;
    window.press(start);
    let end = start + point(px(0.0), px(4.0));
    window.drag(end);
    wheel(&mut window, end, 400.0);
    assert_eq!(window.probe().map(|probe| probe.dragging), Some(true));
    let expected = Bounds {
        origin: source.origin + (end - start),
        size: source.size,
    };
    Ok(Dragged {
        window,
        end,
        expected,
    })
}

/// A drag `dragged_out_of_window` left running.
struct Dragged {
    window: Window,
    /// Where the pointer is held.
    end: Point<Pixels>,
    /// The source's painted box moved by the pointer's travel: where its preview goes.
    expected: Bounds<Pixels>,
}

#[test]
fn a_source_outside_the_layout_window_stays_realized_until_the_drag_ends() -> TestResult {
    for end_drag in ["drop", "escape"] {
        let Dragged {
            mut window,
            end,
            expected,
        } = dragged_out_of_window(config(false, fixed(20.0)?), 50, None)?;
        let realized = window.read(|surface| surface.renderer.list_window(id(LIST)));
        assert!(
            !realized.contains(&id(row(0))),
            "the window moved: {realized:?}"
        );
        assert!(realized.contains(&id(row(1))), "{end_drag}: {realized:?}");
        let quads = window.quads();
        assert!(
            quads
                .iter()
                .any(|quad| *quad == (expected, Some(preview_fill()))),
            "{end_drag}: {quads:?}"
        );
        match end_drag {
            "drop" => window.release(end),
            _ => window.key("escape", true),
        }
        assert_eq!(window.probe(), None);
        let realized = window.read(|surface| surface.renderer.list_window(id(LIST)));
        assert!(!realized.contains(&id(row(1))), "{end_drag}: {realized:?}");
        assert!(!previews(&window.quads()));
        if end_drag == "escape" {
            window.release(end);
        }
    }
    Ok(())
}

#[test]
fn an_estimated_source_outside_the_window_stays_realized_until_the_drag_ends() -> TestResult {
    let estimated = ListExtent::Estimated(EstimatedItemExtent::new(20.0)?);
    for (name, list, mounted) in [
        ("estimated", config(false, estimated), None),
        ("windowed", config(true, estimated), Some(64)),
    ] {
        for end_drag in ["drop", "escape"] {
            let Dragged {
                mut window,
                end,
                expected,
            } = dragged_out_of_window(list.clone(), 200, mounted)?;
            let realized = window.read(|surface| surface.renderer.list_window(id(LIST)));
            assert!(
                !realized.contains(&id(row(0))),
                "{name}: the window moved: {realized:?}"
            );
            assert!(
                realized.contains(&id(row(1))),
                "{name} {end_drag}: {realized:?}"
            );
            // The full preview of the measured row, not a placeholder.
            let quads = window.quads();
            assert!(
                quads
                    .iter()
                    .any(|quad| *quad == (expected, Some(preview_fill()))),
                "{name} {end_drag}: {quads:?}"
            );
            assert!(
                !quads
                    .iter()
                    .any(|(_, fill)| *fill == Some(placeholder_fill())),
                "{name} {end_drag}"
            );
            match end_drag {
                "drop" => window.release(end),
                _ => window.key("escape", true),
            }
            assert_eq!(window.probe(), None);
            let realized = window.read(|surface| surface.renderer.list_window(id(LIST)));
            assert!(
                !realized.contains(&id(row(1))),
                "{name} {end_drag}: released after the drag: {realized:?}"
            );
            assert!(!previews(&window.quads()), "{name} {end_drag}");
            if end_drag == "escape" {
                window.release(end);
            }
        }
    }
    Ok(())
}

#[test]
fn a_source_without_layout_previews_as_a_placeholder() -> TestResult {
    let estimated = ListExtent::Estimated(EstimatedItemExtent::new(20.0)?);
    for (name, list, mounted) in [
        ("estimated", config(false, estimated), None),
        ("windowed", config(true, estimated), Some(64)),
    ] {
        let Dragged {
            mut window,
            end,
            expected,
        } = dragged_out_of_window(list, 200, mounted)?;
        // A restyle outside the window takes the source's measurement and layout; it
        // is not remeasured there, so it has no layout to preview.
        window.commit(vec![patch(
            row(1),
            PropsPatch {
                style: Patch::Set(
                    Style {
                        background: Some(FILL.into()),
                        height: Some(points(30.0)),
                        ..Style::default()
                    }
                    .into(),
                ),
                ..PropsPatch::default()
            },
        )])?;
        assert_eq!(window.probe().map(|probe| probe.dragging), Some(true));
        let realized = window.read(|surface| surface.renderer.list_window(id(LIST)));
        assert!(!realized.contains(&id(row(1))), "{name}: {realized:?}");
        let quads = window.quads();
        assert!(
            quads
                .iter()
                .any(|quad| *quad == (expected, Some(placeholder_fill()))),
            "{name}: {quads:?}"
        );
        assert!(!previews(&quads), "{name}");
        window.release(end);
        let quads = window.quads();
        assert!(
            !quads
                .iter()
                .any(|(_, fill)| *fill == Some(placeholder_fill())),
            "{name}: the drop ends the placeholder"
        );
    }
    Ok(())
}

#[test]
fn frames_record_the_preview_outside_the_frame_ops() -> TestResult {
    let mut window = Window::fixed(5, false)?;
    let quiet = window.read(|surface| surface.renderer.paint_op_count());
    let start = window.list(30.0)?;
    window.press(start);
    window.drag(start + point(px(0.0), px(4.0)));
    let end = window.list(55.0)?;
    window.drag(end);
    assert!(previews(&window.quads()));
    let PaintOps { ops, quads } = window.read(|surface| surface.renderer.paint_op_count());
    // The frame itself gains only the gap's line; the preview records elsewhere.
    assert_eq!(quads, quiet.quads + 1);
    assert!(ops <= quiet.ops + 1, "{ops} ops against {}", quiet.ops);
    window.release(end);
    assert_eq!(
        window.read(|surface| surface.renderer.paint_op_count()),
        quiet
    );
    Ok(())
}

#[test]
fn the_preview_leaves_the_source_in_place() -> TestResult {
    let mut window = Window::fixed(5, false)?;
    // An input narrower than the press's 50-point inset, so the press arms.
    window.commit(vec![
        Op::Create {
            id: id(INPUT),
            kind: Kind::TextInput(Box::new(dekto_core::TextInputProps {
                props: styled(sized(40.0, 20.0)),
                ..dekto_core::TextInputProps::default()
            })),
        },
        append(row(1), INPUT),
    ])?;
    let source =
        painted(&mut window.base.cx, &window.base.entity, id(row(1))).ok_or("row not painted")?;
    let input = |window: &mut Window| {
        window.read(|surface| {
            surface
                .renderer
                .painted_input(id(INPUT))
                .map(|painted| painted.origin)
        })
    };
    let placed = input(&mut window).ok_or("input not painted")?;
    let start = window.list(30.0)?;
    window.press(start);
    window.drag(start + point(px(0.0), px(4.0)));
    let end = window.list(80.0)?;
    window.drag(end);
    assert!(previews(&window.quads()));
    // The frame's stamps and the input's one placement stay where the row is.
    assert_eq!(
        painted(&mut window.base.cx, &window.base.entity, id(row(1))),
        Some(source)
    );
    assert_eq!(input(&mut window), Some(placed));
    window.release(end);
    Ok(())
}

/// Input `INPUT` created in row `parent` with `props`.
fn input_in(parent: u64, props: dekto_core::TextInputProps) -> Vec<Op> {
    vec![
        Op::Create {
            id: id(INPUT),
            kind: Kind::TextInput(Box::new(props)),
        },
        append(parent, INPUT),
    ]
}

/// What the in-place input exposes that the preview must leave alone: its painted line
/// origin (single-line), its recorded content box and its input-method rectangle.
type InputGeometry = (
    Option<Point<Pixels>>,
    Option<Bounds<Pixels>>,
    Vec<Bounds<Pixels>>,
);

fn input_geometry(window: &mut Window) -> InputGeometry {
    let view = window.entity.clone();
    window.cx.update(|gpui_window, cx| {
        view.update(cx, |surface, cx| {
            let origin = surface
                .renderer
                .painted_input(id(INPUT))
                .map(|painted| painted.origin);
            let content = surface.renderer.input_content_bounds(id(INPUT));
            let offset = dekto_core::editing::Utf16Offset(1);
            let ime = surface.renderer.input_ime_bounds(
                surface.tree(cx),
                id(INPUT),
                offset..offset,
                gpui_window.text_system(),
                false,
            );
            (origin, content, ime)
        })
    })
}

fn preview_rows(window: &mut Window) -> Vec<PreviewText> {
    window.read(|surface| surface.renderer.preview_input_rows())
}

#[test]
fn the_preview_draws_a_single_line_inputs_text_at_its_offset() -> TestResult {
    let mut window = Window::fixed(5, false)?;
    // Narrower than the press's 50-point inset, so the press arms.
    window.commit(input_in(
        row(1),
        dekto_core::TextInputProps {
            props: styled(sized(40.0, 20.0)),
            default_value: "hello".into(),
            ..dekto_core::TextInputProps::default()
        },
    ))?;
    let placed = input_geometry(&mut window);
    let painted = window
        .read(|surface| surface.renderer.painted_input(id(INPUT)))
        .ok_or("input not painted")?;
    let line = placed.0.ok_or("input not painted")?;
    assert!(
        !placed.2.is_empty(),
        "the input answers input-method queries"
    );
    let start = window.list(30.0)?;
    window.press(start);
    window.drag(start + point(px(0.0), px(4.0)));
    let end = window.list(50.0)? + point(px(30.0), px(0.0));
    window.drag(end);
    assert!(previews(&window.quads()));
    // The line the input shows, moved by the pointer's travel, at 0.75 of its opacity.
    assert_eq!(
        preview_rows(&mut window),
        [PreviewText {
            text: "hello".into(),
            origin: line + (end - start),
            color: painted.color.opacity(0.75)
        }]
    );
    // The input keeps its one placement: painting, content box and IME geometry.
    assert_eq!(input_geometry(&mut window), placed);
    window.release(end);
    assert!(preview_rows(&mut window).is_empty());
    assert_eq!(input_geometry(&mut window), placed);
    Ok(())
}

/// The preview shapes the line the input shows, so a secure input's is bullets, also when
/// it turns secure mid-drag.
#[test]
fn the_preview_draws_a_secure_inputs_bullets() -> TestResult {
    let mut window = Window::fixed(5, false)?;
    window.commit(input_in(
        row(1),
        dekto_core::TextInputProps {
            props: styled(sized(40.0, 20.0)),
            default_value: "he\u{301}llo".into(),
            ..dekto_core::TextInputProps::default()
        },
    ))?;
    let start = window.list(30.0)?;
    window.press(start);
    window.drag(start + point(px(0.0), px(4.0)));
    let end = window.list(50.0)?;
    window.drag(end);
    let texts = |window: &mut Window| -> Vec<String> {
        preview_rows(window)
            .into_iter()
            .map(|row| row.text.to_string())
            .collect()
    };
    assert_eq!(texts(&mut window), ["he\u{301}llo"]);
    window.commit(vec![Op::Patch {
        id: id(INPUT),
        props: PropsPatch {
            input: Some(Box::new(dekto_core::TextInputPatch {
                secure: Patch::Set(true),
                ..dekto_core::TextInputPatch::default()
            })),
            ..PropsPatch::default()
        },
    }])?;
    assert_eq!(texts(&mut window), [BULLET.repeat(5)]);
    window.release(end);
    assert!(texts(&mut window).is_empty());
    Ok(())
}

#[test]
fn the_preview_draws_a_multiline_inputs_rows_at_their_offset() -> TestResult {
    // Rows 80 points tall, so row 0 holds the whole three-row input.
    let mut window = Window::open(page(
        config(false, fixed(80.0)?),
        5,
        false,
        &Style::default(),
    )?)?;
    let mut props = dekto_core::TextInputProps {
        props: styled(sized(150.0, 60.0)),
        default_value: "first\nsecond\nthird".into(),
        multiline: Some(dekto_core::Multiline::new(
            dekto_core::InputEnter::Newline,
            1,
            None,
        )?),
        ..dekto_core::TextInputProps::default()
    };
    props.props.style.line_height = Some(NonNegative::new(20.0)?);
    window.commit(input_in(row(0), props))?;
    let placed = input_geometry(&mut window);
    let content = placed.1.ok_or("input not recorded")?;
    assert!(
        !placed.2.is_empty(),
        "the input answers input-method queries"
    );
    // Below the input, inside row 0; the end stays out of the auto-scroll bands.
    let start = window.list(70.0)?;
    window.press(start);
    window.drag(start + point(px(0.0), px(4.0)));
    let end = window.list(40.0)? + point(px(60.0), px(0.0));
    window.drag(end);
    assert!(previews(&window.quads()));
    let rows = preview_rows(&mut window);
    let texts: Vec<_> = rows.iter().map(|row| row.text.to_string()).collect();
    assert_eq!(texts, ["first", "second", "third"], "{rows:?}");
    // The preview's 0.75 over the unset value's label ink (v51).
    let ink = crate::selection_colors::TextInks::LIGHT.label.opacity(0.75);
    for (row, PreviewText { origin, color, .. }) in rows.iter().enumerate() {
        #[expect(clippy::cast_precision_loss, reason = "three rows")]
        let below = px(20.0 * row as f32);
        assert_eq!(
            *origin,
            content.origin + (end - start) + point(px(0.0), below),
            "row {row}"
        );
        assert_eq!(*color, ink, "row {row}");
    }
    assert_eq!(input_geometry(&mut window), placed);
    window.release(end);
    assert!(preview_rows(&mut window).is_empty());
    assert_eq!(input_geometry(&mut window), placed);
    Ok(())
}

/// The alpha of the quad the latest frame filled `bounds` with in the row's hue.
fn row_alpha(window: &mut Window, bounds: Bounds<Pixels>) -> Option<f32> {
    let fill = crate::style::color(FILL);
    window
        .quads()
        .into_iter()
        .filter(|(painted, _)| *painted == bounds)
        .find_map(|(_, painted)| {
            painted.filter(|color| (color.h, color.s, color.l) == (fill.h, fill.s, fill.l))
        })
        .map(|color| color.a)
}

#[test]
fn the_in_place_dim_multiplies_onto_an_animated_opacity() -> TestResult {
    let transition = |opacity: f64| -> Result<Style, Box<dyn Error>> {
        Ok(Style {
            background: Some(FILL.into()),
            opacity: Some(dekto_core::Opacity::new(opacity)?),
            transition_duration: Some(dekto_core::TransitionDuration::new(1000.0)?),
            transition_easing: Some(dekto_core::TransitionEasing::Linear),
            ..Style::default()
        })
    };
    let mut window = Window::open(page(
        config(false, fixed(20.0)?),
        5,
        false,
        &transition(1.0)?,
    )?)?;
    let source =
        painted(&mut window.base.cx, &window.base.entity, id(row(1))).ok_or("row not painted")?;
    let start = window.list(30.0)?;
    window.press(start);
    window.drag(start + point(px(0.0), px(4.0)));
    let end = window.list(50.0)? + point(px(60.0), px(0.0));
    window.drag(end);
    let close = |alpha: Option<f32>, expected: f32| {
        alpha.is_some_and(|alpha| (alpha - expected).abs() < 1e-4)
    };
    assert!(close(row_alpha(&mut window, source), 0.4));
    // Fade the dragged row to half opacity over a second, and look halfway through.
    window.commit(vec![patch(
        row(1),
        PropsPatch {
            style: Patch::Set(transition(0.5)?.into()),
            ..PropsPatch::default()
        },
    )])?;
    window
        .cx
        .background_executor
        .advance_clock(std::time::Duration::from_millis(500));
    window.cx.update(gpui::Window::simulate_next_frame);
    assert_eq!(window.probe().map(|probe| probe.dragging), Some(true));
    // The animation shows 0.75; in place the dim makes it 0.4 of that, and the
    // preview 0.75 of it.
    let in_place = row_alpha(&mut window, source);
    assert!(close(in_place, 0.4 * 0.75), "{in_place:?}");
    let preview = row_alpha(
        &mut window,
        Bounds {
            origin: source.origin + (end - start),
            size: source.size,
        },
    );
    assert!(close(preview, 0.75 * 0.75), "{preview:?}");
    // The tween kept its undimmed target: after the drop the row shows it undimmed.
    window.release(end);
    let after = row_alpha(&mut window, source);
    assert!(close(after, 0.75), "{after:?}");
    window
        .cx
        .background_executor
        .advance_clock(std::time::Duration::from_millis(500));
    window.cx.update(gpui::Window::simulate_next_frame);
    let settled = row_alpha(&mut window, source);
    assert!(close(settled, 0.5), "{settled:?}");
    Ok(())
}
