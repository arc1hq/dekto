//! Programmatic `scroll_list` requests: waiting requests, settling holds and their
//! destinations in index space.

#[cfg(any(test, feature = "test-support"))]
use super::RowIndex;
use super::emptied::Showing;
use super::geometry::{ListGeometry, ModeRows, list_cross, mounted_node};
use super::state::WaitingScroll;
use super::sticky::{occupied_main, sticky_placement};
use super::windowed::Windowed;
use super::{along, core_invariant, list_config, list_row_of, list_scroll_mut, main_axis};
use crate::retained::list_binding::RowSpan;
use crate::retained::list_logical::LogicalRow;
use crate::retained::nodes::Slot;
use crate::retained::{Renderer, live, props};
use dekto_core::{NodeId, Tree};

/// Index-space work of the latest `scroll_destination` on this test thread: logical
/// chunk steps, mounted prefix walks and sticky placement evaluations.
#[cfg(any(test, feature = "test-support"))]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct ScrollWork {
    pub(crate) chunk_steps: usize,
    pub(crate) prefix_walks: usize,
    pub(crate) placements: usize,
}

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    static SCROLL_WORK: std::cell::Cell<ScrollWork> = const {
        std::cell::Cell::new(ScrollWork { chunk_steps: 0, prefix_walks: 0, placements: 0 })
    };
    static SCROLL_PLACEMENTS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// How many times longer than estimated the rows of a list may turn out before an offset that
/// was asked for is found where it is, and not from the end (`Renderer::outruns_list`). It
/// only decides which rows are measured first, so a worse estimate costs frames or moves the
/// place, and the list still settles.
const OUT_OF_REACH: f64 = 16.0;

// Each waiting request is one map value; keep it to core's target and its flag.
const _: () = assert!(size_of::<WaitingScroll>() <= 32);

impl crate::retained::focus::ScrollHold {
    /// The request this hold keeps solving.
    pub(super) fn target(self) -> dekto_core::ScrollTarget {
        match self {
            Self::Index(target) => dekto_core::ScrollTarget::Index(target),
            Self::End => dekto_core::ScrollTarget::End,
            Self::Offset(offset) => dekto_core::ScrollTarget::Offset(offset),
            Self::Refill(target) => target,
        }
    }

    /// The row whose place on screen the corrections of a measurement pass keep, in a list
    /// that `showing` says of. One that shows nothing has no place but its edge.
    pub(super) fn held_row(self, showing: Showing) -> Option<dekto_core::IndexTarget> {
        match self {
            Self::Index(target) => Some(target),
            Self::Refill(dekto_core::ScrollTarget::Index(target))
                if showing != Showing::Nothing =>
            {
                Some(target)
            }
            Self::End | Self::Offset(_) | Self::Refill(_) => None,
        }
    }
}

impl Renderer {
    /// Records this commit's accepted `scroll_list` requests, latest per list, and
    /// drops waiting requests and settling holds the commit made stale. A request
    /// supersedes older native intents in its own list only: a pending or settling
    /// focus reveal of one of its rows, a Tab waiting on one of its rows and its hold.
    /// Keyboard focus itself never moves. A request for a View without a list is not for here.
    pub(in crate::retained) fn prepare_list_scrolls(
        &mut self,
        tree: &Tree,
        changes: &dekto_core::ChangeSet,
    ) {
        if !self.lists.scrolls.is_empty() || !self.focus.scroll_holds.is_empty() {
            for id in &changes.destroyed {
                self.lists.scrolls.remove(id);
                self.focus.scroll_holds.remove(id);
            }
            for change in &changes.live {
                // A `list` change may switch mode, axis or windowing, and a mounted
                // list's child change is a structural edit: keyed anchoring takes over.
                if change.list || (change.children && !self.lists.windowed.contains_key(&change.id))
                {
                    self.focus.scroll_holds.remove(&change.id);
                }
                if change.list && !self.lists.contains(change.id) {
                    self.lists.scrolls.remove(&change.id);
                }
            }
            for (id, _) in &changes.list_splices {
                self.focus.scroll_holds.remove(id);
            }
        }
        for request in &changes.list_scrolls {
            let list = request.id;
            // Core accepts scrolling Views too (CTL-1). `record_scroll_requests` takes
            // theirs, which must not reach the list state below.
            if props(live(tree, list)).is_none_or(|props| props.list.is_none()) {
                continue;
            }
            debug_assert!(self.lists.contains(list), "every live list is declared");
            // A scroll-only change set names no live node, so nothing else republishes.
            self.a11y_dirty = true;
            let waiting = WaitingScroll {
                target: request.target,
                holds: true,
            };
            self.lists.scrolls.insert(list, waiting);
            self.focus.scroll_holds.remove(&list);
            if list_row_of(tree, list, self.focus.reveal).is_some() {
                self.focus.reveal = None;
            }
            if list_row_of(tree, list, self.focus.revealed).is_some() {
                self.focus.revealed = None;
            }
            if self
                .focus
                .traversal
                .is_some_and(|traversal| traversal.list == list)
            {
                self.focus.traversal = None;
            }
        }
    }

