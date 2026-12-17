//! JS as an app has it: it answers late, and what it sends takes a while to arrive. [`Late`] is
//! a [`Feed`] whose commits wait. One that is not windowed asks for nothing.
use super::*;
use dekto_core::ListRange;
use std::collections::VecDeque;

/// The rows JS mounts at first, and how many more a list at its end may gain at once.
const INITIAL: usize = 10;

/// How far from its place an edge may be drawn: at the next pixel of two a point.
const SNAP: f64 = 0.51;

/// A list whose JS hears only the newest of the requests it has not read, ignores one that its
/// own rows have outrun and one that asks for what it has mounted, and whose commits native
/// gets later, in order.
pub(super) struct Late {
    /// The list, with the rows as JS has them: native may not have heard of the latest.
    pub(super) feed: Feed,
    heard: Option<ListRange>,
    pins: Vec<usize>,
    sent: VecDeque<Vec<Op>>,
    /// Every request native posted.
    pub(super) posted: Vec<ListRange>,
    /// Every so many of the rows an edit brings is a header that sticks, if any is.
    pub(super) headers: Option<usize>,
    pub(super) sticks: bool,
}

impl Late {
    /// `feed` once it has opened.
    pub(super) fn new(feed: Feed) -> Self {
        let mut late = Self {
            feed,
            heard: None,
            pins: Vec::new(),
            sent: VecDeque::new(),
            posted: Vec::new(),
            headers: None,
            sticks: false,
        };
        late.hear();
        late
    }

    /// Takes in what native has posted. Returns the last of it.
    pub(super) fn hear(&mut self) -> Option<ListRange> {
        let posted = ranges(&self.feed.window.take_events());
        let last = posted.last().copied();
        self.heard = last.or(self.heard);
        self.posted.extend(posted);
        last
    }

    /// The requests that JS has not read are dropped, as a commit that retires the list's
    /// channels drops them.
    pub(super) fn forget(&mut self) {
        self.hear();
        assert!(self.heard.take().is_some(), "a request was waiting");
    }

    /// JS mounts `window` and its pins, after an edit of its rows.
    fn mount(&mut self, at: usize, remove: usize, heights: &[f64], window: Range<usize>) {
        // Which header JS mounts follows from the rows as they are after the edit.
        let mut headers: Vec<_> = self.feed.rows.iter().map(|row| row.header).collect();
        let every = self.headers;
        let brought = (0..heights.len()).map(|row| every.is_some_and(|every| row % every == 0));
        headers.splice(at..at + remove, brought);
        let pins: Vec<_> = self
            .pins
            .iter()
            .copied()
            .chain(
                (0..headers.len().min(window.start + 1))
                    .rfind(|&row| headers[row])
                    .filter(|_| !window.is_empty()),
            )
            .collect();
        let mut ops = self.feed.edit(at, remove, heights, window, &pins);
        for (row, header) in self.feed.rows.iter_mut().zip(headers) {
            row.header = header;
        }
        if every.is_some() && (remove > 0 || !heights.is_empty()) {
            ops.push(self.feed.declare(self.sticks));
        }
        self.sent.push_back(ops);
    }

    /// JS reads the newest request, and is busy with something else before it answers that.
    pub(super) fn read_request(&mut self) -> Option<ListRange> {
        self.hear();
        self.heard.take()
    }

    /// JS reads the newest request and answers it. Returns whether there was one.
    pub(super) fn answer(&mut self) -> bool {
        let range = self.read_request();
        if let Some(range) = range {
            self.answer_to(range);
        }
        range.is_some()
    }

    /// JS answers a request that it has read.
    pub(super) fn answer_to(&mut self, range: ListRange) {
        let rows = self.feed.rows.len();
        let window = range.start() as usize..range.end() as usize;
        let pins: Vec<_> = range.focus().into_iter().chain(range.drag()).collect();
        let pins: Vec<_> = pins.into_iter().map(|pin| pin as usize).collect();
        if range.revision() == self.feed.revision
            && window.end <= rows
            && pins.iter().all(|&pin| pin < rows)
            && (window != self.feed.mounted || pins != self.pins)
        {
            self.pins = pins;
            self.mount(0, 0, &[], window);
        }
    }

