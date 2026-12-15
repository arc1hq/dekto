//! Windowed lists: JS-mounted runs at their logical positions, placeholders, and the
//! native row-range requests.
use super::*;

fn windowed_rows_op(
    count: u32,
    revision: u64,
    runs: &[(u32, u32)],
    edits: &[(u32, u32, u32)],
) -> Result<Op, Box<dyn Error>> {
    Ok(Op::ListRows(Box::new(dekto_core::ListRowsRequest::new(
        id(LIST),
        revision,
        count,
        runs.iter()
            .map(|&(start, count)| dekto_core::ListRun { start, count })
            .collect(),
        edits
            .iter()
            .map(|&(at, remove, insert)| dekto_core::ListSplice { at, remove, insert })
            .collect(),
    )?)))
}

fn windowed_fixture(count: u32, runs: &[(u32, u32)]) -> Result<Vec<Op>, Box<dyn Error>> {
    let mounted = runs.iter().map(|&(_, count)| u64::from(count)).sum();
    let mut ops = rows(mounted, ListAxis::Vertical, Some(0.0))?;
    if let Some(Op::Create {
        kind: Kind::View(props),
        ..
    }) = ops.first_mut()
    {
        if let Some(list) = props.list.as_mut() {
            list.windowed = true;
            list.extent = dekto_core::ListExtent::Fixed(ItemExtent::new(10.0)?);
        }
        props.press = true;
    }
    ops.push(windowed_rows_op(count, 1, runs, &[(0, 0, count)])?);
    Ok(ops)
}

#[::core::prelude::v1::test]
fn windowed_million_rows_place_runs_and_leave_placeholders_inert() -> TestResult {
    for runs in [
        vec![(500_000, 50)],
        vec![(500_000, 2), (500_005, 3)],
        vec![(500_000, 2), (500_002, 3)],
    ] {
        let mut app = TestAppContext::single();
        let mut window = TestWindow::open(&mut app);
        let (entity, cx) = (window.entity.clone(), &mut window.cx);
        commit(cx, &entity, windowed_fixture(1_000_000, &runs)?)?;
        assert!(painted(cx, &entity, id(FIRST)).is_none());
        assert_eq!(
            cx.update(|_, cx| entity.read(cx).renderer.derived_nodes()),
            2
        );
        crate::retained::Renderer::take_windowed_span_work();
        let before = cx.update(|_, cx| entity.read(cx).renderer.measurement_counters().child_reads);
        wheel(cx, 5_000_000.0, false);
        assert!(crate::retained::Renderer::take_windowed_span_work() <= 22);
        assert!(
            cx.update(|_, cx| entity.read(cx).renderer.measurement_counters().child_reads) - before
                <= 10
        );
        assert_eq!(
            painted(cx, &entity, id(FIRST))
                .ok_or("middle run missing")?
                .top(),
            px(0.0)
        );
        let next_run_slot = u64::from(runs.first().ok_or("run missing")?.1);
        if let Some(&(start, _)) = runs.get(1) {
            assert_eq!(
                painted(cx, &entity, id(FIRST + next_run_slot))
                    .ok_or("second run missing")?
                    .top(),
                px(f32::from(u16::try_from(start - 500_000)?) * 10.0)
            );
        }
        wheel(cx, -1_000.0, false);
        assert!(painted(cx, &entity, id(FIRST)).is_none());
        assert_eq!(
            cx.update(|_, cx| entity
                .read(cx)
                .renderer
                .hit_regions_at(point(px(50.0), px(50.0)))),
            vec![id(LIST)]
        );
        wheel(cx, 20_000_000.0, false);
        assert_eq!(list_offset(cx, &entity).y, px(9_999_900.0));
    }
    Ok(())
}

