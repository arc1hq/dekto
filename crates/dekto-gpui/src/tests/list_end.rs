//! `stick_to_end` and `at_end_change` on lists (CTL-1, lst-4): what `scroll_requests::stick`
//! and `at_end` say of a View, for rows whose extents are estimated, that JS has not mounted,
//! or both. [`Feed`] is the JS side of such a list.
use super::commit_requests::{list, scroll};
use super::scroll_requests::{at_end::watch, fixed};
use super::support::{TestWindow, ranges};
use super::{fixtures::*, *};
use dekto_core::{
    EstimatedItemExtent, IndexTarget, ItemExtent, ListAxis, ListConfig, ListExtent, ListMetadata,
    ListRowKind, ListRowMetadata, ListRowsRequest, ListRun, ListSplice, Overscan, Patch,
    PropsPatch, ScrollOffset, ScrollTarget,
};
use std::ops::Range;

mod declaration;
mod empty;
mod late;
mod model;
mod movers;
mod placeholders;
mod refill;
mod requests;
mod rest;

const LIST: u64 = 65_536;
const FIRST_ROW: u64 = 65_600;

/// The viewport's length unless a test resizes it.
const VIEWPORT: f64 = 250.0;

/// How a list knows its rows.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Reading {
    /// JS mounts a window of them.
    windowed: bool,
    /// What each row is taken to be before it is measured; `None` for rows of one extent.
    estimate: Option<f64>,
}

/// Both measured readings, with estimates right for a 100-point row and ten times off.
const MEASURED: [Reading; 6] = {
    const fn measured(windowed: bool, estimate: f64) -> Reading {
        Reading {
            windowed,
            estimate: Some(estimate),
        }
    }
    [
        measured(false, 10.0),
        measured(false, 100.0),
        measured(false, 1_000.0),
        measured(true, 10.0),
        measured(true, 100.0),
        measured(true, 1_000.0),
    ]
};

/// Both readings of rows that are all 100 points.
const UNIFORM: [Reading; 2] = [
    Reading {
        windowed: false,
        estimate: None,
    },
    Reading {
        windowed: true,
        estimate: None,
    },
];

/// One row of the data. It has a node while it is mounted.
#[derive(Clone, Copy, Debug)]
struct Row {
    height: f64,
    node: Option<u64>,
    /// Whether it is a header that sticks.
    header: bool,
}

/// A 100-point wide list of rows, and the window that JS mounts of them.
struct Feed {
    window: TestWindow,
    reading: Reading,
    rows: Vec<Row>,
    mounted: Range<usize>,
    revision: u64,
    next: u64,
    /// Ranges native asked for, counted as they are answered.
    asked: usize,
    /// What else the list's declaration says.
    tune: fn(&mut ListConfig),
    /// The points beyond the viewport that are laid out.
    overscan: f64,
}

impl Feed {
    /// A list of `heights` that declares `stick_to_end`, with every row mounted or, if JS
    /// windows it, the last ten.
    fn new(app: &mut TestAppContext, reading: Reading, heights: &[f64]) -> Self {
        let mut feed = Self::closed(app, reading);
        feed.open(heights, true, Vec::new());
        feed
    }

    /// A window without its list, which [`Feed::open`] creates.
    fn closed(app: &mut TestAppContext, reading: Reading) -> Self {
        Self {
            window: TestWindow::open(app),
            reading,
            rows: Vec::new(),
            mounted: 0..0,
            revision: 0,
            next: FIRST_ROW,
            asked: 0,
            tune: |_| {},
            overscan: VIEWPORT,
        }
    }

    /// Commits the list of `heights`, as [`Feed::new`] has it, and `more`.
    fn open(&mut self, heights: &[f64], sticks: bool, more: Vec<Op>) {
        let config = self.config(sticks);
        let mut ops = vec![
            view(
                LIST,
                Props {
                    focusable: config.selection.is_some().into(),
                    list: Some(Box::new(config)),
                    ..styled(fixed(100.0, VIEWPORT))
                },
            ),
            append(0, LIST),
        ];
        ops.extend(self.splice(
            0,
            0,
            heights,
            heights.len().saturating_sub(10)..heights.len(),
        ));
        ops.extend(more);
        self.window.commit(ops).unwrap();
    }

