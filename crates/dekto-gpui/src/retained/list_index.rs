//! Core-order row summaries. Fixed lists use counts; measured geometry uses f64 sums.
use dekto_core::{ListAxis, MAX_MAGNITUDE, NodeId, NodeIdState, NodeMap, Style};
use std::collections::{BTreeSet, VecDeque};

/// Native extent interpretation selected by the exclusive wire config.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum ExtentMode {
    Fixed(f64),
    Estimated(f64),
}

/// Bound on queued extent diagnostics per list; the oldest is dropped beyond it.
const MAX_EXTENT_DIAGNOSTICS: usize = 256;

/// Invalid native geometry queued during layout; the renderer drains it after each
/// pass and attaches the owning list's identity.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ExtentDiagnostic {
    InvalidExtent { row: NodeId },
}

/// Rejected-extent bookkeeping, allocated only once a list rejects a measurement, so
/// lists with valid geometry pay one pointer for it.
#[derive(Clone, Default)]
struct ExtentDiagnostics {
    queue: VecDeque<ExtentDiagnostic>,
    // Last signature reported per row, so a row reports once per signature. Keys are
    // live rows of the owning index (rebuilds keep only survivors), so it never
    // outgrows the list.
    reported: NodeMap<Signature>,
}

impl ExtentDiagnostics {
    fn reject(&mut self, row: NodeId, signature: Signature) {
        if self.reported.insert(row, signature) != Some(signature) {
            if self.queue.len() == MAX_EXTENT_DIAGNOSTICS {
                self.queue.pop_front();
            }
            self.queue
                .push_back(ExtentDiagnostic::InvalidExtent { row });
        }
    }

    /// The state that still names a row of `positions`, or nothing when none does.
    fn surviving(&self, positions: &NodeMap<RowPosition>) -> Option<Box<Self>> {
        let queue: VecDeque<_> = self
            .queue
            .iter()
            .copied()
            .filter(|&ExtentDiagnostic::InvalidExtent { row }| positions.contains_key(&row))
            .collect();
        let reported: NodeMap<_> = self
            .reported
            .iter()
            .filter(|(row, _)| positions.contains_key(row))
            .map(|(&row, &signature)| (row, signature))
            .collect();
        (!queue.is_empty() || !reported.is_empty()).then(|| Box::new(Self { queue, reported }))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct RowPosition(usize);

/// The shown rows of an estimated list that take no room, which no extent query finds:
/// seeks and neighbours pass over them. A list without any holds nothing, so that rows
/// with an extent pay one comparison when theirs changes.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct EmptyRows {
    /// Measured so, under the constraints and with the content they have now.
    settled: BTreeSet<RowPosition>,
    /// Owed a measurement, which may give them room.
    owed: BTreeSet<RowPosition>,
}

impl EmptyRows {
    /// Those of a new index, all owed a measurement. Never inlined: few lists have any,
    /// and beside the loops of a rebuild this code takes their registers.
    #[cold]
    #[inline(never)]
    fn of(rows: &[Row]) -> Option<Box<Self>> {
        let empty = rows.iter().enumerate().filter(|(_, row)| row.is_empty());
        let owed: BTreeSet<_> = empty.map(|(position, _)| RowPosition(position)).collect();
        (!owed.is_empty()).then(|| {
            Box::new(Self {
                settled: BTreeSet::new(),
                owed,
            })
        })
    }
}

#[derive(Clone, Copy)]
struct VisibleRank(usize);

#[derive(Clone, Copy, Default, Debug)]
struct Summary {
    visible_count: usize,
    extent_sum: f64,
}

impl Summary {
    fn combine(self, right: Self) -> Self {
        Self {
            visible_count: self.visible_count + right.visible_count,
            extent_sum: self.extent_sum + right.extent_sum,
        }
    }

