//! What a windowed list asks JS for (lst-7): the rows it shows, wherever it comes to rest,
//! and no more often than its rows or its place make it lack some.
use super::late::Late;
use super::*;

fn windowed() -> impl Iterator<Item = Reading> {
    readings().filter(|reading| reading.windowed)
}

/// A list of `heights` at its end or at its start, at rest.
fn opened(app: &mut TestAppContext, reading: Reading, heights: &[f64], sticks: bool) -> Late {
    let mut feed = Feed::closed(app, reading);
    feed.open(heights, sticks, Vec::new());
    let mut late = Late::new(feed);
    late.rest();
    late.posted.clear();
    late
}

/// Heights of up to five lines.
fn lines(row: usize) -> f64 {
    f64::from(u32::try_from(row * 7 % 6).unwrap()) * 20.0
}

#[gpui::test]
fn a_list_scrolled_away_from_an_end_and_back_shows_its_rows(app: &mut TestAppContext) {
    for reading in windowed() {
        for sticks in [false, true] {
            for (step, lag) in [(60.0, 0), (60.0, 3), (130.0, 1), (400.0, 0), (400.0, 3)] {
                let mut late = opened(app, reading, &[100.0; 400], sticks);
                let away = if sticks { step } else { -step };
                // Back it goes farther than there are rows.
                for (way, length) in [(away, 3_000.0), (-away, 3_500.0)] {
                    let mut travelled = 0.0;
                    let mut frames = 0;
                    while travelled < length {
                        late.wheel(way);
                        late.feed.window.step(0);
                        travelled += step;
                        frames += 1;
                        if frames % (lag + 1) == 0 && !late.deliver() {
                            late.answer();
                        }
                    }
                }
                late.rest();
                late.assert_shown(&format!("sticks {sticks}, step {step}, lag {lag}"));
            }
        }
    }
}

/// How many requests 20,000 points of travel make in steps of 40.
fn fling(late: &mut Late, answers: bool) -> usize {
    late.posted.clear();
    for _ in 0..500 {
        late.wheel(-40.0);
        late.feed.window.step(0);
        if answers {
            late.answer();
            late.deliver();
        }
    }
    late.posted.len()
}

#[gpui::test]
fn a_fling_asks_once_per_viewport_at_most(app: &mut TestAppContext) {
    const VIEWPORTS: usize = 80;
    for reading in windowed() {
        // Where a row is far shorter than estimated, a request names only the few that would
        // fill the reservoir at that, and it takes one for each row.
        let short = reading.estimate == Some(1_000.0);
        for (answers, most) in [
            (true, if short { 200 } else { VIEWPORTS }),
            (false, VIEWPORTS),
        ] {
            let mut late = opened(app, reading, &[100.0; 400], false);
            let posts = fling(&mut late, answers);
            assert!(posts <= most, "{reading:?}, answers {answers}: {posts}");
            late.rest();
            late.assert_shown("after a fling");
        }
    }
}

#[gpui::test]
fn a_point_back_and_forth_asks_for_nothing_anywhere(app: &mut TestAppContext) {
    let estimated = |estimate| Reading {
        windowed: true,
        estimate: Some(estimate),
    };
    for (reading, height, places) in [
        (UNIFORM[1], 100.0, 12),
        (estimated(40.0), 40.0, 12),
        // A viewport of these is half of what a request can name, and one of those all of it.
        (estimated(1.0), 1.0, 2),
        (estimated(0.5), 0.5, 2),
    ] {
        let mut late = opened(app, reading, &vec![height; 2_000], false);
        for place in 0..places {
            late.wheel(-97.0);
            late.rest();
            for (way, answers) in [(1.0, true), (-1.0, true), (1.0, false), (-1.0, false)] {
                late.wheel(way);
                late.rest();
                late.posted.clear();
                for step in 0..4 {
                    late.wheel(if step % 2 == 0 { way } else { -way });
                    late.feed.window.step(0);
                    if answers {
                        late.answer();
                        late.deliver();
                    }
                }
                let posted = &late.posted;
                assert_eq!(posted, &[], "{reading:?}, {height} points, place {place}");
            }
        }
    }
}

#[gpui::test]
fn rows_that_shrink_ask_once_until_js_answers(app: &mut TestAppContext) {
    for reading in windowed().filter(|reading| reading.estimate.is_some()) {
        let mut late = opened(app, reading, &[100.0; 400], false);
        late.resize(0..400, |_| 4.0);
        assert!(late.deliver());
        while late.feed.window.step(0) > 0 {}
        late.feed.window.redraw();
        // JS has read none of them.
        late.answer();
        assert!(late.posted.len() <= 1, "{reading:?}: {:?}", late.posted);
        late.rest();
        late.assert_shown("rows that shrank");
    }
}

