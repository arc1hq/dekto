//! Pure keyed anchoring over logical rows, independent of mounted row islands.
//! Capture, measurement correction and restoration are generic over [`ListRows`],
//! so mounted lists (`RowIndex`) and windowed lists (`LogicalRows`) share one
//! monomorphized implementation; only how old rows find their new rows differs.

use dekto_core::{ListAxis, NodeId};

use super::list_index::{ListRows, RowIndex};
use super::list_logical::{
    LogicalRow, LogicalRows, LogicalRowsError, Mapped, Origin, SpliceMap, Survivor,
};

/// The anchor row's key in its index. A `NodeId` is the stage B identity of a mounted
/// row: never a visible rank, arena slot, or mounted-island handle. A `LogicalRow`
/// names a windowed list's row, which only splices renumber.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct RowKey<K = NodeId>(pub(super) K);

/// Signed logical points from a stable row's leading edge.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Anchor<K = NodeId> {
    pub(super) key: RowKey<K>,
    pub(super) within_row_points: f64,
}

/// Empty/all-zero content retains its absolute position instead of a fabricated key.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Position<K = NodeId> {
    Row(Anchor<K>),
    Absolute(f64),
}

/// Geometry supplied by validated native style/layout data: finite, nonnegative points.
#[derive(Clone, Copy, Debug)]
pub(super) struct Geometry {
    pub(super) gap: f64,
    pub(super) padding_start: f64,
    pub(super) padding_end: f64,
    pub(super) viewport: f64,
}

impl Geometry {
    fn clamp<R: ListRows>(self, index: &R, offset: f64) -> f64 {
        offset.max(0.0).min(
            (index.total(self.gap, self.padding_start, self.padding_end) - self.viewport).max(0.0),
        )
    }

    fn start<R: ListRows>(self, index: &R, key: RowKey<R::Key>) -> f64 {
        index.start(key.0, self.gap, self.padding_start)
    }

    /// Bounds an anchor's points within its row after the row's extent changed from
    /// `old_extent` to `extent`: points before the row stop at the previous positive
    /// row's end, points inside it stay inside it, and points past it keep at most
    /// the trailing padding.
    fn within<R: ListRows>(
        self,
        index: &R,
        key: RowKey<R::Key>,
        within: f64,
        old_extent: f64,
        extent: f64,
    ) -> f64 {
        if within < 0.0 {
            let lower = index
                .positive_neighbor(key.0, false)
                .map_or(0.0, |id| index.end(id, self.gap, self.padding_start));
            within.max(lower - self.start(index, key))
        } else if within < old_extent {
            within.min(extent)
        } else {
            extent + (within - old_extent).min(self.padding_end)
        }
    }
}

/// Extent interpretation; numeric estimate edits do not change the mode.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Mode {
    Fixed,
    Measured,
}

/// None means list mode was removed and its anchor must be cleared.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Configuration {
    pub(super) axis: ListAxis,
    pub(super) mode: Mode,
}

/// Which row a list keeps in view when a commit removes its anchor row. Both shapes
/// restore the same way for an anchor that survives, one a commit only hides, and
/// one that moves within a mounted list (a windowed list receives a move as a
/// removal plus an insertion, so there it is removed).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Shape {
    /// The nearest positive surviving row after the removed anchor, else before it,
    /// keeps its old screen start, so the rows that slide up into view stay still.
    Flat,
    /// The list declares an outline. The nearest positive surviving row before the
    /// removed anchor (the branch a collapse closed, or a deleted subtree's preceding
    /// row) keeps its old screen start if that was in view, else is pinned to the
    /// leading edge, so the user still sees what they collapsed. Without one it falls
    /// back as `Flat` does.
    Outline,
}

impl Shape {
    /// The shape a list declaration asks for.
    pub(super) fn of(outline: bool) -> Self {
        if outline { Self::Outline } else { Self::Flat }
    }
}

