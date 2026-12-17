//! The same for a list whose rows are all mounted (lst-10). Native hears of every row that
//! changes, but measures only so many in a frame: while it looks through the empty ones, those
//! it has not got to are as tall to it as they were.
use super::*;

/// How many rows such a list has. It takes 25 frames to look through them.
pub(super) const ROWS: usize = 800;

/// A list of measured rows that are all mounted.
pub(super) const fn reading(estimate: f64) -> Reading {
    Reading {
        windowed: false,
        estimate: Some(estimate),
    }
}

/// The list is empty for `frames` frames, and shows nothing.
#[track_caller]
fn empty_for(late: &mut Late, frames: usize) {
    late.resize(0..late.feed.rows.len(), |_| 0.0);
    assert!(late.deliver());
    for _ in 1..frames {
        assert!(late.feed.window.step(16) > 0, "it has looked through them");
    }
    assert_eq!(late.feed.read_row(), None);
}

/// It stayed with the rows that it had got to. Those before them took no room as far as it
/// knew, also where it stands at its start, and so they came back above them, frame by frame.
#[gpui::test]
fn a_list_filled_while_it_looks_through_empty_rows_starts_at_the_edge_it_keeps(
    app: &mut TestAppContext,
) {
    for frames in [1, 6, 18] {
        each(app, reading, |mut late, context| {
            empty_for(&mut late, frames);
            fill(&mut late, &format!("{context}, {frames} frames later"));
        });
    }
}

#[gpui::test]
fn the_frame_of_the_fill_shows_the_rows_at_that_edge(app: &mut TestAppContext) {
    for sticks in [false, true] {
        let mut late = filled(app, reading(60.0), sticks, Place::End);
        empty_for(&mut late, 10);
        late.resize(0..ROWS, |_| 50.0);
        assert!(late.deliver());
        let rows = if sticks { ROWS - 5..ROWS } else { 0..5 };
        for (row, top) in rows.zip([0.0, 50.0, 100.0, 150.0, 200.0]) {
            let painted = Some((top, top + 50.0));
            assert_eq!(
                late.feed.painted(row),
                painted,
                "sticks {sticks}: row {row}"
            );
        }
    }
}

#[gpui::test]
fn a_list_that_opens_with_empty_rows_starts_at_its_edge_once_they_fill(app: &mut TestAppContext) {
    let mut feed = Feed::closed(app, reading(60.0));
    feed.open(&[0.0; ROWS], false, Vec::new());
    let mut late = Late::new(feed);
    for _ in 0..8 {
        assert!(late.feed.window.step(16) > 0);
    }
    fill(&mut late, "opened empty");
}

/// The first rows to come back are not those where the list is, and the row that its edge
/// begins with has no content. Each of them is the anchor of a phase that is over by then.
#[gpui::test]
fn rows_that_stay_empty_do_not_keep_it_from_its_edge(app: &mut TestAppContext) {
    for (place, sticks) in [(Place::Middle, false), (Place::End, true)] {
        for frames in [1, 6, 18] {
            let mut late = filled(app, reading(60.0), sticks, place);
            empty_for(&mut late, frames);
            let empty = |row: usize| matches!(row % 5, 0 | 4);
            late.resize(0..ROWS, |row| if empty(row) { 0.0 } else { 60.0 });
            assert!(late.deliver());
            let context = format!("{place:?}, {frames} frames");
            for _ in 0..40 {
                let fault = late.misplaced(sticks, 1..ROWS - 2);
                assert_eq!(fault, None, "{context}");
                late.feed.window.step(16);
            }
            late.rest();
            late.assert_shown(&context);
            let first = late.feed.read_row().map(|(row, _)| row);
            assert_eq!(first, Some(if sticks { ROWS - 8 } else { 1 }), "{context}");
        }
    }
}

/// The commit of the fill resizes the list and the measured row it is in, so the list has not
/// got its size when it goes back. Its place until then is what the commit kept.
#[gpui::test]
fn a_list_in_a_row_that_is_resized_with_it_goes_back_too(app: &mut TestAppContext) {
    let mut late = filled(app, reading(100.0), false, Place::Middle);
    into_measured_row(&mut late);
    empty_for(&mut late, 6);
    late.resize(0..ROWS, lines);
    let shorter = super::super::super::scroll_requests::resize(LIST, 100.0, 200.0);
    late.send_along(vec![shorter]);
    assert!(late.deliver());
    assert_eq!(late.feed.offset().to_bits(), 0.0_f64.to_bits());
    fill(&mut late, "in a measured row");
}

