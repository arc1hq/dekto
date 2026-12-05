//! In-place restores: a commit edits the rows it restores across, and every seeded
//! stream must match the snapshot restore bit for bit.
use super::*;

// In-place restores: a commit edits the rows it restores across (splices, estimate,
// collapses), and must restore exactly as the restore over a copy of the rows before
// it does.

/// Which branch of the restore a step took, so the stream proves it covers them all.
#[derive(Debug, Default)]
struct EditedTally {
    start: usize,
    absolute: usize,
    kept: usize,
    /// The fallback was found after the anchor, and how many of those had to step
    /// past a row the edits collapse.
    after: usize,
    stepped: usize,
    /// Fallbacks (either way) on a row that the edits make visible.
    unhidden: usize,
    before: usize,
    none: usize,
    /// Steps whose commit splices, and among them the branches they took.
    spliced: SplicedTally,
}

/// Branches of commits with splices.
#[derive(Debug, Default)]
struct SplicedTally {
    commits: usize,
    start: usize,
    absolute: usize,
    /// The anchor survived and stays visible.
    kept: usize,
    /// The anchor survived and an edit hides it.
    hidden: usize,
    /// A splice removed the anchor, or moved it (a removal plus an insertion).
    removed: usize,
    moved: usize,
    /// The nearest positive row next to the anchor was removed, so the fallback
    /// search jumped over a removed range.
    jumped: usize,
    after: usize,
    before: usize,
    unhidden: usize,
    none: usize,
    /// A splice removed the anchor and a positive row before it survives: the row
    /// an outline falls back to.
    preceded: usize,
}

impl EditedTally {
    fn add(&mut self, other: &Self) {
        self.start += other.start;
        self.absolute += other.absolute;
        self.kept += other.kept;
        self.after += other.after;
        self.stepped += other.stepped;
        self.unhidden += other.unhidden;
        self.before += other.before;
        self.none += other.none;
        let (mine, theirs) = (&mut self.spliced, &other.spliced);
        mine.commits += theirs.commits;
        mine.start += theirs.start;
        mine.absolute += theirs.absolute;
        mine.kept += theirs.kept;
        mine.hidden += theirs.hidden;
        mine.removed += theirs.removed;
        mine.moved += theirs.moved;
        mine.jumped += theirs.jumped;
        mine.after += theirs.after;
        mine.before += theirs.before;
        mine.unhidden += theirs.unhidden;
        mine.none += theirs.none;
        mine.preceded += theirs.preceded;
    }

    fn note(&mut self, rows: &LogicalRows, commit: &EditedCommit, offset: f64) -> EditedResult {
        let pending = rows.pending(&commit.map, &commit.collapses, commit.estimate)?;
        let spliced = commit.splices > 0;
        if spliced {
            self.spliced.commits += 1;
        }
        let row = match commit.position {
            _ if offset == 0.0 => {
                self.start += 1;
                self.spliced.start += usize::from(spliced);
                return Ok(());
            }
            Position::Absolute(_) => {
                self.absolute += 1;
                self.spliced.absolute += usize::from(spliced);
                return Ok(());
            }
            Position::Row(anchor) if pending.kept(anchor.key.0).is_some() => {
                self.kept += 1;
                self.spliced.kept += usize::from(spliced);
                return Ok(());
            }
            Position::Row(anchor) => anchor.key.0,
        };
        if spliced {
            match commit.map.map_row(row) {
                Mapped::Kept(_) => self.spliced.hidden += 1,
                Mapped::Removed { .. } if commit.moved => self.spliced.moved += 1,
                Mapped::Removed { .. } => self.spliced.removed += 1,
            }
            if matches!(commit.map.map_row(row), Mapped::Removed { .. })
                && pending.positive_survivor(row, false).is_some()
            {
                self.spliced.preceded += 1;
            }
        }
        let (found, after) = if let Some(found) = pending.positive_survivor(row, true) {
            (found, true)
        } else if let Some(found) = pending.positive_survivor(row, false) {
            (found, false)
        } else {
            self.none += 1;
            self.spliced.none += usize::from(spliced);
            return Ok(());
        };
        let neighbor = rows.positive_neighbor(row, after)?;
        if after {
            self.after += 1;
            self.spliced.after += usize::from(spliced);
            if neighbor != Some(found.old) {
                self.stepped += 1;
            }
        } else {
            self.before += 1;
            self.spliced.before += usize::from(spliced);
        }
        if neighbor
            .is_some_and(|neighbor| matches!(commit.map.map_row(neighbor), Mapped::Removed { .. }))
        {
            self.spliced.jumped += 1;
        }
        if !rows.row_info(found.old)?.visible {
            self.unhidden += 1;
            self.spliced.unhidden += usize::from(spliced);
        }
        Ok(())
    }
}