/// Where a fallback row goes on screen, relative to its old screen start.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Placement {
    /// At its old screen start, wherever that was.
    Still,
    /// At its old screen start, or at the leading edge if that was before it.
    InView,
}

impl Placement {
    /// The fallback's screen start after the commit, from its old one.
    fn screen_start(self, old: f64) -> f64 {
        match self {
            Self::Still => old,
            Self::InView => old.max(0.0),
        }
    }
}

/// Caller identifies whether core order/membership changed in the atomic batch.
#[derive(Clone, Copy)]
pub(super) enum Change {
    GeometryOnly,
    Structural,
}

/// A final clamped offset and canonical anchor, or no anchor after leaving list mode.
#[derive(Debug)]
pub(super) struct Restored<K = NodeId> {
    pub(super) offset: f64,
    /// The offset before it was clamped into the content.
    pub(super) requested: f64,
    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "commits recapture from the presented index; measurement keeps it"
        )
    )]
    pub(super) position: Option<Position<K>>,
}

/// A fallback row, named in the presented index and in the new one, and where it goes.
#[derive(Clone, Copy, Debug)]
struct Counterpart<K> {
    old: K,
    new: K,
    placement: Placement,
}

/// How the rows of a presented index correspond to the rows of the index after a
/// commit: by identity for mounted lists, by splices for windowed ones.
trait Correspondence<K> {
    /// The new row that the anchor row became, if it survived without moving. The
    /// caller checks whether it is still visible.
    fn kept(&self, anchor: K) -> Option<K>;

    /// The row to keep in view when the anchor row was removed, moved or hidden: the
    /// nearest positive row after it, else before it, among rows that survived
    /// without moving, which stays still; for an outline whose anchor row was
    /// removed, the nearest such row before it first, placed in view. Inserted rows
    /// never qualify. `kept` is what [`Self::kept`] returned for this anchor.
    fn fallback(&self, anchor: K, kept: Option<K>) -> Option<Counterpart<K>>;
}

impl<K: Copy + PartialEq + std::fmt::Debug> Position<K> {
    /// Captures half-open row intersections, signed gaps/padding, or absolute fallback.
    /// Hidden/zero viewports retain their existing position instead of recapturing.
    pub(super) fn capture<R: ListRows<Key = K>>(
        index: &R,
        geometry: Geometry,
        offset: f64,
    ) -> Self {
        Self::at(index, geometry, geometry.clamp(index, offset))
    }

    /// [`Self::capture`] of an offset that may lie past what `geometry` lets the list scroll
    /// to, for one that a size no frame has shown would cut short.
    pub(super) fn at<R: ListRows<Key = K>>(index: &R, geometry: Geometry, offset: f64) -> Self {
        match index
            .seek(offset, geometry.gap, geometry.padding_start)
            .or_else(|| index.last_positive())
        {
            Some(id) => Self::Row(Anchor {
                key: RowKey(id),
                within_row_points: offset - geometry.start(index, RowKey(id)),
            }),
            None => Self::Absolute(offset),
        }
    }

    /// Restores repeated measurement corrections against one frame's original
    /// anchor extent, without cloning the index or recapturing between rows.
    pub(super) fn measured_offset<R: ListRows<Key = K>>(
        self,
        index: &R,
        geometry: Geometry,
        old_extent: f64,
    ) -> f64 {
        let requested = match self {
            Self::Absolute(offset) => offset,
            Self::Row(anchor) => {
                let (_, extent) = index
                    .row_info(anchor.key.0)
                    .unwrap_or_else(|| unreachable!("measurement preserves row membership"));
                let within = geometry.within(
                    index,
                    anchor.key,
                    anchor.within_row_points,
                    old_extent,
                    extent,
                );
                geometry.start(index, anchor.key) + within
            }
        };
        geometry.clamp(index, requested)
    }

