//! Which derived nodes link to which after commits that release some of them: a list
//! releases rows and whole subtrees while the commit is under way, and no node that stays
//! may keep a link to what was released.
use super::super::commit_requests::{list, scroll};
use super::super::random::Random;
use super::*;
use dekto_core::{
    EstimatedItemExtent, ListExtent, ListRowsRequest, ListRun, ListSplice, Scroll, ScrollOffset,
    ScrollTarget, WindowExtent, WindowSpec,
};
use std::collections::{BTreeMap, BTreeSet};

mod random;

/// The root of the window beside the main one.
const WINDOW: u64 = 1;
const OUTER: u64 = 65_600;
const CONTENT: u64 = 65_601;
const CONTROL: u64 = 65_602;
const INSIDE: u64 = 65_603;
const OTHER: u64 = 65_604;
/// The list of [`long_list`] in the tests that mount it first, and its last row.
const LONG: u64 = 65_570;
const LAST_ROW: u64 = LONG + 20;

fn percent(width: f64) -> Props {
    styled(Style {
        width: Some(Length::Percent(number(width))),
        height: Some(points(20.0)),
        ..Style::default()
    })
}

fn hidden(props: Props) -> Props {
    Props {
        hidden: true,
        ..props
    }
}

/// Turns `node` into a list of 20-point rows, or back into a View.
fn turn(node: u64, config: Option<ListConfig>) -> Op {
    let config = config.map_or(Patch::Reset, Patch::Set);
    patch(
        node,
        PropsPatch {
            list: Some(Box::new(config)),
            scroll: Patch::Reset,
            ..PropsPatch::default()
        },
    )
}

fn move_to(from: u64, to: u64, node: u64) -> [Op; 2] {
    [fixtures::remove(from, node), append(to, node)]
}

fn open_window() -> Op {
    Op::OpenWindow {
        root: id(WINDOW),
        window: WindowSpec::new(
            WindowExtent::new(480.0).expect("test width"),
            WindowExtent::new(360.0).expect("test height"),
        ),
    }
}

/// `OUTER` holds `CONTENT`, which holds `CONTROL`, which holds `INSIDE`; `OTHER` is empty.
/// The control starts hidden if `conceal`.
fn nested(conceal: bool) -> Vec<Op> {
    let control = percent(50.0);
    vec![
        view(OUTER, styled(list_style())),
        append(0, OUTER),
        view(CONTENT, percent(50.0)),
        append(OUTER, CONTENT),
        view(CONTROL, if conceal { hidden(control) } else { control }),
        append(CONTENT, CONTROL),
        view(INSIDE, percent(50.0)),
        append(CONTROL, INSIDE),
        view(OTHER, percent(50.0)),
        append(0, OTHER),
    ]
}

/// List `node` of twenty rows, of which five are in view; their IDs follow its own.
fn long_list(node: u64) -> Vec<Op> {
    let mut ops = vec![
        view(
            node,
            Props {
                list: Some(Box::new(list())),
                ..styled(list_style())
            },
        ),
        append(0, node),
    ];
    for row in node + 1..=node + 20 {
        ops.extend([view(row, percent(50.0)), append(node, row)]);
    }
    ops
}

/// Every derived node names its core parent, and a list's rows are derived only while they
/// are in its window.
#[track_caller]
fn assert_linked(window: &mut TestWindow, context: &str) {
    window.read_with(|surface, cx| {
        let tree = surface.tree(cx);
        let derived = surface.renderer.derived();
        let windows: BTreeMap<_, _> = derived
            .iter()
            .map(|node| {
                (
                    node.id,
                    node.children.iter().copied().collect::<BTreeSet<_>>(),
                )
            })
            .collect();
        for node in &derived {
            let core = tree.get(node.id).expect("a derived node is live");
            let parent = core.parent();
            assert_eq!(
                node.parent,
                parent.map(NodeRef::id),
                "{context}: the parent of {}",
                node.id.get()
            );
            let Some(parent) = parent else { continue };
            let lists = crate::retained::props(parent).is_some_and(|props| props.list.is_some());
            if lists {
                assert!(
                    windows[&parent.id()].contains(&node.id),
                    "{context}: {} is derived outside the window of {}",
                    node.id.get(),
                    parent.id().get()
                );
            }
        }
    });
}

