//! Rows of a list are laid out on their own, and only while they are in its window.
use super::super::commit_requests::{list, scroll};
use super::*;
use dekto_core::{
    EstimatedItemExtent, IndexTarget, ItemExtent, ListConfig, ListExtent, ScrollTarget,
};

const LIST: u64 = PARENT;
const ROWS: u64 = 40;
const FIRST_ROW: u64 = MORE;

/// The row at `index`.
fn row_at(index: u64) -> u64 {
    FIRST_ROW + 2 * index
}

/// The box in `row`.
fn content(row: u64) -> u64 {
    row + 1
}

/// A 200 x 100 list whose rows hold a 50 x 20 box each, five points from their edges, and
/// all of these ask.
fn rows(extent: ListExtent) -> Vec<Op> {
    let mut ops = vec![
        view(
            LIST,
            Props {
                list: Some(Box::new(ListConfig {
                    extent,
                    overscan: Some(dekto_core::Overscan::new(0.0).unwrap()),
                    ..list()
                })),
                ..styled(fixed(200.0, 100.0))
            },
        ),
        append(0, LIST),
    ];
    for row in (0..ROWS).map(row_at) {
        ops.extend([
            view(
                row,
                asking(styled(Style {
                    padding: Some([number(5.0); 4].into()),
                    ..Style::default()
                })),
            ),
            append(LIST, row),
        ]);
        ops.extend(asking_box(row, content(row), 50.0, 20.0));
    }
    ops
}

fn to_row(index: u32) -> Op {
    let index = IndexTarget::new(index, 0.0, 0.0).unwrap();
    scroll(LIST, ScrollTarget::Index(index), false)
}

/// What the `count` rows from `first` and the boxes in them report, by identity.
fn told_rows(first: u64, count: u64, height: f64) -> Vec<(u64, [f64; 4])> {
    (first..first + count)
        .map(row_at)
        .flat_map(|row| {
            [
                (row, [0.0, 0.0, 200.0, height]),
                (content(row), [5.0, 5.0, 50.0, 20.0]),
            ]
        })
        .collect()
}

fn fixed_rows() -> ListExtent {
    ListExtent::Fixed(ItemExtent::new(50.0).unwrap())
}

#[gpui::test]
fn a_row_is_told_its_size_once_it_is_in_the_window(app: &mut TestAppContext) {
    let mut window = TestWindow::new(app, rows(fixed_rows())).unwrap();
    // Two rows fill the viewport. The others have no layout.
    assert_told(&mut window, &told_rows(0, 2, 50.0));
    // Further down the rows that come in are told, and no row for the way it goes.
    let before = window.counters();
    window.wheel((50.0, 50.0), -50.0);
    assert_told(&mut window, &told_rows(2, 1, 50.0));
    assert!((window.counters() - before).layout_events > 0);
    window.commit(vec![to_row(20)]).unwrap();
    assert_told(&mut window, &told_rows(20, 2, 50.0));
    // What JS was told of a row outlives its layout.
    window.commit(vec![to_row(0)]).unwrap();
    assert_told(&mut window, &[]);
}

#[gpui::test]
fn scrolling_between_rows_that_stay_compares_nothing(app: &mut TestAppContext) {
    let mut window = TestWindow::new(app, rows(fixed_rows())).unwrap();
    window.commit(vec![to_row(3)]).unwrap();
    window.wheel((50.0, 50.0), 20.0);
    window.take_events();
    window.draw();
    let before = window.counters();
    for delta in [-3.0, -4.0, 5.0] {
        window.wheel((50.0, 50.0), delta);
    }
    let work = window.counters() - before;
    assert!(work.painted > 0);
    assert_eq!(work.layout_events, 0);
    assert_told(&mut window, &[]);
}

