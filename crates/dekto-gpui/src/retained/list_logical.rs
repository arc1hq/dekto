//! Logical row index of a windowed list: every row JS could mount, most of which it
//! has not. Rows are run-length chunks under an f64 summary tree, so rows that were
//! never measured cost no per-row storage and one chunk can stand for 2^24 of them.
//! A row's extent, in priority order: collapsed (a mounted hidden row) is 0 with no
//! gap; measured once and not evicted is its remembered extent; otherwise it takes
//! the list-wide estimate, which no chunk stores.
use dekto_core::MAX_MAGNITUDE;
use std::mem::size_of;

use super::list_binding::{RunBinding, Spans};
use super::list_index::ListRows;

mod edit;
mod splice;

pub(super) use splice::{Mapped, Origin, SpliceMap, Survivor};

/// Largest logical row count a windowed list may declare (2^24, the wire count cap).
pub(super) const MAX_LOGICAL_ROWS: u32 = 1 << 24;

/// Remembered-extent budget of one list; see [`LogicalRows::enforce_cap`].
pub(super) const LIST_REMEMBERED_BYTES: usize = 4 << 20;

/// Remembered-extent budget of every windowed list of one surface together.
pub(super) const SURFACE_REMEMBERED_BYTES: usize = 16 << 20;

/// Rows per Dense chunk. A first measurement in a Uniform run densifies the aligned
/// window of this many rows that holds it, so neighbouring measurements share it.
const DENSE_ROWS: u32 = 64;

/// A batch whose edits open at least one fresh window per this many chunks is applied
/// in one merge pass; see [`LogicalRows::merge_pass`].
const MERGE_PASS_RATIO: usize = 16;

/// Bytes one leaf of the chunk store allocates: its slot and its two summary-tree
/// nodes (`nodes` holds two per leaf). Chunks live inline in their slots.
const LEAF_BYTES: usize = size_of::<Option<Chunk>>() + 2 * size_of::<Summary>();

/// Heap bytes of one Dense row: its extent and its state, each in a boxed slice of
/// exactly the chunk's length.
const DENSE_ROW_BYTES: usize = size_of::<f32>() + size_of::<RowState>();

/// Leaves charged per chunk at least, as `RESERVED_LEAVES / RESERVED_PER` = 8/3: the
/// leaves per chunk right after the store grows, so a growth never raises the charge;
/// see [`ChunkStore::charged_bytes`].
const RESERVED_LEAVES: usize = 8;

/// Denominator of the reserved leaves per chunk; see [`RESERVED_LEAVES`].
const RESERVED_PER: usize = 3;