    fn config(&self, sticks: bool) -> ListConfig {
        let mut config = ListConfig {
            windowed: self.reading.windowed,
            extent: match self.reading.estimate {
                Some(estimate) => {
                    ListExtent::Estimated(EstimatedItemExtent::new(estimate).unwrap())
                }
                None => ListExtent::Fixed(ItemExtent::new(100.0).unwrap()),
            },
            overscan: Some(Overscan::new(self.overscan).unwrap()),
            stick_to_end: sticks,
            ..list()
        };
        let headers = self.rows.iter().enumerate().filter(|(_, row)| row.header);
        let headers: Vec<_> = headers
            .map(|(row, _)| {
                let row = u32::try_from(row).unwrap();
                ListRowMetadata::new(row, ListRowKind::Header, true).unwrap()
            })
            .collect();
        config.row_metadata = ListMetadata::new(&headers).unwrap();
        (self.tune)(&mut config);
        config
    }

    fn declare(&self, sticks: bool) -> Op {
        patch(
            LIST,
            PropsPatch {
                list: Some(Box::new(Patch::Set(self.config(sticks)))),
                ..PropsPatch::default()
            },
        )
    }

    /// The ops of one edit of the rows, after which JS mounts `window` of them; every row if
    /// the list is not windowed.
    fn splice(
        &mut self,
        at: usize,
        remove: usize,
        heights: &[f64],
        window: Range<usize>,
    ) -> Vec<Op> {
        self.edit(at, remove, heights, window, &[])
    }

    /// As [`Feed::splice`], with each of `pins` mounted beside the window.
    fn edit(
        &mut self,
        at: usize,
        remove: usize,
        heights: &[f64],
        window: Range<usize>,
        pins: &[usize],
    ) -> Vec<Op> {
        let added = heights.iter().map(|&height| Row {
            height,
            node: None,
            header: false,
        });
        let removed: Vec<_> = self.rows.splice(at..at + remove, added).collect();
        let window = if self.reading.windowed {
            window
        } else {
            0..self.rows.len()
        };
        let mut runs: Vec<_> = pins
            .iter()
            .filter(|pin| !window.contains(pin))
            .map(|&pin| pin..pin + 1)
            .chain((!window.is_empty()).then(|| window.clone()))
            .collect();
        runs.sort_unstable_by_key(|run| run.start);
        runs.dedup();
        let mut ops = Vec::new();
        let mut unmount = |row: &mut Row| {
            if let Some(node) = row.node.take() {
                let child = id(node);
                let parent = id(LIST);
                ops.extend([Op::Remove { parent, child }, Op::Destroy { id: child }]);
            }
        };
        for mut row in removed {
            unmount(&mut row);
        }
        for (index, row) in self.rows.iter_mut().enumerate() {
            if !runs.iter().any(|run| run.contains(&index)) {
                unmount(row);
            }
        }
        let mut after = None;
        for index in runs.iter().rev().flat_map(|run| run.clone().rev()) {
            let row = &mut self.rows[index];
            let node = row.node.unwrap_or_else(|| {
                let node = self.next;
                self.next += 1;
                ops.push(view(
                    node,
                    Props {
                        focusable: true.into(),
                        ..styled(fixed(100.0, row.height))
                    },
                ));
                ops.push(match after {
                    Some(before) => Op::Insert {
                        parent: id(LIST),
                        child: id(node),
                        before: id(before),
                    },
                    None => append(LIST, node),
                });
                node
            });
            row.node = Some(node);
            after = Some(node);
        }
        self.mounted = window.clone();
        if self.reading.windowed {
            let small = |value: usize| u32::try_from(value).unwrap();
            let splice = ListSplice {
                at: small(at),
                remove: small(remove),
                insert: small(heights.len()),
            };
            let changes = remove > 0 || !heights.is_empty();
            self.revision += u64::from(changes);
            let mounted = runs.iter().map(|run| ListRun {
                start: small(run.start),
                count: small(run.len()),
            });
            let request = ListRowsRequest::new(
                id(LIST),
                self.revision,
                small(self.rows.len()),
                mounted.collect(),
                changes.then_some(splice).into_iter().collect(),
            );
            ops.push(Op::ListRows(Box::new(request.unwrap())));
        }
        ops
    }

