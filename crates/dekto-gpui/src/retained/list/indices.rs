//! Row index maintenance: rebuilding a list's `RowIndex` from its children,
//! measurement invalidation, and the index accessors tests and benchmarks read.

#[cfg(feature = "test-support")]
use super::admission::ROW_COMPUTATIONS_PER_FRAME;
use super::geometry::ModeRows;
use super::restore::PresentedRows;
#[cfg(any(test, feature = "test-support"))]
use super::windowed_measured::windowed_candidates;
use super::{RowIndex, bound_row, list_config, list_mode, row_u32};
#[cfg(any(test, feature = "test-support"))]
use super::{list_row_of, main_axis};
use crate::retained::list_index::ExtentMode;
use crate::retained::list_logical::LogicalRow;
use crate::retained::{Renderer, live, props};
use dekto_core::{NodeId, NodeRef, NodeSet, Tree};

impl Renderer {
    /// Indexes every list in `root`'s subtree, and none under another root: those belong
    /// to the renderer of the window that draws them (mw-6a). O(subtree).
    pub(in crate::retained) fn initialize_list_indices(&mut self, tree: &Tree, root: NodeId) {
        let mut stack = vec![live(tree, root)];
        while let Some(node) = stack.pop() {
            if props(node).is_some_and(|props| props.list.is_some()) {
                self.lists.declared.insert(node.id());
                self.rebuild_list_index(node, false);
                self.update_windowed(tree, node, &[]);
            }
            stack.extend(node.children());
        }
    }

    pub(super) fn rebuild_list_index(&mut self, node: NodeRef<'_>, configuration_changed: bool) {
        self.counters.list_rebuilds += 1;
        let mut sticky = self
            .list_indices
            .find_mut(node.id())
            .and_then(|index| index.sticky.take());
        if sticky.is_none()
            && let Some(restore) = self.lists.restores.get_mut(&node.id())
            && let PresentedRows::Snapshot(old) = &mut restore.old
        {
            sticky = old.sticky.take();
        }
        let previous = self.list_indices.find(node.id()).or_else(|| {
            self.lists
                .restores
                .get(&node.id())
                .and_then(|restore| match &restore.old {
                    PresentedRows::Snapshot(index) => Some(index.as_ref()),
                    PresentedRows::Edited(_) => None,
                })
        });
        let mode = list_mode(node);
        // Structural edits preserve native sizing; explicit config patches select
        // the declared mode. This also keeps the legacy headless selector useful.
        let mode = if configuration_changed {
            mode
        } else {
            previous.map_or(mode, |index| index.mode)
        };
        let axis = list_config(node).axis;
        let compatible = self
            .lists
            .restores
            .get(&node.id())
            .is_none_or(|restore| restore.presented.configuration.axis == axis);
        let retained = previous.filter(|index| {
            compatible
                && matches!(mode, ExtentMode::Estimated(_))
                && matches!(index.mode, ExtentMode::Estimated(_))
        });
        // One lookup per rebuild, not per row: the list's windowed state is fixed
        // while its children are read.
        let windowed = self.lists.windowed.get(&node.id());
        let mut index = RowIndex::rebuild(
            node.children().enumerate().map(|(position, child)| {
                self.counters.child_reads += 1;
                let visible = !props(child).is_some_and(|props| props.hidden);
                let logical = windowed.map_or_else(
                    || LogicalRow(row_u32(position)),
                    |state| bound_row(state, child.id()),
                );
                if let Some(sticky) = &mut sticky {
                    sticky.index.set_collapsed(logical, !visible);
                }
                (child.id(), visible)
            }),
            mode,
            retained,
        );
        if matches!(mode, ExtentMode::Estimated(_)) {
            self.lists.estimated.insert(node.id());
        } else {
            self.lists.estimated.remove(&node.id());
        }
        // Only a measured list whose rows are all mounted is asked what it showed. A fixed one
        // that seemed to show nothing would not keep its place.
        if !matches!(mode, ExtentMode::Estimated(_)) || list_config(node).windowed {
            self.lists.showing.remove(&node.id());
        }
        index.sticky = sticky;
        let metadata = &list_config(node).row_metadata;
        let mut sticky = index.sticky.take();
        let rows = ModeRows::of(&index, windowed);
        crate::retained::list_sticky::StickyState::synchronize_visibility(
            &mut sticky,
            metadata,
            |row| rows.metadata_visible(row),
        );
        index.sticky = sticky;
        self.list_indices.insert(node.id(), index);
    }

