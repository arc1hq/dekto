//! What a list keeps when only its declaration changes (lst-8): the row at its top, what it
//! has measured and laid out, its focus, and its selection unless that starts over.
use super::late::Late;
use super::*;
use dekto_core::{
    AspectRatio, Edges, OutlineRow, Overlay, SelectionConfig, SelectionHighlight, SelectionMode,
    ViewPatch,
};

type Tune = fn(&mut ListConfig);

const ROWS: u32 = 400;

fn select(config: &mut ListConfig, mode: SelectionMode) {
    config.selection = Some(SelectionConfig {
        mode,
        allow_empty: true,
        highlight: SelectionHighlight::Native,
    });
}

fn plain(_: &mut ListConfig) {}

fn single(config: &mut ListConfig) {
    select(config, SelectionMode::Single);
}

fn multiple(config: &mut ListConfig) {
    select(config, SelectionMode::Multiple);
}

fn strict(config: &mut ListConfig) {
    multiple(config);
    if let Some(selection) = &mut config.selection {
        selection.allow_empty = false;
        selection.highlight = SelectionHighlight::None;
    }
}

fn outline(config: &mut ListConfig) {
    multiple(config);
    config.outline = true;
}

/// Every seventh row a header.
fn headers(config: &mut ListConfig, sticky: bool) {
    let rows = (0..ROWS).step_by(7);
    let headers: Vec<_> = rows
        .map(|row| ListRowMetadata::new(row, ListRowKind::Header, sticky).unwrap())
        .collect();
    config.row_metadata = ListMetadata::new(&headers).unwrap();
}

/// Declarations of one list, in an order in which every part of one comes, changes and goes.
/// None lays its rows out along another axis, or measures them where the one before does not.
const DECLARATIONS: [(&str, Tune); 12] = [
    ("single", single),
    ("multiple", multiple),
    ("another policy", strict),
    ("outline", outline),
    ("no outline", multiple),
    ("no selection", plain),
    ("reorder", |config| config.reorder = true),
    ("headers", |config| headers(config, false)),
    ("sticky headers", |config| headers(config, true)),
    ("overscan", |config| {
        config.overscan = Some(Overscan::new(400.0).unwrap());
    }),
    ("extent", |config| {
        config.extent = match config.extent {
            ListExtent::Fixed(_) => ListExtent::Fixed(ItemExtent::new(60.0).unwrap()),
            ListExtent::Estimated(_) => {
                ListExtent::Estimated(EstimatedItemExtent::new(90.0).unwrap())
            }
        };
    }),
    ("plain", plain),
];

/// What the latest frame shows of a list, and what the list knows.
#[derive(Debug, PartialEq)]
struct Shown {
    /// The rows in view, with the places of their tops.
    rows: Vec<(usize, f32)>,
    measured: usize,
    focus: Option<NodeId>,
    selected: Option<Vec<(u32, u32)>>,
}

/// The first `list_rows` of a selectable list that mounts all its rows.
fn count_mounted() -> Op {
    let count = ROWS;
    let mounted = Box::from([ListRun { start: 0, count }]);
    let splices = Box::from([ListSplice {
        at: 0,
        remove: 0,
        insert: count,
    }]);
    let request = ListRowsRequest::new(id(LIST), 1, count, mounted, splices);
    Op::ListRows(Box::new(request.unwrap()))
}

impl Feed {
    /// The declaration `tune` makes of this list, with what a list that mounts all its rows
    /// has to say of them once it is selectable.
    fn declare_as(&mut self, tune: Tune, sticks: bool) -> Vec<Op> {
        let selected = self.config(sticks).selection.is_some();
        self.tune = tune;
        let starts = !selected && self.config(sticks).selection.is_some();
        let mut ops = vec![self.declare(sticks)];
        if starts && !self.reading.windowed {
            ops.push(count_mounted());
        }
        ops
    }

    /// Gives the last row but one in view the focus, and selects it if a row can be.
    fn choose(&mut self) {
        let rows = self.shown().rows;
        let (row, _) = rows[rows.len() - 2];
        let node = self.rows[row].node.unwrap();
        let place = self.window.bounds(node).unwrap().center();
        self.window.click(place);
        self.settle();
        assert_eq!(self.window.focus_target(), Some(id(node)));
    }

