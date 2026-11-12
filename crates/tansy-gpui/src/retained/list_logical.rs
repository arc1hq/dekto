//! Logical row index of a windowed list: every row JS could mount, most of which it
//! has not. Rows are run-length chunks under an f64 summary tree, so rows that were
//! never measured cost no per-row storage and one chunk can stand for 2^24 of them.
//! A row's extent, in priority order: collapsed (a mounted hidden row) is 0 with no
//! gap; measured once and not evicted is its remembered extent; otherwise it takes
//! the list-wide estimate, which no chunk stores.
use std::mem::size_of;
use tansy_core::MAX_MAGNITUDE;

use super::list_binding::{RunBinding, Spans};
use super::list_index::ListRows;

/// Largest logical row count a windowed list may declare (2^24, the wire count cap).
pub(super) const MAX_LOGICAL_ROWS: u32 = 1 << 24;

/// Remembered-extent budget of one list; see [`LogicalRows::enforce_cap`].
pub(super) const LIST_REMEMBERED_BYTES: usize = 4 << 20;

/// Remembered-extent budget of every windowed list of one surface together.
pub(super) const SURFACE_REMEMBERED_BYTES: usize = 16 << 20;

/// Rows per Dense chunk. A first measurement in a Uniform run densifies the aligned
/// window of this many rows that holds it, so neighbouring measurements share it.
const DENSE_ROWS: u32 = 64;

/// Remembered bytes charged per Dense chunk beyond its rows: the chunk record and its
/// share of the summary tree (two nodes per leaf).
const DENSE_CHUNK_BYTES: usize = size_of::<Chunk>() + 2 * size_of::<Summary>();

/// Remembered bytes charged per Dense row: its extent and its state.
const DENSE_ROW_BYTES: usize = size_of::<f32>() + size_of::<RowState>();

// Per-thread, so parallel tests cannot see each other's work.
#[cfg(test)]
thread_local! {
    static TREE_VISITS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    static CHUNK_STEPS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    static ROW_STEPS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    static HUNK_PROBES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    static EXTENT_PASSES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Chunk steps and `set_extents` calls on this test thread so far, for renderer tests.
#[cfg(test)]
pub(super) fn work_counters() -> (usize, usize) {
    (
        CHUNK_STEPS.with(std::cell::Cell::get),
        EXTENT_PASSES.with(std::cell::Cell::get),
    )
}

#[cfg(test)]
fn count(counter: &'static std::thread::LocalKey<std::cell::Cell<usize>>, amount: usize) {
    counter.with(|cell| cell.set(cell.get() + amount));
}

/// Why an edit or query of a [`LogicalRows`] was rejected. A rejected call leaves the
/// index exactly as it was.
#[derive(Clone, Copy, Debug, PartialEq, thiserror::Error)]
pub(super) enum LogicalRowsError {
    /// A row at or past the logical count.
    #[error("logical row {row} is outside the list's {count} rows")]
    RowOutOfRange {
        /// The rejected row.
        row: u32,
        /// The logical count at the time of the call.
        count: u32,
    },
    /// A count, or a splice result, above [`MAX_LOGICAL_ROWS`].
    #[error("{count} logical rows exceed the cap of {MAX_LOGICAL_ROWS}")]
    TooManyRows {
        /// The count that would have resulted.
        count: u64,
    },
    /// An extent or estimate that is not finite or not within `[0, MAX_MAGNITUDE]`.
    #[error("extent {extent} is not finite or not within [0, {MAX_MAGNITUDE}]")]
    InvalidExtent {
        /// The rejected value.
        extent: f64,
    },
    /// Collapse edits must name distinct rows in ascending order.
    #[error("collapse edits are not strictly ascending")]
    CollapseNotAscending,
    /// Batched measurements must name distinct rows in ascending order.
    #[error("measured extents are not strictly ascending")]
    ExtentsNotAscending,
    /// A splice that neither removes nor inserts.
    #[error("splice {splice} neither removes nor inserts rows")]
    EmptySplice {
        /// Position of the splice in the commit.
        splice: usize,
    },
    /// A splice that starts before the end of the previous splice's insertion.
    #[error("splice {splice} starts before the end of the previous splice")]
    SpliceNotAscending {
        /// Position of the splice in the commit.
        splice: usize,
    },
    /// A splice whose removal passes the running count.
    #[error("splice {splice} removes rows past the running count")]
    SpliceOutOfRange {
        /// Position of the splice in the commit.
        splice: usize,
    },
    /// A row range that is inverted or ends past the logical count.
    #[error("row range {first}..{end} is not within the list's {count} rows")]
    RangeOutOfRange {
        /// The range's first row.
        first: u32,
        /// The range's end, exclusive.
        end: u32,
        /// The logical count at the time of the call.
        count: u32,
    },
}

/// A logical row index, stable across mount and unmount; only splices renumber rows.
/// The type is crate-visible only because accessibility action targets carry it; its
/// index stays private to the renderer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct LogicalRow(pub(super) u32);

/// One edit of the logical order, applied to the running count. `at` is in the
/// coordinates after every earlier splice of the same commit and must be at least
/// the previous splice's `at + insert`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Splice {
    /// First affected row.
    pub(super) at: u32,
    /// Rows removed at `at`.
    pub(super) remove: u32,
    /// Never-measured rows inserted at `at`.
    pub(super) insert: u32,
}

/// What the index holds for one row.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct RowInfo {
    /// False for a collapsed (mounted hidden) row, which takes no space and no gap.
    pub(super) visible: bool,
    /// Remembered extent, or the current estimate when none is remembered. A
    /// collapsed row keeps it for when it is uncollapsed.
    pub(super) extent: f64,
    /// Whether `extent` is a remembered measurement rather than the estimate.
    pub(super) remembered: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RowState {
    Unknown,
    Measured,
    CollapsedUnknown,
    CollapsedMeasured,
}

impl RowState {
    fn visible(self) -> bool {
        matches!(self, Self::Unknown | Self::Measured)
    }

    fn measured(self) -> bool {
        matches!(self, Self::Measured | Self::CollapsedMeasured)
    }

    fn with(measured: bool, collapsed: bool) -> Self {
        match (measured, collapsed) {
            (false, false) => Self::Unknown,
            (true, false) => Self::Measured,
            (false, true) => Self::CollapsedUnknown,
            (true, true) => Self::CollapsedMeasured,
        }
    }

    /// Layout extent: zero when collapsed, the estimate when never measured.
    fn extent(self, remembered: f32, estimate: f64) -> f64 {
        match self {
            Self::Unknown => estimate,
            Self::Measured => f64::from(remembered),
            Self::CollapsedUnknown | Self::CollapsedMeasured => 0.0,
        }
    }
}

/// Counts and measured sum of a run of rows. Counts fit u32 because the logical count
/// is at most 2^24. The estimate is applied at query time, never stored, so changing
/// it touches no summary.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Summary {
    rows: u32,
    /// Rows that are not collapsed; each carries one gap.
    visible: u32,
    /// Visible rows that take the estimate.
    unknown: u32,
    /// Sum of the visible measured rows' extents.
    measured_sum: f64,
}

impl Summary {
    fn uniform(count: u32) -> Self {
        Self {
            rows: count,
            visible: count,
            unknown: count,
            measured_sum: 0.0,
        }
    }