type EditedResult = Result<(), LogicalRowsError>;

/// One random commit of the in-place restore stream, before it applies.
struct EditedCommit {
    position: Position<LogicalRow>,
    splices: usize,
    map: SpliceMap,
    /// Whether a splice moved the anchor row: removed it and inserted rows elsewhere.
    moved: bool,
    collapses: Vec<(LogicalRow, bool)>,
    estimate: f64,
    shape: Shape,
}

/// One random hunk in old coordinates: remove `remove` rows at `at`, insert `insert`.
#[derive(Clone, Copy)]
struct Hunk {
    at: u32,
    remove: u32,
    insert: u32,
}

/// A commit's splices, in running coordinates, from up to four hunks around `anchor`
/// (an old row) and anywhere: inserts, removals and replacements near the anchor,
/// removals that take the anchor (sometimes to an end of the list), moves of a run
/// that holds the anchor, near it or far from it, and on small lists now and then a
/// replacement of every row. Returns the splices and whether a move took the anchor.
/// Removals leave at least `floor` rows, and inserts stop at `3 floor` rows.
fn random_splices(random: &mut Random, count: u32, anchor: u32, floor: u32) -> (Vec<Splice>, bool) {
    if count <= 4096 && random.next().is_multiple_of(48) {
        let splice = Splice {
            at: 0,
            remove: count,
            insert: floor * 2,
        };
        return (vec![splice], false);
    }
    let mut hunks = Vec::new();
    let mut moved = false;
    let mut budget = count.saturating_sub(floor);
    let grow = count < floor * 3;
    let size = |random: &mut Random| 1 + random.next() % 32;
    let take = |budget: &mut u32, rows: u32| {
        let rows = rows.min(*budget);
        *budget -= rows;
        rows
    };
    for _ in 0..=random.position(4) {
        let near = anchor
            .saturating_add(random.next() % 96)
            .saturating_sub(48)
            .min(count - 1);
        match random.next() % 8 {
            0 | 1 if grow => hunks.push(Hunk {
                at: near + random.next() % 2,
                remove: 0,
                insert: size(random),
            }),
            2 | 3 => {
                // Removes the anchor itself, and at times everything to one end of a
                // small list, or a few thousand rows of a large one.
                let reach = if count <= 4096 { count } else { 4096 };
                let (at, rows) = match random.next() % 4 {
                    0 => (anchor, (count - anchor).min(reach)),
                    1 => {
                        let rows = (anchor + 1).min(reach);
                        (anchor + 1 - rows, rows)
                    }
                    _ => {
                        let before = random.next() % 8;
                        let at = anchor.saturating_sub(before);
                        (at, (before + size(random)).min(count - at))
                    }
                };
                hunks.push(Hunk {
                    at,
                    remove: take(&mut budget, rows),
                    insert: 0,
                });
            }
            4 => {
                let (removal, insertion) = random_move(random, count, anchor, near);
                moved |= removal.at + removal.remove > anchor;
                hunks.extend([removal, insertion]);
            }
            5 => hunks.push(Hunk {
                at: near,
                remove: take(&mut budget, size(random).min(count - near)),
                insert: if grow { size(random) } else { 0 },
            }),
            _ => {
                let at = random.next() % count;
                hunks.push(Hunk {
                    at,
                    remove: take(&mut budget, size(random).min(count - at)),
                    insert: if grow { size(random) } else { 0 },
                });
            }
        }
    }
    (running_splices(hunks), moved)
}

