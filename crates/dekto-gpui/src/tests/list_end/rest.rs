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

fn viewport(late: &mut Late) -> f64 {
    f64::from(late.feed.window.bounds(LIST).unwrap().size.height)
}

/// A list of measured rows, `windowed` or not, to which a few things have happened.
struct Used {
    late: Late,
    case: Case,
    random: Random,
    told: Vec<String>,
}

impl Used {
    /// The list of `seed` at rest, the same each time. `None` if it shows no row, or if a scroll
    /// that it was told before its rows had room still has to take it there.
    fn of(app: &mut TestAppContext, seed: u64, windowed: bool) -> Option<Self> {
        let mut random = Random(0x6c73_7439 + seed);
        let mut case = Case::of(&mut random);
        case.reading.estimate = Some([10.0, 40.0, 100.0, 300.0][random.below(4) as usize]);
        case.reading.windowed = windowed;
        case.rows = [5, 120, 700, 1_500][random.below(4) as usize];
        let mut feed = Feed::closed(app, case.reading);
        feed.overscan = case.overscan;
        feed.open(&[], case.sticks, Vec::new());
        let mut late = Late::new(feed);
        (late.headers, late.sticks) = (case.headers, case.sticks);
        let heights: Vec<_> = (0..case.rows).map(|_| case.height(&mut random)).collect();
        late.edit(0, 0, &heights);
        let told: Vec<_> = (0..random.below(6))
            .map(|_| {
                late.rest();
                act(&mut late, case, &mut random)
            })
            .collect();
        late.rest();
        let held = |surface: &Surface| surface.renderer.holds_scroll(id(LIST));
        let shows = late.feed.read_row().is_some() && !late.feed.window.read(held);
        shows.then_some(Self {
            late,
            case,
            random,
            told,
        })
    }

    /// All rows get empty. Returns whether the list came to rest after that, or is still looking
    /// through them.
    fn empty(&mut self) -> bool {
        let Self { late, random, .. } = self;
        late.resize(0..late.feed.rows.len(), |_| 0.0);
        late.deliver();
        let rests = random.below(2) == 0;
        if rests {
            late.rest();
        } else {
            self.look(60);
            while self.late.deliver() {}
        }
        rests
    }

    /// Fewer than `frames` frames, after some of which JS answers.
    fn look(&mut self, frames: u32) {
        let Self { late, random, .. } = self;
        for _ in 0..random.below(frames) {
            late.feed.window.step(16);
            if random.below(2) == 0 {
                late.answer();
                late.deliver();
            }
        }
    }
}

/// The rows of a list all get empty wherever it is, and their content back at rest or while it
/// looks through them. From the frame of that on, whatever it draws begins with its first row,
/// or ends with its last if it follows its end. Once it has drawn some it is never blank, unless
/// it is `windowed` and JS has taken that row away. Returns whether it was at rest.
fn refill(app: &mut TestAppContext, seed: u64, windowed: bool) -> bool {
    let Some(mut used) = Used::of(app, seed, windowed) else {
        return false;
    };
    let rests = used.empty();
    let Used {
        mut late,
        case,
        mut random,
        told,
    } = used;
    let count = late.feed.rows.len();
    let context = format!("seed {seed}, {case:?}, at rest {rests}, after {told:#?}");
    let blank = late.feed.read_row().is_none();
    let (_, follows) = late.feed.end();
    let heights: Vec<_> = (0..count).map(|_| case.height(&mut random)).collect();
    // JS may have read a request before the fill, and answer it after that.
    let outdated = (random.below(2) == 0)
        .then(|| late.read_request())
        .flatten();
    late.resize(0..count, |row| heights[row]);
    let tall = |height: &f64| *height > 0.0;
    let Some(first) = heights.iter().position(tall).filter(|_| blank) else {
        return false;
    };
    let last = heights.iter().rposition(tall).unwrap_or(first);
    let length: f64 = heights.iter().sum();
    let mut drawn = false;
    let mut look = |late: &mut Late| {
        let at_end = follows && length > viewport(late);
        if let Some(fault) = late.misplaced(at_end, first..last) {
            panic!("{fault}: {context}");
        }
        let shows = late.feed.read_row().is_some();
        let edge = if at_end { last } else { first };
        assert!(
            shows || !drawn || late.awaits(edge),
            "it is blank again: {context}"
        );
        drawn |= shows;
        drawn
    };
    let filled = late.deliver();
    if filled {
        // Where every row it starts with was mounted, the frame of the fill has them.
        assert!(
            look(&mut late) || (windowed && !rests),
            "nothing is drawn: {context}"
        );
    }
    if let Some(range) = outdated {
        late.answer_to(range);
    }
    let mut shown = false;
    for _ in 0..400 {
        let drew = late.feed.window.step(16) > 0;
        shown = look(&mut late);
        if !(late.answer() | late.deliver() | drew) {
            break;
        }
        shown = look(&mut late);
    }
    assert!(shown || !filled, "nothing is ever drawn: {context}");
    late.rest();
    late.assert_shown(&context);
    rests
}