#[test]
fn a_hidden_node_leaves_the_content_of_a_view_that_becomes_a_list() {
    let leave: [(&str, Vec<Op>); 4] = [
        ("stays", vec![]),
        ("detached", vec![fixtures::remove(CONTENT, CONTROL)]),
        ("moved", move_to(CONTENT, OTHER, CONTROL).to_vec()),
        (
            "destroyed",
            vec![
                fixtures::remove(CONTENT, CONTROL),
                Op::Destroy { id: id(CONTROL) },
            ],
        ),
    ];
    for (context, ops) in leave {
        for first in [false, true] {
            let mut window = TestWindow::committed(nested(true)).expect("accepted");
            let mut batch = ops.clone();
            batch.insert(if first { 0 } else { ops.len() }, turn(OUTER, Some(list())));
            window.commit(batch).expect("accepted");
            assert_linked(&mut window, context);
            // The released slots are handed out again.
            window.commit(long_list(OTHER + 1)).expect("accepted");
            assert_linked(&mut window, context);
        }
    }
}

#[test]
fn a_view_that_becomes_a_row_outside_the_window_is_released() {
    for detached in [false, true] {
        let mut ops = long_list(LONG);
        ops.extend(nested(false));
        let mut window = TestWindow::committed(ops).expect("accepted");
        if detached {
            window
                .commit(vec![fixtures::remove(CONTENT, CONTROL)])
                .expect("accepted");
            window
                .commit(vec![append(LONG, CONTROL)])
                .expect("accepted");
        } else {
            window
                .commit(move_to(CONTENT, LONG, CONTROL).to_vec())
                .expect("accepted");
        }
        assert_linked(&mut window, "row");
        window
            .commit(vec![
                fixtures::remove(OUTER, CONTENT),
                Op::Destroy { id: id(CONTENT) },
            ])
            .expect("accepted");
        window
            .commit(move_to(LONG, OTHER, CONTROL).to_vec())
            .expect("accepted");
        assert_linked(&mut window, "moved on");
    }
}

#[test]
fn a_detached_view_attached_inside_an_omitted_row_is_released_whole() {
    let mut ops = long_list(LONG);
    ops.extend(nested(false));
    let mut window = TestWindow::committed(ops).expect("accepted");
    window
        .commit(vec![fixtures::remove(CONTENT, CONTROL)])
        .expect("accepted");
    window
        .commit(vec![append(LAST_ROW, CONTROL)])
        .expect("accepted");
    assert_linked(&mut window, "omitted");
    window.commit(vec![hide(INSIDE, true)]).expect("accepted");
    window
        .commit(move_to(CONTROL, OTHER, INSIDE).to_vec())
        .expect("accepted");
    assert_linked(&mut window, "moved out");
}

#[test]
fn a_node_under_a_new_view_in_a_moved_row_is_released_with_the_row() {
    const FRESH: u64 = 65_700;
    let mut ops = long_list(LONG);
    ops.extend(nested(false));
    let mut window = TestWindow::committed(ops).expect("accepted");
    // `OTHER` becomes the last row and takes the control inside a View that is new.
    let mut ops = move_to(0, LONG, OTHER).to_vec();
    ops.extend([view(FRESH, percent(50.0)), append(OTHER, FRESH)]);
    ops.extend(move_to(CONTENT, FRESH, CONTROL));
    window.commit(ops).expect("accepted");
    assert_linked(&mut window, "released");
}

#[test]
fn a_hidden_node_leaves_for_another_window_as_its_content_becomes_a_row() {
    for back in [false, true] {
        let mut ops = vec![open_window()];
        ops.extend(nested(true));
        let (from, to) = if back { (WINDOW, 0) } else { (0, WINDOW) };
        if back {
            ops.extend(move_to(0, WINDOW, OUTER));
        }
        let mut main = TestWindow::committed(ops).expect("accepted");
        let mut beside = main.beside(WINDOW);
        let mut ops = vec![turn(OUTER, Some(list()))];
        ops.extend(move_to(CONTENT, to, CONTROL));
        main.commit(ops).expect("accepted");
        for window in [&mut main, &mut beside] {
            assert_linked(window, &format!("from {from}"));
        }
    }
}

#[test]
fn a_node_moves_below_one_that_arrives_from_another_window() {
    for list_parent in [false, true] {
        let mut ops = vec![open_window()];
        ops.extend(nested(false));
        ops.extend(move_to(0, WINDOW, OTHER));
        let mut main = TestWindow::committed(ops).expect("accepted");
        let mut beside = main.beside(WINDOW);
        if list_parent {
            main.commit(vec![turn(CONTENT, Some(list()))])
                .expect("accepted");
        }
        // `OTHER` comes back to the main window, and takes the control with it.
        let mut ops = move_to(WINDOW, 0, OTHER).to_vec();
        ops.extend(move_to(CONTENT, OTHER, CONTROL));
        main.commit(ops).expect("accepted");
        for window in [&mut main, &mut beside] {
            assert_linked(window, &format!("out of a list: {list_parent}"));
        }
    }
}
