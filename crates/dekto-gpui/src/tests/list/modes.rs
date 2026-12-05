//! Switching between fixed and estimated extents, wire-level mode patches and quiet
//! estimated frames.
use super::*;

#[::core::prelude::v1::test]
fn fixed_to_estimated_through_the_seam_and_back_keeps_geometry_and_modes_apart() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = TestWindow::open(&mut app);
    let (entity, cx) = (window.entity.clone(), &mut window.cx);
    commit(cx, &entity, tiny_measured_rows(100, 20.0)?)?;
    wheel(cx, 1_010.0, false);
    assert_eq!(top(cx, &entity, FIRST + 51), Some(10.0));
    let measurements = |cx: &mut gpui::VisualTestContext| {
        cx.update(|_, cx| {
            entity
                .read(cx)
                .renderer
                .measurement_counters()
                .list_measurements
        })
    };
    assert_eq!(measurements(cx), 0);
    // Rows whose intrinsic extent equals the fixed one keep their place.
    cx.update(|_, cx| {
        entity.update(cx, |surface, cx| {
            surface.renderer.estimate_list(id(LIST), 20.0);
            cx.notify();
        });
    });
    cx.run_until_parked();
    settle(cx);
    assert!(measurements(cx) > 0);
    assert_offset(cx, &entity, 1_010.0);
    assert_eq!(top(cx, &entity, FIRST + 51), Some(10.0));
    assert_eq!(cx.update(gpui::Window::simulate_next_frame), 0);
    // Removing list mode clears the estimate; a new list starts fixed at its start.
    for list in [
        Patch::Reset,
        Patch::Set(config(ListAxis::Vertical, 25.0, Some(0.0))?),
    ] {
        commit(
            cx,
            &entity,
            vec![Op::Patch {
                id: id(LIST),
                props: PropsPatch {
                    list: boxed_list_patch(list),
                    ..PropsPatch::default()
                },
            }],
        )?;
    }
    let settled = measurements(cx);
    assert_offset(cx, &entity, 0.0);
    assert_eq!(
        top(cx, &entity, FIRST + 1),
        Some(25.0),
        "the fixed stride, not 20"
    );
    wheel(cx, 500.0, false);
    assert_eq!(top(cx, &entity, FIRST + 21), Some(25.0));
    assert_eq!(measurements(cx), settled, "fixed mode never measures");
    assert_eq!(cx.update(gpui::Window::simulate_next_frame), 0);
    Ok(())
}

#[::core::prelude::v1::test]
fn wire_estimated_modes_measure_reset_and_remove_native_state() -> TestResult {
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
            props.style.height = Some(points(35.0));
            props.style.width = Some(points(50.0));
        }
    }
    commit(cx, &entity, ops)?;
    wheel(cx, 600.0, false);
    let patch = |list| Op::Patch {
        id: id(LIST),
        props: PropsPatch {
            list: boxed_list_patch(list),
            ..PropsPatch::default()
        },
    };
    commit(
        cx,
        &entity,
        vec![patch(Patch::Set(measured_config(
            ListAxis::Vertical,
            20.0,
            0.0,
        )?))],
    )?;
    settle(cx);
    assert_offset(cx, &entity, 0.0);
    assert_eq!(top(cx, &entity, FIRST + 1), Some(35.0));
    cx.update(|_, cx| {
        let renderer = &entity.read(cx).renderer;
        assert_eq!(renderer.estimated_list_count(), 1);
        assert_eq!(
            renderer.measured_row(id(LIST), id(FIRST)).extent.to_bits(),
            35.0_f64.to_bits()
        );
        assert!(renderer.measured_row(id(LIST), id(FIRST)).measured);
        assert!(!renderer.measured_row(id(LIST), id(FIRST + 99)).measured);
    });
    let before = cx.update(|_, cx| entity.read(cx).renderer.counters());
    commit(
        cx,
        &entity,
        vec![patch(Patch::Set(measured_config(
            ListAxis::Vertical,
            60.0,
            0.0,
        )?))],
    )?;
    cx.update(|_, cx| {
        let renderer = &entity.read(cx).renderer;
        assert_eq!(
            renderer.measured_row(id(LIST), id(FIRST)).extent.to_bits(),
            35.0_f64.to_bits()
        );
        assert_eq!(
            f64::to_bits(renderer.measured_row(id(LIST), id(FIRST + 99)).extent),
            60.0_f64.to_bits()
        );
    });
    let edited = cx.update(|_, cx| entity.read(cx).renderer.counters());
    assert_eq!(edited.list_rebuilds, before.list_rebuilds + 1);
    wheel(cx, 300.0, false);
    assert_offset(cx, &entity, 300.0);
    for axis in [ListAxis::Vertical, ListAxis::Horizontal] {
        commit(
            cx,
            &entity,
            vec![patch(Patch::Set(measured_config(axis, 60.0, 10.0)?))],
        )?;
    }
    let after = cx.update(|_, cx| entity.read(cx).renderer.counters());
    assert_eq!(
        after.list_rebuilds, edited.list_rebuilds,
        "overscan and axis preserve the index"
    );
    assert_offset(cx, &entity, 0.0);
    wheel(cx, 300.0, true);
    verify_fixed_and_removed_modes(cx, &entity)
}

