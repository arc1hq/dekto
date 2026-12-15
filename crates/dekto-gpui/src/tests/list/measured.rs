//! Estimated extents: measurement, invalidation, the shared frame budget and stale
//! placeholders.
use super::*;

#[::core::prelude::v1::test]
fn measured_main_sizes_min_max_zero_and_horizontal_axes() -> TestResult {
    for axis in [ListAxis::Vertical, ListAxis::Horizontal] {
        let mut app = TestAppContext::single();
        let mut window = TestWindow::open(&mut app);
        let (entity, cx) = (window.entity.clone(), &mut window.cx);
        let mut ops = rows(4, axis, Some(1000.0))?;
        for op in &mut ops {
            if let Op::Create {
                id: node,
                kind: Kind::View(props),
            } = op
            {
                let style = &mut *props.style;
                let dimension = if axis == ListAxis::Horizontal {
                    &mut style.width
                } else {
                    &mut style.height
                };
                if *node == id(FIRST) {
                    *dimension = Some(points(35.0));
                }
                if *node == id(FIRST + 1) {
                    if axis == ListAxis::Horizontal {
                        style.min_width = Some(points(42.0));
                    } else {
                        style.min_height = Some(points(42.0));
                    }
                }
                if *node == id(FIRST + 2) {
                    *dimension = Some(points(90.0));
                    if axis == ListAxis::Horizontal {
                        style.max_width = Some(points(51.0));
                    } else {
                        style.max_height = Some(points(51.0));
                    }
                }
            }
        }
        estimated_commit(cx, &entity, ops, 20.0)?;
        for (offset, expected) in [(0, 35.0), (1, 42.0), (2, 51.0), (3, 0.0)] {
            let row = cx.update(|_, cx| {
                entity
                    .read(cx)
                    .renderer
                    .measured_row(id(LIST), id(FIRST + offset))
            });
            assert!((row.extent - expected).abs() < 1e-6);
            assert!(row.measured);
            assert!(row.intrinsic_layouts <= 4);
        }
        let bounds = painted(cx, &entity, id(FIRST + 2)).ok_or("measured row missing")?;
        assert_eq!(
            if axis == ListAxis::Horizontal {
                bounds.left()
            } else {
                bounds.top()
            },
            px(77.0)
        );
    }
    Ok(())
}

#[::core::prelude::v1::test]
fn different_wrapping_text_lengths_measure_different_heights() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = TestWindow::open(&mut app);
    let (entity, cx) = (window.entity.clone(), &mut window.cx);
    let mut ops = rows(2, ListAxis::Vertical, Some(1000.0))?;
    ops.extend([
        text(90_000, Props::default()),
        raw(90_001, "short"),
        append(90_000, 90_001),
        append(FIRST, 90_000),
        text(90_002, Props::default()),
        raw(90_003, &"long wrapping text ".repeat(30)),
        append(90_002, 90_003),
        append(FIRST + 1, 90_002),
    ]);
    estimated_commit(cx, &entity, ops, 20.0)?;
    let short = cx.update(|_, cx| entity.read(cx).renderer.measured_row(id(LIST), id(FIRST)));
    let long = cx.update(|_, cx| {
        entity
            .read(cx)
            .renderer
            .measured_row(id(LIST), id(FIRST + 1))
    });
    assert!(short.extent > 0.0);
    assert!(long.extent > short.extent, "{short:?} vs {long:?}");
    assert!(short.measured && long.measured);
    Ok(())
}

#[::core::prelude::v1::test]
fn estimated_window_corrects_prefixes_and_reuses_evicted_measurements() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = TestWindow::open(&mut app);
    let (entity, cx) = (window.entity.clone(), &mut window.cx);
    let mut ops = rows(100, ListAxis::Vertical, Some(0.0))?;
    for op in &mut ops {
        if let Op::Create {
            id: node,
            kind: Kind::View(props),
        } = op
            && *node != id(LIST)
        {
            props.style.height = Some(points(40.0));
        }
    }
    estimated_commit(cx, &entity, ops, 20.0)?;
    let state = |cx: &mut gpui::VisualTestContext, row| {
        cx.update(|_, cx| entity.read(cx).renderer.measured_row(id(LIST), id(row)))
    };
    assert!((state(cx, FIRST).extent - 40.0).abs() < 1e-6);
    assert!((state(cx, FIRST + 50).extent - 20.0).abs() < 1e-6);
    assert!(!state(cx, FIRST + 50).measured);
    assert!(state(cx, FIRST).intrinsic_layouts <= 5);
    wheel(cx, 1000.0, false);
    assert!(painted(cx, &entity, id(FIRST)).is_none());
    assert!((state(cx, FIRST).extent - 40.0).abs() < 1e-6);
    wheel(cx, -10_000.0, false);
    assert!(painted(cx, &entity, id(FIRST)).is_some());
    assert_eq!(
        state(cx, FIRST).intrinsic_layouts,
        0,
        "re-entry must reuse retained measurements"
    );
    Ok(())
}