    fn points(self, gap: f64) -> f64 {
        self.extent_sum + count_points(self.visible_count) * gap
    }
}

#[derive(Clone, Copy, Default)]
struct TreeNode {
    summary: Summary,
    // First descendant that is a visible leaf or has two nonempty children.
    // Bypassing unary paths gives the cursor O(log n + k), even for sparse rows.
    branch: usize,
}

/// Shared constraints are compared once per list, never once per cached row.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Constraints {
    /// Axis of intrinsic measurement, absent before the first layout.
    pub(super) axis: Option<ListAxis>,
    /// Device-space cross constraint bits after list padding and border.
    pub(super) cross: u32,
    /// Display scale bits; physical text metrics depend on this independently.
    pub(super) scale: u32,
    /// Effective text metrics along the core ancestor chain, including the list.
    pub(super) inherited: Vec<Style>,
    /// The renderer's session-fonts revision: a declared family's faces decide text
    /// metrics as the scale does.
    pub(super) fonts: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Signature {
    generation: u64,
    cross: u32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Measurement {
    #[default]
    Unknown,
    Valid(Signature),
    Stale(Signature),
}

#[derive(Clone)]
struct Row {
    id: NodeId,
    visible: bool,
    extent: f64,
    measurement: Measurement,
    cross: u32,
    attempted_frame: Option<u64>,
}

impl Row {
    fn unknown(id: NodeId, visible: bool, extent: f64) -> Self {
        debug_assert!(extent.is_finite() && (0.0..=MAX_MAGNITUDE).contains(&extent));
        Self {
            id,
            visible,
            extent,
            measurement: Measurement::Unknown,
            cross: 0,
            attempted_frame: None,
        }
    }

    /// Whether it is shown and takes no room.
    fn is_empty(&self) -> bool {
        self.visible && self.extent <= 0.0
    }
}

/// Everything outside the index that an estimated window's candidate order reads:
/// the main-axis offset, the list geometry it is bounded and ranked by, and the
/// direct row holding a pending focus reveal. Floats are compared by bits, so a
/// cached order is reused only for the exact inputs that produced it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct WindowKey {
    pub(super) offset: u64,
    pub(super) gap: u64,
    pub(super) padding_start: u32,
    pub(super) viewport: u32,
    pub(super) overscan: u64,
    /// Whether the list has a positive cross extent; without one no row is a candidate.
    pub(super) measurable: bool,
    pub(super) focus_row: Option<NodeId>,
    pub(super) metadata_identity: usize,
    /// Whether the rows are ranked from the end upwards (`Renderer::keeps_end`).
    pub(super) keeps_end: bool,
    pub(super) sticky_phase: bool,
    pub(super) sticky_marker: Option<(super::list_logical::LogicalRow, u64)>,
}

// Per-thread, so that counting keeps `RowIndex` (held inline by restore snapshots)
// the same size, and parallel tests cannot see each other's walks.
#[cfg(any(test, feature = "test-support"))]
thread_local! {
    static PREFIX_WALKS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// One row's position queries; see `RowIndex::row_metrics`.
#[derive(Clone, Copy)]
pub(super) struct RowMetrics {
    /// Visible rows strictly before it, as `RowIndex::rank`.
    pub(super) rank: usize,
    /// Uncapped logical start, as `RowIndex::start`.
    pub(super) start: f64,
    pub(super) visible: bool,
    /// Retained extent, including a hidden row's hint.
    pub(super) extent: f64,
}

/// A computed candidate order and the inputs outside the index it was computed from.
#[derive(Clone)]
struct CachedWindow {
    key: WindowKey,
    candidates: Vec<(NodeId, u8)>,
}

/// One complete binary tree, with core-order rows at its power-of-two leaf base.
/// Slots beyond the last row and slot zero remain empty. Identity positions never
/// escape this type; changes replace a leaf and recompute, never add float deltas.
/// Cloning costs O(n); commit anchoring clones only when it must keep a presented
/// order whose anchor row a visibility edit hides, or after a user scroll.
pub(super) struct RowIndex {
    rows: Vec<Row>,
    positions: NodeMap<RowPosition>,
    nodes: Vec<TreeNode>,
    capacity: usize,
    pub(super) mode: ExtentMode,
    diagnostics: Option<Box<ExtentDiagnostics>>,
    // Candidate order for the latest window key. Candidates read only row
    // visibility and extents from the index, and every change to either goes
    // through `update`, which drops this; a rebuilt index starts without one.
    // Boxed so that indices held inline (restore snapshots) stay small.
    window: Option<Box<CachedWindow>>,
    // Present while a shown row takes no room. `track_empty` keeps it.
    empty: Option<Box<EmptyRows>>,
    // Whether a row, hidden ones included, may have an extent of zero: false means that
    // none has, so that a rebuild of most lists looks at no row for it.
    zero_extents: bool,
    pub(super) sticky: Option<Box<super::list_sticky::StickyState>>,
    // Bumped by every change to what a window placement reads from the index: row
    // visibility, extents and measurement validity. Never reset, so equal revisions
    // of one index mean no such change happened in between.
    revision: u64,
    constraints: Constraints,
    generation: u64,
    pub(super) intrinsic_layouts: usize,
    #[cfg(test)]
    recomputations: usize,
    #[cfg(test)]
    cursor_visits: std::cell::Cell<usize>,
    #[cfg(test)]
    retention_probes: std::cell::Cell<usize>,
}

// Clones are historical geometry snapshots. Sticky state belongs only to the
// live index: copying O(H) metadata during anchor materialization would add a
// table walk to otherwise metadata-independent scroll/visibility work.
impl Clone for RowIndex {
    fn clone(&self) -> Self {
        Self {
            rows: self.rows.clone(),
            positions: self.positions.clone(),
            nodes: self.nodes.clone(),
            capacity: self.capacity,
            mode: self.mode,
            diagnostics: self.diagnostics.clone(),
            window: self.window.clone(),
            empty: self.empty.clone(),
            zero_extents: self.zero_extents,
            sticky: None,
            revision: self.revision,
            constraints: self.constraints.clone(),
            generation: self.generation,
            intrinsic_layouts: self.intrinsic_layouts,
            #[cfg(test)]
            recomputations: self.recomputations,
            #[cfg(test)]
            cursor_visits: self.cursor_visits.clone(),
            #[cfg(test)]
            retention_probes: self.retention_probes.clone(),
        }
    }
}

impl RowIndex {
    /// Logical child identity in O(1), independent of its visibility rank.
    pub(super) fn logical_node(&self, row: super::list_logical::LogicalRow) -> Option<NodeId> {
        self.rows.get(row.0 as usize).map(|row| row.id)
    }

    /// Latest fixed or measured sticky state; geometry is relative to the leading padding edge.
    pub(super) fn sticky_placement(&self) -> Option<super::list_sticky::StickyPlacement> {
        self.sticky.as_ref().and_then(|state| state.placement)
    }

    /// Rebuilds core order with one old-key probe per row, preserving compatible
    /// hints and measurement signatures before constructing prefix summaries.
    pub(super) fn rebuild(
        rows: impl Iterator<Item = (NodeId, bool)>,
        mode: ExtentMode,
        previous: Option<&Self>,
    ) -> Self {
        let fallback = match mode {
            ExtentMode::Fixed(value) | ExtentMode::Estimated(value) => value,
        };
        let Some(previous) = previous else {
            let rows = rows.map(|(id, visible)| Row::unknown(id, visible, fallback));
            let mut index = Self::build_rows(rows, fallback <= 0.0);
            index.mode = mode;
            return index;
        };
        let mut next_previous = 0;
        let rows = rows.map(|(id, visible)| {
            let mut row = Row::unknown(id, visible, fallback);
            if let Some(old) = previous.retained_row(id, &mut next_previous) {
                if !matches!(old.measurement, Measurement::Unknown) {
                    row.extent = old.extent;
                }
                row.measurement = old.measurement;
                row.cross = old.cross;
                row.attempted_frame = old.attempted_frame;
            }
            row
        });
        let mut index = Self::build_rows(rows, fallback <= 0.0 || previous.zero_extents);
        index.mode = mode;
        index.retain_shared_state(previous);
        index
    }

    // Structural edits usually leave long runs in order. A failed hint is normal:
    // insertions, removals and moves resolve by identity without scanning siblings.
    fn retained_row(&self, id: NodeId, next: &mut usize) -> Option<&Row> {
        if let Some(row) = self.rows.get(*next)
            && row.id == id
        {
            *next += 1;
            return Some(row);
        }
        test_count!(self.retention_probes);
        self.positions.get(&id).map(|&position| {
            *next = position.0 + 1;
            self.row(position)
        })
    }

    #[expect(
        clippy::indexing_slicing,
        reason = "core bounds the row count, so capacity and all child slots fit usize; leaves are initialized before the reverse pass and every internal child is in storage"
    )]
    fn build_rows(rows: impl Iterator<Item = Row>, zero_extents: bool) -> Self {
        let rows: Vec<_> = rows.collect();
        let capacity = rows.len().max(1).next_power_of_two();
        let mut nodes = vec![TreeNode::default(); capacity * 2];
        let mut positions = NodeMap::with_capacity_and_hasher(rows.len(), NodeIdState::default());
        for (position, row) in rows.iter().enumerate() {
            let previous = positions.insert(row.id, RowPosition(position));
            debug_assert!(previous.is_none(), "core child identities are unique");
            nodes[capacity + position] = TreeNode {
                summary: Self::leaf(row),
                branch: if row.visible { capacity + position } else { 0 },
            };
        }
        Self::sum_up(&mut nodes, capacity);
        let mode = ExtentMode::Fixed(rows.first().map_or(0.0, |row| row.extent));
        debug_assert!(
            zero_extents || rows.iter().all(|row| row.extent > 0.0),
            "a row without an extent comes from the mode, the last index or a measurement"
        );
        let zero_extents = zero_extents && rows.iter().any(|row| row.extent <= 0.0);
        Self {
            mode,
            diagnostics: None,
            window: None,
            empty: zero_extents.then(|| EmptyRows::of(&rows)).flatten(),
            zero_extents,
            sticky: None,
            revision: 0,
            intrinsic_layouts: 0,
            constraints: Constraints::default(),
            generation: 0,
            rows,
            positions,
            nodes,
            capacity,
            #[cfg(test)]
            recomputations: 0,
            #[cfg(test)]
            cursor_visits: std::cell::Cell::new(0),
            #[cfg(test)]
            retention_probes: std::cell::Cell::new(0),
        }
    }

