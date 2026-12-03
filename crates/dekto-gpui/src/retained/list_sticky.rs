//! Sparse sticky intervals, independent of mounted slots and row geometry.
//! Every header ends the previous interval, even when hidden or zero-extent.
//! Sticky items are interval starts too, without inventing section boundaries.
use dekto_core::{ListMetadata, ListRowKind};

use super::list_logical::LogicalRow;

#[cfg(test)]
mod tests;

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    static COMPARISONS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Boundary comparisons on this test thread, for measured selection complexity tests.
#[cfg(any(test, feature = "test-support"))]
pub(super) fn comparison_count() -> usize {
    COMPARISONS.with(std::cell::Cell::get)
}

/// Test-support selection scope counts early returns as well as ready placements.
#[cfg(feature = "test-support")]
pub(super) struct SelectionWork(usize);

/// Thread-local selection totals, with a read-reset comparison high-water mark.
#[cfg(feature = "test-support")]
#[derive(Clone, Copy)]
pub(super) struct SelectionCounts {
    pub(super) selections: usize,
    pub(super) max_comparisons: usize,
}

#[cfg(feature = "test-support")]
thread_local! {
    static SELECTIONS: std::cell::Cell<SelectionCounts> = const {
        std::cell::Cell::new(SelectionCounts { selections: 0, max_comparisons: 0 })
    };
}

#[cfg(feature = "test-support")]
impl SelectionWork {
    pub(super) fn begin() -> Self {
        Self(comparison_count())
    }

    pub(super) fn counts() -> SelectionCounts {
        SELECTIONS.with(|work| {
            let counts = work.get();
            work.set(SelectionCounts {
                max_comparisons: 0,
                ..counts
            });
            counts
        })
    }
}

#[cfg(feature = "test-support")]
impl Drop for SelectionWork {
    fn drop(&mut self) {
        let comparisons = comparison_count() - self.0;
        SELECTIONS.with(|work| {
            let counts = work.get();
            work.set(SelectionCounts {
                selections: counts.selections + 1,
                max_comparisons: counts.max_comparisons.max(comparisons),
            });
        });
    }
}

/// Item position before a logical row, distinct from layout's visible-row rank.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct ItemRank(pub(super) u32);

#[derive(Clone, Copy, Debug)]
struct Boundary {
    row: LogicalRow,
    sticky: bool,
    drawable: bool,
}

/// A governing marker and the boundary that pushes it, independent of visibility.
pub(super) struct StickyInterval {
    pub(super) row: LogicalRow,
    pub(super) next: Option<LogicalRow>,
}

/// O(H) storage built in one pass from core's validated sorted metadata.
/// Queries and visibility updates cost O(log H), irrespective of hidden runs.
#[derive(Debug, Default)]
pub(super) struct StickyIndex {
    boundaries: Vec<Boundary>,
    non_items: Vec<LogicalRow>,
    collapsed: CollapsedMarkers,
}

impl StickyIndex {
    /// Builds a fresh metadata generation in O(H). Unknown visibility defaults to
    /// drawable; callers then replay known collapsed/zero-extent marker states.
    pub(super) fn new(metadata: &ListMetadata) -> Self {
        let mut index = Self::default();
        for entry in metadata.entries() {
            let row = LogicalRow(entry.index());
            if entry.kind() != ListRowKind::Item {
                index.non_items.push(row);
            }
            if entry.kind() == ListRowKind::Header || entry.sticky() {
                index.boundaries.push(Boundary {
                    row,
                    sticky: entry.sticky(),
                    drawable: true,
                });
            }
        }
        index.collapsed = CollapsedMarkers::new(index.non_items.len());
        index
    }

    /// Governing sticky marker at or before `row`, regardless of visibility.
    /// A nonsticky header terminates the interval and yields no active marker.
    pub(super) fn active(&self, row: LogicalRow) -> Option<LogicalRow> {
        self.governing(row)
            .filter(|boundary| boundary.sticky)
            .map(|boundary| boundary.row)
    }

    /// Resolves the governing sticky row and its strict successor in one search.
    /// Visibility is deliberately refreshed by the caller before drawing.
    pub(super) fn interval(&self, row: LogicalRow) -> Option<StickyInterval> {
        let end = partition(&self.boundaries, |boundary| boundary.row <= row);
        let boundary = self.boundaries.get(end.checked_sub(1)?)?;
        boundary.sticky.then(|| StickyInterval {
            row: boundary.row,
            next: self.boundaries.get(end).map(|next| next.row),
        })
    }

    /// Drawable governing marker, with no fallback across a hidden/empty boundary.
    /// One binary search and one visibility probe suffice even for 10,000 hidden
    /// markers. Test-only: it lets tests observe the flag `set_drawable` records;
    /// sticky selection checks the row's visibility and extent itself instead.
    #[cfg(test)]
    pub(super) fn drawable_active(&self, row: LogicalRow) -> Option<LogicalRow> {
        self.governing(row)
            .filter(|boundary| boundary.sticky && boundary.drawable)
            .map(|boundary| boundary.row)
    }