#[::core::prelude::v1::test]
fn windowed_splices_anchor_and_rebind_the_same_mounted_nodes() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = TestWindow::open(&mut app);
    let (entity, cx) = (window.entity.clone(), &mut window.cx);
    commit(cx, &entity, windowed_fixture(1_000, &[(100, 50)])?)?;
    wheel(cx, 1_025.0, false);
    let before = painted(cx, &entity, id(FIRST + 3)).ok_or("anchor row missing")?;
    commit(
        cx,
        &entity,
        vec![windowed_rows_op(1_010, 2, &[(110, 50)], &[(0, 0, 10)])?],
    )?;
    assert_eq!(list_offset(cx, &entity).y, px(1_125.0));
    assert_eq!(painted(cx, &entity, id(FIRST + 3)), Some(before));
    commit(
        cx,
        &entity,
        vec![windowed_rows_op(1_005, 3, &[(105, 50)], &[(0, 5, 0)])?],
    )?;
    assert_eq!(list_offset(cx, &entity).y, px(1_075.0));
    assert_eq!(painted(cx, &entity, id(FIRST + 3)), Some(before));
    Ok(())
}

#[::core::prelude::v1::test]
fn windowed_hidden_rows_uncollapse_when_the_binding_unmounts_them() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = TestWindow::open(&mut app);
    let (entity, cx) = (window.entity.clone(), &mut window.cx);
    commit(cx, &entity, windowed_fixture(100, &[(0, 10)])?)?;
    commit(
        cx,
        &entity,
        vec![Op::Patch {
            id: id(FIRST + 2),
            props: PropsPatch {
                hidden: Patch::Set(true),
                ..Default::default()
            },
        }],
    )?;
    assert_eq!(
        painted(cx, &entity, id(FIRST + 3))
            .ok_or("visible row missing")?
            .top(),
        px(20.0)
    );
    // Rebind the same core children away from the collapsed logical row.
    commit(
        cx,
        &entity,
        vec![windowed_rows_op(100, 1, &[(10, 10)], &[])?],
    )?;
    wheel(cx, 10_000.0, false);
    assert_eq!(list_offset(cx, &entity).y, px(890.0));
    // The hidden child now collapses row 12; unmount all children to recover it too.
    let mut ops = vec![windowed_rows_op(100, 1, &[], &[])?];
    for slot in 0..10 {
        ops.push(Op::Remove {
            parent: id(LIST),
            child: id(FIRST + slot),
        });
        ops.push(Op::Destroy {
            id: id(FIRST + slot),
        });
    }
    commit(cx, &entity, ops)?;
    wheel(cx, 10_000.0, false);
    assert_eq!(list_offset(cx, &entity).y, px(900.0));
    Ok(())
}

#[::core::prelude::v1::test]
fn windowed_toggle_and_extent_mode_changes_reset_offset() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = TestWindow::open(&mut app);
    let (entity, cx) = (window.entity.clone(), &mut window.cx);
    commit(cx, &entity, windowed_fixture(1_000, &[(0, 50)])?)?;
    wheel(cx, 200.0, false);
    let mut ordinary = config(ListAxis::Vertical, 10.0, Some(0.0))?;
    commit(
        cx,
        &entity,
        vec![Op::Patch {
            id: id(LIST),
            props: PropsPatch {
                list: Some(Box::new(Patch::Set(*ordinary.clone()))),
                ..Default::default()
            },
        }],
    )?;
    assert_eq!(list_offset(cx, &entity).y, px(0.0));
    wheel(cx, 100.0, false);
    ordinary.windowed = true;
    commit(
        cx,
        &entity,
        vec![
            Op::Patch {
                id: id(LIST),
                props: PropsPatch {
                    list: Some(Box::new(Patch::Set(*ordinary.clone()))),
                    ..Default::default()
                },
            },
            windowed_rows_op(1_000, 1, &[(0, 50)], &[(0, 0, 1_000)])?,
        ],
    )?;
    assert_eq!(list_offset(cx, &entity).y, px(0.0));
    wheel(cx, 100.0, false);
    ordinary.extent =
        dekto_core::ListExtent::Estimated(dekto_core::EstimatedItemExtent::new(10.0)?);
    commit(
        cx,
        &entity,
        vec![Op::Patch {
            id: id(LIST),
            props: PropsPatch {
                list: Some(Box::new(Patch::Set(*ordinary.clone()))),
                ..Default::default()
            },
        }],
    )?;
    assert_eq!(list_offset(cx, &entity).y, px(0.0));
    wheel(cx, 10_000.0, false);
    // Measured windowed content spans all 1,000 logical rows, not the 50 mounted ones.
    assert!(list_offset(cx, &entity).y > px(5_000.0));
    ordinary.extent = dekto_core::ListExtent::Fixed(ItemExtent::new(10.0)?);
    commit(
        cx,
        &entity,
        vec![Op::Patch {
            id: id(LIST),
            props: PropsPatch {
                list: Some(Box::new(Patch::Set(*ordinary))),
                ..Default::default()
            },
        }],
    )?;
    assert_eq!(list_offset(cx, &entity).y, px(0.0));
    Ok(())
}