#[::core::prelude::v1::test]
fn fixed_mode_never_calls_intrinsic_layout() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = TestWindow::open(&mut app);
    let (entity, cx) = (window.entity.clone(), &mut window.cx);
    commit(cx, &entity, rows(100, ListAxis::Vertical, None)?)?;
    wheel(cx, 1000.0, false);
    let row = cx.update(|_, cx| {
        entity
            .read(cx)
            .renderer
            .measured_row(id(LIST), id(FIRST + 50))
    });
    assert!(!row.measured);
    assert_eq!(row.intrinsic_layouts, 0);
    let work = cx.update(|_, cx| entity.read(cx).renderer.measurement_counters());
    assert_eq!(work.list_measurements, 0);
    assert_eq!(work.measurement_ancestors, 0);
    assert!(cx.update(|_, cx| entity.read(cx).renderer.row_work().rows.is_empty()));
    Ok(())
}

#[::core::prelude::v1::test]
fn measuring_overscan_above_the_viewport_keeps_the_original_anchor_fixed() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = TestWindow::open(&mut app);
    let (entity, cx) = (window.entity.clone(), &mut window.cx);
    let mut ops = rows(100, ListAxis::Vertical, Some(40.0))?;
    for op in &mut ops {
        if let Op::Create {
            id: node,
            kind: Kind::View(props),
        } = op
            && *node != id(LIST)
        {
            props.style.height = Some(points(40.0));
        }
    }
    commit(cx, &entity, ops)?;
    cx.update(|_, cx| {
        entity.update(cx, |surface, cx| {
            surface.renderer.estimate_list(id(LIST), 20.0);
            assert!(
                surface
                    .renderer
                    .scroll(point(px(50.0), px(50.0)), point(px(0.0), px(-1010.0)))
            );
            cx.notify();
        });
    });
    // Viewport-first measurement makes the farther leading overscan row leave the window.
    assert_offset(cx, &entity, 1030.0);
    assert_eq!(top(cx, &entity, FIRST + 50), Some(-10.0));
    assert_eq!(top(cx, &entity, FIRST + 51), Some(30.0));
    let count = cx.update(|_, cx| {
        entity
            .read(cx)
            .renderer
            .measured_row(id(LIST), id(FIRST + 50))
            .intrinsic_layouts
    });
    assert!(count <= 10);
    Ok(())
}

#[::core::prelude::v1::test]
fn measured_text_edits_remeasure_visible_rows_and_keep_off_window_hints() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = TestWindow::open(&mut app);
    let (entity, cx) = (window.entity.clone(), &mut window.cx);
    estimated_commit(cx, &entity, measured_text_rows()?, 40.0)?;
    let state = |cx: &mut gpui::VisualTestContext| {
        cx.update(|_, cx| entity.read(cx).renderer.measured_row(id(LIST), id(FIRST)))
    };
    wheel(cx, 10.0, false);
    let old_top = top(cx, &entity, FIRST);
    commit(
        cx,
        &entity,
        vec![Op::Text {
            id: id(90_001),
            text: "wrapped text ".repeat(80),
        }],
    )?;
    let tall = state(cx).extent;
    assert!(tall > 40.0);
    assert_eq!(
        top(cx, &entity, FIRST),
        old_top,
        "anchor inside edited row holds"
    );
    wheel(cx, 2000.0, false);
    let before = cx.update(|_, cx| entity.read(cx).renderer.measurement_counters());
    commit(
        cx,
        &entity,
        vec![Op::Text {
            id: id(90_001),
            text: "short".into(),
        }],
    )?;
    let after = cx.update(|_, cx| entity.read(cx).renderer.measurement_counters());
    assert!((state(cx).extent - tall).abs() < 1e-6);
    assert!(!state(cx).measured);
    assert_eq!(after.list_measurements, before.list_measurements);
    assert_eq!(after.child_reads, before.child_reads);
    assert!(after.measurement_ancestors - before.measurement_ancestors <= 3);
    wheel(cx, -10_000.0, false);
    assert!((state(cx).extent - 40.0).abs() < 1e-6);
    assert!(state(cx).measured);
    Ok(())
}