    fn governing(&self, row: LogicalRow) -> Option<&Boundary> {
        let end = partition(&self.boundaries, |boundary| boundary.row <= row);
        end.checked_sub(1)
            .and_then(|position| self.boundaries.get(position))
    }

    /// First header boundary or sticky item strictly after `row`. Decorations
    /// never push a marker. Hidden and zero-extent boundaries still do. Test-only:
    /// an independent check of the successor `interval` returns, which also answers
    /// for rows that no sticky marker governs.
    #[cfg(test)]
    pub(super) fn next_boundary(&self, row: LogicalRow) -> Option<LogicalRow> {
        let position = partition(&self.boundaries, |boundary| boundary.row <= row);
        self.boundaries.get(position).map(|boundary| boundary.row)
    }

    /// Sets whether a marker can draw (not collapsed and positive extent).
    /// Returns whether the row names a boundary/marker; other rows are harmless
    /// no-ops. Updating never removes a boundary or changes interval ownership.
    pub(super) fn set_drawable(&mut self, row: LogicalRow, drawable: bool) -> bool {
        let position = partition(&self.boundaries, |boundary| boundary.row < row);
        match self.boundaries.get_mut(position) {
            Some(boundary) if boundary.row == row => {
                boundary.drawable = drawable;
                true
            }
            _ => false,
        }
    }

    /// Updates one mounted marker without inspecting other metadata entries.
    pub(super) fn set_collapsed(&mut self, row: LogicalRow, collapsed: bool) {
        let position = partition(&self.non_items, |marker| *marker < row);
        if self.non_items.get(position) == Some(&row) {
            self.collapsed.set(position, collapsed);
        }
    }

    /// Visible items before `row`, given the layout's visible prefix count.
    pub(super) fn visible_item_rank(&self, row: LogicalRow, visible: u32) -> ItemRank {
        let markers = self.non_item_rank(row);
        ItemRank(visible - (markers - self.collapsed.prefix(markers as usize)))
    }

    /// Metadata kind, with undeclared rows retaining item membership.
    pub(super) fn kind(&self, row: LogicalRow) -> ListRowKind {
        if self.non_item_rank(LogicalRow(row.0 + 1)) == self.non_item_rank(row) {
            ListRowKind::Item
        } else if self
            .governing(row)
            .is_some_and(|boundary| boundary.row == row)
        {
            ListRowKind::Header
        } else {
            ListRowKind::Decoration
        }
    }

    /// Number of header/decoration rows strictly before `row`, including hidden
    /// rows. Combine with native collapse ranks for visible accessibility counts.
    pub(super) fn non_item_rank(&self, row: LogicalRow) -> u32 {
        let rank = partition(&self.non_items, |non_item| *non_item < row);
        #[expect(
            clippy::cast_possible_truncation,
            reason = "core caps the entire table at 65,536 entries, so its prefix fits u32"
        )]
        let rank = rank as u32;
        rank
    }
}

fn partition<T>(entries: &[T], mut before: impl FnMut(&T) -> bool) -> usize {
    // Counted locally and added once: core's `partition_point` instance for
    // `[LogicalRow]` lives in list_logical's codegen unit, and with one unit per
    // module (PF-4) a thread-local access inside the predicate became an
    // out-of-line call per search, which the sticky edit path pays per header.
    #[cfg(any(test, feature = "test-support"))]
    let mut comparisons = 0;
    let position = entries.partition_point(|entry| {
        #[cfg(any(test, feature = "test-support"))]
        {
            comparisons += 1;
        }
        before(entry)
    });
    #[cfg(any(test, feature = "test-support"))]
    COMPARISONS.with(|count| count.set(count.get() + comparisons));
    position
}

/// Displayed main-axis origin relative to the leading padding edge, in f64.
/// Caller supplies validated natural geometry and offset; no successor is +∞.
/// The same formula applies to vertical and horizontal lists without narrowing.
pub(super) fn sticky_origin(
    natural_start: f64,
    scroll_offset: f64,
    extent: f64,
    next_start: Option<f64>,
) -> f64 {
    (natural_start - scroll_offset)
        .max(0.0)
        .min(next_start.unwrap_or(f64::INFINITY) - scroll_offset - extent)
}

/// One header's presentation geometry in logical points relative to the
/// leading padding edge. Later paint/input stages must share this transform.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct StickyPlacement {
    pub(super) row: LogicalRow,
    pub(super) node: Option<dekto_core::NodeId>,
    pub(super) origin: f64,
    pub(super) occupied: OccupiedRect,
    pub(super) ready: bool,
}

/// Clipped logical rectangle, with x/y following the list's physical axes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct OccupiedRect {
    pub(super) x: f64,
    pub(super) y: f64,
    pub(super) width: f64,
    pub(super) height: f64,
}