    /// Rows after the last one, mounted by the commit that brings them.
    fn push(&mut self, heights: &[f64]) {
        let (from, count) = (self.mounted.start, self.rows.len());
        let ops = self.splice(count, 0, heights, from..count + heights.len());
        self.window.commit(ops).unwrap();
    }

    /// Rows before the first one. JS keeps the same rows mounted.
    fn prepend(&mut self, heights: &[f64]) {
        let kept = self.mounted.start + heights.len()..self.mounted.end + heights.len();
        let ops = self.splice(0, 0, heights, kept);
        self.window.commit(ops).unwrap();
    }

    /// Takes the last `count` rows away.
    fn pop(&mut self, count: usize) {
        let left = self.rows.len() - count;
        let start = self.mounted.start.min(left.saturating_sub(10));
        let ops = self.splice(left, count, &[], start..left);
        self.window.commit(ops).unwrap();
    }

    fn resize_row(&mut self, row: usize, height: f64) -> Op {
        self.rows[row].height = height;
        let node = self.rows[row].node.expect("a mounted row");
        super::scroll_requests::resize(node, 100.0, height)
    }

    fn grow_last(&mut self, height: f64) {
        let resize = self.resize_row(self.rows.len() - 1, height);
        self.window.commit(vec![resize]).unwrap();
    }

    /// Mounts what native asked for last, if it did, as far as rows are left of it, and the
    /// focused row it names, with the rows between. Returns whether it did.
    fn answer(&mut self) -> bool {
        let Some(range) = ranges(&self.window.take_events()).pop() else {
            return false;
        };
        self.asked += 1;
        let within = |row: u32| (row as usize).min(self.rows.len());
        let focus = range.focus().unwrap_or(range.start());
        let start = range.start().min(focus);
        let window = within(start)..within(range.end().max(focus + 1));
        let ops = self.splice(0, 0, &[], window);
        self.window.commit(ops).unwrap();
        true
    }

    /// Draws the frames that native asks for and answers its requests, until neither comes.
    fn settle(&mut self) {
        for _ in 0..200 {
            if self.window.step(0) == 0 && !self.answer() {
                return;
            }
        }
        panic!("the list never comes to rest");
    }

    fn wheel(&mut self, delta: f32) {
        let inside = self.window.bounds(LIST).unwrap().center();
        self.window.wheel(inside, delta);
    }

    fn offset(&mut self) -> f64 {
        self.window
            .read(|surface| surface.renderer.logical_scroll_offset(id(LIST)))
            .expect("the list scrolls")
            .y
    }

    /// Whether the list is at its end, and whether it follows that.
    fn end(&mut self) -> (bool, bool) {
        self.window
            .read(|surface| surface.renderer.list_end(id(LIST)))
            .expect("the list scrolls")
    }

    /// The painted top and bottom of row `row`, from the viewport's top.
    fn painted(&mut self, row: usize) -> Option<(f32, f32)> {
        let viewport = self.window.bounds(LIST).unwrap();
        let bounds = self.window.painted(self.rows[row].node?)?;
        let top = viewport.top();
        Some(((bounds.top() - top).into(), (bounds.bottom() - top).into()))
    }

    /// The first row in view and where it is painted.
    fn read_row(&mut self) -> Option<(usize, (f32, f32))> {
        let viewport = f32::from(self.window.bounds(LIST).unwrap().size.height);
        (0..self.rows.len()).find_map(|row| {
            let painted = self.painted(row)?;
            (painted.1 > 0.0 && painted.0 < viewport).then_some((row, painted))
        })
    }