#[::core::prelude::v1::test]
fn measured_paint_changes_and_compatible_moves_do_not_remeasure() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = TestWindow::open(&mut app);
    let (entity, cx) = (window.entity.clone(), &mut window.cx);
    estimated_commit(cx, &entity, measured_text_rows()?, 40.0)?;
    let before = cx.update(|_, cx| entity.read(cx).renderer.measurement_counters());
    commit(
        cx,
        &entity,
        vec![Op::Patch {
            id: id(FIRST),
            props: PropsPatch {
                style: Patch::Set(
                    (Style {
                        min_height: Some(points(40.0)),
                        background: Some(Color::from([255, 0, 0, 255]).into()),
                        ..Style::default()
                    })
                    .into(),
                ),
                ..PropsPatch::default()
            },
        }],
    )?;
    assert_eq!(
        cx.update(|_, cx| entity.read(cx).renderer.measurement_counters())
            .list_measurements,
        before.list_measurements
    );
    commit(
        cx,
        &entity,
        vec![
            remove(FIRST + 1),
            Op::Insert {
                parent: id(LIST),
                child: id(FIRST + 1),
                before: id(FIRST),
            },
        ],
    )?;
    assert_eq!(
        cx.update(|_, cx| entity.read(cx).renderer.measurement_counters())
            .list_measurements,
        before.list_measurements
    );
    commit(
        cx,
        &entity,
        vec![Op::Patch {
            id: id(FIRST),
            props: PropsPatch {
                hidden: Patch::Set(true),
                ..PropsPatch::default()
            },
        }],
    )?;
    assert!(
        (cx.update(|_, cx| entity.read(cx).renderer.measured_row(id(LIST), id(FIRST)))
            .extent
            - 40.0)
            .abs()
            < 1e-6
    );
    let before_unhide = cx
        .update(|_, cx| entity.read(cx).renderer.measurement_counters())
        .list_measurements;
    commit(
        cx,
        &entity,
        vec![Op::Patch {
            id: id(FIRST),
            props: PropsPatch {
                hidden: Patch::Set(false),
                ..PropsPatch::default()
            },
        }],
    )?;
    assert_eq!(
        cx.update(|_, cx| entity.read(cx).renderer.measurement_counters())
            .list_measurements,
        before_unhide
    );
    Ok(())
}

#[::core::prelude::v1::test]
fn measured_width_scale_and_inherited_font_changes_only_measure_the_window() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = TestWindow::open(&mut app);
    let (entity, cx) = (window.entity.clone(), &mut window.cx);
    estimated_commit(cx, &entity, measured_text_rows()?, 40.0)?;
    // Measure a distant row, then evict it so global invalidation is observable.
    wheel(cx, 2000.0, false);
    wheel(cx, -10_000.0, false);
    assert!(
        cx.update(|_, cx| entity
            .read(cx)
            .renderer
            .measured_row(id(LIST), id(FIRST + 50)))
            .measured
    );
    for font_size in [None, Some(NonNegative::new(30.0)?)] {
        let before = cx.update(|_, cx| entity.read(cx).renderer.measurement_counters());
        commit(
            cx,
            &entity,
            vec![Op::Patch {
                id: id(LIST),
                props: PropsPatch {
                    style: Patch::Set(
                        (Style {
                            font_size,
                            ..sized(100.0, 100.0)
                        })
                        .into(),
                    ),
                    ..PropsPatch::default()
                },
            }],
        )?;
        let after = cx.update(|_, cx| entity.read(cx).renderer.measurement_counters());
        assert!((1..=3).contains(&(after.list_measurements - before.list_measurements)));
        assert_eq!(after.child_reads, before.child_reads);
        assert!(
            !cx.update(|_, cx| entity
                .read(cx)
                .renderer
                .measured_row(id(LIST), id(FIRST + 50)))
                .measured
        );
    }
    let before = cx
        .update(|_, cx| entity.read(cx).renderer.measurement_counters())
        .list_measurements;
    cx.update(|window, cx| {
        window.set_scale_factor(1.25);
        entity.update(cx, |_, cx| cx.notify());
    });
    cx.run_until_parked();
    let after = cx
        .update(|_, cx| entity.read(cx).renderer.measurement_counters())
        .list_measurements;
    assert!((1..=3).contains(&(after - before)));
    Ok(())
}

