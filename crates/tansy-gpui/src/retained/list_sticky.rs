//! Sparse sticky intervals, independent of mounted slots and row geometry.
//! Every header ends the previous interval, even when hidden or zero-extent.
//! Sticky items are interval starts too, without inventing section boundaries.
use tansy_core::{ListMetadata, ListRowKind};

use super::list_logical::LogicalRow;

#[cfg(test)]
mod tests;

#[cfg(test)]
thread_local! {
    static COMPARISONS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Boundary comparisons on this test thread, for measured selection complexity tests.
#[cfg(test)]
pub(super) fn comparison_count() -> usize {
    COMPARISONS.with(std::cell::Cell::get)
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

/// O(H) storage built in one pass from core's validated sorted metadata.
/// Queries and visibility updates cost O(log H), irrespective of hidden runs.
#[derive(Debug, Default)]
pub(super) struct StickyIndex {
    boundaries: Vec<Boundary>,
    non_items: Vec<LogicalRow>,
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
        index
    }

    /// Governing sticky marker at or before `row`, regardless of visibility.
    /// A nonsticky header terminates the interval and yields no active marker.
    pub(super) fn active(&self, row: LogicalRow) -> Option<LogicalRow> {
        self.governing(row)
            .filter(|boundary| boundary.sticky)
            .map(|boundary| boundary.row)
    }

    /// Drawable governing marker, with no fallback across a hidden/empty boundary.
    /// One binary search and one visibility probe suffice even for 10,000 hidden
    /// markers. Callers must update visibility when collapse or extent changes.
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
    /// never push a marker. Hidden and zero-extent boundaries still do.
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

    /// Number of header/decoration rows strictly before `row`, including hidden
    /// rows. Combine with native collapse ranks for visible accessibility counts.
    pub(super) fn non_item_rank(&self, row: LogicalRow) -> u32 {
        let rank = partition(&self.non_items, |non_item| *non_item < row);
        // Core caps the entire table at 65,536 entries, so its prefix fits u32.
        #[allow(clippy::cast_possible_truncation)]
        let rank = rank as u32;
        rank
    }

    /// Number of declared item rows strictly before `row`, including hidden rows.
    /// Sticky items retain item membership. This is not a visible-layout rank.
    pub(super) fn item_rank(&self, row: LogicalRow) -> ItemRank {
        ItemRank(row.0 - self.non_item_rank(row))
    }
}

fn partition<T>(entries: &[T], mut before: impl FnMut(&T) -> bool) -> usize {
    entries.partition_point(|entry| {
        #[cfg(test)]
        COMPARISONS.with(|count| count.set(count.get() + 1));
        before(entry)
    })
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
    pub(super) node: Option<tansy_core::NodeId>,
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
        node: Option<tansy_core::NodeId>,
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