    /// Applies list `slot`'s waiting request, or re-solves its settling hold, as an
    /// absolute offset clamped into the content. Runs after keyed anchoring, so the
    /// request wins over the anchor, and before the focus reveal, which only a reveal
    /// started after the request was recorded can still hold. A windowed list posts its
    /// next range without travel hysteresis. The request is held while rows are measured,
    /// in this list or around it, unless a focus request in the list has ended that.
    pub(super) fn apply_list_scroll(&mut self, tree: &Tree, slot: Slot, geometry: ListGeometry) {
        let id = self.nodes.get(slot).id;
        let target = if let Some(WaitingScroll { target, holds }) = self.lists.scrolls.remove(&id) {
            if let Some(state) = self.lists.windowed.get_mut(&id) {
                state.last_posted = None;
            }
            // A fixed list in a measured row may get its size only in a later phase.
            if holds && !self.lists.estimated.is_empty() {
                let hold = match target {
                    dekto_core::ScrollTarget::Index(index) => {
                        crate::retained::focus::ScrollHold::Index(index)
                    }
                    dekto_core::ScrollTarget::End => crate::retained::focus::ScrollHold::End,
                    dekto_core::ScrollTarget::Offset(offset) => {
                        crate::retained::focus::ScrollHold::Offset(offset)
                    }
                };
                self.focus.scroll_holds.insert(id, hold);
            }
            target
        } else if let Some(hold) = self.focus.scroll_holds.get(&id) {
            hold.target()
        } else {
            return;
        };
        self.place_list_scroll(tree, slot, geometry, target);
    }

    /// Moves list `slot` to `target`; returns whether its offset changed.
    fn place_list_scroll(
        &mut self,
        tree: &Tree,
        slot: Slot,
        geometry: ListGeometry,
        target: dekto_core::ScrollTarget,
    ) -> bool {
        let id = self.nodes.get(slot).id;
        if self.showing(id) == Showing::Nothing {
            // The list has no place but its edge, and goes there once it has content: the rows
            // it has been through count for nothing, so a row or an offset would be found among
            // those after them.
            if let Some(hold) = self.focus.scroll_holds.get_mut(&id) {
                *hold = crate::retained::focus::ScrollHold::Refill(target);
            }
            return false;
        }
        let desired = self.scroll_destination(tree, slot, geometry, target);
        let scroll = list_scroll_mut(&mut self.nodes, slot);
        let before = scroll.logical_offset();
        scroll.place_logical(along(geometry.axis, desired));
        let moved = scroll.logical_offset() != before;
        self.a11y_dirty |= moved;
        if moved {
            self.animation.indicator_scrolled(id);
        }
        // As a View's request does (`landed`), whether or not it moved anything.
        let at_end = self.at_end(slot);
        self.land_list(slot, at_end);
        let hold = self.focus.scroll_holds.get(&id);
        if !at_end && matches!(hold, Some(crate::retained::focus::ScrollHold::Offset(_))) {
            self.focus.scroll_holds.remove(&id);
        }
        moved
    }

