//! Keyed anchor restore of mounted lists: what a list presented, the anchor a commit
//! captures, and the offset that keeps it in place after the commit.

use super::{RowIndex, bound_row, main_axis, row_u32};
use crate::retained::list_anchor::{self as anchor, Change, Configuration, Position, Shape};
use crate::retained::list_logical::LogicalRow;
use crate::retained::{Renderer, live};
use dekto_core::{NodeId, Tree};

/// What a list showed at its latest layout, in logical points along its axis.
#[derive(Clone, Copy)]
pub(in crate::retained) struct Presented {
    pub(super) geometry: anchor::Geometry,
    pub(super) configuration: Configuration,
}

/// An anchor captured by the first commit since a list's latest layout that changes
/// its rows or geometry. Later commits before that layout only widen `change`.
pub(in crate::retained) struct Restore {
    position: Position,
    /// Offset at capture. A different offset at restore is a user scroll of the
    /// presented rows after the commit, which then chooses the anchor instead.
    captured_offset: f64,
    pub(super) presented: Presented,
    pub(super) old: PresentedRows,
    change: Change,
    /// Where the latest layout put the list by this anchor, while the list was in a measured
    /// row that had not got its size yet (`Renderer::list_size_settled`). The anchor is
    /// spent in the layout that knows the size.
    placed: Option<f64>,
}

impl Restore {
    /// This anchor, which a layout has put the list at `offset` by, for the next layout.
    pub(super) fn kept_at(self, offset: f64) -> Self {
        Self {
            placed: Some(offset),
            ..self
        }
    }

    /// Undo log length; zero once the presented index is a snapshot.
    #[cfg(test)]
    pub(in crate::retained) fn visibility_edits(&self) -> usize {
        match &self.old {
            PresentedRows::Snapshot(_) => 0,
            PresentedRows::Edited(edits) => edits.len(),
        }
    }
}

/// The presented row index, kept until the restore that needs it.
pub(super) enum PresentedRows {
    /// Moved out by a rebuild; the live index replaced it.
    Snapshot(Box<RowIndex>),
    /// The live index, after these visibility edits, oldest first, none of which hid
    /// the anchor row. Undoing them in reverse recovers the presented index. Never
    /// longer than the list's row count.
    Edited(Vec<VisibilityEdit>),
}

pub(super) struct VisibilityEdit {
    row: NodeId,
    previous: bool,
}

fn undo(index: &mut RowIndex, edits: &[VisibilityEdit]) {
    for edit in edits.iter().rev() {
        index.set_visible(edit.row, edit.previous);
    }
}

pub(super) fn anchor_row(position: Position) -> Option<NodeId> {
    match position {
        Position::Row(anchor) => Some(anchor.key.0),
        Position::Absolute(_) => None,
    }
}

impl Renderer {
    /// Applies one row's visibility edit in O(log n), capturing the list's anchor
    /// first. The live index keeps the presented order and extents, so an undo log
    /// replaces a copy, except when the edit hides the anchor row itself: its
    /// fallback needs presented starts, so the presented index is copied once, in
    /// O(n). Amortized over the log, any other edit costs O(log n).
    pub(super) fn record_visibility(&mut self, list: NodeId, row: NodeId, visible: bool) {
        let index = self.list_indices.get(list);
        let (previous, _) = index
            .row_info(row)
            .unwrap_or_else(|| unreachable!("a list's core children are indexed"));
        let logical = self.lists.windowed.get(&list).map_or_else(
            || {
                LogicalRow(row_u32(
                    index
                        .core_position(row)
                        .unwrap_or_else(|| unreachable!("indexed row")),
                ))
            },
            |state| bound_row(state, row),
        );
        if let Some(sticky) = self
            .list_indices
            .find_mut(list)
            .and_then(|index| index.sticky.as_mut())
        {
            sticky.index.set_collapsed(logical, !visible);
        }
        // A rebuild earlier in this commit already read the final visibility.
        if previous == visible {
            return;
        }
        if self.lists.windowed.contains_key(&list) {
            // The logical index already restored this visibility change in prepare.
            self.list_indices.get_mut(list).set_visible(row, visible);
            return;
        }
        self.begin_restore(list, Change::GeometryOnly, false);
        let index = self.list_indices.get_mut(list);
        // A list never laid out has no restore, and a snapshot needs no undo log.
        if let Some(restore) = self.lists.restores.get_mut(&list)
            && let PresentedRows::Edited(edits) = &mut restore.old
        {
            // A hidden list can take edits for many commits; past one per row a copy
            // is cheaper than the log, which keeps it bounded by the row count.
            if (!visible && anchor_row(restore.position) == Some(row))
                || edits.len() >= index.row_count()
            {
                let mut presented = index.clone();
                undo(&mut presented, edits);
                restore.old = PresentedRows::Snapshot(Box::new(presented));
            } else {
                edits.push(VisibilityEdit { row, previous });
            }
        }
        index.set_visible(row, visible);
    }