    /// Restores once against final batch geometry; never clamps against the old
    /// maximum. The correspondence is built only for a row anchor.
    fn restore_with<R: ListRows<Key = K>, C: Correspondence<K>>(
        self,
        old: &R,
        old_geometry: Geometry,
        new: &R,
        new_geometry: Geometry,
        correspondence: impl FnOnce() -> C,
    ) -> Restored<K> {
        let requested = match self {
            Self::Absolute(offset) => offset,
            Self::Row(anchor) => {
                let correspondence = correspondence();
                let survived = correspondence.kept(anchor.key.0);
                let kept = survived.and_then(|key| match new.row_info(key) {
                    Some((true, extent)) => Some((RowKey(key), extent)),
                    _ => None,
                });
                if let Some((key, extent)) = kept {
                    let old_extent = old
                        .row_info(anchor.key.0)
                        .unwrap_or_else(|| unreachable!("captured anchors name old indexed rows"))
                        .1;
                    let bounded =
                        new_geometry.within(new, key, anchor.within_row_points, old_extent, extent);
                    new_geometry.start(new, key) + bounded
                } else {
                    let old_offset = old_geometry.start(old, anchor.key) + anchor.within_row_points;
                    correspondence
                        .fallback(anchor.key.0, survived)
                        .map_or(old_offset, |fallback| {
                            let screen_start = fallback.placement.screen_start(
                                old_geometry.start(old, RowKey(fallback.old)) - old_offset,
                            );
                            new_geometry.start(new, RowKey(fallback.new)) - screen_start
                        })
                }
            }
        };
        let offset = new_geometry.clamp(new, requested);
        Restored {
            offset,
            requested,
            position: Some(Self::capture(new, new_geometry, offset)),
        }
    }
}

impl Position {
    /// Restores once against final batch geometry; never clamps against the old maximum.
    /// `GeometryOnly` requires identical key order/membership (visibility may change).
    /// After a `Structural` change an anchor row that moved counts as removed, and
    /// only rows that did not move are fallbacks, so a reorder never drags the
    /// viewport after one row. Detecting a move costs one O(n) pass of identity
    /// comparisons when surviving rows keep their order, and O(n log n) when some
    /// row moved.
    /// An outline whose anchor row left the index falls back as [`Shape::Outline`]
    /// says, in the same pass.
    /// The caller retains this position and the last presented index while suspended;
    /// restoration resumes when the viewport is shown with positive size.
    pub(super) fn restore(
        self,
        old: &RowIndex,
        old_geometry: Geometry,
        new: &RowIndex,
        new_geometry: Geometry,
        change: Change,
        shape: Shape,
    ) -> Restored {
        self.restore_with(old, old_geometry, new, new_geometry, || Identity {
            old,
            new,
            change,
            shape,
            stationary: match change {
                Change::GeometryOnly => Stationary::All,
                Change::Structural => Stationary::compute(old, new),
            },
        })
    }
}

impl Position<LogicalRow> {
    /// Restores a windowed list's anchor after one commit's `splices`, which `new`
    /// is `old` after; with no splices it is a geometry-only restore. An anchor
    /// row that a splice removed, or moved (a removal plus an insertion), falls back
    /// to the nearest positive surviving row after it, else before it, and keeps that
    /// row's old screen position (an outline tries the row before it first, as
    /// [`Shape::Outline`] says); inserted rows are never fallbacks. A list that was
    /// at its start stays there, so rows inserted at the top become visible.
    /// Without a surviving fallback, it keeps its old offset, clamped to the new content.
    pub(super) fn restore_spliced(
        self,
        old: &LogicalRows,
        old_geometry: Geometry,
        new: &LogicalRows,
        new_geometry: Geometry,
        splices: &SpliceMap,
        shape: Shape,
    ) -> Restored<LogicalRow> {
        debug_assert_eq!(splices.old_count(), old.count());
        debug_assert_eq!(splices.new_count(), new.count());
        let old_offset = match self {
            Self::Absolute(offset) => offset,
            Self::Row(anchor) => old_geometry.start(old, anchor.key) + anchor.within_row_points,
        };
        if old_offset == 0.0 {
            return Restored {
                offset: 0.0,
                requested: 0.0,
                position: Some(Self::capture(new, new_geometry, 0.0)),
            };
        }
        self.restore_with(old, old_geometry, new, new_geometry, || Spliced {
            new,
            splices,
            shape,
        })
    }

