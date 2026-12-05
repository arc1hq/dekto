//! The scroll anchor: the first visible row keeps its screen offset across inserts,
//! deletes, moves, hides and patches.
use super::*;

/// 100 rows of 20 points in a 100-point viewport, wheeled 10 points into row 50:
/// row 50 is the anchor, and row 51 is drawn 10 points below the viewport top.
fn anchored_list(app: &mut TestAppContext, style: Style) -> Result<TestWindow, Box<dyn Error>> {
    let mut window = TestWindow::open(app);
    let (entity, cx) = (window.entity.clone(), &mut window.cx);
    let mut ops = rows(100, ListAxis::Vertical, Some(0.0))?;
    if let Some(Op::Create {
        kind: Kind::View(props),
        ..
    }) = ops.first_mut()
    {
        *props.style = style;
    }
    commit(cx, &entity, ops)?;
    wheel(cx, 1_010.0, false);
    assert_offset(cx, &entity, 1_010.0);
    assert_eq!(top(cx, &entity, FIRST + 51), Some(10.0));
    Ok(window)
}

#[::core::prelude::v1::test]
fn prepending_rows_keeps_the_first_visible_row_at_its_screen_offset() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = anchored_list(&mut app, list_style())?;
    let (entity, cx) = (window.entity.clone(), &mut window.cx);
    commit(cx, &entity, insert_rows(90_000, 7, FIRST))?;
    assert_offset(cx, &entity, 1_150.0);
    assert_eq!(top(cx, &entity, FIRST + 51), Some(10.0));
    assert!(painted(cx, &entity, id(90_000)).is_none());
    Ok(())
}

#[::core::prelude::v1::test]
fn deleting_the_anchor_row_keeps_its_successor_in_place() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = anchored_list(&mut app, list_style())?;
    let (entity, cx) = (window.entity.clone(), &mut window.cx);
    commit(cx, &entity, vec![remove(FIRST + 50)])?;
    assert_offset(cx, &entity, 990.0);
    assert_eq!(top(cx, &entity, FIRST + 51), Some(10.0));
    Ok(())
}

#[::core::prelude::v1::test]
fn deleting_the_anchor_and_every_later_row_falls_back_to_its_predecessor() -> TestResult {
    // Padding grows the box to a 200-point viewport, so the unanchored offset (1_010)
    // would stay below the new maximum (1_100).
    let padding = NonNegative::new(200.0)?;
    let zero = NonNegative::new(0.0)?;
    let mut app = TestAppContext::single();
    let mut window = anchored_list(
        &mut app,
        Style {
            padding: Some([zero, zero, padding, zero].into()),
            ..list_style()
        },
    )?;
    let (entity, cx) = (window.entity.clone(), &mut window.cx);
    let mut ops = insert_rows(90_000, 5, FIRST);
    ops.extend((50..100).map(|row| remove(FIRST + row)));
    commit(cx, &entity, ops)?;
    // Row 49 was 30 points above the top. Keeping it there needs offset 1_110, past
    // the end of the shortened content, so the fallback clamps to the maximum.
    assert_offset(cx, &entity, 1_100.0);
    wheel(cx, -25.0, false);
    assert_eq!(top(cx, &entity, FIRST + 49), Some(5.0));
    Ok(())
}

#[::core::prelude::v1::test]
fn moving_rows_from_above_the_anchor_to_the_end_keeps_it_in_place() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = anchored_list(&mut app, list_style())?;
    let (entity, cx) = (window.entity.clone(), &mut window.cx);
    let mut ops: Vec<Op> = (0..5).map(|row| remove(FIRST + row)).collect();
    ops.extend((0..5).map(|row| append(LIST, FIRST + row)));
    commit(cx, &entity, ops)?;
    assert_offset(cx, &entity, 910.0);
    assert_eq!(top(cx, &entity, FIRST + 51), Some(10.0));
    Ok(())
}