    /// Asserts that the last row ends where the viewport does, in the latest frame.
    #[track_caller]
    fn assert_at_end(&mut self, context: &str) {
        let (reading, rows) = (self.reading, self.rows.len());
        assert_eq!(self.end(), (true, true), "{reading:?}, {rows}: {context}");
        let viewport = f32::from(self.window.bounds(LIST).unwrap().size.height);
        let length: f64 = self.rows.iter().map(|row| row.height).sum();
        let end = viewport.min(crate::style::number(length));
        let last = self.painted(rows - 1).map(|(_, bottom)| bottom);
        assert_eq!(last, Some(end), "{reading:?}, {rows}: {context}");
    }

    /// Asserts that painted rows cover the whole viewport, as no placeholder does.
    #[track_caller]
    fn assert_filled(&mut self, context: &str) {
        let viewport = f32::from(self.window.bounds(LIST).unwrap().size.height);
        let mut top = viewport;
        for row in (0..self.rows.len()).rev() {
            let Some((start, end)) = self.painted(row) else {
                break;
            };
            if end >= top {
                top = start;
            }
        }
        let reading = self.reading;
        assert!(top <= 0.0, "{reading:?}: {top} points empty, {context}");
    }
}

/// Each reading, for a test of all.
fn readings() -> impl Iterator<Item = Reading> {
    UNIFORM.into_iter().chain(MEASURED)
}

fn mounted_readings() -> impl Iterator<Item = Reading> {
    readings().filter(|reading| !reading.windowed)
}

fn to_end() -> Op {
    scroll(LIST, ScrollTarget::End, false)
}

fn to_offset(offset: f64) -> Op {
    let target = ScrollTarget::Offset(ScrollOffset::new(offset).unwrap());
    scroll(LIST, target, false)
}

fn to_row(row: usize) -> Op {
    let row = u32::try_from(row).unwrap();
    let target = ScrollTarget::Index(IndexTarget::new(row, 0.0, 0.0).unwrap());
    scroll(LIST, target, false)
}

#[gpui::test]
fn it_opens_at_its_end_in_its_first_frame_whatever_the_estimate(app: &mut TestAppContext) {
    for reading in readings() {
        let mut feed = Feed::closed(app, reading);
        let frames = feed.window.frames();
        feed.open(&[100.0; 60], true, Vec::new());
        assert_eq!(feed.window.frames(), frames + 1, "one frame draws the list");
        feed.assert_at_end("the first frame");
        feed.assert_filled("the first frame");
        feed.settle();
        feed.assert_at_end("at rest");
        feed.assert_filled("at rest");
        // JS mounts the window at the end and never the beginning.
        if reading.windowed {
            assert!(feed.mounted.start > 30, "{reading:?}: {:?}", feed.mounted);
            assert!(feed.asked <= 3, "{reading:?}: {} requests", feed.asked);
        }
    }
}

#[gpui::test]
fn the_last_row_may_grow_past_the_viewport_and_shrink_again(app: &mut TestAppContext) {
    for reading in MEASURED {
        let mut feed = Feed::new(app, reading, &[100.0; 30]);
        feed.settle();
        for height in (100..1_500).step_by(90).chain([1_000, 240, 20]) {
            let frames = feed.window.frames();
            feed.grow_last(f64::from(height));
            assert_eq!(feed.window.frames(), frames + 1, "one frame draws it");
            feed.assert_at_end(&format!("the last row of {height}"));
            feed.settle();
            feed.assert_at_end(&format!("at rest, the last row of {height}"));
            feed.assert_filled(&format!("the last row of {height}"));
        }
    }
}

#[gpui::test]
fn rows_that_come_at_the_end_are_drawn_there_at_once(app: &mut TestAppContext) {
    for reading in readings() {
        let mut feed = Feed::new(app, reading, &[100.0; 30]);
        feed.settle();
        for rows in [1, 1, 3, 25, 1] {
            let frames = feed.window.frames();
            feed.push(&vec![100.0; rows]);
            assert_eq!(feed.window.frames(), frames + 1, "one frame draws them");
            feed.assert_at_end(&format!("{rows} more"));
            feed.assert_filled(&format!("{rows} more"));
            feed.settle();
            feed.assert_at_end(&format!("at rest, {rows} more"));
        }
    }
}