    fn shown(&mut self) -> Shown {
        let viewport = f32::from(self.window.bounds(LIST).unwrap().size.height);
        let mut rows: Vec<_> = (0..self.rows.len())
            .filter_map(|row| Some((row, self.painted(row)?)))
            .filter(|(_, (top, bottom))| *bottom > 0.0 && *top < viewport)
            .map(|(row, (top, _))| (row, top))
            .collect();
        // A header that sticks is drawn at the top, over where it is or the rows there.
        let config = self.config(false);
        let sticks = |row: usize| {
            let mut entries = config.row_metadata.entries().iter();
            entries.any(|entry| entry.index() as usize == row && entry.sticky())
        };
        if let [(header, top), (next, below), ..] = &mut rows[..]
            && sticks(*header)
        {
            let place = *below - crate::style::number(self.rows[*header].height);
            if *next == *header + 1 && *below > 0.0 {
                *top = place;
            } else {
                rows.remove(0);
            }
        }
        let nodes: Vec<_> = self.rows.iter().map(|row| row.node).collect();
        let windowed = self.reading.windowed;
        let measured = self.window.read(|surface| {
            let measured = |(row, node): &(u32, &Option<u64>)| {
                if windowed {
                    let row = surface.renderer.logical_row(id(LIST), *row);
                    row.unwrap().remembered
                } else {
                    let node = node.expect("every row is mounted");
                    surface.renderer.measured_row(id(LIST), id(node)).measured
                }
            };
            (0..).zip(&nodes).filter(measured).count()
        });
        let selected = self.window.read_with(|surface, cx| {
            let selection = surface.core.read(cx).tree.list_selection(id(LIST))?;
            let ranges = selection.ranges().iter();
            Some(ranges.map(|range| (range.start, range.count)).collect())
        });
        Shown {
            rows,
            measured,
            focus: self.window.focus_target(),
            selected,
        }
    }
}

/// A list of 400 rows of `height` as `tune` declares it, at rest. One that does not stay at
/// its end is some 1,000 points from its start.
fn opened(
    app: &mut TestAppContext,
    reading: Reading,
    tune: Tune,
    sticks: bool,
    height: fn(u32) -> f64,
) -> Feed {
    let mut feed = Feed::closed(app, reading);
    feed.tune = tune;
    let heights: Vec<_> = (0..ROWS)
        .map(|row| reading.estimate.map_or(100.0, |_| height(row)))
        .collect();
    let mut more = Vec::new();
    if feed.config(sticks).selection.is_some() && !reading.windowed {
        more.push(count_mounted());
    }
    if !sticks {
        more.push(to_offset(0.0));
    }
    feed.open(&heights, sticks, more);
    feed.settle();
    if !sticks {
        for _ in 0..9 {
            feed.wheel(-113.0);
            feed.settle();
        }
    }
    feed
}

/// 20 to 100 points.
fn varied(row: u32) -> f64 {
    20.0 * f64::from(1 + row * 3 % 5)
}

/// The selection that `new` leaves of what `old` had selected: all of it, unless the list
/// begins another one.
fn kept(
    old: &ListConfig,
    new: &ListConfig,
    selected: Option<Vec<(u32, u32)>>,
) -> Option<Vec<(u32, u32)>> {
    let mode = |config: &ListConfig| config.selection.map(|selection| selection.mode);
    if mode(old) == mode(new) {
        selected
    } else {
        mode(new).map(|_| Vec::new())
    }
}

/// Lists that are mounted whole and windowed, of one extent and measured.
fn kinds() -> impl Iterator<Item = Reading> {
    let measured = MEASURED.into_iter();
    UNIFORM
        .into_iter()
        .chain(measured.filter(|reading| reading.estimate == Some(100.0)))
}