#[::core::prelude::v1::test]
fn hiding_and_unhiding_rows_above_the_anchor_keeps_it_in_place() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = anchored_list(&mut app, list_style())?;
    let (entity, cx) = (window.entity.clone(), &mut window.cx);
    let before = cx.update(|_, cx| entity.read(cx).renderer.counters());
    commit(
        cx,
        &entity,
        vec![hide(FIRST + 10, true), hide(FIRST + 11, true)],
    )?;
    assert_offset(cx, &entity, 970.0);
    assert_eq!(top(cx, &entity, FIRST + 51), Some(10.0));
    commit(cx, &entity, vec![hide(FIRST + 10, false)])?;
    assert_offset(cx, &entity, 990.0);
    assert_eq!(top(cx, &entity, FIRST + 51), Some(10.0));
    let after = cx.update(|_, cx| entity.read(cx).renderer.counters());
    assert_eq!(after.list_rebuilds, before.list_rebuilds);
    Ok(())
}

#[::core::prelude::v1::test]
fn hiding_the_anchor_row_keeps_its_successor_in_place() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = anchored_list(&mut app, list_style())?;
    let (entity, cx) = (window.entity.clone(), &mut window.cx);
    // Two commits before one layout: the first hides the successor, which must be
    // undone to find the presented start of row 52, 30 points below the top.
    cx.update(|_, cx| {
        entity.update(cx, |surface, cx| -> TestResult {
            surface.apply(batch(vec![hide(FIRST + 51, true)]), cx)?;
            surface.apply(batch(vec![hide(FIRST + 50, true)]), cx)?;
            Ok(())
        })
    })?;
    assert_offset(cx, &entity, 970.0);
    assert_eq!(top(cx, &entity, FIRST + 52), Some(30.0));
    // Row 48 is now the anchor, 10 points in; row 49 is drawn 10 points down.
    commit(
        cx,
        &entity,
        vec![hide(FIRST + 3, true), hide(FIRST + 48, true)],
    )?;
    assert_offset(cx, &entity, 930.0);
    assert_eq!(top(cx, &entity, FIRST + 49), Some(10.0));
    Ok(())
}

#[::core::prelude::v1::test]
fn a_mixed_batch_restores_once_against_its_final_geometry() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = anchored_list(&mut app, list_style())?;
    let (entity, cx) = (window.entity.clone(), &mut window.cx);
    let mut ops = insert_rows(90_000, 3, FIRST);
    ops.extend([
        remove(FIRST + 20),
        hide(FIRST + 30, true),
        remove(FIRST + 60),
        Op::Insert {
            parent: id(LIST),
            child: id(FIRST + 60),
            before: id(FIRST),
        },
        Op::Patch {
            id: id(LIST),
            props: PropsPatch {
                style: Patch::Set(
                    (Style {
                        gap: Some(NonNegative::new(5.0)?),
                        ..list_style()
                    })
                    .into(),
                ),
                ..PropsPatch::default()
            },
        },
    ]);
    commit(cx, &entity, ops)?;
    // 52 visible rows now precede the anchor, each 25 points with its gap.
    assert_offset(cx, &entity, 1_310.0);
    assert_eq!(top(cx, &entity, FIRST + 51), Some(15.0));
    Ok(())
}

#[::core::prelude::v1::test]
fn a_no_op_batch_changes_no_offset_window_or_index() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = anchored_list(&mut app, list_style())?;
    let (entity, cx) = (window.entity.clone(), &mut window.cx);
    let before = cx.update(|_, cx| entity.read(cx).renderer.counters());
    let window = cx.update(|_, cx| entity.read(cx).renderer.list_window(id(LIST)));
    commit(cx, &entity, Vec::new())?;
    commit(
        cx,
        &entity,
        vec![Op::Patch {
            id: id(LIST),
            props: PropsPatch::default(),
        }],
    )?;
    let after = cx.update(|_, cx| entity.read(cx).renderer.counters());
    assert_eq!(
        anchored_offset(cx, &entity).to_bits(),
        1_010.0_f64.to_bits()
    );
    assert_eq!(after.list_rebuilds, before.list_rebuilds);
    assert_eq!(
        cx.update(|_, cx| entity.read(cx).renderer.list_window(id(LIST))),
        window
    );
    // Nothing was captured, so the next commit anchors to the newest user position.
    wheel(cx, 30.0, false);
    commit(cx, &entity, insert_rows(90_000, 1, FIRST))?;
    assert_offset(cx, &entity, 1_060.0);
    Ok(())
}

