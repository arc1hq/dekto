//! Large-prefix precision: offsets, hits, focus and accessibility bounds far from the
//! origin, at any scale.
use super::*;

fn check_accessibility_bounds(
    cx: &mut gpui::VisualTestContext,
    entity: &gpui::Entity<Surface>,
    target: NodeId,
    bounds: Bounds<gpui::Pixels>,
    scale: f32,
) -> TestResult {
    let actual = cx
        .update(|window, cx| {
            let surface = entity.read(cx);
            surface.renderer.accessibility_bounds(
                surface.tree(cx),
                target,
                Bounds {
                    origin: point(px(0.0), px(0.0)),
                    size: window.viewport_size(),
                },
                scale,
            )
        })
        .ok_or("snapshot row missing")?;
    let device = bounds.scale(scale);
    assert_eq!(
        actual,
        gpui::accesskit::Rect::new(
            f64::from(device.left().0),
            f64::from(device.top().0),
            f64::from(device.right().0),
            f64::from(device.bottom().0),
        )
    );
    Ok(())
}

fn precision_rows(axis: ListAxis) -> Result<Vec<Op>, Box<dyn Error>> {
    let mut ops = rows(6, axis, Some(100.0))?;
    for op in &mut ops {
        if let Op::Create {
            id: node,
            kind: Kind::View(props),
        } = op
        {
            if *node == id(LIST) {
                props.style.gap = Some(NonNegative::new(5_000_000.25)?);
            } else {
                props.focus_style = Style {
                    border_width: Some(dekto_core::Edges::all(NonNegative::new(1.0)?)),
                    border_color: Some(dekto_core::Color::from([255, 0, 0, 255]).into()),
                    ..Style::default()
                }
                .into();
            }
        }
    }
    Ok(ops)
}

#[::core::prelude::v1::test]
fn large_prefix_local_geometry_hits_and_focus_match_origin_rows() -> TestResult {
    for scale in [1.0, 1.25, 2.0] {
        for axis in [ListAxis::Vertical, ListAxis::Horizontal] {
            let horizontal = axis == ListAxis::Horizontal;
            let mut observed = Vec::new();
            for rank in [0, 4] {
                let mut app = TestAppContext::single();
                let mut window = TestWindow::open_scaled(&mut app, scale);
                let events = window.events.clone();
                let (entity, cx) = (window.entity.clone(), &mut window.cx);
                let ops = precision_rows(axis)?;
                commit(cx, &entity, ops)?;
                // Tab crosses omitted row islands using exact logical prefixes.
                for next in 0..=rank {
                    assert_eq!(tab(cx, &entity), vec![id(FIRST + next)]);
                }
                let prefix = if rank == 0 { 0.0 } else { 20_000_081.0 };
                // Reveal aligns a small row's end; place its start at the viewport origin.
                let offset = cx
                    .update(|_, cx| entity.read(cx).renderer.logical_scroll_offset(id(LIST)))
                    .ok_or("list missing")?;
                let offset = if horizontal { offset.x } else { offset.y };
                wheel(cx, crate::style::number(prefix - offset), horizontal);
                let target = id(FIRST + rank);
                let before = cx.update(|_, cx| entity.read(cx).renderer.counters());
                let mut positions = Vec::new();
                for step in 1_u16..=8 {
                    wheel(cx, 0.25, horizontal);
                    let bounds = painted(cx, &entity, target).ok_or("local row missing")?;
                    check_accessibility_bounds(cx, &entity, target, bounds, scale)?;
                    let coordinate = if horizontal {
                        bounds.left()
                    } else {
                        bounds.top()
                    };
                    // Paint snaps device edges with GPUI's half-toward-zero rule.
                    let device = -0.25 * f32::from(step) * scale;
                    let expected = (device.abs() - 0.5).ceil().copysign(device) / scale;
                    assert_eq!(f32::from(coordinate).to_bits(), expected.to_bits());
                    let ring = cx
                        .update(|window, _| {
                            window
                                .painted_quads()
                                .into_iter()
                                .find(|quad| quad.border_color.a > 0.0)
                                .map(|quad| quad.bounds)
                        })
                        .ok_or("focus border missing")?;
                    assert_eq!(
                        ring,
                        bounds.scale(scale),
                        "focus border follows local placement"
                    );
                    positions.push(if horizontal {
                        f32::from(bounds.left())
                    } else {
                        f32::from(bounds.top())
                    });
                }
                assert!(
                    positions.first() != positions.last(),
                    "quarter-point wheels must move paint"
                );
                let after = cx.update(|_, cx| entity.read(cx).renderer.counters());
                assert_eq!(
                    before.layout_writes, after.layout_writes,
                    "clean rows must reuse Taffy layout"
                );
                cx.simulate_click(point(px(5.0), px(5.0)), gpui::Modifiers::default());
                assert!(
                    events
                        .borrow()
                        .iter()
                        .any(|event| event.node == target && event.kind == EventKind::Press)
                );
                observed.push(positions);
            }
            let first = observed.first().ok_or("reference missing")?;
            let large = observed.get(1).ok_or("large prefix missing")?;
            for (origin, distant) in first.iter().zip(large) {
                assert!((origin - distant).abs() * scale <= 1.0);
            }
        }
    }
    Ok(())
}