/// A move of a run of rows, usually holding `anchor`, to `near` or anywhere: its
/// removal and its insertion, in old rows.
fn random_move(random: &mut Random, count: u32, anchor: u32, near: u32) -> (Hunk, Hunk) {
    let at = anchor.saturating_sub(random.next() % 4);
    let rows = (1 + random.next() % 8).min(count - at);
    let to = if random.next().is_multiple_of(2) {
        near
    } else {
        random.next() % count
    };
    let to = if (at..at + rows).contains(&to) {
        at + rows
    } else {
        to
    };
    (
        Hunk {
            at,
            remove: rows,
            insert: 0,
        },
        Hunk {
            at: to,
            remove: 0,
            insert: rows,
        },
    )
}

/// Splices in running coordinates from hunks in old ones, which must be ascending
/// and disjoint: a later overlapping hunk shrinks to start at the previous one's
/// end, and empty ones go.
fn running_splices(mut hunks: Vec<Hunk>) -> Vec<Splice> {
    hunks.sort_by_key(|hunk| (hunk.at, hunk.remove));
    let mut splices = Vec::new();
    let mut cursor = 0;
    let mut shift = 0_i64;
    for mut hunk in hunks {
        if hunk.at < cursor {
            hunk.remove = hunk.remove.saturating_sub(cursor - hunk.at);
            hunk.at = cursor;
        }
        if hunk.remove == 0 && hunk.insert == 0 {
            continue;
        }
        cursor = hunk.at + hunk.remove;
        let at = u32::try_from(i64::from(hunk.at) + shift).expect("running rows are nonnegative");
        shift += i64::from(hunk.insert) - i64::from(hunk.remove);
        splices.push(Splice {
            at,
            remove: hunk.remove,
            insert: hunk.insert,
        });
    }
    splices
}

/// Extents whose f64 sums depend on their order (non-dyadic, tiny next to large,
/// zero), so a restore that derived old starts from new ones by deltas would not
/// match the snapshot restore bit for bit.
fn awkward_extent(random: &mut Random) -> f64 {
    match random.next() % 8 {
        0 => 0.0,
        1 => f64::from(random.next() % 1000) / 7.0,
        2 => 1e-3 * f64::from(random.next() % 97),
        3 => 4096.0 + f64::from(random.next() % 1000) / 3.0,
        _ => random.points(),
    }
}

/// A commit's collapse edits, ascending and distinct: mostly rows around `anchor`
/// (the anchor row itself half the time, and runs after and before it so fallbacks
/// step past several collapsed rows), some anywhere, and now and then everything
/// from the anchor to one end.
fn random_collapses(random: &mut Random, count: u32, anchor: u32) -> Vec<(LogicalRow, bool)> {
    let mut edits = std::collections::BTreeMap::new();
    let collapse_bias = random.next() % 4;
    let pick = |random: &mut Random| random.next() % 4 >= collapse_bias.min(2);
    if random.next().is_multiple_of(2) {
        edits.insert(anchor, true);
    }
    for _ in 0..random.position(24) {
        let distance = random.next() % 48;
        let row = if random.next().is_multiple_of(3) {
            anchor.saturating_sub(distance)
        } else {
            anchor.saturating_add(distance).min(count - 1)
        };
        let collapsed = pick(random);
        edits.insert(row, collapsed);
    }
    for _ in 0..random.position(4) {
        let collapsed = pick(random);
        edits.insert(random.next() % count, collapsed);
    }
    if count <= 4096 && random.next().is_multiple_of(16) {
        let rows = if random.next().is_multiple_of(2) {
            anchor..count
        } else {
            0..anchor + 1
        };
        for row in rows {
            edits.insert(row, true);
        }
    }
    edits
        .into_iter()
        .map(|(row, collapsed)| (LogicalRow(row), collapsed))
        .collect()
}

fn random_estimate(random: &mut Random) -> f64 {
    match random.next() % 6 {
        0 => 0.0,
        1 => f64::from(random.next() % 1000) / 7.0,
        _ => random.points(),
    }
}

/// Offset bits and anchor bits, so -0.0 and 0.0 differ.
fn restored_bits(restored: &Restored<LogicalRow>) -> (u64, Option<(Option<u32>, u64)>) {
    (
        restored.offset.to_bits(),
        restored.position.map(|position| match position {
            Position::Row(anchor) => (Some(anchor.key.0.0), anchor.within_row_points.to_bits()),
            Position::Absolute(offset) => (None, offset.to_bits()),
        }),
    )
}