#[::core::prelude::v1::test]
fn a_rejected_batch_leaves_offset_and_anchor_untouched() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = anchored_list(&mut app, list_style())?;
    let (entity, cx) = (window.entity.clone(), &mut window.cx);
    let before = cx.update(|_, cx| entity.read(cx).renderer.counters());
    let mut ops = insert_rows(90_000, 7, FIRST);
    ops.push(remove(99_999));
    assert!(commit(cx, &entity, ops).is_err());
    // The surface stops applying after a rejection but keeps drawing and scrolling
    // the last accepted tree, with no index rebuilt or anchor restored for it.
    let after = cx.update(|_, cx| entity.read(cx).renderer.counters());
    assert_eq!(after.list_rebuilds, before.list_rebuilds);
    assert_eq!(
        anchored_offset(cx, &entity).to_bits(),
        1_010.0_f64.to_bits()
    );
    assert_eq!(top(cx, &entity, FIRST + 51), Some(10.0));
    wheel(cx, 5.0, false);
    assert_eq!(
        anchored_offset(cx, &entity).to_bits(),
        1_015.0_f64.to_bits()
    );
    assert_eq!(top(cx, &entity, FIRST + 51), Some(5.0));
    Ok(())
}

#[::core::prelude::v1::test]
fn user_scroll_before_and_after_a_commit_chooses_the_anchor() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = anchored_list(&mut app, list_style())?;
    let (entity, cx) = (window.entity.clone(), &mut window.cx);
    wheel(cx, 7.0, false);
    commit(cx, &entity, insert_rows(90_000, 1, FIRST))?;
    assert_offset(cx, &entity, 1_037.0);
    // A wheel between a commit and its layout moves the presented rows: row 51,
    // then 5 points above the top, is the anchor the layout restores.
    cx.update(|_, cx| {
        entity.update(cx, |surface, cx| -> TestResult {
            surface.apply(batch(insert_rows(90_100, 7, FIRST)), cx)?;
            assert!(
                surface
                    .renderer
                    .scroll(point(px(50.0), px(50.0)), point(px(0.0), px(-8.0)))
            );
            Ok(())
        })
    })?;
    assert_offset(cx, &entity, 1_045.0 + 140.0);
    assert_eq!(top(cx, &entity, FIRST + 52), Some(15.0));
    Ok(())
}

#[::core::prelude::v1::test]
fn ten_thousand_sibling_inserts_rebuild_the_index_once_and_keep_the_anchor() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = anchored_list(&mut app, list_style())?;
    let (entity, cx) = (window.entity.clone(), &mut window.cx);
    let before = cx.update(|_, cx| entity.read(cx).renderer.counters());
    commit(cx, &entity, insert_rows(200_000, 10_000, FIRST))?;
    let after = cx.update(|_, cx| entity.read(cx).renderer.counters());
    assert_eq!(after.list_rebuilds - before.list_rebuilds, 1);
    assert_offset(cx, &entity, 201_010.0);
    assert_eq!(top(cx, &entity, FIRST + 51), Some(10.0));
    Ok(())
}

