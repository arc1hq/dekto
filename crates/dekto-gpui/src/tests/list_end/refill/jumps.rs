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

/// What a list that shows nothing and is at rest is told: an offset, a row or its end.
fn requests(rows: usize) -> [(&'static str, Op); 3] {
    [
        ("offset", to_offset(600.0)),
        ("row", Jump::Row.op(rows)),
        ("end", Jump::End.op(rows)),
    ]
}

/// The list of `reading` at its start, whose rows are empty, that has been through them all and
/// is told `request` (lst-13).
fn told_at_rest(app: &mut TestAppContext, reading: Reading, request: Op, context: &str) -> Late {
    let mut late = emptied(app, reading, false, Place::Start);
    late.rest();
    late.send(vec![request]);
    assert!(late.deliver());
    late.rest();
    assert!(blank(&mut late), "{context}: it shows a row");
    assert!(held(&mut late), "{context}: it is told where to go");
    late
}

/// A list at rest that shows nothing cannot move, and a wheel over it is still newer than what
/// it was told (lst-13). A wheel of nothing reaches no list and ends nothing.
#[gpui::test]
fn a_wheel_over_a_list_that_shows_nothing_ends_what_it_was_told(app: &mut TestAppContext) {
    for reading in [windowed(60.0), plain::reading(60.0)] {
        for delta in [-40.0, 40.0, 0.0] {
            let rows = late_rows(reading);
            for (name, request) in requests(rows) {
                let context = format!("{reading:?}, {name}, wheel {delta}");
                let mut late = told_at_rest(app, reading, request, &context);
                late.wheel(delta);
                late.feed.window.step(16);
                assert_eq!(held(&mut late), delta == 0.0, "{context}");
                late.resize(0..rows, lines);
                late.rest();
                late.assert_shown(&context);
                if delta != 0.0 {
                    assert_eq!(late.feed.read_row(), Some((0, (0.0, 20.0))), "{context}");
                }
            }
        }
    }
}

/// How many rows a list of `reading` has in these tests.
fn late_rows(reading: Reading) -> usize {
    if reading.windowed { ROWS } else { plain::ROWS }
}

/// A list held to its end, whose last rows JS has not mounted, is at its end already. A wheel
/// that cannot move it further leaves it held there, as before lst-13.
#[gpui::test]
fn a_wheel_that_cannot_move_a_list_keeps_it_held_to_its_end(app: &mut TestAppContext) {
    let mut late = filled(app, windowed(60.0), false, Place::Start);
    late.send(vec![to_end()]);
    assert!(late.deliver());
    let mut frames = 0;
    while late.feed.window.step(16) > 0 {
        frames += 1;
        assert!(frames < 8, "nobody waits for a frame");
    }
    let offset = late.feed.offset();
    assert!(
        held(&mut late) && late.feed.end().0,
        "it is at its end, held"
    );
    late.wheel(-40.0);
    late.feed.window.step(16);
    assert!(held(&mut late), "a wheel that moves nothing");
    assert_eq!(late.feed.offset().to_bits(), offset.to_bits());
}

/// Where a press is.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Pressed {
    /// A View with `press` beside the list, which a press does not focus, as a Button.
    Button,
    /// A focusable View beside the list.
    Field,
    /// Selectable words beside the list, which take the focus from the field.
    Words,
    /// A window-drag area beside the list.
    Drag,
    /// The list, which has no row that takes room.
    List,
}

impl Pressed {
    /// Its node, of those [`beside`] made from `first` on.
    fn node(self, first: u64) -> u64 {
        match self {
            Self::Button => first + 2,
            Self::Field => first + 3,
            Self::Words => first + 4,
            Self::Drag => first + 6,
            Self::List => LIST,
        }
    }
}