    /// Unclamped main-axis offset for `target` in list `slot`. An index aligns
    /// `start - view_position * (viewport - extent) - view_offset`, where a hidden row
    /// has no extent and starts where the next shown row does; sticky headers move
    /// the row out from under the header that pins over it. An index that a later
    /// commit put past the end aligns the last row. O(log N) on fixed lists.
    pub(super) fn scroll_destination(
        &mut self,
        tree: &Tree,
        slot: Slot,
        geometry: ListGeometry,
        target: dekto_core::ScrollTarget,
    ) -> f64 {
        #[cfg(any(test, feature = "test-support"))]
        let before = (
            crate::retained::list_logical::work_counters().chunk_steps,
            RowIndex::prefix_walks(),
            SCROLL_PLACEMENTS.with(|count| count.replace(0)),
        );
        #[cfg(feature = "test-support")]
        let tree_before = crate::retained::list_logical::tree_visits();
        let viewport = f64::from(geometry.viewport);
        let id = self.nodes.get(slot).id;
        let desired = match target {
            dekto_core::ScrollTarget::Offset(offset) => offset.get(),
            dekto_core::ScrollTarget::End => (geometry.length - viewport).max(0.0),
            dekto_core::ScrollTarget::Index(request) => {
                let index = self.list_indices.get(id);
                let rows = ModeRows::of(index, self.lists.windowed.get(&id));
                let count = rows.count();
                // Core checked the index against the batch's final count; a later
                // commit may have shrunk the list while this request waited.
                if let Some(last) = count.checked_sub(1) {
                    let row = LogicalRow(request.row().min(last));
                    let start = rows.start(row, geometry);
                    // Unlike `ModeRows::metadata_visible`, a mounted row missing from
                    // the index counts as hidden here.
                    let visible = match rows {
                        ModeRows::Mounted(index) => index
                            .logical_node(row)
                            .and_then(|node| index.row_info(node))
                            .is_some_and(|(visible, _)| visible),
                        ModeRows::Windowed(state) => {
                            core_invariant(state.rows.row_info(row)).visible
                        }
                    };
                    let extent = if visible {
                        rows.extent(row, geometry)
                    } else {
                        0.0
                    };
                    let natural = start - request.view_position() * (viewport - extent);
                    let sticky = props(live(tree, id))
                        .and_then(|props| props.list.as_deref())
                        .is_some_and(|config| !config.row_metadata.is_empty());
                    let aligned = if sticky {
                        self.sticky_aligned(
                            tree,
                            id,
                            geometry,
                            row,
                            start,
                            natural,
                            request.view_position(),
                        )
                    } else {
                        natural
                    };
                    aligned - request.view_offset()
                } else {
                    0.0
                }
            }
        };
        #[cfg(any(test, feature = "test-support"))]
        SCROLL_WORK.with(|work| {
            work.set(ScrollWork {
                chunk_steps: crate::retained::list_logical::work_counters().chunk_steps - before.0,
                prefix_walks: RowIndex::prefix_walks() - before.1,
                placements: SCROLL_PLACEMENTS.with(|count| count.replace(before.2)),
            });
        });
        #[cfg(feature = "test-support")]
        crate::headless::record_scroll_work(
            Self::last_scroll_work().prefix_walks,
            Self::last_scroll_work().placements,
            crate::retained::list_logical::tree_visits() - tree_before,
        );
        desired
    }

