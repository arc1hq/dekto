//! The router alone, over real trees: every `ChangeSet` field's routing, holders across
//! commits, transplants and the work counts that keep it linear. Through the module's
//! crate API only, so the module itself carries no test attribute.
use crate::tests::fixtures::view;
use crate::tests::{batch, id};
use crate::window_router::{Counters, Routed, Slice, Split, WindowRouter};
use dekto_core::{
    ChangeSet, Event, EventKind, FocusRequest, ListScroll, ListSplice, NodeId, Op, PaneCommand,
    Props, PropsPatch, ScrollTarget, SelectionEdge, Tree, WindowExtent, WindowSpec,
};

/// The secondary window root the tests open beside the main root `0`.
const WINDOW: u64 = 1;

/// Element `value` as a JS identity: small numbers name roots, the rest are offsets
/// above the first JS identity, which every test creates in increasing order.
fn key(value: u64) -> u64 {
    if value < 10 {
        value
    } else {
        dekto_core::FIRST_NODE_ID + value
    }
}

fn n(value: u64) -> NodeId {
    id(key(value))
}

fn append(parent: u64, child: u64) -> Op {
    crate::tests::fixtures::append(key(parent), key(child))
}

fn open(root: u64) -> Op {
    let extent = |points| WindowExtent::new(points).unwrap();
    Op::OpenWindow {
        root: id(root),
        window: WindowSpec::new(extent(480.0), extent(360.0)),
    }
}

fn close(root: u64) -> Op {
    Op::CloseWindow { root: id(root) }
}

fn node(node: u64) -> Op {
    view(key(node), Props::default())
}

fn remove(parent: u64, child: u64) -> Op {
    Op::Remove {
        parent: n(parent),
        child: n(child),
    }
}

fn destroy(node: u64) -> Op {
    Op::Destroy { id: n(node) }
}

/// A session tree with only the main root, and its router.
fn session() -> (Tree, WindowRouter) {
    let mut tree = Tree::new();
    tree.add_root(n(0)).unwrap();
    (tree, WindowRouter::new(n(0)))
}

fn route(tree: &mut Tree, router: &mut WindowRouter, ops: Vec<Op>) -> Routed {
    let changes = tree.apply(batch(ops)).unwrap();
    router.route(tree, changes)
}

fn split_of(outcome: Routed) -> Split {
    match outcome {
        Routed::Split(split) => split,
        Routed::Main(_) => panic!("expected a routed split"),
    }
}

fn window(split: &Split, root: u64) -> &Slice {
    split
        .windows
        .iter()
        .find(|slice| slice.root == n(root))
        .expect("a slice for the window")
}

fn sorted(mut ids: Vec<NodeId>) -> Vec<NodeId> {
    ids.sort_unstable();
    ids
}

fn live(slice: &Slice) -> Vec<NodeId> {
    sorted(slice.changes.live.iter().map(|change| change.id).collect())
}

fn ids(values: &[u64]) -> Vec<NodeId> {
    sorted(values.iter().map(|&value| n(value)).collect())
}

/// Window [`WINDOW`] opened with `10 -> 11` in it and `20` under the main root, routed.
fn two_windows() -> (Tree, WindowRouter, Split) {
    let (mut tree, mut router) = session();
    let outcome = route(
        &mut tree,
        &mut router,
        vec![
            open(WINDOW),
            node(10),
            node(11),
            append(10, 11),
            append(WINDOW, 10),
            node(20),
            append(0, 20),
        ],
    );
    (tree, router, split_of(outcome))
}

#[test]
fn one_window_with_nothing_held_gets_the_change_set_itself_with_no_lookup() {
    let (mut tree, mut router) = session();
    let changes = tree
        .apply(batch(vec![
            node(10),
            node(11),
            append(10, 11),
            append(0, 10),
        ]))
        .unwrap();
    let live = changes.live.as_ptr();

    let Routed::Main(unsplit) = router.route(&tree, changes) else {
        panic!("one window takes the fast path");
    };
    assert_eq!(unsplit.live.as_ptr(), live);
    assert_eq!(unsplit.live.len(), 3);
    assert_eq!(router.counters(), Counters::default());
}