#[gpui::test]
fn a_list_declared_anew_keeps_its_place(app: &mut TestAppContext) {
    for reading in kinds() {
        for sticks in [false, true] {
            let mut feed = opened(app, reading, plain, sticks, varied);
            for (name, tune) in DECLARATIONS {
                let context = format!("{reading:?}, sticks {sticks}: {name}");
                feed.choose();
                let (old, was) = (feed.config(sticks), feed.shown());
                let ops = feed.declare_as(tune, sticks);
                feed.window.commit(ops).unwrap();
                let (new, now) = (feed.config(sticks), feed.shown());
                if reading.estimate.is_some() || old.extent == new.extent {
                    assert_eq!(now.rows, was.rows, "{context}");
                } else if !sticks {
                    // The other rows are longer or shorter now.
                    assert_eq!(now.rows[0], was.rows[0], "{context}");
                }
                assert!(now.measured >= was.measured, "{context}");
                assert_eq!(now.focus, was.focus, "{context}");
                assert_eq!(now.selected, kept(&old, &new, was.selected), "{context}");
                feed.settle();
                assert_eq!(feed.shown().rows, now.rows, "at rest, {context}");
                assert_eq!(feed.end(), (sticks, sticks), "{context}");
            }
        }
    }
}

#[gpui::test]
fn a_list_of_another_style_keeps_the_row_at_its_top(app: &mut TestAppContext) {
    let inset = |top: f64| Edges {
        top: number(top),
        right: number(0.0),
        bottom: number(top),
        left: number(0.0),
    };
    for reading in kinds() {
        let mut feed = opened(app, reading, plain, false, varied);
        for (gap, padding) in [(8.0, 0.0), (8.0, 30.0), (0.0, 30.0), (0.0, 0.0)] {
            let context = format!("{reading:?}: gap {gap}, padding {padding}");
            feed.choose();
            let was = feed.shown();
            let style = Style {
                gap: Some(number(gap)),
                padding: Some(inset(padding)),
                ..fixed(100.0, VIEWPORT)
            };
            let restyle = PropsPatch {
                style: Patch::Set(style.into()),
                ..PropsPatch::default()
            };
            feed.window.commit(vec![patch(LIST, restyle)]).unwrap();
            let now = feed.shown();
            assert_eq!(now.rows[0], was.rows[0], "{context}");
            assert_eq!(
                (now.measured, now.focus),
                (was.measured, was.focus),
                "{context}"
            );
            feed.settle();
            assert_eq!(feed.shown().rows, now.rows, "at rest, {context}");
        }
    }
}

#[gpui::test]
fn another_style_for_selected_rows_keeps_the_list_where_it_is(app: &mut TestAppContext) {
    for reading in kinds() {
        let mut feed = opened(app, reading, multiple, false, varied);
        feed.choose();
        let was = feed.shown();
        for style in [
            background(dekto_core::Color::from([9, 9, 9, 255])),
            sized(100.0, 33.0),
        ] {
            let rows = feed.rows.iter().filter_map(|row| row.node);
            let restyle = |row| {
                let view = ViewPatch {
                    selected_style: Patch::Set(Overlay::new(style.clone())),
                    ..ViewPatch::default()
                };
                patch(
                    row,
                    PropsPatch {
                        view: view.into(),
                        ..PropsPatch::default()
                    },
                )
            };
            let ops = rows.map(restyle).collect();
            feed.window.commit(ops).unwrap();
            feed.settle();
            let now = feed.shown();
            assert_eq!(now.rows[0], was.rows[0], "{reading:?}");
            assert_eq!(
                (now.focus, &now.selected),
                (was.focus, &was.selected),
                "{reading:?}"
            );
        }
    }
}

#[gpui::test]
fn a_measured_list_declared_anew_has_all_its_rows_in_the_first_frame(app: &mut TestAppContext) {
    for reading in MEASURED
        .into_iter()
        .filter(|reading| reading.estimate == Some(10.0))
    {
        // 50 rows are in view, more than one frame measures.
        let mut feed = opened(app, reading, plain, false, |_| 5.0);
        for (name, tune) in DECLARATIONS {
            let was = feed.shown().rows;
            let ops = feed.declare_as(tune, false);
            feed.window.commit(ops).unwrap();
            assert_eq!(feed.shown().rows, was, "{reading:?}: {name}");
            feed.settle();
        }
    }
}