    /// Computes every inner node of a tree from its `capacity` leaves.
    #[expect(
        clippy::indexing_slicing,
        reason = "`nodes` has twice `capacity` entries, so every inner node and its children are in it"
    )]
    fn sum_up(nodes: &mut [TreeNode], capacity: usize) {
        for cursor in (1..capacity).rev() {
            nodes[cursor] = Self::parent(cursor, nodes[cursor * 2], nodes[cursor * 2 + 1]);
        }
    }

    fn parent(cursor: usize, left: TreeNode, right: TreeNode) -> TreeNode {
        TreeNode {
            summary: left.summary.combine(right.summary),
            branch: match (
                left.summary.visible_count > 0,
                right.summary.visible_count > 0,
            ) {
                (true, true) => cursor,
                (true, false) => left.branch,
                (false, _) => right.branch,
            },
        }
    }

    #[expect(
        clippy::indexing_slicing,
        reason = "a branch is cached only from this complete tree's children during build/update"
    )]
    fn branch(&self, cursor: usize) -> usize {
        debug_assert!(cursor > 0 && cursor < self.nodes.len());
        test_count!(self.cursor_visits);
        self.nodes[cursor].branch
    }

    fn leaf(row: &Row) -> Summary {
        Summary {
            visible_count: usize::from(row.visible),
            extent_sum: if row.visible { row.extent } else { 0.0 },
        }
    }

    fn position(&self, id: NodeId) -> RowPosition {
        *self
            .positions
            .get(&id)
            .unwrap_or_else(|| unreachable!("queries name indexed rows"))
    }

    #[expect(
        clippy::indexing_slicing,
        reason = "positions originate in our identity map or a bounded tree descent"
    )]
    fn row(&self, position: RowPosition) -> &Row {
        debug_assert!(position.0 < self.rows.len());
        &self.rows[position.0]
    }

    #[expect(
        clippy::indexing_slicing,
        reason = "same row-position invariant as `row`; rows never change order after build"
    )]
    fn row_mut(&mut self, position: RowPosition) -> &mut Row {
        debug_assert!(position.0 < self.rows.len());
        &mut self.rows[position.0]
    }

    #[expect(
        clippy::indexing_slicing,
        reason = "all tree cursors start at root or a valid leaf and remain below 2*capacity"
    )]
    fn summary(&self, cursor: usize) -> Summary {
        debug_assert!(cursor > 0 && cursor < self.nodes.len());
        self.nodes[cursor].summary
    }

    /// Follows a change of the extent or the visibility of the row at `position`.
    fn update(&mut self, position: RowPosition) {
        self.update_tree(position);
        self.track_empty(position);
    }

    #[expect(
        clippy::indexing_slicing,
        reason = "a valid leaf's ancestors have both children in the complete tree allocation"
    )]
    fn update_tree(&mut self, position: RowPosition) {
        self.window = None;
        self.touch();
        let mut cursor = self.capacity + position.0;
        debug_assert!(position.0 < self.rows.len());
        self.nodes[cursor] = TreeNode {
            summary: Self::leaf(self.row(position)),
            branch: if self.row(position).visible {
                cursor
            } else {
                0
            },
        };
        #[cfg(test)]
        {
            self.recomputations = 0;
        }
        while cursor > 1 {
            cursor /= 2;
            self.nodes[cursor] =
                Self::parent(cursor, self.nodes[cursor * 2], self.nodes[cursor * 2 + 1]);
            test_count!(self.recomputations);
        }
    }

    /// Files the row at `position` after a change of its extent, its visibility or the
    /// validity of its measurement.
    fn track_empty(&mut self, position: RowPosition) {
        let row = self.row(position);
        let empty = row.is_empty();
        if !empty && self.empty.is_none() {
            return;
        }
        let owed = empty && !self.is_measured(row);
        let rows = self.empty.get_or_insert_default();
        rows.settled.remove(&position);
        let was_owed = rows.owed.remove(&position);
        if owed {
            rows.owed.insert(position);
        } else if empty {
            rows.settled.insert(position);
        }
        if rows.settled.is_empty() && rows.owed.is_empty() {
            self.empty = None;
        }
        // The owed rows are candidates too (`owed_empty_rows`).
        if was_owed != owed {
            self.window = None;
        }
    }

    /// Whether [`Self::owed_empty_rows`] has any.
    pub(super) fn owes_empty_rows(&self) -> bool {
        self.empty
            .as_ref()
            .is_some_and(|rows| !rows.owed.is_empty())
    }

    /// Whether any shown row takes no room. O(1).
    pub(super) fn has_empty_rows(&self) -> bool {
        self.empty.is_some()
    }

    /// Whether row `id` is here and shown, and takes no room, measured so as it is now.
    pub(super) fn is_settled_empty(&self, id: NodeId) -> bool {
        let rows = self.empty.as_ref().zip(self.positions.get(&id));
        rows.is_some_and(|(rows, position)| rows.settled.contains(position))
    }

    /// Whether most of the shown rows that took no room have changed since: they all get their
    /// content, and not one of them.
    pub(super) fn owes_most_empty_rows(&self) -> bool {
        self.empty
            .as_ref()
            .is_some_and(|rows| rows.owed.len() > rows.settled.len())
    }

    /// Whether any shown row takes no room, measured so as it is now. O(1).
    pub(super) fn has_settled_empty_rows(&self) -> bool {
        self.empty
            .as_ref()
            .is_some_and(|rows| !rows.settled.is_empty())
    }

    /// The first shown row that takes room, measured so as it is now. It costs as many steps as
    /// rows come before that.
    pub(super) fn first_with_room(&self) -> Option<NodeId> {
        self.rows
            .iter()
            .find(|row| row.visible && row.extent > 0.0 && self.is_measured(row))
            .map(|row| row.id)
    }

    /// Takes the shown rows of no extent that are owed a measurement to have the estimated
    /// extent again. O(n) at once, however many they are.
    #[expect(
        clippy::indexing_slicing,
        reason = "filed positions are rows, whose leaves and all ancestors are in the complete tree"
    )]
    pub(super) fn forget_owed_empty_rows(&mut self) {
        let ExtentMode::Estimated(estimate) = self.mode else {
            unreachable!("only measured lists file empty rows");
        };
        let Some(rows) = self.empty.as_deref_mut() else {
            return;
        };
        let owed = std::mem::take(&mut rows.owed);
        if rows.settled.is_empty() {
            self.empty = None;
        }
        for position in owed {
            self.row_mut(position).extent = estimate;
            self.nodes[self.capacity + position.0].summary = Self::leaf(self.row(position));
        }
        Self::sum_up(&mut self.nodes, self.capacity);
        self.window = None;
        self.touch();
    }

    /// The shown rows of no extent that are owed a measurement, outwards from row `from`,
    /// or from the end without one: those at it and after it, or else those before it.
    pub(super) fn owed_empty_rows(
        &self,
        from: Option<NodeId>,
        after: bool,
    ) -> impl Iterator<Item = NodeId> + '_ {
        let from = from.map_or(RowPosition(self.rows.len()), |row| self.position(row));
        let owed = self.empty.as_deref().map(|rows| &rows.owed);
        let forwards = owed.filter(|_| after).map(|rows| rows.range(from..));
        let backwards = owed.filter(|_| !after).map(|rows| rows.range(..from).rev());
        forwards
            .into_iter()
            .flatten()
            .chain(backwards.into_iter().flatten())
            .map(|&position| self.row(position).id)
    }

    /// Updates visibility in O(log n), retaining hidden rows' extent hints.
    pub(super) fn set_visible(&mut self, id: NodeId, visible: bool) {
        let position = self.position(id);
        if self.row(position).visible != visible {
            self.row_mut(position).visible = visible;
            self.update(position);
        }
    }

    /// The candidate order cached for `key`, if no visibility or extent changed since
    /// it was stored.
    pub(super) fn cached_window(&self, key: WindowKey) -> Option<&[(NodeId, u8)]> {
        self.window
            .as_ref()
            .filter(|window| window.key == key)
            .map(|window| window.candidates.as_slice())
    }

    /// Placement-relevant revision; see the `revision` field.
    pub(super) fn revision(&self) -> u64 {
        self.revision
    }

    fn touch(&mut self) {
        self.revision = self.revision.wrapping_add(1);
    }

    /// Stores the candidate order computed for `key`, replacing any earlier one.
    pub(super) fn cache_window(&mut self, key: WindowKey, candidates: Vec<(NodeId, u8)>) {
        self.window = Some(Box::new(CachedWindow { key, candidates }));
    }

    /// Number of core-order rows, hidden ones included.
    pub(super) fn row_count(&self) -> usize {
        self.rows.len()
    }

    /// Number of visible rows, including zero-extent rows.
    pub(super) fn len(&self) -> usize {
        self.summary(1).visible_count
    }

    /// Visible rows strictly before this identity, including when it is hidden.
    pub(super) fn rank(&self, id: NodeId) -> usize {
        self.prefix(self.position(id).0)
    }

    /// Visible count in the first `end` core-order rows.
    pub(super) fn prefix(&self, end: usize) -> usize {
        self.prefix_summary(RowPosition(end)).visible_count
    }

    fn prefix_summary(&self, end: RowPosition) -> Summary {
        debug_assert!(end.0 <= self.rows.len());
        #[cfg(any(test, feature = "test-support"))]
        PREFIX_WALKS.with(|walks| walks.set(walks.get() + 1));
        if end.0 == self.capacity {
            return self.summary(1);
        }
        let mut cursor = self.capacity + end.0;
        let mut total = Summary::default();
        // These disjoint left siblings partition the prefix. Prepending preserves
        // core order and bounds rounding by tree height, independent of edit history.
        while cursor > 1 {
            if cursor & 1 == 1 {
                total = self.summary(cursor - 1).combine(total);
            }
            cursor /= 2;
        }
        total
    }

    fn select_position(&self, rank: VisibleRank) -> Option<RowPosition> {
        if rank.0 >= self.len() {
            return None;
        }
        let mut remaining = rank.0;
        let mut cursor = 1;
        while cursor < self.capacity {
            cursor *= 2;
            let left = self.summary(cursor).visible_count;
            if remaining >= left {
                remaining -= left;
                cursor += 1;
            }
        }
        Some(RowPosition(cursor - self.capacity))
    }

    /// Identity at a visible rank, or None beyond the visible count.
    pub(super) fn select(&self, rank: usize) -> Option<NodeId> {
        self.select_position(VisibleRank(rank))
            .map(|position| self.row(position).id)
    }

    /// Ordered window cursor; exhausted/hidden branches are skipped as subtrees.
    pub(super) fn range(&self, first: usize, count: usize) -> impl Iterator<Item = NodeId> + '_ {
        let mut pending = Vec::new();
        if let Some(position) = self.select(first).map(|id| self.position(id)) {
            let mut cursor = self.capacity + position.0;
            pending.push(cursor);
            while cursor > 1 {
                if cursor & 1 == 0 && self.summary(cursor + 1).visible_count > 0 {
                    pending.push(cursor + 1);
                }
                cursor /= 2;
            }
            pending.reverse();
        }
        std::iter::from_fn(move || {
            if let Some(cursor) = pending.pop() {
                let mut cursor = self.branch(cursor);
                debug_assert!(cursor > 0);
                while cursor < self.capacity {
                    pending.push(cursor * 2 + 1);
                    cursor = self.branch(cursor * 2);
                }
                return Some(self.row(RowPosition(cursor - self.capacity)).id);
            }
            None
        })
        .take(count)
    }
}

