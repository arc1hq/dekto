//! A long list whose rows all get empty and then their content again (lst-9, lst-10). Native
//! looks through the empty rows for one that takes room, and the content may come at any
//! moment of that or after it. A list of empty rows has no place but the edge it keeps.
use super::late::Late;
use super::*;

mod jumps;
mod plain;

/// How many rows a windowed list has.
const ROWS: usize = 3_000;

/// Heights of one to five lines.
fn lines(row: usize) -> f64 {
    f64::from(u32::try_from(1 + row % 5).unwrap()) * 20.0
}

/// Where a list is when its rows get empty.
#[derive(Clone, Copy, Debug)]
enum Place {
    Start,
    Middle,
    End,
}

/// A windowed list of measured rows.
const fn windowed(estimate: f64) -> Reading {
    Reading {
        windowed: true,
        estimate: Some(estimate),
    }
}

/// A list of rows that are of [`lines`] height, at rest at `place`.
fn filled(app: &mut TestAppContext, reading: Reading, sticks: bool, place: Place) -> Late {
    let rows = if reading.windowed { ROWS } else { plain::ROWS };
    let mut feed = Feed::closed(app, reading);
    feed.open(&[], sticks, Vec::new());
    let mut late = Late::new(feed);
    let heights: Vec<_> = (0..rows).map(lines).collect();
    late.edit(0, 0, &heights);
    late.rest();
    late.send(vec![match place {
        Place::Start => to_offset(0.0),
        Place::Middle => to_row(rows / 2),
        Place::End => to_end(),
    }]);
    late.rest();
    late
}

/// Each list of these tests read as `reading` says, with what it is.
fn each(app: &mut TestAppContext, reading: fn(f64) -> Reading, mut test: impl FnMut(Late, &str)) {
    for estimate in [60.0, 100.0] {
        for sticks in [false, true] {
            for place in [Place::Start, Place::Middle, Place::End] {
                let reading = reading(estimate);
                let context = format!("{reading:?}, sticks {sticks}, {place:?}");
                test(filled(app, reading, sticks, place), &context);
            }
        }
    }
}

/// One frame as an app has it: it is drawn, JS reads, native gets a commit. Returns whether
/// anything happened.
fn frame(late: &mut Late) -> bool {
    let drew = late.feed.window.step(16) > 0;
    let heard = late.answer();
    let got = late.deliver();
    drew || heard || got
}

/// The rows get their content, and no frame from then on draws others than those at the edge
/// that the list keeps, which is its end if it `follows` that.
#[track_caller]
fn fill(late: &mut Late, context: &str) {
    let (_, follows) = late.feed.end();
    let rows = late.feed.rows.len();
    late.resize(0..rows, lines);
    while late.deliver() {}
    let mut drawn = false;
    for _ in 0..2_000 {
        if let Some(fault) = late.misplaced(follows, 0..rows - 1) {
            panic!("{fault}: {context}");
        }
        drawn |= late.feed.read_row().is_some();
        if !frame(late) {
            break;
        }
    }
    assert!(drawn, "{context}: nothing is drawn");
    late.rest();
    late.assert_shown(context);
}

#[gpui::test]
fn a_list_emptied_whole_and_filled_at_rest_starts_at_the_edge_it_keeps(app: &mut TestAppContext) {
    let mut test = |mut late: Late, context: &str| {
        let rows = late.feed.rows.len();
        late.resize(0..rows, |_| 0.0);
        late.rest();
        late.assert_shown(context);
        let (_, follows) = late.feed.end();
        late.resize(0..rows, lines);
        assert!(late.deliver());
        // JS had these rows mounted, so the frame of the fill itself shows them.
        let (first, (top, _)) = late
            .feed
            .read_row()
            .expect("the frame of the fill has rows");
        if !follows {
            assert_eq!((first, top), (0, 0.0), "{context}");
        }
        fill(&mut late, context);
    };
    each(app, windowed, &mut test);
    each(app, plain::reading, &mut test);
}

/// It stepped back through rows it had been through, 64 at a time, with blank frames between.
#[gpui::test]
fn a_list_filled_while_it_looks_through_empty_rows_starts_at_the_edge_it_keeps(
    app: &mut TestAppContext,
) {
    for away in [1, 600, 1_200] {
        each(app, windowed, |mut late, context| {
            let last = ROWS - 1;
            late.resize(0..ROWS, |_| 0.0);
            assert!(late.deliver());
            // Until JS has unmounted the rows at that edge, and as many more.
            let mut looked = true;
            loop {
                let (_, follows) = late.feed.end();
                let Range { start, end } = late.feed.mounted;
                let distance = if follows { last + 1 - end } else { start };
                if distance >= away {
                    break;
                }
                if !frame(&mut late) {
                    looked = false;
                    break;
                }
            }
            if looked {
                fill(&mut late, &format!("{context}, {away} rows away"));
            }
        });
    }
}