    /// Native gets JS's next commit, if there is one.
    pub(super) fn deliver(&mut self) -> bool {
        let Some(ops) = self.sent.pop_front() else {
            return false;
        };
        self.feed.window.commit(ops).unwrap();
        self.hear();
        true
    }

    /// Whether JS has yet to mount row `row`, or to take back what took it away, or either is
    /// on its way.
    pub(super) fn awaits(&self, row: usize) -> bool {
        self.feed.rows[row].node.is_none() || !self.sent.is_empty()
    }

    /// Frames, answers and commits until nothing is left to do.
    pub(super) fn rest(&mut self) {
        for _ in 0..20_000 {
            if self.feed.window.step(0) > 0 || self.answer() || self.deliver() {
                continue;
            }
            // A wheel that cannot move the list tells it where the reader is going and draws
            // nothing. What JS need not keep for that way, the next frame says. It asks for
            // no row that is not there: the list would have stood without it until then.
            self.feed.window.redraw();
            let Some(range) = self.hear() else {
                return;
            };
            let rows = range.start() as usize..range.end() as usize;
            // A header that governs the range is mounted beside it.
            let there = |row: usize| self.feed.rows[row].node.is_some();
            assert!(
                rows.clone().all(there),
                "{:?} stood without {rows:?}, with {:?}",
                self.feed.reading,
                self.feed.mounted
            );
        }
        let posted = &self.posted[self.posted.len().saturating_sub(6)..];
        panic!(
            "the list never comes to rest: {} requests, the last {posted:?}, mounted {:?}",
            self.posted.len(),
            self.feed.mounted
        );
    }

    pub(super) fn wheel(&mut self, delta: f32) {
        self.feed.wheel(delta);
        self.hear();
    }

    /// A commit of `ops`, which are about no row.
    pub(super) fn send(&mut self, ops: Vec<Op>) {
        self.sent.push_back(ops);
    }

    /// Puts `ops` into the commit that JS sent last.
    pub(super) fn send_along(&mut self, ops: Vec<Op>) {
        self.sent.back_mut().unwrap().extend(ops);
    }

    /// New heights for `rows`. Native hears of those that are mounted.
    pub(super) fn resize(&mut self, rows: Range<usize>, height: impl Fn(usize) -> f64) {
        let mut ops = Vec::new();
        for row in rows {
            let height = height(row);
            let state = &mut self.feed.rows[row];
            if state.height.to_bits() == height.to_bits() {
                continue;
            }
            state.height = height;
            if let Some(node) = state.node {
                ops.push(super::super::scroll_requests::resize(node, 100.0, height));
            }
        }
        if !ops.is_empty() {
            self.sent.push_back(ops);
        }
    }

    /// Other rows. The window moves with those it holds, or keeps its length.
    pub(super) fn edit(&mut self, at: usize, remove: usize, heights: &[f64]) {
        let insert = heights.len();
        let before = self.feed.rows.len();
        let count = before - remove + insert;
        let Range { start, end } = self.feed.mounted;
        if before == 0 {
            self.pins.clear();
            self.mount(at, remove, heights, 0..count.min(INITIAL));
            return;
        }
        let gone = at + remove;
        let moved = |row: usize| row + insert - remove;
        let mapped = if start >= gone {
            moved(start)
        } else if start >= at {
            at + insert
        } else {
            start
        };
        let last = if end <= at {
            end
        } else if end >= gone {
            moved(end)
        } else {
            at
        };
        let last = last.clamp(mapped, mapped + (end - start).max(512));
        let length = (end - start).min(512).min(count);
        let window = if last - mapped >= length {
            mapped..last
        } else {
            let top = if start == 0 { 0 } else { mapped };
            let start = top.min(count - length);
            start..start + length
        };
        self.pins = self
            .pins
            .iter()
            .filter(|&&pin| !(at..gone).contains(&pin))
            .map(|&pin| if pin >= gone { moved(pin) } else { pin })
            .collect();
        self.mount(at, remove, heights, window);
    }