#[::core::prelude::v1::test]
fn windowed_focus_reveals_mounted_rows_at_their_logical_position() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = TestWindow::open(&mut app);
    let (entity, cx) = (window.entity.clone(), &mut window.cx);
    commit(cx, &entity, windowed_fixture(1_000_000, &[(500_000, 50)])?)?;
    assert_eq!(tab(cx, &entity), vec![id(FIRST)]);
    assert_eq!(list_offset(cx, &entity).y, px(4_999_910.0));
    assert_eq!(
        painted(cx, &entity, id(FIRST))
            .ok_or("focused row missing")?
            .top(),
        px(90.0)
    );
    Ok(())
}

#[::core::prelude::v1::test]
fn windowed_multiple_commits_before_layout_restore_each_splice() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = TestWindow::open(&mut app);
    let (entity, cx) = (window.entity.clone(), &mut window.cx);
    commit(cx, &entity, windowed_fixture(1_000, &[(100, 50)])?)?;
    wheel(cx, 1_025.0, false);
    let first = batch(vec![windowed_rows_op(
        1_010,
        2,
        &[(110, 50)],
        &[(0, 0, 10)],
    )?]);
    let second = batch(vec![windowed_rows_op(
        1_005,
        3,
        &[(105, 50)],
        &[(0, 5, 0)],
    )?]);
    cx.update(|_, cx| {
        entity.update(cx, |surface, cx| {
            surface.apply(first, cx)?;
            surface.apply(second, cx)
        })
    })?;
    assert_eq!(list_offset(cx, &entity).y, px(1_075.0));
    assert_eq!(
        painted(cx, &entity, id(FIRST + 3))
            .ok_or("anchor row missing")?
            .top(),
        px(5.0)
    );
    Ok(())
}

#[::core::prelude::v1::test]
fn windowed_hidden_row_above_viewport_keeps_visible_content_still() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = TestWindow::open(&mut app);
    let (entity, cx) = (window.entity.clone(), &mut window.cx);
    commit(cx, &entity, windowed_fixture(1_000, &[(90, 50)])?)?;
    wheel(cx, 1_025.0, false);
    let before = painted(cx, &entity, id(FIRST + 13)).ok_or("anchor row missing")?;
    commit(
        cx,
        &entity,
        vec![Op::Patch {
            id: id(FIRST),
            props: PropsPatch {
                hidden: Patch::Set(true),
                ..Default::default()
            },
        }],
    )?;
    assert_eq!(list_offset(cx, &entity).y, px(1_015.0));
    assert_eq!(painted(cx, &entity, id(FIRST + 13)), Some(before));
    Ok(())
}

#[::core::prelude::v1::test]
fn windowed_fixed_extent_edits_preserve_the_logical_anchor() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = TestWindow::open(&mut app);
    let (entity, cx) = (window.entity.clone(), &mut window.cx);
    commit(cx, &entity, windowed_fixture(1_000, &[(100, 50)])?)?;
    wheel(cx, 1_025.0, false);
    let mut list = *config(ListAxis::Vertical, 20.0, Some(0.0))?;
    list.windowed = true;
    commit(
        cx,
        &entity,
        vec![Op::Patch {
            id: id(LIST),
            props: PropsPatch {
                list: Some(Box::new(Patch::Set(list))),
                ..Default::default()
            },
        }],
    )?;
    assert_eq!(list_offset(cx, &entity).y, px(2_045.0));
    assert_eq!(
        painted(cx, &entity, id(FIRST + 3))
            .ok_or("resized row missing")?
            .top(),
        px(15.0)
    );
    Ok(())
}