#[::core::prelude::v1::test]
fn measured_native_hover_invalidates_layout_but_not_colour() -> TestResult {
    for layout_change in [false, true] {
        let mut app = TestAppContext::single();
        let mut window = TestWindow::open(&mut app);
        let (entity, cx) = (window.entity.clone(), &mut window.cx);
        let mut ops = measured_text_rows()?;
        for op in &mut ops {
            if let Op::Create {
                id: node,
                kind: Kind::View(props),
            } = op
                && *node == id(FIRST)
            {
                props.hover_style = dekto_core::Overlay::new(if layout_change {
                    Style {
                        min_height: Some(points(70.0)),
                        ..Style::default()
                    }
                } else {
                    Style {
                        color: Some(Color::from([255, 0, 0, 255]).into()),
                        ..Style::default()
                    }
                });
            }
        }
        estimated_commit(cx, &entity, ops, 40.0)?;
        let before = cx.update(|_, cx| entity.read(cx).renderer.measurement_counters());
        cx.simulate_mouse_move(point(px(20.0), px(20.0)), None, Modifiers::default());
        cx.run_until_parked();
        let after = cx.update(|_, cx| entity.read(cx).renderer.measurement_counters());
        let extent = cx
            .update(|_, cx| entity.read(cx).renderer.measured_row(id(LIST), id(FIRST)))
            .extent;
        assert!((extent - if layout_change { 70.0 } else { 40.0 }).abs() < 1e-6);
        assert_eq!(
            after.list_measurements - before.list_measurements,
            u64::from(layout_change)
        );
        cx.simulate_mouse_move(point(px(300.0), px(300.0)), None, Modifiers::default());
        cx.run_until_parked();
        assert!(
            (cx.update(|_, cx| entity.read(cx).renderer.measured_row(id(LIST), id(FIRST)))
                .extent
                - 40.0)
                .abs()
                < 1e-6
        );
    }
    Ok(())
}

const OFF_WINDOW_ROW: u64 = FIRST + 50;

const OFF_WINDOW_LABEL: u64 = 92_000;

/// A style edit on the off-window row or its label.
struct StyleEdit {
    target: u64,
    props: PropsPatch,
    /// Whether the edit changes a layout field, so the measured row must go stale.
    layout: bool,
}

fn edit(target: u64, props: PropsPatch, layout: bool) -> StyleEdit {
    StyleEdit {
        target,
        props,
        layout,
    }
}

fn overlay(style: Style) -> Patch<dekto_core::Overlay> {
    Patch::Set(dekto_core::Overlay::new(style))
}

fn off_window_paint_only_edits() -> Result<[StyleEdit; 3], Box<dyn Error>> {
    let red = Some(Color::from([255, 0, 0, 255]));
    let half = Some(dekto_core::Opacity::new(0.5)?);
    Ok([
        edit(
            OFF_WINDOW_ROW,
            PropsPatch {
                style: Patch::Set(
                    (Style {
                        min_height: Some(points(40.0)),
                        background: red.map(Into::into),
                        border_color: red.map(Into::into),
                        border_radius: Some(dekto_core::Corners::all(NonNegative::new(4.0)?)),
                        opacity: half,
                        ..Style::default()
                    })
                    .into(),
                ),
                ..PropsPatch::default()
            },
            false,
        ),
        edit(
            OFF_WINDOW_ROW,
            PropsPatch {
                hover_style: overlay(Style {
                    background: red.map(Into::into),
                    ..Style::default()
                }),
                ..PropsPatch::default()
            },
            false,
        ),
        edit(
            OFF_WINDOW_LABEL,
            PropsPatch {
                style: Patch::Set(
                    (Style {
                        color: red.map(Into::into),
                        ..Style::default()
                    })
                    .into(),
                ),
                pressed_style: overlay(Style {
                    opacity: half,
                    ..Style::default()
                }),
                ..PropsPatch::default()
            },
            false,
        ),
    ])
}

fn off_window_layout_edits() -> Result<[StyleEdit; 4], Box<dyn Error>> {
    Ok([
        edit(
            OFF_WINDOW_ROW,
            PropsPatch {
                style: Patch::Set(
                    (Style {
                        min_height: Some(points(60.0)),
                        ..Style::default()
                    })
                    .into(),
                ),
                ..PropsPatch::default()
            },
            true,
        ),
        edit(
            OFF_WINDOW_LABEL,
            PropsPatch {
                style: Patch::Set(
                    (Style {
                        font_size: Some(NonNegative::new(30.0)?),
                        ..Style::default()
                    })
                    .into(),
                ),
                ..PropsPatch::default()
            },
            true,
        ),
        // An inactive overlay's layout edit is conservatively layout: no copy of the
        // row's activity at measurement time is kept to prove it harmless.
        edit(
            OFF_WINDOW_ROW,
            PropsPatch {
                hover_style: overlay(Style {
                    min_height: Some(points(70.0)),
                    ..Style::default()
                }),
                ..PropsPatch::default()
            },
            true,
        ),
        edit(
            OFF_WINDOW_ROW,
            PropsPatch {
                focus_style: overlay(Style {
                    padding: Some(dekto_core::Edges::from([NonNegative::new(4.0)?; 4])),
                    ..Style::default()
                }),
                ..PropsPatch::default()
            },
            true,
        ),
    ])
}