/// Rows that have no content yet when the list opens are no other.
#[gpui::test]
fn a_list_that_opens_with_empty_rows_starts_at_its_edge_once_they_fill(app: &mut TestAppContext) {
    let mut feed = Feed::closed(app, windowed(60.0));
    feed.open(&[], false, Vec::new());
    let mut late = Late::new(feed);
    late.edit(0, 0, &vec![0.0; ROWS]);
    while late.feed.mounted.start < 600 {
        assert!(frame(&mut late), "{:?}", late.feed.mounted);
    }
    fill(&mut late, "opened empty");
}

/// Moves the list into a measured row of another one, below 20 points of other content.
/// Returns the node of that.
fn into_measured_row(late: &mut Late) -> u64 {
    let outer = late.feed.next;
    let (before, row, space) = (outer + 1, outer + 2, outer + 3);
    late.feed.next += 4;
    let config = ListConfig {
        windowed: false,
        extent: ListExtent::Estimated(EstimatedItemExtent::new(100.0).unwrap()),
        ..list()
    };
    late.send(vec![
        view(
            outer,
            Props {
                list: Some(Box::new(config)),
                ..styled(fixed(100.0, 2.0 * VIEWPORT))
            },
        ),
        append(0, outer),
        view(before, styled(fixed(100.0, 20.0))),
        append(outer, before),
        view(row, Props::default()),
        append(outer, row),
        view(space, styled(fixed(100.0, 20.0))),
        append(row, space),
        remove(0, LIST),
        append(row, LIST),
    ]);
    late.rest();
    space
}

/// The list is in a measured row that the commit of the fill resizes, and so has not got its
/// size when it goes back. Its place until then is what the commit kept.
#[gpui::test]
fn a_list_in_a_row_that_is_resized_with_it_goes_back_too(app: &mut TestAppContext) {
    let mut late = filled(app, windowed(100.0), false, Place::Middle);
    let space = into_measured_row(&mut late);
    late.resize(0..ROWS, |_| 0.0);
    while late.feed.mounted.end < ROWS - 200 {
        assert!(frame(&mut late), "{:?}", late.feed.mounted);
    }
    late.resize(0..ROWS, lines);
    let taller = super::super::scroll_requests::resize(space, 100.0, 40.0);
    late.send_along(vec![taller]);
    assert!(late.deliver());
    assert_eq!(late.feed.offset().to_bits(), 0.0_f64.to_bits());
    fill(&mut late, "in a measured row");
}

/// The rows between the edge and one that gets its content alone are empty still. The list
/// stays with that row, and does not look through the others again.
#[gpui::test]
fn one_row_that_comes_back_is_shown_where_it_is(app: &mut TestAppContext) {
    let mut late = filled(app, windowed(100.0), false, Place::Start);
    late.resize(0..2_600, |_| 0.0);
    late.resize(2_601..ROWS, |_| 0.0);
    late.rest();
    late.assert_shown("one row");
    assert_eq!(late.feed.read_row().map(|(row, _)| row), Some(2_600));
    for _ in 0..3 {
        late.resize(2_600..2_601, |_| 0.0);
        assert!(late.deliver());
        for _ in 0..2 {
            late.feed.window.step(16);
        }
        assert_eq!(late.feed.read_row(), None);
        late.resize(2_600..2_601, |_| 60.0);
        assert!(late.deliver());
        assert_eq!(late.feed.read_row().map(|(row, _)| row), Some(2_600));
        late.rest();
        late.assert_shown("one row that came back");
    }
}

/// Rows that have no content until it is loaded do not take the reader from where they are.
#[gpui::test]
fn rows_that_load_where_the_reader_went_stay_there(app: &mut TestAppContext) {
    let mut feed = Feed::closed(app, windowed(60.0));
    feed.open(&[], false, Vec::new());
    let mut late = Late::new(feed);
    let mut heights = vec![0.0; ROWS];
    heights[..40].fill(60.0);
    late.edit(0, 0, &heights);
    for _ in 0..6 {
        frame(&mut late);
    }
    late.wheel(-60_000.0);
    for _ in 0..4 {
        frame(&mut late);
    }
    assert_eq!(late.feed.read_row(), None);
    let mounted = late.feed.mounted.clone();
    assert!(mounted.start > 500, "{mounted:?}");
    late.resize(mounted.clone(), |_| 60.0);
    while late.deliver() {}
    let first = late.feed.read_row().map(|(row, _)| row);
    assert!(first.is_some_and(|row| mounted.contains(&row)), "{first:?}");
}