// Extent queries serve keyed anchoring; fixed lists store `item_extent` per row.
impl RowIndex {
    /// Looks up visibility and retained extent without requiring membership.
    pub(super) fn row_info(&self, id: NodeId) -> Option<(bool, f64)> {
        self.positions.get(&id).map(|&position| {
            let row = self.row(position);
            (row.visible, row.extent)
        })
    }

    /// `rank`, `start` and `row_info` of one row from a single identity lookup and
    /// prefix walk, bit-identical to calling the three separately, or `None` for a
    /// row the index does not hold.
    pub(super) fn row_metrics(
        &self,
        id: NodeId,
        gap: f64,
        padding_start: f64,
    ) -> Option<RowMetrics> {
        self.positions.get(&id).map(|&position| {
            let prefix = self.prefix_summary(position);
            let row = self.row(position);
            RowMetrics {
                rank: prefix.visible_count,
                start: padding_start + prefix.points(gap),
                visible: row.visible,
                extent: row.extent,
            }
        })
    }

    /// Prefix walks this thread's indices made so far; every rank and start query
    /// costs one.
    #[cfg(any(test, feature = "test-support"))]
    pub(super) fn prefix_walks() -> usize {
        PREFIX_WALKS.with(std::cell::Cell::get)
    }

    /// Position in core order, hidden and zero rows included, without requiring
    /// membership. Unlike `rank`, distinct rows never share a position.
    pub(super) fn core_position(&self, id: NodeId) -> Option<usize> {
        self.positions.get(&id).map(|position| position.0)
    }