#[gpui::test]
fn the_smallest_step_up_lets_go_and_a_step_to_the_end_takes_hold(app: &mut TestAppContext) {
    for reading in readings() {
        let mut feed = Feed::new(app, reading, &[100.0; 30]);
        feed.settle();
        feed.wheel(0.5);
        assert_eq!(feed.end(), (true, false), "{reading:?}");
        let read = feed.painted(28);
        feed.push(&[100.0; 4]);
        feed.settle();
        assert_eq!(feed.painted(28), read, "{reading:?}: what is read stays");
        if reading.estimate.is_some() {
            let resize = feed.resize_row(30, 400.0);
            feed.window.commit(vec![resize]).unwrap();
            feed.settle();
            assert_eq!(feed.painted(28), read, "{reading:?}: what is read stays");
        }

        // Back to the end by hand, and short of it by two points first.
        for _ in 0..20 {
            feed.wheel(-5_000.0);
            feed.settle();
        }
        feed.assert_at_end("back by hand");
        feed.wheel(100.0);
        feed.wheel(-98.0);
        assert_eq!(feed.end(), (false, false), "{reading:?}");
        feed.wheel(-1.5);
        feed.assert_at_end("half a point short counts");
        feed.push(&[100.0]);
        feed.assert_at_end("it follows again");
    }
}

#[gpui::test]
fn history_that_comes_above_moves_neither_the_end_nor_the_reader(app: &mut TestAppContext) {
    for reading in readings() {
        let mut feed = Feed::new(app, reading, &[100.0; 40]);
        feed.settle();
        feed.prepend(&[100.0; 25]);
        feed.assert_at_end("25 above");
        feed.assert_filled("25 above");
        feed.settle();
        feed.assert_at_end("at rest, 25 above");

        feed.wheel(260.0);
        feed.settle();
        let row = feed.rows.len() - 4;
        let read = feed.painted(row).expect("a row in view");
        feed.prepend(&[100.0; 25]);
        assert_eq!(feed.painted(row + 25), Some(read), "{reading:?}");
        feed.settle();
        assert_eq!(feed.painted(row + 25), Some(read), "{reading:?}");
        assert_eq!(feed.end(), (false, false));
    }
}

#[gpui::test]
fn a_list_may_be_empty_and_lose_its_last_rows(app: &mut TestAppContext) {
    for reading in readings() {
        let mut feed = Feed::new(app, reading, &[]);
        assert_eq!(feed.end(), (true, true));
        for _ in 0..8 {
            feed.push(&[100.0]);
            feed.assert_at_end("a first row and those after it");
            if feed.rows.len() > 2 {
                feed.assert_filled("rows that overflow");
            }
        }
        feed.push(&[100.0; 30]);
        feed.settle();
        for rows in [1, 2, 9, 12] {
            feed.pop(rows);
            feed.assert_at_end(&format!("{rows} fewer"));
            feed.settle();
            feed.assert_at_end(&format!("at rest, {rows} fewer"));
            feed.assert_filled(&format!("{rows} fewer"));
        }
        feed.pop(feed.rows.len());
        assert_eq!((feed.offset(), feed.end()), (0.0, (true, true)));
        feed.push(&[100.0; 30]);
        feed.assert_at_end("rows after none");
    }
}

#[gpui::test]
fn a_viewport_that_changes_keeps_the_end_in_view(app: &mut TestAppContext) {
    for reading in readings() {
        let mut feed = Feed::new(app, reading, &[100.0; 60]);
        feed.settle();
        for (width, height) in [
            (100.0, 120.0),
            (100.0, 700.0),
            (60.0, 700.0),
            (100.0, 10.0),
            (100.0, 250.0),
            // Nothing shows, and then it does again.
            (100.0, 0.0),
            (100.0, 250.0),
        ] {
            let resize = super::scroll_requests::resize(LIST, width, height);
            feed.window.commit(vec![resize]).unwrap();
            let context = format!("{width} x {height}");
            if height > 0.0 {
                feed.assert_at_end(&context);
            }
            feed.settle();
            if height > 0.0 {
                feed.assert_at_end(&context);
                feed.assert_filled(&context);
            }
        }
        // Free, the reader's first row stays where it is.
        feed.wheel(300.0);
        feed.settle();
        let offset = feed.offset();
        let resize = super::scroll_requests::resize(LIST, 100.0, 180.0);
        feed.window.commit(vec![resize]).unwrap();
        assert!((feed.offset() - offset).abs() < 0.01, "{reading:?}");
    }
}

