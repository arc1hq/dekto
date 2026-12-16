//! Splits in list rows, the split that is a row included.
//!
//! A list lays its rows out after the rest of the window, each as a layout of its own, so
//! the passes of `layout_splits` run before such a split has its size. Its row's layout
//! resolves it instead: `size_splits_in_row` gives the panes their sizes before the row is
//! computed, and `promote_splits_in_row` says whether another tier takes the difference in the
//! room that gave them, which has the row computed again. The row is therefore right in the frame that draws it, and a measured row
//! is as long as its split came out. What the tree keeps and what JS hears follow at the end
//! of the layout, in `settle_splits_in_rows`.
//!
//! Laying a row out computes it at most 1 + `MAX_SPLIT_PASSES` times, and each compute of a
//! measured row takes one of the frame's row computations. A split that needs more goes on
//! in the next frame from the tier it reached.
use super::{MAX_SPLIT_PASSES, SplitLayout, Viewport};
use crate::retained::{Renderer, live, nodes::Slot};
use dekto_core::{NodeSet, Tree};
use gpui::{Bounds, Pixels, Window};

impl Renderer {
    /// Whether derived node `slot` is a list row or in one. O(depth), free without lists.
    pub(super) fn in_row(&self, slot: Slot) -> bool {
        !self.lists.is_empty()
            && std::iter::successors(Some(slot), |&slot| self.nodes.get(slot).parent)
                .any(|slot| self.is_row_root(slot))
    }

    /// Whether a list row may hold a split. Keeps the rows of a window whose splits are all
    /// elsewhere from being searched for them.
    pub(in crate::retained) fn rows_may_split(&self) -> bool {
        // A list that realizes a row with a split registers it before the row is laid out,
        // which is what gives it a layout.
        self.splits.in_rows || self.splits.containers.len() != self.splits.split_layouts.len()
    }

    /// Before any list is laid out: reads the split at `slot` again if its inputs changed,
    /// and has its row laid out if that or a capped resolution asks for it. `resized` starts
    /// a capped one over, as for the other splits. A measured row gives up its measurement,
    /// as its length may follow; `invalidated` holds the ancestors
    /// visited for that so far.
    pub(super) fn prepare_split_in_row(
        &mut self,
        tree: &Tree,
        slot: Slot,
        cache: &mut SplitLayout,
        resized: bool,
        invalidated: &mut NodeSet,
    ) {
        let continuing = cache.continuing;
        let relayout = if cache.dirty || (continuing && resized) {
            self.rebase_split(tree, slot, cache) || continuing
        } else {
            // A repeated layout of one frame has no more computes than the first had.
            continuing && self.splits.settled_in != Some(self.lists.measurement.frame)
        };
        if relayout {
            if continuing {
                self.layout.mark_dirty(self.nodes.get(slot).layout);
            }
            self.invalidate_row_ancestry(live(tree, self.nodes.get(slot).id), invalidated);
        }
    }

    /// Gives the panes of `splits`, every shown split of one row, the sizes the row's next
    /// compute starts from.
    pub(in crate::retained) fn size_splits_in_row(
        &mut self,
        tree: &Tree,
        splits: &[Slot],
        scale: f32,
    ) {
        self.splits.in_rows = true;
        let mut layouts = std::mem::take(&mut self.splits.split_layouts);
        for &slot in splits {
            let cache = layouts.entry(slot).or_default();
            cache.in_row = true;
            if !cache.continuing {
                self.rebase_split(tree, slot, cache);
            } else if let Some(next) = self.next_tier(slot, cache, scale) {
                self.move_to_tier(cache, next);
            }
        }
        self.splits.split_layouts = layouts;
        self.convert_styles(tree, scale);
    }

    /// After a compute of the row that holds `splits`, with `passes` computes spent beyond
    /// its first: moves each split on to the tier for the room it came out with. Returns
    /// whether the row is to be computed again; if one is needed and there is none left, for
    /// a `measured` row in the frame's row work, the splits go on in the next frame.
    pub(in crate::retained) fn promote_splits_in_row(
        &mut self,
        tree: &Tree,
        splits: &[Slot],
        passes: usize,
        measured: bool,
        scale: f32,
    ) -> bool {
        let mut layouts = std::mem::take(&mut self.splits.split_layouts);
        let mut admitted = None;
        for slot in splits {
            let Some(cache) = layouts.get_mut(slot) else {
                unreachable!("the row's splits were sized before its compute");
            };
            cache.continuing = false;
            let Some(next) = self.next_tier(*slot, cache, scale) else {
                continue;
            };
            let admitted = *admitted.get_or_insert_with(|| {
                passes < MAX_SPLIT_PASSES && (!measured || self.lists.row_work.take())
            });
            if admitted {
                self.move_to_tier(cache, next);
            } else {
                cache.continuing = true;
            }
        }
        self.splits.split_layouts = layouts;
        let again = admitted == Some(true);
        if again {
            self.convert_styles(tree, scale);
            self.counters.split_computes += 1;
        }
        again
    }

    /// Once every list is laid out: keeps the sizes of the panes in their rows, asks for the
    /// frame a capped row goes on in and posts the snapshots, as `resolve_splits` does for
    /// the other splits.
    pub(in crate::retained) fn settle_splits_in_rows(
        &mut self,
        tree: &mut Tree,
        bounds: Bounds<Pixels>,
        scale: f32,
        window: &Window,
    ) {
        self.drop_pins(tree, true);
        if !self.splits.in_rows {
            return;
        }
        // The frame that realizes a window's first split had none to prepare.
        self.splits.viewport = Some(Viewport::of(bounds, scale));
        self.splits.settled_in = Some(self.lists.measurement.frame);
        let moved = self.store_resolved_sizes(tree, scale, window, true);
        if moved && !self.tables.is_empty() {
            // The columns of a table in a row are its header's as the last frame left them.
            window.request_animation_frame();
        }
        self.observe_splits(tree, true);
    }
}