/// The rows past the end of a request are as tall as they are taken to be, and not empty,
/// once all have their content.
#[gpui::test]
fn a_list_filled_at_rest_has_the_length_of_all_its_rows(app: &mut TestAppContext) {
    let mut late = filled(app, windowed(60.0), false, Place::Start);
    late.resize(0..ROWS, |_| 0.0);
    late.rest();
    late.resize(0..ROWS, |_| 60.0);
    late.rest();
    let length = late.feed.window.read(|surface| {
        let row = |row| surface.renderer.logical_row(id(LIST), row).unwrap().extent;
        (0..u32::try_from(ROWS).unwrap()).map(row).sum::<f64>()
    });
    assert_eq!(length.to_bits(), 180_000.0_f64.to_bits());
}

/// A frame gets as far as its row budget allows, and a request names all it can.
#[gpui::test]
fn a_list_looks_through_its_empty_rows_in_few_frames(app: &mut TestAppContext) {
    each(app, windowed, |mut late, context| {
        late.posted.clear();
        late.resize(0..ROWS, |_| 0.0);
        assert!(late.deliver());
        let mut frames = 0;
        while frame(&mut late) {
            frames += 1;
        }
        let posted = late.posted.len();
        // It takes 94 to measure each of them once, and six requests to name them.
        assert!(frames <= 110, "{context}: {frames} frames");
        assert!(posted <= 24, "{context}: {posted} requests");
    });
}

/// A list that shows nothing has looked through `rows` of its empty rows and more.
fn look_past(late: &mut Late, rows: usize) {
    late.resize(0..ROWS, |_| 0.0);
    assert!(late.deliver());
    while late.feed.mounted.start < rows {
        assert!(frame(late), "{:?}", late.feed.mounted);
    }
    assert_eq!(late.feed.read_row(), None);
}

/// A scroll or a focus that comes with the content is a newer wish than the edge.
#[gpui::test]
fn a_list_told_where_to_go_as_it_is_filled_goes_there(app: &mut TestAppContext) {
    let mut late = filled(app, windowed(60.0), false, Place::Start);
    look_past(&mut late, 600);
    late.resize(0..ROWS, lines);
    late.send_along(vec![to_row(2_000)]);
    late.rest();
    late.assert_shown("told a row");
    assert_eq!(late.feed.read_row(), Some((2_000, (0.0, 20.0))));

    look_past(&mut late, 600);
    late.resize(0..ROWS, lines);
    late.send_along(vec![to_offset(9_000.0)]);
    late.rest();
    late.assert_shown("told an offset");
    assert_eq!(late.feed.offset().to_bits(), 9_000.0_f64.to_bits());

    // JS has mounted the rows there. The frame measures them, and would go back to the edge.
    let mut late = filled(app, windowed(60.0), false, Place::Middle);
    look_past(&mut late, 600);
    let there = late.feed.offset();
    assert!(there > 1_000.0, "{there}");
    late.resize(0..ROWS, |_| 60.0);
    late.send_along(vec![to_offset(there)]);
    late.rest();
    late.assert_shown("told the offset it has");
    assert_eq!(late.feed.offset().to_bits(), there.to_bits());

    look_past(&mut late, 600);
    let row = late.feed.mounted.start + late.feed.mounted.len() / 2;
    let node = late.feed.rows[row].node.unwrap();
    late.resize(0..ROWS, lines);
    let focusable = patch(
        node,
        PropsPatch {
            focusable: Patch::Set(true.into()),
            ..PropsPatch::default()
        },
    );
    late.send_along(vec![focusable, focus(node, true)]);
    assert!(late.deliver());
    let drawn = late.feed.painted(row);
    assert!(drawn.is_some(), "row {row} has focus and is out of view");
    late.rest();
    late.assert_shown("focused");
    assert_eq!(late.feed.painted(row), drawn);
}

/// The rows before a small offset are those it has looked through. They count as empty until JS
/// has mounted them again, and an offset among them was one among the rows that came after.
#[gpui::test]
fn a_list_told_a_small_offset_as_it_is_filled_goes_there(app: &mut TestAppContext) {
    for before in [vec![], vec![to_row(2_000), to_offset(9_000.0)]] {
        for away in [1, 600, 1_200] {
            let mut late = filled(app, windowed(60.0), false, Place::Start);
            let rounds = before.len() + 1;
            for target in before.iter().cloned().chain([to_offset(100.0)]) {
                look_past(&mut late, away);
                late.resize(0..ROWS, lines);
                late.send_along(vec![target]);
                late.rest();
            }
            let context = format!("{rounds} rounds, {away} rows away");
            late.assert_shown(&context);
            assert_eq!(
                late.feed.offset().to_bits(),
                100.0_f64.to_bits(),
                "{context}"
            );
            assert_eq!(late.feed.read_row(), Some((2, (-40.0, 20.0))), "{context}");
        }
    }
}

