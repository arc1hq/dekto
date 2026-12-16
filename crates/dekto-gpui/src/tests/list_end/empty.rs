//! Rows that take no room until later, in a list whose rows JS mounts as it is asked to: JS
//! keeps them mounted while they are where the viewport is, and they come into view where
//! the rules put any other row that grows.
use super::*;

/// A list of `heights` opened at its end or at its start, at rest.
fn opened(app: &mut TestAppContext, reading: Reading, heights: &[f64], sticks: bool) -> Feed {
    let mut feed = Feed::closed(app, reading);
    let more = if sticks {
        Vec::new()
    } else {
        vec![to_offset(0.0)]
    };
    feed.open(heights, sticks, more);
    feed.settle();
    feed
}

#[gpui::test]
fn rows_that_are_all_empty_stay_mounted_and_come_into_view(app: &mut TestAppContext) {
    for reading in MEASURED {
        for (count, sticks) in [(1, true), (3, false), (3, true), (30, false), (30, true)] {
            let context = format!("{reading:?}, {count} rows, sticks {sticks}");
            let mut feed = opened(app, reading, &vec![0.0; count], sticks);
            assert_eq!(feed.mounted, 0..count, "{context}");
            for row in [0, count - 1] {
                let resize = feed.resize_row(row, 40.0);
                feed.window.commit(vec![resize]).unwrap();
                feed.settle();
                let top = if row > 0 { 40.0 } else { 0.0 };
                assert_eq!(
                    feed.painted(row),
                    Some((top, top + 40.0)),
                    "{context}: row {row}"
                );
                assert_eq!(feed.end(), (true, sticks), "{context}");
            }
        }
    }
}

#[gpui::test]
fn empty_rows_at_either_edge_come_into_view(app: &mut TestAppContext) {
    for reading in MEASURED {
        // At the start, where a list stays at its start.
        let mut heights = vec![100.0; 22];
        heights[..2].fill(0.0);
        let mut feed = opened(app, reading, &heights, false);
        for (row, expected) in [(1, (0.0, 40.0)), (0, (0.0, 40.0))] {
            assert!(
                feed.mounted.contains(&row),
                "{reading:?}: {:?}",
                feed.mounted
            );
            let resize = feed.resize_row(row, 40.0);
            feed.window.commit(vec![resize]).unwrap();
            feed.settle();
            assert_eq!(feed.painted(row), Some(expected), "{reading:?}: row {row}");
        }
        assert_eq!(feed.painted(2), Some((80.0, 180.0)), "{reading:?}");

        // At the end, which a list follows.
        let mut heights = vec![100.0; 22];
        heights[20..].fill(0.0);
        let mut feed = opened(app, reading, &heights, true);
        for row in [20, 21] {
            assert!(
                feed.mounted.contains(&row),
                "{reading:?}: {:?}",
                feed.mounted
            );
            let resize = feed.resize_row(row, 40.0);
            feed.window.commit(vec![resize]).unwrap();
            feed.settle();
            assert_eq!(
                feed.painted(row),
                Some((210.0, 250.0)),
                "{reading:?}: row {row}"
            );
        }
        feed.assert_at_end("two rows of 40");
        assert_eq!(feed.painted(20), Some((170.0, 210.0)), "{reading:?}");
    }
}

#[gpui::test]
fn an_empty_row_above_the_viewport_grows_without_moving_what_is_read(app: &mut TestAppContext) {
    for reading in MEASURED {
        let mut heights = vec![100.0; 21];
        heights[16] = 0.0;
        let mut feed = opened(app, reading, &heights, true);
        feed.wheel(20.0);
        feed.settle();
        let read = feed.read_row().expect("a row in view");
        let resize = feed.resize_row(16, 40.0);
        feed.window.commit(vec![resize]).unwrap();
        feed.settle();
        assert_eq!(feed.read_row(), Some(read), "{reading:?}");
        feed.wheel(150.0);
        feed.settle();
        let above = feed.painted(17).expect("a row in view").0;
        assert_eq!(feed.painted(16), Some((above - 40.0, above)), "{reading:?}");
    }
}