#[::core::prelude::v1::test]
fn nested_scrollers_at_large_prefixes_subtract_each_offset_once() -> TestResult {
    for inner_list in [false, true] {
        let mut native = crate::headless::Headless::new()?;
        let mut ops = rows(6, ListAxis::Vertical, Some(0.0))?;
        if let Some(Op::Create {
            kind: Kind::View(props),
            ..
        }) = ops.first_mut()
        {
            props.list = Some(config(ListAxis::Vertical, 200.0, Some(0.0))?);
            props.style.gap = Some(NonNegative::new(4_194_000.25)?);
        }
        ops.extend([
            view(
                300_000,
                Props {
                    list: if inner_list {
                        Some(config(ListAxis::Vertical, 20.0, Some(0.0))?)
                    } else {
                        None
                    },
                    scroll: if inner_list {
                        dekto_core::Scroll::None
                    } else {
                        dekto_core::Scroll::Vertical
                    },
                    style: Style {
                        gap: if inner_list {
                            Some(NonNegative::new(8_388_000.375)?)
                        } else {
                            None
                        },
                        ..sized(200.0, 100.0)
                    }
                    .into(),
                    ..Props::default()
                },
            ),
            append(FIRST + 4, 300_000),
        ]);
        for row in 0..20 {
            let mut props = styled(sized(200.0, 20.0));
            props.press = true;
            props.focusable = true.into();
            props.style.shrink = Some(NonNegative::new(0.0)?);
            ops.extend([view(300_001 + row, props), append(300_000, 300_001 + row)]);
        }
        native.handle().submit(batch(ops))?;
        native.apply_next()?;
        native.scroll_at((50.0, 50.0), 0.0, -16_776_801.0);
        assert_eq!(
            native
                .painted_bounds(id(300_000))
                .ok_or("nested viewport missing")?
                .y
                .to_bits(),
            0.0_f32.to_bits()
        );
        let inner_offset = if inner_list { 16_776_040.75_f64 } else { 40.0 };
        if inner_list {
            native.scroll_at((50.0, 50.0), 0.0, -16_776_040.0);
            native.scroll_at((50.0, 50.0), 0.0, -0.75);
        } else {
            native.scroll_at((50.0, 50.0), 0.0, -40.0);
        }
        assert_eq!(
            native
                .painted_bounds(id(300_003))
                .ok_or("nested row missing")?
                .y
                .to_bits(),
            0.0_f32.to_bits()
        );
        assert_eq!(
            precise_y(&mut native, LIST)?.to_bits(),
            16_776_801.0_f64.to_bits()
        );
        assert_eq!(
            precise_y(&mut native, 300_000)?.to_bits(),
            inner_offset.to_bits()
        );
        for _ in 0..8 {
            native.native_key_frame("tab");
        }
        assert!(
            native.painted_bounds(id(300_003)).is_some(),
            "nested focus reveal realizes its target"
        );
        assert_eq!(
            precise_y(&mut native, 300_000)?.to_bits(),
            (if inner_list { inner_offset - 80.0 } else { 0.0 }).to_bits()
        );
    }
    Ok(())
}

fn precise_y(native: &mut crate::headless::Headless, node: u64) -> Result<f64, Box<dyn Error>> {
    Ok(native
        .precise_scroll_offset(id(node))
        .ok_or("scroller missing")?
        .y)
}

