//! Commits in which a node changes what it keeps its children as, or leaves a list, while
//! the same commit changes its window, its rows or its children.
use super::*;

/// List `node` of 20-point rows in the window of `root` counts `count`: it scrolls past all
/// but the 100 points it shows.
#[track_caller]
#[expect(clippy::float_cmp, reason = "tests use exact whole-point geometry")]
fn assert_rows(main: &mut TestWindow, root: u64, node: u64, count: u32, context: &str) {
    main.commit(vec![scroll(node, ScrollTarget::End, false)])
        .expect("accepted");
    let mut beside;
    let window = if root == 0 {
        main
    } else {
        beside = main.beside(root);
        &mut beside
    };
    window.redraw();
    let end = window.read(|surface| surface.renderer.logical_scroll_offset(id(node)));
    assert_eq!(
        end.expect("a realized list").y,
        f64::from(count) * 20.0 - 100.0,
        "{context}"
    );
}

/// List `OUTER`, windowed over ten rows of which three are mounted, and `OTHER`.
fn windowed_list(config: ListConfig) -> Vec<Op> {
    let mut ops = vec![
        open_window(),
        view(
            OUTER,
            Props {
                list: Some(Box::new(config)),
                ..styled(list_style())
            },
        ),
        append(0, OUTER),
        view(OTHER, styled(sized(200.0, 100.0))),
        append(0, OTHER),
    ];
    for row in 1..=3 {
        ops.extend([view(OTHER + row, percent(50.0)), append(OUTER, OTHER + row)]);
    }
    ops.push(rows(OUTER, 1, 3, 0, 10));
    ops
}

#[test]
fn a_windowed_list_changes_windows_as_its_rows_change() {
    for (context, count) in [("grows", 14), ("shrinks", 6)] {
        let mut main = TestWindow::committed(windowed_list(windowed(false))).expect("accepted");
        let mut ops = move_to(0, WINDOW, OUTER).to_vec();
        ops.push(rows(OUTER, 2, 3, 10, count));
        main.commit(ops).expect("accepted");
        assert_rows(&mut main, WINDOW, OUTER, count, context);
        // Back inside a View that arrives with it, and changed again.
        main.commit(move_to(0, WINDOW, OTHER).to_vec())
            .expect("accepted");
        let mut ops = move_to(WINDOW, OTHER, OUTER).to_vec();
        ops.extend(move_to(WINDOW, 0, OTHER));
        ops.push(rows(OUTER, 3, 3, count, 9));
        main.commit(ops).expect("accepted");
        assert_rows(&mut main, 0, OUTER, 9, context);
    }
}

#[test]
fn a_windowed_list_that_starts_again_in_another_window_counts_its_new_rows() {
    let mut main = TestWindow::committed(windowed_list(windowed(false))).expect("accepted");
    let mut ops = move_to(0, WINDOW, OUTER).to_vec();
    ops.extend([
        turn(OUTER, None),
        turn(OUTER, Some(windowed(false))),
        // The revision the list that ended had, for other rows.
        rows(OUTER, 1, 3, 0, 12),
    ]);
    main.commit(ops).expect("accepted");
    assert_rows(&mut main, WINDOW, OUTER, 12, "new rows");
}

#[test]
fn a_windowed_list_comes_back_with_the_rows_it_took_on_elsewhere() {
    let mut main = TestWindow::committed(windowed_list(windowed(false))).expect("accepted");
    main.commit(move_to(0, WINDOW, OUTER).to_vec())
        .expect("accepted");
    // The revision the list had here, for other rows.
    main.commit(vec![
        turn(OUTER, None),
        turn(OUTER, Some(windowed(false))),
        rows(OUTER, 1, 3, 0, 12),
    ])
    .expect("accepted");
    main.commit(move_to(WINDOW, 0, OUTER).to_vec())
        .expect("accepted");
    assert_rows(&mut main, 0, OUTER, 12, "back");
}