    fn combine(self, right: Self) -> Self {
        Self {
            rows: self.rows + right.rows,
            visible: self.visible + right.visible,
            unknown: self.unknown + right.unknown,
            measured_sum: self.measured_sum + right.measured_sum,
        }
    }

    fn extent(self, estimate: f64) -> f64 {
        self.measured_sum + f64::from(self.unknown) * estimate
    }

    /// Extent plus one gap after every visible row, as `RowIndex` charges gaps.
    fn points(self, estimate: f64, gap: f64) -> f64 {
        self.extent(estimate) + f64::from(self.visible) * gap
    }

    /// Whether some row of the run has a positive layout extent.
    fn positive(self, estimate: f64) -> bool {
        self.measured_sum > 0.0 || (self.unknown > 0 && estimate > 0.0)
    }
}

/// Up to [`DENSE_ROWS`] rows with per-row state. Invariants, upheld by every method:
/// `1 <= len <= DENSE_ROWS`, both slices have `len` entries, an Unknown row's stored
/// extent is 0, and `summary` is recomputed from the rows after every change, never
/// adjusted by deltas, so rounding cannot accumulate across edits.
#[derive(Clone, Debug)]
struct DenseRows {
    extents: Box<[f32]>,
    states: Box<[RowState]>,
    summary: Summary,
}

impl DenseRows {
    fn new(extents: Box<[f32]>, states: Box<[RowState]>) -> Self {
        debug_assert_eq!(extents.len(), states.len());
        debug_assert!((1..=DENSE_ROWS as usize).contains(&states.len()));
        let mut rows = Self {
            extents,
            states,
            summary: Summary::default(),
        };
        rows.summarize();
        rows
    }

    fn unknown(count: u32) -> Self {
        let len = count as usize;
        Self::new(
            vec![0.0; len].into_boxed_slice(),
            vec![RowState::Unknown; len].into_boxed_slice(),
        )
    }

    fn summarize(&mut self) {
        #[cfg(test)]
        count(&ROW_STEPS, self.states.len());
        let mut summary = Summary {
            rows: self.len(),
            ..Summary::default()
        };
        for (&state, &extent) in self.states.iter().zip(self.extents.iter()) {
            if state.visible() {
                summary.visible += 1;
                if state.measured() {
                    summary.measured_sum += f64::from(extent);
                } else {
                    summary.unknown += 1;
                }
            }
        }
        self.summary = summary;
    }

    fn len(&self) -> u32 {
        u32::try_from(self.states.len()).unwrap_or_else(|_| unreachable!("at most 64 rows"))
    }

    /// Whether every row is Unknown, so the chunk says no more than a Uniform run.
    fn uninformative(&self) -> bool {
        self.summary.unknown == self.summary.rows
    }

    fn pinned(&self) -> bool {
        self.summary.visible != self.summary.rows
    }

    // Callers pass offsets below `len`, from a located row or a bounded scan.
    #[allow(clippy::indexing_slicing)]
    fn row(&self, offset: u32) -> (RowState, f32) {
        let offset = offset as usize;
        debug_assert!(offset < self.states.len());
        (self.states[offset], self.extents[offset])
    }

    // Same offset invariant as `row`.
    #[allow(clippy::indexing_slicing)]
    fn set(&mut self, offset: u32, state: RowState, extent: f32) {
        let offset = offset as usize;
        debug_assert!(offset < self.states.len());
        self.states[offset] = state;
        self.extents[offset] = if state.measured() { extent } else { 0.0 };
        self.summarize();
    }

    // `0 < at < len`, so both halves keep at least one row.
    #[allow(clippy::indexing_slicing)]
    fn split(&self, at: u32) -> (Self, Self) {
        let at = at as usize;
        debug_assert!(at > 0 && at < self.states.len());
        (
            Self::new(self.extents[..at].into(), self.states[..at].into()),
            Self::new(self.extents[at..].into(), self.states[at..].into()),
        )
    }

    fn concat(&self, right: &Self) -> Self {
        debug_assert!(self.len() + right.len() <= DENSE_ROWS);
        Self::new(
            self.extents
                .iter()
                .chain(right.extents.iter())
                .copied()
                .collect(),
            self.states
                .iter()
                .chain(right.states.iter())
                .copied()
                .collect(),
        )
    }

    fn remembered_bytes(&self) -> usize {
        DENSE_CHUNK_BYTES + self.states.len() * DENSE_ROW_BYTES
    }

    /// Start and layout extent of each row in order from `base`. Seek, start and end
    /// all read positions from this one walk, so their arithmetic is bit-identical.
    fn walk(&self, base: f64, estimate: f64, gap: f64) -> impl Iterator<Item = (f64, f64)> + '_ {
        let mut position = base;
        self.states
            .iter()
            .zip(self.extents.iter())
            .map(move |(&state, &remembered)| {
                #[cfg(test)]
                count(&ROW_STEPS, 1);
                let start = position;
                let extent = state.extent(remembered, estimate);
                if state.visible() {
                    position = start + extent + gap;
                }
                (start, extent)
            })
    }
}

#[derive(Clone, Debug)]
enum Chunk {
    /// Never-measured, uncollapsed rows; at least one.
    Uniform {
        count: u32,
    },
    Dense(DenseRows),
}

impl Chunk {
    fn rows(&self) -> u32 {
        match self {
            Self::Uniform { count } => *count,
            Self::Dense(rows) => rows.len(),
        }
    }

    fn summary(&self) -> Summary {
        match self {
            Self::Uniform { count } => Summary::uniform(*count),
            Self::Dense(rows) => rows.summary,
        }
    }

    /// `0 < at < rows`.
    fn split(self, at: u32) -> (Self, Self) {
        debug_assert!(at > 0 && at < self.rows());
        match self {
            Self::Uniform { count } => (
                Self::Uniform { count: at },
                Self::Uniform { count: count - at },
            ),
            Self::Dense(rows) => {
                let (left, right) = rows.split(at);
                (Self::Dense(left), Self::Dense(right))
            }
        }
    }

    fn remembered_bytes(&self) -> usize {
        match self {
            Self::Uniform { .. } => 0,
            Self::Dense(rows) => rows.remembered_bytes(),
        }
    }

    /// Whether eviction may forget this chunk: Dense with no collapsed row, since a
    /// collapsed row is state of a mounted row rather than a remembered extent.
    fn evictable(&self) -> bool {
        matches!(self, Self::Dense(rows) if !rows.pinned())
    }
}

/// Position of a chunk in logical order; a distinct index space from logical rows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ChunkPosition(usize);

/// Builds a normalized chunk vector: no empty chunk, no all-Unknown Dense chunk, no
/// two adjacent Uniform chunks, and no two adjacent Dense chunks that fit in one.
/// Chunks pushed in order merge with the last one, so a pass costs O(pushes) chunk
/// moves plus O(64) row copies per merge or split.
struct ChunkBuilder {
    chunks: Vec<Chunk>,
}

impl ChunkBuilder {
    fn with_capacity(capacity: usize) -> Self {
        Self {
            chunks: Vec::with_capacity(capacity),
        }
    }