#[gpui::test]
fn what_changes_inside_a_row_is_told(app: &mut TestAppContext) {
    let estimated = ListExtent::Estimated(EstimatedItemExtent::new(30.0).unwrap());
    for (extent, grows, taller) in [(fixed_rows(), false, 50.0), (estimated, true, 35.0)] {
        let mut window = TestWindow::new(app, rows(extent)).unwrap();
        super::super::settle(&mut window.cx);
        window.take_events();
        let first = content(FIRST_ROW);
        window.commit(vec![resize(first, 60.0, 20.0)]).unwrap();
        super::super::settle(&mut window.cx);
        assert_told(&mut window, &[(first, [5.0, 5.0, 60.0, 20.0])]);
        // A measured row grows with its content, a fixed one does not.
        window.commit(vec![resize(first, 60.0, 25.0)]).unwrap();
        super::super::settle(&mut window.cx);
        let mut expected = vec![(first, [5.0, 5.0, 60.0, 25.0])];
        if grows {
            expected.insert(0, (FIRST_ROW, [0.0, 0.0, 200.0, taller]));
        }
        assert_told(&mut window, &expected);
        // Every row follows the width of the list.
        window.commit(vec![resize(LIST, 150.0, 50.0)]).unwrap();
        super::super::settle(&mut window.cx);
        let told = frames_of(&window);
        assert_eq!(told[0], (FIRST_ROW, [0.0, 0.0, 150.0, taller]));
        let narrow = |&(_, [_, _, width, _]): &(u64, [f64; 4])| width.total_cmp(&150.0).is_eq();
        assert!(told.iter().all(narrow), "{told:?}");
    }
}

#[gpui::test]
fn a_row_that_is_hidden_is_told_what_changed_when_it_shows(app: &mut TestAppContext) {
    let mut window = TestWindow::new(app, rows(fixed_rows())).unwrap();
    assert_told(&mut window, &told_rows(0, 2, 50.0));
    let first = content(FIRST_ROW);
    window.commit(vec![hide(first, true)]).unwrap();
    window.commit(vec![resize(first, 60.0, 20.0)]).unwrap();
    assert_told(&mut window, &[]);
    window.commit(vec![hide(first, false)]).unwrap();
    assert_told(&mut window, &[(first, [5.0, 5.0, 60.0, 20.0])]);
    // The whole row: the next one takes its place meanwhile.
    window
        .commit(vec![hide(FIRST_ROW, true), resize(first, 70.0, 20.0)])
        .unwrap();
    assert_told(&mut window, &told_rows(2, 1, 50.0));
    window.commit(vec![hide(FIRST_ROW, false)]).unwrap();
    assert_told(&mut window, &[(first, [5.0, 5.0, 70.0, 20.0])]);
}

#[gpui::test]
fn a_view_that_turns_into_a_list_and_back_tells_its_children_both_places(app: &mut TestAppContext) {
    let mut ops = bordered();
    ops.extend(asking_box(PARENT, CHILD, 50.0, 20.0));
    ops.extend(asking_box(PARENT, MORE, 50.0, 20.0));
    let mut window = TestWindow::new(app, ops).unwrap();
    let in_view = [
        (CHILD, [12.0, 12.0, 50.0, 20.0]),
        (MORE, [12.0, 32.0, 50.0, 20.0]),
    ];
    assert_told(&mut window, &in_view);
    let turn = |config| {
        one_patch(
            PARENT,
            PropsPatch {
                list: Some(Box::new(config)),
                ..PropsPatch::default()
            },
        )
    };
    window.commit(turn(Patch::Set(list()))).unwrap();
    let width = frames_of(&window)
        .iter()
        .map(|&(node, frame)| {
            assert!(node == CHILD || node == MORE);
            assert_eq!((frame[0], frame[1], frame[3]), (0.0, 0.0, 20.0));
            frame[2]
        })
        .collect::<Vec<_>>();
    assert_eq!(width.len(), 2);
    window.commit(turn(Patch::Reset)).unwrap();
    assert_told(&mut window, &in_view);
}