#[test]
fn a_scroller_becomes_a_list_in_one_batch() {
    for dormant in [false, true] {
        for config in [list(), windowed(false), windowed(true)] {
            let context = format!("dormant {dormant}, windowed {}", config.windowed);
            let counts = config.windowed;
            let mut ops = long_list(LONG);
            ops.extend(nested(false));
            ops.extend([
                keep(OUTER, Kept::Scroller(Scroll::Vertical)),
                view(INSIDE + 10, styled(sized(50.0, 900.0))),
                append(OUTER, INSIDE + 10),
            ]);
            if dormant {
                ops.extend(move_to(0, LONG + 1, OUTER));
            }
            let mut window = TestWindow::committed(ops).expect("accepted");
            let to = ScrollTarget::Offset(ScrollOffset::new(50.0).expect("an offset"));
            window
                .commit(vec![scroll(OUTER, to, false)])
                .expect("accepted");
            let start = ScrollTarget::Offset(ScrollOffset::new(0.0).expect("the start"));
            if dormant {
                window
                    .commit(vec![scroll(LONG, ScrollTarget::End, false)])
                    .expect("accepted");
            }
            let mut ops = vec![turn(OUTER, Some(config))];
            if counts {
                ops.push(rows(OUTER, 1, 2, 0, 20));
            }
            window.commit(ops).expect("accepted");
            if dormant {
                window
                    .commit(vec![scroll(LONG, start, false)])
                    .expect("accepted");
                window.redraw();
            }
            let offset = window.read(|surface| surface.renderer.logical_scroll_offset(id(OUTER)));
            let offset = offset.expect("a realized list").y;
            assert!(offset.abs() < 0.01, "{context}: at {offset}");
            assert_linked(&mut window, &context);
        }
    }
}

/// Split `node` of two panes, which are the IDs after it.
fn split_of_two(node: u64) -> Vec<Op> {
    vec![
        view(node, split()),
        view(node + 1, declares(pane())),
        append(node, node + 1),
        view(node + 2, declares(pane())),
        append(node, node + 2),
    ]
}

const SPLIT: u64 = 65_700;

#[track_caller]
fn assert_panes(window: &mut TestWindow, context: &str) {
    window.redraw();
    assert_linked(window, context);
    for pane in [SPLIT + 1, SPLIT + 2] {
        assert!(window.painted(pane).is_some(), "{context}: pane {pane}");
    }
}

#[test]
fn a_split_leaves_a_list() {
    for (context, parent) in [("row", LONG), ("in an omitted row", LAST_ROW)] {
        let mut ops = vec![open_window()];
        ops.extend(long_list(LONG));
        ops.extend(nested(false));
        ops.extend(split_of_two(SPLIT));
        ops.push(append(parent, SPLIT));
        let mut main = TestWindow::committed(ops).expect("accepted");
        let mut beside = main.beside(WINDOW);
        main.commit(move_to(parent, OTHER, SPLIT).to_vec())
            .expect("accepted");
        assert_panes(&mut main, context);
        main.commit(move_to(OTHER, parent, SPLIT).to_vec())
            .expect("accepted");
        main.commit(move_to(parent, WINDOW, SPLIT).to_vec())
            .expect("accepted");
        assert_panes(&mut beside, context);
    }
}

#[test]
fn a_split_in_a_row_stays_or_goes_after_its_first_frame() {
    for parent in [LONG, LONG + 1] {
        let mut ops = long_list(LONG);
        ops.extend(split_of_two(SPLIT));
        ops.push(if parent == LONG {
            Op::Insert {
                parent: id(LONG),
                child: id(SPLIT),
                before: id(LONG + 1),
            }
        } else {
            append(parent, SPLIT)
        });
        let mut drawn = TestWindow::committed(ops.clone()).expect("accepted");
        assert_panes(&mut drawn, "drawn again");
        let mut window = TestWindow::committed(ops).expect("accepted");
        window
            .commit(vec![
                fixtures::remove(parent, SPLIT),
                Op::Destroy { id: id(SPLIT) },
            ])
            .expect("accepted");
        assert_linked(&mut window, "destroyed");
    }
}