    /// Core order, including hidden and zero rows; one pass costs O(n).
    pub(super) fn identities(&self) -> impl Iterator<Item = NodeId> + '_ {
        self.rows.iter().map(|row| row.id)
    }

    /// Last positive visible row in O(log n), skipping entire zero subtrees.
    pub(super) fn last_positive(&self) -> Option<NodeId> {
        self.positive_descendant(1, false)
    }

    fn positive_descendant(&self, mut cursor: usize, first: bool) -> Option<NodeId> {
        if self.summary(cursor).extent_sum <= 0.0 {
            return None;
        }
        while cursor < self.capacity {
            let preferred = cursor * 2 + usize::from(!first);
            cursor = if self.summary(preferred).extent_sum > 0.0 {
                preferred
            } else {
                cursor * 2 + usize::from(first)
            };
        }
        Some(self.row(RowPosition(cursor - self.capacity)).id)
    }

    /// Strict positive neighbor in core order, in O(log n). The key must exist.
    pub(super) fn positive_neighbor(&self, id: NodeId, after: bool) -> Option<NodeId> {
        let mut cursor = self.capacity + self.position(id).0;
        while cursor > 1 {
            if (cursor & 1 == 0) == after {
                let sibling = if after { cursor + 1 } else { cursor - 1 };
                if let Some(id) = self.positive_descendant(sibling, after) {
                    return Some(id);
                }
            }
            cursor /= 2;
        }
        None
    }

    /// Replaces a validated finite extent; invalid measurements leave the tree intact.
    pub(super) fn set_extent(&mut self, id: NodeId, extent: f64) -> bool {
        if !extent.is_finite() || !(0.0..=MAX_MAGNITUDE).contains(&extent) {
            return false;
        }
        let position = self.position(id);
        self.row_mut(position).extent = extent;
        self.zero_extents |= extent <= 0.0;
        self.update(position);
        true
    }

    /// Keeps compatible measurements across a single structural rebuild. New
    /// identities remain unknown, and removed identities consume no retained state.
    #[cfg(test)]
    pub(super) fn retain_measurements(&mut self, previous: &Self) {
        for row in &mut self.rows {
            if let Some(&position) = previous.positions.get(&row.id) {
                let old = previous.row(position);
                row.measurement = old.measurement;
                row.cross = old.cross;
                row.attempted_frame = old.attempted_frame;
            }
        }
        self.retain_shared_state(previous);
    }

    fn retain_shared_state(&mut self, previous: &Self) {
        self.touch();
        self.constraints.clone_from(&previous.constraints);
        self.generation = previous.generation;
        self.diagnostics = previous
            .diagnostics
            .as_ref()
            .and_then(|diagnostics| diagnostics.surviving(&self.positions));
        if let Some(empty) = self.empty.take() {
            self.track_all_empty(empty.owed);
        }
    }

    /// Files the empty rows of a rebuilt index again, now that it has the generation that
    /// tells whether a measurement holds. Not inlined, as [`EmptyRows::of`].
    #[cold]
    #[inline(never)]
    fn track_all_empty(&mut self, rows: BTreeSet<RowPosition>) {
        for position in rows {
            self.track_empty(position);
        }
    }

    /// Changes list-wide validity in constant row work, retaining all extent hints.
    pub(super) fn constrain(&mut self, constraints: Constraints) {
        if self.constraints != constraints {
            self.touch();
            self.constraints = constraints;
            self.generation = self.generation.wrapping_add(1);
            if let Some(rows) = self.empty.as_deref_mut()
                && !rows.settled.is_empty()
            {
                rows.owed.append(&mut rows.settled);
                self.window = None;
            }
        }
    }

    /// Invalidates one known row without touching its provisional extent.
    pub(super) fn invalidate(&mut self, id: NodeId) {
        self.touch();
        let position = self.position(id);
        let row = self.row_mut(position);
        if let Measurement::Valid(signature) = row.measurement {
            row.measurement = Measurement::Stale(signature);
        }
        self.track_empty(position);
    }

    /// Applies the row's effective cross constraint and prevents same-frame retries.
    pub(super) fn needs_measurement(&mut self, id: NodeId, cross: f32, frame: u64) -> bool {
        let position = self.position(id);
        let row = self.row_mut(position);
        if row.cross != cross.to_bits() {
            row.cross = cross.to_bits();
            self.invalidate(id);
        }
        !self.measured(id) && self.row(position).attempted_frame != Some(frame)
    }

    /// Records the surface pass identity separately from validity and hint retention.
    pub(super) fn attempted(&mut self, id: NodeId, frame: u64) {
        self.row_mut(self.position(id)).attempted_frame = Some(frame);
    }

    /// Whether a surviving row has a measured hint, even if its signature is stale.
    #[cfg(test)]
    pub(super) fn has_extent_hint(&self, id: NodeId) -> bool {
        self.positions.get(&id).is_some_and(|&position| {
            !matches!(self.row(position).measurement, Measurement::Unknown)
        })
    }

    /// Lazy generation mismatches are stale even for evicted or hidden rows.
    pub(super) fn measured(&self, id: NodeId) -> bool {
        self.is_measured(self.row(self.position(id)))
    }

    fn is_measured(&self, row: &Row) -> bool {
        matches!(row.measurement,
            Measurement::Valid(signature) if signature.generation == self.generation)
    }

    /// Rejects hostile geometry before it can reach prefix or placement arithmetic.
    /// A row queues at most one diagnostic per measurement signature, so remeasuring
    /// under an unchanged signature stays silent and a changed signature reports
    /// again. The queue holds at most [`MAX_EXTENT_DIAGNOSTICS`], dropping the oldest.
    pub(super) fn accept_measurement(&mut self, id: NodeId, extent: f64) -> bool {
        self.touch();
        let position = self.position(id);
        let signature = Signature {
            generation: self.generation,
            cross: self.row(position).cross,
        };
        self.row_mut(position).measurement = Measurement::Valid(signature);
        if self.set_extent(id, extent) {
            true
        } else {
            self.track_empty(position);
            self.diagnostics
                .get_or_insert_default()
                .reject(id, signature);
            false
        }
    }

    /// Removes every queued diagnostic, oldest first, for dispatch outside layout.
    /// Deduplication state stays, so draining never makes a row report twice.
    pub(super) fn drain_diagnostics(&mut self) -> impl Iterator<Item = ExtentDiagnostic> + '_ {
        self.diagnostics
            .as_deref_mut()
            .into_iter()
            .flat_map(|diagnostics| diagnostics.queue.drain(..))
    }

    /// Resets incompatible measurements to the declared provisional hint.
    pub(super) fn estimate(&mut self, estimate: f64) {
        // Core validates EstimatedItemExtent before any config reaches the renderer.
        debug_assert!(estimate.is_finite() && estimate > 0.0 && estimate <= MAX_MAGNITUDE);
        self.touch();
        self.mode = ExtentMode::Estimated(estimate);
        // Every row has room now, so none is filed apart.
        self.empty = None;
        self.zero_extents = false;
        for position in (0..self.rows.len()).map(RowPosition) {
            let row = self.row_mut(position);
            row.extent = estimate;
            row.measurement = Measurement::Unknown;
            row.attempted_frame = None;
            self.update_tree(position);
        }
    }

    #[cfg(test)]
    pub(super) fn diagnostics(&self) -> VecDeque<ExtentDiagnostic> {
        self.diagnostics
            .as_ref()
            .map(|diagnostics| diagnostics.queue.clone())
            .unwrap_or_default()
    }

    #[cfg(test)]
    pub(super) fn reported_rows(&self) -> usize {
        self.diagnostics
            .as_ref()
            .map_or(0, |diagnostics| diagnostics.reported.len())
    }

    /// Uncapped logical start of an indexed row.
    pub(super) fn start(&self, id: NodeId, gap: f64, padding_start: f64) -> f64 {
        padding_start + self.prefix_summary(self.position(id)).points(gap)
    }

    /// Uncapped logical end; hidden rows have zero effective extent.
    pub(super) fn end(&self, id: NodeId, gap: f64, padding_start: f64) -> f64 {
        let row = self.row(self.position(id));
        self.start(id, gap, padding_start) + if row.visible { row.extent } else { 0.0 }
    }

    /// Full logical content length with padding; per-row bounds keep the sum finite.
    pub(super) fn total(&self, gap: f64, padding_start: f64, padding_end: f64) -> f64 {
        let summary = self.summary(1);
        padding_start
            + padding_end
            + summary.extent_sum
            + count_points(summary.visible_count.saturating_sub(1)) * gap
    }

    /// First positive row whose end is strictly after offset, or None after all rows.
    /// Gaps select the following positive row; zero rows still count for gap spacing.
    pub(super) fn seek(&self, offset: f64, gap: f64, padding_start: f64) -> Option<NodeId> {
        if offset.is_nan() {
            return None;
        }
        let mut cursor = 1;
        let mut prefix = Summary::default();
        if self.summary(cursor).extent_sum <= 0.0 {
            return None;
        }
        while cursor < self.capacity {
            cursor *= 2;
            let left = self.summary(cursor);
            let through_left = prefix.combine(left);
            if left.visible_count == 0 || padding_start + through_left.points(gap) <= offset {
                prefix = through_left;
                cursor += 1;
            }
        }
        if cursor - self.capacity >= self.rows.len() {
            return None;
        }
        let row = self.row(RowPosition(cursor - self.capacity));
        if row.visible && row.extent > 0.0 && self.end(row.id, gap, padding_start) > offset {
            return Some(row.id);
        }
        // The charged interval can end in a gap or a zero row. Find the next
        // positive subtree once, rather than root-searching each zero row.
        while cursor > 1 {
            if cursor & 1 == 0 && self.summary(cursor + 1).extent_sum > 0.0 {
                cursor += 1;
                while cursor < self.capacity {
                    cursor *= 2;
                    if self.summary(cursor).extent_sum <= 0.0 {
                        cursor += 1;
                    }
                }
                return Some(self.row(RowPosition(cursor - self.capacity)).id);
            }
            cursor /= 2;
        }
        None
    }
}