    /// Applies one commit's `splices`, new `estimate` and `collapses` to `rows` in
    /// place, as [`LogicalRows::edit`] does, and restores this anchor across them
    /// under one `geometry`, without a copy of the rows before the edits. The result
    /// is bit for bit what [`Self::restore_spliced`] gives over a copy of them:
    /// `restore_spliced` reads three things from the old rows (the old offset, the
    /// anchor row's old extent and the fallback row's old start), and each is
    /// computed here by the same call on the same index, before the edits apply.
    /// Which branch it takes and which row is the fallback, both decided on the
    /// edited rows, [`PendingEdits`] predicts from the unedited ones through the
    /// splice map. Everything else reads the edited rows, as `restore_spliced` does.
    /// Costs O((S + M)(log S + log C + 64)) for S splices and M collapse edits beyond
    /// the edits themselves.
    ///
    /// [`PendingEdits`]: super::list_logical::PendingEdits
    pub(super) fn restore_edited(
        self,
        rows: &mut LogicalRows,
        geometry: Geometry,
        splices: &SpliceMap,
        collapses: &[(LogicalRow, bool)],
        estimate: f64,
        shape: Shape,
    ) -> Result<Restored<LogicalRow>, LogicalRowsError> {
        let pending = rows.pending(splices, collapses, estimate)?;
        let old_offset = match self {
            Self::Absolute(offset) => offset,
            Self::Row(anchor) => geometry.start(&*rows, anchor.key) + anchor.within_row_points,
        };
        let plan = match self {
            _ if old_offset == 0.0 => Plan::Start,
            Self::Absolute(offset) => Plan::Absolute(offset),
            Self::Row(anchor) => match pending.kept(anchor.key.0) {
                Some(new) => Plan::Kept {
                    anchor,
                    new: RowKey(new),
                    old_extent: ListRows::row_info(&*rows, anchor.key.0)
                        .unwrap_or_else(|| unreachable!("captured anchors name indexed rows"))
                        .1,
                },
                None => Plan::Fallback {
                    anchor: anchor.key,
                    fallback: Spliced::order(shape, splices, anchor.key.0, |after| {
                        pending.positive_survivor(anchor.key.0, after)
                    })
                    .map(|(survivor, placement)| OldStart {
                        row: survivor,
                        screen_start: placement.screen_start(
                            geometry.start(&*rows, RowKey(survivor.old)) - old_offset,
                        ),
                    }),
                },
            },
        };
        rows.edit(splices, collapses, estimate)?;
        let rows = &*rows;
        let requested = match plan {
            Plan::Start => {
                return Ok(Restored {
                    offset: 0.0,
                    requested: 0.0,
                    position: Some(Self::capture(rows, geometry, 0.0)),
                });
            }
            Plan::Absolute(offset) => offset,
            Plan::Kept {
                anchor,
                new,
                old_extent,
            } => {
                let Some((true, extent)) = ListRows::row_info(rows, new.0) else {
                    unreachable!("pending edits predict survival and visibility")
                };
                let bounded =
                    geometry.within(rows, new, anchor.within_row_points, old_extent, extent);
                geometry.start(rows, new) + bounded
            }
            Plan::Fallback { anchor, fallback } => {
                debug_assert_eq!(
                    fallback.map(|old| (old.row.old, old.row.new)),
                    spliced_fallback(rows, splices, anchor.0, shape),
                    "pending edits predict the fallback row"
                );
                fallback.map_or(old_offset, |old| {
                    geometry.start(rows, RowKey(old.row.new)) - old.screen_start
                })
            }
        };
        let offset = geometry.clamp(rows, requested);
        Ok(Restored {
            offset,
            requested,
            position: Some(Self::capture(rows, geometry, offset)),
        })
    }
}

