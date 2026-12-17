//! Measured lists in which no row takes any room, as when every row of a filter renders
//! nothing.
//!
//! A list has far more rows than it can measure in a frame. So it looks through them all for
//! one that takes room, a frame's measurements at a time, and may be anywhere in them when they
//! all get their content. What it remembers of the rows it has been through is out of date by
//! then. A windowed list has to ask for the rows it looks through, and hears that one got
//! content only while that is mounted; any other hears it of each.
use super::geometry::ListGeometry;
use super::windowed::Windowed;
use super::{RowIndex, core_invariant, list_row_of, main_axis};
use crate::retained::Renderer;
use crate::retained::list_binding::RowSpan;
use crate::retained::list_logical::{LogicalRow, Splice};
use dekto_core::{NodeId, Tree};

/// What a measured list last showed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(in crate::retained) enum Showing {
    /// No row yet, or none since it went back to the edge that it keeps.
    #[default]
    New,
    /// This row, the first in view in the last frame in which that was measured. Once that has
    /// lost its extent in view, another that still has one, wherever it is.
    Row(NodeId),
    /// Nothing, since that row lost its extent in view, or since the list opened. It has no
    /// place but the edge that it keeps.
    Nothing,
}

impl Showing {
    /// What a list shows after a frame that had `first` as the first measured row in view, or
    /// none. `index` has its rows, or those that are mounted. O(1) unless the list has just lost
    /// the row that it showed.
    fn after_frame(self, first: Option<NodeId>, index: &RowIndex) -> Self {
        if let Some(row) = first {
            return Self::Row(row);
        }
        let lost = match self {
            Self::Nothing => return self,
            Self::New => true,
            // One that was scrolled to rows without content has lost none of those it showed.
            Self::Row(row) => index.is_settled_empty(row),
        };
        if !lost || !index.has_settled_empty_rows() {
            return self;
        }
        index.first_with_room().map_or(Self::Nothing, Self::Row)
    }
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
        self.showing = self.showing.after_frame(first, index);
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
        self.forget_empty(index, true);
    }

    /// [`Self::forget_unheard`] of the mounted rows alone, which are those that changed.
    pub(super) fn forget_owed_empty_rows(&mut self, index: &RowIndex) {
        self.forget_empty(index, false);
    }

    fn forget_empty(&mut self, index: &RowIndex, unmounted: bool) {
        let mut splices: Vec<Splice> = Vec::new();
        let all = LogicalRow(0)..LogicalRow(self.rows.count());
        for span in core_invariant(self.rows.spans(&self.binding, all)) {
            let (first, count) = match span {
                RowSpan::Placeholder { .. } if !unmounted => continue,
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
    /// What measured list `id` last showed.
    pub(in crate::retained) fn showing(&self, id: NodeId) -> Showing {
        match self.lists.windowed.get(&id) {
            Some(state) => state.showing,
            None => self.lists.showing.get(&id).copied().unwrap_or_default(),
        }
    }

    /// Takes in what list `id`, whose rows are all mounted, shows once the last phase has
    /// measured them. Every frame of every such list comes here.
    pub(super) fn note_mounted_shown(&mut self, id: NodeId, geometry: ListGeometry) {
        let index = self.list_indices.get(id);
        let offset = main_axis(self.list_offset(id), geometry.axis);
        let (gap, padding) = (geometry.gap, f64::from(geometry.start));
        let leading = index.seek(offset, gap, padding);
        let showing = self.lists.showing.get(&id).copied().unwrap_or_default();
        // While it shows the same row, which is nearly always, nothing more is looked up.
        if leading.is_some_and(|row| showing == Showing::Row(row)) {
            return;
        }
        let end = offset + f64::from(geometry.viewport);
        let first =
            leading.filter(|&row| index.measured(row) && index.start(row, gap, padding) < end);
        let here = |row| index.row_info(row).is_some_and(|(visible, _)| visible);
        let before = match showing {
            // A row that was taken away or hidden tells nothing of the others.
            Showing::Row(row) if !here(row) => Showing::New,
            showing => showing,
        };
        let shown = before.after_frame(first, index);
        if shown != showing {
            self.lists.showing.insert(id, shown);
        }
    }

    /// Makes list `id`, whose rows are all mounted, one that has shown none of them: they are
    /// getting their content, and it goes back to the edge it keeps. Those that took no room
    /// have the estimated extent again until they are measured.
    pub(super) fn start_over(&mut self, tree: &Tree, id: NodeId) {
        self.list_indices.get_mut(id).forget_owed_empty_rows();
        self.lists.showing.insert(id, Showing::New);
        // The rows this frame may lay out are those at that edge, and no longer those it was at.
        self.lists.row_work.admitted.remove(&id);
        // A focus that has been revealed among empty rows holds none of them in view.
        if list_row_of(tree, id, self.focus.revealed).is_some() {
            self.focus.revealed = None;
        }
    }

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