#[test]
fn a_window_s_content_and_root_go_to_its_slice_and_never_to_the_main_window() {
    let (_, router, split) = two_windows();

    assert_eq!(live(&split.main), ids(&[0, 20]));
    assert_eq!(split.windows.len(), 1);
    let slice = window(&split, WINDOW);
    assert_eq!(live(slice), ids(&[WINDOW, 10, 11]));
    assert!(slice.adopted.roots.is_empty());
    assert!(slice.changes.windows.is_empty());
    assert_eq!(split.main.changes.windows.len(), 1);
    assert_eq!(router.counters().splits, 1);
    assert_eq!(router.counters().moved, 0);
}

#[test]
fn later_changes_follow_their_window_and_main_changes_stay_main() {
    let (mut tree, mut router, _) = two_windows();

    let split = split_of(route(
        &mut tree,
        &mut router,
        vec![node(30), append(11, 30), node(31), append(20, 31)],
    ));
    assert_eq!(live(&split.main), ids(&[20, 31]));
    assert_eq!(live(window(&split, WINDOW)), ids(&[11, 30]));
}

#[test]
fn requests_events_and_channels_go_to_the_window_of_their_node() {
    let (mut tree, mut router, _) = two_windows();
    let mut changes = tree.apply(batch(vec![node(21), append(20, 21)])).unwrap();
    let event = |node| Event {
        node: n(node),
        kind: EventKind::Press,
    };
    let command = |node| PaneCommand {
        id: n(node),
        sized: true,
    };
    changes.split_requests = vec![command(11), command(20)];
    changes.list_scrolls = vec![
        ListScroll {
            id: n(10),
            target: ScrollTarget::End,
            animated: false,
        },
        ListScroll {
            id: n(20),
            target: ScrollTarget::End,
            animated: false,
        },
    ];
    let focus = |node, focused| FocusRequest {
        id: n(node),
        focused,
    };
    changes.focuses = vec![
        focus(11, true),
        focus(20, true),
        focus(10, true),
        focus(11, false),
    ];
    let splice = || {
        Box::from([ListSplice {
            at: 0,
            remove: 0,
            insert: 1,
        }])
    };
    changes.list_splices = vec![(n(10), splice()), (n(21), splice())];
    changes.list_resets = vec![n(10), n(21)];
    changes.selection_edges = vec![
        SelectionEdge {
            list: n(10),
            row: n(11),
        },
        SelectionEdge {
            list: n(20),
            row: n(21),
        },
    ];
    changes.slider_events = vec![event(11), event(21)];
    changes.selection_events = vec![event(10), event(20)];
    changes.retired_channels = vec![n(11), n(21)];
    changes.menu_bar = true;
    changes.window = true;
    changes.created_images = true;

    let split = split_of(router.route(&tree, changes));
    let main = &split.main.changes;
    let other = &window(&split, WINDOW).changes;
    assert_eq!(main.split_requests, [command(20)]);
    assert_eq!(other.split_requests, [command(11)]);
    assert_eq!(main.list_scrolls.len(), 1);
    assert_eq!(main.list_scrolls[0].id, n(20));
    assert_eq!(other.list_scrolls.len(), 1);
    assert_eq!(other.list_scrolls[0].id, n(10));
    assert_eq!(main.focuses, [focus(20, true)]);
    assert_eq!(
        other.focuses,
        [focus(11, true), focus(10, true), focus(11, false)],
        "a window's requests keep their order"
    );
    assert_eq!(main.list_splices.len(), 1);
    assert_eq!(main.list_splices[0].0, n(21));
    assert_eq!(other.list_splices[0].0, n(10));
    assert_eq!(main.list_resets, [n(21)]);
    assert_eq!(other.list_resets, [n(10)]);
    assert_eq!(main.selection_edges[0].list, n(20));
    assert_eq!(other.selection_edges[0].list, n(10));
    assert_eq!(main.slider_events, [event(21)]);
    assert_eq!(other.slider_events, [event(11)]);
    assert_eq!(main.selection_events, [event(20)]);
    assert_eq!(other.selection_events, [event(10)]);
    // The session reports every channel once, through the main slice.
    assert_eq!(main.retired_channels, [n(11), n(21)]);
    assert_eq!(other.retired_channels, [n(11)]);
    assert!(main.menu_bar && main.window && main.created_images);
    assert!(!other.menu_bar && !other.window && other.created_images);
}