#[test]
fn a_table_in_a_row_goes_after_its_first_frame() {
    const TABLE: u64 = 65_750;
    for parent in [LONG, LONG + 1] {
        let mut ops = long_list(LONG);
        ops.extend(table(TABLE));
        ops.push(append(parent, TABLE));
        if parent == LONG {
            // In view, so that the list realizes it.
            ops.push(scroll(LONG, ScrollTarget::End, false));
        }
        let mut window = TestWindow::committed(ops).expect("accepted");
        window
            .commit(vec![
                fixtures::remove(parent, TABLE),
                Op::Destroy { id: id(TABLE) },
            ])
            .expect("accepted");
        assert_linked(&mut window, "destroyed");
    }
}

#[test]
fn a_collapsed_pane_shows_once_it_leaves_its_split() {
    let mut ops = nested(false);
    ops.extend(split_of_two(SPLIT));
    ops.extend([append(0, SPLIT), command(SPLIT + 1, None, Some(true))]);
    let mut window = TestWindow::committed(ops).expect("accepted");
    assert_eq!(window.painted(SPLIT + 1), None);
    window
        .commit(move_to(SPLIT, OTHER, SPLIT + 1).to_vec())
        .expect("accepted");
    assert!(window.painted(SPLIT + 1).is_some());
}

#[test]
fn a_collapsed_pane_leaves_a_list_with_its_split() {
    let mut ops = long_list(LONG);
    ops.extend(nested(false));
    ops.extend(split_of_two(SPLIT));
    ops.extend([
        append(LONG, SPLIT),
        command(SPLIT + 1, None, Some(true)),
        // In view, so that the list realizes it.
        scroll(LONG, ScrollTarget::End, false),
    ]);
    let mut window = TestWindow::committed(ops).expect("accepted");
    window
        .commit(move_to(LONG, OTHER, SPLIT).to_vec())
        .expect("accepted");
    window.redraw();
    assert_linked(&mut window, "moved");
    let painted = [SPLIT + 1, SPLIT + 2].map(|pane| window.painted(pane).is_some());
    assert_eq!(painted, [false, true]);
}

#[test]
fn a_pane_leaves_its_split_as_a_list_releases_the_split() {
    for collapsed in [false, true] {
        let mut ops = long_list(LONG);
        ops.extend(nested(false));
        ops.extend([
            view(SPLIT, split()),
            view(
                SPLIT + 1,
                Props {
                    view: pane().into(),
                    ..styled(sized(30.0, 10.0))
                },
            ),
            append(SPLIT, SPLIT + 1),
            append(LONG + 1, SPLIT),
            command(SPLIT + 1, None, Some(collapsed)),
        ]);
        let mut window = TestWindow::committed(ops).expect("accepted");
        window.redraw();
        // The split's new row is not in view.
        let mut ops = move_to(LONG + 1, LAST_ROW, SPLIT).to_vec();
        ops.extend(move_to(SPLIT, OTHER, SPLIT + 1));
        window.commit(ops).expect("accepted");
        let pane = window.painted(SPLIT + 1).map(|bounds| bounds.size);
        assert_eq!(
            pane,
            Some(size(px(30.0), px(10.0))),
            "collapsed {collapsed}"
        );
    }
}