    /// Follows only changed ancestry, including nodes without realized slots. `resized` are the
    /// panes that a command gave a size: a split follows that by itself only while it has
    /// derived state, which a row out of the window or of no extent does not give it.
    pub(in crate::retained) fn invalidate_measurements(
        &mut self,
        tree: &Tree,
        changes: &[(&dekto_core::NodeChange, NodeRef<'_>)],
        resized: &[dekto_core::PaneCommand],
    ) {
        if self.lists.estimated.is_empty() {
            return;
        }
        let mut visited = NodeSet::default();
        for &(change, node) in changes {
            // Core classifies the net change of the style and of every overlay, active
            // or not, so paint-only edits keep off-window measurements without a
            // remembered copy of each measured node's style. Overlays becoming active
            // or inactive are native interaction changes, invalidated by `restyle_state`.
            let children_changed = change.children && !self.lists.contains(node.id());
            let hidden_changed = change.hidden
                && !node
                    .parent()
                    .is_some_and(|parent| self.lists.contains(parent.id()));
            if change.text
                || children_changed
                || hidden_changed
                || change.input
                || change.image
                || change.layout_style
                // A View lays its children out another way, or gets its size without them,
                // once it is a list, a scroller, a split or a table and once it is none.
                || change.list
                || change.scroll
                || change.split()
            {
                self.invalidate_row_ancestry(node, &mut visited);
            }
        }
        for pane in resized.iter().filter_map(|command| tree.get(command.id)) {
            self.invalidate_row_ancestry(pane, &mut visited);
        }
    }

    /// Invalidates the nearest owning island and stops at nested list boundaries.
    pub(in crate::retained) fn invalidate_row_ancestry(
        &mut self,
        mut node: NodeRef<'_>,
        visited: &mut NodeSet,
    ) {
        if self.lists.estimated.is_empty() {
            return;
        }
        while visited.insert(node.id()) {
            #[cfg(any(test, feature = "test-support"))]
            {
                self.lists.measurement_work.measurement_ancestors += 1;
            }
            let Some(parent) = node.parent() else { break };
            if let Some(index) = self.list_indices.find_mut(parent.id()) {
                if matches!(index.mode, ExtentMode::Estimated(_)) {
                    index.invalidate(node.id());
                }
                // A nested list owns a fixed viewport; its rows cannot resize the outer row.
                break;
            }
            node = parent;
        }
    }

    /// Makes the estimated rows that own a resized Image stale, so the next window
    /// layout re-measures them under the shared budget. Costs the queued Images' depth.
    pub(in crate::retained) fn invalidate_resized_images(&mut self, tree: &Tree) {
        if self.lists.measurement.resized_images.is_empty() {
            return;
        }
        let mut visited = NodeSet::default();
        for id in std::mem::take(&mut self.lists.measurement.resized_images) {
            // A commit removes destroyed Images from the queue, so each one is live.
            self.invalidate_row_ancestry(live(tree, id), &mut visited);
        }
    }

    /// Whether some estimated list holds `target`, so that its row can be pending.
    pub(in crate::retained) fn in_estimated_list(&self, tree: &Tree, target: NodeId) -> bool {
        !self.lists.estimated.is_empty()
            && std::iter::successors(live(tree, target).parent(), |node| node.parent())
                .any(|node| self.lists.estimated.contains(&node.id()))
    }

    /// Frame budget usage and cumulative thread-local query work, without tree walks.
    #[cfg(feature = "test-support")]
    pub(crate) fn sticky_benchmark_work(&self) -> crate::headless::StickyWork {
        let counts = crate::retained::list_sticky::SelectionWork::counts();
        crate::headless::StickyWork {
            selections: counts.selections,
            max_comparisons: counts.max_comparisons,
            prefix_walks: RowIndex::prefix_walks(),
            logical_prefix_queries: crate::retained::list_logical::prefix_queries(),
            computations: ROW_COMPUTATIONS_PER_FRAME - self.lists.row_work.remaining,
            admitted: self
                .lists
                .row_work
                .admitted
                .values()
                .map(NodeSet::len)
                .max()
                .unwrap_or(0),
        }
    }

    /// Selects native estimated mode for headless tests and benchmarks until the
    /// protocol exposes it.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn estimate_list(&mut self, id: NodeId, estimate: f64) {
        self.list_indices.get_mut(id).estimate(estimate);
        self.lists.estimated.insert(id);
        self.lists.presented.remove(&id);
        self.lists.restores.remove(&id);
    }

    /// Whether `id` is a list with a row index, which `estimate_list` requires.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn has_list_index(&self, id: NodeId) -> bool {
        self.list_indices.contains_key(&id)
    }

    /// Bytes windowed list `id` remembers for measured extents and collapsed rows, as
    /// charged against its cap; `None` when `id` has no windowed state. O(1).
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn remembered_bytes(&self, id: NodeId) -> Option<usize> {
        Some(self.lists.windowed.get(&id)?.rows.remembered_bytes())
    }

    /// Window state of list `id` after the latest frame; `None` when `id` has no
    /// realized list state. Counting measured rows costs O(rows); test support only.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn measurement_window(
        &self,
        tree: &Tree,
        id: NodeId,
    ) -> Option<crate::headless::ListWindow> {
        let slot = self.nodes.slot(id)?;
        let index = self.list_indices.find(id)?;
        let estimated = matches!(index.mode, ExtentMode::Estimated(_));
        let candidates = if estimated {
            let geometry = self.list_geometry(tree, slot, self.scale.unwrap_or(1.0));
            let offset = main_axis(self.list_offset(id), geometry.axis);
            match self.lists.windowed.get(&id) {
                Some(state) => windowed_candidates(
                    state,
                    index,
                    geometry,
                    offset,
                    list_row_of(tree, id, self.focus.reveal),
                    self.keeps_end(id),
                    self.lists.row_work.sticky_phase,
                )
                .len(),
                None => self.measured_candidates(tree, id, geometry, offset).len(),
            }
        } else {
            0
        };
        Some(crate::headless::ListWindow {
            estimated,
            measured: index
                .identities()
                .filter(|&row| index.measured(row))
                .count(),
            realized: self.nodes.get(slot).children.len(),
            candidates,
            computations: self.lists.measurement_work.list_measurements,
        })
    }
}
