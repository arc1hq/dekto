//! Row work admission and the per-pass placement memo: the surface-wide computation
//! budget, per-list admission sets and the inputs that let a placement be skipped.

use super::geometry::{GEOMETRY_BITS, ListGeometry, list_cross};
use super::{RowIndex, list_row_of};
use crate::retained::list_index::WindowKey;
use crate::retained::nodes::Slot;
use crate::retained::{Renderer, live, props};
use dekto_core::{NodeId, NodeMap, NodeSet, Tree};

/// Row island computations shared by every estimated list in one surface frame.
pub(super) const ROW_COMPUTATIONS_PER_FRAME: usize = 32;

/// Candidate rows one estimated list may visit, and ready islands it may retain, per
/// frame; skipped spans become placeholders.
pub(super) const MAX_ADMITTED_ROWS: usize = 512;

/// Surface-wide tokens and per-list admission survive focus and rehover retries.
pub(in crate::retained) struct RowWorkBudget {
    pub(super) remaining: usize,
    pub(super) sticky_phase: bool,
    pub(super) admitted: NodeMap<NodeSet>,
    #[cfg(test)]
    pub(super) computations: Vec<NodeId>,
    #[cfg(test)]
    pub(super) candidate_orders: std::cell::Cell<CandidateOrderWork>,
}

impl Default for RowWorkBudget {
    fn default() -> Self {
        Self {
            remaining: ROW_COMPUTATIONS_PER_FRAME,
            sticky_phase: false,
            admitted: NodeMap::default(),
            #[cfg(test)]
            computations: Vec::new(),
            #[cfg(test)]
            candidate_orders: std::cell::Cell::default(),
        }
    }
}

impl RowWorkBudget {
    /// Starts a new surface frame: full tokens and empty admission, as `default`
    /// gives, but keeping the admission sets' storage. A list that admitted nothing
    /// in the ending frame drops its set, so destroyed lists hold no memory.
    pub(in crate::retained) fn reset(&mut self) {
        self.remaining = ROW_COMPUTATIONS_PER_FRAME;
        self.admitted.retain(|_, rows| {
            let used = !rows.is_empty();
            rows.clear();
            used
        });
        #[cfg(test)]
        {
            self.computations.clear();
            self.candidate_orders.take();
        }
    }

    pub(super) fn admit(&mut self, list: NodeId, row: NodeId) -> bool {
        let admitted = self.admitted.entry(list).or_default();
        if admitted.contains(&row) {
            return true;
        }
        admitted.len() < MAX_ADMITTED_ROWS && admitted.insert(row)
    }

    pub(super) fn final_phase(&self) -> u8 {
        if self.sticky_phase { 4 } else { 3 }
    }

    /// Takes one of the frame's row computations, if one is left.
    pub(in crate::retained) fn take(&mut self) -> bool {
        if self.remaining == 0 {
            return false;
        }
        self.remaining -= 1;
        true
    }
}

/// Lets a later phase of one `layout_list_set` pass skip re-placing an estimated
/// window when nothing the placement reads or writes changed since that list's
/// previous placement in the pass, so a quiet frame places each window once
/// instead of once per phase.
///
/// Invalidation: an entry is reused only while (1) it is still present: the rules
/// below drop it whenever the slots, Taffy dirtiness, forced row bounds or
/// remembered extents it read may have changed; (2) the index `revision` is
/// unchanged, so visibility, extents and measurement validity are; (3) the window
/// key and list geometry bits are equal; and (4) admission is not full, since full
/// admission changes the candidate order. Entries live for one pass. The final phase
/// also releases rows and requests continuations, so it skips only after a placement
/// that kept no stale row and found every admitted row ready.
///
/// A placement of list L reads only L's own rows (their slots, dirtiness and forced
/// bounds), L's children and admission, and, when windowed, L's remembered extents.
/// The tree is immutable during a pass and `convert_styles` runs before it, so inside
/// a pass these change only through the events below, each of which drops exactly the
/// entries that can read what it changed:
///
/// - Realizing, laying out or releasing a row of L, and executing L's placement
///   (which forces its rows' bounds), change derived state of L's rows only: a
///   realization stops at nested lists and every row is its own Taffy root, so no
///   other list's row is created, dirtied or cleaned. They drop L's entry, and the
///   entry of every list enclosing L, because L's rows are derived descendants of an
///   enclosing list's row; that keeps the enclosing placement from trusting a row
///   whose subtree just changed.
/// - Releasing a row also retires every list nested inside it together with that
///   list's rows, so it drops the entry of each list it retires as well.
/// - Surface-cap eviction from list L changes only L's remembered extents, which no
///   other placement reads, so it drops L's entry alone.
///
/// Placing two sibling lists therefore leaves each other's entries in place. Outside
/// a pass, row work drops every entry instead: commit-time releases may run while a
/// moved row's former parent is already retired, so no parent chain is read there.
#[derive(Default)]
pub(in crate::retained) struct PlacementMemo {
    pub(super) placed: NodeMap<Placed>,
    /// A `layout_list_set` pass is running.
    pub(super) in_pass: bool,
    /// Nearest enclosing list of each list that row work touched in this pass. The
    /// tree is immutable during a pass, so a list's enclosing list is too.
    pub(super) enclosing: NodeMap<Option<NodeId>>,
    /// Placements skipped (and verified as no-ops) so far.
    #[cfg(test)]
    pub(super) skipped: usize,
    #[cfg(test)]
    pub(super) sticky_skipped: usize,
    #[cfg(test)]
    pub(super) measurement_skipped: usize,
    #[cfg(test)]
    pub(super) fast_admissions: usize,
    #[cfg(test)]
    pub(super) reused_admissions: usize,
}

