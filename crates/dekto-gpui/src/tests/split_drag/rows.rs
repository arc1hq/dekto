//! Splits in list rows: the split that is a row and the one inside it, in every kind of list.
use super::super::commit_requests::{list, scroll};
use super::*;
use dekto_core::{
    EstimatedItemExtent, ItemExtent, ListConfig, ListExtent, ListRowsRequest, ListRun, ListSplice,
    Overscan, ScrollOffset, ScrollTarget, SplitPriority,
};

const LIST: u64 = 66_000;

/// The points a list shows along its rows.
const VIEWPORT: f64 = 200.0;

/// One kind of list, and where in its rows the splits are.
#[derive(Clone, Copy, Debug)]
struct Kept {
    /// Whether the list measures its rows, starting from a wrong estimate.
    measured: bool,
    windowed: bool,
    /// Whether a split is in a View that is the row, instead of the row itself.
    inside: bool,
}

/// Every kind of list with both places for its splits.
fn kinds() -> Vec<Kept> {
    let both = [false, true];
    both.into_iter()
        .flat_map(|measured| both.map(|windowed| (measured, windowed)))
        .flat_map(|(measured, windowed)| {
            both.map(|inside| Kept {
                measured,
                windowed,
                inside,
            })
        })
        .collect()
}

/// The split of row `index`. Its panes have the IDs after it.
fn split_in(index: u64) -> u64 {
    67_000 + 100 * index
}

/// Pane `pane` of the split in row `index`.
fn pane_in(index: u64, pane: u64) -> u64 {
    split_in(index) + 1 + pane
}

impl Kept {
    fn config(self, extent: f64) -> ListConfig {
        ListConfig {
            windowed: self.windowed,
            extent: if self.measured {
                ListExtent::Estimated(EstimatedItemExtent::new(extent / 2.0).expect("estimate"))
            } else {
                ListExtent::Fixed(ItemExtent::new(extent).expect("extent"))
            },
            overscan: Some(Overscan::new(0.0).expect("overscan")),
            ..list()
        }
    }

    /// A list `width` wide of `count` rows, each `extent` long and with a split `declared`
    /// that has `panes`, then `more`.
    fn rows(
        self,
        config: ListConfig,
        width: f64,
        count: u32,
        declared: &Props,
        panes: &[Props],
    ) -> Vec<Op> {
        let mut ops = vec![
            view(
                LIST,
                Props {
                    list: Some(Box::new(config)),
                    ..styled(sized(width, VIEWPORT))
                },
            ),
            append(0, LIST),
        ];
        for index in 0..u64::from(count) {
            let split = split_in(index);
            ops.push(view(split, declared.clone()));
            for (pane, props) in (0_u64..).zip(panes) {
                let node = pane_in(index, pane);
                ops.extend([view(node, props.clone()), append(split, node)]);
            }
            if self.inside {
                let row = split + 99;
                ops.extend([view(row, Props::default()), append(row, split)]);
                ops.push(append(LIST, row));
            } else {
                ops.push(append(LIST, split));
            }
        }
        if self.windowed {
            let run = ListRun { start: 0, count };
            let splice = ListSplice {
                at: 0,
                remove: 0,
                insert: count,
            };
            let request =
                ListRowsRequest::new(id(LIST), 1, count, Box::new([run]), Box::new([splice]));
            ops.push(Op::ListRows(Box::new(request.expect("valid rows"))));
        }
        ops
    }
}

/// A pane of `size` points that other sizes absorb a change before, by its `priority`.
fn ranked(size: f64, priority: u16, max: f64) -> Props {
    let mut props = pane(size, 0.0, max, false, false);
    let mut declared = props.split_pane.expect("a pane");
    declared.priority = SplitPriority::new(priority).expect("a priority");
    props.view = ViewDeclarations {
        split_pane: Some(declared),
        ..ViewDeclarations::default()
    }
    .into();
    props
}

fn row_split(width: f64, height: f64) -> Props {
    split(Direction::Row, width, height)
}