/// A list of 3,000 rows at its start, with an estimate of 100 points, whose rows all get
/// `height`. Returns how many rows each request named until it rested.
fn shortened(app: &mut TestAppContext, height: f64) -> (Late, Vec<u32>) {
    let reading = Reading {
        windowed: true,
        estimate: Some(100.0),
    };
    let mut late = opened(app, reading, &[], false);
    late.edit(0, 0, &vec![100.0; 3_000]);
    late.rest();
    late.posted.clear();
    late.resize(0..3_000, |_| height);
    late.rest();
    let named = late.posted.iter().map(|range| range.end() - range.start());
    let named = named.collect();
    (late, named)
}

/// lst-8. It took 500 requests, one for each six rows or so.
#[gpui::test]
fn a_long_list_is_emptied_with_few_requests(app: &mut TestAppContext) {
    let (mut late, named) = shortened(app, 0.0);
    late.assert_shown("emptied");
    assert!(named.len() <= 16, "{named:?}");
}

#[gpui::test]
fn rows_shorter_than_estimated_are_not_asked_for_by_the_hundred(app: &mut TestAppContext) {
    for (height, requests, rows) in [(50.0, 2, 40), (20.0, 2, 80), (5.0, 4, 320)] {
        let (mut late, named) = shortened(app, height);
        late.assert_shown("shortened");
        assert!(named.len() <= requests, "{height} points: {named:?}");
        assert!(
            named.iter().all(|&count| count <= rows),
            "{height} points: {named:?}"
        );
    }
}

#[gpui::test]
fn a_long_list_emptied_and_filled_again_starts_with_its_first_row(app: &mut TestAppContext) {
    for estimate in [10.0, 100.0] {
        let reading = Reading {
            windowed: true,
            estimate: Some(estimate),
        };
        let mut late = opened(app, reading, &[], false);
        let heights: Vec<_> = (0..1_500).map(lines).collect();
        late.edit(0, 0, &heights);
        late.rest();
        late.assert_shown("filled");
        late.resize(0..1_500, |_| 0.0);
        late.rest();
        late.assert_shown("emptied");
        assert_eq!(late.feed.mounted, 0..512, "{reading:?}");
        late.resize(0..1_500, lines);
        late.rest();
        late.assert_shown("filled again");
        late.send(vec![to_offset(0.0)]);
        late.rest();
        assert_eq!(late.feed.offset().to_bits(), 0.0_f64.to_bits());
        late.assert_shown("asked for its start");
    }
}

#[gpui::test]
fn a_long_list_emptied_at_its_end_takes_no_room(app: &mut TestAppContext) {
    for estimate in [10.0, 100.0] {
        let reading = Reading {
            windowed: true,
            estimate: Some(estimate),
        };
        let mut late = opened(app, reading, &[], true);
        late.edit(0, 0, &[60.0; 1_500]);
        late.rest();
        late.assert_shown("filled");
        late.resize(0..1_500, |_| 0.0);
        late.rest();
        late.assert_shown("emptied");
        let room = late.feed.window.read(|surface| {
            let row = |row| surface.renderer.logical_row(id(LIST), row).unwrap().extent;
            (0..1_500).map(row).sum::<f64>()
        });
        assert_eq!(room.to_bits(), 0.0_f64.to_bits(), "{reading:?}");
        assert_eq!(late.feed.mounted, 988..1_500, "{reading:?}");
    }
}

/// lst-8. Native hears of a row that gets content only while that is mounted, and a list
/// without any has nowhere to scroll to, so nothing else would bring the row into view. The
/// request that JS answers here is for the rows as they were before the last one emptied.
#[gpui::test]
fn a_list_emptied_before_js_answers_shows_a_row_that_comes_back(app: &mut TestAppContext) {
    for estimate in [10.0, 100.0] {
        let reading = Reading {
            windowed: true,
            estimate: Some(estimate),
        };
        let mut late = opened(app, reading, &[0.0; 300], false);
        late.resize(0..200, |_| 10.0);
        // Down to the last of them, so that each gets its height.
        for _ in 0..8 {
            late.deliver();
            late.wheel(-300.0);
            while late.feed.window.step(0) > 0 {}
        }
        assert_eq!(late.feed.offset().to_bits(), 1_750.0_f64.to_bits());
        late.posted.clear();
        late.send(vec![to_offset(0.0)]);
        assert!(late.deliver());
        while late.feed.window.step(0) > 0 {}
        late.resize(0..200, |_| 0.0);
        assert!(late.deliver());
        late.rest();
        assert!(!late.posted.is_empty(), "it asked for fewer rows");
        assert_eq!(late.feed.mounted, 0..300, "{reading:?}");
        late.resize(150..151, |_| 80.0);
        late.rest();
        late.assert_shown("a row that came back");
        assert!(late.feed.painted(150).is_some(), "{reading:?}");
    }
}