impl PlacementMemo {
    /// Starts a pass: no list has been placed in it yet.
    pub(super) fn begin_pass(&mut self) {
        self.placed.clear();
        self.enclosing.clear();
        self.in_pass = true;
    }
}

/// Inputs of one executed placement; see `PlacementMemo`.
#[derive(Clone, Copy, PartialEq)]
pub(super) struct PlacementInputs {
    revision: u64,
    key: WindowKey,
    geometry: [u64; GEOMETRY_BITS],
}

#[derive(Clone, Copy)]
pub(super) struct Placed {
    pub(super) inputs: PlacementInputs,
    /// The placement kept no row outside the ready set and every admitted candidate
    /// was ready, so a final-phase placement would release nothing and request no
    /// continuation.
    pub(super) settled: bool,
}

impl Renderer {
    /// Everything a placement of list `id` at `offset` reads besides admission, or
    /// nothing when admission is full and so no placement may be skipped.
    pub(super) fn placement_inputs(
        &self,
        tree: &Tree,
        id: NodeId,
        geometry: ListGeometry,
        offset: f64,
    ) -> Option<PlacementInputs> {
        if self
            .lists
            .row_work
            .admitted
            .get(&id)
            .is_some_and(|rows| rows.len() == MAX_ADMITTED_ROWS)
        {
            return None;
        }
        let index = self.list_indices.get(id);
        Some(PlacementInputs {
            revision: index.revision(),
            key: window_key(
                self.lists.row_work.sticky_phase,
                tree,
                id,
                geometry,
                offset,
                self.focus.reveal,
                self.keeps_end(id),
                self.list_indices
                    .find(id)
                    .and_then(RowIndex::sticky_placement),
            ),
            geometry: geometry.bits(),
        })
    }

    /// Drops the memo entries of `list` and of every list enclosing it, after row work
    /// under `list` (see `PlacementMemo`); outside a pass `list` is not evaluated and
    /// every entry is dropped. O(1) per list on the enclosing chain; the chain itself
    /// is walked once per list per pass.
    pub(super) fn invalidate_placements(&mut self, list: impl FnOnce(&Self) -> Slot) {
        if self.lists.placements.placed.is_empty() {
            return;
        }
        if !self.lists.placements.in_pass {
            self.lists.placements.placed.clear();
            return;
        }
        let mut current = self.nodes.get(list(self)).id;
        loop {
            self.lists.placements.placed.remove(&current);
            // A lone list's own row work ends here, at one map operation.
            if self.lists.placements.placed.is_empty() {
                return;
            }
            let enclosing = if let Some(&enclosing) = self.lists.placements.enclosing.get(&current)
            {
                enclosing
            } else {
                let enclosing = self.enclosing_list(current);
                self.lists.placements.enclosing.insert(current, enclosing);
                enclosing
            };
            match enclosing {
                Some(next) => current = next,
                None => return,
            }
        }
    }

    /// The list a realized row `row` was realized under.
    pub(super) fn row_list(&self, row: Slot) -> Slot {
        self.nodes
            .get(row)
            .parent
            .unwrap_or_else(|| unreachable!("inside a pass a row's parent is its list"))
    }

    /// The nearest list above list `id` on its layout-parent chain.
    fn enclosing_list(&self, id: NodeId) -> Option<NodeId> {
        let slot = self
            .nodes
            .slot(id)
            .unwrap_or_else(|| unreachable!("row work happens under a realized list"));
        std::iter::successors(self.nodes.get(slot).parent, |&slot| {
            self.nodes.get(slot).parent
        })
        .find(|&slot| self.is_list(slot))
        .map(|slot| self.nodes.get(slot).id)
    }
}

/// The inputs outside the index of list `id`'s candidate order at `offset`, with
/// `reveal` the pending focus reveal target.
#[expect(clippy::too_many_arguments, reason = "each is one input of the key")]
pub(super) fn window_key(
    sticky_phase: bool,
    tree: &Tree,
    id: NodeId,
    geometry: ListGeometry,
    offset: f64,
    reveal: Option<NodeId>,
    keeps_end: bool,
    sticky: Option<crate::retained::list_sticky::StickyPlacement>,
) -> WindowKey {
    WindowKey {
        sticky_phase,
        offset: offset.to_bits(),
        gap: geometry.gap.to_bits(),
        padding_start: geometry.start.to_bits(),
        viewport: geometry.viewport.to_bits(),
        overscan: geometry.overscan.to_bits(),
        measurable: list_cross(geometry) > 0.0,
        focus_row: list_row_of(tree, id, reveal),
        keeps_end,
        sticky_marker: sticky.map(|placement| {
            (
                placement.row,
                if geometry.horizontal {
                    placement.occupied.width
                } else {
                    placement.occupied.height
                }
                .to_bits(),
            )
        }),
        metadata_identity: props(live(tree, id))
            .and_then(|props| props.list.as_deref())
            .map_or(0, |config| config.row_metadata.entries().as_ptr() as usize),
    }
}

/// Index work of this frame's candidate orders, for complexity tests.
#[cfg(test)]
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct CandidateOrderWork {
    /// Orders computed.
    pub(crate) orders: usize,
    /// Orders of a list whose admission was full.
    pub(crate) full: usize,
    /// Rows each order considered, summed: the admitted rows of a full admission,
    /// otherwise the rows it returned.
    pub(crate) rows: usize,
    /// Index prefix walks those orders made, the reference check excluded.
    pub(crate) prefix_walks: usize,
}