    /// Aligns logical `row` of sticky list `id` (natural offset `natural`, before the
    /// caller subtracts `view_offset`) so that no other row's pinned header covers it.
    /// At `view_position` 0 this is `sticky_reveal`'s leading alignment: a header aligns
    /// its own start, an item starts at the trailing edge of its section's header. A
    /// positive `view_position` keeps `natural` unless the header pinned there covers
    /// the row, and then aligns it the same way. At most two placement evaluations,
    /// each O(log H + log N). A header that fills the viewport leaves the natural row
    /// start, with no claim that the row is visible.
    #[expect(clippy::too_many_arguments, reason = "distinct alignment inputs")]
    fn sticky_aligned(
        &mut self,
        tree: &Tree,
        id: NodeId,
        geometry: ListGeometry,
        row: LogicalRow,
        start: f64,
        natural: f64,
        view_position: f64,
    ) -> f64 {
        let viewport = f64::from(geometry.viewport);
        let metadata = &list_config(live(tree, id)).row_metadata;
        let index = self.list_indices.get_mut(id);
        crate::retained::list_sticky::StickyState::synchronize(&mut index.sticky, metadata);
        let Some(mut sticky) = index.sticky.take() else {
            return natural;
        };
        let index = self.list_indices.get(id);
        let windowed = self.lists.windowed.get(&id);
        let scale = self.scale.unwrap_or(1.0);
        let padding_start = f64::from(geometry.start);
        let marker = sticky.index.active(row);
        let mut at = |offset: f64| {
            #[cfg(any(test, feature = "test-support"))]
            SCROLL_PLACEMENTS.with(|count| count.set(count.get() + 1));
            sticky_placement(&mut sticky.index, index, windowed, geometry, offset, scale)
        };
        let clear_of_header = view_position > 0.0
            && at(natural)
                .filter(|placement| placement.row != row)
                .map(|placement| occupied_main(placement, geometry.horizontal))
                .filter(|&(_, length)| length > 0.0)
                .is_none_or(|(leading, length)| {
                    start >= natural + padding_start + leading + length
                });
        let aligned = if clear_of_header {
            natural
        } else {
            match marker {
                Some(marker) if marker == row => start - padding_start,
                Some(marker) => {
                    let extent = ModeRows::of(index, windowed).extent(marker, geometry);
                    let below = start - padding_start - extent;
                    if padding_start + extent < viewport
                        && at(below).is_some_and(|placement| placement.row == marker)
                    {
                        below
                    } else {
                        start
                    }
                }
                None => start,
            }
        };
        self.list_indices.get_mut(id).sticky = Some(sticky);
        aligned
    }

    /// Resolves this list's one held destination with bounded index lookups. An
    /// unmounted windowed destination consumes no admission or measurement token.
    pub(super) fn measurement_destination(
        &self,
        tree: &Tree,
        id: NodeId,
        windowed: Option<&Windowed>,
    ) -> Option<NodeId> {
        let held = self.focus.scroll_holds.get(&id).and_then(|hold| {
            let rows = ModeRows::of(self.list_indices.get(id), windowed);
            let last = rows.count().checked_sub(1)?;
            let row = LogicalRow(match hold.target() {
                dekto_core::ScrollTarget::Index(target) => target.row().min(last),
                dekto_core::ScrollTarget::End => last,
                dekto_core::ScrollTarget::Offset(_) => return None,
            });
            match rows {
                ModeRows::Mounted(index) => Some(mounted_node(index, row)),
                ModeRows::Windowed(_) => rows.node(row),
            }
        });
        held.or_else(|| list_row_of(tree, id, self.focus.reveal))
    }

    /// Re-solves after a measurement pass, before placement and hold release, so
    /// the destination's own extent contributes `view_position * delta_extent`.
    pub(super) fn resolve_measured_scroll(
        &mut self,
        tree: &Tree,
        slot: Slot,
        geometry: ListGeometry,
    ) {
        let id = self.nodes.get(slot).id;
        if let Some(hold) = self.focus.scroll_holds.get(&id).copied() {
            self.place_list_scroll(tree, slot, geometry, hold.target());
        }
    }

    /// Whether the offset `asked` that list `id` is held to is one only its end can answer,
    /// as in `scrollTo` with a huge number: the rows would have to be `OUT_OF_REACH` times as
    /// long as they are taken to be to reach it. The rows at the end are then measured first,
    /// as for a `scrollToEnd`. Any nearer offset may be a place between the rows, which is
    /// found by measuring from the leading one.
    pub(in crate::retained) fn outruns_list(
        &self,
        id: NodeId,
        asked: dekto_core::ScrollOffset,
    ) -> bool {
        self.lists.presented.get(&id).is_some_and(|presented| {
            let offset = main_axis(self.list_offset(id), presented.configuration.axis);
            asked.get() >= OUT_OF_REACH * (offset + presented.geometry.viewport)
        })
    }