/// Makes the list `width` points wide.
fn resize_list(width: f64) -> Op {
    Op::Patch {
        id: id(LIST),
        props: PropsPatch {
            style: Patch::Set(sized(width, VIEWPORT).into()),
            ..PropsPatch::default()
        },
    }
}

/// Shows or hides `node`.
fn hide(node: u64, hidden: bool) -> Op {
    Op::Patch {
        id: id(node),
        props: PropsPatch {
            hidden: Patch::Set(hidden),
            ..PropsPatch::default()
        },
    }
}

/// Draws the frames native asks for until it asks for none; returns how many.
fn settle(window: &mut Window) -> usize {
    (0..20)
        .find(|_| window.step(0) == 0)
        .expect("layout comes to rest")
}

impl Window {
    /// The sizes of the panes of the split in row `index`, along a row split, as painted.
    fn widths(&mut self, index: u64, panes: u64) -> Vec<f32> {
        (0..panes)
            .map(|pane| {
                let bounds = self.painted(pane_in(index, pane)).expect("a painted pane");
                f32::from(bounds.size.width)
            })
            .collect()
    }
}

#[test]
fn a_split_that_is_a_row_keeps_its_direction_and_thickness() -> TestResult {
    for kept in kinds().into_iter().filter(|kept| !kept.inside) {
        let mut thick = row_split(301.0, 40.0);
        let mut declared = thick.split.expect("a split");
        declared.thickness = SplitThickness::new(9.0)?;
        thick.view = ViewDeclarations {
            split: Some(declared),
            ..ViewDeclarations::default()
        }
        .into();
        let panes = [plain(40.0), plain(40.0)].map(|pane| Props {
            style: sized(40.0, 40.0).into(),
            ..pane
        });
        let mut app = TestAppContext::single();
        let ops = kept.rows(kept.config(40.0), 301.0, 3, &thick, &panes);
        let mut window = Window::new(&mut app, ops)?;
        for index in 0..3 {
            let [first, second] = [0, 1].map(|pane| window.painted(pane_in(index, pane)));
            let (first, second) = (first.expect("painted"), second.expect("painted"));
            assert_eq!(first.top(), second.top(), "{kept:?}");
            assert_eq!(second.left() - first.right(), px(9.0), "{kept:?}");
        }
    }
    Ok(())
}

#[test]
fn a_split_in_a_row_has_its_sizes_in_the_first_frame() -> TestResult {
    for kept in kinds() {
        let mut app = TestAppContext::single();
        let panes = [plain(100.0), Props::default()];
        let ops = kept.rows(kept.config(40.0), 301.0, 8, &row_split(301.0, 40.0), &panes);
        let mut window = Window::new(&mut app, ops)?;
        for (index, top) in (0_u64..).zip([0.0, 40.0, 80.0, 120.0, 160.0]) {
            let context = format!("{kept:?}, row {index}");
            let [first, second] = [0, 1].map(|pane| pane_in(index, pane));
            let expected = [rect(0.0, top, 100.0, 40.0), rect(101.0, top, 200.0, 40.0)];
            let painted = [first, second].map(|pane| window.painted(pane));
            assert_eq!(painted, expected.map(Some), "{context}");
            assert_eq!(window.pane(first), Some((100.0, false)), "{context}");
            assert_eq!(window.pane(second), Some((200.0, false)), "{context}");
            assert_eq!(
                window.band(100.5, top + 20.0),
                Some(id(split_in(index))),
                "{context}"
            );
        }
        assert_eq!(window.quads(DIVIDER).len(), 5, "{kept:?}");
        // Nothing is left to do, and a frame that changes nothing lays nothing out.
        assert_eq!(window.step(0), 0, "{kept:?}");
        let before = window.counters();
        window.draw();
        let steady = window.counters() - before;
        assert_eq!((steady.styled, steady.layout_writes), (0, 0), "{kept:?}");
        assert_eq!(window.snapshots(), [], "{kept:?}");
    }
    Ok(())
}