/// The row geometry that keyed anchoring reads, shared by the index of mounted rows
/// ([`RowIndex`], keyed by `NodeId`) and the index of logical rows of a windowed list
/// (`LogicalRows`, keyed by `LogicalRow`). Both follow one set of rules: every
/// visible row is followed by one gap, hidden rows take neither space nor gap, starts,
/// ends and total content length remain f64 logical points. Callers are
/// generic over it, so each index gets its own monomorphized code and no dynamic
/// dispatch.
pub(super) trait ListRows {
    /// What names one row of this index.
    type Key: Copy + PartialEq + std::fmt::Debug;

    /// First positive row whose end is strictly after `offset`, or None after all
    /// rows. An offset in a gap or on zero rows selects the following positive row.
    fn seek(&self, offset: f64, gap: f64, padding_start: f64) -> Option<Self::Key>;

    /// Last positive visible row.
    fn last_positive(&self) -> Option<Self::Key>;

    /// Uncapped logical start of `key`, which the index must hold.
    fn start(&self, key: Self::Key, gap: f64, padding_start: f64) -> f64;

    /// Uncapped logical end of `key`, which the index must hold; a hidden row ends
    /// where it starts.
    fn end(&self, key: Self::Key, gap: f64, padding_start: f64) -> f64;

    /// Full logical content length with padding.
    fn total(&self, gap: f64, padding_start: f64, padding_end: f64) -> f64;