/// Core's `layout_style` flag, not a remembered copy of each measured node's style,
/// decides whether a style or overlay edit inside an off-window measured row makes the
/// row stale, on the row and on its descendants alike.
#[::core::prelude::v1::test]
fn off_window_measured_rows_go_stale_only_for_layout_style_edits() -> TestResult {
    for StyleEdit {
        target,
        props,
        layout,
    } in off_window_paint_only_edits()?
        .into_iter()
        .chain(off_window_layout_edits()?)
    {
        let mut app = TestAppContext::single();
        let mut window = TestWindow::open(&mut app);
        let (entity, cx) = (window.entity.clone(), &mut window.cx);
        let mut ops = measured_text_rows()?;
        ops.extend([
            text(OFF_WINDOW_LABEL, Props::default()),
            raw(OFF_WINDOW_LABEL + 1, "label"),
            append(OFF_WINDOW_LABEL, OFF_WINDOW_LABEL + 1),
            append(OFF_WINDOW_ROW, OFF_WINDOW_LABEL),
        ]);
        estimated_commit(cx, &entity, ops, 40.0)?;
        let measured = |cx: &mut gpui::VisualTestContext| {
            cx.update(|_, cx| {
                entity
                    .read(cx)
                    .renderer
                    .measured_row(id(LIST), id(OFF_WINDOW_ROW))
            })
            .measured
        };
        // Measure the row, then scroll it out of the window and evict its derived state.
        wheel(cx, 2000.0, false);
        wheel(cx, -10_000.0, false);
        assert!(painted(cx, &entity, id(OFF_WINDOW_ROW)).is_none());
        assert!(measured(cx));
        commit(
            cx,
            &entity,
            vec![Op::Patch {
                id: id(target),
                props,
            }],
        )?;
        assert_eq!(measured(cx), !layout, "target {target}, layout {layout}");
    }
    Ok(())
}

#[::core::prelude::v1::test]
fn measured_nested_lists_own_independent_invalidations() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = TestWindow::open(&mut app);
    let (entity, cx) = (window.entity.clone(), &mut window.cx);
    let mut ops = measured_text_rows()?;
    ops.extend([
        view(
            91_000,
            Props {
                list: Some(config(ListAxis::Vertical, 20.0, Some(0.0))?),
                style: (sized(150.0, 40.0)).into(),
                ..Props::default()
            },
        ),
        view(91_001, Props::default()),
        text(91_002, Props::default()),
        raw(91_003, "nested"),
        append(91_002, 91_003),
        append(91_001, 91_002),
        append(91_000, 91_001),
        append(FIRST, 91_000),
    ]);
    estimated_commit(cx, &entity, ops, 40.0)?;
    cx.update(|_, cx| {
        entity.update(cx, |surface, cx| {
            surface.renderer.estimate_list(id(91_000), 20.0);
            cx.notify();
        });
    });
    cx.run_until_parked();
    let before = cx
        .update(|_, cx| entity.read(cx).renderer.measurement_counters())
        .list_measurements;
    commit(
        cx,
        &entity,
        vec![Op::Text {
            id: id(91_003),
            text: "nested wrapped text ".repeat(20),
        }],
    )?;
    assert_eq!(
        cx.update(|_, cx| entity.read(cx).renderer.measurement_counters())
            .list_measurements
            - before,
        1
    );
    assert_eq!(
        cx.update(|_, cx| entity.read(cx).renderer.measured_row(id(LIST), id(FIRST)))
            .intrinsic_layouts,
        0
    );
    let before = cx
        .update(|_, cx| entity.read(cx).renderer.measurement_counters())
        .list_measurements;
    commit(
        cx,
        &entity,
        vec![Op::Patch {
            id: id(FIRST),
            props: PropsPatch {
                style: Patch::Set(
                    (Style {
                        min_height: Some(points(150.0)),
                        ..Style::default()
                    })
                    .into(),
                ),
                ..PropsPatch::default()
            },
        }],
    )?;
    assert_eq!(
        cx.update(|_, cx| entity.read(cx).renderer.measurement_counters())
            .list_measurements
            - before,
        1
    );
    assert_eq!(
        cx.update(|_, cx| entity
            .read(cx)
            .renderer
            .measured_row(id(91_000), id(91_001)))
            .intrinsic_layouts,
        0
    );
    Ok(())
}

#[::core::prelude::v1::test]
fn measured_batch_edits_deduplicate_shared_core_ancestry() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = TestWindow::open(&mut app);
    let (entity, cx) = (window.entity.clone(), &mut window.cx);
    let mut ops = measured_text_rows()?;
    ops.extend([raw(90_004, "second"), append(90_000, 90_004)]);
    estimated_commit(cx, &entity, ops, 40.0)?;
    wheel(cx, 2000.0, false);
    let before = cx.update(|_, cx| entity.read(cx).renderer.measurement_counters());
    commit(
        cx,
        &entity,
        vec![
            Op::Text {
                id: id(90_001),
                text: "first edit".into(),
            },
            Op::Text {
                id: id(90_004),
                text: "second edit".into(),
            },
        ],
    )?;
    let after = cx.update(|_, cx| entity.read(cx).renderer.measurement_counters());
    assert_eq!(
        after.measurement_ancestors - before.measurement_ancestors,
        4
    );
    assert_eq!(after.child_reads, before.child_reads);
    assert_eq!(after.list_measurements, before.list_measurements);
    Ok(())
}