/// A list that shows nothing has nowhere to go yet. It remembers where it was told to go, also
/// once it is at rest, one that keeps its end too.
#[gpui::test]
fn a_list_told_an_offset_while_it_shows_nothing_goes_there_when_it_is_filled(
    app: &mut TestAppContext,
) {
    for reading in [windowed(60.0), plain::reading(60.0)] {
        for sticks in [false, true] {
            for rests in [false, true] {
                let mut late = filled(app, reading, sticks, Place::End);
                let rows = late.feed.rows.len();
                late.resize(0..rows, |_| 0.0);
                late.send(vec![to_offset(100.0)]);
                assert!(late.deliver() && late.deliver());
                if rests {
                    late.rest();
                }
                assert_eq!(late.feed.read_row(), None);
                late.resize(0..rows, lines);
                late.rest();
                let context = format!("sticks {sticks}, rests {rests}");
                late.assert_shown(&context);
                assert_eq!(
                    late.feed.offset().to_bits(),
                    100.0_f64.to_bits(),
                    "{context}"
                );
                assert_eq!(late.feed.read_row(), Some((2, (-40.0, 20.0))), "{context}");
                let held = late
                    .feed
                    .window
                    .read(|surface| surface.renderer.holds_scroll(id(LIST)));
                assert!(!held, "{context}: it is there");
                assert_eq!(late.feed.end(), (false, false), "{context}");
            }
        }
    }
}

/// The rows at the place are not mounted and JS does not answer, so the list is still held to
/// it. That asks for no frames, and a wheel ends it.
#[gpui::test]
fn a_wheel_takes_a_list_from_the_offset_it_is_held_to(app: &mut TestAppContext) {
    let mut late = filled(app, windowed(60.0), false, Place::Start);
    look_past(&mut late, 600);
    late.resize(0..ROWS, lines);
    late.send_along(vec![to_offset(9_000.0)]);
    assert!(late.deliver());
    let held = |late: &mut Late| {
        let holds = |surface: &Surface| surface.renderer.holds_scroll(id(LIST));
        (late.feed.window.read(holds), late.feed.offset())
    };
    let mut frames = 0;
    while late.feed.window.step(16) > 0 {
        frames += 1;
        assert!(frames < 4, "nobody waits for a frame");
    }
    assert_eq!(held(&mut late), (true, 9_000.0));
    late.wheel(-40.0);
    late.feed.window.step(16);
    assert_eq!(held(&mut late), (false, 9_040.0));
}

/// JS is busy with an older request when the rows get their content. What it has to mount now
/// is asked for in the frame of that, and not after its answer to the older one.
#[gpui::test]
fn a_list_asks_for_the_rows_at_its_edge_in_the_frame_of_the_fill(app: &mut TestAppContext) {
    let mut late = filled(app, windowed(60.0), false, Place::Start);
    look_past(&mut late, 600);
    late.posted.clear();
    while late.posted.is_empty() {
        assert!(late.feed.window.step(16) > 0);
        late.hear();
    }
    late.posted.clear();
    late.resize(0..ROWS, lines);
    assert!(late.deliver());
    let asked: Vec<_> = late.posted.iter().map(|range| range.start()).collect();
    assert_eq!(asked, [0]);
}

/// JS reads a request, makes the fill, and only then answers the request, which takes the rows
/// away that the list shows by now. The list has asked for them in the frame of the fill, so it
/// is blank until JS answers that, and no longer.
#[gpui::test]
fn an_answer_to_an_older_request_blanks_a_filled_list_for_one_answer(app: &mut TestAppContext) {
    let mut late = filled(app, windowed(60.0), false, Place::Start);
    late.resize(0..ROWS, |_| 0.0);
    assert!(late.deliver());
    let older = loop {
        late.feed.window.step(16);
        let Some(range) = late.read_request() else {
            continue;
        };
        if range.start() > 0 {
            break range;
        }
        late.answer_to(range);
        late.deliver();
    };
    assert!(late.feed.rows[0].node.is_some());
    late.resize(0..ROWS, lines);
    assert!(late.deliver());
    assert_eq!(late.feed.read_row(), Some((0, (0.0, 20.0))));

    late.answer_to(older);
    assert!(late.deliver());
    assert_eq!(late.feed.read_row(), None);
    assert!(
        late.answer(),
        "the frame of the fill asked for the first rows"
    );
    assert!(late.deliver());
    assert_eq!(late.feed.read_row(), Some((0, (0.0, 20.0))));
}