#[test]
fn a_split_becomes_a_list_and_a_list_a_split() {
    for windowed_rows in [false, true] {
        let context = format!("windowed {windowed_rows}");
        let mut ops = split_of_two(SPLIT);
        for row in 3..=20 {
            ops.extend([
                view(SPLIT + row, declares(pane())),
                append(SPLIT, SPLIT + row),
            ]);
        }
        ops.push(append(0, SPLIT));
        let mut window = TestWindow::committed(ops).expect("accepted");
        let mut to_list = vec![keep(
            SPLIT,
            Kept::List(ListConfig {
                windowed: windowed_rows,
                ..list()
            }),
        )];
        if windowed_rows {
            to_list.push(rows(SPLIT, 1, 20, 0, 20));
        }
        for _ in 0..2 {
            window.commit(to_list.clone()).expect("accepted");
            assert_linked(&mut window, &context);
            window
                .commit(vec![keep(SPLIT, Kept::Split)])
                .expect("accepted");
            assert_panes(&mut window, &context);
        }
    }
}

#[test]
fn a_collapsed_pane_goes_to_a_split_made_with_it() {
    const NEW: u64 = 65_750;
    for target in [0, WINDOW, OTHER] {
        let context = format!("at {target}");
        let mut ops = vec![open_window()];
        ops.extend(nested(false));
        ops.extend(split_of_two(SPLIT));
        ops.extend([append(0, SPLIT), command(SPLIT + 1, None, Some(true))]);
        let mut main = TestWindow::committed(ops).expect("accepted");
        let mut beside = main.beside(WINDOW);
        let mut ops = vec![view(NEW, split()), append(target, NEW)];
        ops.extend(move_to(SPLIT, NEW, SPLIT + 1));
        main.commit(ops).expect("accepted");
        for window in [&mut main, &mut beside] {
            assert_linked(window, &context);
        }
        for shown in [false, true] {
            main.commit(vec![command(SPLIT + 1, None, Some(!shown))])
                .expect("accepted");
            let painted = [&mut main, &mut beside].map(|window| {
                window.redraw();
                window.painted(SPLIT + 1).is_some()
            });
            assert_eq!(painted.contains(&true), shown, "{context}");
        }
    }
}

#[test]
fn a_held_divider_ends_with_the_row_its_split_is_in() {
    for wheel in [false, true] {
        for moves in [false, true] {
            let context = format!("by wheel {wheel}, then a move {moves}");
            let mut ops = long_list(LONG);
            ops.extend(split_of_two(SPLIT));
            ops.push(append(LONG + 1, SPLIT));
            let mut window = TestWindow::committed(ops).expect("accepted");
            // The split has its bands once a frame starts with its row.
            window.redraw();
            let pane = window.painted(SPLIT + 2).expect("a painted pane");
            window.press(pane.origin + point(px(0.0), px(5.0)));
            let held = |window: &mut TestWindow| {
                window.read(|surface| surface.renderer.dragged_panes().is_some())
            };
            assert!(held(&mut window), "{context}");
            if wheel {
                window.wheel(point(px(5.0), px(5.0)), -350.0);
            } else {
                window
                    .commit(move_to(LONG + 1, LAST_ROW, SPLIT).to_vec())
                    .expect("accepted");
            }
            window.redraw();
            let to = pane.origin + point(px(5.0), px(5.0));
            if moves {
                window.drag(to);
                assert!(!held(&mut window), "{context}");
            }
            window.release(to);
        }
    }
}

#[test]
fn a_view_arrives_below_a_list_that_ends_as_its_parent_becomes_one() {
    let starts = turn(OUTER, Some(list()));
    let ends = turn(CONTENT, None);
    // A commit lists the node a batch changes last first.
    for changes in [[starts.clone(), ends.clone()], [ends, starts]] {
        let mut ops = vec![open_window()];
        ops.extend(nested(false));
        ops.push(turn(CONTENT, Some(list())));
        ops.extend(move_to(0, WINDOW, OTHER));
        let mut main = TestWindow::committed(ops).expect("accepted");
        let mut ops = move_to(WINDOW, CONTENT, OTHER).to_vec();
        ops.extend(changes);
        main.commit(ops).expect("accepted");
        assert_linked(&mut main, "arrived");
    }
}