/// List placement reads stop at row roots, even with ordinary clipped siblings and
/// descendants painted in the same frame.
#[::core::prelude::v1::test]
fn placement_map_reads_only_list_row_roots() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = TestWindow::open(&mut app);
    let (entity, cx) = (window.entity.clone(), &mut window.cx);
    let mut ops = rows(50, ListAxis::Vertical, Some(0.0))?;
    for index in 0..50 {
        ops.extend([
            view(70_000 + index, Props::default()),
            append(FIRST + index, 70_000 + index),
        ]);
    }
    // An ordinary subtree participates in clipping and child-order culling too.
    ops.extend([
        view(
            80_000,
            Props {
                style: Style {
                    width: Some(points(200.0)),
                    height: Some(points(100.0)),
                    overflow: Some(dekto_core::Overflow::Hidden),
                    ..Style::default()
                }
                .into(),
                ..Props::default()
            },
        ),
        append(0, 80_000),
    ]);
    for index in 0..40 {
        ops.extend([
            view(81_000 + index, Props::default()),
            append(80_000, 81_000 + index),
        ]);
    }
    commit(cx, &entity, ops)?;
    wheel(cx, 20.0, false);
    cx.update(|_, cx| {
        let renderer = &entity.read(cx).renderer;
        for node in [0, LIST, 80_000]
            .into_iter()
            .chain(81_000..81_040)
            .chain(70_000..70_050)
        {
            assert_eq!(renderer.row_placement_reads(id(node)), 0, "node {node}");
        }
        assert!(renderer.row_placement_reads(id(FIRST + 1)) > 0);
    });
    Ok(())
}

#[::core::prelude::v1::test]
fn lb14t_non_unit_scale_large_prefix_rows_have_exact_shared_edges() -> TestResult {
    const EXTENT: f64 = 200.0;
    const RANK: u64 = 49_990;
    for scale in [1.25, 2.0] {
        for estimated in [false, true] {
            let mut app = TestAppContext::single();
            let mut window = TestWindow::open_scaled(&mut app, scale);
            let (entity, cx) = (window.entity.clone(), &mut window.cx);
            let mut ops = rows(50_000, ListAxis::Vertical, Some(0.0))?;
            for op in &mut ops {
                if let Op::Create {
                    id: node,
                    kind: Kind::View(props),
                } = op
                {
                    if *node == id(LIST) {
                        props.list = Some(if estimated {
                            measured_config(ListAxis::Vertical, EXTENT, 0.0)?
                        } else {
                            config(ListAxis::Vertical, EXTENT, Some(0.0))?
                        });
                        props.style.height = Some(points(700.0));
                    } else {
                        props.style.height = Some(points(EXTENT));
                    }
                }
            }
            for chunk in ops.chunks(90_000) {
                commit(cx, &entity, chunk.to_vec())?;
            }
            settle(cx);
            wheel(cx, 9_998_000.0, false);
            settle(cx);
            wheel(cx, 0.5, false);
            settle(cx);
            assert_offset(cx, &entity, 9_998_000.5);
            // Match GPUI's documented half-toward-zero snapping, using the exact
            // logical prefix as an oracle independent of the renderer's f32 placement.
            let snap = |value: f64| value.signum() * (value.abs() - 0.5).ceil();
            let mut previous_bottom = None;
            for rank in RANK..RANK + 4 {
                let bounds = painted(cx, &entity, id(FIRST + rank)).ok_or("far row missing")?;
                let start = f64::from(u32::try_from(rank)?) * EXTENT - 9_998_000.5;
                let expected_top = snap(start * f64::from(scale));
                let expected_bottom = snap((start + EXTENT) * f64::from(scale));
                assert_eq!(
                    bounds.top(),
                    px(crate::style::number(expected_top) / scale),
                    "scale {scale}, estimated {estimated}, rank {rank}"
                );
                assert_eq!(
                    f64::from(f32::from(bounds.bottom()) * scale)
                        .round()
                        .to_bits(),
                    expected_bottom.to_bits()
                );
                if let Some(previous_bottom) = previous_bottom {
                    assert_eq!(
                        previous_bottom,
                        expected_top.to_bits(),
                        "adjacent rows share an edge"
                    );
                }
                previous_bottom = Some(expected_bottom.to_bits());
            }
        }
    }
    Ok(())
}