#[::core::prelude::v1::test]
fn appending_at_the_end_does_not_follow_the_tail() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = anchored_list(&mut app, list_style())?;
    let (entity, cx) = (window.entity.clone(), &mut window.cx);
    wheel(cx, 5_000.0, false);
    assert_offset(cx, &entity, 1_900.0);
    let ops = (90_000..90_010)
        .flat_map(|node| [view(node, Props::default()), append(LIST, node)])
        .collect();
    commit(cx, &entity, ops)?;
    assert_offset(cx, &entity, 1_900.0);
    assert_eq!(top(cx, &entity, FIRST + 99), Some(80.0));
    assert!(painted(cx, &entity, id(90_000)).is_none());
    Ok(())
}

#[::core::prelude::v1::test]
fn an_item_extent_patch_keeps_the_anchor_row_and_its_offset_into_it() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = anchored_list(&mut app, list_style())?;
    let (entity, cx) = (window.entity.clone(), &mut window.cx);
    commit(
        cx,
        &entity,
        vec![Op::Patch {
            id: id(LIST),
            props: PropsPatch {
                list: boxed_list_patch(Patch::Set(config(ListAxis::Vertical, 40.0, Some(0.0))?)),
                ..PropsPatch::default()
            },
        }],
    )?;
    assert_offset(cx, &entity, 2_010.0);
    assert_eq!(top(cx, &entity, FIRST + 51), Some(30.0));
    Ok(())
}

#[::core::prelude::v1::test]
fn the_anchor_survives_commits_while_the_viewport_is_zero() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = anchored_list(&mut app, list_style())?;
    let (entity, cx) = (window.entity.clone(), &mut window.cx);
    let resize = |height| Op::Patch {
        id: id(LIST),
        props: PropsPatch {
            style: Patch::Set((sized(200.0, height)).into()),
            ..PropsPatch::default()
        },
    };
    commit(cx, &entity, vec![resize(0.0)])?;
    commit(cx, &entity, insert_rows(90_000, 5, FIRST))?;
    commit(cx, &entity, vec![resize(100.0)])?;
    assert_offset(cx, &entity, 1_110.0);
    assert_eq!(top(cx, &entity, FIRST + 51), Some(10.0));
    Ok(())
}

#[::core::prelude::v1::test]
fn a_hidden_list_restores_its_anchor_when_shown() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = anchored_list(&mut app, list_style())?;
    let (entity, cx) = (window.entity.clone(), &mut window.cx);
    commit(cx, &entity, vec![hide(LIST, true)])?;
    commit(cx, &entity, insert_rows(90_000, 5, FIRST))?;
    commit(cx, &entity, vec![remove(FIRST + 2)])?;
    commit(cx, &entity, vec![hide(LIST, false)])?;
    assert_offset(cx, &entity, 1_090.0);
    assert_eq!(top(cx, &entity, FIRST + 51), Some(10.0));
    Ok(())
}

#[::core::prelude::v1::test]
fn a_hidden_list_bounds_its_visibility_undo_log_by_its_row_count() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = anchored_list(&mut app, list_style())?;
    let (entity, cx) = (window.entity.clone(), &mut window.cx);
    commit(cx, &entity, vec![hide(LIST, true)])?;
    let edits = |cx: &mut gpui::VisualTestContext| {
        cx.update(|_, cx| entity.read(cx).renderer.pending_visibility_edits(id(LIST)))
    };
    // Hiding the list itself changes none of its rows or geometry.
    assert_eq!(edits(cx), None);
    for toggle in 0..=200 {
        commit(cx, &entity, vec![hide(FIRST + 10, toggle % 2 == 0)])?;
        assert!(edits(cx).is_some_and(|edits| edits <= 100));
    }
    commit(cx, &entity, vec![hide(LIST, false)])?;
    assert_eq!(edits(cx), None);
    assert_offset(cx, &entity, 990.0);
    assert_eq!(top(cx, &entity, FIRST + 51), Some(10.0));
    Ok(())
}

fn move_to_end(node: u64) -> [Op; 2] {
    [remove(node), append(LIST, node)]
}