#[test]
fn destroyed_nodes_go_to_their_holder_which_then_forgets_them() {
    let (mut tree, mut router, _) = two_windows();

    let split = split_of(route(
        &mut tree,
        &mut router,
        vec![remove(WINDOW, 10), destroy(10), close(WINDOW)],
    ));
    assert!(split.main.changes.destroyed.is_empty());
    assert_eq!(
        sorted(window(&split, WINDOW).changes.destroyed.clone()),
        ids(&[10, 11])
    );
    assert_eq!(split.main.changes.windows.len(), 1);

    // Nothing is held and one root is left: back on the fast path.
    let before = router.counters();
    let outcome = route(&mut tree, &mut router, vec![node(30), append(0, 30)]);
    assert!(matches!(outcome, Routed::Main(_)));
    assert_eq!(router.counters(), before);
}

#[test]
fn a_detached_node_stays_with_its_holder_and_a_new_detached_node_with_the_main_window() {
    let (mut tree, mut router, _) = two_windows();
    route(&mut tree, &mut router, vec![remove(10, 11), node(40)]);

    let split = split_of(route(
        &mut tree,
        &mut router,
        vec![
            Op::Patch {
                id: n(11),
                props: PropsPatch::default(),
            },
            Op::Patch {
                id: n(40),
                props: PropsPatch::default(),
            },
            node(41),
            append(11, 41),
        ],
    ));
    // `11` and the node created under it, detached in the window that held `11`.
    assert_eq!(live(window(&split, WINDOW)), ids(&[11, 41]));
    assert!(
        split
            .main
            .changes
            .live
            .iter()
            .all(|change| change.id != n(11))
    );

    let split = split_of(route(&mut tree, &mut router, vec![destroy(11)]));
    assert_eq!(
        sorted(window(&split, WINDOW).changes.destroyed.clone()),
        ids(&[11, 41])
    );
}

#[test]
fn a_subtree_moved_to_a_window_is_released_by_the_main_window_and_adopted_there() {
    let (mut tree, mut router, _) = two_windows();
    route(&mut tree, &mut router, vec![node(21), append(20, 21)]);

    let split = split_of(route(
        &mut tree,
        &mut router,
        vec![remove(0, 20), append(WINDOW, 20)],
    ));
    assert_eq!(sorted(split.main.changes.destroyed.clone()), ids(&[20, 21]));
    assert!(split.main.adopted.roots.is_empty());
    let slice = window(&split, WINDOW);
    assert_eq!(slice.adopted.roots, [n(20)]);
    assert!(slice.changes.destroyed.is_empty());
    assert!(live(slice).contains(&n(20)));
    assert!(!live(&split.main).contains(&n(20)));
    assert_eq!(router.counters().moved, 2);

    // And back: the window releases what it now holds, the main window adopts it.
    let split = split_of(route(
        &mut tree,
        &mut router,
        vec![remove(WINDOW, 20), append(0, 20)],
    ));
    assert_eq!(
        sorted(window(&split, WINDOW).changes.destroyed.clone()),
        ids(&[20, 21])
    );
    assert_eq!(split.main.adopted.roots, [n(20)]);
    assert!(split.main.changes.destroyed.is_empty());
    assert_eq!(router.counters().moved, 4);
    // A later destroy under the main root goes to the main window.
    let split = split_of(route(
        &mut tree,
        &mut router,
        vec![remove(0, 20), destroy(20)],
    ));
    assert_eq!(sorted(split.main.changes.destroyed.clone()), ids(&[20, 21]));
}

#[test]
fn a_node_the_window_held_is_none_of_those_that_arrive_though_it_moves_below_them() {
    let (mut tree, mut router, _) = two_windows();

    // `20` moves into the window and takes in `10 -> 11`, which the window held.
    let split = split_of(route(
        &mut tree,
        &mut router,
        vec![
            remove(WINDOW, 10),
            append(20, 10),
            remove(0, 20),
            append(WINDOW, 20),
        ],
    ));
    let slice = window(&split, WINDOW);
    assert_eq!(slice.adopted.roots, [n(20)]);
    assert_eq!(slice.adopted.nodes, [n(20)]);
    assert!(slice.changes.destroyed.is_empty());
    assert_eq!(split.main.changes.destroyed, [n(20)]);
}