/// The fallback that [`Position::restore_spliced`] chooses on the edited rows for an
/// anchor they do not keep visible, as (old row, new row): the check of
/// [`Position::restore_edited`]'s prediction in debug builds.
fn spliced_fallback(
    new: &LogicalRows,
    splices: &SpliceMap,
    anchor: LogicalRow,
    shape: Shape,
) -> Option<(LogicalRow, LogicalRow)> {
    let correspondence = Spliced {
        new,
        splices,
        shape,
    };
    let survived = correspondence.kept(anchor);
    debug_assert!(
        !survived.is_some_and(|row| matches!(ListRows::row_info(new, row), Some((true, _)))),
        "pending edits predict that the anchor is not kept visible"
    );
    correspondence
        .fallback(anchor, survived)
        .map(|fallback| (fallback.old, fallback.new))
}

/// What [`Position::restore_edited`] keeps from the rows before an in-place edit.
enum Plan {
    /// The old offset was 0: the list stays at its start.
    Start,
    Absolute(f64),
    /// The anchor row survives as `new` and stays visible.
    Kept {
        anchor: Anchor<LogicalRow>,
        new: RowKey<LogicalRow>,
        old_extent: f64,
    },
    /// The anchor row is removed, moved or hidden; the fallback row takes the screen
    /// start its placement gives it.
    Fallback {
        anchor: RowKey<LogicalRow>,
        fallback: Option<OldStart>,
    },
}

/// A fallback row, in both coordinates, and its start on screen after the edit: its
/// old start less the old offset, moved in view if its placement says so.
#[derive(Clone, Copy)]
struct OldStart {
    row: Survivor,
    screen_start: f64,
}

/// Mounted rows correspond by identity; after a structural change only rows outside
/// every longest kept order count as moved.
struct Identity<'rows> {
    old: &'rows RowIndex,
    new: &'rows RowIndex,
    change: Change,
    shape: Shape,
    stationary: Stationary,
}

impl Correspondence<NodeId> for Identity<'_> {
    fn kept(&self, anchor: NodeId) -> Option<NodeId> {
        self.stationary
            .holds(self.old, RowKey(anchor))
            .then_some(anchor)
    }

    fn fallback(&self, anchor: NodeId, _kept: Option<NodeId>) -> Option<Counterpart<NodeId>> {
        let (key, placement) = match self.change {
            // Every row survives a geometry-only change, so none was removed.
            Change::GeometryOnly => (
                self.new
                    .positive_neighbor(anchor, true)
                    .or_else(|| self.new.positive_neighbor(anchor, false))?,
                Placement::Still,
            ),
            Change::Structural => {
                let neighbors =
                    structural_fallback(self.old, self.new, RowKey(anchor), &self.stationary);
                let removed = self.new.core_position(anchor).is_none();
                match (self.shape, neighbors) {
                    (
                        Shape::Outline,
                        Neighbors {
                            before: Some(before),
                            ..
                        },
                    ) if removed => (before.0, Placement::InView),
                    (_, Neighbors { after, before }) => (after.or(before)?.0, Placement::Still),
                }
            }
        };
        Some(Counterpart {
            old: key,
            new: key,
            placement,
        })
    }
}

/// Logical rows correspond through one commit's splices. Every surviving row keeps
/// its order, since JS already chose which rows moved. A move arrives as a removal
/// plus an insertion, so here a moved anchor row counts as removed.
struct Spliced<'rows> {
    new: &'rows LogicalRows,
    splices: &'rows SpliceMap,
    shape: Shape,
}

