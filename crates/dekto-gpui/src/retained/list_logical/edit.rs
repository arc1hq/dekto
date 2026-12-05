//! Row edits of a logical index: measured extents and collapse state, applied one by
//! one in place or, when a batch opens many fresh windows, in one merge pass.
use super::{
    Chunk, ChunkBuilder, ChunkPosition, ChunkSource, ChunkStore, DENSE_ROWS, DenseRows, LogicalRow,
    LogicalRows, LogicalRowsError, MERGE_PASS_RATIO, RowState, to_f32, valid_extent,
};

/// Distinct aligned 64-row windows that a sorted batch's edits open in Uniform runs.
#[derive(Clone, Copy, Debug, Default)]
struct FreshWindows {
    windows: usize,
    last: Option<u32>,
}

impl FreshWindows {
    /// Notes an edit of `row`, which lies in `chunk`; rows arrive ascending.
    fn note(&mut self, row: LogicalRow, chunk: &Chunk) {
        let window = row.0 / DENSE_ROWS;
        if matches!(chunk, Chunk::Uniform { .. }) && self.last != Some(window) {
            self.windows += 1;
            self.last = Some(window);
        }
    }
}

impl LogicalRows {
    /// Remembers a measured extent for `row`, rounded to f32 as layout measures. The
    /// first one in a Uniform run densifies the aligned 64-row window around it.
    ///
    /// Test-only: the renderer batches measurements with [`Self::set_extents`]; tests
    /// use this one-row form to drive single edits.
    #[cfg(test)]
    pub(in crate::retained) fn set_extent(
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
    ///
    /// Test-only: the renderer batches collapse edits with
    /// [`Self::set_collapsed_many`]; tests use this one-row form to drive single edits.
    #[cfg(test)]
    pub(in crate::retained) fn set_collapsed(
        &mut self,
        row: LogicalRow,
        collapsed: bool,
    ) -> Result<(), LogicalRowsError> {
        self.check_row(row)?;
        self.collapse_row(row, collapsed);
        Ok(())
    }

    /// Collapses or restores `row`, which is below the count. Restoring brings back
    /// its remembered extent, or the estimate if it has none.
    fn collapse_row(&mut self, row: LogicalRow, collapsed: bool) {
        let (state, remembered) = self.located_row(self.locate(row));
        if state.visible() != collapsed {
            return;
        }
        self.edit_row(
            row,
            |state| RowState::with(state.measured(), collapsed),
            remembered,
        );
    }

    /// Applies sorted, distinct collapse edits atomically: validation and discarding
    /// unchanged edits cost O(M log C) and empty edits keep storage untouched. The
    /// changed rows then apply one by one, or in one merge pass when they open many
    /// windows; see [`Self::merge_pass`].
    pub(in crate::retained) fn set_collapsed_many(
        &mut self,
        edits: impl IntoIterator<Item = (LogicalRow, bool)>,
    ) -> Result<(), LogicalRowsError> {
        let mut previous = None;
        let mut changed = Vec::new();
        let mut fresh = FreshWindows::default();
        for (row, collapsed) in edits {
            self.check_row(row)?;
            if previous.is_some_and(|previous| previous >= row.0) {
                return Err(LogicalRowsError::CollapseNotAscending);
            }
            previous = Some(row.0);
            let located = self.locate(row);
            if self.located_row(located).0.visible() == collapsed {
                changed.push((row, collapsed));
                fresh.note(row, self.store.chunk(located.position));
            }
        }
        if changed.len() > 1 && self.merge_pass(fresh) {
            self.edit_windows(changed, |state, extent, collapsed| {
                (RowState::with(state.measured(), collapsed), extent)
            });
        } else {
            for (row, collapsed) in changed {
                self.collapse_row(row, collapsed);
            }
        }
        Ok(())
    }

    /// Remembers one measurement pass's extents, each rounded to f32 as layout
    /// measures, keeping every row's collapse state. `extents` name distinct rows in
    /// ascending order; every edit is validated before anything changes. Edits apply
    /// one by one: O(64 + log C) in a Dense chunk, and the first in a Uniform run
    /// densifies its 64-row window locally, O(64 + log C) plus the store's amortized
    /// O(log² C) insertion. A pass that opens k windows thus costs O(k (64 + log² C))
    /// amortized, independent of C, unless k is a sixteenth of C or more, when one
    /// O(C + 64k) = O(64k) merge pass replaces it; see [`Self::merge_pass`].
    pub(in crate::retained) fn set_extents(
        &mut self,
        extents: &[(LogicalRow, f64)],
    ) -> Result<(), LogicalRowsError> {
        let mut previous = None;
        let mut edits = Vec::with_capacity(extents.len());
        let mut fresh = FreshWindows::default();
        for &(row, extent) in extents {
            self.check_row(row)?;
            if previous.is_some_and(|previous| previous >= row.0) {
                return Err(LogicalRowsError::ExtentsNotAscending);
            }
            previous = Some(row.0);
            edits.push((row, to_f32(valid_extent(extent)?)));
            fresh.note(row, self.store.chunk(self.locate(row).position));
        }
        test_count!(super::EXTENT_PASSES);
        if self.merge_pass(fresh) {
            self.edit_windows(edits, |state, _, extent| {
                (RowState::with(true, !state.visible()), extent)
            });
        } else {
            for (row, extent) in edits {
                self.edit_row(row, |state| RowState::with(true, !state.visible()), extent);
            }
        }
        Ok(())
    }

    /// Whether a batch that opens `fresh` windows in Uniform runs should rebuild in
    /// one merge pass instead of densifying each window locally. The pass costs O(C +
    /// 64k) for k windows, which is O(64k) once k is at least C / 16; below that the
    /// local edits' O(k log² C) is the cheaper bound and does not grow with C. Tests
    /// that measure thousands of fresh rows in one pass rely on the merge pass's
    /// linear chunk work.
    fn merge_pass(&self, fresh: FreshWindows) -> bool {
        fresh.windows > 0 && fresh.windows.saturating_mul(MERGE_PASS_RATIO) >= self.store.occupied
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

    /// Replaces the chunk at `position` by `pieces` and normalizes them against the
    /// chunks around it, with the result a whole rebuild would give around them, in
    /// O(log C + 64) plus the store's amortized O(log² C) insertion. In a normalized
    /// store only the replaced chunk's two neighbours can merge with the pieces. An
    /// all-Unknown Dense chunk that an in-place edit left behind becomes Uniform when
    /// it is rebuilt and may then merge one chunk further, so the run also takes in
    /// each next neighbour while it and the run's end are both uninformative.
    pub(super) fn replace(
        &mut self,
        position: ChunkPosition,
        pieces: impl IntoIterator<Item = Chunk>,
    ) {
        let mut before = self.run_side(position, false);
        let after = self.run_side(position, true);
        let replaced = before.len();
        before.reverse();
        before.push(position);
        before.extend(after);
        self.store.rewrite(&before, |chunks| {
            let mut builder = ChunkBuilder::with_capacity(chunks.len() + 2);
            let mut pieces = Some(pieces);
            for (index, chunk) in chunks.into_iter().enumerate() {
                if index == replaced {
                    for piece in pieces.take().into_iter().flatten() {
                        builder.push(piece);
                    }
                } else {
                    builder.push(chunk);
                }
            }
            builder.chunks
        });
    }

    /// Chunks after (or before) `position` that a rewrite of it must take in, nearest
    /// first; see [`Self::replace`].
    fn run_side(&self, position: ChunkPosition, after: bool) -> Vec<ChunkPosition> {
        let informative = |position| match self.store.chunk(position) {
            Chunk::Uniform { .. } => false,
            Chunk::Dense(rows) => !rows.uninformative(),
        };
        let mut side = Vec::new();
        let mut edge = position;
        while let Some(next) = self.store.neighbor(edge, after, |summary| summary.rows > 0) {
            if !side.is_empty() && (informative(edge) || informative(next)) {
                break;
            }
            side.push(next);
            edge = next;
        }
        side
    }
}