#[test]
fn text_in_a_row_changes_as_the_row_leaves_its_list() {
    const TEXT: u64 = 65_700;
    for ends in [false, true] {
        let mut ops = long_list(LONG);
        ops.extend([
            text(TEXT, Props::default()),
            text(TEXT + 1, Props::default()),
            raw(TEXT + 2, "inner"),
            append(TEXT + 1, TEXT + 2),
            append(TEXT, TEXT + 1),
            append(LAST_ROW, TEXT),
        ]);
        let mut window = TestWindow::committed(ops).expect("accepted");
        let leaves = if ends {
            turn(LONG, None)
        } else {
            fixtures::remove(LONG, LAST_ROW)
        };
        window
            .commit(vec![leaves, hide(TEXT + 1, true)])
            .expect("accepted");
        assert_linked(&mut window, &format!("the list ends {ends}"));
    }
}

#[test]
fn a_list_in_a_measured_row_takes_the_width_its_row_gets() {
    for windowed_rows in [false, true] {
        let mut config = windowed(true);
        config.windowed = windowed_rows;
        let mut ops = nested(false);
        ops.extend([turn(OUTER, Some(config)), turn(CONTENT, Some(list()))]);
        if windowed_rows {
            ops.push(rows(OUTER, 1, 1, 0, 1));
        }
        let mut window = TestWindow::committed(ops).expect("accepted");
        window
            .commit(vec![patch(
                OUTER,
                PropsPatch {
                    style: Patch::Set(sized(120.0, 100.0).into()),
                    ..PropsPatch::default()
                },
            )])
            .expect("accepted");
        let widths = [CONTENT, CONTROL].map(|node| {
            let bounds = window.painted(node).expect("a painted row");
            bounds.size.width
        });
        assert_eq!(widths, [px(120.0); 2], "windowed {windowed_rows}");
    }
}

#[test]
fn a_measured_row_takes_the_height_of_what_a_view_in_it_becomes() {
    const LEAF: u64 = INSIDE + 10;
    let kinds = || {
        [
            ("a View", Kept::Plain),
            ("a list", Kept::List(list())),
            ("a windowed list", Kept::List(windowed(true))),
            ("a split", Kept::Split),
            ("a scroller", Kept::Scroller(Scroll::Vertical)),
        ]
    };
    let become_kind = |kind: Kept| {
        let counts = matches!(&kind, Kept::List(config) if config.windowed);
        let mut ops = vec![keep(CONTROL, kind)];
        if counts {
            ops.push(rows(CONTROL, 1, 2, 0, 2));
        }
        ops
    };
    // A row of 90 points of content, or 60 side by side, or the 10 of a list without a height.
    let mounted = |outer: bool, kind: Kept| {
        let tall = |node, height| {
            let style = Style {
                shrink: Some(number(0.0)),
                ..sized(30.0, height)
            };
            view(
                node,
                Props {
                    view: pane().into(),
                    ..styled(style)
                },
            )
        };
        let at_least = Style {
            min_height: Some(points(10.0)),
            ..Style::default()
        };
        let mut config = windowed(true);
        config.windowed = outer;
        let mut ops = vec![
            view(
                OUTER,
                Props {
                    list: Some(Box::new(config)),
                    ..styled(sized(200.0, 300.0))
                },
            ),
            append(0, OUTER),
            view(CONTENT, Props::default()),
            append(OUTER, CONTENT),
            view(CONTROL, styled(at_least)),
            append(CONTENT, CONTROL),
            tall(LEAF, 30.0),
            append(CONTROL, LEAF),
            tall(LEAF + 1, 60.0),
            append(CONTROL, LEAF + 1),
        ];
        ops.extend(become_kind(kind));
        if outer {
            ops.push(rows(OUTER, 1, 1, 0, 1));
        }
        TestWindow::committed(ops).expect("accepted")
    };
    let row = |window: &mut TestWindow| {
        settle(&mut window.cx);
        window.painted(CONTENT).expect("a painted row").size.height
    };
    for outer in [false, true] {
        for (was, from) in kinds() {
            let mut window = mounted(outer, from);
            let mut before = was;
            row(&mut window);
            // Each kind after each other one, and back.
            for (becomes, to) in kinds() {
                let (_, fresh) = kinds().into_iter().find(|kind| kind.0 == becomes).unwrap();
                window.commit(become_kind(to)).expect("accepted");
                let expected = row(&mut mounted(outer, fresh));
                let context = format!("windowed {outer}: {before} becomes {becomes}");
                assert_eq!(row(&mut window), expected, "{context}");
                before = becomes;
            }
        }
    }
}