    fn push(&mut self, chunk: Chunk) {
        #[cfg(test)]
        count(&CHUNK_STEPS, 1);
        let chunk = match chunk {
            Chunk::Dense(rows) if rows.uninformative() => Chunk::Uniform { count: rows.len() },
            chunk => chunk,
        };
        if chunk.rows() == 0 {
            return;
        }
        match (self.chunks.last_mut(), chunk) {
            (Some(Chunk::Uniform { count }), Chunk::Uniform { count: more }) => *count += more,
            (Some(Chunk::Dense(last)), Chunk::Dense(rows))
                if last.len() + rows.len() <= DENSE_ROWS =>
            {
                *last = last.concat(&rows);
            }
            (_, chunk) => self.chunks.push(chunk),
        }
    }
}

/// Consumes an old chunk vector front to back for a one-pass rebuild.
struct ChunkSource {
    chunks: std::vec::IntoIter<Chunk>,
    head: Option<Chunk>,
}

impl ChunkSource {
    fn new(chunks: Vec<Chunk>) -> Self {
        Self {
            chunks: chunks.into_iter(),
            head: None,
        }
    }

    /// Next `rows` rows, whole chunks moved and at most one split; callers have checked
    /// that the source holds them.
    fn take(&mut self, mut rows: u32, mut sink: impl FnMut(Chunk)) {
        while rows > 0 {
            #[cfg(test)]
            count(&CHUNK_STEPS, 1);
            let chunk = self
                .head
                .take()
                .or_else(|| self.chunks.next())
                .unwrap_or_else(|| unreachable!("splices are validated against the count"));
            if chunk.rows() <= rows {
                rows -= chunk.rows();
                sink(chunk);
            } else {
                let (left, right) = chunk.split(rows);
                rows = 0;
                sink(left);
                self.head = Some(right);
            }
        }
    }

    fn rest(self) -> impl Iterator<Item = Chunk> {
        self.head.into_iter().chain(self.chunks)
    }
}

/// The chunk vector and a complete binary summary tree over it, with chunk `k` at leaf
/// `capacity + k`; slot zero and the leaves past the last chunk hold empty summaries.
/// Every method keeps each leaf equal to its chunk's summary and each internal node
/// equal to the combination of its children, recomputed rather than adjusted.
#[derive(Clone, Debug)]
struct ChunkStore {
    chunks: Vec<Chunk>,
    nodes: Vec<Summary>,
    capacity: usize,
    remembered_bytes: usize,
}

impl ChunkStore {
    // Leaves are written before the reverse pass, and every internal node's children
    // lie below 2 * capacity.
    #[allow(clippy::indexing_slicing)]
    fn new(chunks: Vec<Chunk>) -> Self {
        let capacity = chunks.len().max(1).next_power_of_two();
        let mut nodes = vec![Summary::default(); capacity * 2];
        let mut remembered_bytes = 0;
        for (position, chunk) in chunks.iter().enumerate() {
            nodes[capacity + position] = chunk.summary();
            remembered_bytes += chunk.remembered_bytes();
        }
        for cursor in (1..capacity).rev() {
            nodes[cursor] = nodes[cursor * 2].combine(nodes[cursor * 2 + 1]);
        }
        Self {
            chunks,
            nodes,
            capacity,
            remembered_bytes,
        }
    }

    // Cursors start at the root or a valid leaf and stay below 2 * capacity.
    #[allow(clippy::indexing_slicing)]
    fn node(&self, cursor: usize) -> Summary {
        debug_assert!(cursor > 0 && cursor < self.nodes.len());
        #[cfg(test)]
        count(&TREE_VISITS, 1);
        self.nodes[cursor]
    }

    fn root(&self) -> Summary {
        self.node(1)
    }

    // Positions come from a tree descent bounded by the chunk count.
    #[allow(clippy::indexing_slicing)]
    fn chunk(&self, position: ChunkPosition) -> &Chunk {
        debug_assert!(position.0 < self.chunks.len());
        &self.chunks[position.0]
    }

    /// Changes one Dense chunk in place and recomputes its leaf-to-root path.
    // Same position invariant as `chunk`; a leaf's ancestors are all in storage.
    #[allow(clippy::indexing_slicing)]
    fn update_dense(&mut self, position: ChunkPosition, edit: impl FnOnce(&mut DenseRows)) {
        let Chunk::Dense(rows) = &mut self.chunks[position.0] else {
            unreachable!("callers densify before editing a row in place")
        };
        edit(rows);
        let mut cursor = self.capacity + position.0;
        self.nodes[cursor] = rows.summary;
        while cursor > 1 {
            cursor /= 2;
            self.nodes[cursor] = self.nodes[cursor * 2].combine(self.nodes[cursor * 2 + 1]);
        }
    }

    fn take_chunks(&mut self) -> Vec<Chunk> {
        let chunks = std::mem::take(&mut self.chunks);
        *self = Self::new(Vec::new());
        chunks
    }
}

/// Where a row lies: its chunk, its offset in it, and the summary of every chunk
/// before it, combined in tree order so all queries agree bit for bit.
#[derive(Clone, Copy)]
struct Located {
    position: ChunkPosition,
    offset: u32,
    before: Summary,
}

/// Native logical index of one windowed list. See the module documentation for how a
/// row's extent is chosen. Geometry follows `RowIndex`: f64 sums, a gap after every
/// visible row, collapsed rows take neither space nor gap, and `total` alone caps.
///
/// Costs, for C chunks and S splices: queries O(log C + 64); a measurement or collapse
/// in a Dense chunk O(64 + log C) and the first one in a Uniform run O(C), which
/// `set_extents` and `set_collapsed_many` pay once per batch rather than per row; a commit's
/// splices O(C + S·64); an estimate change O(1); a cap enforcement O(C). C stays
/// O(remembered rows / 64 + live splice points + 1).
#[derive(Clone, Debug)]
pub(super) struct LogicalRows {
    store: ChunkStore,
    estimate: f64,
}

impl LogicalRows {
    /// `count` never-measured rows taking `estimate`, in one chunk.
    pub(super) fn new(count: u32, estimate: f64) -> Result<Self, LogicalRowsError> {
        if count > MAX_LOGICAL_ROWS {
            return Err(LogicalRowsError::TooManyRows {
                count: u64::from(count),
            });
        }
        let estimate = valid_extent(estimate)?;
        let chunks = if count == 0 {
            Vec::new()
        } else {
            vec![Chunk::Uniform { count }]
        };
        Ok(Self {
            store: ChunkStore::new(chunks),
            estimate,
        })
    }

    /// Logical row count.
    pub(super) fn count(&self) -> u32 {
        self.store.root().rows
    }

    /// Rows that are not collapsed.
    pub(super) fn visible_count(&self) -> u32 {
        self.store.root().visible
    }

