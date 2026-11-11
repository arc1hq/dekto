//! Binding of a windowed list's mounted children to its logical rows. Child `k` in
//! core order is the `k`-th logical index of the concatenated mounted runs, so the
//! binding stores the runs (at most 16 on the wire) with their first child position
//! and the children in core order, never a per-row map. Lookups in either direction
//! are a binary search over runs; a window over the rows is a walk over the runs
//! inside it, with every unmounted stretch reported as one placeholder span.
use tansy_core::{ListRun, NodeId};

use super::list_logical::LogicalRow;

// Per-thread, so parallel tests cannot see each other's work.
#[cfg(test)]
thread_local! {
    static SPAN_STEPS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[cfg(test)]
fn count_step() {
    SPAN_STEPS.with(|steps| steps.set(steps.get() + 1));
}

/// Position of a mounted child in its list's core child order. A distinct index space
/// from [`LogicalRow`]: slot `k` is the `k`-th mounted row, whatever its logical row.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(super) struct MountedSlot(pub(super) u32);

/// Why mounted runs and children could not be bound. Construction either succeeds
/// or returns one of these; it never binds a partial or inconsistent declaration.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub(super) enum RunBindingError {
    /// A run that is empty, starts before the previous run ends, or ends past the
    /// logical count.
    #[error("mounted run {run} is empty, overlaps the previous run or ends past {count} rows")]
    InvalidRun {
        /// Position of the run in the declaration.
        run: usize,
        /// The logical count the runs were checked against.
        count: u32,
    },
    /// The runs bind a different number of rows than the list has children.
    #[error("mounted runs bind {runs} rows but the list has {children} children")]
    ChildCount {
        /// Rows the runs declare, summed.
        runs: u32,
        /// Children the list has in core order.
        children: usize,
    },
}

/// One mounted run: logical rows `[start, end)` bound to the children from
/// `first_slot` on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct BoundRun {
    start: u32,
    end: u32,
    first_slot: u32,
}

impl BoundRun {
    fn slot_end(self) -> u32 {
        self.first_slot + (self.end - self.start)
    }
}

/// Mounted children of one windowed list, bound to logical rows. Invariants, upheld by
/// [`Self::new`], the only constructor: runs are nonempty, ascending and disjoint
/// (adjacent runs are allowed), end at or before `count`, and their `first_slot`s are
/// the running sums of their lengths, which total `children.len()`. Every count fits
/// u32 because disjoint runs inside `count` hold at most `count` rows.
///
/// Costs: built in O(M + R) for M children and R runs; logical row to slot and slot to
/// logical row O(log R); slot to node O(1); see [`Spans`] for window walks.
#[derive(Clone, Debug)]
pub(super) struct RunBinding {
    count: u32,
    runs: Box<[BoundRun]>,
    children: Box<[NodeId]>,
}

impl RunBinding {
    /// Binds `children`, in core order, to the logical rows of `runs` over `count`
    /// logical rows: a list's [`tansy_core::ListRowsState`] `count()` and `mounted()`,
    /// and its direct children. Runs are checked before any child is read.
    pub(super) fn new(
        count: u32,
        runs: &[ListRun],
        children: impl IntoIterator<Item = NodeId>,
    ) -> Result<Self, RunBindingError> {
        let mut bound = Vec::with_capacity(runs.len());
        let mut previous_end = 0;
        let mut slots = 0_u32;
        for (position, run) in runs.iter().enumerate() {
            let end = run
                .start
                .checked_add(run.count)
                .filter(|&end| run.count > 0 && run.start >= previous_end && end <= count)
                .ok_or(RunBindingError::InvalidRun {
                    run: position,
                    count,
                })?;
            bound.push(BoundRun {
                start: run.start,
                end,
                first_slot: slots,
            });
            // Disjoint runs inside `count` rows hold at most `count` rows.
            slots += run.count;
            previous_end = end;
        }
        let children: Box<[NodeId]> = children.into_iter().collect();
        if children.len() != slots as usize {
            return Err(RunBindingError::ChildCount {
                runs: slots,
                children: children.len(),
            });
        }
        Ok(Self {
            count,
            runs: bound.into_boxed_slice(),
            children,
        })
    }

    /// Logical row count the runs were bound over.
    pub(super) fn count(&self) -> u32 {
        self.count
    }