#[gpui::test]
fn a_list_emptied_whole_and_filled_again_begins_at_the_edge_it_keeps(app: &mut TestAppContext) {
    // Beside the first seeds, three of a longer sweep. In two, the first row stayed empty, and
    // the one after it was drawn a frame later than those below it. In the last, the first rows
    // were mounted again, and still taken to be as empty as before that.
    const FOUND: [u64; 3] = [2_642, 9_108, 6_028];
    let seeds = (0..48).chain(FOUND);
    let rests = seeds.filter(|&seed| refill(app, seed, true)).count();
    assert!(rests > 12, "{rests} cases were at rest");
}

#[gpui::test]
fn a_plain_list_emptied_whole_and_filled_again_begins_at_the_edge_it_keeps(
    app: &mut TestAppContext,
) {
    // Beside the first seeds, one of a longer sweep, in which a request moved the list once more
    // after its header had been placed.
    let seeds = (0..48).chain([597]);
    let rests = seeds.filter(|&seed| refill(app, seed, false)).count();
    assert!(rests > 12, "{rests} cases were at rest");
}

/// When a list of empty rows is told an offset.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Told {
    /// Some frames before they get their content.
    Before,
    /// In the commit that brings it.
    Along,
}

/// Where a list of empty rows is told to go.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Aim {
    Offset,
    /// A row, with the default alignment (lst-12).
    Row,
    End,
}