    /// Extent of every row with no remembered measurement.
    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "the renderer reads its declared estimate from config"
        )
    )]
    pub(super) fn estimate(&self) -> f64 {
        self.estimate
    }

    /// Replaces the estimate in O(1); no chunk or summary stores it.
    pub(super) fn set_estimate(&mut self, estimate: f64) -> Result<(), LogicalRowsError> {
        self.estimate = valid_extent(estimate)?;
        Ok(())
    }

    /// Bytes held for remembered extents and collapsed rows, as charged against
    /// [`LIST_REMEMBERED_BYTES`] and, later, a surface-wide budget.
    pub(super) fn remembered_bytes(&self) -> usize {
        self.store.remembered_bytes
    }

    fn check_row(&self, row: LogicalRow) -> Result<(), LogicalRowsError> {
        let count = self.count();
        if row.0 < count {
            Ok(())
        } else {
            Err(LogicalRowsError::RowOutOfRange { row: row.0, count })
        }
    }

    /// Descends by row counts; `row` is below the count.
    fn locate(&self, row: LogicalRow) -> Located {
        debug_assert!(row.0 < self.count());
        let mut remaining = row.0;
        let mut before = Summary::default();
        let mut cursor = 1;
        while cursor < self.store.capacity {
            cursor *= 2;
            let left = self.store.node(cursor);
            if remaining >= left.rows {
                remaining -= left.rows;
                before = before.combine(left);
                cursor += 1;
            }
        }
        Located {
            position: ChunkPosition(cursor - self.store.capacity),
            offset: remaining,
            before,
        }
    }

    /// State and stored extent of a located row.
    fn located_row(&self, located: Located) -> (RowState, f32) {
        match self.store.chunk(located.position) {
            Chunk::Uniform { .. } => (RowState::Unknown, 0.0),
            Chunk::Dense(rows) => rows.row(located.offset),
        }
    }

    /// Window walk over logical rows `rows`, with `binding` saying which are mounted:
    /// `Mounted` per mounted row and one `Placeholder` per maximal unmounted stretch,
    /// in O(log R + runs inside the range + mounted rows yielded) for R runs; see
    /// [`Spans`]. `binding` must bind this index's declaration (equal counts).
    ///
    /// Placeholders hold only rows that take their remembered extent or the
    /// estimate: collapse is known only while a row is mounted, so the renderer
    /// uncollapses every row it unmounts (design §1.2) and a collapsed row is always
    /// mounted. A placeholder's box is `start(first)..end(first + count - 1)`, which
    /// would still charge a stray collapsed row zero, as the index does.
    pub(super) fn spans<'binding>(
        &self,
        binding: &'binding RunBinding,
        rows: std::ops::Range<LogicalRow>,
    ) -> Result<Spans<'binding>, LogicalRowsError> {
        debug_assert_eq!(binding.count(), self.count());
        let count = self.count();
        if rows.start > rows.end || rows.end.0 > count {
            return Err(LogicalRowsError::RangeOutOfRange {
                first: rows.start.0,
                end: rows.end.0,
                count,
            });
        }
        Ok(binding.spans_within(rows.start, rows.end))
    }

    /// What the index holds for `row`.
    pub(super) fn row_info(&self, row: LogicalRow) -> Result<RowInfo, LogicalRowsError> {
        self.check_row(row)?;
        let (state, remembered) = self.located_row(self.locate(row));
        Ok(RowInfo {
            visible: state.visible(),
            extent: if state.measured() {
                f64::from(remembered)
            } else {
                self.estimate
            },
            remembered: state.measured(),
        })
    }

    /// Visible rows strictly before `row`, whether or not it is collapsed.
    pub(super) fn rank(&self, row: LogicalRow) -> Result<u32, LogicalRowsError> {
        self.check_row(row)?;
        let located = self.locate(row);
        let within = match self.store.chunk(located.position) {
            Chunk::Uniform { .. } => located.offset,
            Chunk::Dense(rows) => (0..located.offset)
                .map(|offset| u32::from(rows.row(offset).0.visible()))
                .sum(),
        };
        Ok(located.before.visible + within)
    }

    /// The row with `rank` visible rows before it, or None at or past the visible count.
    pub(super) fn select(&self, rank: u32) -> Option<LogicalRow> {
        if rank >= self.visible_count() {
            return None;
        }
        let mut remaining = rank;
        let mut rows_before = 0;
        let mut cursor = 1;
        while cursor < self.store.capacity {
            cursor *= 2;
            let left = self.store.node(cursor);
            if remaining >= left.visible {
                remaining -= left.visible;
                rows_before += left.rows;
                cursor += 1;
            }
        }
        let within = match self
            .store
            .chunk(ChunkPosition(cursor - self.store.capacity))
        {
            Chunk::Uniform { .. } => remaining,
            Chunk::Dense(rows) => (0..rows.len())
                .filter(|&offset| rows.row(offset).0.visible())
                .nth(remaining as usize)
                .unwrap_or_else(|| unreachable!("the descent chose a chunk with this rank")),
        };
        Some(LogicalRow(rows_before + within))
    }

    fn base(&self, before: Summary, gap: f64, padding_start: f64) -> f64 {
        padding_start + before.points(self.estimate, gap)
    }

    fn uniform_start(&self, base: f64, offset: u32, gap: f64) -> f64 {
        base + f64::from(offset) * (self.estimate + gap)
    }

    /// Start and layout extent of a located row.
    fn located_geometry(&self, located: Located, gap: f64, padding_start: f64) -> (f64, f64) {
        let base = self.base(located.before, gap, padding_start);
        match self.store.chunk(located.position) {
            Chunk::Uniform { .. } => (self.uniform_start(base, located.offset, gap), self.estimate),
            Chunk::Dense(rows) => rows
                .walk(base, self.estimate, gap)
                .nth(located.offset as usize)
                .unwrap_or_else(|| unreachable!("a located offset is inside its chunk")),
        }
    }

    /// Uncapped logical start of `row`.
    pub(super) fn start(
        &self,
        row: LogicalRow,
        gap: f64,
        padding_start: f64,
    ) -> Result<f64, LogicalRowsError> {
        self.check_row(row)?;
        Ok(self
            .located_geometry(self.locate(row), gap, padding_start)
            .0)
    }

    /// Uncapped logical end of `row`; a collapsed row ends where it starts.
    pub(super) fn end(
        &self,
        row: LogicalRow,
        gap: f64,
        padding_start: f64,
    ) -> Result<f64, LogicalRowsError> {
        self.check_row(row)?;
        let (start, extent) = self.located_geometry(self.locate(row), gap, padding_start);
        Ok(start + extent)
    }

    /// Content length with padding, capped at `MAX_MAGNITUDE` as `RowIndex::total`.
    pub(super) fn total(&self, gap: f64, padding_start: f64, padding_end: f64) -> f64 {
        let root = self.store.root();
        (padding_start
            + padding_end
            + root.extent(self.estimate)
            + f64::from(root.visible.saturating_sub(1)) * gap)
            .min(MAX_MAGNITUDE)
    }

    /// First positive row whose end is strictly after `offset`, or None after all rows,
    /// with `RowIndex::seek` semantics: an offset in a gap or on zero rows selects the
    /// following positive row.
    pub(super) fn seek(&self, offset: f64, gap: f64, padding_start: f64) -> Option<LogicalRow> {
        if offset.is_nan() || !self.store.root().positive(self.estimate) {
            return None;
        }
        let mut before = Summary::default();
        let mut cursor = 1;
        while cursor < self.store.capacity {
            cursor *= 2;
            let left = self.store.node(cursor);
            let through_left = before.combine(left);
            if left.visible == 0 || self.base(through_left, gap, padding_start) <= offset {
                before = through_left;
                cursor += 1;
            }
        }
        let position = ChunkPosition(cursor - self.store.capacity);
        if position.0 >= self.store.chunks.len() {
            return None;
        }
        let base = self.base(before, gap, padding_start);
        if let Some(within) = self.seek_in_chunk(position, base, offset, gap) {
            return Some(LogicalRow(before.rows + within));
        }
        // The chunk's charged interval ended in a gap or zero rows; rounding between
        // its row walk and its summary can land here too.
        let (next, rows_before) = self.positive_chunk(position, true)?;
        Some(LogicalRow(rows_before + self.edge_positive(next, true)))
    }

    fn seek_in_chunk(
        &self,
        position: ChunkPosition,
        base: f64,
        offset: f64,
        gap: f64,
    ) -> Option<u32> {
        match self.store.chunk(position) {
            Chunk::Uniform { count: rows } => {
                if self.estimate <= 0.0 {
                    return None;
                }
                // The same formula `start` uses, so seek and start agree at every
                // boundary. Correctly rounded products and sums are monotone, so it
                // never decreases in `row`.
                let after = |row: u32| {
                    #[cfg(test)]
                    count(&ROW_STEPS, 1);
                    self.uniform_start(base, row, gap) + self.estimate > offset
                };
                let guess = (offset - base - self.estimate) / (self.estimate + gap);
                let row = if guess < 0.0 {
                    0
                } else {
                    floor_rows(guess, *rows).saturating_add(1).min(*rows)
                };
                // The guess is usually exact. When `estimate + gap` is below an ulp of
                // `base`, runs of rows round to one end and the guess can be off by
                // most of the chunk, so the correction is a binary search.
                let found = if row > 0 && after(row - 1) {
                    first_after(0, row - 1, after)
                } else if row < *rows && !after(row) {
                    first_after(row + 1, *rows, after)
                } else {
                    row
                };
                (found < *rows).then_some(found)
            }
            Chunk::Dense(rows) => rows
                .walk(base, self.estimate, gap)
                .zip(0..)
                .find(|&((start, extent), _)| extent > 0.0 && start + extent > offset)
                .map(|(_, offset)| offset),
        }
    }

    /// Nearest chunk strictly after (or before) `position` with a positive row, and
    /// the rows before it. O(log C).
    fn positive_chunk(&self, position: ChunkPosition, after: bool) -> Option<(ChunkPosition, u32)> {
        let estimate = self.estimate;
        let mut cursor = self.store.capacity + position.0;
        while cursor > 1 {
            let sibling = cursor ^ 1;
            if (sibling > cursor) == after && self.store.node(sibling).positive(estimate) {
                cursor = sibling;
                while cursor < self.store.capacity {
                    let preferred = cursor * 2 + usize::from(!after);
                    cursor = if self.store.node(preferred).positive(estimate) {
                        preferred
                    } else {
                        preferred ^ 1
                    };
                }
                let found = ChunkPosition(cursor - self.store.capacity);
                return Some((found, self.rows_before(cursor)));
            }
            cursor /= 2;
        }
        None
    }

    /// Rows in every leaf before tree `leaf`.
    fn rows_before(&self, leaf: usize) -> u32 {
        let mut cursor = leaf;
        let mut rows = 0;
        while cursor > 1 {
            if cursor & 1 == 1 {
                rows += self.store.node(cursor - 1).rows;
            }
            cursor /= 2;
        }
        rows
    }

    /// Offset of the first (or last) positive row of a chunk known to have one.
    fn edge_positive(&self, position: ChunkPosition, first: bool) -> u32 {
        match self.store.chunk(position) {
            Chunk::Uniform { count } => {
                if first {
                    0
                } else {
                    count - 1
                }
            }
            Chunk::Dense(rows) => {
                let positive = |&offset: &u32| self.positive_row(rows, offset);
                let found = if first {
                    (0..rows.len()).find(positive)
                } else {
                    (0..rows.len()).rev().find(positive)
                };
                found.unwrap_or_else(|| unreachable!("the summary has a positive row"))
            }
        }
    }

    fn positive_row(&self, rows: &DenseRows, offset: u32) -> bool {
        let (state, remembered) = rows.row(offset);
        state.extent(remembered, self.estimate) > 0.0
    }

    /// Nearest positive row strictly after (or before) `row`, in O(log C + 64).
    pub(super) fn positive_neighbor(
        &self,
        row: LogicalRow,
        after: bool,
    ) -> Result<Option<LogicalRow>, LogicalRowsError> {
        self.check_row(row)?;
        let located = self.locate(row);
        let chunk_start = located.before.rows;
        let within = match self.store.chunk(located.position) {
            Chunk::Uniform { count } => {
                let neighbor = if after {
                    located
                        .offset
                        .checked_add(1)
                        .filter(|&offset| offset < *count)
                } else {
                    located.offset.checked_sub(1)
                };
                neighbor.filter(|_| self.estimate > 0.0)
            }
            Chunk::Dense(rows) => {
                let positive = |&offset: &u32| self.positive_row(rows, offset);
                if after {
                    (located.offset + 1..rows.len()).find(positive)
                } else {
                    (0..located.offset).rev().find(positive)
                }
            }
        };
        if let Some(offset) = within {
            return Ok(Some(LogicalRow(chunk_start + offset)));
        }
        Ok(self
            .positive_chunk(located.position, after)
            .map(|(position, rows_before)| {
                LogicalRow(rows_before + self.edge_positive(position, after))
            }))
    }

    /// Last positive row, in O(log C + 64).
    pub(super) fn last_positive(&self) -> Option<LogicalRow> {
        let estimate = self.estimate;
        if !self.store.root().positive(estimate) {
            return None;
        }
        let mut cursor = 1;
        while cursor < self.store.capacity {
            let right = cursor * 2 + 1;
            cursor = if self.store.node(right).positive(estimate) {
                right
            } else {
                right - 1
            };
        }
        let position = ChunkPosition(cursor - self.store.capacity);
        Some(LogicalRow(
            self.rows_before(cursor) + self.edge_positive(position, false),
        ))
    }

    /// Remembers a measured extent for `row`, rounded to f32 as layout measures. The
    /// first one in a Uniform run densifies the aligned 64-row window around it.
    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "the renderer batches measurements with set_extents"
        )
    )]
    pub(super) fn set_extent(
        &mut self,
        row: LogicalRow,
        extent: f64,
    ) -> Result<(), LogicalRowsError> {
        self.check_row(row)?;
        let extent = to_f32(valid_extent(extent)?);
        self.edit_row(row, |state| RowState::with(true, !state.visible()), extent);
        Ok(())
    }

    /// Collapses (a mounted row became hidden) or restores `row`. Restoring brings
    /// back its remembered extent, or the estimate if it has none.
    pub(super) fn set_collapsed(
        &mut self,
        row: LogicalRow,
        collapsed: bool,
    ) -> Result<(), LogicalRowsError> {
        self.check_row(row)?;
        let located = self.locate(row);
        let (state, remembered) = self.located_row(located);
        if state.visible() != collapsed {
            return Ok(());
        }
        self.edit_row(
            row,
            |state| RowState::with(state.measured(), collapsed),
            remembered,
        );
        Ok(())
    }

    /// Applies sorted, distinct collapse edits atomically in O(C + 64M) chunk
    /// work, avoiding one whole-index rebuild per newly collapsed row. Queries to
    /// discard unchanged edits cost O(M log C); empty edits keep storage untouched.
    pub(super) fn set_collapsed_many(
        &mut self,
        edits: impl IntoIterator<Item = (LogicalRow, bool)>,
    ) -> Result<(), LogicalRowsError> {
        let mut previous = None;
        let mut changed = Vec::new();
        for (row, collapsed) in edits {
            self.check_row(row)?;
            if previous.is_some_and(|previous| previous >= row.0) {
                return Err(LogicalRowsError::CollapseNotAscending);
            }
            previous = Some(row.0);
            if self.row_info(row)?.visible == collapsed {
                changed.push((row, collapsed));
            }
        }
        if changed.is_empty() {
            return Ok(());
        }
        if let [(row, collapsed)] = changed.as_slice() {
            return self.set_collapsed(*row, *collapsed);
        }
        self.edit_windows(changed, |state, extent, collapsed| {
            (RowState::with(state.measured(), collapsed), extent)
        });
        Ok(())
    }

    /// Remembers one measurement pass's extents, each rounded to f32 as `set_extent`
    /// rounds, keeping every row's collapse state. `extents` name distinct rows in
    /// ascending order; every edit is validated before anything changes. When each row
    /// already lies in a Dense chunk the edits apply in place, O(k (64 + log C)) for k
    /// edits; otherwise one merge pass densifies every touched 64-row window, O(C +
    /// 64k). Either way a pass costs at most one rebuild, so measuring M rows first in
    /// order costs O(C + 64M), not one O(C) rebuild per newly touched window.
    pub(super) fn set_extents(
        &mut self,
        extents: &[(LogicalRow, f64)],
    ) -> Result<(), LogicalRowsError> {
        let mut previous = None;
        let mut edits = Vec::with_capacity(extents.len());
        let mut in_place = true;
        for &(row, extent) in extents {
            self.check_row(row)?;
            if previous.is_some_and(|previous| previous >= row.0) {
                return Err(LogicalRowsError::ExtentsNotAscending);
            }
            previous = Some(row.0);
            edits.push((row, to_f32(valid_extent(extent)?)));
            in_place &= matches!(self.store.chunk(self.locate(row).position), Chunk::Dense(_));
        }
        #[cfg(test)]
        count(&EXTENT_PASSES, 1);
        if in_place {
            for (row, extent) in edits {
                self.edit_row(row, |state| RowState::with(true, !state.visible()), extent);
            }
        } else {
            self.edit_windows(edits, |state, _, extent| {
                (RowState::with(true, !state.visible()), extent)
            });
        }
        Ok(())
    }

    /// One merge pass over the chunks that rewrites the aligned 64-row window of every
    /// edited row as a Dense chunk and applies `edit` to each edited row's state and
    /// stored extent: O(C + 64k) chunk work for k sorted, distinct, validated edits.
    fn edit_windows<E>(
        &mut self,
        edits: Vec<(LogicalRow, E)>,
        edit: impl Fn(RowState, f32, E) -> (RowState, f32),
    ) {
        let count = self.count();
        let old = self.store.take_chunks();
        let mut builder = ChunkBuilder::with_capacity(old.len());
        let mut source = ChunkSource::new(old);
        let mut edits = edits.into_iter().peekable();
        let mut copied = 0;
        while let Some(&(row, _)) = edits.peek() {
            let start = row.0 - row.0 % DENSE_ROWS;
            let end = (start + DENSE_ROWS).min(count);
            debug_assert!(start >= copied, "edits are ascending and validated");
            source.take(start - copied, |chunk| builder.push(chunk));
            let mut extents = Vec::new();
            let mut states = Vec::new();
            source.take(end - start, |chunk| {
                for offset in 0..chunk.rows() {
                    let (state, extent) = match &chunk {
                        Chunk::Uniform { .. } => (RowState::Unknown, 0.0),
                        Chunk::Dense(rows) => rows.row(offset),
                    };
                    states.push(state);
                    extents.push(extent);
                }
            });
            let mut dense = DenseRows::new(extents.into_boxed_slice(), states.into_boxed_slice());
            while let Some((row, value)) = edits.next_if(|(row, _)| row.0 < end) {
                let offset = row.0 - start;
                let (state, extent) = dense.row(offset);
                let (state, extent) = edit(state, extent, value);
                dense.set(offset, state, extent);
            }
            builder.push(Chunk::Dense(dense));
            copied = end;
        }
        for chunk in source.rest() {
            builder.push(chunk);
        }
        self.store = ChunkStore::new(builder.chunks);
    }

    fn edit_row(&mut self, row: LogicalRow, state: impl Fn(RowState) -> RowState, extent: f32) {
        let located = self.locate(row);
        let uniform = match self.store.chunk(located.position) {
            Chunk::Uniform { count } => Some(*count),
            Chunk::Dense(_) => None,
        };
        match uniform {
            None => self.store.update_dense(located.position, |rows| {
                let next = state(rows.row(located.offset).0);
                rows.set(located.offset, next, extent);
            }),
            Some(count) => {
                let chunk_start = located.before.rows;
                let aligned = row.0 - row.0 % DENSE_ROWS;
                let window_start = aligned.max(chunk_start);
                let window_end = (aligned + DENSE_ROWS).min(chunk_start + count);
                let mut window = DenseRows::unknown(window_end - window_start);
                window.set(row.0 - window_start, state(RowState::Unknown), extent);
                let pieces = [
                    Chunk::Uniform {
                        count: window_start - chunk_start,
                    },
                    Chunk::Dense(window),
                    Chunk::Uniform {
                        count: chunk_start + count - window_end,
                    },
                ];
                self.replace(located.position, pieces);
            }
        }
    }

    /// Rebuilds with the chunk at `position` replaced by `pieces`, in O(C).
    fn replace(&mut self, position: ChunkPosition, pieces: [Chunk; 3]) {
        let old = self.store.take_chunks();
        let mut builder = ChunkBuilder::with_capacity(old.len() + 2);
        let mut pieces = Some(pieces);
        for (index, chunk) in old.into_iter().enumerate() {
            if index == position.0 {
                for piece in pieces.take().into_iter().flatten() {
                    builder.push(piece);
                }
            } else {
                builder.push(chunk);
            }
        }
        debug_assert!(pieces.is_none(), "the replaced chunk exists");
        self.store = ChunkStore::new(builder.chunks);
    }

    /// Applies one commit's splices in a single merge pass, then rebuilds the tree
    /// once: O(C + S·64). Inserted rows are never measured; removed rows' remembered
    /// extents are dropped. Every splice is validated against the running count before
    /// anything changes. Returns the new count.
    pub(super) fn splice(&mut self, splices: &[Splice]) -> Result<u32, LogicalRowsError> {
        self.apply(&self.validate(splices)?);
        Ok(self.count())
    }

    /// Validates one commit's splices against this index, as [`Self::splice`] does,
    /// and returns how they renumber its rows, in O(S). The index is unchanged.
    pub(super) fn splice_map(&self, splices: &[Splice]) -> Result<SpliceMap, LogicalRowsError> {
        let hunks = self.validate(splices)?;
        let old_count = self.count();
        let (removed, inserted) = hunks
            .iter()
            .fold((0_u64, 0_u64), |(removed, inserted), hunk| {
                (
                    removed + u64::from(hunk.remove),
                    inserted + u64::from(hunk.insert),
                )
            });
        Ok(SpliceMap {
            hunks,
            old_count,
            new_count: narrow(u64::from(old_count) - removed + inserted),
        })
    }

    fn apply(&mut self, edits: &[OldSplice]) {
        if edits.is_empty() {
            return;
        }
        let old = self.store.take_chunks();
        let mut builder = ChunkBuilder::with_capacity(old.len() + 2 * edits.len() + 1);
        let mut source = ChunkSource::new(old);
        let mut copied = 0;
        for edit in edits {
            source.take(edit.old_at - copied, |chunk| builder.push(chunk));
            source.take(edit.remove, drop);
            copied = edit.old_at + edit.remove;
            builder.push(Chunk::Uniform { count: edit.insert });
        }
        for chunk in source.rest() {
            builder.push(chunk);
        }
        self.store = ChunkStore::new(builder.chunks);
    }

    /// Maps each splice into old coordinates. A splice's `at` is at least the previous
    /// `at + insert` in running coordinates, which is the previous removal's end in old
    /// ones, so old ranges come out ascending and disjoint without signed arithmetic.
    fn validate(&self, splices: &[Splice]) -> Result<Vec<OldSplice>, LogicalRowsError> {
        let old_count = u64::from(self.count());
        let mut running = old_count;
        let mut running_cursor = 0_u64;
        let mut old_cursor = 0_u64;
        let mut edits = Vec::with_capacity(splices.len());
        for (index, splice) in splices.iter().enumerate() {
            let (at, remove, insert) = (
                u64::from(splice.at),
                u64::from(splice.remove),
                u64::from(splice.insert),
            );
            if remove == 0 && insert == 0 {
                return Err(LogicalRowsError::EmptySplice { splice: index });
            }
            if at < running_cursor {
                return Err(LogicalRowsError::SpliceNotAscending { splice: index });
            }
            if at + remove > running {
                return Err(LogicalRowsError::SpliceOutOfRange { splice: index });
            }
            let old_at = old_cursor + (at - running_cursor);
            debug_assert!(old_at + remove <= old_count);
            running = running - remove + insert;
            running_cursor = at + insert;
            old_cursor = old_at + remove;
            edits.push(OldSplice {
                old_at: narrow(old_at),
                new_at: splice.at,
                remove: splice.remove,
                insert: splice.insert,
            });
        }
        if running > u64::from(MAX_LOGICAL_ROWS) {
            return Err(LogicalRowsError::TooManyRows { count: running });
        }
        Ok(edits)
    }

    /// Forgets whole Dense chunks, farthest from `viewport` first, until the remembered
    /// bytes are at most `cap`; their rows take the estimate again. Chunks holding a
    /// collapsed row are kept, since that is state of a mounted row. Returns the bytes
    /// freed. O(C): farthest chunks are always at one of the two ends of what remains.
    pub(super) fn enforce_cap(&mut self, viewport: LogicalRow, cap: usize) -> usize {
        let before = self.remembered_bytes();
        if before <= cap {
            return 0;
        }
        let chunks = &self.store.chunks;
        let mut evict = vec![false; chunks.len()];
        let mut bytes = before;
        let (mut left, mut right) = (0, chunks.len());
        let (mut left_start, mut right_end) = (0, self.count());
        // Every index passed below lies in `left..right`, a subrange of the chunks.
        let chunk = |index: usize| {
            chunks
                .get(index)
                .unwrap_or_else(|| unreachable!("eviction cursors stay inside the chunks"))
        };
        let rows = |index: usize| chunk(index).rows();
        let evictable = |index: usize| chunk(index).evictable();
        while bytes > cap {
            while left < right && !evictable(left) {
                left_start += rows(left);
                left += 1;
            }
            while right > left && !evictable(right - 1) {
                right_end -= rows(right - 1);
                right -= 1;
            }
            if left >= right {
                break;
            }
            let left_distance = distance(left_start, left_start + rows(left), viewport.0);
            let right_distance = distance(right_end - rows(right - 1), right_end, viewport.0);
            let chosen = if left_distance >= right_distance {
                left_start += rows(left);
                left += 1;
                left - 1
            } else {
                right_end -= rows(right - 1);
                right -= 1;
                right
            };
            bytes -= chunk(chosen).remembered_bytes();
            *evict
                .get_mut(chosen)
                .unwrap_or_else(|| unreachable!("one eviction flag per chunk")) = true;
        }
        let old = self.store.take_chunks();
        let mut builder = ChunkBuilder::with_capacity(old.len());
        for (chunk, evicted) in old.into_iter().zip(evict) {
            builder.push(if evicted {
                Chunk::Uniform {
                    count: chunk.rows(),
                }
            } else {
                chunk
            });
        }
        self.store = ChunkStore::new(builder.chunks);
        before - self.remembered_bytes()
    }
}