#[::core::prelude::v1::test]
fn measured_rehover_defers_a_second_compute_to_the_next_native_frame() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = TestWindow::open(&mut app);
    let (entity, cx) = (window.entity.clone(), &mut window.cx);
    cx.simulate_mouse_move(point(px(20.0), px(20.0)), None, Modifiers::default());
    let mut ops = measured_text_rows()?;
    for op in &mut ops {
        if let Op::Create {
            id: node,
            kind: Kind::View(props),
        } = op
            && *node == id(FIRST)
        {
            props.hover_style = dekto_core::Overlay::new(Style {
                min_height: Some(points(70.0)),
                ..Style::default()
            });
        }
    }
    estimated_commit(cx, &entity, ops, 40.0)?;
    let first = cx.update(|_, cx| entity.read(cx).renderer.measured_row(id(LIST), id(FIRST)));
    assert!(
        !first.measured,
        "rehover leaves an already measured row stale until next frame"
    );
    assert!((first.extent - 40.0).abs() < 1e-6);
    assert_eq!(cx.update(gpui::Window::simulate_next_frame), 1);
    cx.run_until_parked();
    let next = cx.update(|_, cx| entity.read(cx).renderer.measured_row(id(LIST), id(FIRST)));
    assert!(next.measured);
    assert!((next.extent - 70.0).abs() < 1e-6);
    Ok(())
}

#[::core::prelude::v1::test]
fn dense_measured_window_admits_512_and_continues_only_until_ready() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = TestWindow::open(&mut app);
    let (entity, cx) = (window.entity.clone(), &mut window.cx);
    let mut ops = tiny_measured_rows(50_000, 1.0)?;
    if let Some(Op::Create {
        kind: Kind::View(props),
        ..
    }) = ops.first_mut()
    {
        props.list = Some(config(ListAxis::Vertical, 1.0, Some(1000.0))?);
    }
    estimated_commit(cx, &entity, ops, 1.0)?;
    for frame in 0..16 {
        let work = cx.update(|_, cx| entity.read(cx).renderer.row_work());
        assert_eq!(work.rows.len(), 32, "frame {frame}");
        assert_eq!(work.admitted, 512);
        assert!(painted(cx, &entity, id(FIRST + 512)).is_none());
        assert_eq!(
            cx.update(gpui::Window::simulate_next_frame),
            usize::from(frame < 15)
        );
        cx.run_until_parked();
    }
    assert!(cx.update(|_, cx| {
        entity
            .read(cx)
            .renderer
            .measured_row(id(LIST), id(FIRST + 511))
            .measured
    }));
    assert!(cx.update(|_, cx| entity.read(cx).renderer.counters().list_rows) < 20_000);
    Ok(())
}

/// A bad estimate (1pt for 25pt rows) changes an extent with every measurement, so
/// each one recomputes the window's candidate order. Every order, ranked from a full
/// admission or walked out from the viewport, queries the index once per row it
/// considers plus a constant, not once per comparison or cursor step.
#[::core::prelude::v1::test]
fn candidate_orders_query_the_index_once_per_considered_row() -> TestResult {
    const PER_ORDER: usize = 12;
    let mut app = TestAppContext::single();
    let mut window = TestWindow::open(&mut app);
    let (entity, cx) = (window.entity.clone(), &mut window.cx);
    let mut ops = tiny_measured_rows(20_000, 25.0)?;
    if let Some(Op::Create {
        kind: Kind::View(props),
        ..
    }) = ops.first_mut()
    {
        props.list = Some(config(ListAxis::Vertical, 1.0, Some(1000.0))?);
    }
    estimated_commit(cx, &entity, ops, 1.0)?;
    let (mut full, mut partial) = (0, 0);
    for frame in 0..24 {
        if frame == 8 {
            wheel(cx, 9_000.0, false);
        } else if cx.update(gpui::Window::simulate_next_frame) == 0 && frame > 8 {
            break;
        }
        cx.run_until_parked();
        let work = cx.update(|_, cx| entity.read(cx).renderer.candidate_order_work());
        assert!(
            work.prefix_walks <= work.rows + PER_ORDER * work.orders,
            "frame {frame}: {work:?}"
        );
        full += work.full;
        partial += work.orders - work.full;
    }
    assert!(full > 0, "a dense window filled admission");
    assert!(
        partial > 0,
        "a measured window was walked from the viewport"
    );
    Ok(())
}