    /// Asserts that a list at rest shows its rows: every one in view is mounted, has its
    /// height and is where the one before it ends, from row 0 on at an offset of 0, and
    /// they fill the viewport unless they are all in it.
    #[track_caller]
    pub(super) fn assert_shown(&mut self, context: &str) {
        let fault = self.fault();
        let (reading, offset) = (self.feed.reading, self.feed.offset());
        assert_eq!(fault, None, "{reading:?}, at {offset}: {context}");
    }

    /// The positions and edges, in points, that assistive technology gets of the rows.
    fn read_out(&mut self) -> Vec<(usize, f64, f64)> {
        let length = f64::from(self.feed.window.bounds(LIST).unwrap().size.height);
        let update = self.feed.window.accessibility();
        let find = |child| {
            let mut nodes = update.nodes.iter();
            &nodes.find(|(node, _)| *node == child).unwrap().1
        };
        let list = find(gpui::accesskit::NodeId(LIST));
        // They come in pixels of the screen.
        let frame = list.bounds().unwrap();
        let scale = (frame.y1 - frame.y0) / length;
        list.children()
            .iter()
            .filter_map(|&child| {
                let bounds = find(child).bounds().unwrap();
                let position = find(child).position_in_set()?;
                Some((position, bounds.y0 / scale, bounds.y1 / scale))
            })
            .collect()
    }

    /// What [`Late::assert_shown`] finds wrong.
    pub(super) fn fault(&mut self) -> Option<String> {
        let shown = self.feed.window.frames();
        self.feed.window.redraw();
        if let Some(range) = self.hear() {
            return Some(format!("it asks for {range:?} at rest"));
        }
        let drawn = self.feed.window.frames() - shown;
        if drawn != 1 {
            return Some(format!("{drawn} frames for one"));
        }

        // What is read out is where the rows are, too.
        let mut read = f64::NEG_INFINITY;
        for (position, top, bottom) in self.read_out() {
            if top < read - SNAP {
                return Some(format!(
                    "row {position} is read out at {top}, before {read}"
                ));
            }
            read = bottom;
        }
        let viewport = f64::from(self.feed.window.bounds(LIST).unwrap().size.height);
        let extents = self.extents();
        if self.in_view(&extents, viewport).len() > 512 {
            // JS cannot be asked for all of them at once.
            return None;
        }
        self.unmeasured(&extents, viewport).or_else(|| {
            let heights = self.known(&extents);
            self.misdrawn(&heights, viewport)
        })
    }

    /// What is wrong with the rows drawn if a list is at one edge of those from `rows.start` to
    /// `rows.end`, which are the first and the last to take room: at their end if it `follows`
    /// that. Either the row there is drawn at the viewport's edge, or native waits for JS to mount
    /// it, and those that are drawn leave room for it.
    pub(super) fn misplaced(&mut self, follows: bool, rows: Range<usize>) -> Option<String> {
        let viewport = f64::from(self.feed.window.bounds(LIST).unwrap().size.height);
        let (first, (top, _)) = self.feed.read_row()?;
        let (edge, row, gap) = if follows {
            let drawn = (first..=rows.end).rev().find_map(|row| {
                let (top, bottom) = self.feed.painted(row)?;
                (bottom > top && f64::from(top) < viewport).then_some((row, f64::from(bottom)))
            });
            let (row, bottom) = drawn?;
            (rows.end, row, viewport - bottom)
        } else {
            (rows.start, first, f64::from(top))
        };
        let placed = if row == edge {
            gap.abs() < SNAP
        } else {
            self.awaits(edge) && gap > SNAP
        };
        (!placed).then(|| format!("row {row} is drawn {gap} points from the edge of row {edge}"))
    }

    /// What native takes each row to have.
    fn extents(&mut self) -> Vec<f64> {
        if !self.feed.reading.windowed {
            let nodes: Vec<_> = self.feed.rows.iter().map(|row| row.node.unwrap()).collect();
            return self.feed.window.read(|surface| {
                let row = |node| surface.renderer.measured_row(id(LIST), id(node)).extent;
                nodes.iter().map(|&node| row(node)).collect()
            });
        }
        let rows = u32::try_from(self.feed.rows.len()).unwrap();
        let read = |surface: &Surface| {
            let row = |row| surface.renderer.logical_row(id(LIST), row).unwrap().extent;
            (0..rows).map(row).collect()
        };
        self.feed.window.read(read)
    }