/// Measured list `OUTER`, whose one row is `CONTENT`.
fn in_a_measured_row(outer_windowed: bool) -> Vec<Op> {
    let mut config = windowed(true);
    config.windowed = outer_windowed;
    let mut ops = vec![
        view(
            OUTER,
            Props {
                list: Some(Box::new(config)),
                ..styled(sized(200.0, 300.0))
            },
        ),
        append(0, OUTER),
        view(CONTENT, Props::default()),
        append(OUTER, CONTENT),
    ];
    if outer_windowed {
        ops.push(rows(OUTER, 1, 1, 0, 1));
    }
    ops
}

/// The first row of [`list_of_rows`].
const INNER: u64 = INSIDE + 10;

/// 200-point list `CONTROL` of `count` rows of 20 points in `CONTENT`.
fn list_of_rows(config: ListConfig, count: u32) -> Vec<Op> {
    let windowed = config.windowed;
    let mut ops = vec![
        view(
            CONTROL,
            Props {
                list: Some(Box::new(config)),
                ..styled(sized(100.0, 200.0))
            },
        ),
        append(CONTENT, CONTROL),
    ];
    for row in INNER..INNER + u64::from(count) {
        ops.extend([view(row, percent(100.0)), append(CONTROL, row)]);
    }
    if windowed {
        ops.push(rows(CONTROL, 1, count, 0, count));
    }
    ops
}

#[test]
fn a_list_goes_where_it_is_asked_to_in_the_commit_that_resizes_its_measured_row() {
    let offset = |offset| ScrollTarget::Offset(ScrollOffset::new(offset).expect("an offset"));
    let last = ScrollTarget::Index(IndexTarget::new(9, 0.0, 0.0).expect("a row"));
    // Ten rows of 20 points: they fit the list that the last frame drew and not the next one.
    for (what, sticks, target, expected) in [
        ("its start", true, offset(0.0), 0.0),
        ("an offset", false, offset(50.0), 50.0),
        ("a row", false, last, 140.0),
        ("its end", false, ScrollTarget::End, 140.0),
    ] {
        for kind in 0..8 {
            let [outer, inner, measured] = [1, 2, 4].map(|bit| kind & bit != 0);
            let context = format!(
                "{what}, outer windowed {outer}, inner windowed {inner}, measured {measured}"
            );
            let config = ListConfig {
                stick_to_end: sticks,
                windowed: inner,
                ..windowed(measured)
            };
            let mut ops = in_a_measured_row(outer);
            ops.extend(list_of_rows(config, 10));
            let mut window = TestWindow::committed(ops).expect("accepted");
            settle(&mut window.cx);
            let commit = vec![
                restyle(CONTROL, sized(100.0, 60.0)),
                scroll(CONTROL, target, false),
            ];
            window.commit(commit).expect("accepted");
            for frame in ["first", "settled"] {
                let landed =
                    window.read(|surface| surface.renderer.logical_scroll_offset(id(CONTROL)));
                assert_eq!(landed.map(|at| at.y), Some(expected), "{context}, {frame}");
                settle(&mut window.cx);
            }
        }
    }
}