#[gpui::test]
#[expect(clippy::float_cmp, reason = "tests use exact whole-point geometry")]
fn an_offset_decides_by_where_the_rows_put_it_and_not_by_too_small_an_estimate(
    app: &mut TestAppContext,
) {
    // By an estimate of 10 they fit the viewport, so that every place in them would be the end.
    let rows = [100.0; 20];
    for reading in readings() {
        let mut opened = |heights: &[f64], offset| {
            let mut feed = Feed::closed(app, reading);
            feed.open(heights, true, vec![to_offset(offset)]);
            feed
        };
        let mut feed = opened(&rows, 0.0);
        feed.settle();
        assert_eq!(
            (feed.offset(), feed.end()),
            (0.0, (false, false)),
            "{reading:?}"
        );
        feed.push(&[100.0]);
        feed.settle();
        assert_eq!(feed.offset(), 0.0, "{reading:?}: a row came");

        // One that no row reaches is the end.
        let mut feed = opened(&rows, 1.0e9);
        feed.settle();
        feed.assert_at_end("past the end");

        let mut feed = opened(&rows, 300.0);
        feed.settle();
        assert_eq!(feed.end(), (false, false), "{reading:?}");
        // What is measured above it later moves the offset and not the rows in view, and by
        // too large an estimate it is in the first row.
        let exact = reading.estimate.is_none_or(|estimate| estimate <= 100.0);
        assert!(
            reading.windowed || !exact || feed.offset() == 300.0,
            "{reading:?}"
        );
        // Rows that do fit are at their end at any offset.
        let mut feed = opened(&[100.0; 2], 0.0);
        feed.settle();
        feed.push(&[100.0; 8]);
        feed.settle();
        feed.assert_at_end("it had fitted");
    }
}

#[gpui::test]
fn an_offset_out_of_reach_takes_the_frames_that_the_end_takes(app: &mut TestAppContext) {
    for reading in MEASURED {
        for heights in [vec![100.0; 60], vec![20.0; 400]] {
            let [end, offset] = [to_end(), to_offset(1.0e9)].map(|request| {
                let mut feed = Feed::closed(app, reading);
                feed.open(&heights, true, vec![to_offset(0.0)]);
                feed.settle();
                let before = feed.window.frames();
                feed.window.commit(vec![request]).unwrap();
                if !reading.windowed {
                    feed.assert_filled("its first frame");
                }
                feed.settle();
                feed.assert_at_end("asked");
                feed.window.frames() - before
            });
            assert_eq!(offset, end, "{reading:?}: {} rows", heights.len());
        }
    }
}

#[gpui::test]
#[expect(clippy::float_cmp, reason = "tests use exact whole-point geometry")]
fn a_list_asked_for_its_start_shows_that_in_its_first_frame(app: &mut TestAppContext) {
    for reading in mounted_readings() {
        let mut feed = Feed::closed(app, reading);
        feed.open(&[100.0; 20], true, vec![to_offset(0.0)]);
        assert_eq!(feed.offset(), 0.0, "{reading:?}");
        for (row, top) in [0.0, 100.0, 200.0].into_iter().enumerate() {
            let painted = Some((top, top + 100.0));
            assert_eq!(feed.painted(row), painted, "{reading:?}: row {row}");
        }
    }
}

#[gpui::test]
fn rows_smaller_than_a_frame_admits_fill_the_viewport_from_its_end(app: &mut TestAppContext) {
    for windowed in [false, true] {
        let reading = Reading {
            windowed,
            estimate: Some(0.5),
        };
        let mut feed = Feed::new(app, reading, &[]);
        let mut ops = feed.splice(0, 0, &[0.5; 2_000], 1_000..2_000);
        ops.push(super::scroll_requests::resize(LIST, 100.0, 400.0));
        feed.window.commit(ops).unwrap();
        for _ in 0..64 {
            feed.window.step(0);
        }
        // 512 rows are 256 points, at the end and not from the viewport's top.
        assert_eq!(feed.end(), (true, true));
        let shown: Vec<_> = (0..2_000)
            .filter(|&row| feed.painted(row).is_some())
            .collect();
        assert_eq!(shown.last(), Some(&1_999), "{reading:?}");
        assert!(shown.len() >= 500, "{reading:?}: {}", shown.len());
        assert_eq!(shown[0], 2_000 - shown.len(), "{reading:?}: no gap");
    }
}

