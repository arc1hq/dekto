//! Subtrees that arrive from another window, or leave for one, in the commit that changes
//! the nodes in them that this window held already.
use super::*;

/// A View of 200 by 100 points that the tests move from one window to the other.
const MOVES: u64 = 65_800;
/// A container of the window `MOVES` arrives in, and the content it scrolls.
const HELD: u64 = 65_810;
const TALL: u64 = 65_811;

/// Both windows, each as the one that `MOVES` arrives in and the one it comes from.
const WAYS: [(u64, u64); 2] = [(0, WINDOW), (WINDOW, 0)];

/// `MOVES` in the window of `from`, and the ops that open the windows.
fn moves_from(from: u64) -> Vec<Op> {
    vec![
        open_window(),
        view(MOVES, styled(sized(200.0, 100.0))),
        append(from, MOVES),
    ]
}

/// `HELD`, with `props`, in `parent`: 400 points of content in 100.
fn held(parent: u64, props: Props) -> Vec<Op> {
    vec![
        view(
            HELD,
            Props {
                style: list_style().into(),
                ..props
            },
        ),
        view(
            TALL,
            styled(Style {
                min_height: Some(points(400.0)),
                ..sized(50.0, 400.0)
            }),
        ),
        append(HELD, TALL),
        append(parent, HELD),
    ]
}

/// Runs `read` on the window of `root`, in the session of `main`.
fn at<R>(main: &mut TestWindow, root: u64, read: impl FnOnce(&mut TestWindow) -> R) -> R {
    if root == 0 {
        read(main)
    } else {
        read(&mut main.beside(root))
    }
}

/// Where `HELD` has scrolled to in the window of `root` once its rows have settled.
fn offset(main: &mut TestWindow, root: u64) -> f64 {
    at(main, root, |window| {
        settle(&mut window.cx);
        let offset = window.read(|surface| surface.renderer.logical_scroll_offset(id(HELD)));
        offset.expect("a realized container").y
    })
}

fn to(points: f64) -> ScrollTarget {
    ScrollTarget::Offset(ScrollOffset::new(points).expect("an offset"))
}

fn assert_both_linked(main: &mut TestWindow, context: &str) {
    assert_linked(&mut main.beside(WINDOW), context);
    assert_linked(main, context);
}

#[test]
#[expect(clippy::float_cmp, reason = "tests use exact whole-point geometry")]
fn a_scroller_becomes_a_windowed_list_below_a_view_from_another_window() {
    for (here, there) in WAYS {
        for (measured, dormant) in [(false, false), (true, false), (false, true), (true, true)] {
            let context = format!("in {here}, measured {measured}, dormant {dormant}");
            let (parent, mut ops) = if dormant {
                (LONG + 1, long_list(LONG))
            } else {
                (here, vec![])
            };
            ops.extend(moves_from(there));
            if dormant && here != 0 {
                ops.extend(move_to(0, here, LONG));
            }
            let scroller = Props {
                scroll: Scroll::Vertical,
                ..Props::default()
            };
            ops.extend(held(parent, scroller));
            let mut main = TestWindow::committed(ops).expect("accepted");
            main.commit(vec![scroll(HELD, to(50.0), false)])
                .expect("accepted");
            if dormant {
                // Its row leaves the window of the list, which keeps its offset.
                main.commit(vec![scroll(LONG, ScrollTarget::End, false)])
                    .expect("accepted");
            }
            let mut ops = move_to(parent, MOVES, HELD).to_vec();
            ops.extend([
                turn(HELD, Some(windowed(measured))),
                rows(HELD, 1, 1, 0, 20),
            ]);
            ops.extend(move_to(there, here, MOVES));
            main.commit(ops).expect("accepted");
            assert_both_linked(&mut main, &context);
            assert_eq!(offset(&mut main, here), 0.0, "{context}");
            main.commit(vec![scroll(HELD, to(100.0), false)])
                .expect("accepted");
            assert_eq!(offset(&mut main, here), 100.0, "{context}");
        }
    }
}

#[test]
#[expect(clippy::float_cmp, reason = "tests use exact whole-point geometry")]
fn a_container_scrolled_away_from_its_end_stays_there_below_a_view_from_another_window() {
    for (here, there) in WAYS {
        for lists in [false, true] {
            let context = format!("in {here}, a list {lists}");
            let props = if lists {
                let config = ListConfig {
                    stick_to_end: true,
                    extent: ListExtent::Fixed(ItemExtent::new(400.0).expect("an extent")),
                    ..list()
                };
                Props {
                    list: Some(Box::new(config)),
                    ..Props::default()
                }
            } else {
                Props {
                    scroll: Scroll::Vertical,
                    view: ViewDeclarations {
                        stick_to_end: true,
                        ..ViewDeclarations::default()
                    }
                    .into(),
                    ..Props::default()
                }
            };
            let mut ops = moves_from(there);
            ops.extend(held(here, props));
            let mut main = TestWindow::committed(ops).expect("accepted");
            assert_eq!(offset(&mut main, here), 300.0, "{context}");
            main.commit(vec![scroll(HELD, to(50.0), false)])
                .expect("accepted");
            let mut ops = move_to(here, MOVES, HELD).to_vec();
            ops.extend(move_to(there, here, MOVES));
            main.commit(ops).expect("accepted");
            assert_eq!(offset(&mut main, here), 50.0, "{context}");
        }
    }
}