fn verify_fixed_and_removed_modes(
    cx: &mut gpui::VisualTestContext,
    entity: &gpui::Entity<Surface>,
) -> TestResult {
    let patch = |list| Op::Patch {
        id: id(LIST),
        props: PropsPatch {
            list: boxed_list_patch(list),
            ..PropsPatch::default()
        },
    };
    commit(
        cx,
        entity,
        vec![patch(Patch::Set(config(
            ListAxis::Vertical,
            25.0,
            Some(0.0),
        )?))],
    )?;
    assert_offset(cx, entity, 0.0);
    assert_eq!(top(cx, entity, FIRST + 1), Some(25.0));
    let measurements = cx.update(|_, cx| {
        entity
            .read(cx)
            .renderer
            .measurement_counters()
            .list_measurements
    });
    wheel(cx, 300.0, false);
    assert_eq!(
        cx.update(|_, cx| entity
            .read(cx)
            .renderer
            .measurement_counters()
            .list_measurements),
        measurements
    );
    commit(
        cx,
        entity,
        vec![patch(Patch::Set(measured_config(
            ListAxis::Vertical,
            20.0,
            0.0,
        )?))],
    )?;
    commit(cx, entity, vec![patch(Patch::Reset)])?;
    assert_eq!(
        cx.update(|_, cx| entity.read(cx).renderer.estimated_list_count()),
        0
    );
    Ok(())
}

/// Quiet frames reuse each estimated window's candidate order and placement; a
/// scroll, a visibility change or a row edit after one is still measured and placed.
#[::core::prelude::v1::test]
fn quiet_estimated_frames_reuse_the_window_and_still_see_every_change() -> TestResult {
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
    let skipped = |cx: &mut gpui::VisualTestContext| {
        cx.update(|_, cx| entity.read(cx).renderer.skipped_placements())
    };
    let redraw = |cx: &mut gpui::VisualTestContext| {
        cx.update(|_, cx| entity.update(cx, |_, cx| cx.notify()));
        cx.run_until_parked();
    };
    assert_eq!(top(cx, &entity, FIRST + 1), Some(40.0));
    let before = skipped(cx);
    redraw(cx);
    // Only the first of the four phases places a settled window.
    assert_eq!(skipped(cx) - before, 3);
    assert_eq!(top(cx, &entity, FIRST + 1), Some(40.0));
    wheel(cx, 1.0, false);
    assert_eq!(top(cx, &entity, FIRST + 1), Some(39.0));
    redraw(cx);
    commit(cx, &entity, vec![hide(FIRST + 1, true)])?;
    assert!(painted(cx, &entity, id(FIRST + 1)).is_none());
    assert_eq!(top(cx, &entity, FIRST + 2), Some(39.0));
    redraw(cx);
    commit(
        cx,
        &entity,
        vec![Op::Patch {
            id: id(FIRST),
            props: PropsPatch {
                style: Patch::Set(
                    (Style {
                        height: Some(points(60.0)),
                        ..Style::default()
                    })
                    .into(),
                ),
                ..PropsPatch::default()
            },
        }],
    )?;
    let row = cx.update(|_, cx| entity.read(cx).renderer.measured_row(id(LIST), id(FIRST)));
    assert!((row.extent - 60.0).abs() < 1e-6);
    assert!(row.measured);
    // The anchor row grew below the offset, so its successors move down.
    assert_eq!(top(cx, &entity, FIRST + 2), Some(59.0));
    Ok(())
}

fn list_config_patch(config: Box<ListConfig>) -> Op {
    Op::Patch {
        id: id(LIST),
        props: PropsPatch {
            list: boxed_list_patch(Patch::Set(config)),
            ..PropsPatch::default()
        },
    }
}

