//! A list that shows nothing is told to go to a row or to its end (lst-12). As with an offset, it
//! has no place but its edge until it has content, and goes there then, wherever it was in its
//! look through the empty rows.
use super::*;

/// Where a list is told to go: the row after the middle one, aligned as `scrollToIndex` may
/// align it, or its end.
#[derive(Clone, Copy, Debug)]
enum Jump {
    Row,
    End,
}

impl Jump {
    /// The row that this names in a list of `rows` rows.
    fn row(self, rows: usize) -> usize {
        match self {
            Self::Row => rows / 2 + 1,
            Self::End => rows - 1,
        }
    }

    fn op(self, rows: usize) -> Op {
        let target = match self {
            Self::Row => {
                let row = u32::try_from(self.row(rows)).unwrap();
                ScrollTarget::Index(IndexTarget::new(row, 0.5, 10.0).unwrap())
            }
            Self::End => ScrollTarget::End,
        };
        scroll(LIST, target, false)
    }
}

/// How long the list shows nothing after it is told where to go.
#[derive(Clone, Copy, Debug)]
enum Wait {
    /// Two commits: it has just started to look through its empty rows.
    Commits,
    /// Some frames more: it is in the middle of that.
    Frames,
    /// Until it is at rest: it has been through all of them.
    Rest,
}

/// The list of `reading` at `place`, whose rows get empty in the next commit.
fn emptied(app: &mut TestAppContext, reading: Reading, sticks: bool, place: Place) -> Late {
    let mut late = filled(app, reading, sticks, place);
    let rows = late.feed.rows.len();
    late.resize(0..rows, |_| 0.0);
    late
}

/// Lets the list look through its rows for `wait`.
fn wait(late: &mut Late, wait: Wait) {
    match wait {
        Wait::Commits => {}
        // A list whose rows are all mounted looks through them in 25 frames.
        Wait::Frames => {
            let frames = if late.feed.reading.windowed { 30 } else { 10 };
            for _ in 0..frames {
                frame(late);
            }
        }
        Wait::Rest => late.rest(),
    }
}

fn held(late: &mut Late) -> bool {
    late.feed
        .window
        .read(|surface| surface.renderer.holds_scroll(id(LIST)))
}

/// Whether the list draws no row that takes room.
fn blank(late: &mut Late) -> bool {
    late.feed
        .read_row()
        .is_none_or(|(_, (top, bottom))| bottom <= top)
}

/// The rows get their content. From the first frame that draws any on, the row that the list
/// was told is drawn, and once it is at rest that is where `twin` says.
#[track_caller]
fn fill(late: &mut Late, jump: Jump, twin: Option<(f32, f32)>, context: &str) {
    let rows = late.feed.rows.len();
    let row = jump.row(rows);
    late.resize(0..rows, lines);
    for _ in 0..2_000 {
        if !blank(late) {
            let drawn = late.feed.painted(row);
            assert!(drawn.is_some(), "{context}: row {row} is not drawn");
        }
        if !frame(late) {
            break;
        }
    }
    late.rest();
    late.assert_shown(context);
    assert_eq!(late.feed.painted(row), twin, "{context}");
    assert!(!held(late), "{context}: it is there");
}

/// Where the same list draws the row of `jump`, and whether it is at its end and follows that,
/// if its rows were never empty.
fn twin(app: &mut TestAppContext, reading: Reading, sticks: bool, jump: Jump) -> Late {
    let mut twin = filled(app, reading, sticks, Place::Start);
    let rows = twin.feed.rows.len();
    twin.send(vec![jump.op(rows)]);
    twin.rest();
    assert!(
        twin.feed.painted(jump.row(rows)).is_some(),
        "the twin is there"
    );
    twin
}

#[gpui::test]
fn a_list_told_a_row_or_its_end_while_it_shows_nothing_goes_there_when_it_is_filled(
    app: &mut TestAppContext,
) {
    for reading in [windowed(60.0), plain::reading(60.0)] {
        for sticks in [false, true] {
            for jump in [Jump::Row, Jump::End] {
                let mut twin = twin(app, reading, sticks, jump);
                let rows = twin.feed.rows.len();
                let (there, end) = (twin.feed.painted(jump.row(rows)), twin.feed.end());
                for place in [Place::Start, Place::End] {
                    for waits in [Wait::Commits, Wait::Frames, Wait::Rest] {
                        let context =
                            format!("{reading:?}, sticks {sticks}, {jump:?}, {place:?}, {waits:?}");
                        let mut late = emptied(app, reading, sticks, place);
                        late.send(vec![jump.op(rows)]);
                        assert!(late.deliver() && late.deliver());
                        wait(&mut late, waits);
                        assert!(blank(&mut late), "{context}: it shows a row");
                        fill(&mut late, jump, there, &context);
                        assert_eq!(late.feed.end(), end, "{context}");
                    }
                }
            }
        }
    }
}

/// A wheel while the list shows nothing ends the request, and so does an edit of its rows. It
/// starts at the edge it keeps once it has content.
#[gpui::test]
fn a_wheel_or_an_edit_ends_a_request_to_a_list_that_shows_nothing(app: &mut TestAppContext) {
    for reading in [windowed(60.0), plain::reading(60.0)] {
        for wheel in [true, false] {
            let context = format!("{reading:?}, wheel {wheel}");
            let mut late = emptied(app, reading, false, Place::Start);
            let rows = late.feed.rows.len();
            late.send(vec![Jump::Row.op(rows)]);
            assert!(late.deliver() && late.deliver());
            wait(&mut late, Wait::Frames);
            assert!(held(&mut late), "{context}: it is told where to go");
            if wheel {
                late.wheel(-40.0);
                late.feed.window.step(16);
            } else {
                late.edit(rows - 10, 10, &[]);
                assert!(late.deliver());
            }
            assert!(!held(&mut late), "{context}");
            let rows = late.feed.rows.len();
            late.resize(0..rows, lines);
            late.rest();
            late.assert_shown(&context);
            assert_eq!(late.feed.read_row(), Some((0, (0.0, 20.0))), "{context}");
        }
    }
}