/// The list stays with the one row that gets its content, at rest and while it looks through
/// the others.
#[gpui::test]
fn one_row_that_comes_back_is_shown_where_it_is(app: &mut TestAppContext) {
    let mut late = filled(app, reading(100.0), false, Place::Middle);
    empty_for(&mut late, 8);
    let nearest = ROWS / 2 + 10;
    late.resize(nearest..nearest + 1, |_| 60.0);
    late.rest();
    late.assert_shown("one row");
    let shown = Some((nearest, (0.0, 60.0)));
    assert_eq!(late.feed.read_row(), shown);
    for _ in 0..3 {
        late.resize(nearest..nearest + 1, |_| 0.0);
        assert!(late.deliver());
        assert_eq!(late.feed.read_row(), None);
        late.resize(nearest..nearest + 1, |_| 60.0);
        assert!(late.deliver());
        assert_eq!(late.feed.read_row(), shown);
        late.rest();
        late.assert_shown("one row that came back");
    }
}

/// A list that opened in its middle shows nothing while the rows from there on are empty, as it
/// has measured none of those before them. One row that comes back does not mean that all do.
#[gpui::test]
fn one_row_that_comes_back_does_not_take_the_list_to_its_edge(app: &mut TestAppContext) {
    let mut feed = Feed::closed(app, reading(60.0));
    feed.open(&[], false, Vec::new());
    let mut late = Late::new(feed);
    late.edit(0, 0, &[60.0; ROWS]);
    late.send_along(vec![to_row(400)]);
    late.rest();
    late.resize(300..ROWS, |_| 0.0);
    assert!(late.deliver());
    for _ in 0..4 {
        assert!(late.feed.window.step(16) > 0);
    }
    assert_eq!(late.feed.read_row(), None);
    late.resize(410..411, |_| 60.0);
    assert!(late.deliver());
    late.rest();
    late.assert_shown("one row of those that were empty");
    let (first, _) = late.feed.read_row().unwrap();
    assert!((290..=410).contains(&first), "it went to row {first}");
}

/// Some rows get empty and their content back. The others were there all along, and the reader
/// stays with them.
#[gpui::test]
fn a_list_of_which_some_rows_were_empty_stays_where_it_is(app: &mut TestAppContext) {
    let mut late = filled(app, reading(60.0), false, Place::Start);
    // It has measured each of them.
    while late.feed.offset() < 40_000.0 {
        late.wheel(-200.0);
        late.rest();
    }
    let (row, place) = late.feed.read_row().unwrap();
    for frames in [1, 3] {
        // More of them than the window has, and more than a frame measures.
        late.resize(row..row + 60, |_| 0.0);
        assert!(late.deliver());
        for _ in 1..frames {
            late.feed.window.step(16);
        }
        late.resize(row..row + 60, lines);
        assert!(late.deliver());
        late.rest();
        late.assert_shown("some rows");
        let (now, _) = late.feed.read_row().unwrap();
        assert!(
            (row..=row + 60).contains(&now),
            "{now}, from {row} at {place:?}"
        );
    }
}

/// Rows that have no content until it is loaded do not take the reader from where they are,
/// not even if the first ones have changed meanwhile and the list has not measured that.
#[gpui::test]
fn rows_that_load_where_the_reader_went_stay_there(app: &mut TestAppContext) {
    for changed in [false, true] {
        let mut heights = [0.0; ROWS];
        heights[..40].fill(60.0);
        let mut feed = Feed::closed(app, reading(60.0));
        feed.open(&heights, false, Vec::new());
        let mut late = Late::new(feed);
        late.wheel(-20_000.0);
        late.feed.window.step(16);
        if changed {
            late.resize(0..40, |_| 80.0);
            assert!(late.deliver());
        }
        late.feed.window.step(16);
        assert_eq!(late.feed.read_row(), None);
        late.resize(40..ROWS, |_| 60.0);
        assert!(late.deliver());
        let first = late.feed.read_row().map(|(row, _)| row);
        assert!(first.is_some_and(|row| row > 200), "{changed}: {first:?}");
        late.rest();
        late.assert_shown("loaded");
        let rests = late.feed.read_row().map(|(row, _)| row);
        assert!(rests.is_some_and(|row| row > 200), "{changed}: {rests:?}");
    }
}

/// The row that the list showed is gone by the time the others are empty.
#[gpui::test]
fn a_list_whose_shown_row_is_taken_away_shows_nothing_all_the_same(app: &mut TestAppContext) {
    for hidden in [false, true] {
        let mut late = filled(app, reading(60.0), false, Place::Middle);
        let (shown, _) = late.feed.read_row().unwrap();
        if hidden {
            late.resize(0..ROWS, |_| 0.0);
            let hide = PropsPatch {
                hidden: Patch::Set(true),
                ..PropsPatch::default()
            };
            late.send_along(vec![patch(late.feed.rows[shown].node.unwrap(), hide)]);
        } else {
            late.resize(0..ROWS, |_| 0.0);
            late.edit(shown, 1, &[]);
        }
        while late.deliver() {}
        for _ in 0..6 {
            assert!(late.feed.window.step(16) > 0);
        }
        late.resize(0..late.feed.rows.len(), |_| 60.0);
        assert!(late.deliver());
        assert_eq!(late.feed.read_row(), Some((0, (0.0, 60.0))), "{hidden}");
    }
}