    /// Visibility and retained extent of `key`, or None when the index does not hold
    /// it. A hidden row keeps the extent it takes when shown again.
    fn row_info(&self, key: Self::Key) -> Option<(bool, f64)>;

    /// Nearest positive row strictly after (or before) `key`, which the index must
    /// hold.
    fn positive_neighbor(&self, key: Self::Key, after: bool) -> Option<Self::Key>;

    /// Visible rows strictly before `key`, which the index must hold, whether or not
    /// `key` itself is hidden. Fixed lists place a row at `rank · stride`.
    fn rank(&self, key: Self::Key) -> usize;

    /// Retained extent of `key`, which the index must hold: the extent a hidden row
    /// takes when shown again, as [`Self::row_info`] reports it.
    fn extent(&self, key: Self::Key) -> f64 {
        self.row_info(key)
            .unwrap_or_else(|| unreachable!("callers query rows the index holds"))
            .1
    }

    /// Whether the index itself is in estimated mode, when it records a mode. Only
    /// for the debug check that list geometry and its index agree on the mode.
    fn records_estimated(&self) -> Option<bool> {
        None
    }
}

// Forwards to the inherent methods, which keep their v17 names for direct callers.
impl ListRows for RowIndex {
    type Key = NodeId;

    #[inline]
    fn seek(&self, offset: f64, gap: f64, padding_start: f64) -> Option<NodeId> {
        Self::seek(self, offset, gap, padding_start)
    }

