use super::{LeanRows, lean_list, uniform_extent, wrapped_list, wrapped_text};
use crate::headless::{EstimatedApplyError, Headless};
use std::error::Error;
use tansy_core::{MAX_NODES, MAX_OPS, NodeId, Op};

type TestResult = Result<(), Box<dyn Error>>;

fn created(list: &super::ScrollList) -> usize {
    list.batches
        .iter()
        .flat_map(|batch| &batch.ops)
        .filter(|op| matches!(op, Op::Create { .. }))
        .count()
}

#[test]
fn large_benchmark_lists_fit_core_limits() -> TestResult {
    let root = NodeId::new(0)?;
    let lean = lean_list(50_000, root, 0, &LeanRows::new(uniform_extent))?;
    assert_eq!(created(&lean), 50_001);
    let wrapped = wrapped_list(20_000, root, 0)?;
    assert_eq!(created(&wrapped), 60_001);
    for list in [&lean, &wrapped] {
        assert!(created(list) < MAX_NODES);
        assert!(list.batches.iter().all(|batch| batch.ops.len() <= MAX_OPS));
    }
    Ok(())
}

#[test]
fn wrapped_rows_carry_distinct_deterministic_text() {
    assert_eq!(wrapped_text(3), wrapped_text(3));
    let lengths: std::collections::HashSet<_> =
        (0..8).map(|row| wrapped_text(row).len() / 64).collect();
    assert!(lengths.len() >= 3, "rows wrap to different line counts");
}

fn mount(window: &mut Headless, list: &super::ScrollList, estimate: f64) -> TestResult {
    let (final_batch, earlier) = list.batches.split_last().ok_or("a batch")?;
    for batch in earlier {
        window.handle().submit(batch.clone())?;
        window.apply_next()?;
    }
    window.handle().submit(final_batch.clone())?;
    window.apply_next_estimated(list.viewport, estimate)?;
    Ok(())
}

#[test]
fn uniform_estimated_window_is_ready_after_one_continuation() -> TestResult {
    let mut window = Headless::new()?;
    let list = lean_list(2_000, window.root(), 0, &LeanRows::new(uniform_extent))?;
    let before = window.frames();
    mount(&mut window, &list, 25.0)?;
    assert_eq!(window.frames(), before + 1);
    let first = window.list_window(list.viewport).ok_or("list state")?;
    assert!(first.estimated);
    assert_eq!(first.computations, 32, "one frame's shared budget");
    assert_eq!(window.next_frame(), 1);
    assert_eq!(window.next_frame(), 0, "ready after one continuation");
    let ready = window.list_window(list.viewport).ok_or("list state")?;
    // 480 viewport points plus one viewport of overscan below the top.
    assert_eq!(
        (ready.measured, ready.realized, ready.candidates),
        (39, 39, 39)
    );
    assert_eq!(ready.computations, 39);
    Ok(())
}

#[test]
fn zero_cross_estimated_list_never_requests_a_continuation() -> TestResult {
    let mut window = Headless::new()?;
    let list = lean_list(
        100,
        window.root(),
        0,
        &LeanRows {
            cross: Some(0.0),
            focusable: true,
            ..LeanRows::new(uniform_extent)
        },
    )?;
    mount(&mut window, &list, 25.0)?;
    assert_eq!(window.next_frame(), 0);
    window.native_key_frame("tab");
    assert_eq!(window.next_frame(), 0, "focus inside schedules no work");
    let state = window.list_window(list.viewport).ok_or("list state")?;
    assert_eq!(
        (state.realized, state.candidates, state.computations),
        (0, 0, 0)
    );
    Ok(())
}

#[test]
fn estimated_selection_rejects_bad_estimates_and_non_lists() -> TestResult {
    let mut window = Headless::new()?;
    let list = lean_list(10, window.root(), 0, &LeanRows::new(uniform_extent))?;
    for estimate in [0.0, -1.0, f64::NAN, f64::INFINITY, 1.0e9] {
        assert!(matches!(
            window.apply_next_estimated(list.viewport, estimate),
            Err(EstimatedApplyError::Estimate(_))
        ));
    }
    for batch in &list.batches {
        window.handle().submit(batch.clone())?;
    }
    let row = *list.rows.first().ok_or("a row")?;
    assert!(matches!(
        window.apply_next_estimated(row, 25.0),
        Err(EstimatedApplyError::NotList(id)) if id == row
    ));
    let state = window.list_window(list.viewport).ok_or("list state")?;
    assert!(!state.estimated, "the commit applied but stayed fixed");
    assert!(matches!(
        window.apply_next_estimated(list.viewport, 25.0),
        Err(EstimatedApplyError::Apply(_))
    ));
    Ok(())
}

fn range(
    list: NodeId,
    revision: u64,
    rows: (u32, u32),
    pin: Option<u32>,
) -> Result<Vec<tansy_core::Event>, Box<dyn Error>> {
    Ok(vec![tansy_core::Event {
        node: list,
        kind: tansy_core::EventKind::ListRange(tansy_core::ListRange::new(
            revision, rows.0, rows.1, pin,
        )?),
    }])
}

/// The list's children and the rows the responder says are mounted, in order.
fn list_children(window: &mut Headless, list: &super::WindowedList) -> (Vec<NodeId>, Vec<NodeId>) {
    let children = window.inspect(|tree| {
        tree.get(list.list)
            .map(|node| node.children().map(tansy_core::NodeRef::id).collect())
            .unwrap_or_default()
    });
    (children, list.responder.mounted().collect())
}

fn apply(window: &mut Headless, batch: tansy_core::Batch) -> TestResult {
    window.handle().submit(batch)?;
    window.apply_next()?;
    Ok(())
}