#[test]
fn a_view_gets_a_child_below_a_view_from_another_window_that_changes_its_growth() {
    const FRESH: u64 = 65_820;
    for (here, there) in WAYS {
        let mut ops = moves_from(there);
        ops.extend([
            patch(
                MOVES,
                PropsPatch {
                    style: Patch::Set(
                        Style {
                            width: Some(Length::Percent(number(200.0))),
                            height: Some(points(100.0)),
                            ..Style::default()
                        }
                        .into(),
                    ),
                    ..PropsPatch::default()
                },
            ),
            view(HELD, percent(50.0)),
            append(here, HELD),
        ]);
        let mut main = TestWindow::committed(ops).expect("accepted");
        let mut ops = vec![view(FRESH, percent(50.0)), append(HELD, FRESH)];
        ops.extend(move_to(here, MOVES, HELD));
        ops.extend(move_to(there, here, MOVES));
        main.commit(ops).expect("accepted");
        assert_both_linked(&mut main, &format!("in {here}"));
        let [held, fresh] = [HELD, FRESH].map(|node| {
            let bounds = at(&mut main, here, |window| window.painted(node));
            bounds.expect("a painted View").size.width
        });
        assert_eq!(fresh, held / 2.0, "in {here}");
    }
}

/// `OUTER` becomes a list while the control in its first child leaves for another window
/// and takes along `TAKEN`, which a node that stays has held, beside `STAYS`.
#[test]
fn a_view_becomes_a_list_as_what_leaves_it_for_another_window_takes_a_node_along() {
    const SECOND: u64 = 65_700;
    const TAKEN: u64 = 65_701;
    const STAYS: u64 = 65_702;
    for (here, there) in WAYS {
        for second in [false, true] {
            let context = format!("from {here}, out of the second row {second}");
            // Either a View outside the new list, or one of its rows.
            let holder = if second { SECOND } else { OTHER };
            let mut ops = vec![open_window()];
            ops.extend(nested(false));
            ops.extend([
                view(SECOND, percent(50.0)),
                append(OUTER, SECOND),
                view(TAKEN, styled(sized(30.0, 10.0))),
                append(holder, TAKEN),
                view(STAYS, styled(sized(30.0, 10.0))),
                append(holder, STAYS),
            ]);
            if here != 0 {
                ops.extend(move_to(0, here, OUTER));
                ops.extend(move_to(0, here, OTHER));
            }
            let mut main = TestWindow::committed(ops).expect("accepted");
            let mut ops = vec![turn(OUTER, Some(list()))];
            ops.extend(move_to(holder, CONTROL, TAKEN));
            ops.extend(move_to(CONTENT, there, CONTROL));
            main.commit(ops).expect("accepted");
            assert_both_linked(&mut main, &context);
            let painted = |main: &mut TestWindow, root, node| {
                at(main, root, |window| window.painted(node).is_some())
            };
            assert!(painted(&mut main, there, TAKEN), "{context}");
            assert!(!painted(&mut main, here, TAKEN), "{context}");
            assert!(painted(&mut main, here, STAYS), "{context}");
        }
    }
}

#[test]
#[expect(clippy::float_cmp, reason = "tests use exact whole-point geometry")]
fn a_scroller_that_left_the_window_starts_again_when_it_comes_back_as_a_list() {
    for (here, there) in WAYS {
        let mut ops = vec![open_window()];
        ops.extend(nested(false));
        let scroller = Props {
            scroll: Scroll::Vertical,
            ..Props::default()
        };
        ops.extend(held(CONTENT, scroller));
        if here != 0 {
            ops.extend(move_to(0, here, OUTER));
        }
        let mut main = TestWindow::committed(ops).expect("accepted");
        main.commit(vec![scroll(HELD, to(50.0), false)])
            .expect("accepted");
        // The list releases the content that held the scroller in the same commit.
        let mut ops = vec![turn(OUTER, Some(list()))];
        ops.extend(move_to(CONTENT, there, HELD));
        main.commit(ops).expect("accepted");
        assert_both_linked(&mut main, &format!("away from {here}"));
        let mut ops = move_to(there, here, HELD).to_vec();
        ops.extend([turn(HELD, Some(windowed(false))), rows(HELD, 1, 1, 0, 20)]);
        main.commit(ops).expect("accepted");
        assert_both_linked(&mut main, &format!("back in {here}"));
        assert_eq!(offset(&mut main, here), 0.0, "in {here}");
    }
}

#[test]
fn nothing_is_kept_of_a_scroller_that_goes_as_what_held_it_becomes_a_list() {
    let mut ops = vec![open_window()];
    ops.extend(nested(false));
    let scroller = Props {
        scroll: Scroll::Vertical,
        ..Props::default()
    };
    ops.extend(held(CONTENT, scroller));
    let mut main = TestWindow::committed(ops).expect("accepted");
    main.commit(vec![scroll(HELD, to(50.0), false)])
        .expect("accepted");
    main.commit(vec![
        turn(OUTER, Some(list())),
        fixtures::remove(CONTENT, HELD),
        Op::Destroy { id: id(HELD) },
    ])
    .expect("accepted");
    assert_both_linked(&mut main, "destroyed");
}