#[test]
fn nested_moves_walk_the_moved_nodes_once_and_never_release_created_ones() {
    let (mut tree, mut router, _) = two_windows();
    route(
        &mut tree,
        &mut router,
        vec![node(21), append(20, 21), node(22), append(0, 22)],
    );

    // `20` moves into the window, `22` moves under it and `23` is created under it.
    let split = split_of(route(
        &mut tree,
        &mut router,
        vec![
            remove(0, 20),
            append(WINDOW, 20),
            remove(0, 22),
            append(21, 22),
            node(23),
            append(22, 23),
        ],
    ));
    let slice = window(&split, WINDOW);
    assert_eq!(slice.adopted.roots, [n(20)]);
    assert_eq!(
        sorted(split.main.changes.destroyed.clone()),
        ids(&[20, 21, 22])
    );
    assert_eq!(sorted(slice.adopted.nodes.clone()), ids(&[20, 21, 22]));
    assert_eq!(router.counters().moved, 4);
    assert!(live(slice).contains(&n(23)));

    // Every moved node is held by the window now: destroying them all goes there.
    let split = split_of(route(
        &mut tree,
        &mut router,
        vec![remove(WINDOW, 20), destroy(20)],
    ));
    assert_eq!(
        sorted(window(&split, WINDOW).changes.destroyed.clone()),
        ids(&[20, 21, 22, 23])
    );
    assert!(split.main.changes.destroyed.is_empty());
}

#[test]
fn owner_walks_are_memoized_on_a_deep_mount() {
    const DEPTH: u64 = 100;
    const LEAVES: u64 = 100;
    let (mut tree, mut router) = session();
    let mut ops = vec![open(WINDOW)];
    let chain = |level| 100 + level;
    for level in 0..DEPTH {
        ops.push(node(chain(level)));
        ops.push(if level == 0 {
            append(WINDOW, chain(0))
        } else {
            append(chain(level - 1), chain(level))
        });
    }
    route(&mut tree, &mut router, ops);
    let before = router.counters().walk_steps;

    let mut ops = Vec::new();
    for leaf in 0..LEAVES {
        ops.push(node(1_000 + leaf));
        ops.push(append(chain(DEPTH - 1), 1_000 + leaf));
    }
    let split = split_of(route(&mut tree, &mut router, ops));
    assert_eq!(window(&split, WINDOW).changes.live.len(), 101);
    // One step per leaf, one for the parent they share and one per ancestor above it,
    // never one walk of the whole chain per leaf.
    let steps = router.counters().walk_steps - before;
    assert_eq!(steps, usize::try_from(LEAVES + DEPTH + 1).unwrap());
}

#[test]
fn a_closed_window_s_detached_content_leaves_it_on_attach_or_destroy() {
    let (mut tree, mut router, _) = two_windows();
    route(&mut tree, &mut router, vec![node(30), append(WINDOW, 30)]);
    route(
        &mut tree,
        &mut router,
        vec![remove(WINDOW, 10), remove(WINDOW, 30)],
    );
    route(&mut tree, &mut router, vec![close(WINDOW)]);
    assert!(tree.get(n(WINDOW)).is_none());

    // Attached under the main root: released by the closed window, adopted by main.
    let split = split_of(route(&mut tree, &mut router, vec![append(0, 10)]));
    assert_eq!(split.main.adopted.roots, [n(10)]);
    assert_eq!(
        sorted(window(&split, WINDOW).changes.destroyed.clone()),
        ids(&[10, 11])
    );
    // Destroyed: its holder, the closed window, gets it.
    let split = split_of(route(&mut tree, &mut router, vec![destroy(30)]));
    assert_eq!(window(&split, WINDOW).changes.destroyed, [n(30)]);
    assert!(split.main.changes.destroyed.is_empty());

    // Nothing is held any more.
    let outcome = route(&mut tree, &mut router, vec![node(40), append(0, 40)]);
    assert!(matches!(outcome, Routed::Main(_)));
}

#[test]
fn a_window_opened_and_closed_in_one_commit_leaves_its_content_with_the_main_window() {
    let (mut tree, mut router) = session();
    let changes: ChangeSet = tree
        .apply(batch(vec![
            open(WINDOW),
            node(10),
            append(WINDOW, 10),
            remove(WINDOW, 10),
            close(WINDOW),
        ]))
        .unwrap();
    assert!(changes.windows.is_empty());
    // One root again and nothing held: the detached node stays with the main window.
    let Routed::Main(changes) = router.route(&tree, changes) else {
        panic!("one root left");
    };
    assert_eq!(changes.live.len(), 1);
    assert_eq!(changes.live[0].id, n(10));
}