/// A validated splice in both coordinates: it removes old rows `[old_at, old_at +
/// remove)` and inserts new rows `[new_at, new_at + insert)`. A later splice of the
/// same commit starts at or after both ends, so `new_at` is final.
#[derive(Clone, Copy, Debug)]
struct OldSplice {
    old_at: u32,
    new_at: u32,
    remove: u32,
    insert: u32,
}

impl OldSplice {
    fn old_end(self) -> u32 {
        self.old_at + self.remove
    }

    fn new_end(self) -> u32 {
        self.new_at + self.insert
    }

    /// New row of old `row`, which lies after this splice and before the next one.
    fn shift(self, row: u32) -> u32 {
        debug_assert!(row >= self.old_end());
        row - self.old_end() + self.new_end()
    }

    /// Old row of new `row`, which lies after this splice and before the next one.
    fn unshift(self, row: u32) -> u32 {
        debug_assert!(row >= self.new_end());
        row - self.new_end() + self.old_end()
    }
}

/// Where a row of the index before a commit ended up after the commit's splices.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Mapped {
    /// The row survived as this row of the new index.
    Kept(LogicalRow),
    /// A splice removed the row; a move arrives as a removal plus an insertion, so a
    /// moved row is removed too. The nearest surviving rows after and before it, if
    /// any; inserted rows never count.
    Removed {
        /// First surviving row after the removed one.
        next: Option<Survivor>,
        /// Last surviving row before the removed one.
        previous: Option<Survivor>,
    },
}