#[test]
fn windowed_responder_commits_the_requested_window_in_child_order() -> TestResult {
    let mut window = Headless::new()?;
    let mut shape = super::windowed_lists(
        1_000,
        1,
        window.root(),
        0,
        super::WindowedExtent::Fixed(25.0),
    )?
    .pop()
    .ok_or("a list")?;
    apply(&mut window, shape.batch.clone())?;
    let list = shape.list;
    shape.responder.observe(&range(list, 1, (10, 20), None)?);
    apply(&mut window, shape.responder.answer()?.ok_or("an answer")?)?;
    let (children, mounted) = list_children(&mut window, &shape);
    assert_eq!(children.len(), 10);
    assert_eq!(children, mounted);
    let kept = mounted.get(5..).ok_or("kept rows")?.to_vec();
    // Overlapping window with a pin past its end: rows 15..20 keep their views,
    // 5..15 are inserted before them and the pin is appended as a second run.
    shape
        .responder
        .observe(&range(list, 1, (5, 20), Some(400))?);
    apply(&mut window, shape.responder.answer()?.ok_or("an answer")?)?;
    let (children, mounted) = list_children(&mut window, &shape);
    assert_eq!(children, mounted);
    assert_eq!(children.len(), 16);
    assert_eq!(children.get(10..15).ok_or("kept rows")?, kept.as_slice());
    let runs = window.inspect(|tree| tree.list_rows(list).map(|rows| rows.mounted().to_vec()));
    assert_eq!(
        runs,
        Some(vec![
            tansy_core::ListRun {
                start: 5,
                count: 15
            },
            tansy_core::ListRun {
                start: 400,
                count: 1
            },
        ])
    );
    let stats = shape.responder.stats();
    assert_eq!((stats.created, stats.destroyed), (16, 0));
    // Moving on destroys rows 5..18 and the pin, keeps 18..20 and appends 20..30.
    let kept = children.get(13..15).ok_or("kept rows")?.to_vec();
    shape.responder.observe(&range(list, 1, (18, 30), None)?);
    apply(&mut window, shape.responder.answer()?.ok_or("an answer")?)?;
    let (children, mounted) = list_children(&mut window, &shape);
    assert_eq!(children, mounted);
    assert_eq!(children.get(..2).ok_or("kept rows")?, kept.as_slice());
    assert_eq!(children.len(), 12);
    let stats = shape.responder.stats();
    assert_eq!((stats.created, stats.destroyed, stats.answers), (26, 14, 3));
    assert_eq!(window.inspect(|tree| tree.nodes().count()), 1 + 1 + 12);
    Ok(())
}

#[test]
fn windowed_responder_ignores_what_js_ignores_and_keeps_only_the_latest_post() -> TestResult {
    let mut window = Headless::new()?;
    let mut shape = super::windowed_lists(
        1_000,
        1,
        window.root(),
        0,
        super::WindowedExtent::Fixed(25.0),
    )?
    .pop()
    .ok_or("a list")?;
    apply(&mut window, shape.batch.clone())?;
    let list = shape.list;
    let responder = &mut shape.responder;
    responder.hold(true);
    responder.observe(&range(list, 1, (0, 10), None)?);
    responder.observe(&range(list, 1, (30, 40), None)?);
    assert!(responder.answer()?.is_none(), "held");
    assert!(responder.pending());
    responder.hold(false);
    apply(&mut window, responder.answer()?.ok_or("the latest post")?)?;
    assert!(
        !responder.pending(),
        "one delivery takes the only pending post"
    );
    assert_eq!(responder.first_mounted(), Some(30));
    for ignored in [
        range(list, 1, (30, 40), None)?,
        range(list, 2, (0, 10), None)?,
        range(list, 1, (995, 1_000), Some(1_000))?,
    ] {
        responder.observe(&ignored);
        assert!(responder.answer()?.is_none());
    }
    let other = NodeId::new(9)?;
    responder.observe(&range(other, 1, (0, 10), None)?);
    assert!(
        !responder.pending(),
        "another node's request is not this list's"
    );
    let stats = responder.stats();
    assert_eq!((stats.posts, stats.deliveries, stats.answers), (5, 4, 1));
    Ok(())
}

#[test]
fn windowed_responder_prepend_maps_the_window_and_bumps_the_revision() -> TestResult {
    let mut window = Headless::new()?;
    let mut shape =
        super::windowed_lists(100, 1, window.root(), 0, super::WindowedExtent::Fixed(25.0))?
            .pop()
            .ok_or("a list")?;
    apply(&mut window, shape.batch.clone())?;
    let list = shape.list;
    shape.responder.observe(&range(list, 1, (40, 50), None)?);
    apply(&mut window, shape.responder.answer()?.ok_or("an answer")?)?;
    apply(&mut window, shape.responder.prepend(1_000)?)?;
    assert_eq!(shape.responder.count(), 1_100);
    assert_eq!(shape.responder.first_mounted(), Some(1_040));
    let revision = window.inspect(|tree| {
        tree.list_rows(list)
            .map(tansy_core::ListRowsState::revision)
    });
    assert_eq!(revision, Some(2));
    shape.responder.observe(&range(list, 1, (0, 10), None)?);
    assert!(shape.responder.answer()?.is_none(), "stale after the edit");
    assert!(
        shape.responder.prepend(tansy_core::MAX_LIST_COUNT).is_err(),
        "count past the cap"
    );
    assert_eq!(
        shape.responder.count(),
        1_100,
        "a failed edit changes nothing"
    );
    Ok(())
}