    /// The rows between the first and the last that have some of the viewport.
    fn in_view(&mut self, extents: &[f64], viewport: f64) -> Range<usize> {
        let offset = self.feed.offset();
        let (mut end, mut first, mut last) = (0.0, None, 0);
        for (row, extent) in extents.iter().enumerate() {
            let start = end;
            end += extent;
            if *extent > 0.0 && end > offset && start < offset + viewport {
                first.get_or_insert(row);
                last = row + 1;
            }
        }
        first.unwrap_or(last)..last
    }

    /// A row in view that is not mounted, or not measured as it is.
    fn unmeasured(&mut self, extents: &[f64], viewport: f64) -> Option<String> {
        for row in self.in_view(extents, viewport) {
            let extent = extents[row];
            let Row { height, node, .. } = self.feed.rows[row];
            if node.is_none() && extent > 0.0 {
                return Some(format!("row {row} is in view and not mounted"));
            }
            if node.is_some() && (extent - height).abs() > SNAP {
                return Some(format!("row {row} in view has {extent}, not {height}"));
            }
        }
        None
    }

    /// The heights of the rows, without those that nobody can have told native of: rows it
    /// saw empty, that got a height while they were not mounted, and that are too far from
    /// what a list shows for it to want them.
    fn known(&self, extents: &[f64]) -> Vec<f64> {
        const WANTED: usize = 64;
        let rows = &self.feed.rows;
        let mounted = self.feed.mounted.len();
        // A list of empty rows alone has as many of them mounted as a request can name.
        let alone = !extents.iter().any(|&extent| extent > 0.0);
        let hidden = |row: usize| {
            let near = row.saturating_sub(WANTED)..(row + WANTED + 1).min(rows.len());
            let apart = !extents[near].iter().any(|&extent| extent > 0.0);
            rows[row].node.is_none() && apart && (!alone || mounted == 512)
        };
        let height = |(row, state): (usize, &Row)| if hidden(row) { 0.0 } else { state.height };
        rows.iter().enumerate().map(height).collect()
    }

    /// The first of the rows of `heights` that is not drawn at its place.
    fn misdrawn(&mut self, heights: &[f64], viewport: f64) -> Option<String> {
        let tall = |height: &f64| *height > 0.0;
        let first = heights.iter().position(tall)?;
        let mut painted = Vec::new();
        for row in 0..heights.len() {
            if let Some((top, bottom)) = self.feed.painted(row)
                && bottom > 0.0
                && f64::from(top) < viewport
            {
                painted.push((row, f64::from(top), f64::from(bottom)));
            }
        }
        // A header that sticks is drawn over the rows that are there.
        let mut covered = 0.0;
        if let [(header, _, bottom), rest @ ..] = &painted[..]
            && self.feed.rows[*header].header
            && rest.first().is_some_and(|&(row, top, _)| {
                (top - bottom).abs() > SNAP || heights[header + 1..row].iter().any(tall)
            })
        {
            covered = *bottom;
            painted.remove(0);
        }
        let Some(&(leading, top, _)) = painted.first() else {
            return Some("nothing is drawn".into());
        };
        let (mut next, mut at) = (leading, top);
        for &(row, top, bottom) in &painted {
            if let Some(skipped) = heights[next..row].iter().position(tall) {
                return Some(format!("row {} is not drawn", next + skipped));
            }
            if (top - at).abs() > SNAP {
                return Some(format!("row {row} is at {top}, not {at}"));
            }
            let height = heights[row];
            if (bottom - top - height).abs() > SNAP {
                return Some(format!("row {row} has {}, not {height}", bottom - top));
            }
            (next, at) = (row + 1, bottom);
        }
        if at < viewport - SNAP && heights[next..].iter().any(tall) {
            let empty = viewport - at;
            return Some(format!("{empty} points are empty after row {}", next - 1));
        }
        if top > covered + SNAP {
            return Some(format!("{top} points are empty before row {leading}"));
        }
        let starts = self.feed.offset() == 0.0 && covered == 0.0;
        (starts && leading != first).then(|| format!("row {leading} is at the start, not {first}"))
    }
}