/// A row that survived a commit's splices, in both coordinates.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Survivor {
    /// The row before the splices.
    pub(super) old: LogicalRow,
    /// The same row after them.
    pub(super) new: LogicalRow,
}

/// Where a row of the index after a commit came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Origin {
    /// It survived from this row of the old index.
    Survived(LogicalRow),
    /// A splice inserted it. The rows just outside that splice's inserted range, in
    /// new coordinates, if they exist; another splice may have inserted them too.
    Inserted {
        /// Row just before the inserted range.
        previous: Option<LogicalRow>,
        /// Row just after the inserted range.
        next: Option<LogicalRow>,
    },
}

/// How one commit's validated splices renumber rows, from
/// [`LogicalRows::splice_map`]. Every query is O(S) for S splices at most, and none
/// depends on the row count.
#[derive(Clone, Debug)]
pub(super) struct SpliceMap {
    /// Ascending, disjoint in both coordinates.
    hunks: Vec<OldSplice>,
    old_count: u32,
    new_count: u32,
}

impl SpliceMap {
    /// Rows before the splices.
    pub(super) fn old_count(&self) -> u32 {
        self.old_count
    }

    /// Rows after the splices.
    pub(super) fn new_count(&self) -> u32 {
        self.new_count
    }

    // Callers pass indices below the hunk count: partition points they bounds-check
    // first, or a neighbour of one.
    #[allow(clippy::indexing_slicing)]
    fn hunk(&self, index: usize) -> OldSplice {
        debug_assert!(index < self.hunks.len());
        #[cfg(test)]
        count(&HUNK_PROBES, 1);
        self.hunks[index]
    }

