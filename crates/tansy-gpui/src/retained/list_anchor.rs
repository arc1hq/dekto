//! Pure keyed anchoring over logical rows, independent of mounted row islands.

use tansy_core::{ListAxis, NodeId};

use super::list_index::RowIndex;

/// Stage B identity; never a visible rank, arena slot, or mounted-island handle.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct RowKey(pub(super) NodeId);

/// Signed logical points from a stable row's leading edge.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Anchor {
    pub(super) key: RowKey,
    pub(super) within_row_points: f64,
}

/// Empty/all-zero content retains its absolute position instead of a fabricated key.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Position {
    Row(Anchor),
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
    fn clamp(self, index: &RowIndex, offset: f64) -> f64 {
        offset.max(0.0).min(
            (index.total(self.gap, self.padding_start, self.padding_end) - self.viewport).max(0.0),
        )
    }

    fn start(self, index: &RowIndex, key: RowKey) -> f64 {
        index.start(key.0, self.gap, self.padding_start)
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

/// Caller identifies whether core order/membership changed in the atomic batch.
#[derive(Clone, Copy)]
pub(super) enum Change {
    GeometryOnly,
    Structural,
}

/// A final clamped offset and canonical anchor, or no anchor after leaving list mode.
#[derive(Debug)]
pub(super) struct Restored {
    pub(super) offset: f64,
    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "commits recapture from the presented index; measurement keeps it"
        )
    )]
    pub(super) position: Option<Position>,
}

impl Position {
    /// Captures half-open row intersections, signed gaps/padding, or absolute fallback.
    /// Hidden/zero viewports retain their existing position instead of recapturing.
    pub(super) fn capture(index: &RowIndex, geometry: Geometry, offset: f64) -> Self {
        let offset = geometry.clamp(index, offset);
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
    pub(super) fn measured_offset(
        self,
        index: &RowIndex,
        geometry: Geometry,
        old_extent: f64,
    ) -> f64 {
        let requested = match self {
            Self::Absolute(offset) => offset,
            Self::Row(anchor) => {
                let (_, extent) = index
                    .row_info(anchor.key.0)
                    .unwrap_or_else(|| unreachable!("measurement preserves row membership"));
                let within = anchor.within_row_points;
                let within = if within < 0.0 {
                    let lower = index
                        .positive_neighbor(anchor.key.0, false)
                        .map_or(0.0, |id| {
                            index.end(id, geometry.gap, geometry.padding_start)
                        });
                    within.max(lower - geometry.start(index, anchor.key))
                } else if within < old_extent {
                    within.min(extent)
                } else {
                    extent + (within - old_extent).min(geometry.padding_end)
                };
                geometry.start(index, anchor.key) + within
            }
        };
        geometry.clamp(index, requested)
    }

    /// Restores once against final batch geometry; never clamps against the old maximum.
    /// `GeometryOnly` requires identical key order/membership (visibility may change).
    /// After a `Structural` change an anchor row that moved counts as removed, and
    /// only rows that did not move are fallbacks, so a reorder never drags the
    /// viewport after one row. Detecting a move costs one O(n) pass of identity
    /// comparisons when surviving rows keep their order, and O(n log n) when some
    /// row moved.
    /// The caller retains this position and the last presented index while suspended;
    /// restoration resumes when the viewport is shown with positive size.
    pub(super) fn restore(
        self,
        old: &RowIndex,
        old_geometry: Geometry,
        new: &RowIndex,
        new_geometry: Geometry,
        change: Change,
    ) -> Restored {
        let requested = match self {
            Self::Absolute(offset) => offset,
            Self::Row(anchor) => {
                let stationary = match change {
                    Change::GeometryOnly => Stationary::All,
                    Change::Structural => Stationary::compute(old, new),
                };
                let kept = match new.row_info(anchor.key.0) {
                    Some((true, extent)) if stationary.holds(old, anchor.key) => Some(extent),
                    _ => None,
                };
                if let Some(extent) = kept {
                    let old_extent = old
                        .row_info(anchor.key.0)
                        .unwrap_or_else(|| unreachable!("captured anchors name old indexed rows"))
                        .1;
                    let within = anchor.within_row_points;
                    let bounded = if within < 0.0 {
                        let lower = new
                            .positive_neighbor(anchor.key.0, false)
                            .map_or(0.0, |id| {
                                new.end(id, new_geometry.gap, new_geometry.padding_start)
                            });
                        within.max(lower - new_geometry.start(new, anchor.key))
                    } else if within < old_extent {
                        within.min(extent)
                    } else {
                        extent + (within - old_extent).min(new_geometry.padding_end)
                    };
                    new_geometry.start(new, anchor.key) + bounded
                } else {
                    let fallback = match change {
                        Change::GeometryOnly => new
                            .positive_neighbor(anchor.key.0, true)
                            .or_else(|| new.positive_neighbor(anchor.key.0, false))
                            .map(RowKey),
                        Change::Structural => {
                            structural_fallback(old, new, anchor.key, &stationary)
                        }
                    };
                    fallback.map_or(0.0, |key| {
                        let old_offset =
                            old_geometry.start(old, anchor.key) + anchor.within_row_points;
                        let old_screen_start = old_geometry.start(old, key) - old_offset;
                        new_geometry.start(new, key) - old_screen_start
                    })
                }
            }
        };
        let offset = new_geometry.clamp(new, requested);
        Restored {
            offset,
            position: Some(Self::capture(new, new_geometry, offset)),
        }
    }
}

// One membership pass, with constant-time new-key probes. New and moved rows are
// not fallbacks.
fn structural_fallback(
    old: &RowIndex,
    new: &RowIndex,
    anchor: RowKey,
    stationary: &Stationary,
) -> Option<RowKey> {
    let mut after_anchor = false;
    let mut predecessor = None;
    for (position, id) in old.identities().enumerate() {
        if id == anchor.0 {
            after_anchor = true;
        } else if stationary.at(position)
            && matches!(new.row_info(id), Some((true, extent)) if extent > 0.0)
        {
            if after_anchor {
                return Some(RowKey(id));
            }
            predecessor = Some(RowKey(id));
        }
    }
    predecessor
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
pub(super) fn reset(
    old: Option<Configuration>,
    new: Option<Configuration>,
    index: &RowIndex,
    geometry: Geometry,
) -> Option<Restored> {
    if old == new {
        return None;
    }
    Some(Restored {
        offset: 0.0,
        position: new.map(|_| Position::capture(index, geometry, 0.0)),
    })
}

#[cfg(test)]
mod tests;
