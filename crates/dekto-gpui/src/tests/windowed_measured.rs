//! Measured (estimated-extent) windowed lists: remembered extents, anchoring, the
//! shared measurement budgets, remembered-extent caps and range requests.
#![expect(
    clippy::float_cmp,
    reason = "rows and estimates are whole or dyadic points, so float equality is exact by design"
)]
use super::{fixtures::*, *};
use dekto_core::{
    EstimatedItemExtent, ListAxis, ListConfig, ListExtent, Overscan, Patch, PropsPatch,
};

const LIST: u64 = 65_536;
const FIRST: u64 = 65_537;
const OTHER: u64 = 200_000;

fn config(estimate: f64, overscan: f64, windowed: bool) -> Result<ListConfig, Box<dyn Error>> {
    Ok(ListConfig {
        outline: false,
        reorder: false,
        selection: None,
        row_metadata: dekto_core::ListMetadata::default(),
        windowed,
        axis: ListAxis::Vertical,
        extent: ListExtent::Estimated(EstimatedItemExtent::new(estimate)?),
        overscan: Some(Overscan::new(overscan)?),
    })
}

/// A 200 × 100 measured list `list` with `mounted` rows `first..` of `height` points.
fn list(list: u64, first: u64, mounted: u64, height: f64, config: ListConfig) -> Vec<Op> {
    let mut ops = vec![
        view(
            list,
            Props {
                list: Some(Box::new(config)),
                style: sized(200.0, 100.0).into(),
                ..Props::default()
            },
        ),
        append(0, list),
    ];
    for row in first..first + mounted {
        ops.extend([view(row, styled(sized(200.0, height))), append(list, row)]);
    }
    ops
}

fn rows_op(
    count: u32,
    revision: u64,
    runs: &[(u32, u32)],
    splices: &[(u32, u32, u32)],
) -> Result<Op, Box<dyn Error>> {
    rows_op_on(LIST, count, revision, runs, splices)
}

fn rows_op_on(
    list: u64,
    count: u32,
    revision: u64,
    runs: &[(u32, u32)],
    splices: &[(u32, u32, u32)],
) -> Result<Op, Box<dyn Error>> {
    Ok(Op::ListRows(Box::new(dekto_core::ListRowsRequest::new(
        id(list),
        revision,
        count,
        runs.iter()
            .map(|&(start, count)| dekto_core::ListRun { start, count })
            .collect(),
        splices
            .iter()
            .map(|&(at, remove, insert)| dekto_core::ListSplice { at, remove, insert })
            .collect(),
    )?)))
}

/// A windowed measured list of `count` logical rows whose first `mounted` rows are
/// mounted with `height` points each.
fn windowed(
    count: u32,
    mounted: u32,
    height: f64,
    estimate: f64,
    overscan: f64,
) -> Result<Vec<Op>, Box<dyn Error>> {
    let mut ops = list(
        LIST,
        FIRST,
        u64::from(mounted),
        height,
        config(estimate, overscan, true)?,
    );
    ops.push(rows_op(count, 1, &[(0, mounted)], &[(0, 0, count)])?);
    Ok(ops)
}

fn wheel(cx: &mut gpui::VisualTestContext, distance: f32) {
    wheel_at(cx, 50.0, distance);
}

fn wheel_at(cx: &mut gpui::VisualTestContext, y: f32, distance: f32) {
    cx.simulate_event(gpui::ScrollEvent {
        position: point(px(50.0), px(y)),
        delta: gpui::ScrollDelta::Pixels(point(px(0.0), px(-distance))),
        ..Default::default()
    });
}

fn settle(cx: &mut gpui::VisualTestContext) {
    for _ in 0..64 {
        if cx.update(gpui::Window::simulate_next_frame) == 0 {
            return;
        }
        cx.run_until_parked();
    }
    unreachable!("measurement frames must settle");
}

fn offset(cx: &mut gpui::VisualTestContext, entity: &gpui::Entity<Surface>) -> f32 {
    let offset = cx
        .update(|_, cx| entity.read(cx).renderer.scroll_offset(id(LIST)))
        .expect("test list scrolls");
    f32::from(offset.y)
}

fn logical(
    cx: &mut gpui::VisualTestContext,
    entity: &gpui::Entity<Surface>,
    row: u32,
) -> Result<LogicalRowState, Box<dyn Error>> {
    logical_on(cx, entity, LIST, row)
}