/// Asserts that each row in view is as high as `height` says, and ends where the next begins.
#[track_caller]
fn assert_heights(feed: &mut Feed, height: impl Fn(usize) -> f32, context: &str) {
    let shown = feed.shown().rows;
    let mut top = shown[0].1;
    let rows: Vec<_> = shown
        .iter()
        .map(|&(row, _)| (row, feed.painted(row).unwrap()))
        .collect();
    let expected: Vec<_> = shown
        .iter()
        .map(|&(row, _)| {
            let start = top;
            top += height(row);
            (row, (start, top))
        })
        .collect();
    assert_eq!(rows, expected, "{context}");
}

fn extent(config: &mut ListConfig, points: f64) {
    config.extent = ListExtent::Fixed(ItemExtent::new(points).unwrap());
}

#[gpui::test]
fn rows_of_one_extent_take_the_next_one_with_what_fills_them(app: &mut TestAppContext) {
    for reading in UNIFORM {
        for at_start in [true, false] {
            let mut feed = opened(app, reading, plain, false, varied);
            if at_start {
                feed.window.commit(vec![to_offset(0.0)]).unwrap();
                feed.settle();
            }
            let mounted: Vec<_> = feed.rows.iter().filter_map(|row| row.node).collect();
            let full = Style {
                height: Some(Length::Percent(number(100.0))),
                ..Style::default()
            };
            let children: Vec<_> = (feed.next..).take(mounted.len()).collect();
            feed.next += mounted.len() as u64;
            let pairs = mounted.iter().zip(&children);
            let ops = pairs
                .flat_map(|(&row, &child)| [view(child, styled(full.clone())), append(row, child)]);
            feed.window.commit(ops.collect()).unwrap();
            feed.settle();
            for (height, tune) in [
                (60.0, (|config| extent(config, 60.0)) as Tune),
                (140.0, |config| extent(config, 140.0)),
                (100.0, plain),
            ] {
                let context = format!("{reading:?}, at the start {at_start}: {height}");
                let was = feed.shown().rows[0];
                let ops = feed.declare_as(tune, false);
                feed.window.commit(ops).unwrap();
                assert_eq!(feed.shown().rows[0], was, "{context}");
                assert_heights(&mut feed, |_| height, &context);
                let filled = |feed: &mut Feed| {
                    let nodes = mounted.iter().zip(&children);
                    let painted = nodes.filter_map(|(&row, &child)| {
                        Some((feed.window.painted(row)?, feed.window.painted(child)))
                    });
                    painted.collect::<Vec<_>>()
                };
                let drawn = filled(&mut feed);
                assert!(!drawn.is_empty(), "{context}");
                for (row, child) in drawn {
                    assert_eq!(child, Some(row), "{context}");
                }
                feed.settle();
                assert_heights(&mut feed, |_| height, &context);
            }
        }
    }
}

#[gpui::test]
fn a_row_of_another_size_while_selected_has_its_own_again_without_selection(
    app: &mut TestAppContext,
) {
    for reading in kinds().filter(|reading| reading.estimate.is_some()) {
        for (name, tune) in [("single", single as Tune), ("none", plain)] {
            let mut feed = opened(app, reading, multiple, false, varied);
            let rows = feed.rows.iter().filter_map(|row| row.node);
            let restyle = |row| {
                let view = ViewPatch {
                    selected_style: Patch::Set(Overlay::new(sized(100.0, 33.0))),
                    ..ViewPatch::default()
                };
                let patched = PropsPatch {
                    view: view.into(),
                    ..PropsPatch::default()
                };
                patch(row, patched)
            };
            let ops = rows.map(restyle).collect();
            feed.window.commit(ops).unwrap();
            feed.settle();
            feed.choose();
            let focus = feed.window.focus_target();
            let heights: Vec<_> = feed
                .rows
                .iter()
                .map(|row| crate::style::number(row.height))
                .collect();
            let chosen = |feed: &Feed, row: usize| feed.rows[row].node.map(id) == focus;
            let selected: Vec<_> = (0..feed.rows.len())
                .map(|row| {
                    if chosen(&feed, row) {
                        33.0
                    } else {
                        heights[row]
                    }
                })
                .collect();
            assert_heights(&mut feed, |row| selected[row], "selected");
            let ops = feed.declare_as(tune, false);
            feed.window.commit(ops).unwrap();
            assert_heights(&mut feed, |row| heights[row], name);
            feed.settle();
            assert_heights(&mut feed, |row| heights[row], name);
        }
    }
}