#[::core::prelude::v1::test]
fn prepending_rows_at_the_start_shows_them() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = TestWindow::open(&mut app);
    let (entity, cx) = (window.entity.clone(), &mut window.cx);
    commit(cx, &entity, rows(100, ListAxis::Vertical, Some(0.0))?)?;
    commit(cx, &entity, insert_rows(90_000, 3, FIRST))?;
    assert_offset(cx, &entity, 0.0);
    assert_eq!(top(cx, &entity, 90_000), Some(0.0));
    assert_eq!(top(cx, &entity, FIRST), Some(60.0));
    // Away from the start the next commit anchors again: row 90_001, 10 points in.
    wheel(cx, 30.0, false);
    commit(cx, &entity, insert_rows(90_100, 2, 90_000))?;
    assert_offset(cx, &entity, 70.0);
    assert_eq!(top(cx, &entity, 90_002), Some(10.0));
    Ok(())
}

#[::core::prelude::v1::test]
fn swapping_the_top_rows_at_the_start_stays_at_the_start() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = TestWindow::open(&mut app);
    let (entity, cx) = (window.entity.clone(), &mut window.cx);
    commit(cx, &entity, rows(100, ListAxis::Vertical, Some(0.0))?)?;
    // Neither row of a swap counts as moved, so only the start rule keeps offset 0.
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
    assert_offset(cx, &entity, 0.0);
    assert_eq!(top(cx, &entity, FIRST + 1), Some(0.0));
    assert_eq!(top(cx, &entity, FIRST), Some(20.0));
    Ok(())
}

#[::core::prelude::v1::test]
fn a_scroll_back_to_the_start_between_commit_and_layout_stays_at_the_start() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = anchored_list(&mut app, list_style())?;
    let (entity, cx) = (window.entity.clone(), &mut window.cx);
    cx.update(|_, cx| {
        entity.update(cx, |surface, cx| -> TestResult {
            surface.apply(batch(insert_rows(90_000, 3, FIRST)), cx)?;
            assert!(
                surface
                    .renderer
                    .scroll(point(px(50.0), px(50.0)), point(px(0.0), px(2_000.0)))
            );
            Ok(())
        })
    })?;
    assert_offset(cx, &entity, 0.0);
    assert_eq!(top(cx, &entity, 90_000), Some(0.0));
    Ok(())
}

#[::core::prelude::v1::test]
fn moving_the_anchor_row_far_down_keeps_its_old_neighbour_in_place() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = anchored_list(&mut app, list_style())?;
    let (entity, cx) = (window.entity.clone(), &mut window.cx);
    commit(cx, &entity, move_to_end(FIRST + 50).into())?;
    // Following row 50 would jump to the end of the list.
    assert_offset(cx, &entity, 990.0);
    assert_eq!(top(cx, &entity, FIRST + 51), Some(10.0));
    assert!(painted(cx, &entity, id(FIRST + 50)).is_none());
    // Row 49 is now the anchor, 10 points in. Moved to the top, it too leaves its
    // successor in place instead of pulling the viewport up after it.
    commit(
        cx,
        &entity,
        vec![
            remove(FIRST + 49),
            Op::Insert {
                parent: id(LIST),
                child: id(FIRST + 49),
                before: id(FIRST),
            },
        ],
    )?;
    assert_offset(cx, &entity, 990.0);
    assert_eq!(top(cx, &entity, FIRST + 51), Some(10.0));
    Ok(())
}

#[::core::prelude::v1::test]
fn a_deleted_anchor_falls_back_past_a_successor_that_moved() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = anchored_list(&mut app, list_style())?;
    let (entity, cx) = (window.entity.clone(), &mut window.cx);
    let mut ops = vec![remove(FIRST + 50)];
    ops.extend(move_to_end(FIRST + 51));
    commit(cx, &entity, ops)?;
    // Row 52 was 30 points below the top and is the first successor that stayed.
    assert_offset(cx, &entity, 970.0);
    assert_eq!(top(cx, &entity, FIRST + 52), Some(30.0));
    Ok(())
}