fn logical_on(
    cx: &mut gpui::VisualTestContext,
    entity: &gpui::Entity<Surface>,
    list: u64,
    row: u32,
) -> Result<LogicalRowState, Box<dyn Error>> {
    Ok(cx
        .update(|_, cx| entity.read(cx).renderer.logical_row(id(list), row))
        .ok_or("logical row missing")?)
}

fn top(cx: &mut gpui::VisualTestContext, entity: &gpui::Entity<Surface>, node: u64) -> Option<f32> {
    painted(cx, entity, id(node)).map(|bounds| f32::from(bounds.top()))
}

/// Applies `ops` to a fresh surface and draws until measurement settles.
fn start(
    cx: &mut gpui::VisualTestContext,
    entity: &gpui::Entity<Surface>,
    ops: Vec<Op>,
) -> TestResult {
    commit(cx, entity, ops)?;
    settle(cx);
    Ok(())
}

#[::core::prelude::v1::test]
fn content_length_counts_remembered_and_estimated_rows() -> TestResult {
    let mut app = TestAppContext::single();
    let (entity, cx) =
        app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    start(cx, &entity, windowed(1_000, 10, 15.0, 20.0, 200.0)?)?;
    assert_eq!(logical(cx, &entity, 0)?.extent, 15.0);
    assert!(logical(cx, &entity, 9)?.remembered);
    assert_eq!(logical(cx, &entity, 10)?.extent, 20.0);
    assert!(!logical(cx, &entity, 10)?.remembered);
    wheel(cx, 100_000.0);
    // 10 measured rows of 15 and 990 estimated rows of 20, less the viewport.
    assert_eq!(offset(cx, &entity), 10.0 * 15.0 + 990.0 * 20.0 - 100.0);
    Ok(())
}

#[::core::prelude::v1::test]
fn a_remount_reuses_the_remembered_extent_without_an_anchor_jump() -> TestResult {
    let mut app = TestAppContext::single();
    let (entity, cx) =
        app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    start(cx, &entity, windowed(1_000, 20, 15.0, 20.0, 100.0)?)?;
    wheel(cx, 150.0);
    settle(cx);
    assert_eq!(offset(cx, &entity), 150.0);
    let leading = top(cx, &entity, FIRST + 10).ok_or("leading row missing")?;
    let mut unmount: Vec<Op> = (FIRST..FIRST + 5)
        .map(|row| Op::Remove {
            parent: id(LIST),
            child: id(row),
        })
        .collect();
    unmount.push(rows_op(1_000, 1, &[(5, 15)], &[])?);
    commit(cx, &entity, unmount)?;
    settle(cx);
    assert_eq!(logical(cx, &entity, 0)?.extent, 15.0);
    assert!(
        logical(cx, &entity, 0)?.remembered,
        "unmounting keeps the measurement"
    );
    assert_eq!(offset(cx, &entity), 150.0);
    assert_eq!(top(cx, &entity, FIRST + 10), Some(leading));
    let mut remount = Vec::new();
    for row in 0..5 {
        remount.extend([
            view(FIRST + 100 + row, styled(sized(200.0, 15.0))),
            Op::Insert {
                parent: id(LIST),
                child: id(FIRST + 100 + row),
                before: id(FIRST + 5),
            },
        ]);
    }
    remount.push(rows_op(1_000, 1, &[(0, 20)], &[])?);
    commit(cx, &entity, remount)?;
    assert_eq!(offset(cx, &entity), 150.0);
    assert_eq!(top(cx, &entity, FIRST + 10), Some(leading));
    wheel(cx, -150.0);
    settle(cx);
    assert_eq!(offset(cx, &entity), 0.0);
    assert_eq!(top(cx, &entity, FIRST + 100), Some(0.0));
    assert_eq!(top(cx, &entity, FIRST + 5), Some(75.0));
    Ok(())
}