    /// Captures list `id`'s anchor before a commit changes its rows or geometry, unless
    /// an earlier commit since its last layout already did: that capture still names
    /// what the user sees. `rebuild` means the caller replaces the index next, so the
    /// presented one is moved out rather than copied. Lists never laid out show
    /// nothing to keep.
    pub(super) fn begin_restore(&mut self, id: NodeId, change: Change, rebuild: bool) {
        let Some(&presented) = self.lists.presented.get(&id) else {
            return;
        };
        if let Some(restore) = self.lists.restores.get_mut(&id) {
            if matches!(change, Change::Structural) {
                restore.change = Change::Structural;
            }
            if rebuild && let PresentedRows::Edited(edits) = &mut restore.old {
                let mut index = self
                    .list_indices
                    .remove(id)
                    .unwrap_or_else(|| unreachable!("presented lists are indexed"));
                undo(&mut index, edits);
                restore.old = PresentedRows::Snapshot(Box::new(index));
            }
            return;
        }
        let offset = main_axis(self.list_offset(id), presented.configuration.axis);
        let index = self.list_indices.get(id);
        let position = Position::capture(index, presented.geometry, offset);
        let old = if rebuild {
            PresentedRows::Snapshot(Box::new(
                self.list_indices
                    .remove(id)
                    .unwrap_or_else(|| unreachable!("presented lists are indexed")),
            ))
        } else {
            PresentedRows::Edited(Vec::new())
        };
        self.lists.restores.insert(
            id,
            Restore {
                position,
                captured_offset: offset,
                presented,
                old,
                change,
                placed: None,
            },
        );
    }

    /// Final offset of a pending restore against `current` geometry, before clamping
    /// to the list's own content length. An axis change starts at zero; an offset that
    /// moved since capture is a user scroll of the presented rows, so it is recaptured.
    /// A list whose chosen offset is zero stays at zero. `shape` is the list's current
    /// declaration's. `None` once something has moved the list since a layout placed it.
    pub(super) fn restored_offset(
        &self,
        id: NodeId,
        restore: &Restore,
        current: Presented,
        offset: f64,
        shape: Shape,
    ) -> Option<f64> {
        let live = self.list_indices.get(id);
        if let Some(reset) = anchor::reset(
            Some(restore.presented.configuration),
            Some(current.configuration),
            live,
            current.geometry,
        ) {
            return Some(reset.offset);
        }
        if restore
            .placed
            .is_some_and(|placed| placed.to_bits() != offset.to_bits())
        {
            return None;
        }
        let scrolled =
            restore.placed.is_none() && offset.to_bits() != restore.captured_offset.to_bits();
        // At the start, stay at the start: rows inserted at the top become visible,
        // as CSS `overflow-anchor` behaves at the scroll origin. The restore is still
        // kept, because a user scroll after the commit chooses a row anchor.
        let chosen = if scrolled {
            offset
        } else {
            restore.captured_offset
        };
        if chosen == 0.0 {
            return Some(0.0);
        }
        let materialized;
        let old =
            match &restore.old {
                PresentedRows::Snapshot(index) => index.as_ref(),
                PresentedRows::Edited(edits) if scrolled && !edits.is_empty() => {
                    let mut presented = live.clone();
                    undo(&mut presented, edits);
                    materialized = presented;
                    &materialized
                }
                // Visibility edits keep every row's extent, and none hid the anchor
                // row: a surviving anchor's only old-index query, its extent, agrees.
                PresentedRows::Edited(_) => {
                    debug_assert!(anchor_row(restore.position).is_none_or(|row| {
                        live.row_info(row).is_some_and(|(visible, _)| visible)
                    }));
                    live
                }
            };
        let position = if scrolled {
            Position::capture(old, restore.presented.geometry, offset)
        } else {
            restore.position
        };
        let restored = position.restore(
            old,
            restore.presented.geometry,
            live,
            current.geometry,
            restore.change,
            shape,
        );
        Some(restored.offset)
    }

    /// Whether list `id` has the size it is drawn with in this frame: no measured row around
    /// it is owed a measurement or a layout, which a commit that resizes the list brings
    /// about. Until then its box is what the last frame showed. O(depth) while the window
    /// has a measured list.
    pub(super) fn list_size_settled(&self, tree: &Tree, id: NodeId) -> bool {
        if self.lists.estimated.is_empty() {
            return true;
        }
        let mut child = live(tree, id);
        while let Some(parent) = child.parent() {
            if self.lists.estimated.contains(&parent.id()) {
                let clean = |row| !self.layout.dirty(self.nodes.get(row).layout);
                if !self.list_indices.get(parent.id()).measured(child.id())
                    || !self.nodes.slot(child.id()).is_some_and(clean)
                {
                    return false;
                }
            }
            child = parent;
        }
        true
    }

    /// Forgets the places that a pass kept for lists whose size it then found out without
    /// changing it, so that the next commit starts from what this frame draws.
    pub(super) fn spend_settled_places(&mut self, tree: &Tree) {
        let restores = self.lists.restores.iter();
        let placed = restores.filter(|(_, restore)| restore.placed.is_some());
        let windowed = self.lists.windowed.iter();
        let held = windowed.filter(|(_, state)| state.held.is_some());
        let held = placed.map(|(&id, _)| id).chain(held.map(|(&id, _)| id));
        for id in held.collect::<Vec<_>>() {
            if !self.list_size_settled(tree, id) {
                continue;
            }
            self.lists.restores.remove(&id);
            if let Some(state) = self.lists.windowed.get_mut(&id) {
                state.held = None;
            }
        }
    }
}
