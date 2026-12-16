//! Edits, input and requests at random. What the rules say of each is checked against what
//! the frame shows: a list that follows its end is exactly there, and one that does not
//! leaves what is read where it is.
use super::super::random::Random;
use super::*;

/// A whole row length, rarely one longer than the viewport.
fn height(random: &mut Random) -> f64 {
    match random.below(12) {
        0 => 400.0,
        1 => 1.0,
        _ => f64::from(10 + random.below(150)),
    }
}

fn heights(random: &mut Random, most: u32) -> Vec<f64> {
    let count = random.below(most);
    (0..count).map(|_| height(random)).collect()
}

/// One thing that happens, and whether the list follows its end after it. `None` where the
/// rules say it by the offset, which the caller reads. Sets `settling` where they say it
/// again of an offset that was asked for, until its rows are measured and mounted.
fn act(feed: &mut Feed, random: &mut Random, settling: &mut bool) -> (String, Option<bool>) {
    let following = feed.end().1;
    let count = feed.rows.len();
    match random.below(14) {
        0..4 => {
            let reach = [2, 60, 900][random.below(3) as usize];
            let by = f64::from(random.below(reach * 4)) / 4.0;
            let by = if random.below(3) == 0 { -by } else { by };
            let before = feed.offset();
            feed.wheel(-crate::style::number(by));
            let after = feed.offset();
            let follows = if after < before {
                Some(false)
            } else if after > before {
                None
            } else {
                Some(following)
            };
            (format!("wheel {by}"), follows)
        }
        4..6 => {
            let rows = heights(random, 6);
            feed.push(&rows);
            (format!("{} after", rows.len()), Some(following))
        }
        6 => {
            let rows = heights(random, 20);
            let read = feed.read_row();
            feed.prepend(&rows);
            if !following && let Some((row, at)) = read {
                let now = feed.painted(row + rows.len());
                // At its very start a list stays there.
                if feed.offset() > 0.0 {
                    assert_eq!(now, Some(at), "{:?}: prepended", feed.reading);
                }
            }
            (format!("{} before", rows.len()), Some(following))
        }
        7 => {
            let rows = (random.below(8) as usize).min(count);
            feed.pop(rows);
            (format!("{rows} fewer"), Some(following))
        }
        8..10 if feed.reading.estimate.is_some() && !feed.mounted.is_empty() => {
            let height = height(random);
            let resize = feed.resize_row(feed.mounted.end - 1, height);
            feed.window.commit(vec![resize]).unwrap();
            (format!("the last mounted row of {height}"), Some(following))
        }
        10 => {
            let target = match random.below(3) {
                0 if count > 0 => to_row(random.below(u32::try_from(count).unwrap()) as usize),
                1 => to_offset(f64::from(random.below(3_000))),
                _ => to_end(),
            };
            let shown = format!("{target:?}");
            *settling = matches!(&target, Op::ScrollList(request)
                if matches!(request.target, ScrollTarget::Offset(_)));
            feed.window.commit(vec![target]).unwrap();
            (shown, None)
        }
        11 => {
            feed.answer();
            ("answered".into(), Some(following))
        }
        _ => {
            let length = f64::from(60 + random.below(400));
            let resize = super::super::scroll_requests::resize(LIST, 100.0, length);
            feed.window.commit(vec![resize]).unwrap();
            (format!("a viewport of {length}"), Some(following))
        }
    }
}

#[gpui::test]
fn random_edits_input_and_requests_do_what_the_rules_say(app: &mut TestAppContext) {
    for (seed, reading) in (0..).zip(readings()) {
        let mut random = Random(0x6c73_7434 + seed);
        let mut feed = Feed::new(app, reading, &[]);
        let (mut followed, mut free) = (0, 0);
        let mut settling = false;
        for step in 0..400 {
            // The extent is the same for all rows of a list that does not measure them.
            let (action, expected) = act(&mut feed, &mut random, &mut settling);
            let context = format!("{reading:?}, step {step}: {action}");
            let (at_end, follows) = feed.end();
            let says = |said: bool, at_end: bool| said && (at_end || !settling);
            let expected = says(expected.unwrap_or(at_end), at_end);
            assert_eq!(follows, expected, "{context}");
            assert!(at_end || !follows, "{context}");
            if random.below(3) == 0 {
                feed.settle();
                let rested = feed.end();
                assert_eq!(rested.1, says(follows, rested.0), "{context}, at rest");
                let follows = rested.1;
                settling = false;
                let all_mounted = feed.mounted.end == feed.rows.len();
                if follows && all_mounted && !feed.rows.is_empty() && reading.estimate.is_some() {
                    feed.assert_at_end(&context);
                }
            }
            if feed.offset() > 0.0 {
                followed += usize::from(follows);
                free += usize::from(!follows);
            }
        }
        assert!(
            followed > 40 && free > 40,
            "{reading:?}: {followed} followed, {free} free"
        );
    }
}