#[test]
fn a_list_keeps_its_place_in_the_commit_that_edits_its_rows_and_resizes_its_measured_row() {
    let edit = |at: u64, removed: u64, height: f64, inner: bool| {
        let mut ops: Vec<_> = (at..at + removed)
            .map(|row| fixtures::remove(CONTROL, INNER + row))
            .collect();
        if inner && removed > 0 {
            let small = |value: u64| u32::try_from(value).expect("few rows");
            let left = small(20 - removed);
            let splice = ListSplice {
                at: small(at),
                remove: small(removed),
                insert: 0,
            };
            let run = ListRun {
                start: 0,
                count: left,
            };
            let request =
                ListRowsRequest::new(id(CONTROL), 2, left, Box::new([run]), Box::new([splice]));
            ops.push(Op::ListRows(Box::new(request.expect("valid rows"))));
        }
        ops.push(restyle(CONTROL, sized(100.0, height)));
        ops
    };
    // Twenty rows of 20 points at offset 200, the end of them: row 10 leads.
    for (what, at, removed, height, expected) in [
        ("the last row goes, smaller", 19, 1, 60.0, 200.0),
        ("the last row goes, a little smaller", 19, 1, 190.0, 190.0),
        ("the last row goes, larger", 19, 1, 300.0, 80.0),
        ("two rows above go, smaller", 0, 2, 60.0, 160.0),
        ("nothing goes, smaller", 0, 0, 60.0, 200.0),
    ] {
        for kind in 0..16 {
            let [inside, outer, inner, measured] = [1, 2, 4, 8].map(|bit| kind & bit != 0);
            let context = format!(
                "{what}: in a measured row {inside}, outer windowed {outer}, \
                 inner windowed {inner}, measured {measured}"
            );
            let mut ops = if inside {
                in_a_measured_row(outer)
            } else {
                vec![view(CONTENT, Props::default()), append(0, CONTENT)]
            };
            let config = ListConfig {
                windowed: inner,
                ..windowed(measured)
            };
            ops.extend(list_of_rows(config, 20));
            let mut window = TestWindow::committed(ops).expect("accepted");
            settle(&mut window.cx);
            window
                .commit(vec![scroll(CONTROL, ScrollTarget::End, false)])
                .expect("accepted");
            settle(&mut window.cx);
            let place = |window: &mut TestWindow| {
                let offset =
                    window.read(|surface| surface.renderer.logical_scroll_offset(id(CONTROL)));
                offset.expect("a realized list").y
            };
            assert_eq!(place(&mut window).to_bits(), 200_f64.to_bits(), "{context}");
            window
                .commit(edit(at, removed, height, inner))
                .expect("accepted");
            for frame in ["first", "settled"] {
                let landed = place(&mut window);
                assert_eq!(
                    landed.to_bits(),
                    f64::to_bits(expected),
                    "{context}, {frame}: {landed}"
                );
                settle(&mut window.cx);
            }
        }
    }
}

#[test]
fn a_fixed_list_beside_a_measured_one_does_not_wait_for_the_row_it_went_to() {
    let last = ScrollTarget::Index(IndexTarget::new(99, 0.0, 0.0).expect("a row"));
    let sized_list = |node, config| {
        view(
            node,
            Props {
                list: Some(Box::new(config)),
                ..styled(sized(200.0, 100.0))
            },
        )
    };
    let mut window = TestWindow::committed(vec![
        sized_list(OUTER, windowed(true)),
        append(0, OUTER),
        sized_list(CONTROL, windowed(false)),
        append(0, CONTROL),
        rows(CONTROL, 1, 0, 0, 100),
    ])
    .expect("accepted");
    settle(&mut window.cx);
    window
        .commit(vec![scroll(CONTROL, last, false)])
        .expect("accepted");
    settle(&mut window.cx);
    let state = window.read(|surface| {
        let renderer = &surface.renderer;
        let offset = renderer.logical_scroll_offset(id(CONTROL));
        (
            offset.map(|at| at.y),
            renderer.list_scroll_state(id(CONTROL)).holding,
        )
    });
    // JS has mounted no row yet, but every one is as long as it is going to be.
    assert_eq!(state, (Some(1900.0), false));
}
