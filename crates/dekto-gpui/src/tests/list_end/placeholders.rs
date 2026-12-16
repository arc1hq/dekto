//! A windowed list at its end while JS is behind, what it asks JS for, and what a commit
//! that changes more than rows does to whether it follows.
use super::super::windows::{SECOND, spec};
use super::*;
use dekto_core::{EventKind, Scroll, ViewPatch};

fn windowed() -> impl Iterator<Item = Reading> {
    readings().filter(|reading| reading.windowed)
}

#[gpui::test]
fn the_end_shows_placeholders_while_js_is_blocked(app: &mut TestAppContext) {
    for reading in windowed() {
        let mut feed = Feed::new(app, reading, &[100.0; 30]);
        feed.settle();
        let estimate = reading.estimate.unwrap_or(100.0);
        // The rows are declared, and JS has not mounted them yet.
        let mut expected = feed.offset();
        for _ in 0..4 {
            let (count, kept) = (feed.rows.len(), feed.mounted.clone());
            let ops = feed.splice(count, 0, &[100.0; 10], kept);
            feed.window.commit(ops).unwrap();
            expected += 10.0 * estimate;
            assert_eq!(feed.end(), (true, true), "{reading:?}");
            assert!((feed.offset() - expected).abs() < 0.01, "{reading:?}");
            for _ in 0..4 {
                assert!(feed.window.step(16) <= 1, "{reading:?}");
            }
            assert_eq!(feed.window.step(16), 0, "{reading:?}: it waits at rest");
        }
        // JS answers, and the rows turn out to be of another length than was taken.
        feed.settle();
        feed.assert_at_end("answered");
        feed.assert_filled("answered");
    }
}

#[gpui::test]
fn following_asks_js_for_rows_as_seldom_as_scrolling_does(app: &mut TestAppContext) {
    for reading in windowed() {
        let mut feed = Feed::new(app, reading, &[100.0; 60]);
        feed.settle();
        feed.asked = 0;
        if reading.estimate.is_some() {
            for step in 1..=60 {
                feed.grow_last(100.0 + 4.0 * f64::from(step));
                feed.settle();
            }
            assert!(feed.asked <= 2, "{reading:?}: {} for growth", feed.asked);
        }
        // 60 rows are 24 viewports.
        feed.asked = 0;
        for _ in 0..60 {
            feed.push(&[100.0]);
            feed.settle();
            feed.assert_filled("one more");
        }
        assert!(feed.asked <= 24, "{reading:?}: {} for rows", feed.asked);
        assert!(feed.mounted.len() < 40, "{reading:?}: {:?}", feed.mounted);
    }
}

/// A commit moves the end of a windowed list at once. Input that comes before the frame it
/// asks for must not find the list short of it.
#[gpui::test]
fn input_between_a_commit_and_its_frame_finds_the_list_at_its_end(app: &mut TestAppContext) {
    for reading in windowed() {
        let mut feed = Feed::new(app, reading, &[100.0; 30]);
        feed.settle();
        let count = feed.rows.len();
        let ops = feed.splice(count, 0, &[100.0; 3], count - 10..count + 3);
        let entity = feed.window.entity.clone();
        feed.window.cx.update(|_, cx| {
            entity.update(cx, |surface, cx| {
                surface.apply(batch(ops), cx).unwrap();
                let inside = point(px(10.0), px(10.0));
                // Further down there is nothing, so this moves nothing.
                surface.renderer.scroll(inside, point(px(0.0), px(-5.0)));
            });
        });
        feed.assert_at_end("pushed on before the frame");
    }
}

#[gpui::test]
fn the_prop_may_come_later_and_go_again(app: &mut TestAppContext) {
    for reading in readings() {
        let mut feed = Feed::closed(app, reading);
        feed.open(&[100.0; 30], false, Vec::new());
        feed.settle();
        assert_eq!((feed.offset(), feed.end()), (0.0, (false, false)));
        // Away from its end it is left alone.
        let declare = feed.declare(true);
        feed.window.commit(vec![declare]).unwrap();
        feed.push(&[100.0]);
        assert_eq!((feed.offset(), feed.end()), (0.0, (false, false)));

        // At its end as last drawn, it follows the rows that come with the prop.
        let ops = vec![feed.declare(false), to_end()];
        feed.window.commit(ops).unwrap();
        feed.settle();
        assert_eq!(feed.end(), (true, false));
        let (from, count) = (feed.mounted.start, feed.rows.len());
        let mut ops = feed.splice(count, 0, &[100.0; 3], from..count + 3);
        ops.push(feed.declare(true));
        feed.window.commit(ops).unwrap();
        feed.assert_at_end("the prop and rows at once");
        feed.settle();

        // Without it the offset stays.
        let declare = feed.declare(false);
        feed.window.commit(vec![declare]).unwrap();
        let before = feed.offset();
        feed.push(&[100.0]);
        assert!((feed.offset() - before).abs() < 0.01, "{reading:?}");
    }
}