#[test]
fn a_nested_split_in_a_row_has_its_sizes_in_the_first_frame() -> TestResult {
    const INNER: u64 = 69_000;
    for kept in kinds() {
        let mut app = TestAppContext::single();
        let mut ops = kept.rows(
            kept.config(41.0),
            301.0,
            1,
            &row_split(301.0, 41.0),
            &[plain(100.0)],
        );
        let mut inner = split(Direction::Column, 1.0, 1.0);
        inner.style = Style::default().into();
        ops.extend([view(INNER, inner), append(split_in(0), INNER)]);
        for pane in [INNER + 1, INNER + 2] {
            ops.extend([view(pane, Props::default()), append(INNER, pane)]);
        }
        let mut window = Window::new(&mut app, ops)?;
        let painted = [pane_in(0, 0), INNER, INNER + 1, INNER + 2].map(|node| window.painted(node));
        let expected = [
            rect(0.0, 0.0, 100.0, 41.0),
            rect(101.0, 0.0, 200.0, 41.0),
            rect(101.0, 0.0, 200.0, 20.0),
            rect(101.0, 21.0, 200.0, 20.0),
        ];
        assert_eq!(painted, expected.map(Some), "{kept:?}");
        assert_eq!(window.step(0), 0, "{kept:?}");
    }
    Ok(())
}

#[test]
fn a_split_has_its_sizes_in_the_frame_its_row_scrolls_into_view() -> TestResult {
    for kept in kinds() {
        let mut app = TestAppContext::single();
        let panes = [plain(100.0), Props::default()];
        let ops = kept.rows(
            kept.config(40.0),
            301.0,
            30,
            &row_split(301.0, 40.0),
            &panes,
        );
        let mut window = Window::new(&mut app, ops)?;
        assert_eq!(window.painted(pane_in(5, 0)), None, "{kept:?}");
        window.wheel((50.0, 50.0), -40.0);
        let last = [0, 1].map(|pane| window.painted(pane_in(5, pane)));
        let expected = [
            rect(0.0, 160.0, 100.0, 40.0),
            rect(101.0, 160.0, 200.0, 40.0),
        ];
        assert_eq!(last, expected.map(Some), "{kept:?}");
        assert_eq!(window.step(0), 0, "{kept:?}");
    }
    Ok(())
}

#[test]
fn a_command_to_a_pane_in_a_row_out_of_view_holds_once_the_row_shows() -> TestResult {
    for kept in kinds() {
        let mut app = TestAppContext::single();
        let panes = [plain(150.0), plain(150.0)];
        let ops = kept.rows(
            kept.config(40.0),
            301.0,
            30,
            &row_split(301.0, 40.0),
            &panes,
        );
        let mut window = Window::new(&mut app, ops)?;
        window.commit(vec![request(pane_in(29, 0), Some(50.0), None)?])?;
        window.draw();
        window.commit(vec![scroll(LIST, ScrollTarget::End, false)])?;
        settle(&mut window);
        assert_eq!(window.widths(29, 2), [50.0, 250.0], "{kept:?}");
        // It held for that layout, not for good: a resize shares again.
        assert_eq!(window.widths(28, 2), [150.0, 150.0], "{kept:?}");
    }
    Ok(())
}

#[test]
fn a_command_to_a_pane_of_a_window_that_shows_no_split_holds_once_one_shows() -> TestResult {
    for kept in kinds() {
        let mut app = TestAppContext::single();
        let panes = [plain(150.0), plain(150.0)];
        let split = row_split(301.0, 40.0);
        let mut ops = kept.rows(kept.config(40.0), 301.0, 3, &split, &panes);
        ops.push(hide(LIST, true));
        let mut window = Window::new(&mut app, ops)?;
        window.commit(vec![request(pane_in(1, 0), Some(50.0), None)?])?;
        window.commit(vec![hide(LIST, false)])?;
        assert_eq!(window.widths(1, 2), [50.0, 250.0], "{kept:?}");
        assert_eq!(window.widths(0, 2), [150.0, 150.0], "{kept:?}");
    }
    Ok(())
}

