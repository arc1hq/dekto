//! Which derived nodes link to which after commits that release some of them: a list
//! releases rows and whole subtrees while the commit is under way, and no node that stays
//! may keep a link to what was released.
use super::super::animation::restyle;
use super::super::commit_requests::{list, scroll};
use super::super::random::Random;
use super::*;
use dekto_core::{
    EstimatedItemExtent, IndexTarget, ListAxis, ListExtent, ListMetadata, ListRowKind,
    ListRowMetadata, ListRowsRequest, ListRun, ListSplice, NonNegative, Scroll, ScrollOffset,
    ScrollTarget, Split, SplitPane, SplitPaneRequest, StepperProps, Table, TableCell,
    TextInputProps, ViewDeclarations, ViewPatch, WindowExtent, WindowSpec,
};
use std::collections::{BTreeMap, BTreeSet};

mod arrivals;
mod changes;
mod empty;
mod random;
mod selection;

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

/// What a View keeps its children as.
enum Kept {
    Plain,
    List(ListConfig),
    Split,
    Scroller(Scroll),
}

/// Makes View `node` keep its children another way, and no more as it did.
fn keep(node: u64, kept: Kept) -> Op {
    let mut list = Patch::Reset;
    let mut scroll = Patch::Reset;
    let mut split = Patch::Reset;
    match kept {
        Kept::Plain => {}
        Kept::List(config) => list = Patch::Set(config),
        Kept::Split => split = Patch::Set(Split::default()),
        Kept::Scroller(axes) => scroll = Patch::Set(axes),
    }
    patch(
        node,
        PropsPatch {
            list: Some(Box::new(list)),
            scroll,
            view: ViewPatch {
                split,
                ..ViewPatch::default()
            }
            .into(),
            ..PropsPatch::default()
        },
    )
}

/// Turns `node` into a list of 20-point rows, or back into a View.
fn turn(node: u64, config: Option<ListConfig>) -> Op {
    keep(node, config.map_or(Kept::Plain, Kept::List))
}

/// A windowed list, of 20-point rows or of rows it measures.
fn windowed(measured: bool) -> ListConfig {
    let mut config = ListConfig {
        windowed: true,
        ..list()
    };
    if measured {
        config.extent = ListExtent::Estimated(EstimatedItemExtent::new(45.0).expect("estimate"));
    }
    config
}

fn declares(view: ViewDeclarations) -> Props {
    Props {
        view: view.into(),
        ..percent(50.0)
    }
}

fn split() -> Props {
    declares(ViewDeclarations {
        split: Some(Split::default()),
        ..ViewDeclarations::default()
    })
}

fn pane() -> ViewDeclarations {
    ViewDeclarations {
        split_pane: Some(SplitPane::default()),
        ..ViewDeclarations::default()
    }
}

fn input(node: u64, props: Props) -> Op {
    Op::Create {
        id: id(node),
        kind: Kind::TextInput(Box::new(TextInputProps {
            props,
            ..TextInputProps::default()
        })),
    }
}

fn stepper(node: u64, props: Props) -> Op {
    Op::Create {
        id: id(node),
        kind: Kind::Stepper(Box::new(StepperProps {
            props,
            ..StepperProps::default()
        })),
    }
}

/// A command to pane `node`: a size, a collapse or both.
fn command(node: u64, size: Option<NonNegative>, collapsed: Option<bool>) -> Op {
    Op::SetSplitPane(SplitPaneRequest::new(id(node), size, collapsed).expect("a command"))
}

/// The IDs [`table`] uses, `node` included.
const TABLE_NODES: u64 = 17;

/// Table `node` of two columns and four rows, of which three are in view.
fn table(node: u64) -> Vec<Op> {
    let (header, body) = (node + 1, node + 4);
    let mut ops = vec![
        view(
            node,
            Props {
                view: ViewDeclarations {
                    table: Some(Table::default()),
                    ..ViewDeclarations::default()
                }
                .into(),
                ..styled(sized(200.0, 80.0))
            },
        ),
        view(header, split()),
        append(node, header),
        view(node + 2, declares(pane())),
        append(header, node + 2),
        view(node + 3, declares(pane())),
        append(header, node + 3),
        view(
            body,
            Props {
                list: Some(Box::new(list())),
                ..styled(sized(200.0, 50.0))
            },
        ),
        append(node, body),
    ];
    for row in (body + 1..node + TABLE_NODES).step_by(3) {
        ops.extend([view(row, percent(50.0)), append(body, row)]);
        for (cell, column) in [(row + 1, 0), (row + 2, 1)] {
            let cells = ViewDeclarations {
                table_cell: Some(TableCell::new(column).expect("a column")),
                ..ViewDeclarations::default()
            };
            ops.extend([view(cell, declares(cells)), append(row, cell)]);
        }
    }
    ops
}

/// Declares `count` rows of windowed list `node`, in place of the `replaced` ones it had:
/// its children, which are the first `mounted`, and others that are not mounted.
fn rows(node: u64, revision: u64, mounted: u32, replaced: u32, count: u32) -> Op {
    let run = (mounted > 0).then_some(ListRun {
        start: 0,
        count: mounted,
    });
    let splice = ListSplice {
        at: 0,
        remove: replaced,
        insert: count,
    };
    let runs = run.into_iter().collect();
    let request = ListRowsRequest::new(id(node), revision, count, runs, Box::new([splice]));
    Op::ListRows(Box::new(request.expect("valid rows")))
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
/// are in its window. The renderer knows every list of its window, and keeps nothing for a
/// node that is gone or in another window.
#[track_caller]
fn assert_linked(window: &mut TestWindow, context: &str) {
    window.read_with(|surface, cx| {
        let tree = surface.tree(cx);
        let derived = surface.renderer.derived();
        // Where a detached node is held the tree does not say.
        let elsewhere = |node: NodeRef<'_>| {
            let top = std::iter::successors(Some(node), |node| node.parent()).last();
            top.is_some_and(|top| matches!(top.kind(), NodeKind::Root) && top.id() != surface.root)
        };
        let lists = surface.renderer.declared_lists();
        for node in tree.nodes() {
            let list = crate::retained::props(node).is_some_and(|props| props.list.is_some());
            let top = std::iter::successors(Some(node), |node| node.parent()).last();
            if list && top.is_some_and(|top| top.id() == surface.root) {
                let known = lists.contains(&node.id());
                assert!(known, "{context}: list {} is not known", node.id().get());
            }
        }
        let lists = lists.into_iter().map(|id| ("lists", id));
        for (store, id) in lists.chain(surface.renderer.kept()) {
            let held = tree.get(id).is_some_and(|node| !elsewhere(node));
            assert!(
                held,
                "{context}: {store} keeps {}, which is not here",
                id.get()
            );
        }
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
