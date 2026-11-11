//! Pure keyed anchoring over logical rows, independent of mounted row islands.
#![cfg_attr(
    not(test),
    expect(dead_code, reason = "List B task 7 wires anchoring into commits")
)]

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

    /// Restores once against final batch geometry; never clamps against the old maximum.
    /// `GeometryOnly` requires identical key order/membership (visibility may change).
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
                if let Some((true, extent)) = new.row_info(anchor.key.0) {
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
                        Change::Structural => structural_fallback(old, new, anchor.key),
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

// One membership pass, with constant-time new-key probes. New rows are not fallbacks.
fn structural_fallback(old: &RowIndex, new: &RowIndex, anchor: RowKey) -> Option<RowKey> {
    let mut after_anchor = false;
    let mut predecessor = None;
    for id in old.identities() {
        if id == anchor.0 {
            after_anchor = true;
        } else if matches!(new.row_info(id), Some((true, extent)) if extent > 0.0) {
            if after_anchor {
                return Some(RowKey(id));
            }
            predecessor = Some(RowKey(id));
        }
    }
    predecessor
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