#[::core::prelude::v1::test]
fn huge_measured_jump_and_evicted_reconstruction_share_the_frame_limit() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = TestWindow::open(&mut app);
    let (entity, cx) = (window.entity.clone(), &mut window.cx);
    estimated_commit(cx, &entity, tiny_measured_rows(50_000, 1.0)?, 1.0)?;
    wheel(cx, 25_000.0, false);
    let computations = cx.update(|_, cx| entity.read(cx).renderer.row_work().rows);
    assert_eq!(computations.len(), 32);
    assert_eq!(computations.first(), Some(&id(FIRST + 25_000)));
    assert!(computations.iter().all(|row| row.get() >= FIRST + 25_000));
    assert_offset(cx, &entity, 25_000.0);
    for _ in 0..4 {
        cx.update(gpui::Window::simulate_next_frame);
        cx.run_until_parked();
        assert!(cx.update(|_, cx| entity.read(cx).renderer.row_work().rows.len()) <= 32);
        assert_offset(cx, &entity, 25_000.0);
    }
    wheel(cx, -25_000.0, false);
    let computations = cx.update(|_, cx| entity.read(cx).renderer.row_work().rows);
    assert_eq!(computations.len(), 32, "definite re-entry costs tokens too");
    assert!(painted(cx, &entity, id(FIRST + 90)).is_none());
    Ok(())
}

#[::core::prelude::v1::test]
fn two_measured_lists_and_a_nested_list_share_tokens_and_rotate() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = TestWindow::open(&mut app);
    let (entity, cx) = (window.entity.clone(), &mut window.cx);
    let mut ops = tiny_measured_rows(1000, 1.0)?;
    for list in [100_000, 200_000] {
        ops.extend([
            view(
                list,
                Props {
                    list: Some(config(ListAxis::Vertical, 1.0, Some(0.0))?),
                    style: Style {
                        shrink: Some(NonNegative::new(0.0)?),
                        ..sized(100.0, 100.0)
                    }
                    .into(),
                    ..Props::default()
                },
            ),
            append(if list == 200_000 { FIRST } else { 0 }, list),
        ]);
        for row in 0..1000 {
            let row_id = list + 1 + row;
            ops.extend([
                view(
                    row_id,
                    Props {
                        style: (sized(100.0, 1.0)).into(),
                        ..Props::default()
                    },
                ),
                append(list, row_id),
            ]);
        }
    }
    cx.update(|_, cx| {
        entity.update(cx, |surface, cx| -> TestResult {
            surface.apply(batch(ops), cx)?;
            for list in [LIST, 100_000, 200_000] {
                surface.renderer.estimate_list(id(list), 1.0);
            }
            cx.notify();
            Ok(())
        })
    })?;
    cx.run_until_parked();
    let first = cx.update(|_, cx| entity.read(cx).renderer.row_work().rows);
    assert_eq!(first.len(), 32);
    assert!(first.contains(&id(FIRST)));
    assert!(first.contains(&id(100_001)));
    assert!(
        first.contains(&id(200_001)),
        "nested anchor gets priority over outer visible work"
    );
    cx.update(gpui::Window::simulate_next_frame);
    cx.run_until_parked();
    let second = cx.update(|_, cx| entity.read(cx).renderer.row_work().rows);
    assert_eq!(second.len(), 32);
    // Each later frame hands the bulk of the visible work to another viewport. The
    // rotation is keyed on the frames the surface has drawn, so which viewport a given
    // frame starts with depends on how many frames came before this commit; only the
    // change from one frame to the next is fixed.
    let list = |rows: &[NodeId]| rows.first().map(|row| row.get() / 1000);
    let mut previous = list(&second);
    // Rotation eventually gives the nested viewport the bulk of the visible work.
    let mut nested_progress = false;
    for _ in 0..4 {
        cx.update(gpui::Window::simulate_next_frame);
        cx.run_until_parked();
        let computations = cx.update(|_, cx| entity.read(cx).renderer.row_work().rows);
        assert!(computations.len() <= 32);
        assert_ne!(list(&computations), previous);
        previous = list(&computations);
        nested_progress |= computations
            .iter()
            .any(|row| (200_002..201_001).contains(&row.get()));
    }
    assert!(nested_progress);
    Ok(())
}