/// Metadata identity is retained, so allocator address reuse cannot mask edits.
/// Storage belongs to the list index, never to a per-node rendering record.
pub(super) struct StickyState {
    metadata: ListMetadata,
    pub(super) index: StickyIndex,
    pub(super) placement: Option<StickyPlacement>,
    #[cfg(test)]
    pub(super) builds: usize,
}

impl StickyState {
    /// Initializes a new metadata generation from indexed visibility. Existing
    /// generations receive individual collapse edits instead of rescanning markers.
    pub(super) fn synchronize_visibility(
        state: &mut Option<Box<Self>>,
        metadata: &ListMetadata,
        mut visible: impl FnMut(LogicalRow) -> bool,
    ) {
        let changed = state
            .as_ref()
            .is_none_or(|state| !std::ptr::eq(state.metadata.entries(), metadata.entries()));
        Self::synchronize(state, metadata);
        if changed && let Some(state) = state {
            for entry in metadata.entries() {
                if entry.kind() != ListRowKind::Item {
                    let row = LogicalRow(entry.index());
                    state.index.set_collapsed(row, !visible(row));
                }
            }
        }
    }

    /// Reuses the immutable table identity even when an unrelated commit rebuilds
    /// mounted rows. Empty metadata requires no sticky allocation.
    pub(super) fn synchronize(state: &mut Option<Box<Self>>, metadata: &ListMetadata) {
        if metadata.is_empty() {
            *state = None;
        } else if state
            .as_ref()
            .is_none_or(|state| !std::ptr::eq(state.metadata.entries(), metadata.entries()))
        {
            #[cfg(test)]
            let builds = state.as_ref().map_or(1, |state| state.builds + 1);
            *state = Some(Box::new(Self {
                metadata: metadata.clone(),
                index: StickyIndex::new(metadata),
                placement: None,
                #[cfg(test)]
                builds,
            }));
        }
    }
}

impl StickyPlacement {
    /// Applies the mounted row's cross-axis margins to its clipped occupancy.
    pub(super) fn clip_cross(
        &mut self,
        before: f64,
        after: f64,
        cross: f64,
        clip: OccupiedRect,
        horizontal: bool,
    ) {
        let (lower, upper) = if horizontal {
            (clip.y, clip.y + clip.height)
        } else {
            (clip.x, clip.x + clip.width)
        };
        let leading = before.clamp(lower, upper);
        let extent = (cross - after).clamp(leading, upper) - leading;
        if horizontal {
            self.occupied.y = leading;
            self.occupied.height = extent;
        } else {
            self.occupied.x = leading;
            self.occupied.width = extent;
        }
    }

    /// Clips a translated row to the viewport without narrowing large prefixes.
    pub(super) fn fixed(
        row: LogicalRow,
        node: Option<dekto_core::NodeId>,
        origin: f64,
        extent: f64,
        clip: OccupiedRect,
        cross: f64,
        horizontal: bool,
    ) -> Self {
        let (lower, upper) = if horizontal {
            (clip.x, clip.x + clip.width)
        } else {
            (clip.y, clip.y + clip.height)
        };
        let leading = origin.clamp(lower, upper);
        let occupied = (origin + extent).min(upper).max(leading) - leading;
        let occupied = if horizontal {
            OccupiedRect {
                x: leading,
                y: 0.0,
                width: occupied,
                height: cross,
            }
        } else {
            OccupiedRect {
                x: 0.0,
                y: leading,
                width: cross,
                height: occupied,
            }
        };
        Self {
            row,
            node,
            origin,
            occupied,
            ready: false,
        }
    }
}

/// Fenwick counts over metadata marker positions, never over logical item rows.
#[derive(Debug, Default)]
struct CollapsedMarkers {
    values: Vec<bool>,
    counts: Vec<u32>,
}

impl CollapsedMarkers {
    fn new(count: usize) -> Self {
        Self {
            values: vec![false; count],
            counts: vec![0; count + 1],
        }
    }

    #[expect(
        clippy::indexing_slicing,
        reason = "positions come only from `non_items`, with exactly one value and count leaf per marker"
    )]
    fn set(&mut self, position: usize, collapsed: bool) {
        debug_assert!(position < self.values.len());
        if self.values[position] == collapsed {
            return;
        }
        self.values[position] = collapsed;
        let mut cursor = position + 1;
        while cursor < self.counts.len() {
            if collapsed {
                self.counts[cursor] += 1;
            } else {
                self.counts[cursor] -= 1;
            }
            cursor += cursor.isolate_lowest_one();
        }
    }

    #[expect(
        clippy::indexing_slicing,
        reason = "prefix ends are metadata partition results and cannot exceed the leaf count"
    )]
    fn prefix(&self, mut end: usize) -> u32 {
        debug_assert!(end <= self.values.len());
        let mut total = 0;
        while end > 0 {
            #[cfg(any(test, feature = "test-support"))]
            COMPARISONS.with(|count| count.set(count.get() + 1));
            total += self.counts[end];
            end &= end - 1;
        }
        total
    }
}