    /// Hunks wholly before old `row`: an insertion at `row` comes before it. O(log S).
    fn hunks_before_old(&self, row: u32) -> usize {
        self.hunks.partition_point(|hunk| {
            #[cfg(test)]
            count(&HUNK_PROBES, 1);
            hunk.old_end() <= row
        })
    }

    /// Hunks whose inserted rows all lie before new `row`. O(log S).
    fn hunks_before_new(&self, row: u32) -> usize {
        self.hunks.partition_point(|hunk| {
            #[cfg(test)]
            count(&HUNK_PROBES, 1);
            hunk.new_end() <= row
        })
    }

    /// New row of old `row`, given the hunks wholly before it, which leave it in
    /// the gap after the last of them.
    fn shifted(&self, row: u32, before: usize) -> u32 {
        match before.checked_sub(1) {
            None => row,
            Some(last) => self.hunk(last).shift(row),
        }
    }

    /// Where old `row`, below the old count, ended up. O(log S) for a kept row; a
    /// removed one also walks the run of touching splices around it, O(S) at most.
    pub(super) fn map_row(&self, row: LogicalRow) -> Mapped {
        debug_assert!(row.0 < self.old_count);
        let before = self.hunks_before_old(row.0);
        if before >= self.hunks.len() || self.hunk(before).old_at > row.0 {
            return Mapped::Kept(LogicalRow(self.shifted(row.0, before)));
        }
        Mapped::Removed {
            next: self.next_survivor(before),
            previous: self.previous_survivor(before),
        }
    }