/// The rows of a list all get empty and their content back, and it is told an offset with that or
/// before it. It stands there from the first frame on that shows any, or at its end if its rows do
/// not reach that far. It has to take those that it does not measure to be as long as estimated,
/// so it may end before the offset, but not before the rows end at the shorter of the two. Its
/// twin, whose rows never were empty, is told the same. That remembers how long they are, so the
/// two show the same only where each row above the place is laid out. Returns whether the twin
/// stands at the offset too.
///
/// Told a row or its end, it draws that row, or is at its end, from the first frame on that
/// shows any. The rows in view there are measured in both, so it rests as its twin does.
fn tell(app: &mut TestAppContext, seed: u64, windowed: bool, aim: Aim) -> bool {
    let Some(mut used) = Used::of(app, seed, windowed) else {
        return false;
    };
    let heights: Vec<_> = used.late.feed.rows.iter().map(|row| row.height).collect();
    let rests = used.empty();
    let reach = [120, 1_000, 8_000, 60_000][used.random.below(4) as usize];
    let drawn = 1 + used.random.below(reach);
    let offset = f64::from(drawn);
    let row = usize::try_from(drawn).unwrap() % heights.len();
    let target = match aim {
        Aim::Offset => to_offset(offset),
        Aim::Row => to_row(row),
        Aim::End => to_end(),
    };
    let when = [Told::Before, Told::Along][used.random.below(2) as usize];
    if when == Told::Before {
        used.late.send(vec![target.clone()]);
        used.late.deliver();
        used.look(12);
        while used.late.deliver() {}
    }
    let blank = used.late.feed.read_row().is_none();
    let Used {
        mut late,
        case,
        told,
        ..
    } = used;
    if !blank {
        return false;
    }
    let context = format!(
        "seed {seed}, {case:?}, at rest {rests}, told {target:?} {when:?}, after {told:#?}"
    );
    late.resize(0..heights.len(), |row| heights[row]);
    if when == Told::Along {
        late.send_along(vec![target.clone()]);
    }
    while late.deliver() {}
    let estimate = case.reading.estimate.expect("rows that are measured");
    let length: f64 = heights.iter().map(|height| height.min(estimate)).sum();
    let least = offset.min(length - viewport(&mut late));
    let stands = |late: &mut Late| match aim {
        Aim::Offset => {
            let now = late.feed.offset();
            now.to_bits() == offset.to_bits() || (now < offset && now >= least && late.feed.end().0)
        }
        // A row that JS has not mounted is a placeholder.
        Aim::Row => heights[row] <= 0.0 || late.feed.painted(row).is_some() || late.awaits(row),
        Aim::End => late.feed.end().0,
    };
    for _ in 0..400 {
        if late.feed.read_row().is_some() {
            let now = late.feed.offset();
            assert!(stands(&mut late), "it is at {now}: {context}");
        }
        let drew = late.feed.window.step(16) > 0;
        if !(drew | late.answer() | late.deliver()) {
            break;
        }
    }
    late.rest();
    late.assert_shown(&context);
    let now = late.feed.offset();
    assert!(stands(&mut late), "it rests at {now}: {context}");

    let mut twin = Used::of(app, seed, windowed).expect("the same list").late;
    twin.send(vec![target]);
    twin.rest();
    if aim != Aim::Offset {
        // A twin told its end may rest short of it, if its rows are much shorter than estimated
        // and none beyond the viewport is laid out (lst-12, seeds 264 and 912 of a sweep).
        let reached = aim == Aim::Row || twin.feed.end().0;
        if reached {
            assert_eq!(late.feed.read_row(), twin.feed.read_row(), "{context}");
        }
        return reached;
    }
    let reached = twin.feed.offset().to_bits() == offset.to_bits();
    // Where each row above is laid out too, what stands there is no estimate.
    if reached && offset <= case.overscan.min(least) {
        assert_eq!(late.feed.read_row(), twin.feed.read_row(), "{context}");
    }
    reached
}

#[gpui::test]
fn a_list_told_an_offset_with_its_content_stands_there(app: &mut TestAppContext) {
    for windowed in [false, true] {
        // Beside the first seeds, five of longer sweeps. In two, many rows had no content
        // before they were emptied, and so only a few get it back. In the third, JS mounts the
        // rows above the place after those that are in view there. In the fourth, the rows that
        // it has mounted when they get their content are out of reach of the end that it keeps.
        // In the last, the offset is far out of reach while the rows are taken for empty.
        let seeds = (0..48).chain([181, 2_370, 762, 6_700, 1_179]);
        let told = seeds
            .filter(|&seed| tell(app, seed, windowed, Aim::Offset))
            .count();
        assert!(told > 12, "{told} cases, windowed {windowed}");
    }
}

#[gpui::test]
fn a_list_told_a_row_or_its_end_with_its_content_goes_there(app: &mut TestAppContext) {
    for windowed in [false, true] {
        for aim in [Aim::Row, Aim::End] {
            let told = (0..24)
                .filter(|&seed| tell(app, seed, windowed, aim))
                .count();
            assert!(told > 6, "{told} cases, windowed {windowed}, {aim:?}");
        }
    }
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