#[::core::prelude::v1::test]
fn an_overscan_patch_keeps_the_index_and_the_anchor() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = anchored_list(&mut app, list_style())?;
    let (entity, cx) = (window.entity.clone(), &mut window.cx);
    let before = cx.update(|_, cx| entity.read(cx).renderer.counters());
    let window = |cx: &mut gpui::VisualTestContext| {
        cx.update(|_, cx| entity.read(cx).renderer.list_window(id(LIST)).len())
    };
    assert_eq!(window(cx), 6);
    commit(
        cx,
        &entity,
        vec![Op::Patch {
            id: id(LIST),
            props: PropsPatch {
                list: boxed_list_patch(Patch::Set(config(ListAxis::Vertical, 20.0, Some(40.0))?)),
                ..PropsPatch::default()
            },
        }],
    )?;
    let after = cx.update(|_, cx| entity.read(cx).renderer.counters());
    assert_eq!(after.list_rebuilds, before.list_rebuilds);
    // The patch applied: two more rows on each side.
    assert_eq!(window(cx), 10);
    assert_offset(cx, &entity, 1_010.0);
    assert_eq!(top(cx, &entity, FIRST + 51), Some(10.0));
    Ok(())
}

#[::core::prelude::v1::test]
fn a_horizontal_list_anchors_along_its_own_axis() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = TestWindow::open(&mut app);
    let (entity, cx) = (window.entity.clone(), &mut window.cx);
    commit(cx, &entity, rows(100, ListAxis::Horizontal, Some(0.0))?)?;
    wheel(cx, 1_010.0, true);
    let offset = |cx: &mut gpui::VisualTestContext| {
        cx.update(|_, cx| entity.read(cx).renderer.logical_scroll_offset(id(LIST)))
    };
    let left = |cx: &mut gpui::VisualTestContext, node: u64| {
        painted(cx, &entity, id(node)).map(|bounds| f32::from(bounds.left()))
    };
    assert_eq!(offset(cx).map(|offset| offset.x), Some(1_010.0));
    assert_eq!(left(cx, FIRST + 51), Some(10.0));
    let mut ops = insert_rows(90_000, 7, FIRST);
    ops.push(remove(FIRST + 60));
    commit(cx, &entity, ops)?;
    assert_eq!(
        offset(cx).map(|offset| (offset.x, offset.y)),
        Some((1_150.0, 0.0))
    );
    assert_eq!(left(cx, FIRST + 51), Some(10.0));
    commit(cx, &entity, vec![remove(FIRST + 50)])?;
    assert_eq!(offset(cx).map(|offset| offset.x), Some(1_130.0));
    assert_eq!(left(cx, FIRST + 51), Some(10.0));
    Ok(())
}

#[::core::prelude::v1::test]
fn lb14t_hidden_estimated_list_restores_its_anchor_after_edits() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = TestWindow::open(&mut app);
    let (entity, cx) = (window.entity.clone(), &mut window.cx);
    wheeled_wire_estimated_list(cx, &entity)?;
    let before = drawn_rows(cx, &entity);
    assert!(!before.is_empty());
    let offset = anchored_offset(cx, &entity);
    commit(cx, &entity, vec![hide(LIST, true)])?;
    assert!(drawn_rows(cx, &entity).is_empty());
    commit(cx, &entity, insert_rows(90_000, 5, FIRST))?;
    // This row was measured at the origin, unlike the new rows' 20-point hints.
    commit(cx, &entity, vec![remove(FIRST + 2)])?;
    commit(cx, &entity, vec![hide(LIST, false)])?;
    settle(cx);
    assert_offset(cx, &entity, offset + 100.0 - 35.0);
    assert_eq!(drawn_rows(cx, &entity), before);
    Ok(())
}