fn request_apply(window: &mut crate::headless::Headless, ops: Vec<Op>) -> TestResult {
    window.handle().submit(batch(ops))?;
    window.apply_next()?;
    Ok(())
}

fn request_window(ops: Vec<Op>) -> Result<crate::headless::Headless, Box<dyn Error>> {
    let mut window = crate::headless::Headless::new()?;
    window.handle().submit(batch(ops))?;
    window.apply_next()?;
    Ok(window)
}

fn ranges(window: &mut crate::headless::Headless) -> Vec<dekto_core::ListRange> {
    window
        .take_events()
        .into_iter()
        .filter_map(|event| match event.kind {
            EventKind::ListRange(range) => {
                assert_eq!(event.node, id(LIST));
                assert_eq!(
                    event.kind.delivery(),
                    dekto_core::Delivery::Latest(dekto_core::Channel::Range)
                );
                assert_eq!(event.kind.priority(), dekto_core::Priority::Continuous);
                Some(range)
            }
            _ => None,
        })
        .collect()
}

#[::core::prelude::v1::test]
fn windowed_requests_are_symmetric_at_rest_and_require_viewport_travel() -> TestResult {
    let mut window = request_window(windowed_fixture(10_000, &[])?)?;
    let initial = ranges(&mut window);
    assert_eq!(initial.len(), 1);
    assert_eq!(
        (
            initial.first().ok_or("initial range")?.start(),
            initial.first().ok_or("initial range")?.end()
        ),
        (0, 33)
    );
    for _ in 0..99 {
        window.scroll_at((50.0, 50.0), 0.0, -1.0);
        assert!(ranges(&mut window).is_empty());
    }
    window.scroll_at((50.0, 50.0), 0.0, -1.0);
    assert_eq!(ranges(&mut window).len(), 1);
    for _ in 0..5 {
        window.render_pass();
    }
    assert!(ranges(&mut window).is_empty());
    assert_eq!(window.next_frame(), 0, "requests must not schedule frames");
    Ok(())
}

#[::core::prelude::v1::test]
fn windowed_stalled_fling_obeys_rate_bound_and_latest_channel() -> TestResult {
    let mut window = request_window(windowed_fixture(100_000, &[])?)?;
    let mut pending = None;
    let mut posts = 0;
    for frame in 0..=200 {
        if frame != 0 {
            window.scroll_at((50.0, 50.0), 0.0, -17.0);
        }
        for range in ranges(&mut window) {
            posts += 1;
            // A stalled consumer keeps only the newest Range-channel value.
            pending = Some(range);
        }
    }
    assert!(posts > 1);
    assert!(posts <= 200 * 17 / 100 + 1);
    assert!(pending.ok_or("pending latest request")?.start() > 300);
    Ok(())
}

#[::core::prelude::v1::test]
fn windowed_requests_recheck_rows_revision_and_never_repeat_identical_need() -> TestResult {
    let mut window = request_window(windowed_fixture(1_000, &[])?)?;
    assert_eq!(ranges(&mut window).len(), 1);
    request_apply(
        &mut window,
        vec![windowed_rows_op(1_001, 2, &[], &[(1_000, 0, 1)])?],
    )?;
    let changed = ranges(&mut window);
    assert_eq!(changed.len(), 1);
    assert_eq!(changed.first().ok_or("revision range")?.revision(), 2);
    for _ in 0..10 {
        window.render_pass();
    }
    assert!(ranges(&mut window).is_empty());
    Ok(())
}

