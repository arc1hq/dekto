//! `position` and `inset`: absolute boxes against their parent's padding box, relative
//! offsets after flow, tree paint and hit order, list rows, percentage growth and
//! culling, through the production surface path.
// Every expected edge is a whole point at the headless scale, so equality is exact.
#![allow(clippy::float_cmp)]
use super::{fixtures::*, *};
use crate::headless::{Headless, PaintedBounds};
use tansy_core::{
    Edges, Finite, ItemExtent, Layer, ListAxis, ListConfig, ListExtent, ModalLayer, Overlay,
    Position, SignedLength,
};

const AUTO: SignedLength = SignedLength::Auto;

/// Test node numbers are offsets into the JS identity range; 0 is the root.
const FIRST: u64 = 65_536;

fn node(number: u64) -> NodeId {
    id(if number == 0 { 0 } else { FIRST + number })
}

fn create(number: u64, props: Props) -> Op {
    view(FIRST + number, props)
}

fn attach(parent: u64, child: u64) -> Op {
    Op::Append {
        parent: node(parent),
        child: node(child),
    }
}

fn at(value: f64) -> SignedLength {
    SignedLength::Points(Finite::new(value).unwrap_or_else(|error| unreachable!("{error}")))
}

fn percent(value: f64) -> SignedLength {
    SignedLength::Percent(Finite::new(value).unwrap_or_else(|error| unreachable!("{error}")))
}

/// `[top, right, bottom, left]`, clockwise as on the wire.
fn inset(edges: [SignedLength; 4]) -> Edges<SignedLength> {
    Edges::from(edges)
}

fn absolute(edges: [SignedLength; 4], mut style: Style) -> Style {
    style.position = Some(Position::Absolute);
    style.inset = Some(inset(edges));
    style
}

fn apply(native: &mut Headless, ops: Vec<Op>) -> TestResult {
    native.handle().submit(batch(ops))?;
    native.apply_next()?;
    Ok(())
}