/// A scroll that comes with the content, or that came before it and is held, is a newer wish
/// than the edge. The frame of the fill shows what was asked for.
#[gpui::test]
fn a_list_told_where_to_go_goes_there(app: &mut TestAppContext) {
    for first in [true, false] {
        let mut told = |target: Op| {
            let mut late = filled(app, reading(60.0), false, Place::Middle);
            empty_for(&mut late, 4);
            if first {
                late.send(vec![target]);
                assert!(late.deliver());
                assert!(late.feed.window.step(16) > 0);
                late.resize(0..ROWS, |_| 60.0);
            } else {
                late.resize(0..ROWS, |_| 60.0);
                late.send_along(vec![target]);
            }
            assert!(late.deliver());
            let drawn = late.feed.read_row();
            late.rest();
            late.assert_shown("told");
            assert_eq!(late.feed.read_row(), drawn, "first {first}");
            (drawn.unwrap(), late.feed.offset())
        };
        assert_eq!(told(to_row(600)).0, (600, (0.0, 60.0)), "first {first}");
        assert_eq!(told(to_end()).0, (ROWS - 5, (-50.0, 10.0)), "first {first}");
        let offset = told(to_offset(9_000.0)).1;
        assert_eq!(offset.to_bits(), 9_000.0_f64.to_bits(), "first {first}");
    }
}

#[gpui::test]
fn a_row_that_gets_focus_with_the_content_is_in_view(app: &mut TestAppContext) {
    for row in [40, 300, 700] {
        let mut late = filled(app, reading(60.0), false, Place::Middle);
        empty_for(&mut late, 4);
        late.resize(0..ROWS, lines);
        let node = late.feed.rows[row].node.unwrap();
        late.send_along(vec![focus(node, true)]);
        assert!(late.deliver());
        let drawn = late.feed.painted(row);
        assert!(drawn.is_some(), "row {row} has focus and is out of view");
        late.rest();
        late.assert_shown("focused");
        assert_eq!(late.feed.painted(row), drawn);
    }
}

/// The row with the focus was revealed among the empty ones, and the list kept it at its place
/// on the screen from then on.
#[gpui::test]
fn a_focus_from_before_the_content_does_not_hold_the_list(app: &mut TestAppContext) {
    let mut late = filled(app, reading(60.0), false, Place::Middle);
    empty_for(&mut late, 4);
    let node = late.feed.rows[ROWS / 2].node.unwrap();
    late.send(vec![focus(node, true)]);
    assert!(late.deliver());
    late.feed.window.step(16);
    // The first rows are taller than they ever were, which moves the one with the focus.
    late.resize(0..ROWS, |_| 120.0);
    assert!(late.deliver());
    assert_eq!(late.feed.read_row(), Some((0, (0.0, 120.0))));
    while late.feed.window.step(16) > 0 {
        assert_eq!(late.feed.read_row(), Some((0, (0.0, 120.0))));
    }
}

/// The list admits 512 rows to a frame, and those at its old place are as many.
#[gpui::test]
fn a_list_of_small_rows_goes_back_in_the_frame_of_the_fill(app: &mut TestAppContext) {
    let mut feed = Feed::closed(app, reading(0.5));
    feed.open(&[], false, Vec::new());
    let mut late = Late::new(feed);
    late.edit(0, 0, &vec![1.0; 3_000]);
    late.rest();
    late.send(vec![to_row(1_500)]);
    late.rest();
    empty_for(&mut late, 10);
    late.resize(0..3_000, |_| 1.0);
    assert!(late.deliver());
    assert_eq!(late.feed.read_row(), Some((0, (0.0, 1.0))));
    late.rest();
    assert_eq!(late.feed.read_row(), Some((0, (0.0, 1.0))));
}