#[test]
fn a_split_that_leaves_its_row_is_laid_out_with_the_window() -> TestResult {
    const HOLDER: u64 = 65_900;
    for kept in kinds().into_iter().filter(|kept| !kept.windowed) {
        let mut app = TestAppContext::single();
        let mut declared = row_split(301.0, 40.0);
        declared.style.width = Some(Length::Percent(number(100.0)));
        let panes = [ranked(100.0, 100, 120.0), ranked(100.0, 300, OPEN)];
        let mut ops = vec![view(HOLDER, styled(sized(201.0, 40.0))), append(0, HOLDER)];
        ops.extend(kept.rows(kept.config(40.0), 301.0, 2, &declared, &panes));
        let mut window = Window::new(&mut app, ops)?;
        assert_eq!(window.widths(0, 2), [120.0, 180.0], "{kept:?}");
        // There the panes have the room for their own sizes.
        let row = split_in(0) + if kept.inside { 99 } else { 0 };
        window.commit(vec![remove(LIST, row), append(HOLDER, row)])?;
        assert_eq!(window.widths(0, 2), [100.0, 100.0], "{kept:?}");
        // And back, between other sizes again.
        window.commit(vec![remove(HOLDER, row), append(LIST, row)])?;
        assert_eq!(window.widths(0, 2), [120.0, 180.0], "{kept:?}");
        assert_eq!(window.step(0), 0, "{kept:?}");
    }
    Ok(())
}

#[test]
fn a_split_follows_its_list_as_that_is_resized() -> TestResult {
    for kept in kinds() {
        let mut app = TestAppContext::single();
        let mut declared = row_split(301.0, 40.0);
        declared.style.width = Some(Length::Percent(number(100.0)));
        let panes = [ranked(100.0, 300, OPEN), ranked(200.0, 100, OPEN)];
        let ops = kept.rows(kept.config(40.0), 301.0, 5, &declared, &panes);
        let mut window = Window::new(&mut app, ops)?;
        for (width, expected) in [(401.0, [100.0, 300.0]), (201.0, [100.0, 100.0])] {
            window.commit(vec![resize_list(width)])?;
            for index in 0..5 {
                assert_eq!(window.widths(index, 2), expected, "{kept:?}, row {index}");
            }
            assert_eq!(window.step(0), 0, "{kept:?}");
        }
        // The panes' own sizes are what they were.
        assert!(window.snapshots().is_empty(), "{kept:?}");
    }
    Ok(())
}

/// The pane text of the tests where a pane's width decides its row's height.
const WORDS: &str = "one two three four five six seven eight nine ten eleven twelve";

#[test]
fn a_divider_drags_in_a_row_and_a_measured_row_follows() -> TestResult {
    const TEXT: u64 = 70_000;
    for kept in kinds() {
        let mut app = TestAppContext::single();
        let mut declared = row_split(301.0, 100.0);
        if kept.measured {
            declared.style.height = None;
        }
        let panes = [plain(200.0), plain(100.0)];
        let mut ops = kept.rows(kept.config(100.0), 301.0, 2, &declared, &panes);
        ops.extend([
            text(TEXT, Props::default()),
            raw(TEXT + 1, WORDS),
            append(TEXT, TEXT + 1),
            append(pane_in(0, 0), TEXT),
            view(TEXT + 2, styled(sized(10.0, 30.0))),
            append(pane_in(1, 0), TEXT + 2),
        ]);
        let mut window = Window::new(&mut app, ops)?;
        let height =
            |window: &mut Window| window.painted(split_in(0)).expect("painted").size.height;
        let wide = height(&mut window);
        window.press((200.5, 10.0));
        assert_eq!(window.phase_of(split_in(0)), Some("active"), "{kept:?}");
        window.drag((80.5, 10.0));
        let narrow = height(&mut window);
        for frame in 0..3 {
            let context = format!("{kept:?}, {frame} frames later");
            assert_eq!(window.widths(0, 2), [80.0, 220.0], "{context}");
            assert_eq!(window.pane(pane_in(0, 0)), Some((80.0, false)), "{context}");
            assert_eq!(height(&mut window), narrow, "{context}");
            let below = window.painted(split_in(1)).expect("painted");
            assert_eq!(below.top(), narrow, "{context}");
            if kept.measured {
                assert!(narrow > wide, "{context}: {narrow} after {wide}");
            }
            window.draw();
        }
        assert_eq!(window.widths(1, 2), [200.0, 100.0], "{kept:?}");
        window.release((80.5, 10.0));
        let last = window.snapshots().pop().expect("a snapshot");
        assert_eq!((last.split, last.active), (split_in(0), false), "{kept:?}");
        window.draw();
        assert_eq!(window.widths(0, 2), [80.0, 220.0], "{kept:?}");
        // Back again: the row gives the height back.
        window.press((80.5, 10.0));
        window.drag((200.5, 10.0));
        window.release((200.5, 10.0));
        assert_eq!(height(&mut window), wide, "{kept:?}");
        assert_eq!(window.step(0), 0, "{kept:?}");
    }
    Ok(())
}