impl Correspondence<LogicalRow> for Spliced<'_> {
    fn kept(&self, anchor: LogicalRow) -> Option<LogicalRow> {
        match self.splices.map_row(anchor) {
            Mapped::Kept(row) => Some(row),
            Mapped::Removed { .. } => None,
        }
    }

    fn fallback(
        &self,
        anchor: LogicalRow,
        kept: Option<LogicalRow>,
    ) -> Option<Counterpart<LogicalRow>> {
        // A kept anchor here is hidden, so a walk from it starts past it.
        let (next, previous) = match kept {
            Some(row) => (Some(row), Some(row)),
            None => match self.splices.map_row(anchor) {
                Mapped::Removed { next, previous } => (
                    next.map(|survivor| survivor.new),
                    previous.map(|survivor| survivor.new),
                ),
                Mapped::Kept(_) => unreachable!("`kept` reported this anchor as removed"),
            },
        };
        Self::order(self.shape, self.splices, anchor, |after| {
            let from = if after { next } else { previous };
            from.and_then(|row| self.positive_survivor(row, after))
        })
        .map(|(survivor, placement)| Counterpart {
            old: survivor.old,
            new: survivor.new,
            placement,
        })
    }
}

impl Spliced<'_> {
    /// Asks `survivor` for the fallback after the anchor, then before it, and places
    /// it still; for an outline whose old anchor row a splice removed, asks before it
    /// first and places that one in view. Both restores use this one order, so the
    /// in-place restore picks the row the restore over a copy picks.
    fn order(
        shape: Shape,
        splices: &SpliceMap,
        anchor: LogicalRow,
        mut survivor: impl FnMut(bool) -> Option<Survivor>,
    ) -> Option<(Survivor, Placement)> {
        if shape == Shape::Outline && matches!(splices.map_row(anchor), Mapped::Removed { .. }) {
            // No row before survives, so the plain order's second side would fail too.
            return survivor(false)
                .map(|before| (before, Placement::InView))
                .or_else(|| survivor(true).map(|after| (after, Placement::Still)));
        }
        survivor(true)
            .or_else(|| survivor(false))
            .map(|found| (found, Placement::Still))
    }

    /// Nearest positive surviving row at or after (or before) new row `from`. Each
    /// step past an inserted range moves beyond one splice, so this takes at most
    /// S + 1 seeks.
    fn positive_survivor(&self, from: LogicalRow, after: bool) -> Option<Survivor> {
        let mut candidate = from;
        loop {
            let positive = if matches!(
                ListRows::row_info(self.new, candidate),
                Some((true, extent)) if extent > 0.0
            ) {
                candidate
            } else {
                ListRows::positive_neighbor(self.new, candidate, after)?
            };
            match self.splices.origin(positive) {
                Origin::Survived(old) => {
                    return Some(Survivor { old, new: positive });
                }
                Origin::Inserted { previous, next } => {
                    candidate = if after { next } else { previous }?;
                }
            }
        }
    }
}

/// The nearest positive rows that survived without moving on either side of an
/// anchor row, in old core order.
struct Neighbors {
    after: Option<RowKey>,
    before: Option<RowKey>,
}

// One membership pass, with constant-time new-key probes. New and moved rows are
// not fallbacks.
fn structural_fallback(
    old: &RowIndex,
    new: &RowIndex,
    anchor: RowKey,
    stationary: &Stationary,
) -> Neighbors {
    let mut after_anchor = false;
    let mut before = None;
    for (position, id) in old.identities().enumerate() {
        if id == anchor.0 {
            after_anchor = true;
        } else if stationary.at(position)
            && matches!(new.row_info(id), Some((true, extent)) if extent > 0.0)
        {
            if after_anchor {
                return Neighbors {
                    after: Some(RowKey(id)),
                    before,
                };
            }
            before = Some(RowKey(id));
        }
    }
    Neighbors {
        after: None,
        before,
    }
}