    /// Ends the holds whose target is mounted, called once every window is ready: a
    /// mounted list's rows are all mounted, and a windowed list keeps waiting, without
    /// asking for frames, until JS mounts the target row (the last row for an end). Fixed
    /// rows are where they are going to be, mounted or not. A list that was told where to go
    /// while it showed nothing is held to that for as long as it does, and then until JS has
    /// mounted the rows above the place too, which would move it.
    pub(in crate::retained) fn release_settled_list_scrolls(&mut self, tree: &Tree) {
        if self.focus.scroll_holds.is_empty() {
            return;
        }
        let mut holds = std::mem::take(&mut self.focus.scroll_holds);
        holds.retain(|&id, hold| {
            let row = match hold {
                crate::retained::focus::ScrollHold::Index(target) => target.row(),
                // An offset is held only while its end, and so the last row, is in view.
                crate::retained::focus::ScrollHold::End
                | crate::retained::focus::ScrollHold::Offset(_) => u32::MAX,
                crate::retained::focus::ScrollHold::Refill(_) => {
                    return self.showing(id) == Showing::Nothing
                        || self
                            .nodes
                            .slot(id)
                            .is_some_and(|slot| !self.window_mounted(tree, slot));
                }
            };
            let windowed = self.lists.windowed.get(&id);
            let measured = windowed.filter(|_| self.lists.estimated.contains(&id));
            measured.is_some_and(|state| {
                state
                    .rows
                    .count()
                    .checked_sub(1)
                    .is_some_and(|last| state.binding.slot(LogicalRow(row.min(last))).is_none())
            })
        });
        self.focus.scroll_holds = holds;
    }

    /// Whether the rows of list `slot` from its viewport to the far edge of its layout window
    /// are what they are going to be, given that no list waits for a measurement: the rows of
    /// a windowed list that JS has not mounted are not, nor are those of a list without any
    /// room. The rows above do not move the viewport against the end.
    pub(in crate::retained) fn rows_settled(&self, tree: &Tree, slot: Slot) -> bool {
        let geometry = self.list_geometry(tree, slot, self.scale.unwrap_or(1.0));
        if geometry.viewport <= 0.0 || list_cross(geometry) <= 0.0 {
            return false;
        }
        self.rows_mounted(slot, geometry, 0.0)
    }

    /// Whether JS has mounted all rows of the layout window of list `slot`.
    fn window_mounted(&self, tree: &Tree, slot: Slot) -> bool {
        let geometry = self.list_geometry(tree, slot, self.scale.unwrap_or(1.0));
        self.rows_mounted(slot, geometry, geometry.overscan)
    }

    /// Whether the rows of list `slot` from `above` points over its viewport to the far edge of
    /// its layout window are mounted, which only those of a windowed list may not be.
    fn rows_mounted(&self, slot: Slot, geometry: ListGeometry, above: f64) -> bool {
        let id = self.nodes.get(slot).id;
        let state = self.lists.windowed.get(&id).filter(|_| geometry.estimated);
        state.is_none_or(|state| {
            let offset = main_axis(self.list_offset(id), geometry.axis);
            let end = offset + f64::from(geometry.viewport) + geometry.overscan;
            let rows = state.point_range(geometry, (offset - above).max(0.0), end);
            let rows = LogicalRow(rows.start)..LogicalRow(rows.end);
            core_invariant(state.rows.spans(&state.binding, rows))
                .all(|span| matches!(span, RowSpan::Mounted { .. }))
        })
    }

    /// Logical index storage size for benchmark bounds, in O(1).
    #[cfg(feature = "test-support")]
    pub(crate) fn logical_chunks(&self, id: NodeId) -> Option<crate::headless::LogicalChunks> {
        Some(self.lists.windowed.get(&id)?.rows.benchmark_chunks())
    }

    /// Index-space work of the latest scroll destination on this test thread.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn last_scroll_work() -> ScrollWork {
        SCROLL_WORK.with(std::cell::Cell::get)
    }

    /// Requests waiting for layout and holds settling, for tests.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn list_scroll_state(&self, id: NodeId) -> crate::headless::ListScrollState {
        crate::headless::ListScrollState {
            waiting: self.lists.scrolls.contains_key(&id),
            holding: self.focus.scroll_holds.contains_key(&id),
        }
    }
}