    #[inline]
    fn last_positive(&self) -> Option<NodeId> {
        Self::last_positive(self)
    }

    #[inline]
    fn start(&self, key: NodeId, gap: f64, padding_start: f64) -> f64 {
        Self::start(self, key, gap, padding_start)
    }

    #[inline]
    fn end(&self, key: NodeId, gap: f64, padding_start: f64) -> f64 {
        Self::end(self, key, gap, padding_start)
    }

    #[inline]
    fn total(&self, gap: f64, padding_start: f64, padding_end: f64) -> f64 {
        Self::total(self, gap, padding_start, padding_end)
    }

    #[inline]
    fn row_info(&self, key: NodeId) -> Option<(bool, f64)> {
        Self::row_info(self, key)
    }

    #[inline]
    fn positive_neighbor(&self, key: NodeId, after: bool) -> Option<NodeId> {
        Self::positive_neighbor(self, key, after)
    }

    #[inline]
    fn rank(&self, key: NodeId) -> usize {
        Self::rank(self, key)
    }

    fn records_estimated(&self) -> Option<bool> {
        Some(matches!(self.mode, ExtentMode::Estimated(_)))
    }
}

fn count_points(count: usize) -> f64 {
    f64::from(u32::try_from(count).unwrap_or_else(|_| unreachable!("core row budget fits u32")))
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod rebuild_tests {
    use super::*;

    #[test]
    fn fused_rebuild_matches_separate_hint_and_metadata_transfer()
    -> Result<(), dekto_core::ValueError> {
        let identities = (1..=6).map(NodeId::new).collect::<Result<Vec<_>, _>>()?;
        let mut old =
            RowIndex::build_extents(identities.iter().copied().map(|id| (id, true, 20.0)));
        old.mode = ExtentMode::Estimated(20.0);
        old.constrain(Constraints {
            axis: Some(ListAxis::Vertical),
            cross: 100.0_f32.to_bits(),
            scale: 2.0_f32.to_bits(),
            inherited: Vec::new(),
            fonts: 0,
        });
        for (position, id) in identities.iter().copied().enumerate() {
            assert!(old.needs_measurement(id, 100.0, 7));
            old.attempted(id, 7);
            if position % 3 == 0 {
                assert!(old.accept_measurement(id, 33.0));
            } else if position % 3 == 1 {
                assert!(old.accept_measurement(id, 42.0));
                old.invalidate(id);
            } else {
                assert!(!old.accept_measurement(id, f64::NAN));
            }
        }
        let inserted = NodeId::new(99)?;
        let mut preserved_order = identities.clone();
        preserved_order.insert(2, inserted);
        preserved_order.remove(4);
        let reversed_order = identities
            .iter()
            .copied()
            .rev()
            .skip(1)
            .chain([inserted])
            .collect();
        for (order, expected_probes) in [(preserved_order, 2), (reversed_order, 6)] {
            let before = old.retention_probes.get();
            let rows = || {
                order
                    .iter()
                    .copied()
                    .enumerate()
                    .map(|(position, id)| (id, position % 2 == 0))
            };
            let mut expected = RowIndex::build_extents(rows().map(|(id, visible)| {
                let extent = if old.has_extent_hint(id) {
                    old.row_info(id)
                        .expect("a retained hint names an old row")
                        .1
                } else {
                    60.0
                };
                (id, visible, extent)
            }));
            expected.retain_measurements(&old);
            let actual = RowIndex::rebuild(rows(), ExtentMode::Estimated(60.0), Some(&old));
            assert_eq!(old.retention_probes.get() - before, expected_probes);
            assert_eq!(actual.constraints, expected.constraints);
            assert_eq!(actual.generation, expected.generation);
            assert_eq!(
                actual.total(3.0, 2.0, 4.0).to_bits(),
                expected.total(3.0, 2.0, 4.0).to_bits()
            );
            for id in order {
                let actual_row = actual.row(actual.position(id));
                let expected_row = expected.row(expected.position(id));
                assert_eq!(actual_row.extent.to_bits(), expected_row.extent.to_bits());
                assert_eq!(actual_row.visible, expected_row.visible);
                assert_eq!(actual_row.measurement, expected_row.measurement);
                assert_eq!(actual_row.cross, expected_row.cross);
                assert_eq!(actual_row.attempted_frame, expected_row.attempted_frame);
                assert_eq!(
                    actual.start(id, 3.0, 2.0).to_bits(),
                    expected.start(id, 3.0, 2.0).to_bits()
                );
            }
            assert_eq!(actual.reported_rows(), expected.reported_rows());
            assert_eq!(actual.diagnostics(), expected.diagnostics());
        }
        Ok(())
    }
}
