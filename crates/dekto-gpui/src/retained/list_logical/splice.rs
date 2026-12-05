//! One commit's structural edits: splice maps from old rows to new, validated before
//! anything changes, and the commit's atomic application of its splices, estimate and
//! collapses.
use super::{
    Chunk, ChunkBuilder, ChunkSource, ChunkStore, LogicalRow, LogicalRows, LogicalRowsError,
    MAX_LOGICAL_ROWS, PendingEdits, Splice, narrow, valid_extent,
};

impl LogicalRows {
    /// The rows that one commit's `splices`, then [`Self::set_estimate`] of
    /// `estimate`, then [`Self::set_collapsed_many`] of `collapses` would leave,
    /// readable while this index still holds the rows before them. Validates all
    /// three as those calls do, in O(M) for M edits, so [`Self::edit`] of the same
    /// arguments afterwards cannot fail. `splices` must come from
    /// [`Self::splice_map`] of an index with this one's count, and `collapses` name
    /// rows after the splices.
    pub(in crate::retained) fn pending<'edits>(
        &'edits self,
        splices: &'edits SpliceMap,
        collapses: &'edits [(LogicalRow, bool)],
        estimate: f64,
    ) -> Result<PendingEdits<'edits>, LogicalRowsError> {
        if splices.old_count != self.count() {
            return Err(LogicalRowsError::SpliceMapCount {
                map: splices.old_count,
                count: self.count(),
            });
        }
        let estimate = valid_extent(estimate)?;
        let mut previous = None;
        for &(row, _) in collapses {
            if row.0 >= splices.new_count {
                return Err(LogicalRowsError::RowOutOfRange {
                    row: row.0,
                    count: splices.new_count,
                });
            }
            if previous.is_some_and(|previous| previous >= row.0) {
                return Err(LogicalRowsError::CollapseNotAscending);
            }
            previous = Some(row.0);
        }
        Ok(PendingEdits {
            rows: self,
            splices,
            collapses,
            estimate,
        })
    }

    /// Applies one commit's edits atomically: its `splices` in one merge pass, then
    /// its `estimate`, then its `collapses`, after validating all three as
    /// [`Self::pending`] does. A rejected call leaves the index unchanged.
    pub(in crate::retained) fn edit(
        &mut self,
        splices: &SpliceMap,
        collapses: &[(LogicalRow, bool)],
        estimate: f64,
    ) -> Result<(), LogicalRowsError> {
        self.pending(splices, collapses, estimate)?;
        self.apply(&splices.hunks);
        self.set_estimate(estimate)?;
        self.set_collapsed_many(collapses.iter().copied())
    }

    /// Applies one commit's splices in a single merge pass, then rebuilds the tree
    /// once: O(C + S·64). Inserted rows are never measured; removed rows' remembered
    /// extents are dropped. Every splice is validated against the running count before
    /// anything changes. Returns the new count.
    ///
    /// Test-only: commits apply their splice map with [`Self::edit`]; tests use this
    /// form to splice without building a map first.
    #[cfg(test)]
    pub(in crate::retained) fn splice(
        &mut self,
        splices: &[Splice],
    ) -> Result<u32, LogicalRowsError> {
        self.apply(&self.validate(splices)?);
        Ok(self.count())
    }

    /// Validates one commit's splices against this index and returns how they
    /// renumber its rows, in O(S). The index is unchanged.
    pub(in crate::retained) fn splice_map(
        &self,
        splices: &[Splice],
    ) -> Result<SpliceMap, LogicalRowsError> {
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

    /// Applies validated splices by rewriting only their intersected chunks and
    /// immediate neighbours. Work is proportional to removed chunks plus splices,
    /// with the chunk store's amortized insertion cost; untouched chunks stay put.
    pub(in crate::retained) fn splice_local(
        &mut self,
        splices: &[Splice],
    ) -> Result<(), LogicalRowsError> {
        self.validate(splices)?;
        for splice in splices {
            if self.count() == 0 {
                self.store = ChunkStore::new(vec![Chunk::Uniform {
                    count: splice.insert,
                }]);
                continue;
            }
            let first = self.locate(LogicalRow(splice.at.min(self.count() - 1)));
            let last = self.locate(LogicalRow(
                (splice.at + splice.remove).min(self.count() - 1),
            ));
            let mut positions = Vec::new();
            if let Some(previous) = self
                .store
                .neighbor(first.position, false, |summary| summary.rows > 0)
            {
                positions.push(previous);
            }
            let mut position = first.position;
            positions.push(position);
            while position != last.position {
                position = self
                    .store
                    .neighbor(position, true, |summary| summary.rows > 0)
                    .unwrap_or_else(|| unreachable!("bounded splice endpoints"));
                positions.push(position);
            }
            if let Some(next) = self
                .store
                .neighbor(last.position, true, |summary| summary.rows > 0)
            {
                positions.push(next);
            }
            let start = self.store.rows_before(
                *positions
                    .first()
                    .unwrap_or_else(|| unreachable!("splice names a chunk")),
            );
            self.store.rewrite(&positions, |chunks| {
                let mut source = ChunkSource::new(chunks);
                let mut builder = ChunkBuilder::with_capacity(positions.len() + 2);
                source.take(splice.at - start, |chunk| builder.push(chunk));
                source.take(splice.remove, drop);
                builder.push(Chunk::Uniform {
                    count: splice.insert,
                });
                for chunk in source.rest() {
                    builder.push(chunk);
                }
                builder.chunks
            });
        }
        Ok(())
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
pub(in crate::retained) enum Mapped {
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
pub(in crate::retained) struct Survivor {
    /// The row before the splices.
    pub(in crate::retained) old: LogicalRow,
    /// The same row after them.
    pub(in crate::retained) new: LogicalRow,
}

/// Where a row of the index after a commit came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::retained) enum Origin {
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
pub(in crate::retained) struct SpliceMap {
    /// Ascending, disjoint in both coordinates.
    hunks: Vec<OldSplice>,
    old_count: u32,
    new_count: u32,
}

impl SpliceMap {
    /// Rows before the splices.
    pub(in crate::retained) fn old_count(&self) -> u32 {
        self.old_count
    }

    /// Rows after the splices.
    pub(in crate::retained) fn new_count(&self) -> u32 {
        self.new_count
    }

    #[expect(
        clippy::indexing_slicing,
        reason = "callers pass indices below the hunk count: partition points they bounds-check first, or a neighbour of one"
    )]
    fn hunk(&self, index: usize) -> OldSplice {
        debug_assert!(index < self.hunks.len());
        test_count!(super::HUNK_PROBES);
        self.hunks[index]
    }

    /// Hunks wholly before old `row`: an insertion at `row` comes before it. O(log S).
    fn hunks_before_old(&self, row: u32) -> usize {
        self.hunks.partition_point(|hunk| {
            test_count!(super::HUNK_PROBES);
            hunk.old_end() <= row
        })
    }

    /// Hunks whose inserted rows all lie before new `row`. O(log S).
    fn hunks_before_new(&self, row: u32) -> usize {
        self.hunks.partition_point(|hunk| {
            test_count!(super::HUNK_PROBES);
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
    pub(in crate::retained) fn map_row(&self, row: LogicalRow) -> Mapped {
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
    pub(in crate::retained) fn origin(&self, row: LogicalRow) -> Origin {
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