/// Which surviving rows of a structural commit did not move. Order alone cannot say
/// which of two adjacent swapped rows moved, so a survivor counts as unmoved when
/// some largest set of survivors that kept their relative order contains it.
/// Inserting or removing rows moves nothing; moving one row out of a run moves only
/// that row.
enum Stationary {
    /// Survivors kept their relative order.
    All,
    /// Per old core position: whether that row survived without moving.
    Rows(Vec<bool>),
}

impl Stationary {
    fn compute(old: &RowIndex, new: &RowIndex) -> Self {
        if kept_order(old, new) {
            return Self::All;
        }
        let positions: Vec<Option<usize>> =
            old.identities().map(|id| new.core_position(id)).collect();
        let survivors: Vec<usize> = positions.iter().flatten().copied().collect();
        let ending = increasing_lengths(survivors.iter().copied());
        // Core positions are below `usize::MAX`, so the reflection keeps them distinct.
        let mut starting = increasing_lengths(
            survivors
                .iter()
                .rev()
                .map(|&position| usize::MAX - position),
        );
        starting.reverse();
        let longest = ending.iter().copied().max().unwrap_or(0);
        let mut on_longest = ending
            .iter()
            .zip(&starting)
            .map(|(ending, starting)| ending + starting - 1 == longest);
        Self::Rows(
            positions
                .iter()
                .map(|position| {
                    position.is_some()
                        && on_longest
                            .next()
                            .unwrap_or_else(|| unreachable!("one length pair per survivor"))
                })
                .collect(),
        )
    }

    /// Whether the row at `position` in old core order survived without moving.
    /// Under `All` the caller checks survival itself.
    fn at(&self, position: usize) -> bool {
        match self {
            Self::All => true,
            Self::Rows(rows) => *rows
                .get(position)
                .unwrap_or_else(|| unreachable!("one flag per old row")),
        }
    }

    /// Whether old row `key` did not move.
    fn holds(&self, old: &RowIndex, key: RowKey) -> bool {
        self.at(old
            .core_position(key.0)
            .unwrap_or_else(|| unreachable!("captured anchors name old indexed rows")))
    }
}

/// Whether the rows in both indices appear in the same relative order. Walks both
/// orders in step, comparing identities, and probes membership only where they
/// differ, so inserting or removing k rows costs O(n) comparisons and O(k) probes.
fn kept_order(old: &RowIndex, new: &RowIndex) -> bool {
    let mut old_rows = old.identities().peekable();
    let mut new_rows = new.identities().peekable();
    loop {
        match (old_rows.peek().copied(), new_rows.peek().copied()) {
            (None, None) => return true,
            (Some(before), Some(after)) if before == after => {
                old_rows.next();
                new_rows.next();
            }
            (Some(before), _) if new.core_position(before).is_none() => {
                old_rows.next();
            }
            (_, Some(after)) if old.core_position(after).is_none() => {
                new_rows.next();
            }
            // Two different rows that both survive: their order changed.
            _ => return false,
        }
    }
}

/// For each value, the length of the longest strictly increasing subsequence of the
/// values up to it that ends with it, in O(n log n) by patience sorting.
fn increasing_lengths(values: impl Iterator<Item = usize>) -> Vec<usize> {
    let mut tails: Vec<usize> = Vec::new();
    values
        .map(|value| {
            let length = tails.partition_point(|&tail| tail < value);
            if let Some(tail) = tails.get_mut(length) {
                *tail = value;
            } else {
                tails.push(value);
            }
            length + 1
        })
        .collect()
}

/// Applies an axis/mode transition before any attempt to reuse row-relative points.
/// Unchanged configuration returns None so the caller performs ordinary restoration.
pub(super) fn reset<R: ListRows>(
    old: Option<Configuration>,
    new: Option<Configuration>,
    index: &R,
    geometry: Geometry,
) -> Option<Restored<R::Key>> {
    if old == new {
        return None;
    }
    Some(Restored {
        offset: 0.0,
        requested: 0.0,
        position: new.map(|_| Position::capture(index, geometry, 0.0)),
    })
}

#[cfg(test)]
mod tests;