#[test]
fn a_measured_row_is_as_long_as_the_panes_of_its_column_split() -> TestResult {
    for kept in kinds().into_iter().filter(|kept| kept.measured) {
        let mut app = TestAppContext::single();
        let mut declared = split(Direction::Column, 301.0, 1.0);
        declared.style.height = None;
        let panes = [plain(30.0), plain(20.0)];
        let ops = kept.rows(kept.config(51.0), 301.0, 3, &declared, &panes);
        let mut window = Window::new(&mut app, ops)?;
        let tops = |window: &mut Window| {
            [0, 1, 2].map(|index| window.painted(split_in(index)).map(|bounds| bounds.top()))
        };
        assert_eq!(
            tops(&mut window),
            [0.0, 51.0, 102.0].map(|top| Some(px(top)))
        );
        window.commit(vec![request(pane_in(0, 0), Some(60.0), None)?])?;
        assert_eq!(
            tops(&mut window),
            [0.0, 81.0, 132.0].map(|top| Some(px(top)))
        );
        window.commit(vec![request(pane_in(0, 1), None, Some(true))?])?;
        assert_eq!(
            tops(&mut window),
            [0.0, 60.0, 111.0].map(|top| Some(px(top)))
        );
        window.commit(vec![request(pane_in(0, 1), None, Some(false))?])?;
        assert_eq!(
            tops(&mut window),
            [0.0, 81.0, 132.0].map(|top| Some(px(top)))
        );
        assert_eq!(window.step(0), 0, "{kept:?}");
    }
    Ok(())
}

/// A measured row is as long as its panes say, whether or not it is there when a command
/// changes that: a row that takes no room is no more there than one that is scrolled away.
#[test]
fn a_command_reaches_the_pane_of_a_measured_row_that_is_not_there() -> TestResult {
    for kept in kinds().into_iter().filter(|kept| kept.measured) {
        let mut app = TestAppContext::single();
        let mut declared = split(Direction::Column, 301.0, 1.0);
        declared.style.height = None;
        // A single pane has no divider.
        let ops = kept.rows(kept.config(51.0), 301.0, 3, &declared, &[plain(0.0)]);
        let mut window = Window::new(&mut app, ops)?;
        settle(&mut window);
        assert_eq!(
            window.painted(split_in(1)),
            None,
            "{kept:?}: it has no room"
        );
        window.commit(vec![request(pane_in(1, 0), Some(40.0), None)?])?;
        settle(&mut window);
        let shown = window.painted(split_in(1));
        let shown = shown.map(|bounds| (bounds.top(), bounds.size.height));
        assert_eq!(shown, Some((px(0.0), px(40.0))), "{kept:?}: it got room");

        let mut app = TestAppContext::single();
        let panes = [plain(30.0), plain(20.0)];
        let ops = kept.rows(kept.config(51.0), 301.0, 12, &declared, &panes);
        let mut window = Window::new(&mut app, ops)?;
        window.commit(vec![scroll(LIST, ScrollTarget::End, false)])?;
        settle(&mut window);
        assert_eq!(window.painted(split_in(0)), None, "{kept:?}: it is away");
        window.commit(vec![request(pane_in(0, 0), Some(60.0), None)?])?;
        let start = ScrollTarget::Offset(ScrollOffset::new(0.0).expect("the start"));
        window.commit(vec![scroll(LIST, start, false)])?;
        settle(&mut window);
        let tops = [0, 1, 2].map(|index| window.painted(split_in(index)).map(|at| at.top()));
        let expected = [0.0, 81.0, 132.0].map(|top| Some(px(top)));
        assert_eq!(tops, expected, "{kept:?}: it came back");
    }
    Ok(())
}