/// One step's random geometry and offset (written to `offset`), measurements around
/// the viewport and far from it, an eviction now and then, and the commit's estimate.
fn edited_step(
    random: &mut Random,
    rows: &mut LogicalRows,
    offset: &mut f64,
    count: u32,
) -> Result<(Geometry, u32, f64), LogicalRowsError> {
    let geometry = Geometry {
        gap: [0.0, 4.0, 0.3][random.position(3)],
        padding_start: [0.0, 12.0, 1.0 / 3.0][random.position(3)],
        padding_end: [0.0, 8.0][random.position(2)],
        viewport: [0.0, 240.0, 600.0][random.position(3)],
    };
    let total_points = rows.total(geometry.gap, geometry.padding_start, geometry.padding_end);
    *offset = match random.next() % 10 {
        0 => 0.0,
        1 => total_points,
        2 => total_points * f64::from(random.next() % 1000) / 1000.0,
        _ => *offset + random.points() * 16.0 - 1000.0,
    };
    let viewport = rows
        .seek(*offset, geometry.gap, geometry.padding_start)
        .map_or(0, |row| row.0);
    // Measure a window around the viewport and a far one, so Dense chunks,
    // store growth and order-dependent sums accumulate; sometimes evict.
    let mut measured = std::collections::BTreeMap::new();
    for far in [viewport, random.next() % count] {
        let first = far.saturating_sub(random.next() % 64);
        for row in first..(first + random.next() % 96).min(count) {
            measured.insert(row, awkward_extent(random));
        }
    }
    let measured: Vec<(LogicalRow, f64)> = measured
        .into_iter()
        .map(|(row, extent)| (LogicalRow(row), extent))
        .collect();
    rows.set_extents(&measured)?;
    if random.next().is_multiple_of(8) {
        rows.enforce_cap(LogicalRow(viewport), 16 << random.position(10));
    }
    let estimate = if random.next().is_multiple_of(3) {
        random_estimate(random)
    } else {
        rows.estimate()
    };
    Ok((geometry, viewport, estimate))
}

/// The rows' state after `commit` as [`Position::restore_spliced`] sees it: the copy
/// it reads as the old rows, and a copy edited as the commit edits.
fn copied_restore(
    rows: &LogicalRows,
    geometry: Geometry,
    commit: &EditedCommit,
    splices: &[Splice],
) -> Result<(Restored<LogicalRow>, LogicalRows), LogicalRowsError> {
    let old = rows.clone();
    let mut new = rows.clone();
    new.splice(splices)?;
    new.set_estimate(commit.estimate)?;
    new.set_collapsed_many(commit.collapses.iter().copied())?;
    let restored =
        commit
            .position
            .restore_spliced(&old, geometry, &new, geometry, &commit.map, commit.shape);
    Ok((restored, new))
}

/// Where collapse edits of a commit cluster, in new rows: the anchor's new row, or
/// where its removal left a gap.
fn new_anchor(map: &SpliceMap, anchor: u32) -> u32 {
    match map.map_row(LogicalRow(anchor)) {
        Mapped::Kept(row) => row.0,
        Mapped::Removed { next, previous } => {
            next.or(previous).map_or(0, |survivor| survivor.new.0)
        }
    }
}

/// One random commit at `anchor` (an old row): two in five splice, with their
/// collapse edits and estimate in the same commit; the rest edit in place without
/// splices. Returns it with its splices.
fn random_edited_commit(
    random: &mut Random,
    rows: &LogicalRows,
    position: Position<LogicalRow>,
    anchor: u32,
    estimate: f64,
    (floor, shape): (u32, Shape),
) -> Result<(EditedCommit, Vec<Splice>), LogicalRowsError> {
    // Two commits in five splice, with their collapse edits and estimate in
    // the same commit; the rest edit in place without splices.
    let (splices, moved) = if random.position(5) < 2 {
        random_splices(random, rows.count(), anchor, floor)
    } else {
        (Vec::new(), false)
    };
    let map = rows.splice_map(&splices)?;
    let mut collapses = if random.next().is_multiple_of(4) {
        Vec::new()
    } else {
        random_collapses(random, map.new_count(), new_anchor(&map, anchor))
    };
    // A removed anchor's surviving neighbours, if hidden, are the nearest
    // rows an unhide can make the fallback, on either side.
    if let Mapped::Removed { next, previous } = map.map_row(LogicalRow(anchor)) {
        for survivor in [next, previous].into_iter().flatten() {
            if random.next().is_multiple_of(2) {
                let at = collapses.partition_point(|&(row, _)| row < survivor.new);
                if collapses
                    .get(at)
                    .is_some_and(|&(row, _)| row == survivor.new)
                {
                    collapses.remove(at);
                }
                collapses.insert(at, (survivor.new, false));
            }
        }
    }
    let commit = EditedCommit {
        position,
        splices: splices.len(),
        map,
        moved,
        collapses,
        estimate,
        shape,
    };
    Ok((commit, splices))
}

