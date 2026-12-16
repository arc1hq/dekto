//! Measured windowed lists in which no row takes any room, as when every row of a filter
//! renders nothing.
//!
//! Native hears that a row got content only while the row is mounted, and a list of empty rows
//! has far more of them than a request can name. So it looks through them all for one that
//! takes room, a request at a time, and may be anywhere in them when they all get their
//! content. What it remembers of the rows it has been through is out of date by then.
use super::windowed::Windowed;
use super::{RowIndex, core_invariant};
use crate::retained::Renderer;
use crate::retained::list_binding::RowSpan;
use crate::retained::list_logical::{LogicalRow, Splice};
use dekto_core::NodeId;

/// What a measured windowed list last showed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Showing {
    /// No row yet, or none since it went back to the edge that it keeps.
    New,
    /// This row, the first in view in the last frame in which that was measured.
    Row(NodeId),
    /// Nothing, since that row lost its extent in view, or since the list opened. It has no
    /// place but the edge that it keeps.
    Nothing,
}

impl Windowed {
    /// Takes in that the rows `visible` are in view in this frame, the first of which takes
    /// room. `index` has those that are mounted. Every frame of every list comes here.
    pub(super) fn note_shown(&mut self, index: &RowIndex, visible: &std::ops::Range<u32>) {
        let first = (!visible.is_empty())
            .then(|| self.binding.slot(LogicalRow(visible.start)))
            .flatten()
            .and_then(|slot| self.binding.node(slot))
            .filter(|&id| index.measured(id));
        if let Some(row) = first {
            self.showing = Showing::Row(row);
            return;
        }
        let lost = match self.showing {
            Showing::New | Showing::Nothing => true,
            // One that was scrolled to rows without content has lost none of those it showed.
            Showing::Row(row) => index.is_settled_empty(row),
        };
        if lost && index.takes_no_room() {
            self.showing = Showing::Nothing;
        }
    }

    /// Whether the row before `row`, or after it in a list that `keeps_end`, takes no room.
    /// Where that one was the anchor and turned out empty in the phase of the anchor, `row` is
    /// the anchor now, and no phase is left for it but the later ones.
    pub(super) fn is_beside_empty_row(&self, row: LogicalRow, keeps_end: bool) -> bool {
        let beside = if keeps_end {
            Some(row.0 + 1).filter(|&row| row < self.rows.count())
        } else {
            row.0.checked_sub(1)
        };
        beside.is_some_and(|row| core_invariant(self.rows.row_info(LogicalRow(row))).extent <= 0.0)
    }

    /// Takes the rows that are not mounted, and those that are and took no room when they were
    /// last measured, to have the estimated extent again. `index` has those that were measured
    /// as they are now.
    pub(super) fn forget_unheard(&mut self, index: &RowIndex) {
        let mut splices: Vec<Splice> = Vec::new();
        let all = LogicalRow(0)..LogicalRow(self.rows.count());
        for span in core_invariant(self.rows.spans(&self.binding, all)) {
            let (first, count) = match span {
                RowSpan::Placeholder { first, count } => (first, count),
                RowSpan::Mounted { row, slot } => {
                    let info = core_invariant(self.rows.row_info(row));
                    let empty = info.visible && info.extent <= 0.0;
                    let id = self.binding.node(slot);
                    if !empty || id.is_none_or(|id| index.measured(id)) {
                        continue;
                    }
                    (row, 1)
                }
            };
            match splices.last_mut() {
                Some(last) if last.at + last.insert == first.0 => {
                    last.remove += count;
                    last.insert += count;
                }
                _ => splices.push(Splice {
                    at: first.0,
                    remove: count,
                    insert: count,
                }),
            }
        }
        let map = core_invariant(self.rows.splice_map(&splices));
        let estimate = self.rows.estimate();
        core_invariant(self.rows.edit(&map, &[], estimate));
    }
}

impl Renderer {
    /// Whether the phases that measure rows run once more in this frame, because all that a list
    /// which shows nothing has measured came out empty. It would get no farther in a frame than
    /// a viewport of rows at their estimate. Every turn follows a measurement, which the
    /// frame's row budget bounds.
    pub(super) fn takes_another_turn(&mut self) -> bool {
        let mut unfinished = false;
        for state in self.lists.windowed.values_mut() {
            unfinished |= std::mem::take(&mut state.unfinished);
        }
        unfinished && self.lists.row_work.remaining > 0
    }
}