/// Rows of one extent take room whatever they render. A list that showed none of its rows, and
/// then gets such rows, has a place to keep while the measured row around it gets its size.
#[gpui::test]
fn a_list_that_showed_nothing_keeps_its_place_once_its_rows_are_of_one_extent(
    app: &mut TestAppContext,
) {
    let mut late = filled(app, reading(100.0), false, Place::Start);
    into_measured_row(&mut late);
    empty_for(&mut late, 4);
    late.feed.reading.estimate = None;
    let fixed_rows = late.feed.declare(false);
    late.send(vec![fixed_rows]);
    late.rest();
    late.send(vec![to_end()]);
    late.rest();
    // 800 rows of 100 points, without the viewport.
    let end = 79_750.0_f64;
    assert_eq!(late.feed.offset().to_bits(), end.to_bits());

    // The last row goes, and the list gets shorter by more than that.
    late.edit(ROWS - 1, 1, &[]);
    let shorter = super::super::super::scroll_requests::resize(LIST, 100.0, 60.0);
    late.send_along(vec![shorter]);
    assert!(late.deliver());
    assert_eq!(late.feed.offset().to_bits(), end.to_bits());
    late.rest();
    assert_eq!(late.feed.offset().to_bits(), end.to_bits());
}

/// Another list of measured rows that are all mounted, in the same window.
struct Beside {
    list: u64,
    rows: Range<u64>,
}

impl Beside {
    /// Adds the list `list` with as many rows as the other has.
    fn new(window: &mut TestWindow, list: u64, config: ListConfig) -> Self {
        let rows = list + 1..list + 1 + ROWS as u64;
        let props = Props {
            list: Some(Box::new(config)),
            ..styled(fixed(100.0, VIEWPORT))
        };
        let mut ops = vec![view(list, props), append(0, list)];
        for row in rows.clone() {
            ops.extend([view(row, styled(fixed(100.0, 60.0))), append(list, row)]);
        }
        window.commit(ops).unwrap();
        Self { list, rows }
    }

    /// The rows that have some of its viewport, and where they are drawn from the top of that.
    fn drawn(&self, window: &mut TestWindow) -> Vec<(u64, f32, f32)> {
        let viewport = window.bounds(self.list).unwrap();
        let height = f32::from(viewport.size.height);
        let mut drawn = Vec::new();
        for (row, node) in (0..).zip(self.rows.clone()) {
            let Some(bounds) = window.painted(node) else {
                continue;
            };
            let top = f32::from(bounds.top() - viewport.top());
            let bottom = f32::from(bounds.bottom() - viewport.top());
            if bottom > top.max(0.0) && top < height {
                drawn.push((row, top, bottom));
            }
        }
        drawn
    }

    fn resize(&self, height: f64) -> Vec<Op> {
        let resize = super::super::super::scroll_requests::resize;
        let rows = self.rows.clone();
        rows.map(|row| resize(row, 100.0, height)).collect()
    }
}

/// Two lists share the rows that a frame may measure, and which of them has its turn first
/// changes from frame to frame. After two frames each has measured that it shows nothing. One
/// that has no turn in the frame of the fill draws nothing, and no rows from where it was.
#[gpui::test]
fn two_lists_that_are_filled_together_both_start_at_the_edge_they_keep(app: &mut TestAppContext) {
    for follows in [false, true] {
        for frames in [2, 3, 6, 7, 18, 19, 60, 61] {
            let context = format!("follows {follows}, {frames} frames");
            let place = if follows { Place::End } else { Place::Middle };
            let mut late = filled(app, reading(60.0), follows, place);
            let config = late.feed.config(follows);
            let beside = Beside::new(&mut late.feed.window, LIST + 10_000, config);
            if !follows {
                let middle = ScrollTarget::Index(IndexTarget::new(400, 0.0, 0.0).unwrap());
                late.send(vec![scroll(beside.list, middle, false)]);
            }
            late.rest();
            let (first, ..) = beside.drawn(&mut late.feed.window)[0];
            assert!(first >= 400, "{context}: row {first}");

            late.resize(0..ROWS, |_| 0.0);
            late.send_along(beside.resize(0.0));
            assert!(late.deliver());
            for _ in 1..frames {
                late.feed.window.step(16);
            }
            assert_eq!(late.feed.read_row(), None, "{context}");
            assert_eq!(beside.drawn(&mut late.feed.window), [], "{context}");

            late.resize(0..ROWS, |_| 50.0);
            late.send_along(beside.resize(50.0));
            assert!(late.deliver());
            let first = if follows { ROWS as u64 - 5 } else { 0 };
            let edge: Vec<_> = (first..first + 5)
                .zip([0.0, 50.0, 100.0, 150.0, 200.0])
                .map(|(row, top)| (row, top, top + 50.0))
                .collect();
            loop {
                assert_eq!(late.misplaced(follows, 0..ROWS - 1), None, "{context}");
                let drawn = beside.drawn(&mut late.feed.window);
                let placed = drawn.iter().all(|row| edge.contains(row));
                assert!(placed, "{context}: {drawn:?}");
                if late.feed.window.step(16) == 0 {
                    break;
                }
            }
            late.assert_shown(&context);
            assert_eq!(beside.drawn(&mut late.feed.window), edge, "{context}");
        }
    }
}