    /// Mounted children, which is the number of rows the runs bind.
    pub(super) fn mounted(&self) -> u32 {
        // `new` checked the child count against the u32 run total.
        u32::try_from(self.children.len()).unwrap_or_else(|_| unreachable!("runs bind u32 rows"))
    }

    /// Runs from the first one that ends after `row`, in O(log R).
    // `partition_point` returns at most the run count, so the slice is in bounds.
    #[allow(clippy::indexing_slicing)]
    fn runs_from(&self, row: u32) -> &[BoundRun] {
        let first = self.runs.partition_point(|run| {
            #[cfg(test)]
            count_step();
            run.end <= row
        });
        &self.runs[first..]
    }

    /// The child slot bound to `row`, or None when `row` is not mounted (including a
    /// row at or past the count), in O(log R).
    pub(super) fn slot(&self, row: LogicalRow) -> Option<MountedSlot> {
        self.runs_from(row.0)
            .first()
            .filter(|run| run.start <= row.0)
            .map(|run| MountedSlot(run.first_slot + (row.0 - run.start)))
    }

    /// Whether `row` has a mounted child, in O(log R).
    pub(super) fn is_mounted(&self, row: LogicalRow) -> bool {
        self.slot(row).is_some()
    }

    /// The logical row bound to child `slot`, or None at or past the child count, in
    /// O(log R).
    pub(super) fn row(&self, slot: MountedSlot) -> Option<LogicalRow> {
        let run = self.runs.partition_point(|run| run.slot_end() <= slot.0);
        self.runs
            .get(run)
            .map(|run| LogicalRow(run.start + (slot.0 - run.first_slot)))
    }

    /// The child at `slot`, or None at or past the child count, in O(1).
    pub(super) fn node(&self, slot: MountedSlot) -> Option<NodeId> {
        self.children.get(slot.0 as usize).copied()
    }

    /// Spans of logical rows `[first, end)`. The caller guarantees
    /// `first <= end <= count`; [`super::list_logical::LogicalRows::spans`] checks it.
    pub(super) fn spans_within(&self, first: LogicalRow, end: LogicalRow) -> Spans<'_> {
        debug_assert!(first <= end && end.0 <= self.count);
        Spans {
            runs: self.runs_from(first.0),
            cursor: first.0,
            end: end.0,
        }
    }
}

/// One item of a window walk.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum RowSpan {
    /// A logical row with a mounted child. The row may be collapsed; the caller
    /// reads that from its index.
    Mounted {
        /// The mounted logical row.
        row: LogicalRow,
        /// Its child's position in core order; [`RunBinding::node`] names the child.
        slot: MountedSlot,
    },
    /// A maximal stretch of consecutive unmounted rows within the walked range: one
    /// item however many rows it holds.
    Placeholder {
        /// First unmounted row of the stretch.
        first: LogicalRow,
        /// Rows in the stretch, at least one.
        count: u32,
    },
}

/// Walk over a logical range in row order, from [`RunBinding::spans_within`]. Yields
/// one item per mounted row and one per maximal unmounted stretch, so a walk costs
/// O(log R + runs inside the range + mounted rows yielded), never O(rows in range).
///
/// Invariant: while `cursor < end`, the first remaining run ends after `cursor`.
#[derive(Clone, Debug)]
pub(super) struct Spans<'binding> {
    runs: &'binding [BoundRun],
    cursor: u32,
    end: u32,
}

impl Iterator for Spans<'_> {
    type Item = RowSpan;

    fn next(&mut self) -> Option<RowSpan> {
        if self.cursor >= self.end {
            return None;
        }
        #[cfg(test)]
        count_step();
        match self.runs.split_first() {
            Some((run, rest)) if run.start <= self.cursor => {
                debug_assert!(self.cursor < run.end);
                let row = self.cursor;
                self.cursor += 1;
                if self.cursor == run.end {
                    self.runs = rest;
                }
                Some(RowSpan::Mounted {
                    row: LogicalRow(row),
                    slot: MountedSlot(run.first_slot + (row - run.start)),
                })
            }
            next => {
                let stop = next.map_or(self.end, |(run, _)| run.start.min(self.end));
                let first = self.cursor;
                self.cursor = stop;
                Some(RowSpan::Placeholder {
                    first: LogicalRow(first),
                    count: stop - first,
                })
            }
        }
    }
}

impl std::iter::FusedIterator for Spans<'_> {}

#[cfg(test)]
mod tests;