#[test]
fn a_row_moves_on_to_the_next_panes_in_the_same_frame() -> TestResult {
    for kept in kinds() {
        let mut app = TestAppContext::single();
        let panes = [ranked(100.0, 100, 120.0), ranked(100.0, 300, OPEN)];
        let ops = kept.rows(kept.config(40.0), 301.0, 5, &row_split(301.0, 40.0), &panes);
        let mut window = Window::new(&mut app, ops)?;
        for index in 0..5 {
            assert_eq!(window.widths(index, 2), [120.0, 180.0], "{kept:?}");
        }
        assert_eq!(window.counters().split_computes, 5, "{kept:?}");
        assert_eq!(window.step(0), 0, "{kept:?}");
    }
    Ok(())
}

/// How many splits `chain` nests in a row.
const DEPTH: u64 = 8;

/// A list 601 points wide of two rows, each with a split that has another in its second
/// pane, and so on. Each looks at its own size while the one around it has yet to give it
/// more, so they settle one after another, each with its first pane at 25 points, the most
/// it may have. The panes of a row are numbered from the outermost split on.
fn chain(kept: Kept) -> Vec<Op> {
    let nested = |depth: u64| {
        let inner = f64::from(u32::try_from(DEPTH - 1 - depth).expect("a few splits"));
        let mut pane = ranked(10.0 + 21.0 * inner, 200, OPEN);
        let declared = row_split(0.0, 0.0).split;
        pane.view = ViewDeclarations {
            split_pane: pane.split_pane,
            split: declared,
            ..ViewDeclarations::default()
        }
        .into();
        pane
    };
    let first = || ranked(20.0, 100, 25.0);
    let mut declared = row_split(601.0, 40.0);
    declared.style.width = Some(Length::Percent(number(100.0)));
    let panes = [first(), nested(0)];
    let mut ops = kept.rows(kept.config(40.0), 601.0, 2, &declared, &panes);
    for index in 0..2 {
        for depth in 1..DEPTH {
            let parent = pane_in(index, 2 * depth - 1);
            for (pane, props) in (2 * depth..).zip([first(), nested(depth)]) {
                let node = pane_in(index, pane);
                ops.extend([view(node, props), append(parent, node)]);
            }
        }
    }
    creates_first(ops)
}

/// The widths that the panes of one row of `chain` end with, `width` wide.
fn chained(width: f32) -> Vec<f32> {
    let mut room = width - 1.0;
    let mut widths = Vec::new();
    for _ in 0..DEPTH {
        widths.extend([25.0, room - 25.0]);
        room -= 26.0;
    }
    widths
}

#[test]
fn a_row_with_more_nested_splits_than_a_frame_resolves_goes_on_in_the_next() -> TestResult {
    for kept in kinds() {
        let mut app = TestAppContext::single();
        let mut window = Window::new(&mut app, chain(kept))?;
        // A frame computes a row three times more than it would without its splits, and the
        // next goes on from there, with the fourth split in its first compute.
        for (computes, frames) in [(6, 1), (12, 1), (12, 0)] {
            assert_eq!(window.counters().split_computes, computes, "{kept:?}");
            assert_eq!(window.step(0), frames, "{kept:?}");
        }
        for index in 0..2 {
            assert_eq!(window.widths(index, 2 * DEPTH), chained(601.0), "{kept:?}");
        }
    }
    Ok(())
}