// Per-thread, so parallel tests cannot see each other's work.
#[cfg(any(test, feature = "test-support"))]
thread_local! {
    static TREE_VISITS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    static CHUNK_STEPS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    static SLOT_STEPS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    static STORE_MOVES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    static ROW_STEPS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    static HUNK_PROBES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    static EXTENT_PASSES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    static COPIES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[cfg(feature = "test-support")]
thread_local! {
    static PREFIX_QUERIES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Logical prefix queries, distinct from mounted-index walks and chunk traversal.
#[cfg(feature = "test-support")]
pub(super) fn prefix_queries() -> usize {
    PREFIX_QUERIES.with(std::cell::Cell::get)
}

/// Chunk steps and `set_extents` calls on this test thread so far, for renderer tests.
#[cfg(any(test, feature = "test-support"))]
pub(super) fn work_counters() -> crate::headless::LogicalWork {
    crate::headless::LogicalWork {
        chunk_steps: CHUNK_STEPS.with(std::cell::Cell::get),
        extent_passes: EXTENT_PASSES.with(std::cell::Cell::get),
    }
}

/// Whole-index snapshots (copies) made on this test thread so far, for renderer
/// tests.
#[cfg(test)]
pub(super) fn snapshot_count() -> usize {
    COPIES.with(std::cell::Cell::get)
}

#[cfg(any(test, feature = "test-support"))]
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
    /// A splice map built for an index of another count.
    #[error("a splice map of {map} rows does not apply to an index of {count} rows")]
    SpliceMapCount {
        /// The map's row count before its splices.
        map: u32,
        /// The index's count.
        count: u32,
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
    /// Dense chunks with no collapsed row: what eviction may forget. It fills the
    /// padding after `unknown`, so the summary stays 24 bytes.
    evictable: u32,
    /// Sum of the visible measured rows' extents.
    measured_sum: f64,
}

impl Summary {
    fn uniform(count: u32) -> Self {
        Self {
            rows: count,
            visible: count,
            unknown: count,
            evictable: 0,
            measured_sum: 0.0,
        }
    }

    fn combine(self, right: Self) -> Self {
        Self {
            rows: self.rows + right.rows,
            visible: self.visible + right.visible,
            unknown: self.unknown + right.unknown,
            evictable: self.evictable + right.evictable,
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
        test_count!(ROW_STEPS, self.states.len());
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
        // Eviction may forget a chunk with no collapsed row; a collapsed row is state
        // of a mounted row rather than a remembered extent.
        summary.evictable = u32::from(summary.visible == summary.rows);
        self.summary = summary;
    }

    fn len(&self) -> u32 {
        u32::try_from(self.states.len()).unwrap_or_else(|_| unreachable!("at most 64 rows"))
    }

    /// Whether every row is Unknown, so the chunk says no more than a Uniform run.
    fn uninformative(&self) -> bool {
        self.summary.unknown == self.summary.rows
    }

    #[expect(clippy::indexing_slicing, reason = "callers pass offsets below `len`")]
    fn row(&self, offset: u32) -> (RowState, f32) {
        let offset = offset as usize;
        debug_assert!(offset < self.states.len());
        (self.states[offset], self.extents[offset])
    }

    #[expect(clippy::indexing_slicing, reason = "same offset invariant as `row`")]
    fn set(&mut self, offset: u32, state: RowState, extent: f32) {
        let offset = offset as usize;
        debug_assert!(offset < self.states.len());
        self.states[offset] = state;
        self.extents[offset] = if state.measured() { extent } else { 0.0 };
        self.summarize();
    }

    #[expect(clippy::indexing_slicing, reason = "`0 < at < len`, halves nonempty")]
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

    /// Heap bytes of the rows; the chunk record itself lives in a store leaf.
    fn heap_bytes(&self) -> usize {
        self.states.len() * DENSE_ROW_BYTES
    }

    /// Start and layout extent of each row in order from `base`. Seek, start and end
    /// all read positions from this one walk, so their arithmetic is bit-identical.
    fn walk(&self, base: f64, estimate: f64, gap: f64) -> impl Iterator<Item = (f64, f64)> + '_ {
        let mut position = base;
        self.states
            .iter()
            .zip(self.extents.iter())
            .map(move |(&state, &remembered)| {
                test_count!(ROW_STEPS);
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

    fn heap_bytes(&self) -> usize {
        match self {
            Self::Uniform { .. } => 0,
            Self::Dense(rows) => rows.heap_bytes(),
        }
    }
}

/// A leaf of the chunk store's summary tree, which holds one chunk or none; chunks
/// are in logical order across leaves. A distinct index space from logical rows.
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
        #[cfg(any(test, feature = "test-support"))]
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
            #[cfg(any(test, feature = "test-support"))]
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

/// An aligned run of leaves that is exactly one subtree: `first` is a multiple of
/// `size`, `size` is a power of two, and the run ends at or before the capacity.
#[derive(Clone, Copy, Debug)]
struct Window {
    first: usize,
    size: usize,
}

impl Window {
    fn slots(self) -> std::ops::Range<usize> {
        self.first..self.first + self.size
    }

    /// The window of twice the size that holds this one.
    fn parent(self) -> Self {
        let size = self.size * 2;
        Self {
            first: self.first - self.first % size,
            size,
        }
    }

    /// The other half of [`Self::parent`].
    fn sibling(self) -> Self {
        Self {
            first: self.first ^ self.size,
            size: self.size,
        }
    }
}

/// Chunks in logical order on the leaves of a complete binary summary tree, with
/// empty leaves between them (a packed-memory array): an edit that adds chunks moves
/// only the chunks of one aligned window that still has room, instead of renumbering
/// every later chunk and rebuilding the whole tree. Leaf `k` is `slots[k]` at tree
/// node `capacity + k`; an empty leaf holds the empty summary, so descents by rows,
/// visible rows or positive rows never end on one.
///
/// Every method keeps each leaf equal to its slot's summary and each internal node
/// equal to the combination of its children, recomputed rather than adjusted, and
/// keeps `occupied` and `heap_bytes` equal to what the slots hold. `slots` holds
/// exactly `capacity` leaves and `nodes` exactly `2 · capacity` summaries.
///
/// Density: a rebuild spreads n chunks over the smallest power of two of at least 2n
/// leaves. A window of `size` leaves at height `h` of a tree of height `H` may hold
/// at most `size - size·h / 4H` chunks, so the root fills to 3/4 before it grows, and
/// a store that falls under 1/8 full shrinks. Adding a chunk costs amortized
/// O(log² C) moves; growing and shrinking are O(C) rebuilds at most once per Ω(C)
/// edits.
#[derive(Clone, Debug)]
struct ChunkStore {
    slots: Vec<Option<Chunk>>,
    nodes: Vec<Summary>,
    capacity: usize,
    occupied: usize,
    /// Heap bytes of every Dense chunk's rows.
    heap_bytes: usize,
}

impl ChunkStore {
    /// `chunks`, in order, spread evenly over at least twice as many leaves.
    fn new(chunks: Vec<Chunk>) -> Self {
        let capacity = chunks.len().saturating_mul(2).max(1).next_power_of_two();
        let mut store = Self {
            slots: std::iter::repeat_with(|| None).take(capacity).collect(),
            nodes: vec![Summary::default(); capacity * 2],
            capacity,
            occupied: 0,
            heap_bytes: 0,
        };
        store.lay_out(
            Window {
                first: 0,
                size: capacity,
            },
            chunks,
        );
        store
    }

    #[expect(clippy::indexing_slicing, reason = "cursors stay below 2 * capacity")]
    fn node(&self, cursor: usize) -> Summary {
        debug_assert!(cursor > 0 && cursor < self.nodes.len());
        #[cfg(any(test, feature = "test-support"))]
        count(&TREE_VISITS, 1);
        self.nodes[cursor]
    }

    fn root(&self) -> Summary {
        self.node(1)
    }

    /// The chunk at a leaf, or None for an empty leaf.
    fn get(&self, position: ChunkPosition) -> Option<&Chunk> {
        debug_assert!(position.0 < self.capacity);
        self.slots.get(position.0).and_then(Option::as_ref)
    }

    /// The chunk at an occupied leaf.
    fn chunk(&self, position: ChunkPosition) -> &Chunk {
        self.get(position).unwrap_or_else(|| {
            unreachable!("descents by rows, visible rows or positive rows end on a chunk")
        })
    }

    /// Recomputes every ancestor of tree node `cursor`.
    #[expect(clippy::indexing_slicing, reason = "a node's ancestors are in storage")]
    fn update_ancestors(&mut self, mut cursor: usize) {
        while cursor > 1 {
            cursor /= 2;
            self.nodes[cursor] = self.nodes[cursor * 2].combine(self.nodes[cursor * 2 + 1]);
        }
    }

    /// Changes one Dense chunk in place and recomputes its leaf-to-root path.
    #[expect(
        clippy::indexing_slicing,
        reason = "same position invariant as `chunk`; a leaf's node is in storage"
    )]
    fn update_dense(&mut self, position: ChunkPosition, edit: impl FnOnce(&mut DenseRows)) {
        let Some(Chunk::Dense(rows)) = &mut self.slots[position.0] else {
            unreachable!("callers densify before editing a row in place")
        };
        self.heap_bytes -= rows.heap_bytes();
        edit(rows);
        self.heap_bytes += rows.heap_bytes();
        let cursor = self.capacity + position.0;
        self.nodes[cursor] = rows.summary;
        self.update_ancestors(cursor);
    }

    /// Empties a leaf without touching the tree; callers refill or clear it, with
    /// [`Self::put`] or a window layout, before the store is read again.
    #[expect(clippy::indexing_slicing, reason = "descent positions are leaves")]
    fn take(&mut self, position: ChunkPosition) -> Option<Chunk> {
        let chunk = self.slots[position.0].take()?;
        self.occupied -= 1;
        self.heap_bytes -= chunk.heap_bytes();
        Some(chunk)
    }

    /// Fills an empty leaf with `chunk`, or leaves it empty, and recomputes its
    /// leaf-to-root path.
    #[expect(clippy::indexing_slicing, reason = "same position invariant as `take`")]
    fn put(&mut self, position: ChunkPosition, chunk: Option<Chunk>) {
        test_count!(STORE_MOVES);
        debug_assert!(
            self.slots[position.0].is_none(),
            "callers take before they put"
        );
        let cursor = self.capacity + position.0;
        self.nodes[cursor] = chunk.as_ref().map_or_else(Summary::default, Chunk::summary);
        if let Some(chunk) = &chunk {
            self.occupied += 1;
            self.heap_bytes += chunk.heap_bytes();
        }
        self.slots[position.0] = chunk;
        self.update_ancestors(cursor);
    }

    /// Spreads `chunks` evenly over an empty `window` and recomputes the window's
    /// nodes and their ancestors: O(window + log C).
    #[expect(clippy::indexing_slicing, reason = "window slots and nodes in storage")]
    fn lay_out(&mut self, window: Window, chunks: Vec<Chunk>) {
        let placed = chunks.len();
        debug_assert!(placed <= window.size);
        debug_assert!(self.slots[window.slots()].iter().all(Option::is_none));
        // Chunk `j` goes to leaf `first + floor(j · size / placed)`, stepped without a
        // product so no width can overflow.
        let step = window.size.checked_div(placed).unwrap_or(0);
        let step_remainder = window.size.checked_rem(placed).unwrap_or(0);
        let (mut offset, mut remainder) = (0, 0);
        for chunk in chunks {
            test_count!(STORE_MOVES);
            self.occupied += 1;
            self.heap_bytes += chunk.heap_bytes();
            self.slots[window.first + offset] = Some(chunk);
            offset += step;
            remainder += step_remainder;
            if remainder >= placed {
                offset += 1;
                remainder -= placed;
            }
        }
        test_count!(SLOT_STEPS, window.size);
        for slot in window.slots() {
            self.nodes[self.capacity + slot] = self.slots[slot]
                .as_ref()
                .map_or_else(Summary::default, Chunk::summary);
        }
        let (mut first, mut width) = (self.capacity + window.first, window.size);
        while width > 1 {
            first /= 2;
            width /= 2;
            for cursor in first..first + width {
                self.nodes[cursor] = self.nodes[cursor * 2].combine(self.nodes[cursor * 2 + 1]);
            }
        }
        self.update_ancestors(first);
    }

    /// Chunks of `window` in order, taken out, with `run` in place of the empty leaf
    /// `position` when it lies inside. The window's tree nodes are left stale for a
    /// following [`Self::lay_out`] or rebuild.
    fn drain(&mut self, window: Window, position: ChunkPosition, run: Vec<Chunk>) -> Vec<Chunk> {
        let mut chunks = Vec::with_capacity(window.size.min(self.occupied + run.len()));
        let mut run = Some(run);
        test_count!(SLOT_STEPS, window.size);
        for slot in window.slots() {
            if slot == position.0 {
                chunks.extend(run.take().into_iter().flatten());
            }
            if let Some(chunk) = self.take(ChunkPosition(slot)) {
                test_count!(STORE_MOVES);
                chunks.push(chunk);
            }
        }
        chunks.extend(run.into_iter().flatten());
        chunks
    }

    /// Chunks the store holds, in order, leaving it empty.
    fn take_chunks(&mut self) -> Vec<Chunk> {
        let everything = Window {
            first: 0,
            size: self.capacity,
        };
        let chunks = self.drain(everything, ChunkPosition(self.capacity), Vec::new());
        *self = Self::new(Vec::new());
        chunks
    }

    /// Occupied leaves of `window`.
    fn occupied_in(&self, window: Window) -> usize {
        test_count!(SLOT_STEPS, window.size);
        self.slots
            .get(window.slots())
            .unwrap_or_else(|| unreachable!("windows lie inside the leaves"))
            .iter()
            .filter(|slot| slot.is_some())
            .count()
    }

    /// Most chunks `window`, at `height` levels above the leaves, may hold.
    fn room(&self, window: Window, height: usize) -> usize {
        let tree_height = self.capacity.trailing_zeros() as usize;
        if tree_height == 0 {
            window.size
        } else {
            window.size - window.size * height / (4 * tree_height)
        }
    }

    /// Puts `run`, at least two chunks, in order at the empty leaf `position`: the
    /// smallest window around it with room for them is laid out again, or, when even
    /// the root is too full, the store is rebuilt larger.
    fn insert_run(&mut self, position: ChunkPosition, run: Vec<Chunk>) {
        debug_assert!(run.len() >= 2 && self.get(position).is_none());
        let mut window = Window {
            first: position.0,
            size: 1,
        };
        let (mut held, mut height) = (0, 0);
        loop {
            if held + run.len() <= self.room(window, height) {
                let chunks = self.drain(window, position, run);
                self.lay_out(window, chunks);
                return;
            }
            if window.size >= self.capacity {
                break;
            }
            held += self.occupied_in(window.sibling());
            window = window.parent();
            height += 1;
        }
        let chunks = self.drain(window, position, run);
        *self = Self::new(chunks);
    }

    /// Replaces the chunks at `positions` (ascending occupied leaves with no chunk
    /// between consecutive ones) by `rebuild` of them, in order. Chunks beyond the
    /// leaves freed are inserted at the last one; a store left under 1/8 full is
    /// rebuilt smaller.
    fn rewrite(
        &mut self,
        positions: &[ChunkPosition],
        rebuild: impl FnOnce(Vec<Chunk>) -> Vec<Chunk>,
    ) {
        let taken = positions
            .iter()
            .map(|&position| {
                self.take(position)
                    .unwrap_or_else(|| unreachable!("rewritten leaves hold chunks"))
            })
            .collect();
        let mut chunks = rebuild(taken);
        let Some((&last, leading)) = positions.split_last() else {
            unreachable!("a rewrite names at least one chunk")
        };
        if chunks.len() > positions.len() {
            let run = chunks.split_off(leading.len());
            for (&position, chunk) in leading.iter().zip(chunks) {
                self.put(position, Some(chunk));
            }
            self.insert_run(last, run);
            return;
        }
        let mut chunks = chunks.into_iter();
        for &position in positions {
            self.put(position, chunks.next());
        }
        if self.capacity > 8 && self.occupied * 8 < self.capacity {
            let everything = self.take_chunks();
            *self = Self::new(everything);
        }
    }

    /// Nearest leaf strictly after (or before) `position` whose summary is `wanted`,
    /// in O(log C) node visits. `wanted` must hold for a node whenever it holds for
    /// one of its children.
    fn neighbor(
        &self,
        position: ChunkPosition,
        after: bool,
        wanted: impl Fn(Summary) -> bool,
    ) -> Option<ChunkPosition> {
        let mut cursor = self.capacity + position.0;
        while cursor > 1 {
            let sibling = cursor ^ 1;
            if (sibling > cursor) == after && wanted(self.node(sibling)) {
                cursor = sibling;
                while cursor < self.capacity {
                    let preferred = cursor * 2 + usize::from(!after);
                    cursor = if wanted(self.node(preferred)) {
                        preferred
                    } else {
                        preferred ^ 1
                    };
                }
                return Some(ChunkPosition(cursor - self.capacity));
            }
            cursor /= 2;
        }
        None
    }

    /// First (or last) leaf whose summary is `wanted`, under the same condition as
    /// [`Self::neighbor`], in O(log C) node visits.
    fn edge(&self, first: bool, wanted: impl Fn(Summary) -> bool) -> Option<ChunkPosition> {
        if !wanted(self.root()) {
            return None;
        }
        let mut cursor = 1;
        while cursor < self.capacity {
            let preferred = cursor * 2 + usize::from(!first);
            cursor = if wanted(self.node(preferred)) {
                preferred
            } else {
                preferred ^ 1
            };
        }
        Some(ChunkPosition(cursor - self.capacity))
    }

    /// An upper bound on the bytes the store allocates: every leaf (slot and nodes)
    /// plus the heap of every Dense chunk's rows, with the leaves counted as at least
    /// 8/3 per chunk.
    ///
    /// That floor is the hysteresis. The leaves allocated jump at a rebuild while the
    /// chunks do not: a growth doubles the leaves when the root is 3/4 full, which
    /// leaves 3/8 of them full, and a shrink halves or more under 1/8 full. Charging
    /// the leaves alone would make a growth raise the charge by half the leaf bytes at
    /// once, and cap enforcement would then forget a third of the remembered rows in
    /// one pass; after a growth, though, `capacity <= 8/3 · occupied` already (for
    /// growths that insert at most `capacity / 4` chunks, which every local rewrite
    /// does once the store has more than a few dozen leaves), so the floor alone sets
    /// the charge and the growth leaves it as it was. A shrink can only lower the
    /// charge. The floor moves with the chunks alone, so evicting one chunk frees its
    /// rows and at most its share of the leaves, and enforcement stops within one
    /// chunk of the cap unless that last eviction shrank the store. A commit's splices rebuild the store at density between 1/4
    /// and 1/2, which can raise the charge by at most half the floor, once per commit
    /// whose splice pass is O(C) anyway.
    fn charged_bytes(&self) -> usize {
        let reserved = (self.occupied * RESERVED_LEAVES).div_ceil(RESERVED_PER);
        self.capacity.max(reserved) * LEAF_BYTES + self.heap_bytes
    }

    /// Rows in every leaf before `position`.
    fn rows_before(&self, position: ChunkPosition) -> u32 {
        let mut cursor = self.capacity + position.0;
        let mut rows = 0;
        while cursor > 1 {
            if cursor & 1 == 1 {
                rows += self.node(cursor - 1).rows;
            }
            cursor /= 2;
        }
        rows
    }

    /// Occupied chunks in order, for structural tests.
    #[cfg(test)]
    fn chunks(&self) -> impl Iterator<Item = &Chunk> {
        self.slots.iter().flatten()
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

/// A commit's splices, collapse edits and estimate, validated against an index they
/// have not yet changed: [`LogicalRows::pending`]. Its queries answer for the edited
/// rows while reading only the unedited index, so a restore can take what it needs
/// from the rows before the edit without a copy of them. Rows passed in are old rows
/// (before the splices); collapse edits name new rows (after them), as the commit
/// does.
pub(super) struct PendingEdits<'edits> {
    rows: &'edits LogicalRows,
    splices: &'edits SpliceMap,
    /// Ascending, distinct rows below the new count.
    collapses: &'edits [(LogicalRow, bool)],
    estimate: f64,
}

impl PendingEdits<'_> {
    /// The new row that old `row`, below the old count, becomes if it survives the
    /// splices and will be visible: what its edit says, else what it is, since
    /// splices keep every surviving row's state. O(log S + log M + log C).
    pub(super) fn kept(&self, row: LogicalRow) -> Option<LogicalRow> {
        let Mapped::Kept(new) = self.splices.map_row(row) else {
            return None;
        };
        let visible = self.collapsed(new).map_or_else(
            || self.rows.located_row(self.rows.locate(row)).0.visible(),
            |collapsed| !collapsed,
        );
        visible.then_some(new)
    }

    /// The collapse edit of new row `row`, if it has one.
    fn collapsed(&self, row: LogicalRow) -> Option<bool> {
        self.collapses
            .binary_search_by_key(&row, |&(edited, _)| edited)
            .ok()
            .and_then(|position| self.collapses.get(position))
            .map(|&(_, collapsed)| collapsed)
    }

    /// The nearest old row strictly after (or before) old `row`, below the old
    /// count, that survives the splices and will be positive, with its new row:
    /// what a walk of the edited index over surviving rows finds (inserted rows are
    /// never candidates). Splices and edits keep every surviving row's remembered
    /// extent and state, so a survivor's extent then depends only on the new
    /// estimate, and only edited rows change visibility. The answer is the nearer
    /// of two candidates:
    /// - the nearest survivor that is positive under its unedited visibility and the
    ///   new estimate and that no edit collapses, found on the unedited index while
    ///   jumping over removed ranges (each jump passes at least one splice) and
    ///   stepping past rows the edits collapse (each step consumes one edit);
    /// - the nearest edit that makes a survivor visible with a positive extent.
    ///
    /// O((S + M)(log S + log C + 64)) at worst.
    pub(super) fn positive_survivor(&self, row: LogicalRow, after: bool) -> Option<Survivor> {
        let mut cursor = row;
        let unedited = loop {
            let Some(found) = self
                .rows
                .positive_neighbor_under(cursor, after, self.estimate)
            else {
                break None;
            };
            match self.splices.map_row(found) {
                Mapped::Kept(new) if self.collapsed(new) == Some(true) => cursor = found,
                Mapped::Kept(new) => break Some(Survivor { old: found, new }),
                // Resume next to the survivor beyond the removed range: the row just
                // before (or after) it is the removed one or a later removed row, so
                // the next query starts at that survivor.
                Mapped::Removed { next, previous } => {
                    let Some(survivor) = (if after { next } else { previous }) else {
                        break None;
                    };
                    cursor = LogicalRow(if after {
                        survivor.old.0 - 1
                    } else {
                        survivor.old.0 + 1
                    });
                }
            }
        };
        self.unhidden(row, after, unedited).or(unedited)
    }

    /// The nearest edit strictly after (or before) old `row` that makes a surviving
    /// row visible with a positive extent, if it is nearer than `bound`.
    fn unhidden(&self, row: LogicalRow, after: bool, bound: Option<Survivor>) -> Option<Survivor> {
        // New rows of survivors keep their old order, so the edits between `row`'s
        // place and the bound, in new rows, are those of the survivors between them.
        let (low, high) = match (self.splices.map_row(row), after) {
            (Mapped::Kept(new), true) => (new.0 + 1, bound.map_or(u32::MAX, |bound| bound.new.0)),
            (Mapped::Kept(new), false) => (bound.map_or(0, |bound| bound.new.0 + 1), new.0),
            (Mapped::Removed { next, .. }, true) => {
                (next?.new.0, bound.map_or(u32::MAX, |bound| bound.new.0))
            }
            (Mapped::Removed { previous, .. }, false) => (
                bound.map_or(0, |bound| bound.new.0 + 1),
                previous?.new.0 + 1,
            ),
        };
        let first = self
            .collapses
            .partition_point(|&(edited, _)| edited.0 < low);
        let last = self
            .collapses
            .partition_point(|&(edited, _)| edited.0 < high);
        let between = self
            .collapses
            .get(first..last.max(first))
            .unwrap_or_else(|| unreachable!("partition points are at most the length"));
        let restored = |&(edited, collapsed): &(LogicalRow, bool)| match self.splices.origin(edited)
        {
            Origin::Survived(old) if !collapsed && self.extent(old) > 0.0 => {
                Some(Survivor { old, new: edited })
            }
            _ => None,
        };
        if after {
            between.iter().find_map(restored)
        } else {
            between.iter().rev().find_map(restored)
        }
    }

    /// Layout extent old `row` will have when visible: its remembered extent, else
    /// the new estimate.
    fn extent(&self, row: LogicalRow) -> f64 {
        let (state, remembered) = self.rows.located_row(self.rows.locate(row));
        RowState::with(state.measured(), false).extent(remembered, self.estimate)
    }
}

/// Native logical index of one windowed list. See the module documentation for how a
/// row's extent is chosen. Geometry follows `RowIndex`: f64 sums, a gap after every
/// visible row, collapsed rows take neither space nor gap, and `total` alone caps.
///
/// Costs, for C chunks and S splices: queries O(log C + 64); a measurement or collapse
/// in a Dense chunk O(64 + log C), and the first one in a Uniform run O(64 + log C)
/// plus an amortized O(log² C) insertion into the store, so a measurement pass that
/// opens k windows is O(k (64 + log² C)) amortized and independent of C; a batch that
/// opens C / 16 windows or more takes one O(C + 64k) merge pass instead. A commit's
/// splices are one O(C + S·64) merge pass; an estimate change O(1); a cap enforcement
/// that forgets e chunks O(e log C) amortized. C stays O(remembered rows / 64 + live
/// splice points + 1).
#[derive(Debug)]
pub(super) struct LogicalRows {
    store: ChunkStore,
    estimate: f64,
}

// Counted, so renderer tests can prove that no commit copies the index: a copy costs
// O(C) with two allocations per Dense chunk.
impl Clone for LogicalRows {
    fn clone(&self) -> Self {
        test_count!(COPIES);
        Self {
            store: self.store.clone(),
            estimate: self.estimate,
        }
    }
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

    /// Occupied chunks and summary-tree capacity, without a walk.
    #[cfg(feature = "test-support")]
    pub(super) fn benchmark_chunks(&self) -> crate::headless::LogicalChunks {
        crate::headless::LogicalChunks {
            chunks: self.store.occupied,
            capacity: self.store.capacity,
        }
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
    #[cfg(test)]
    pub(super) fn estimate(&self) -> f64 {
        self.estimate
    }

    /// Replaces the estimate in O(1); no chunk or summary stores it.
    pub(super) fn set_estimate(&mut self, estimate: f64) -> Result<(), LogicalRowsError> {
        self.estimate = valid_extent(estimate)?;
        Ok(())
    }

    /// Bytes charged against [`LIST_REMEMBERED_BYTES`] and the surface budget: an
    /// upper bound on what the chunk store allocates for remembered extents,
    /// collapsed rows and the summary tree over them, as allocation sizes (allocator
    /// rounding aside). A never-measured list is charged a few leaves.
    pub(super) fn remembered_bytes(&self) -> usize {
        self.store.charged_bytes()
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
        #[cfg(feature = "test-support")]
        PREFIX_QUERIES.with(|count| count.set(count.get() + 1));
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

    /// Full logical content length with padding; per-row bounds keep the sum finite.
    pub(super) fn total(&self, gap: f64, padding_start: f64, padding_end: f64) -> f64 {
        let root = self.store.root();
        padding_start
            + padding_end
            + root.extent(self.estimate)
            + f64::from(root.visible.saturating_sub(1)) * gap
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
        if self.store.get(position).is_none()
            && let Some(found) = self.seek_previous(position, offset, gap, padding_start)
        {
            return Some(found);
        }
        let base = self.base(before, gap, padding_start);
        if let Some(within) = self.seek_in_chunk(position, base, offset, gap) {
            return Some(LogicalRow(before.rows + within));
        }
        // The chunk's charged interval ended in a gap or zero rows; rounding between
        // its row walk and its summary can land here too. So can an empty leaf: every
        // leaf before it was passed, so the answer is the next positive row.
        let (next, rows_before) = self.positive_chunk(position, true, self.estimate)?;
        Some(LogicalRow(
            rows_before + self.edge_positive(next, true, self.estimate),
        ))
    }

    /// Seek within the last chunk before the empty leaf `position`. The descent passed
    /// it by its summary, which can round below the end its row walk gives, so it is
    /// checked by that walk, placed as `start` and `end` place it, before the search
    /// moves on.
    fn seek_previous(
        &self,
        position: ChunkPosition,
        offset: f64,
        gap: f64,
        padding_start: f64,
    ) -> Option<LogicalRow> {
        let previous = self
            .store
            .neighbor(position, false, |summary| summary.rows > 0)?;
        let located = self.locate(LogicalRow(self.store.rows_before(previous)));
        debug_assert_eq!(located.position, previous);
        let base = self.base(located.before, gap, padding_start);
        let within = self.seek_in_chunk(previous, base, offset, gap)?;
        Some(LogicalRow(located.before.rows + within))
    }

    fn seek_in_chunk(
        &self,
        position: ChunkPosition,
        base: f64,
        offset: f64,
        gap: f64,
    ) -> Option<u32> {
        match self.store.get(position)? {
            Chunk::Uniform { count: rows } => {
                if self.estimate <= 0.0 {
                    return None;
                }
                // The same formula `start` uses, so seek and start agree at every
                // boundary. Correctly rounded products and sums are monotone, so it
                // never decreases in `row`.
                let after = |row: u32| {
                    test_count!(ROW_STEPS);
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

    /// Nearest chunk strictly after (or before) `position` with a row positive under
    /// `estimate`, and the rows before it. O(log C).
    fn positive_chunk(
        &self,
        position: ChunkPosition,
        after: bool,
        estimate: f64,
    ) -> Option<(ChunkPosition, u32)> {
        let found = self
            .store
            .neighbor(position, after, |summary| summary.positive(estimate))?;
        Some((found, self.store.rows_before(found)))
    }

    /// Offset of the first (or last) row positive under `estimate` of a chunk known to
    /// have one.
    fn edge_positive(&self, position: ChunkPosition, first: bool, estimate: f64) -> u32 {
        match self.store.chunk(position) {
            Chunk::Uniform { count } => {
                if first {
                    0
                } else {
                    count - 1
                }
            }
            Chunk::Dense(rows) => {
                let positive = |&offset: &u32| positive_row(rows, offset, estimate);
                let found = if first {
                    (0..rows.len()).find(positive)
                } else {
                    (0..rows.len()).rev().find(positive)
                };
                found.unwrap_or_else(|| unreachable!("the summary has a positive row"))
            }
        }
    }

    /// Nearest positive row strictly after (or before) `row`, in O(log C + 64).
    pub(super) fn positive_neighbor(
        &self,
        row: LogicalRow,
        after: bool,
    ) -> Result<Option<LogicalRow>, LogicalRowsError> {
        self.check_row(row)?;
        Ok(self.positive_neighbor_under(row, after, self.estimate))
    }

    /// [`Self::positive_neighbor`] of a row below the count, as if the estimate were
    /// `estimate`.
    fn positive_neighbor_under(
        &self,
        row: LogicalRow,
        after: bool,
        estimate: f64,
    ) -> Option<LogicalRow> {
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
                neighbor.filter(|_| estimate > 0.0)
            }
            Chunk::Dense(rows) => {
                let positive = |&offset: &u32| positive_row(rows, offset, estimate);
                if after {
                    (located.offset + 1..rows.len()).find(positive)
                } else {
                    (0..located.offset).rev().find(positive)
                }
            }
        };
        if let Some(offset) = within {
            return Some(LogicalRow(chunk_start + offset));
        }
        self.positive_chunk(located.position, after, estimate)
            .map(|(position, rows_before)| {
                LogicalRow(rows_before + self.edge_positive(position, after, estimate))
            })
    }

    /// Last positive row, in O(log C + 64).
    pub(super) fn last_positive(&self) -> Option<LogicalRow> {
        let estimate = self.estimate;
        let position = self
            .store
            .edge(false, |summary| summary.positive(estimate))?;
        Some(LogicalRow(
            self.store.rows_before(position) + self.edge_positive(position, false, estimate),
        ))
    }

    /// Forgets whole Dense chunks, farthest from `viewport` first, until the remembered
    /// bytes are at most `cap`; their rows take the estimate again. Chunks holding a
    /// collapsed row are kept, since that is state of a mounted row. Returns the bytes
    /// freed. The farthest chunks are always the first and last evictable ones, which
    /// the summary tree finds in O(log C), and each is forgotten by a local rewrite, so
    /// evicting e chunks costs O(e log C) amortized rather than a pass over C. Every
    /// eviction lowers the charge (see [`ChunkStore::charged_bytes`]), so the loop ends,
    /// and it stops at the first state under the cap.
    pub(super) fn enforce_cap(&mut self, viewport: LogicalRow, cap: usize) -> usize {
        let before = self.remembered_bytes();
        while self.remembered_bytes() > cap {
            let charged = self.remembered_bytes();
            if !self.evict_farthest(viewport) {
                break;
            }
            debug_assert!(self.remembered_bytes() < charged, "an eviction frees bytes");
        }
        before - self.remembered_bytes()
    }

    /// Forgets the evictable Dense chunk farthest from `viewport`, ties to the left;
    /// false when no chunk is evictable. The rewrite only merges chunks and frees the
    /// chunk's rows, so the charge falls: its heap is positive and neither the chunks
    /// nor the leaves grow.
    fn evict_farthest(&mut self, viewport: LogicalRow) -> bool {
        let evictable = |summary: Summary| summary.evictable > 0;
        let (Some(left), Some(right)) = (
            self.store.edge(true, evictable),
            self.store.edge(false, evictable),
        ) else {
            return false;
        };
        let span = |position| {
            let start = self.store.rows_before(position);
            distance(start, start + self.store.chunk(position).rows(), viewport.0)
        };
        let chosen = if span(left) >= span(right) {
            left
        } else {
            right
        };
        let rows = self.store.chunk(chosen).rows();
        self.replace(chosen, [Chunk::Uniform { count: rows }]);
        true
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

/// Whether the row at `offset` of `rows` has a positive layout extent under `estimate`.
fn positive_row(rows: &DenseRows, offset: u32, estimate: f64) -> bool {
    let (state, remembered) = rows.row(offset);
    state.extent(remembered, estimate) > 0.0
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

#[expect(
    clippy::cast_possible_truncation,
    reason = "validated to [0, 2^24] first; layout measures in f32, so rounding loses nothing it had"
)]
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

#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "clamped to [0, limit] before the cast, so it neither truncates nor wraps"
)]
fn floor_rows(value: f64, limit: u32) -> u32 {
    debug_assert!(value >= 0.0);
    value.floor().min(f64::from(limit)) as u32
}

fn narrow(value: u64) -> u32 {
    u32::try_from(value).unwrap_or_else(|_| unreachable!("old coordinates are below the old count"))
}

#[cfg(test)]
mod tests;

/// Summary nodes read on this benchmark thread.
#[cfg(feature = "test-support")]
pub(super) fn tree_visits() -> usize {
    TREE_VISITS.with(std::cell::Cell::get)
}