#[::core::prelude::v1::test]
fn an_estimate_edit_touches_no_chunk_and_keeps_remembered_extents() -> TestResult {
    let mut app = TestAppContext::single();
    let (entity, cx) =
        app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    start(cx, &entity, windowed(1_000, 10, 15.0, 20.0, 200.0)?)?;
    let chunks = crate::retained::Renderer::logical_work().chunk_steps;
    commit(
        cx,
        &entity,
        vec![Op::Patch {
            id: id(LIST),
            props: PropsPatch {
                list: Some(Box::new(Patch::Set(config(30.0, 200.0, true)?))),
                ..PropsPatch::default()
            },
        }],
    )?;
    settle(cx);
    assert_eq!(
        crate::retained::Renderer::logical_work().chunk_steps,
        chunks
    );
    assert_eq!(logical(cx, &entity, 9)?.extent, 15.0);
    assert!(logical(cx, &entity, 9)?.remembered);
    assert_eq!(logical(cx, &entity, 500)?.extent, 30.0);
    wheel(cx, 100_000.0);
    assert_eq!(offset(cx, &entity), 10.0 * 15.0 + 990.0 * 30.0 - 100.0);
    Ok(())
}

#[::core::prelude::v1::test]
fn a_measured_correction_above_the_viewport_keeps_visible_content_still() -> TestResult {
    let mut app = TestAppContext::single();
    let (entity, cx) =
        app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    start(cx, &entity, windowed(1_000, 60, 15.0, 20.0, 100.0)?)?;
    wheel(cx, 300.0);
    settle(cx);
    // Rows above the leading row measured 5 points under the estimate as they came
    // into the overscan, and the anchor absorbed each correction.
    let before = offset(cx, &entity);
    assert!((180.0..300.0).contains(&before));
    let visible = top(cx, &entity, FIRST + 25).ok_or("visible row missing")?;
    // Row 15 starts at 225: in the overscan above the viewport.
    commit(
        cx,
        &entity,
        vec![Op::Patch {
            id: id(FIRST + 15),
            props: PropsPatch {
                style: Patch::Set(sized(200.0, 40.0).into()),
                ..PropsPatch::default()
            },
        }],
    )?;
    settle(cx);
    assert_eq!(logical(cx, &entity, 15)?.extent, 40.0);
    assert_eq!(offset(cx, &entity), before + 25.0);
    assert_eq!(top(cx, &entity, FIRST + 25), Some(visible));
    Ok(())
}

#[::core::prelude::v1::test]
fn measurement_budgets_are_shared_with_ordinary_measured_lists() -> TestResult {
    let mut ops = windowed(100, 100, 2.0, 20.0, 0.0)?;
    ops.extend(list(OTHER, OTHER + 1, 100, 2.0, config(20.0, 0.0, false)?));
    let mut app = TestAppContext::single();
    let (entity, cx) =
        app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    let passes = crate::retained::Renderer::logical_work().extent_passes;
    commit(cx, &entity, ops)?;
    let RowWork {
        rows: computations,
        admitted,
    } = cx.update(|_, cx| entity.read(cx).renderer.row_work());
    assert_eq!(computations.len(), 32, "one surface budget per frame");
    assert!(computations.iter().any(|&row| row.get() > OTHER));
    assert!(
        computations
            .iter()
            .any(|&row| (FIRST..OTHER).contains(&row.get()))
    );
    assert!(admitted <= 512);
    // One batched logical write per measurement pass, at most one pass per phase.
    assert!(crate::retained::Renderer::logical_work().extent_passes - passes <= 4);
    for _ in 0..16 {
        let passes = crate::retained::Renderer::logical_work().extent_passes;
        if cx.update(gpui::Window::simulate_next_frame) == 0 {
            break;
        }
        cx.run_until_parked();
        let computations = cx.update(|_, cx| entity.read(cx).renderer.row_work().rows);
        assert!(computations.len() <= 32);
        assert!(crate::retained::Renderer::logical_work().extent_passes - passes <= 4);
    }
    // 512 admitted rows per list, as for ordinary measured lists.
    let mut app = TestAppContext::single();
    let (entity, cx) =
        app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    // 600 one-point rows inside a 700-point window: more candidates than admissions.
    start(cx, &entity, windowed(600, 600, 1.0, 1.0, 600.0)?)?;
    let admitted = cx.update(|_, cx| entity.read(cx).renderer.row_work().admitted);
    assert_eq!(admitted, 512);
    assert!(logical(cx, &entity, 511)?.remembered);
    assert!(!logical(cx, &entity, 512)?.remembered);
    Ok(())
}

