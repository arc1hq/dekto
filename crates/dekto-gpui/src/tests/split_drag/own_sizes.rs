//! A pane's own size and the size it has room for (spl-4). The numbers of three panes of
//! 300, 200 and 400 points are those an `NSSplitView` gave with the same limits and
//! priorities, in windows that were never ordered in, to its whole points.
use super::*;
use dekto_core::{SplitPriority, Style};

/// A pane of `size` points that has at least `min` and holds it with `priority`.
fn held(size: f64, min: f64, priority: u16) -> Props {
    let mut props = pane(size, min, OPEN, false, false);
    let mut declared = props.split_pane.expect("a pane");
    declared.priority = SplitPriority::new(priority).expect("a priority");
    props.view = ViewDeclarations {
        split_pane: Some(declared),
        ..ViewDeclarations::default()
    }
    .into();
    props
}

/// 300 + 1 + 200 + 1 + 400 across 902 points, at least 100, 80 and 150.
fn measured(priorities: [u16; 3]) -> Vec<Op> {
    let [first, second, third] = priorities;
    mount(
        split(Direction::Row, 902.0, 100.0),
        vec![
            held(300.0, 100.0, first),
            held(200.0, 80.0, second),
            held(400.0, 150.0, third),
        ],
    )
}

const EQUAL: [u16; 3] = [250, 250, 249];

/// The columns of the gallery's table as desk-23 found them, across 370 points.
fn columns() -> Vec<Op> {
    mount(
        ruled(Direction::Row, 370.0, 28.0, DividerDrag::Last, 6.0),
        vec![
            held(130.0, 60.0, 250),
            held(65.0, 40.0, 250),
            held(85.0, 50.0, 250),
            held(87.0, 70.0, 249),
        ],
    )
}

impl Window {
    /// The sizes the first `count` panes were laid out at, in whole points.
    fn laid_out(&mut self, count: u64) -> Vec<f64> {
        (FIRST..FIRST + count)
            .map(|node| self.pane(node).expect("a pane").0.round())
            .collect()
    }

    /// Makes the split `width` points wide, and returns `laid_out`.
    fn across(&mut self, width: f64, count: u64) -> Result<Vec<f64>, Box<dyn Error>> {
        self.commit(vec![resize(width, 100.0)])?;
        Ok(self.laid_out(count))
    }
}

/// The one snapshot of `snapshots`, its sizes in whole points.
fn reported(snapshots: &[Snapshot]) -> Vec<f64> {
    let [snapshot] = snapshots else {
        panic!("not one snapshot: {snapshots:?}");
    };
    snapshot.panes.iter().map(|pane| pane.1.round()).collect()
}

#[test]
fn columns_that_a_narrow_window_squeezed_come_back_and_the_app_hears_of_neither() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = Window::new(&mut app, columns())?;
    let own = [130.0, 65.0, 85.0, 87.0];
    assert_eq!(window.laid_out(4), own);
    // The last column gives 17 points, and the others share 130 in proportion to 280.
    assert_eq!(window.across(223.0, 4)?, [60.0, 40.0, 50.0, 70.0]);
    assert_eq!(window.across(303.0, 4)?, [107.0, 53.0, 70.0, 70.0]);
    assert_eq!(window.across(370.0, 4)?, own);
    // Only then does the last one take what is left over.
    assert_eq!(window.across(670.0, 4)?, [130.0, 65.0, 85.0, 387.0]);
    assert!(window.snapshots().is_empty());
    Ok(())
}

#[test]
fn panes_have_the_sizes_appkit_gives_them_by_every_way_to_a_width() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = Window::new(&mut app, measured(EQUAL))?;
    for (width, expected) in [
        (420.0, [161.0, 107.0, 150.0]),
        (902.0, [300.0, 200.0, 400.0]),
        (662.0, [300.0, 200.0, 160.0]),
        (622.0, [282.0, 188.0, 150.0]),
        (420.0, [161.0, 107.0, 150.0]),
        (1200.0, [300.0, 200.0, 698.0]),
        (902.0, [300.0, 200.0, 400.0]),
    ] {
        assert_eq!(window.across(width, 3)?, expected, "{width}");
    }
    // The tiers come back in the reverse order.
    let mut app = TestAppContext::single();
    let mut window = Window::new(&mut app, measured([260, 250, 249]))?;
    for (width, expected) in [
        (500.0, [268.0, 80.0, 150.0]),
        (420.0, [188.0, 80.0, 150.0]),
        (500.0, [268.0, 80.0, 150.0]),
        (602.0, [300.0, 150.0, 150.0]),
        (902.0, [300.0, 200.0, 400.0]),
    ] {
        assert_eq!(window.across(width, 3)?, expected, "{width}");
    }
    Ok(())
}