/// Runs `steps` random commits over `count` rows from `seed`, each restored in place
/// and over a copy, and checks both agree bit for bit. Returns what the stream did
/// and how many rows it ends with.
fn edited_stream(
    seed: u64,
    count: u32,
    steps: u32,
    shape: Shape,
) -> Result<(EditedTally, LogicalRows), LogicalRowsError> {
    let mut random = Random(seed);
    let mut rows = LogicalRows::new(count, 25.0)?;
    let mut tally = EditedTally::default();
    // Small lists may lose half their rows, so whole ends go; large ones stay
    // near their size.
    let floor = if count <= 4096 {
        count / 2
    } else {
        count - count / 8
    };
    let mut offset = 0.0;
    for step in 0..steps {
        let current = rows.count();
        let (geometry, viewport, estimate) =
            edited_step(&mut random, &mut rows, &mut offset, current)?;
        let position = Position::capture(&rows, geometry, offset);
        let anchor = match position {
            Position::Row(anchor) => anchor.key.0.0,
            Position::Absolute(_) => viewport,
        };
        let (commit, splices) = random_edited_commit(
            &mut random,
            &rows,
            position,
            anchor,
            estimate,
            (floor, shape),
        )?;
        let old_offset = match position {
            Position::Absolute(offset) => offset,
            Position::Row(anchor) => {
                ListRows::start(&rows, anchor.key.0, geometry.gap, geometry.padding_start)
                    + anchor.within_row_points
            }
        };
        tally.note(&rows, &commit, old_offset)?;
        let (expected, new) = copied_restore(&rows, geometry, &commit, &splices)?;
        let actual = position.restore_edited(
            &mut rows,
            geometry,
            &commit.map,
            &commit.collapses,
            estimate,
            shape,
        )?;
        assert_eq!(
            restored_bits(&actual),
            restored_bits(&expected),
            "count {count} step {step}: {actual:?} against {expected:?}"
        );
        assert_eq!(
            rows.total(geometry.gap, geometry.padding_start, geometry.padding_end)
                .to_bits(),
            new.total(geometry.gap, geometry.padding_start, geometry.padding_end)
                .to_bits()
        );
        assert_eq!(
            (rows.count(), rows.visible_count()),
            (new.count(), new.visible_count())
        );
        offset = actual.offset;
    }
    Ok((tally, rows))
}

#[test]
fn seeded_edited_restores_match_the_snapshot_restore_bit_for_bit() -> Result<(), LogicalRowsError> {
    let mut total = EditedTally::default();
    for (seed, count, steps) in [
        (0x00c1_8a11_0000_0200_u64, 200_u32, 2000),
        (0x00c1_8a11_0001_0000, 10_000, 1500),
        (0x00c1_8a11_0010_0000, 100_000, 800),
        (0x00c1_8a11_0100_0000, 1_000_000, 800),
    ] {
        let (tally, rows) = edited_stream(seed, count, steps, Shape::Flat)?;
        let spliced = &tally.spliced;
        assert!(
            tally.kept > 100
                && tally.after > 100
                && tally.before > 0
                && spliced.kept > 30
                && spliced.removed + spliced.moved > 20
                && spliced.after > 20,
            "count {count}: {tally:?}"
        );
        eprintln!("count {count} (ends at {}): {tally:?}", rows.count());
        total.add(&tally);
    }
    // The stream reaches every branch, at every size.
    let spliced = &total.spliced;
    assert!(
        total.start > 300
            && total.absolute > 0
            && total.kept > 1000
            && total.after > 600
            && total.stepped > 100
            && total.unhidden > 20
            && total.before > 20
            && total.none > 0,
        "{total:?}"
    );
    assert!(
        spliced.start > 0
            && spliced.kept > 0
            && spliced.hidden > 0
            && spliced.removed > 0
            && spliced.moved > 0
            && spliced.jumped > 0
            && spliced.after > 0
            && spliced.before > 0
            && spliced.unhidden > 0
            && spliced.none > 0,
        "{spliced:?}"
    );
    eprintln!("total: {total:?}");
    Ok(())
}