#[::core::prelude::v1::test]
fn windowed_requests_pause_while_hidden_and_reset_on_show() -> TestResult {
    for ancestor in [false, true] {
        let mut ops = windowed_fixture(1_000, &[])?;
        if ancestor {
            ops.retain(|op| !matches!(op, Op::Append { parent, child } if *parent == id(0) && *child == id(LIST)));
            ops.extend([
                view(90_000, Props::default()),
                append(0, 90_000),
                append(90_000, LIST),
            ]);
        }
        let mut window = request_window(ops)?;
        assert_eq!(ranges(&mut window).len(), 1);
        let target = if ancestor { 90_000 } else { LIST };
        request_apply(
            &mut window,
            vec![Op::Patch {
                id: id(target),
                props: PropsPatch {
                    hidden: Patch::Set(true),
                    ..PropsPatch::default()
                },
            }],
        )?;
        for _ in 0..3 {
            window.render_pass();
        }
        assert!(ranges(&mut window).is_empty());
        request_apply(
            &mut window,
            vec![Op::Patch {
                id: id(target),
                props: PropsPatch {
                    hidden: Patch::Set(false),
                    ..PropsPatch::default()
                },
            }],
        )?;
        assert_eq!(ranges(&mut window).len(), 1);
    }
    Ok(())
}

#[::core::prelude::v1::test]
fn windowed_requests_reset_on_large_viewport_and_config_changes() -> TestResult {
    let mut window = request_window(windowed_fixture(10_000, &[])?)?;
    assert_eq!(ranges(&mut window).len(), 1);
    request_apply(
        &mut window,
        vec![Op::Patch {
            id: id(LIST),
            props: PropsPatch {
                style: Patch::Set(
                    Style {
                        width: Some(points(200.0)),
                        height: Some(points(160.0)),
                        ..Style::default()
                    }
                    .into(),
                ),
                ..PropsPatch::default()
            },
        }],
    )?;
    assert_eq!(ranges(&mut window).len(), 1);
    let mut changed = *config(ListAxis::Vertical, 10.0, Some(5.0))?;
    changed.windowed = true;
    request_apply(
        &mut window,
        vec![Op::Patch {
            id: id(LIST),
            props: PropsPatch {
                list: Some(Box::new(Patch::Set(changed))),
                ..PropsPatch::default()
            },
        }],
    )?;
    assert_eq!(ranges(&mut window).len(), 1);
    Ok(())
}

#[::core::prelude::v1::test]
fn windowed_requests_cap_tiny_rows_and_keep_viewport_before_reservoir() -> TestResult {
    let mut ops = windowed_fixture(100_000, &[])?;
    if let Some(Op::Create {
        kind: Kind::View(props),
        ..
    }) = ops.first_mut()
        && let Some(list) = props.list.as_mut()
    {
        list.extent = dekto_core::ListExtent::Fixed(ItemExtent::new(1.0)?);
    }
    let mut window = request_window(ops)?;
    ranges(&mut window);
    window.scroll_at((50.0, 50.0), 0.0, -1_000.0);
    let requests = ranges(&mut window);
    let range = requests.first().ok_or("jump request")?;
    assert!(range.end() - range.start() <= dekto_core::MAX_REQUEST_ROWS);
    assert!(range.start() <= 1_000 && range.end() >= 1_100);
    assert_eq!((range.start(), range.end()), (888, 1_400));
    Ok(())
}

#[::core::prelude::v1::test]
fn windowed_requests_pin_focused_subtrees_and_trim_after_jump() -> TestResult {
    let mut ops = windowed_fixture(10_000, &[(0, 1)])?;
    ops.extend([
        view(
            90_000,
            Props {
                focusable: true.into(),
                ..Props::default()
            },
        ),
        append(FIRST, 90_000),
    ]);
    let mut window = request_window(ops)?;
    ranges(&mut window);
    window.focus_steps(2, false);
    window.scroll_at((50.0, 50.0), 0.0, -5_000.0);
    let requests = ranges(&mut window);
    assert_eq!(requests.len(), 1);
    assert_eq!(requests.first().ok_or("range request")?.focus(), Some(0));
    assert!(requests.first().ok_or("range request")?.start() > 400);
    request_apply(
        &mut window,
        vec![Op::Patch {
            id: id(90_000),
            props: PropsPatch {
                hidden: Patch::Set(true),
                ..PropsPatch::default()
            },
        }],
    )?;
    let unpinned = ranges(&mut window);
    assert_eq!(unpinned.len(), 1, "focus changes bypass the travel gate");
    assert_eq!(unpinned.first().ok_or("unpin request")?.focus(), None);
    Ok(())
}