#[test]
fn a_divider_moved_while_narrow_gives_every_pane_the_size_it_has_on_the_screen() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = Window::new(&mut app, measured(EQUAL))?;
    assert_eq!(window.across(500.0, 3)?, [209.0, 139.0, 150.0]);
    let divider = window.painted(FIRST).expect("painted").right();
    window.press((f32::from(divider), 50.0));
    window.drag((150.0, 50.0));
    assert_eq!(window.laid_out(3), [150.0, 198.0, 150.0]);
    assert_eq!(reported(&window.snapshots()), [150.0, 198.0, 150.0]);
    window.release((150.0, 50.0));
    assert_eq!(reported(&window.snapshots()), [150.0, 198.0, 150.0]);
    assert_eq!(window.across(902.0, 3)?, [150.0, 198.0, 552.0]);
    Ok(())
}

#[test]
fn a_click_on_a_divider_while_narrow_keeps_no_squeeze() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = Window::new(&mut app, measured(EQUAL))?;
    let squeezed = [209.0, 139.0, 150.0];
    assert_eq!(window.across(500.0, 3)?, squeezed);
    let divider = f32::from(window.painted(FIRST).expect("painted").right());
    window.press((divider, 50.0));
    // Along the divider, which moves nothing.
    window.drag((divider, 60.0));
    assert_eq!(window.laid_out(3), squeezed);
    window.release((divider, 60.0));
    assert_eq!(window.laid_out(3), squeezed);
    assert_eq!(reported(&window.snapshots()), [300.0, 200.0, 400.0]);
    assert_eq!(window.across(902.0, 3)?, [300.0, 200.0, 400.0]);
    Ok(())
}

#[test]
fn a_divider_pressed_before_a_resize_moves_its_panes_from_where_they_are() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = Window::new(&mut app, measured(EQUAL))?;
    window.press((300.0, 50.0));
    assert_eq!(window.across(500.0, 3)?, [209.0, 139.0, 150.0]);
    window.drag((200.0, 50.0));
    assert_eq!(window.laid_out(3), [200.0, 148.0, 150.0]);
    window.release((200.0, 50.0));
    Ok(())
}

#[test]
fn a_command_while_narrow_gives_its_pane_that_size_and_the_others_what_they_have() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = Window::new(&mut app, measured(EQUAL))?;
    window.across(500.0, 3)?;
    window.commit(vec![request(SECOND, Some(100.0), None)?])?;
    assert_eq!(window.laid_out(3), [248.0, 100.0, 150.0]);
    assert_eq!(reported(&window.snapshots()), [248.0, 100.0, 150.0]);
    assert_eq!(window.across(902.0, 3)?, [248.0, 100.0, 552.0]);
    // There is no room for this one yet. Nothing moves once its turn is over.
    window.across(500.0, 3)?;
    window.commit(vec![request(FIRST, Some(400.0), None)?])?;
    assert_eq!(window.laid_out(3), [268.0, 80.0, 150.0]);
    assert_eq!(reported(&window.snapshots()), [400.0, 80.0, 150.0]);
    window.commit(vec![redeclare_fill(THIRD)])?;
    assert_eq!(window.laid_out(3), [268.0, 80.0, 150.0]);
    assert_eq!(window.across(902.0, 3)?, [400.0, 80.0, 420.0]);
    Ok(())
}