#[::core::prelude::v1::test]
fn the_list_cap_evicts_far_extents_and_evicted_mounted_rows_remeasure() -> TestResult {
    let mut app = TestAppContext::single();
    let (entity, cx) =
        app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    start(cx, &entity, windowed(1_000, 200, 15.0, 20.0, 0.0)?)?;
    let chunk = logical(cx, &entity, 0)?.remembered_bytes;
    cx.update(|_, cx| {
        entity.update(cx, |surface, _| {
            surface.renderer.cap_remembered_extents(id(LIST), 2 * chunk);
        });
    });
    for _ in 0..20 {
        wheel(cx, 100.0);
        settle(cx);
    }
    // Entering row 128 densified a third chunk; evicting rows 0..64 gave them back
    // the estimate (5 points more each), which the leading-row anchor absorbed.
    assert_eq!(offset(cx, &entity), 2_000.0 + 64.0 * 5.0);
    let LogicalRowState {
        remembered,
        remembered_bytes: bytes,
        ..
    } = logical(cx, &entity, 0)?;
    assert!(!remembered, "the farthest chunk is evicted");
    assert!(bytes <= 2 * chunk);
    assert!(
        logical(cx, &entity, 135)?.remembered,
        "the viewport's chunk is kept"
    );
    assert_eq!(top(cx, &entity, FIRST + 134), Some(10.0));
    let measured = cx.update(|_, cx| {
        entity
            .read(cx)
            .renderer
            .measurement_counters()
            .list_measurements
    });
    wheel(cx, -100_000.0);
    settle(cx);
    assert_eq!(offset(cx, &entity), 0.0);
    assert_eq!(logical(cx, &entity, 0)?.extent, 15.0);
    assert!(logical(cx, &entity, 0)?.remembered);
    assert_eq!(top(cx, &entity, FIRST), Some(0.0));
    assert_eq!(top(cx, &entity, FIRST + 6), Some(90.0));
    assert!(
        cx.update(|_, cx| entity
            .read(cx)
            .renderer
            .measurement_counters()
            .list_measurements)
            >= measured + 7
    );
    Ok(())
}

#[::core::prelude::v1::test]
fn estimated_windowed_lists_request_ranges_from_remembered_geometry() -> TestResult {
    let mut window = crate::headless::Headless::new()?;
    let mut ops = list(LIST, FIRST, 10, 5.0, config(10.0, 100.0, true)?);
    ops.push(rows_op(1_000, 1, &[(0, 10)], &[(0, 0, 1_000)])?);
    window.handle().submit(batch(ops))?;
    window.apply_next()?;
    let ranges: Vec<_> = window
        .take_events()
        .into_iter()
        .filter_map(|event| match event.kind {
            EventKind::ListRange(range) => Some(range),
            _ => None,
        })
        .collect();
    // The rest reservoir reaches 2.25 viewports past the viewport: 325 points, which
    // is 10 rows of 5 then 28 estimated rows of 10 (the estimate alone gives 33).
    assert_eq!(
        ranges
            .iter()
            .map(|range| (range.start(), range.end()))
            .collect::<Vec<_>>(),
        vec![(0, 38)]
    );
    Ok(())
}

#[::core::prelude::v1::test]
fn the_surface_cap_evicts_far_extents_of_other_lists_not_the_active_window() -> TestResult {
    let mut app = TestAppContext::single();
    let (entity, cx) =
        app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    let mut ops = windowed(1_000, 200, 15.0, 20.0, 0.0)?;
    ops.extend(list(OTHER, OTHER + 1, 200, 15.0, config(20.0, 0.0, true)?));
    ops.push(rows_op_on(OTHER, 1_000, 1, &[(0, 200)], &[(0, 0, 1_000)])?);
    start(cx, &entity, ops)?;
    for _ in 0..20 {
        wheel(cx, 100.0);
        settle(cx);
    }
    // The first list remembers three chunks, the second one.
    for row in [0, 70, 135] {
        assert!(logical(cx, &entity, row)?.remembered, "row {row}");
    }
    assert!(!logical_on(cx, &entity, OTHER, 70)?.remembered);
    let cap = logical(cx, &entity, 0)?.remembered_bytes
        + logical_on(cx, &entity, OTHER, 0)?.remembered_bytes;
    crate::retained::Renderer::cap_surface_remembered_extents(cap);
    // The second list densifies its second chunk, which takes the surface over a cap
    // that held exactly what both lists remembered.
    for _ in 0..10 {
        wheel_at(cx, 150.0, 100.0);
        settle(cx);
    }
    assert!(
        logical_on(cx, &entity, OTHER, 0)?.remembered,
        "the active list keeps its rows"
    );
    assert!(logical_on(cx, &entity, OTHER, 70)?.remembered);
    assert!(
        !logical(cx, &entity, 0)?.remembered,
        "the other list's farthest chunk goes"
    );
    assert!(
        logical(cx, &entity, 0)?.remembered_bytes
            + logical_on(cx, &entity, OTHER, 0)?.remembered_bytes
            <= cap
    );
    Ok(())
}

