//! Edits, input and requests at random against a windowed list whose JS answers late. Once
//! nothing moves and JS has answered, the list shows its rows, and nothing is asked for.
use super::super::random::Random;
use super::late::Late;
use super::*;

/// Up to five lines, as many rows have.
fn height(random: &mut Random) -> f64 {
    match random.below(16) {
        0..2 => 0.0,
        2 => 400.0,
        3 => 1.0,
        _ => f64::from(1 + random.below(5)) * 20.0,
    }
}

/// What one seed is about.
#[derive(Clone, Copy, Debug)]
struct Case {
    reading: Reading,
    sticks: bool,
    headers: Option<usize>,
    /// The points beyond the viewport that are laid out.
    overscan: f64,
    rows: u32,
}

impl Case {
    fn of(random: &mut Random) -> Self {
        let estimate = [None, Some(10.0), Some(40.0), Some(100.0), Some(300.0)];
        Self {
            reading: Reading {
                windowed: true,
                estimate: estimate[random.below(5) as usize],
            },
            sticks: random.below(3) == 0,
            headers: (random.below(3) == 0).then(|| 3 + random.below(40) as usize),
            overscan: [0.0, 80.0, VIEWPORT, 900.0][random.below(4) as usize],
            rows: [0, 5, 40, 120, 400][random.below(5) as usize],
        }
    }

    fn height(self, random: &mut Random) -> f64 {
        // A list that does not measure its rows gives each of them 100 points.
        self.reading.estimate.map_or(100.0, |_| height(random))
    }
}

/// One thing that happens.
fn act(late: &mut Late, case: Case, random: &mut Random) -> String {
    let count = late.feed.rows.len();
    let bound = u32::try_from(count).unwrap();
    match random.below(16) {
        0..6 => {
            let reach = [2, 60, 400, 3_000, 20_000][random.below(5) as usize];
            let by = f64::from(random.below(reach * 4)) / 4.0;
            let by = if random.below(2) == 0 { -by } else { by };
            late.wheel(-crate::style::number(by));
            format!("wheel {by}")
        }
        6 | 7 => {
            let at = random.through(bound) as usize;
            let at = [0, count, at][random.below(3) as usize];
            let most = [(3, 3), (60, 30), (500, 150)][random.below(3) as usize];
            let remove = (random.below(most.0) as usize).min(count - at);
            let insert = random.below(most.1);
            let insert = if count > 500 { 0 } else { insert };
            let heights: Vec<_> = (0..insert).map(|_| case.height(random)).collect();
            late.edit(at, remove, &heights);
            format!("{remove} rows at {at} make way for {heights:?}")
        }
        8..11 if case.reading.estimate.is_some() && count > 0 => {
            let from = random.below(bound) as usize;
            let rows = match random.below(4) {
                0 => 0..count,
                1 => from..from + 1,
                _ => from..(from + 1 + random.below(60) as usize).min(count),
            };
            let shown = format!("{rows:?}");
            if random.below(3) == 0 {
                late.resize(rows, |_| 0.0);
                return format!("{shown} empty");
            }
            let heights: Vec<_> = (0..count).map(|_| height(random)).collect();
            late.resize(rows, |row| heights[row]);
            format!("{shown} of other heights")
        }
        11 | 12 => {
            let target = match random.below(4) {
                0 if count > 0 => to_row(random.below(bound) as usize),
                1 => to_end(),
                2 => to_offset(f64::from(random.below(8_000))),
                _ => to_offset(0.0),
            };
            let shown = format!("{target:?}");
            late.send(vec![target]);
            shown
        }
        13 => {
            let length = f64::from(40 + random.below(500));
            late.send(vec![super::super::scroll_requests::resize(
                LIST, 100.0, length,
            )]);
            format!("a viewport of {length}")
        }
        _ => "nothing".into(),
    }
}

/// One case of `steps` steps. Returns how often it came to rest.
fn run(app: &mut TestAppContext, seed: u64, steps: u32) -> usize {
    let mut random = Random(0x6c73_7437 + seed);
    let case = Case::of(&mut random);
    let mut feed = Feed::closed(app, case.reading);
    feed.overscan = case.overscan;
    feed.open(&[], case.sticks, Vec::new());
    let mut late = Late::new(feed);
    (late.headers, late.sticks) = (case.headers, case.sticks);
    let heights: Vec<_> = (0..case.rows).map(|_| case.height(&mut random)).collect();
    late.edit(0, 0, &heights);
    // How often JS gets to read and native to receive: in some cases hardly ever.
    let lag = [1, 2, 6][random.below(3) as usize];
    let (mut rests, mut told) = (0, Vec::new());
    for step in 0..steps {
        told.push(act(&mut late, case, &mut random));
        for _ in 0..random.below(4) {
            late.feed.window.step(16);
            if random.below(lag) == 0 {
                late.deliver();
            }
            if random.below(lag) == 0 {
                late.answer();
            }
        }
        if random.below(4) == 0 {
            late.rest();
            rests += 1;
            let since = &told[told.len().saturating_sub(6)..];
            let context = format!("seed {seed}, {case:?}, step {step}, after {since:#?}");
            late.assert_shown(&context);
        }
    }
    rests
}

#[gpui::test]
fn a_list_at_rest_shows_its_rows_and_asks_for_nothing(app: &mut TestAppContext) {
    // Beside the first seeds, three of longer sweeps. In one, empty rows had taken the place of
    // rows in view in a request. In another, a header is mounted beside the range. In the last,
    // a row got content in a list of empty ones, which had too few of those mounted to hear it.
    const FOUND: [u64; 3] = [36_358, 59_698, 208_820];
    let rests: usize = (0..48).chain(FOUND).map(|seed| run(app, seed, 60)).sum();
    assert!(rests > 500, "{rests} cases came to rest");
}