/// JS puts a View that scrolls (`first`) and what [`Pressed`] names beside the list, below it,
/// with the ids it takes next. Returns the first of those.
fn beside(late: &mut Late) -> u64 {
    let first = late.feed.next;
    late.feed.next += 7;
    let node = |pressed: Pressed| pressed.node(first);
    let drag = Props {
        view: dekto_core::ViewDeclarations {
            window_drag: true,
            ..dekto_core::ViewDeclarations::default()
        }
        .into(),
        ..styled(sized(100.0, 30.0))
    };
    let mut ops = crate::tests::scroll_requests::scrolled(0, first, first + 1);
    ops.extend([
        view(
            node(Pressed::Button),
            Props {
                press: true,
                focusable: dekto_core::Focusable::Keyboard,
                ..styled(sized(100.0, 30.0))
            },
        ),
        append(0, node(Pressed::Button)),
        view(node(Pressed::Field), control()),
        append(0, node(Pressed::Field)),
        text(
            node(Pressed::Words),
            Props {
                selectable: true,
                ..Props::default()
            },
        ),
        append(0, node(Pressed::Words)),
        raw(first + 5, "selectable"),
        append(node(Pressed::Words), first + 5),
        view(node(Pressed::Drag), drag),
        append(0, node(Pressed::Drag)),
    ]);
    late.send(ops);
    first
}

/// A press at the top left of `node`.
fn press_on(late: &mut Late, node: u64) {
    let bounds = late.feed.window.bounds(node).unwrap();
    late.feed
        .window
        .click(bounds.origin + point(px(5.0), px(5.0)));
    late.feed.window.step(16);
}

/// A press ends what the lists it lies in were told, and leaves alone what other lists were,
/// whether it focuses something else, takes the focus away or neither (lst-13).
#[gpui::test]
fn a_press_ends_only_what_the_lists_it_lies_in_were_told(app: &mut TestAppContext) {
    let mut wrong = Vec::new();
    for reading in [windowed(60.0), plain::reading(60.0)] {
        let rows = late_rows(reading);
        for pressed in [
            Pressed::Button,
            Pressed::Field,
            Pressed::Words,
            Pressed::Drag,
            Pressed::List,
        ] {
            let context = format!("{reading:?}, {pressed:?}");
            let mut late = emptied(app, reading, false, Place::Start);
            let first = beside(&mut late);
            late.rest();
            let field = id(Pressed::Field.node(first));
            if pressed == Pressed::Words {
                press_on(&mut late, Pressed::Field.node(first));
                assert_eq!(late.feed.window.focus_target(), Some(field));
            }
            late.send(vec![Jump::Row.op(rows)]);
            assert!(late.deliver());
            late.rest();
            assert!(held(&mut late), "{context}: it is told where to go");
            press_on(&mut late, pressed.node(first));
            let focused = (pressed == Pressed::Field).then_some(field);
            assert_eq!(late.feed.window.focus_target(), focused, "{context}");
            if held(&mut late) != (pressed != Pressed::List) {
                wrong.push(context);
                continue;
            }
            late.resize(0..rows, lines);
            late.rest();
            late.assert_shown(&context);
            if pressed == Pressed::List {
                assert_eq!(late.feed.read_row(), Some((0, (0.0, 20.0))), "{context}");
            } else {
                let row = Jump::Row.row(rows);
                assert!(late.feed.painted(row).is_some(), "{context}: row {row}");
            }
        }
    }
    assert!(wrong.is_empty(), "held wrong after the press: {wrong:#?}");
}

/// A wheel that moves a View beside the list leaves alone what the list was told (lst-13).
#[gpui::test]
fn a_wheel_that_moves_another_scroll_view_leaves_what_a_list_was_told(app: &mut TestAppContext) {
    for reading in [windowed(60.0), plain::reading(60.0)] {
        let rows = late_rows(reading);
        let context = format!("{reading:?}");
        let mut late = emptied(app, reading, false, Place::Start);
        let other = beside(&mut late);
        late.rest();
        late.send(vec![Jump::Row.op(rows)]);
        assert!(late.deliver());
        late.rest();
        assert!(held(&mut late), "{context}: it is told where to go");
        let inside = late.feed.window.bounds(other).unwrap().center();
        late.feed.window.wheel(inside, -40.0);
        late.feed.window.step(16);
        let moved = late
            .feed
            .window
            .read(|surface| surface.renderer.logical_scroll_offset(id(other)))
            .unwrap();
        assert!(moved.y > 0.0, "{context}: the View moves");
        assert!(held(&mut late), "{context}");
        late.resize(0..rows, lines);
        late.rest();
        late.assert_shown(&context);
        let row = Jump::Row.row(rows);
        assert!(late.feed.painted(row).is_some(), "{context}: row {row}");
    }
}