#[gpui::test]
fn rows_that_an_outline_makes_narrower_are_measured_again(app: &mut TestAppContext) {
    for reading in kinds().filter(|reading| reading.estimate.is_some()) {
        let mut feed = opened(app, reading, multiple, false, |_| 100.0);
        // Each row holds a square as wide as the outline leaves it.
        let mounted: Vec<_> = feed.rows.iter().filter_map(|row| row.node).collect();
        let square = Style {
            aspect_ratio: Some(AspectRatio::new(1.0).unwrap()),
            ..Style::default()
        };
        let mut ops = Vec::new();
        for (&row, child) in mounted.iter().zip(feed.next..) {
            let style = Style {
                width: Some(points(100.0)),
                ..Style::default()
            };
            let auto = PropsPatch {
                style: Patch::Set(style.into()),
                ..PropsPatch::default()
            };
            ops.extend([
                patch(row, auto),
                view(child, styled(square.clone())),
                append(row, child),
            ]);
        }
        feed.next += mounted.len() as u64;
        feed.window.commit(ops).unwrap();
        feed.settle();
        assert_heights(&mut feed, |_| 100.0, "plain");
        let level = |level| OutlineRow::new(level, false, false).unwrap();
        for (tune, declared, height) in [
            (outline as Tune, Patch::Set(level(1)), 80.0),
            (outline, Patch::Set(level(2)), 64.0),
            (multiple, Patch::Reset, 100.0),
        ] {
            let mut ops = feed.declare_as(tune, false);
            ops.extend(mounted.iter().map(|&row| {
                let view = ViewPatch {
                    outline_row: declared.clone(),
                    ..ViewPatch::default()
                };
                let patched = PropsPatch {
                    view: view.into(),
                    ..PropsPatch::default()
                };
                patch(row, patched)
            }));
            feed.window.commit(ops).unwrap();
            assert_heights(&mut feed, |_| height, "in the first frame");
            feed.settle();
            assert_heights(&mut feed, |_| height, "at rest");
        }
    }
}

#[gpui::test]
fn a_selection_that_starts_over_takes_the_edit_of_its_commit_with_it(app: &mut TestAppContext) {
    for reading in kinds().filter(|reading| reading.windowed) {
        for tune in [single as Tune, plain] {
            let mut feed = opened(app, reading, multiple, false, varied);
            let was = feed.shown();
            let mut ops = feed.declare_as(tune, false);
            let kept = feed.mounted.start + 3..feed.mounted.end + 3;
            ops.extend(feed.splice(0, 0, &[100.0; 3], kept));
            feed.window.commit(ops).unwrap();
            let moved: Vec<_> = was.rows.iter().map(|&(row, top)| (row + 3, top)).collect();
            assert_eq!(feed.shown().rows, moved, "{reading:?}");
            feed.settle();
            assert_eq!(feed.shown().rows, moved, "{reading:?}, at rest");
        }
    }
}

#[gpui::test]
fn a_request_dropped_with_the_selection_is_posted_again(app: &mut TestAppContext) {
    for reading in kinds().filter(|reading| reading.windowed) {
        for tune in [single as Tune, plain] {
            let mut late = Late::new(opened(app, reading, multiple, false, varied));
            late.wheel(-4_000.0);
            while late.feed.window.step(0) > 0 {}
            late.forget();
            let ops = late.feed.declare_as(tune, false);
            late.send(ops);
            late.rest();
            late.assert_shown("JS never read the request");
        }
    }
}