    /// First surviving old row after the removal of hunk `removing`. Each hunk is
    /// visited at most once.
    fn next_survivor(&self, removing: usize) -> Option<Survivor> {
        let mut candidate = self.hunk(removing).old_end();
        // Hunks `next..` may still remove or follow the candidate.
        let mut next = removing + 1;
        while candidate < self.old_count {
            if next >= self.hunks.len() {
                break;
            }
            let hunk = self.hunk(next);
            if hunk.old_end() <= candidate {
                // An insertion at the candidate comes before it and shifts it.
                next += 1;
            } else if hunk.old_at <= candidate {
                candidate = hunk.old_end();
                next += 1;
            } else {
                break;
            }
        }
        (candidate < self.old_count).then(|| Survivor {
            old: LogicalRow(candidate),
            new: LogicalRow(self.shifted(candidate, next)),
        })
    }

    /// Last surviving old row before the removal of hunk `removing`. Each hunk is
    /// visited at most once.
    fn previous_survivor(&self, removing: usize) -> Option<Survivor> {
        let mut candidate = self.hunk(removing).old_at.checked_sub(1)?;
        // Hunks `..earlier` may still remove or precede the candidate.
        let mut earlier = removing;
        while let Some(last) = earlier.checked_sub(1) {
            let hunk = self.hunk(last);
            if hunk.old_at > candidate {
                // An insertion right after the candidate comes after it.
                earlier = last;
            } else if hunk.old_end() > candidate {
                candidate = hunk.old_at.checked_sub(1)?;
                earlier = last;
            } else {
                break;
            }
        }
        Some(Survivor {
            old: LogicalRow(candidate),
            new: LogicalRow(self.shifted(candidate, earlier)),
        })
    }

    /// Where new `row`, below the new count, came from. O(log S).
    pub(super) fn origin(&self, row: LogicalRow) -> Origin {
        debug_assert!(row.0 < self.new_count);
        let before = self.hunks_before_new(row.0);
        if before < self.hunks.len() {
            let hunk = self.hunk(before);
            if hunk.new_at <= row.0 {
                return Origin::Inserted {
                    previous: hunk.new_at.checked_sub(1).map(LogicalRow),
                    next: (hunk.new_end() < self.new_count).then_some(LogicalRow(hunk.new_end())),
                };
            }
        }
        Origin::Survived(LogicalRow(match before.checked_sub(1) {
            None => row.0,
            Some(last) => self.hunk(last).unshift(row.0),
        }))
    }
}

// Rows passed in are held by the index by the trait's contract: anchors are captured
// from this index, and splice maps carry them into the new one.
impl ListRows for LogicalRows {
    type Key = LogicalRow;

    fn seek(&self, offset: f64, gap: f64, padding_start: f64) -> Option<LogicalRow> {
        Self::seek(self, offset, gap, padding_start)
    }

    fn last_positive(&self) -> Option<LogicalRow> {
        Self::last_positive(self)
    }

    fn start(&self, key: LogicalRow, gap: f64, padding_start: f64) -> f64 {
        Self::start(self, key, gap, padding_start)
            .unwrap_or_else(|_| unreachable!("callers query rows the index holds"))
    }

    fn end(&self, key: LogicalRow, gap: f64, padding_start: f64) -> f64 {
        Self::end(self, key, gap, padding_start)
            .unwrap_or_else(|_| unreachable!("callers query rows the index holds"))
    }

    fn total(&self, gap: f64, padding_start: f64, padding_end: f64) -> f64 {
        Self::total(self, gap, padding_start, padding_end)
    }

    fn row_info(&self, key: LogicalRow) -> Option<(bool, f64)> {
        Self::row_info(self, key)
            .ok()
            .map(|info| (info.visible, info.extent))
    }

    fn positive_neighbor(&self, key: LogicalRow, after: bool) -> Option<LogicalRow> {
        Self::positive_neighbor(self, key, after)
            .unwrap_or_else(|_| unreachable!("callers query rows the index holds"))
    }

    fn rank(&self, key: LogicalRow) -> usize {
        Self::rank(self, key).unwrap_or_else(|_| unreachable!("callers query rows the index holds"))
            as usize
    }
}

/// Rows between the run `[start, end)` and `viewport`; zero when it holds it.
fn distance(start: u32, end: u32, viewport: u32) -> u32 {
    if viewport < start {
        start - viewport
    } else if viewport >= end {
        viewport + 1 - end
    } else {
        0
    }
}

fn valid_extent(extent: f64) -> Result<f64, LogicalRowsError> {
    if extent.is_finite() && (0.0..=MAX_MAGNITUDE).contains(&extent) {
        Ok(extent)
    } else {
        Err(LogicalRowsError::InvalidExtent { extent })
    }
}

// Validated to [0, 2^24] first; layout measures in f32, so rounding loses nothing it had.
#[allow(clippy::cast_possible_truncation)]
fn to_f32(extent: f64) -> f32 {
    extent as f32
}

/// First row in `low..=high` where the monotone `after` holds, in at most
/// `ceil(log2(high - low + 1))` probes. The caller knows the answer is in range:
/// `after(high)` holds, or `high` is one past the rows.
fn first_after(mut low: u32, mut high: u32, after: impl Fn(u32) -> bool) -> u32 {
    debug_assert!(low <= high);
    while low < high {
        let middle = low + (high - low) / 2;
        if after(middle) {
            high = middle;
        } else {
            low = middle + 1;
        }
    }
    low
}

// Clamped to [0, limit] before the cast, so it neither truncates nor wraps.
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn floor_rows(value: f64, limit: u32) -> u32 {
    debug_assert!(value >= 0.0);
    value.floor().min(f64::from(limit)) as u32
}

fn narrow(value: u64) -> u32 {
    u32::try_from(value).unwrap_or_else(|_| unreachable!("old coordinates are below the old count"))
}

#[cfg(test)]
mod tests;
