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

/// What the rules say of a list after one thing that happened to it.
#[derive(Clone, Copy, PartialEq)]
enum Follows {
    /// It follows its end, or does not, as it did.
    AsBefore,
    /// It has let go.
    No,
    /// It went towards its end or where it was asked to, and follows its end if it is there
    /// once its rows have settled.
    IfThere,
}

/// One thing that happens, and what the rules say after it.
fn act(feed: &mut Feed, random: &mut Random) -> (String, Follows) {
    let following = feed.end().1;
    let count = feed.rows.len();
    match random.below(14) {
        0..4 => {
            let reach = [2, 60, 900][random.below(3) as usize];
            let by = f64::from(random.below(reach * 4)) / 4.0;
            let by = if random.below(3) == 0 { -by } else { by };
            let before = feed.offset();
            feed.wheel(-crate::style::number(by));
            let follows = if by < 0.0 && before > 0.0 {
                Follows::No
            } else if by > 0.0 && feed.offset().to_bits() != before.to_bits() {
                Follows::IfThere
            } else {
                Follows::AsBefore
            };
            (format!("wheel {by}"), follows)
        }
        4..6 => {
            let rows = heights(random, 6);
            feed.push(&rows);
            (format!("{} after", rows.len()), Follows::AsBefore)
        }
        6 => {
            let rows = heights(random, 20);
            let read = feed.read_row();
            feed.prepend(&rows);
            if !following && let Some((row, at)) = read {
                let now = feed.painted(row + rows.len());
                // At its very start a list stays there. A row above this one that is yet to be
                // measured pushes it, and at the end there may be nothing left to go by.
                if feed.offset() > 0.0 && !feed.end().0 && at.0 <= 0.0 {
                    assert_eq!(now, Some(at), "{:?}: prepended", feed.reading);
                }
            }
            (format!("{} before", rows.len()), Follows::AsBefore)
        }
        7 => {
            let rows = (random.below(8) as usize).min(count);
            feed.pop(rows);
            (format!("{rows} fewer"), Follows::AsBefore)
        }
        8..10 if feed.reading.estimate.is_some() && !feed.mounted.is_empty() => {
            let height = height(random);
            let resize = feed.resize_row(feed.mounted.end - 1, height);
            feed.window.commit(vec![resize]).unwrap();
            (
                format!("the last mounted row of {height}"),
                Follows::AsBefore,
            )
        }
        10 => {
            let target = match random.below(3) {
                0 if count > 0 => to_row(random.below(u32::try_from(count).unwrap()) as usize),
                1 => to_offset(f64::from(random.below(3_000))),
                _ => to_end(),
            };
            let shown = format!("{target:?}");
            feed.window.commit(vec![target]).unwrap();
            (shown, Follows::IfThere)
        }
        11 => {
            feed.answer();
            ("answered".into(), Follows::AsBefore)
        }
        _ => {
            let length = f64::from(60 + random.below(400));
            let resize = super::super::scroll_requests::resize(LIST, 100.0, length);
            feed.window.commit(vec![resize]).unwrap();
            (format!("a viewport of {length}"), Follows::AsBefore)
        }
    }
}

impl Feed {
    /// Whether the list, at rest, reaches with its overscan past the last row that is mounted:
    /// it asks for more only once the viewport has come nearer to them.
    fn awaits_rows(&mut self) -> bool {
        let viewport = f64::from(self.window.bounds(LIST).unwrap().size.height);
        let Some((row, (top, _))) = self.read_row() else {
            return !self.rows.is_empty();
        };
        let mounted = &self.rows[row..self.mounted.end];
        let length: f64 = mounted.iter().map(|row| row.height).sum();
        self.mounted.end < self.rows.len() && f64::from(top) + length < viewport + VIEWPORT
    }
}

/// One case of 400 steps. Returns in how many, past the start, the list followed its end and
/// in how many it did not.
fn run(app: &mut TestAppContext, seed: u64, reading: Reading) -> (usize, usize) {
    let mut random = Random(0x6c73_7434 + seed);
    let mut feed = Feed::new(app, reading, &[]);
    let (mut followed, mut free) = (0, 0);
    // Whether the list may still be judged by where it landed, and whether its rows or its
    // viewport have changed since: what the first frame with settled rows showed is gone then.
    let mut landed = None;
    for step in 0..400 {
        let followed_before = feed.end().1;
        let (action, says) = act(&mut feed, &mut random);
        let context = format!("seed {seed}, {reading:?}, step {step}: {action}");
        match says {
            Follows::AsBefore => landed = landed.map(|_| true),
            Follows::No => landed = None,
            Follows::IfThere => landed = Some(false),
        }
        let (at_end, follows) = feed.end();
        assert!(at_end || !follows, "{context}");
        if landed.is_none() {
            assert_eq!(
                follows,
                says == Follows::AsBefore && followed_before,
                "{context}"
            );
        } else if reading.estimate.is_none() && says == Follows::IfThere {
            // The extent of rows that the list does not measure is what it is.
            assert_eq!(follows, at_end, "{context}");
        }
        if random.below(3) == 0 {
            feed.settle();
            let (at_end, rested) = feed.end();
            assert!(at_end || !rested, "{context}, at rest");
            match landed {
                None => assert_eq!(rested, follows, "{context}, at rest"),
                Some(false) => assert_eq!(rested, at_end, "{context}, at rest"),
                Some(true) => {}
            }
            // Rows that JS has not mounted nearby may still turn out shorter.
            landed = landed.filter(|_| feed.awaits_rows()).map(|_| true);
            let all_mounted = feed.mounted.end == feed.rows.len();
            if rested && all_mounted && !feed.rows.is_empty() && reading.estimate.is_some() {
                feed.assert_at_end(&context);
            }
        }
        if feed.offset() > 0.0 {
            let follows = feed.end().1;
            followed += usize::from(follows);
            free += usize::from(!follows);
        }
    }
    (followed, free)
}

/// How often the model runs with each reading.
const ROUNDS: u64 = 2;

/// Seeds that found a list which rested at its end without following it. The reading is what
/// is left of a seed by 100.
const FOUND: [u64; 8] = [807, 1303, 1904, 3303, 4704, 5806, 6806, 29_707];

#[gpui::test]
fn random_edits_input_and_requests_do_what_the_rules_say(app: &mut TestAppContext) {
    let (mut followed, mut free) = ([0; 8], [0; 8]);
    let rounds = (0..ROUNDS).flat_map(|round| (0..8).map(move |kind| round * 100 + kind));
    for seed in rounds.chain(FOUND) {
        let kind = usize::try_from(seed % 100).unwrap();
        let reading = readings().nth(kind).unwrap();
        let (follows, stays) = run(app, seed, reading);
        followed[kind] += follows;
        free[kind] += stays;
    }
    assert!(
        followed.into_iter().chain(free).all(|steps| steps > 80),
        "{followed:?} followed, {free:?} free"
    );
}