#[::core::prelude::v1::test]
fn no_commit_copies_the_logical_index() -> TestResult {
    let mut app = TestAppContext::single();
    let (entity, cx) =
        app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    start(cx, &entity, windowed(1_000, 10, 15.0, 20.0, 0.0)?)?;
    wheel(cx, 40.0);
    settle(cx);
    let at = offset(cx, &entity);
    let snapshots = crate::retained::Renderer::logical_snapshots();
    // A range answer: ten more rows mounted, every logical row as it was. Copying
    // the index here would cost O(remembered chunks) on every mount.
    let mut mount: Vec<Op> = (FIRST + 10..FIRST + 20)
        .flat_map(|row| [view(row, styled(sized(200.0, 15.0))), append(LIST, row)])
        .collect();
    mount.push(rows_op(1_000, 1, &[(0, 20)], &[])?);
    commit(cx, &entity, mount)?;
    settle(cx);
    assert_eq!(crate::retained::Renderer::logical_snapshots(), snapshots);
    assert_eq!(offset(cx, &entity), at);
    assert!(logical(cx, &entity, 3)?.remembered);
    // Hiding and unhiding a row above the anchor collapses and restores one logical
    // row, and an estimate patch changes every unmeasured one. Each edits the rows in
    // place, and the restore reads what it needs before the edit, without a copy.
    for hidden in [true, false] {
        commit(
            cx,
            &entity,
            vec![Op::Patch {
                id: id(FIRST),
                props: PropsPatch {
                    hidden: Patch::Set(hidden),
                    ..Default::default()
                },
            }],
        )?;
        settle(cx);
        assert_eq!(crate::retained::Renderer::logical_snapshots(), snapshots);
        assert_eq!(offset(cx, &entity), if hidden { at - 15.0 } else { at });
    }
    commit(
        cx,
        &entity,
        vec![Op::Patch {
            id: id(LIST),
            props: PropsPatch {
                list: Some(Box::new(Patch::Set(config(35.0, 0.0, true)?))),
                ..Default::default()
            },
        }],
    )?;
    settle(cx);
    assert_eq!(crate::retained::Renderer::logical_snapshots(), snapshots);
    assert_eq!(offset(cx, &entity), at);
    // Splices renumber logical rows, and the restore reads what it needs before
    // they apply too: an append after the end, a prepend of two rows above the
    // anchor (each at the 35-point estimate), and the removal of both.
    for (count, revision, mounted, splice, moved) in [
        (1_001, 2, 0, (1_000, 0, 1), 0.0),
        (1_003, 3, 2, (0, 0, 2), 70.0),
        (1_001, 4, 0, (0, 2, 0), 0.0),
    ] {
        commit(
            cx,
            &entity,
            vec![rows_op(count, revision, &[(mounted, 20)], &[splice])?],
        )?;
        settle(cx);
        assert_eq!(crate::retained::Renderer::logical_snapshots(), snapshots);
        assert_eq!(offset(cx, &entity), at + moved);
    }
    Ok(())
}