#[gpui::test]
fn the_rows_at_the_edge_a_list_keeps_come_back_first(app: &mut TestAppContext) {
    for reading in MEASURED {
        for sticks in [false, true] {
            let heights = [20.0; 40];
            let mut feed = opened(app, reading, &heights, sticks);
            let resize = |feed: &mut Feed, height: f64| {
                let rows = 0..feed.rows.len();
                let mounted: Vec<_> = rows.filter(|&row| feed.rows[row].node.is_some()).collect();
                let ops = mounted.into_iter().map(|row| feed.resize_row(row, height));
                let ops = ops.collect();
                feed.window.commit(ops).unwrap();
            };
            resize(&mut feed, 0.0);
            feed.settle();
            // More of them than one frame measures, so it shows what that began with.
            resize(&mut feed, 60.0);
            let context = format!("{reading:?}, sticks {sticks}");
            let first = if sticks {
                feed.painted(39).map(|(_, bottom)| bottom)
            } else {
                feed.painted(0).map(|(top, _)| top)
            };
            let edge = if sticks { 250.0 } else { 0.0 };
            assert_eq!(first, Some(edge), "{context}: {:?}", feed.read_row());
        }
    }
}

#[gpui::test]
fn lists_filled_in_one_frame_leave_one_another_rows_to_measure(app: &mut TestAppContext) {
    const ROWS: u32 = 40;
    let height = |row: u32| 24.0 + 16.0 * f64::from(row % 4);
    // Every row mounted, windowed, and windowed at its end.
    let lists = [(71_000, 24.0), (72_000, 60.0), (73_000, 100.0)];
    let node = |list: u64, row: u32| list + 1 + u64::from(row);
    let mut ops = vec![
        view(
            LIST,
            styled(Style {
                direction: Some(dekto_core::Direction::Row),
                ..fixed(300.0, VIEWPORT)
            }),
        ),
        append(0, LIST),
    ];
    for (list, estimate) in lists {
        let config = ListConfig {
            windowed: list > 71_000,
            stick_to_end: list == 73_000,
            extent: ListExtent::Estimated(EstimatedItemExtent::new(estimate).unwrap()),
            ..super::super::commit_requests::list()
        };
        let props = Props {
            list: Some(Box::new(config)),
            ..styled(fixed(100.0, VIEWPORT))
        };
        ops.extend([view(list, props), append(LIST, list)]);
        for row in 0..ROWS {
            ops.push(view(node(list, row), styled(fixed(100.0, 0.0))));
            ops.push(append(list, node(list, row)));
        }
        if list > 71_000 {
            let all = ListRun {
                start: 0,
                count: ROWS,
            };
            let splice = ListSplice {
                at: 0,
                remove: 0,
                insert: ROWS,
            };
            let rows = ListRowsRequest::new(id(list), 1, ROWS, [all].into(), [splice].into());
            ops.push(Op::ListRows(Box::new(rows.unwrap())));
        }
    }
    let mut window = TestWindow::open(app);
    window.commit(ops).unwrap();
    while window.step(0) > 0 {}
    let resize = super::super::scroll_requests::resize;
    let rows = lists
        .iter()
        .flat_map(|&(list, _)| (0..ROWS).map(move |row| (list, row)));
    let filled = rows.map(|(list, row)| resize(node(list, row), 100.0, height(row)));
    window.commit(filled.collect()).unwrap();
    for (list, _) in lists {
        let viewport = window.bounds(list).unwrap();
        let end = list == 73_000;
        let mut filled = 0.0;
        for nth in 0..ROWS {
            let row = if end { ROWS - 1 - nth } else { nth };
            let top = if end {
                VIEWPORT - filled - height(row)
            } else {
                filled
            };
            let painted = window.painted(node(list, row)).map(|painted| {
                let place = (painted.top() - viewport.top(), painted.size.height);
                (f64::from(place.0), f64::from(place.1))
            });
            assert_eq!(painted, Some((top, height(row))), "{list}: row {row}");
            filled += height(row);
            if filled >= VIEWPORT {
                break;
            }
        }
    }
}