/// Restyles `node` in a way that moves nothing.
fn redeclare_fill(node: u64) -> Op {
    Op::Patch {
        id: id(node),
        props: PropsPatch {
            style: Patch::Set(
                Style {
                    background: Some(DIVIDER.into()),
                    ..Style::default()
                }
                .into(),
            ),
            ..PropsPatch::default()
        },
    }
}

#[test]
fn a_reset_of_columns_while_narrow_shows_once_there_is_room() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = Window::new(&mut app, columns())?;
    window.press((130.0, 14.0));
    window.drag((90.0, 14.0));
    window.release((90.0, 14.0));
    assert_eq!(window.laid_out(4), [90.0, 65.0, 85.0, 127.0]);
    window.across(223.0, 4)?;
    window.take_events();
    // As the gallery's "Reset widths": every column but the last.
    window.commit(vec![
        request(FIRST, Some(130.0), None)?,
        request(SECOND, Some(65.0), None)?,
        request(THIRD, Some(85.0), None)?,
    ])?;
    assert_eq!(window.laid_out(4), [60.0, 40.0, 50.0, 70.0]);
    assert_eq!(reported(&window.snapshots()), [130.0, 65.0, 85.0, 70.0]);
    assert_eq!(window.across(370.0, 4)?, [130.0, 65.0, 85.0, 87.0]);
    Ok(())
}

#[test]
fn a_drag_that_ends_before_the_next_frame_leaves_the_other_panes_where_they_are() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = Window::new(&mut app, measured([250, 250, 250]))?;
    assert_eq!(window.across(602.0, 3)?, [200.0, 133.0, 267.0]);
    window.press((200.0, 50.0));
    window.cx.update(|window, cx| {
        window.dispatch_event(moved(150.0, 50.0), cx);
        window.dispatch_event(released(150.0, 50.0), cx);
    });
    window.cx.run_until_parked();
    assert_eq!(window.laid_out(3), [150.0, 183.0, 267.0]);
    assert_eq!(reported(&window.snapshots()), [150.0, 183.0, 267.0]);
    Ok(())
}

#[test]
fn a_reset_of_every_column_leaves_the_rest_of_a_wide_window_to_the_last() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = Window::new(&mut app, columns())?;
    window.across(670.0, 4)?;
    let requests = [130.0, 65.0, 85.0, 87.0]
        .into_iter()
        .zip(FIRST..)
        .map(|(width, column)| request(column, Some(width), None))
        .collect::<Result<_, _>>()?;
    window.commit(requests)?;
    let reset = [130.0, 65.0, 85.0, 387.0];
    assert_eq!(window.laid_out(4), reset);
    window.across(500.0, 4)?;
    assert_eq!(window.across(670.0, 4)?, reset);
    Ok(())
}

#[test]
fn a_pane_collapsed_while_narrow_leaves_its_siblings_as_they_are() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = Window::new(&mut app, measured(EQUAL))?;
    window.across(500.0, 3)?;
    window.commit(vec![request(SECOND, None, Some(true))?])?;
    // The lowest takes what the pane left.
    assert_eq!(window.laid_out(1), [209.0]);
    assert_eq!(window.laid_out(3)[2..], [290.0]);
    assert_eq!(reported(&window.snapshots()), [209.0, 200.0, 150.0]);
    window.across(902.0, 3)?;
    assert_eq!(window.laid_out(3)[2..], [692.0]);
    // Collapsed as it is, it changes nothing again.
    window.commit(vec![request(SECOND, None, Some(true))?])?;
    window.across(500.0, 3)?;
    assert!(window.snapshots().is_empty());
    window.across(902.0, 3)?;
    window.commit(vec![request(SECOND, None, Some(false))?])?;
    assert_eq!(window.laid_out(3), [209.0, 200.0, 491.0]);
    Ok(())
}

#[test]
fn a_pane_hidden_while_narrow_changes_no_size_of_its_own_or_its_siblings() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = Window::new(&mut app, measured(EQUAL))?;
    let squeezed = window.across(500.0, 3)?;
    window.commit(vec![hide(SECOND, true)])?;
    // The others return towards their own sizes first.
    assert_eq!(window.laid_out(1), [300.0]);
    assert_eq!(window.laid_out(3)[2..], [199.0]);
    window.commit(vec![hide(SECOND, false)])?;
    assert_eq!(window.laid_out(3), squeezed);
    assert_eq!(window.across(902.0, 3)?, [300.0, 200.0, 400.0]);
    Ok(())
}