#[::core::prelude::v1::test]
fn ordinary_lists_do_not_request_rows_and_estimated_windowed_lists_do() -> TestResult {
    let mut ordinary = request_window(rows(10, ListAxis::Vertical, None)?)?;
    assert!(ranges(&mut ordinary).is_empty());
    let mut ops = windowed_fixture(1_000, &[(0, 10)])?;
    if let Some(Op::Create {
        kind: Kind::View(props),
        ..
    }) = ops.first_mut()
        && let Some(list) = props.list.as_mut()
    {
        list.extent =
            dekto_core::ListExtent::Estimated(dekto_core::EstimatedItemExtent::new(10.0)?);
    }
    let mut estimated = request_window(ops)?;
    estimated.scroll_at((50.0, 50.0), 0.0, -50.0);
    assert!(!ranges(&mut estimated).is_empty());
    Ok(())
}

#[::core::prelude::v1::test]
fn windowed_requests_trim_fully_covered_reservoirs_after_jumps() -> TestResult {
    let mut window = request_window(windowed_fixture(1_000, &[(0, 1_000)])?)?;
    // There are no missing rows: only trimming can cause these posts.
    assert_eq!(ranges(&mut window).len(), 1);
    window.scroll_at((50.0, 50.0), 0.0, -2_000.0);
    let requests = ranges(&mut window);
    assert_eq!(requests.len(), 1);
    assert_eq!(
        (
            requests.first().ok_or("range request")?.start(),
            requests.first().ok_or("range request")?.end()
        ),
        (185, 240)
    );
    Ok(())
}

#[::core::prelude::v1::test]
fn windowed_rest_reservoir_is_symmetric_away_from_origin() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = TestWindow::open(&mut app);
    let events = window.events.clone();
    let (entity, cx) = (window.entity.clone(), &mut window.cx);
    commit(cx, &entity, windowed_fixture(10_000, &[(500, 1)])?)?;
    events.borrow_mut().clear();
    tab(cx, &entity);
    let recorded = events.borrow();
    let range = recorded
        .iter()
        .find_map(|event| match event.kind {
            EventKind::ListRange(range) => Some(range),
            _ => None,
        })
        .ok_or("focus reveal requests a resting reservoir")?;
    assert_eq!((range.start(), range.end()), (468, 524));
    Ok(())
}

#[::core::prelude::v1::test]
fn windowed_reverse_requests_prioritize_rows_ahead_and_do_not_post_on_small_reversals() -> TestResult
{
    let mut ops = windowed_fixture(100_000, &[])?;
    if let Some(Op::Create {
        kind: Kind::View(props),
        ..
    }) = ops.first_mut()
        && let Some(list) = props.list.as_mut()
    {
        list.extent = dekto_core::ListExtent::Fixed(ItemExtent::new(1.0)?);
    }
    let mut window = request_window(ops)?;
    ranges(&mut window);
    window.scroll_at((50.0, 50.0), 0.0, -2_000.0);
    assert_eq!(ranges(&mut window).len(), 1);
    window.scroll_at((50.0, 50.0), 0.0, 1.0);
    assert!(ranges(&mut window).is_empty());
    window.scroll_at((50.0, 50.0), 0.0, 999.0);
    let requests = ranges(&mut window);
    assert_eq!(requests.len(), 1);
    assert_eq!(
        (
            requests.first().ok_or("range request")?.start(),
            requests.first().ok_or("range request")?.end()
        ),
        (700, 1_212)
    );
    Ok(())
}