/// Restores an anchor 3 points into row 10 of 20 rows, some hidden first, across
/// one commit in place and over a copy; checks both agree bit for bit and returns
/// the fallback the pending edits chose. The estimate doubles in the commit and the
/// trailing padding is large, so a wrong fallback row moves the clamped offset.
fn spliced_fallback_case(
    hidden: &[u32],
    splices: &[Splice],
    collapses: &[(u32, bool)],
    shape: Shape,
) -> Result<Option<(u32, u32)>, LogicalRowsError> {
    let geometry = Geometry {
        gap: 0.0,
        padding_start: 0.0,
        padding_end: 1000.0,
        viewport: 30.0,
    };
    let mut rows = LogicalRows::new(20, 10.0)?;
    rows.set_extent(LogicalRow(3), 7.0)?;
    rows.set_collapsed_many(hidden.iter().map(|&row| (LogicalRow(row), true)))?;
    let offset = ListRows::start(&rows, LogicalRow(10), 0.0, 0.0) + 3.0;
    let position = Position::capture(&rows, geometry, offset);
    assert!(matches!(position, Position::Row(anchor) if anchor.key.0 == LogicalRow(10)));
    let commit = EditedCommit {
        position,
        splices: splices.len(),
        map: rows.splice_map(splices)?,
        moved: false,
        collapses: collapses
            .iter()
            .map(|&(row, collapsed)| (LogicalRow(row), collapsed))
            .collect(),
        estimate: 20.0,
        shape,
    };
    let pending = rows.pending(&commit.map, &commit.collapses, commit.estimate)?;
    assert_eq!(pending.kept(LogicalRow(10)), None);
    let fallback = Spliced::order(shape, &commit.map, LogicalRow(10), |after| {
        pending.positive_survivor(LogicalRow(10), after)
    })
    .map(|(survivor, _)| (survivor.old.0, survivor.new.0));
    let (expected, _) = copied_restore(&rows, geometry, &commit, splices)?;
    let actual = position.restore_edited(
        &mut rows,
        geometry,
        &commit.map,
        &commit.collapses,
        commit.estimate,
        shape,
    )?;
    assert_eq!(restored_bits(&actual), restored_bits(&expected));
    Ok(fallback)
}

#[test]
fn spliced_fallbacks_jump_removed_ranges_and_take_unhidden_survivors() -> EditedResult {
    let remove = |at, remove| Splice {
        at,
        remove,
        insert: 0,
    };
    // Removing the anchor and the two rows after it lands on the next survivor, not
    // one past it.
    assert_eq!(
        spliced_fallback_case(&[], &[remove(10, 3)], &[], Shape::Flat)?,
        Some((13, 10))
    );
    // With every row from 8 on removed, the fallback is the survivor just before the
    // removed range.
    assert_eq!(
        spliced_fallback_case(&[], &[remove(8, 12)], &[], Shape::Flat)?,
        Some((7, 7))
    );
    // A hidden survivor next to the removed range that the commit unhides is
    // nearer than any row its edits leave alone, on either side.
    assert_eq!(
        spliced_fallback_case(&[7], &[remove(8, 12)], &[(7, false)], Shape::Flat)?,
        Some((7, 7))
    );
    assert_eq!(
        spliced_fallback_case(&[13], &[remove(10, 3)], &[(10, false)], Shape::Flat)?,
        Some((13, 10))
    );
    // A moved anchor is removed; the rows it moved to are inserted and never count.
    // Here the moved rows land right after the next survivor (old 12, new 10), which
    // the commit hides, so the fallback passes them to old row 13.
    assert_eq!(
        spliced_fallback_case(
            &[],
            &[
                remove(10, 2),
                Splice {
                    at: 11,
                    remove: 0,
                    insert: 2,
                },
            ],
            &[(10, true)],
            Shape::Flat,
        )?,
        Some((13, 13))
    );
    // An anchor the commit hides, with rows inserted right after it, falls back to
    // the first survivor past them.
    assert_eq!(
        spliced_fallback_case(
            &[],
            &[Splice {
                at: 11,
                remove: 0,
                insert: 5,
            }],
            &[(10, true)],
            Shape::Flat,
        )?,
        Some((11, 16))
    );
    Ok(())
}