#[test]
fn a_pane_expanded_while_narrow_gives_way_with_the_others_and_changes_no_own_size() -> TestResult {
    let collapse = |collapsed| request(SECOND, None, Some(collapsed));
    let mut app = TestAppContext::single();
    let mut window = Window::new(&mut app, measured(EQUAL))?;
    window.commit(vec![collapse(true)?])?;
    window.across(500.0, 3)?;
    window.take_events();
    window.commit(vec![collapse(false)?])?;
    assert_eq!(window.laid_out(3), [209.0, 139.0, 150.0]);
    assert_eq!(reported(&window.snapshots()), [300.0, 200.0, 400.0]);
    // Expanded as it is, it changes nothing again.
    window.commit(vec![collapse(false)?])?;
    assert!(window.snapshots().is_empty());
    assert_eq!(window.across(902.0, 3)?, [300.0, 200.0, 400.0]);
    // Collapsed while narrow, when the others keep what they have.
    window.across(500.0, 3)?;
    window.commit(vec![collapse(true)?])?;
    window.commit(vec![collapse(false)?])?;
    assert_eq!(window.laid_out(3), [178.0, 170.0, 150.0]);
    assert_eq!(window.across(902.0, 3)?, [209.0, 200.0, 491.0]);
    Ok(())
}

#[test]
fn a_squeezed_split_costs_a_commit_and_a_steady_frame_nothing() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = Window::new(&mut app, measured(EQUAL))?;
    window.commit(vec![
        view(65_700, styled(sized(10.0, 10.0))),
        append(0, 65_700),
    ])?;
    window.across(500.0, 3)?;
    let before = window.counters();
    // A style elsewhere has every split look at its panes again.
    window.commit(vec![redeclare_fill(65_700)])?;
    let work = window.counters() - before;
    assert_eq!((work.styled, work.split_computes), (1, 0));
    let before = window.counters();
    window.draw();
    let work = window.counters() - before;
    assert_eq!((work.styled, work.layout_writes), (0, 0));
    // A resize converts no pane while the same tier gives way.
    let before = window.counters();
    window.commit(vec![resize(480.0, 100.0)])?;
    let work = window.counters() - before;
    assert_eq!((work.styled, work.split_computes), (1, 0));
    Ok(())
}

#[test]
fn a_split_without_any_room_gives_its_panes_no_sizes_to_keep() -> TestResult {
    let mut app = TestAppContext::single();
    let mut unsized_pane = plain(0.0);
    let mut declared = unsized_pane.split_pane.expect("a pane");
    declared.default_size = None;
    unsized_pane.view = ViewDeclarations {
        split_pane: Some(declared),
        ..ViewDeclarations::default()
    }
    .into();
    let panes = vec![plain(240.0), unsized_pane];
    let mut window = Window::new(&mut app, mount(split(Direction::Row, 0.0, 100.0), panes))?;
    assert_eq!(window.across(1001.0, 2)?, [240.0, 760.0]);
    assert_eq!(window.across(501.0, 2)?, [120.0, 380.0]);
    assert_eq!(window.across(1001.0, 2)?, [240.0, 760.0]);
    Ok(())
}

#[test]
fn a_pane_reports_its_own_size_within_its_limits() -> TestResult {
    let mut app = TestAppContext::single();
    let panes = vec![plain(200.0), plain(400.0)];
    let mut window = Window::new(&mut app, mount(split(Direction::Row, 601.0, 100.0), panes))?;
    window.commit(vec![redeclare(FIRST, 0.0, 120.0)])?;
    assert_eq!(window.laid_out(2), [120.0, 480.0]);
    assert_eq!(reported(&window.snapshots()), [120.0, 400.0]);
    window.commit(vec![redeclare(FIRST, 0.0, OPEN)])?;
    assert_eq!(window.laid_out(2), [200.0, 400.0]);
    assert_eq!(reported(&window.snapshots()), [200.0, 400.0]);
    Ok(())
}