#[gpui::test]
fn the_end_is_told_once_per_crossing(app: &mut TestAppContext) {
    let told = |feed: &Feed| -> Vec<bool> {
        let events = feed.window.take_events().into_iter();
        events
            .filter_map(|event| match event.kind {
                EventKind::AtEndChange { at_end } => Some(at_end),
                _ => None,
            })
            .collect()
    };
    for reading in readings() {
        // It follows, so JS hears nothing however much comes.
        let mut feed = Feed::closed(app, reading);
        feed.open(&[100.0; 30], true, vec![watch(LIST, true)]);
        for _ in 0..10 {
            feed.push(&[100.0; 2]);
            feed.window.step(16);
        }
        assert_eq!(told(&feed), [false; 0], "{reading:?}");
        feed.wheel(40.0);
        feed.wheel(40.0);
        assert_eq!(told(&feed), [false], "{reading:?}");
        feed.window.commit(vec![to_end()]).unwrap();
        for _ in 0..4 {
            feed.window.step(16);
        }
        assert_eq!(told(&feed), [true], "{reading:?}");

        // Without `stick_to_end` the first rows past the viewport take the end away.
        let mut feed = Feed::closed(app, reading);
        feed.open(&[], false, vec![watch(LIST, true)]);
        feed.push(&[20.0]);
        assert_eq!(told(&feed), [false; 0], "{reading:?}");
        feed.push(&[100.0; 30]);
        feed.window.step(16);
        assert_eq!(told(&feed), [false], "{reading:?}");
        feed.pop(31);
        assert_eq!(told(&feed), [true], "{reading:?}");
    }
}

#[gpui::test]
fn a_list_that_changes_windows_opens_at_its_end_there(app: &mut TestAppContext) {
    for reading in readings() {
        let mut feed = Feed::new(app, reading, &[100.0; 30]);
        let opened = Op::OpenWindow {
            root: id(SECOND),
            window: spec(),
        };
        feed.window.commit(vec![opened]).unwrap();
        feed.settle();
        feed.wheel(200.0);
        let mut beside = feed.window.beside(SECOND);
        feed.window
            .commit(vec![remove(0, LIST), append(SECOND, LIST)])
            .unwrap();
        for _ in 0..8 {
            beside.draw();
        }
        let end = beside.read(|surface| surface.renderer.list_end(id(LIST)));
        assert_eq!(end, Some((true, true)), "{reading:?}");
        let last = feed.rows[29].node.unwrap();
        let bottom = beside.bounds(last).unwrap().bottom();
        assert_eq!(bottom, beside.bounds(LIST).unwrap().bottom(), "{reading:?}");
        let gone = feed.window.read(|surface| surface.renderer.ends_kept());
        assert_eq!(gone, (0, 0), "{reading:?}");
    }
}

#[gpui::test]
fn what_turns_into_a_list_or_out_of_one_starts_at_its_end(app: &mut TestAppContext) {
    for reading in readings().filter(|reading| !reading.windowed) {
        let mut feed = Feed::new(app, reading, &[100.0; 30]);
        feed.settle();
        feed.wheel(300.0);
        let turn = |config: Patch<ListConfig>, scroll| {
            patch(
                LIST,
                PropsPatch {
                    list: Some(Box::new(config)),
                    scroll,
                    view: ViewPatch {
                        stick_to_end: Patch::Set(true),
                        ..ViewPatch::default()
                    }
                    .into(),
                    ..PropsPatch::default()
                },
            )
        };
        // Rows do not shrink, so the ScrollView has the content the list had.
        let to_view = turn(Patch::Reset, Patch::Set(Scroll::Vertical));
        feed.window.commit(vec![to_view]).unwrap();
        assert_eq!(feed.end(), (true, true), "{reading:?}");
        assert!((feed.offset() - 2_750.0).abs() < 0.01, "{reading:?}");
        feed.wheel(300.0);
        let to_list = turn(Patch::Set(feed.config(true)), Patch::Reset);
        feed.window.commit(vec![to_list]).unwrap();
        feed.assert_at_end("a list again");
        // The View's own prop says nothing about a list.
        let without = turn(Patch::Set(feed.config(false)), Patch::Reset);
        feed.window.commit(vec![without]).unwrap();
        assert!(!feed.end().1, "{reading:?}");
    }
}

#[gpui::test]
fn another_way_to_read_the_rows_keeps_the_flag(app: &mut TestAppContext) {
    for reading in MEASURED.into_iter().filter(|reading| !reading.windowed) {
        for follows in [true, false] {
            let mut feed = Feed::new(app, reading, &[100.0; 30]);
            feed.settle();
            if !follows {
                feed.wheel(300.0);
            }
            for next in readings().filter(|reading| !reading.windowed) {
                feed.reading = next;
                let declare = feed.declare(true);
                feed.window.commit(vec![declare]).unwrap();
                feed.settle();
                assert_eq!(feed.end(), (follows, follows), "{next:?}");
            }
        }
    }
}

#[gpui::test]
fn rows_far_shorter_than_estimated_fill_the_viewport_wherever_it_is(app: &mut TestAppContext) {
    for reading in MEASURED {
        for sticks in [false, true] {
            for (height, expected) in [(5.0, 50), (20.0, 13)] {
                let mut feed = Feed::closed(app, reading);
                let more = (!sticks).then(|| to_offset(0.0));
                feed.open(&[height; 400], sticks, more.into_iter().collect());
                feed.settle();
                let shown = (0..400).filter(|&row| {
                    let painted = feed.painted(row);
                    painted.is_some_and(|(top, bottom)| bottom > 0.0 && top < 250.0)
                });
                assert_eq!(
                    shown.count(),
                    expected,
                    "{reading:?}, sticks {sticks}, {height}"
                );
            }
        }
    }
}