#[test]
fn a_frame_laid_out_again_keeps_a_row_that_goes_on_in_the_next() -> TestResult {
    for kept in kinds() {
        let mut app = TestAppContext::single();
        let mut window = Window::new(&mut app, chain(kept))?;
        // As hover does that changes layout when the frame is painted.
        window.update(|renderer, _| renderer.queue_measurement_retry());
        assert_eq!(window.counters().split_computes, 6, "{kept:?}");
        for index in 0..2 {
            assert!(window.painted(split_in(index)).is_some(), "{kept:?}");
        }
        settle(&mut window);
        for index in 0..2 {
            assert_eq!(window.widths(index, 2 * DEPTH), chained(601.0), "{kept:?}");
        }
    }
    Ok(())
}

#[test]
fn a_resize_starts_a_row_over_that_was_to_go_on() -> TestResult {
    for kept in kinds() {
        let mut app = TestAppContext::single();
        let mut window = Window::new(&mut app, chain(kept))?;
        window.commit(vec![resize_list(451.0)])?;
        settle(&mut window);
        for index in 0..2 {
            assert_eq!(window.widths(index, 2 * DEPTH), chained(451.0), "{kept:?}");
        }
    }
    Ok(())
}

#[test]
fn measured_rows_share_the_frame_s_row_work_with_their_splits() -> TestResult {
    for kept in kinds().into_iter().filter(|kept| kept.measured) {
        let mut app = TestAppContext::single();
        // Two tiers give up, so a row takes two of the frame's 32 computations.
        let panes = [
            ranked(50.0, 100, 60.0),
            ranked(50.0, 200, 60.0),
            ranked(50.0, 300, OPEN),
        ];
        let mut config = kept.config(10.0);
        config.extent = ListExtent::Estimated(EstimatedItemExtent::new(10.0)?);
        let ops = kept.rows(config, 302.0, 20, &row_split(302.0, 10.0), &panes);
        let mut window = Window::new(&mut app, ops)?;
        let mut before = 0;
        for _ in 0..3 {
            let spent = window.counters().split_computes;
            let rows = window.read(|surface| surface.renderer.row_work().rows.len());
            let rows = u64::try_from(rows)?;
            assert!(rows + spent - before <= 32, "{kept:?}: {rows} rows");
            before = spent;
            window.step(0);
        }
        for index in 0..20 {
            assert_eq!(window.widths(index, 3), [60.0, 60.0, 180.0], "{kept:?}");
        }
        assert_eq!(window.step(0), 0, "{kept:?}");
    }
    Ok(())
}

#[test]
fn a_list_that_keeps_its_end_opens_there_with_a_split_in_its_last_row() -> TestResult {
    for kept in kinds() {
        for estimate in [4.0, 400.0] {
            let context = format!("{kept:?}, {estimate}");
            let mut app = TestAppContext::single();
            let mut declared = split(Direction::Column, 301.0, 1.0);
            declared.style.height = None;
            let panes = [plain(30.0), ranked(20.0, 100, OPEN)];
            let mut config = kept.config(51.0);
            config.stick_to_end = true;
            if kept.measured {
                config.extent = ListExtent::Estimated(EstimatedItemExtent::new(estimate)?);
            }
            let ops = kept.rows(config, 301.0, 12, &declared, &panes);
            let mut window = Window::new(&mut app, ops)?;
            let last = [0, 1].map(|pane| window.painted(pane_in(11, pane)));
            let expected = [rect(0.0, 149.0, 301.0, 30.0), rect(0.0, 180.0, 301.0, 20.0)];
            assert_eq!(last, expected.map(Some), "{context}");
            assert_eq!(window.step(0), 0, "{context}");
            if !kept.measured {
                continue;
            }
            // The row grows with its pane, upwards, in the same frame.
            window.commit(vec![request(pane_in(11, 0), Some(60.0), None)?])?;
            let last = [0, 1].map(|pane| window.painted(pane_in(11, pane)));
            let expected = [rect(0.0, 119.0, 301.0, 60.0), rect(0.0, 180.0, 301.0, 20.0)];
            assert_eq!(last, expected.map(Some), "{context}");
        }
    }
    Ok(())
}