fn bounds(native: &mut Headless, number: u64) -> Result<(f32, f32, f32, f32), Box<dyn Error>> {
    let PaintedBounds {
        x,
        y,
        width,
        height,
    } = native
        .painted_bounds(node(number))
        .ok_or_else(|| format!("node {number} was not painted"))?;
    Ok((x, y, width, height))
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

fn margin(left: f64, top: f64) -> Edges {
    let edge = |value: f64| Finite::new(value).unwrap_or_else(|error| unreachable!("{error}"));
    Edges::from([edge(top), edge(0.0), edge(0.0), edge(left)])
}

/// A 204 × 104 parent at (30, 40) with a 2-point border and 6-point padding, so its
/// padding box is 200 × 100 starting at (32, 42).
fn parent() -> Style {
    Style {
        margin: Some(margin(30.0, 40.0)),
        border_width: Some(NonNegative::new(2.0).unwrap_or_else(|_| unreachable!("2"))),
        padding: Some(Edges::from(
            [NonNegative::new(6.0).unwrap_or_else(|_| unreachable!("6")); 4],
        )),
        ..sized(204.0, 104.0)
    }
}

#[test]
fn absolute_children_are_placed_against_the_parent_padding_box() -> TestResult {
    let mut native = Headless::new()?;
    let box_20 = || sized(20.0, 20.0);
    let children = [
        // Points from the top left.
        absolute([at(5.0), AUTO, AUTO, at(7.0)], box_20()),
        // Percentages from the bottom right: 10% of 200 and 50% of 100.
        absolute([AUTO, percent(10.0), percent(50.0), AUTO], box_20()),
        // Negative offsets reach outside the parent.
        absolute([percent(-10.0), AUTO, AUTO, at(-5.0)], box_20()),
        // All auto: the static position, inside the padding.
        absolute([AUTO; 4], box_20()),
        // Both horizontal insets with an auto width stretch between them.
        absolute(
            [at(0.0), at(10.0), AUTO, at(10.0)],
            Style {
                height: Some(points(20.0)),
                ..Style::default()
            },
        ),
    ];
    let mut ops = vec![create(10, styled(parent())), attach(0, 10)];
    for (child, style) in (11..).zip(children) {
        ops.extend([create(child, styled(style)), attach(10, child)]);
    }
    apply(&mut native, ops)?;
    assert_eq!(bounds(&mut native, 10)?, (30.0, 40.0, 204.0, 104.0));
    assert_eq!(
        bounds(&mut native, 11)?,
        (32.0 + 7.0, 42.0 + 5.0, 20.0, 20.0)
    );
    assert_eq!(
        bounds(&mut native, 12)?,
        (
            32.0 + 200.0 - 20.0 - 20.0,
            42.0 + 100.0 - 50.0 - 20.0,
            20.0,
            20.0
        )
    );
    assert_eq!(
        bounds(&mut native, 13)?,
        (32.0 - 5.0, 42.0 - 10.0, 20.0, 20.0)
    );
    assert_eq!(bounds(&mut native, 14)?, (38.0, 48.0, 20.0, 20.0));
    assert_eq!(bounds(&mut native, 15)?, (42.0, 42.0, 180.0, 20.0));
    Ok(())
}

#[test]
fn nested_absolute_boxes_stay_relative_to_their_own_parent() -> TestResult {
    let mut native = Headless::new()?;
    apply(
        &mut native,
        vec![
            create(10, styled(parent())),
            attach(0, 10),
            create(
                11,
                styled(absolute(
                    [at(50.0), AUTO, AUTO, at(60.0)],
                    sized(80.0, 40.0),
                )),
            ),
            attach(10, 11),
            create(
                12,
                styled(absolute([AUTO, at(5.0), at(5.0), AUTO], sized(10.0, 10.0))),
            ),
            attach(11, 12),
        ],
    )?;
    assert_eq!(bounds(&mut native, 11)?, (92.0, 92.0, 80.0, 40.0));
    assert_eq!(
        bounds(&mut native, 12)?,
        (92.0 + 65.0, 92.0 + 25.0, 10.0, 10.0)
    );
    Ok(())
}

#[test]
fn a_relative_inset_moves_the_box_but_not_its_siblings() -> TestResult {
    let mut native = Headless::new()?;
    let moved = Style {
        position: Some(Position::Relative),
        inset: Some(inset([at(10.0), AUTO, AUTO, percent(10.0)])),
        ..sized(100.0, 30.0)
    };
    // Without `position`, inset still offsets: relative is the default.
    let defaulted = Style {
        inset: Some(inset([AUTO, at(4.0), at(3.0), AUTO])),
        ..sized(100.0, 30.0)
    };
    apply(
        &mut native,
        vec![
            create(10, styled(moved)),
            attach(0, 10),
            create(11, styled(defaulted)),
            attach(0, 11),
            create(12, styled(sized(100.0, 30.0))),
            attach(0, 12),
        ],
    )?;
    // 10% of the 640-point root.
    assert_eq!(bounds(&mut native, 10)?, (64.0, 10.0, 100.0, 30.0));
    assert_eq!(bounds(&mut native, 11)?, (-4.0, 27.0, 100.0, 30.0));
    assert_eq!(bounds(&mut native, 12)?, (0.0, 60.0, 100.0, 30.0));
    // A style patch that only changes the inset relays out.
    let patched = Style {
        inset: Some(inset([AUTO, AUTO, AUTO, at(25.0)])),
        ..sized(100.0, 30.0)
    };
    apply(
        &mut native,
        vec![Op::Patch {
            id: node(11),
            props: tansy_core::PropsPatch {
                style: tansy_core::Patch::Set(patched.into()),
                ..tansy_core::PropsPatch::default()
            },
        }],
    )?;
    assert_eq!(bounds(&mut native, 11)?, (25.0, 30.0, 100.0, 30.0));
    assert_eq!(bounds(&mut native, 12)?, (0.0, 60.0, 100.0, 30.0));
    Ok(())
}

#[test]
fn an_absolute_child_takes_no_flow_space() -> TestResult {
    let mut native = Headless::new()?;
    apply(
        &mut native,
        vec![
            // An auto-height column holding only an absolute child is as tall as its
            // padding and border.
            create(
                10,
                styled(Style {
                    height: None,
                    ..parent()
                }),
            ),
            attach(0, 10),
            create(11, styled(absolute([AUTO; 4], sized(50.0, 50.0)))),
            attach(10, 11),
            create(12, styled(sized(30.0, 30.0))),
            attach(10, 12),
        ],
    )?;
    assert_eq!(bounds(&mut native, 12)?, (38.0, 48.0, 30.0, 30.0));
    assert_eq!(bounds(&mut native, 10)?, (30.0, 40.0, 204.0, 46.0));
    Ok(())
}

#[test]
fn paint_and_hit_order_follow_tree_order_not_positioning() -> TestResult {
    let red = tansy_core::Color::from([255, 0, 0, 255]);
    let blue = tansy_core::Color::from([0, 0, 255, 255]);
    let coloured = |style: Style, colour| {
        pressable(Style {
            background: Some(colour),
            ..style
        })
    };
    // A later absolute sibling is on top of an earlier in-flow one.
    let mut native = Headless::new()?;
    apply(
        &mut native,
        vec![
            create(10, coloured(sized(100.0, 100.0), red)),
            attach(0, 10),
            create(11, coloured(absolute([AUTO; 4], sized(50.0, 50.0)), blue)),
            attach(0, 11),
        ],
    )?;
    assert_eq!(clicks(&mut native, (10.0, 10.0)), vec![node(11)]);
    assert_eq!(native.painted_background(node(11)), Some(blue));
    let last = |native: &mut Headless| {
        native.read_window(|window| {
            window
                .painted_quads()
                .into_iter()
                .filter_map(|quad| quad.background.as_solid())
                .next_back()
        })
    };
    assert_eq!(last(&mut native), Some(crate::style::color(blue)));
    // An earlier absolute sibling stays below a later in-flow one, as in React Native.
    let mut native = Headless::new()?;
    apply(
        &mut native,
        vec![
            create(12, coloured(absolute([AUTO; 4], sized(50.0, 50.0)), blue)),
            attach(0, 12),
            create(13, coloured(sized(100.0, 100.0), red)),
            attach(0, 13),
        ],
    )?;
    assert_eq!(bounds(&mut native, 12)?, (0.0, 0.0, 50.0, 50.0));
    assert_eq!(clicks(&mut native, (10.0, 10.0)), vec![node(13)]);
    assert_eq!(last(&mut native), Some(crate::style::color(red)));
    Ok(())
}

fn list_config(extent: ListExtent) -> ListConfig {
    ListConfig {
        outline: false,
        row_metadata: tansy_core::ListMetadata::default(),
        reorder: false,
        selection: None,
        windowed: false,
        axis: ListAxis::Vertical,
        extent,
        overscan: None,
    }
}

fn list_view(config: ListConfig) -> Props {
    Props {
        list: Some(Box::new(config)),
        style: sized(200.0, 100.0).into(),
        ..Props::default()
    }
}

#[test]
fn list_rows_ignore_their_own_position_and_inset_but_not_their_contents() -> TestResult {
    let mut native = Headless::new()?;
    let extent = ListExtent::Fixed(ItemExtent::new(20.0)?);
    apply(
        &mut native,
        vec![
            create(10, list_view(list_config(extent))),
            attach(0, 10),
            create(11, styled(sized(200.0, 20.0))),
            attach(10, 11),
            create(
                12,
                styled(absolute(
                    [at(300.0), AUTO, AUTO, at(40.0)],
                    sized(200.0, 20.0),
                )),
            ),
            attach(10, 12),
            create(
                13,
                styled(Style {
                    position: Some(Position::Relative),
                    inset: Some(inset([at(7.0), AUTO, AUTO, at(9.0)])),
                    ..sized(200.0, 20.0)
                }),
            ),
            attach(10, 13),
            // Layout inside a row is ordinary.
            create(
                14,
                styled(absolute([at(2.0), at(3.0), AUTO, AUTO], sized(10.0, 10.0))),
            ),
            attach(12, 14),
        ],
    )?;
    assert_eq!(bounds(&mut native, 11)?, (0.0, 0.0, 200.0, 20.0));
    assert_eq!(bounds(&mut native, 12)?, (0.0, 20.0, 200.0, 20.0));
    assert_eq!(bounds(&mut native, 13)?, (0.0, 40.0, 200.0, 20.0));
    assert_eq!(bounds(&mut native, 14)?, (187.0, 22.0, 10.0, 10.0));
    Ok(())
}

fn settle(native: &mut Headless) {
    for _ in 0..64 {
        if native.next_frame() == 0 {
            return;
        }
    }
    unreachable!("measurement frames must settle");
}

#[test]
fn absolute_content_does_not_change_a_measured_row_extent() -> TestResult {
    let mut native = Headless::new()?;
    let extent = ListExtent::Estimated(tansy_core::EstimatedItemExtent::new(40.0)?);
    apply(
        &mut native,
        vec![
            create(10, list_view(list_config(extent))),
            attach(0, 10),
            // Auto-height rows measure their in-flow content only.
            create(11, styled(Style::default())),
            attach(10, 11),
            create(12, styled(sized(200.0, 15.0))),
            attach(11, 12),
            create(
                13,
                styled(absolute([at(0.0), AUTO, AUTO, at(0.0)], sized(50.0, 500.0))),
            ),
            attach(11, 13),
            // A measured row's own position and inset are ignored too.
            create(
                14,
                styled(absolute(
                    [at(100.0), AUTO, AUTO, at(30.0)],
                    Style::default(),
                )),
            ),
            attach(10, 14),
            create(15, styled(sized(200.0, 15.0))),
            attach(14, 15),
            create(16, styled(sized(200.0, 15.0))),
            attach(10, 16),
        ],
    )?;
    settle(&mut native);
    assert_eq!(bounds(&mut native, 11)?, (0.0, 0.0, 200.0, 15.0));
    assert_eq!(bounds(&mut native, 13)?, (0.0, 0.0, 50.0, 500.0));
    assert_eq!(bounds(&mut native, 14)?, (0.0, 15.0, 200.0, 15.0));
    assert_eq!(bounds(&mut native, 16)?, (0.0, 30.0, 200.0, 15.0));
    Ok(())
}

/// `depth` nested absolute views under a `width`-point root view, each stretched
/// between `left` and `right` insets of `edge` percent.
fn stretched_chain(depth: u64, width: f64, edge: f64) -> Vec<Op> {
    let mut ops = vec![create(10, styled(sized(width, 10.0))), attach(0, 10)];
    for node in 11..11 + depth {
        ops.extend([
            create(
                node,
                styled(absolute(
                    [at(0.0), percent(edge), AUTO, percent(edge)],
                    Style {
                        height: Some(points(10.0)),
                        ..Style::default()
                    },
                )),
            ),
            attach(node - 1, node),
        ]);
    }
    ops
}

/// Chain length that fills core's depth limit under the root and the chain's own parent.
const DEEPEST: u64 = 254;

#[test]
fn opposing_absolute_percentages_compound_only_up_to_the_growth_bound() -> TestResult {
    // −1000% on both sides multiplies width by 21 per level. Five levels stay below
    // 2^24 and are exact; from the sixth, the percentages are neutralised to 0%.
    let mut native = Headless::new()?;
    apply(&mut native, stretched_chain(8, 1.0, -1000.0))?;
    let mut expected = 1.0_f32;
    for node in 11..19 {
        if node <= 15 {
            expected *= 21.0;
        }
        let (_, _, width, _) = bounds(&mut native, node)?;
        assert_eq!(width, expected, "node {node}");
    }
    // The extreme legal value, as deep as core allows, stays finite everywhere.
    std::thread::Builder::new()
        .stack_size(REQUIRED_STACK_BYTES)
        .spawn(|| -> Result<(), String> {
            let mut native = Headless::new().map_err(|error| error.to_string())?;
            apply(
                &mut native,
                stretched_chain(DEEPEST, 640.0, -tansy_core::MAX_MAGNITUDE),
            )
            .map_err(|error| error.to_string())?;
            for node in 11..11 + DEEPEST {
                let edges = bounds(&mut native, node).map_err(|error| error.to_string())?;
                let (x, y, width, height) = edges;
                if ![x, y, width, height].iter().all(|value| value.is_finite()) {
                    return Err(format!("node {node}: {edges:?}"));
                }
            }
            Ok(())
        })?
        .join()
        .map_err(|_| "deep chain worker panicked")??;
    Ok(())
}

#[test]
fn bounded_percentages_counts_only_stretching_absolute_insets() {
    let style = absolute([AUTO, percent(-50.0), AUTO, at(-400.0)], Style::default());
    // Points count as zero percent.
    assert_eq!(crate::style::bounded_percentages(&style, 2.0).1, 3.0);
    // One auto side, a definite size or relative positioning only offsets.
    for style in [
        absolute([AUTO, percent(-50.0), AUTO, AUTO], Style::default()),
        absolute([AUTO, percent(-50.0), AUTO, at(0.0)], sized(10.0, 10.0)),
        Style {
            position: Some(Position::Relative),
            ..style.clone()
        },
    ] {
        assert_eq!(crate::style::bounded_percentages(&style, 2.0).1, 2.0);
    }
    // Vertical insets stretch an auto height.
    let vertical = absolute(
        [percent(-100.0), AUTO, percent(-100.0), AUTO],
        Style::default(),
    );
    assert_eq!(crate::style::bounded_percentages(&vertical, 2.0).1, 6.0);
    // Past the bound, the percentages become 0% and the growth is unchanged.
    let (bounded, growth) =
        crate::style::bounded_percentages(&vertical, tansy_core::MAX_MAGNITUDE / 2.0);
    assert_eq!(growth, tansy_core::MAX_MAGNITUDE / 2.0);
    assert_eq!(
        bounded.inset,
        Some(inset([percent(0.0), AUTO, percent(0.0), AUTO]))
    );
}

/// A 200 × 100 clipping view of 40 rows 20 points tall: more than paint tests one by one.
fn clipped_rows() -> Result<Vec<Op>, Box<dyn Error>> {
    let mut ops = vec![
        create(
            10,
            styled(Style {
                overflow: Some(tansy_core::Overflow::Hidden),
                ..sized(200.0, 100.0)
            }),
        ),
        attach(0, 10),
    ];
    for row in 100..140 {
        let row_style = Style {
            shrink: Some(NonNegative::new(0.0)?),
            ..sized(200.0, 20.0)
        };
        ops.extend([create(row, styled(row_style)), attach(10, row)]);
    }
    Ok(ops)
}

#[test]
fn overflowing_absolute_boxes_paint_near_the_clip_edge() -> TestResult {
    let mut native = Headless::new()?;
    let mut ops = clipped_rows()?;
    // A badge of the first row past the clip reaches back inside it.
    ops.extend([
        create(
            200,
            styled(absolute(
                [at(-15.0), AUTO, AUTO, at(0.0)],
                sized(10.0, 10.0),
            )),
        ),
        attach(105, 200),
        // The parent's last child, placed over the visible rows.
        create(
            201,
            styled(absolute(
                [at(90.0), AUTO, AUTO, at(20.0)],
                sized(10.0, 20.0),
            )),
        ),
        attach(10, 201),
    ]);
    apply(&mut native, ops)?;
    assert_eq!(bounds(&mut native, 200)?, (0.0, 85.0, 10.0, 10.0));
    assert_eq!(bounds(&mut native, 201)?, (20.0, 90.0, 10.0, 20.0));
    // Rows outside the clip are still culled.
    assert!(native.painted_bounds(node(106)).is_none());
    Ok(())
}

#[test]
fn overlay_position_and_inset_change_layout() -> TestResult {
    let mut native = Headless::new()?;
    let mut hovered = styled(sized(200.0, 200.0));
    hovered.hover_style = Overlay::new(Style {
        inset: Some(inset([at(10.0), AUTO, AUTO, at(20.0)])),
        ..Style::default()
    });
    let mut pressed = styled(sized(200.0, 100.0));
    pressed.press = true;
    pressed.pressed_style = Overlay::new(Style {
        position: Some(Position::Absolute),
        ..Style::default()
    });
    apply(
        &mut native,
        vec![
            create(10, hovered),
            attach(0, 10),
            create(11, pressed),
            attach(0, 11),
            create(12, styled(sized(200.0, 10.0))),
            attach(0, 12),
        ],
    )?;
    assert_eq!(bounds(&mut native, 10)?, (0.0, 0.0, 200.0, 200.0));
    native.move_pointer((100.0, 100.0));
    assert_eq!(bounds(&mut native, 10)?, (20.0, 10.0, 200.0, 200.0));
    assert_eq!(bounds(&mut native, 12)?, (0.0, 300.0, 200.0, 10.0));
    // Pressing takes the second view out of flow, so the third moves up under it.
    native.press_down((100.0, 250.0));
    assert_eq!(bounds(&mut native, 12)?, (0.0, 200.0, 200.0, 10.0));
    native.release((100.0, 250.0));
    assert_eq!(bounds(&mut native, 12)?, (0.0, 300.0, 200.0, 10.0));
    Ok(())
}

#[test]
fn a_modal_layer_keeps_filling_the_root_whatever_position_it_declares() -> TestResult {
    for position in [Position::Relative, Position::Absolute] {
        let mut native = Headless::new()?;
        let props = Props {
            view: Layer::Modal(ModalLayer {
                open: true,
                ..ModalLayer::default()
            })
            .into(),
            style: Style {
                position: Some(position),
                inset: Some(inset([at(30.0), at(40.0), percent(50.0), at(10.0)])),
                ..sized(10.0, 10.0)
            }
            .into(),
            ..Props::default()
        };
        apply(&mut native, vec![create(10, props), attach(0, 10)])?;
        assert_eq!(bounds(&mut native, 10)?, (0.0, 0.0, 640.0, 480.0));
    }
    Ok(())
}

#[test]
fn positioned_child_culling_is_bounded_and_large_side_sets_scan() -> TestResult {
    for (rows, mode, relative, bounded) in [
        (
            10_000,
            shapes::PositionedRows::OneAbsolute,
            false,
            Some(200),
        ),
        (10_000, shapes::PositionedRows::OneAbsolute, true, Some(200)),
        (
            10_000,
            shapes::PositionedRows::ManyAbsolute,
            false,
            Some(400),
        ),
        (20_000, shapes::PositionedRows::ManyAbsolute, false, None),
    ] {
        let mut app = TestAppContext::single();
        let (entity, cx) =
            app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
        let mut list = shapes::position_list(rows, id(0), mode)?;
        if relative {
            for operation in list.batches.iter_mut().flat_map(|batch| &mut batch.ops) {
                if let Op::Create {
                    kind: Kind::View(props),
                    ..
                } = operation
                    && props.style.position == Some(Position::Absolute)
                {
                    let mut style = (*props.style).clone();
                    style.position = Some(Position::Relative);
                    style.inset = Some(inset([at(-100_000.0), AUTO, AUTO, AUTO]));
                    props.style = style.into();
                }
            }
        }
        for batch in list.batches {
            commit(cx, &entity, batch.ops)?;
        }
        for scroll in [false, true] {
            let before = cx.update(|_, cx| entity.read(cx).renderer.counters());
            if scroll {
                cx.simulate_event(gpui::ScrollEvent {
                    position: point(px(300.0), px(200.0)),
                    delta: gpui::ScrollDelta::Pixels(point(px(0.0), px(-100_000.0))),
                    ..Default::default()
                });
            } else {
                entity.update(cx, |_, cx| cx.notify());
            }
            let after = cx.update(|_, cx| entity.read(cx).renderer.counters());
            let reads = after.extent_reads - before.extent_reads;
            if let Some(limit) = bounded {
                // Includes each painted row's paragraph as well as the parent probes.
                assert!(reads < limit, "{rows} {mode:?}: {reads}");
            } else {
                assert!(reads >= 20_000, "large side set must scan: {reads}");
            }
        }
    }
    Ok(())
}

#[test]
fn split_children_merge_in_tree_order_and_rebuild_after_style_patches() -> TestResult {
    let mut native = Headless::new()?;
    let mut ops = clipped_rows()?;
    // Side children precede, interrupt and follow the visible flow range.
    for (row, top, colour) in [
        (100, 20.0, [255, 0, 0, 255]),
        (103, 20.0, [0, 255, 0, 255]),
        (139, 20.0, [0, 0, 255, 255]),
        (138, 200.0, [255, 255, 0, 255]),
    ] {
        let style = absolute([at(top), AUTO, AUTO, at(0.0)], sized(100.0, 20.0));
        let operation = ops
            .iter_mut()
            .find(|op| matches!(op, Op::Create { id, .. } if *id == node(row)))
            .ok_or("missing row")?;
        *operation = create(
            row,
            pressable(Style {
                background: Some(colour.into()),
                ..style
            }),
        );
    }
    let flow = ops
        .iter_mut()
        .find(|op| matches!(op, Op::Create { id, .. } if *id == node(102)))
        .ok_or("missing flow row")?;
    *flow = create(
        102,
        pressable(Style {
            background: Some([255, 255, 0, 255].into()),
            shrink: Some(NonNegative::new(0.0)?),
            ..sized(200.0, 20.0)
        }),
    );
    apply(&mut native, ops)?;
    let expected = [
        [255, 0, 0, 255],
        [255, 255, 0, 255],
        [0, 255, 0, 255],
        [0, 0, 255, 255],
    ]
    .map(|colour| crate::style::color(colour.into()));
    let colours = native.read_window(|window| {
        window
            .painted_quads()
            .into_iter()
            .filter_map(|quad| quad.background.as_solid())
            .filter(|colour| expected.contains(colour))
            .collect::<Vec<_>>()
    });
    assert_eq!(colours, expected);
    assert_eq!(clicks(&mut native, (10.0, 25.0)), vec![node(139)]);
    assert!(native.painted_bounds(node(138)).is_none());
    assert_eq!(bounds(&mut native, 100)?.1, 20.0);
    assert_eq!(bounds(&mut native, 103)?.1, 20.0);
    // The cached side child becomes in-flow and leaves the clip.
    apply(
        &mut native,
        vec![patch_style(
            139,
            Style {
                position: Some(Position::Relative),
                ..sized(100.0, 20.0)
            },
        )],
    )?;
    assert!(native.painted_bounds(node(139)).is_none());
    assert_eq!(clicks(&mut native, (10.0, 25.0)), vec![node(103)]);
    // A previously offscreen flow child becomes relative with an inset reaching back in.
    apply(
        &mut native,
        vec![patch_style(
            137,
            Style {
                position: Some(Position::Relative),
                inset: Some(inset([at(-690.0), AUTO, AUTO, at(0.0)])),
                ..sized(100.0, 20.0)
            },
        )],
    )?;
    assert!(native.painted_bounds(node(137)).is_some());
    apply(
        &mut native,
        vec![patch_style(
            136,
            absolute([at(95.0), AUTO, AUTO, at(0.0)], sized(100.0, 20.0)),
        )],
    )?;
    assert_eq!(bounds(&mut native, 136)?.1, 95.0);
    Ok(())
}

fn patch_style(number: u64, style: Style) -> Op {
    Op::Patch {
        id: node(number),
        props: tansy_core::PropsPatch {
            style: tansy_core::Patch::Set(style.into()),
            ..tansy_core::PropsPatch::default()
        },
    }
}