#[::core::prelude::v1::test]
fn an_axis_change_forgets_remembered_extents_of_unmounted_rows() -> TestResult {
    let mut app = TestAppContext::single();
    let (entity, cx) =
        app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    start(cx, &entity, windowed(1_000, 10, 15.0, 20.0, 200.0)?)?;
    let mut unmount: Vec<Op> = (FIRST + 5..FIRST + 10)
        .map(|row| Op::Remove {
            parent: id(LIST),
            child: id(row),
        })
        .collect();
    unmount.push(rows_op(1_000, 1, &[(0, 5)], &[])?);
    commit(cx, &entity, unmount)?;
    assert_eq!(
        logical(cx, &entity, 7)?,
        LogicalRowState {
            extent: 15.0,
            remembered: true,
            remembered_bytes: logical(cx, &entity, 7)?.remembered_bytes,
        }
    );
    let mut horizontal = config(20.0, 200.0, true)?;
    horizontal.axis = ListAxis::Horizontal;
    commit(
        cx,
        &entity,
        vec![Op::Patch {
            id: id(LIST),
            props: PropsPatch {
                list: Some(Box::new(Patch::Set(horizontal))),
                ..PropsPatch::default()
            },
        }],
    )?;
    settle(cx);
    let LogicalRowState {
        extent, remembered, ..
    } = logical(cx, &entity, 7)?;
    assert_eq!((extent, remembered), (20.0, false));
    assert_eq!(
        logical(cx, &entity, 0)?.extent,
        200.0,
        "mounted rows remeasure across"
    );
    Ok(())
}

#[::core::prelude::v1::test]
fn million_row_lists_reach_the_tail_and_anchor_beyond_the_old_cap() -> TestResult {
    use dekto_core::{ItemExtent, NonNegative};
    for measured in [false, true] {
        let mut app = TestAppContext::single();
        let (entity, cx) =
            app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
        let mut configuration = config(25.0, 100.0, true)?;
        if !measured {
            configuration.extent = ListExtent::Fixed(ItemExtent::new(25.0)?);
        }
        let mut ops = list(LIST, FIRST, 4, 25.0, configuration);
        if let Some(Op::Create {
            kind: Kind::View(props),
            ..
        }) = ops.first_mut()
        {
            props.style.padding = Some([NonNegative::new(3.0)?; 4].into());
        }
        ops.push(rows_op(
            1_000_000,
            1,
            &[(999_996, 4)],
            &[(0, 0, 1_000_000)],
        )?);
        start(cx, &entity, ops)?;
        wheel(cx, 30_000_000.0);
        settle(cx);
        let exact_offset = cx
            .update(|_, cx| entity.read(cx).renderer.logical_scroll_offset(id(LIST)))
            .ok_or("list offset missing")?
            .y;
        assert_eq!(exact_offset, 25_000_006.0 - 100.0);
        assert_eq!(top(cx, &entity, FIRST + 3), Some(72.0));
        // A same-sized prepend keeps the keyed row at the same device position.
        let before = top(cx, &entity, FIRST + 2).ok_or("anchor missing")?;
        commit(
            cx,
            &entity,
            vec![rows_op(1_000_001, 2, &[(999_997, 4)], &[(0, 0, 1)])?],
        )?;
        settle(cx);
        let after = top(cx, &entity, FIRST + 2).ok_or("anchor lost")?;
        assert!((before - after).abs() <= 0.5);
    }
    Ok(())
}

#[::core::prelude::v1::test]
fn maximum_logical_content_keeps_the_end_indicator_in_its_track() -> TestResult {
    for measured in [false, true] {
        let mut app = TestAppContext::single();
        let (entity, cx) = app.add_active_window_view(|window, cx| {
            window.set_scale_factor(1.0);
            surface(Rc::new(|_| {}), window, cx)
        });
        let mut configuration = config(dekto_core::MAX_MAGNITUDE, 100.0, true)?;
        if !measured {
            configuration.extent =
                ListExtent::Fixed(dekto_core::ItemExtent::new(dekto_core::MAX_MAGNITUDE)?);
        }
        let mut ops = list(LIST, FIRST, 0, 25.0, configuration);
        ops.push(rows_op(1 << 24, 1, &[], &[(0, 0, 1 << 24)])?);
        start(cx, &entity, ops)?;
        wheel(cx, 1.0e15);
        let offset = cx
            .update(|_, cx| entity.read(cx).renderer.logical_scroll_offset(id(LIST)))
            .ok_or("list offset missing")?
            .y;
        assert_eq!(offset, 281_474_976_710_656.0 - 100.0);
        let bar = cx
            .update(|window, _| {
                window
                    .painted_quads()
                    .into_iter()
                    .find(|quad| quad.bounds.size.width.0 == 6.0)
                    .map(|quad| quad.bounds)
            })
            .ok_or("indicator missing")?;
        assert!(bar.top().0.is_finite());
        assert!(bar.bottom().0.is_finite());
        assert!(bar.top().0 >= 2.0);
        assert!(bar.bottom().0 <= 98.0);
    }
    Ok(())
}