/// An `estimated_item_extent` edit resizes only never-measured rows. Those above the
/// viewport move the leading row, and the keyed anchor keeps every drawn row where
/// it was: the offset absorbs exactly their change.
#[::core::prelude::v1::test]
fn an_estimate_patch_resizes_unmeasured_rows_above_and_keeps_drawn_rows_in_place() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = TestWindow::open(&mut app);
    let (entity, cx) = (window.entity.clone(), &mut window.cx);
    wheeled_wire_estimated_list(cx, &entity)?;
    let before = drawn_rows(cx, &entity);
    let leading = before.first().map(|&(row, _)| row).ok_or("no drawn rows")?;
    let unmeasured_above = (FIRST..leading)
        .filter(|&row| {
            !cx.update(|_, cx| entity.read(cx).renderer.measured_row(id(LIST), id(row)))
                .measured
        })
        .count();
    assert!(unmeasured_above > 0, "the wheel skipped unmeasured rows");
    let offset = anchored_offset(cx, &entity);
    commit(
        cx,
        &entity,
        vec![list_config_patch(measured_config(
            ListAxis::Vertical,
            60.0,
            0.0,
        )?)],
    )?;
    settle(cx);
    assert_eq!(drawn_rows(cx, &entity), before);
    assert_offset(
        cx,
        &entity,
        offset + 40.0 * f64::from(u32::try_from(unmeasured_above)?),
    );
    Ok(())
}

/// An axis patch keeps the index but no measurement: every row, including rows
/// measured far from the new window, holds the declared estimate until it is
/// measured along the new axis.
#[::core::prelude::v1::test]
fn an_axis_patch_resets_every_measured_hint_to_the_declared_estimate() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = TestWindow::open(&mut app);
    let (entity, cx) = (window.entity.clone(), &mut window.cx);
    wheeled_wire_estimated_list(cx, &entity)?;
    let row_state = |cx: &mut gpui::VisualTestContext, row: u64| {
        cx.update(|_, cx| entity.read(cx).renderer.measured_row(id(LIST), id(row)))
    };
    let far: Vec<u64> = (FIRST + 10..FIRST + 100)
        .filter(|&row| row_state(cx, row).measured)
        .collect();
    assert!(
        !far.is_empty(),
        "the wheel measured rows far from the start"
    );
    for &row in &far {
        assert_eq!(row_state(cx, row).extent.to_bits(), 35.0_f64.to_bits());
    }
    let rebuilds = cx.update(|_, cx| entity.read(cx).renderer.counters().list_rebuilds);
    commit(
        cx,
        &entity,
        vec![list_config_patch(measured_config(
            ListAxis::Horizontal,
            20.0,
            0.0,
        )?)],
    )?;
    settle(cx);
    assert_eq!(
        cx.update(|_, cx| entity.read(cx).renderer.counters().list_rebuilds),
        rebuilds
    );
    let offset = cx
        .update(|_, cx| entity.read(cx).renderer.logical_scroll_offset(id(LIST)))
        .ok_or("list scroll state")?;
    assert_eq!(
        (offset.x.to_bits(), offset.y.to_bits()),
        (0, 0),
        "an axis change starts at zero"
    );
    for row in far {
        let state = row_state(cx, row);
        assert_eq!(state.extent.to_bits(), 20.0_f64.to_bits(), "row {row}");
        assert!(!state.measured, "row {row}");
    }
    let state = row_state(cx, FIRST);
    assert!(
        state.measured,
        "the new window is measured along the new axis"
    );
    assert_eq!(state.extent.to_bits(), 50.0_f64.to_bits());
    Ok(())
}

/// The shared row budget covers estimated lists only: a fixed list realizes its
/// whole window in the frame an estimated list spends all 32 tokens.
#[::core::prelude::v1::test]
fn a_fixed_list_realizes_its_whole_window_while_the_measured_budget_is_spent() -> TestResult {
    const FIXED: u64 = 100_000;
    let mut app = TestAppContext::single();
    let mut window = TestWindow::open(&mut app);
    let (entity, cx) = (window.entity.clone(), &mut window.cx);
    let mut ops = tiny_measured_rows(1000, 1.0)?;
    ops.extend([
        view(
            FIXED,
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
        append(0, FIXED),
    ]);
    for row in FIXED + 1..=FIXED + 200 {
        ops.extend([view(row, Props::default()), append(FIXED, row)]);
    }
    estimated_commit(cx, &entity, ops, 1.0)?;
    let spent = cx.update(|_, cx| entity.read(cx).renderer.row_work().rows);
    assert_eq!(spent.len(), 32);
    assert!(
        spent
            .iter()
            .all(|row| (FIRST..FIRST + 1000).contains(&row.get())),
        "fixed rows take no token"
    );
    let window = cx.update(|_, cx| entity.read(cx).renderer.list_window(id(FIXED)));
    assert_eq!(window.len(), 100);
    assert_eq!(
        window.first().map(|row| row.get()),
        Some(FIXED + 1),
        "rows are realized in order from the start"
    );
    Ok(())
}