#[test]
fn outline_spliced_fallbacks_take_the_row_before_a_removed_anchor() -> EditedResult {
    let remove = |at, remove| Splice {
        at,
        remove,
        insert: 0,
    };
    // The row before the removed range, whatever survives after it.
    assert_eq!(
        spliced_fallback_case(&[], &[remove(10, 3)], &[], Shape::Outline)?,
        Some((9, 9))
    );
    // A hidden row before it is passed for the next positive one, unless the commit
    // unhides it.
    assert_eq!(
        spliced_fallback_case(&[9], &[remove(10, 3)], &[], Shape::Outline)?,
        Some((8, 8))
    );
    assert_eq!(
        spliced_fallback_case(&[9], &[remove(10, 3)], &[(9, false)], Shape::Outline)?,
        Some((9, 9))
    );
    // Removing everything before the anchor too leaves the plain list's fallback.
    assert_eq!(
        spliced_fallback_case(&[], &[remove(0, 13)], &[], Shape::Outline)?,
        Some((13, 0))
    );
    // An anchor the commit only hides keeps the plain list's fallback.
    assert_eq!(
        spliced_fallback_case(&[], &[], &[(10, true)], Shape::Outline)?,
        Some((11, 11))
    );
    Ok(())
}

#[test]
fn seeded_outline_edited_restores_match_the_snapshot_restore_bit_for_bit() -> EditedResult {
    let mut preceded = 0;
    for (seed, count, steps) in [
        (0x00c1_8a11_0e00_0200_u64, 200_u32, 2000),
        (0x00c1_8a11_0e01_0000, 10_000, 1500),
    ] {
        let (tally, rows) = edited_stream(seed, count, steps, Shape::Outline)?;
        eprintln!("count {count} (ends at {}): {tally:?}", rows.count());
        preceded += tally.spliced.preceded;
    }
    // The outline order, not only the plain list's, decides many fallbacks.
    assert!(preceded > 200, "{preceded}");
    Ok(())
}

#[test]
fn no_survivor_keeps_offset_clamped_for_mounted_fixed_and_measured_rows() {
    for extents in [[20.0; 6], [10.0, 30.0, 15.0, 25.0, 18.0, 22.0]] {
        let old = rows(&extents);
        for shape in [Shape::Flat, Shape::Outline] {
            for (count, expected) in [(6, 45.0), (2, 35.0), (0, 0.0)] {
                let mut new = rows(&vec![20.0; count]);
                for (index, row) in new.iter_mut().enumerate() {
                    row.key = key(100 + u64::try_from(index).expect("bounded fixture"));
                }
                let result = shaped_transition(
                    &old,
                    &new,
                    (geometry(), geometry()),
                    45.0,
                    Change::Structural,
                    shape,
                );
                close(result.offset, expected);
            }
        }
    }
}

#[test]
fn no_survivor_splices_keep_offset_for_fixed_and_estimated_rows() -> Result<(), LogicalRowsError> {
    for extents in [[20.0; 6], [10.0, 30.0, 15.0, 25.0, 18.0, 22.0]] {
        let model = rows(&extents);
        for shape in [Shape::Flat, Shape::Outline] {
            for (count, expected) in [(6, 45.0), (2, 35.0), (0, 0.0)] {
                // A reverse permutation arrives as the same full replacement splice
                // as all-new keys: moved rows are not surviving anchors.
                let transition = LogicalTransition::new(
                    &model,
                    20.0,
                    &[Splice {
                        at: 0,
                        remove: 6,
                        insert: count,
                    }],
                )?;
                let position = Position::capture(&transition.old, geometry(), 45.0);
                close(
                    transition
                        .restore_shaped(geometry(), geometry(), 45.0, shape)
                        .offset,
                    expected,
                );
                let mut edited = transition.old.clone();
                close(
                    position
                        .restore_edited(&mut edited, geometry(), &transition.map, &[], 20.0, shape)?
                        .offset,
                    expected,
                );
            }
        }
    }
    Ok(())
}