#[gpui::test]
fn a_header_that_sticks_at_the_start_leaves_the_end_alone(app: &mut TestAppContext) {
    for reading in readings() {
        let mut feed = Feed::closed(app, reading);
        feed.tune = |config| {
            let header = |row| ListRowMetadata::new(row, ListRowKind::Header, true).unwrap();
            config.row_metadata = ListMetadata::new(&[header(0), header(56)]).unwrap();
        };
        feed.open(&[100.0; 60], true, Vec::new());
        feed.assert_at_end("the first frame");
        feed.settle();
        for rows in [1, 4] {
            feed.push(&vec![100.0; rows]);
            feed.assert_at_end(&format!("{rows} more"));
            feed.settle();
            feed.assert_at_end(&format!("at rest, {rows} more"));
            let header = feed.painted(56);
            assert_eq!(header, Some((0.0, 100.0)), "{reading:?}: it sticks");
        }
        if reading.estimate.is_some() {
            for height in [900.0, 30.0] {
                feed.grow_last(height);
                feed.assert_at_end(&format!("the last row of {height}"));
                feed.settle();
                feed.assert_at_end(&format!("at rest, the last row of {height}"));
            }
        }
        feed.wheel(0.5);
        assert!(!feed.end().1, "{reading:?}");
    }
}

#[gpui::test]
fn a_horizontal_list_stays_at_its_end_too(app: &mut TestAppContext) {
    for reading in mounted_readings() {
        let mut feed = Feed::closed(app, reading);
        feed.tune = |config| config.axis = ListAxis::Horizontal;
        let config = feed.config(true);
        let mut ops = vec![
            view(
                LIST,
                Props {
                    list: Some(Box::new(config)),
                    ..styled(fixed(VIEWPORT, 100.0))
                },
            ),
            append(0, LIST),
        ];
        let row = |row: u64, width: f64| {
            let node = FIRST_ROW + row;
            [view(node, styled(fixed(width, 100.0))), append(LIST, node)]
        };
        ops.extend((0..30).flat_map(|index| row(index, 100.0)));
        feed.window.commit(ops).unwrap();
        for last in 29..33 {
            if last > 29 {
                let more = row(last, 100.0);
                feed.window.commit(more.into()).unwrap();
            }
            let viewport = feed.window.bounds(LIST).unwrap();
            let painted = feed.window.painted(FIRST_ROW + last).expect("in view");
            assert_eq!(painted.right(), viewport.right(), "{reading:?}, {last}");
        }
        if reading.estimate.is_some() {
            let wider = super::scroll_requests::resize(FIRST_ROW + 32, 400.0, 100.0);
            feed.window.commit(vec![wider]).unwrap();
            let viewport = feed.window.bounds(LIST).unwrap();
            let painted = feed.window.painted(FIRST_ROW + 32).expect("in view");
            assert_eq!(painted.right(), viewport.right(), "{reading:?}");
        }
    }
}

#[gpui::test]
fn what_it_costs_does_not_grow_with_the_rows(app: &mut TestAppContext) {
    for reading in readings() {
        // A batch that mounts every row holds no more of them than the second.
        let most = if reading.windowed { 50_000 } else { 49_000 };
        let mut work = [1_000, most].map(|count| {
            let mut feed = Feed::new(app, reading, &vec![100.0; count]);
            feed.settle();
            let before = feed.window.counters();
            for _ in 0..20 {
                feed.push(&[100.0]);
                feed.assert_at_end("one more");
            }
            let spent = feed.window.counters() - before;
            (spent.list_rows, spent.layout_writes)
        });
        work.sort_unstable();
        assert_eq!(work[0], work[1], "{reading:?}");
    }
}