#[::core::prelude::v1::test]
fn focus_destination_precedes_anchor_and_other_visible_rows() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = TestWindow::open(&mut app);
    let (entity, cx) = (window.entity.clone(), &mut window.cx);
    cx.update(|_, cx| {
        entity.update(cx, |surface, cx| -> TestResult {
            surface.apply(batch(tiny_measured_rows(1000, 1.0)?), cx)?;
            surface.renderer.estimate_list(id(LIST), 1.0);
            surface
                .renderer
                .budget_focus(surface.tree(cx), id(FIRST + 90));
            cx.notify();
            Ok(())
        })
    })?;
    cx.run_until_parked();
    let computations = cx.update(|_, cx| entity.read(cx).renderer.row_work().rows);
    assert_eq!(computations.len(), 32);
    assert_eq!(computations.first(), Some(&id(FIRST + 90)));
    assert_eq!(computations.get(1), Some(&id(FIRST)));
    Ok(())
}

#[::core::prelude::v1::test]
fn microscopic_placeholders_have_no_press_targets_and_zero_runs_seek_to_the_end() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = TestWindow::open(&mut app);
    let (entity, cx) = (window.entity.clone(), &mut window.cx);
    estimated_commit(cx, &entity, tiny_measured_rows(50_000, 0.001)?, 0.001)?;
    let work = cx.update(|_, cx| entity.read(cx).renderer.row_work());
    assert_eq!(work.rows.len(), 32);
    assert_eq!(work.admitted, 512);
    assert!(painted(cx, &entity, id(FIRST + 1000)).is_none());
    cx.update(|_, cx| {
        entity.update(cx, |surface, cx| {
            let position = point(px(50.0), px(10.0));
            surface.renderer.press(surface.tree(cx), position);
            assert!(surface.renderer.pressed().is_empty());
            assert!(
                surface
                    .renderer
                    .release(surface.tree(cx), position, true)
                    .target
                    .is_none()
            );
        });
    });
    cx.update(|_, cx| {
        entity.update(cx, |surface, cx| {
            surface
                .renderer
                .zero_row_hints(id(LIST), (0..49_999).map(|row| id(FIRST + row)));
            cx.notify();
        });
    });
    cx.run_until_parked();
    let computations = cx.update(|_, cx| entity.read(cx).renderer.row_work().rows);
    assert_eq!(computations, vec![id(FIRST + 49_999)]);
    Ok(())
}

#[::core::prelude::v1::test]
fn hidden_and_zero_cross_viewports_stop_measurement_continuations() -> TestResult {
    for hidden in [true, false] {
        let mut app = TestAppContext::single();
        let mut window = TestWindow::open(&mut app);
        let (entity, cx) = (window.entity.clone(), &mut window.cx);
        estimated_commit(cx, &entity, tiny_measured_rows(1000, 1.0)?, 1.0)?;
        commit(
            cx,
            &entity,
            vec![Op::Patch {
                id: id(LIST),
                props: if hidden {
                    PropsPatch {
                        hidden: Patch::Set(true),
                        ..PropsPatch::default()
                    }
                } else {
                    PropsPatch {
                        style: Patch::Set((sized(0.0, 100.0)).into()),
                        ..PropsPatch::default()
                    }
                },
            }],
        )?;
        assert!(cx.update(|_, cx| entity.read(cx).renderer.row_work().rows.is_empty()));
        // A callback already queued by the preceding visible frame can still arrive.
        assert_eq!(cx.update(gpui::Window::simulate_next_frame), 1);
        cx.run_until_parked();
        assert_eq!(cx.update(gpui::Window::simulate_next_frame), 0);
    }
    Ok(())
}

#[::core::prelude::v1::test]
fn stale_children_become_placeholders_until_the_new_signature_is_ready() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = TestWindow::open(&mut app);
    let (entity, cx) = (window.entity.clone(), &mut window.cx);
    estimated_commit(cx, &entity, tiny_measured_rows(100, 1.0)?, 1.0)?;
    for _ in 0..3 {
        cx.update(gpui::Window::simulate_next_frame);
        cx.run_until_parked();
    }
    assert!(painted(cx, &entity, id(FIRST + 90)).is_some());
    commit(
        cx,
        &entity,
        vec![Op::Patch {
            id: id(LIST),
            props: PropsPatch {
                style: Patch::Set((sized(150.0, 100.0)).into()),
                ..PropsPatch::default()
            },
        }],
    )?;
    assert_eq!(
        cx.update(|_, cx| entity.read(cx).renderer.row_work().rows.len()),
        32
    );
    assert!(painted(cx, &entity, id(FIRST + 90)).is_none());
    cx.update(|_, cx| {
        entity.update(cx, |surface, cx| {
            let position = point(px(50.0), px(90.5));
            surface.renderer.press(surface.tree(cx), position);
            assert!(surface.renderer.pressed().is_empty());
            assert!(
                surface
                    .renderer
                    .release(surface.tree(cx), position, true)
                    .target
                    .is_none()
            );
        });
    });
    Ok(())
}
