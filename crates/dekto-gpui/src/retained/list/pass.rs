//! The layout pass over every shown list, and the layout of one row island.

use super::emptied::Showing;
use super::geometry::ListGeometry;
use super::restore::Presented;
use super::windowed::HeldPlace;
use super::{
    along, core_invariant, list_row_of, list_scroll_mut, list_shape, main_axis, row_props,
};
use crate::retained::layout::{self, TextLeaf};
use crate::retained::list_anchor::{self as anchor, Configuration, Mode};
use crate::retained::list_index::ExtentMode;
use crate::retained::nodes::Slot;
use crate::retained::{Renderer, live, props};
use dekto_core::{NodeMap, NodeSet, Tree};
use gpui::Window;

impl Renderer {
    /// Clamps every shown list's offset, applies a pending focus reveal by index
    /// arithmetic, and realizes and lays out exactly its window; hidden or detached
    /// lists release theirs. Lists inside newly realized rows are laid out in the same
    /// call. Work follows the realized windows, not the row counts.
    pub(in crate::retained) fn layout_lists(&mut self, tree: &Tree, scale: f32, window: &Window) {
        let lists = self
            .scrollers
            .iter()
            .copied()
            .filter(|&slot| self.is_list(slot))
            .collect();
        self.layout_list_set(tree, lists, scale, window);
    }

    /// Lays out `lists` as `layout_lists` does, plus any list realized inside their rows.
    #[expect(clippy::indexing_slicing, reason = "bounded by length and peer count")]
    pub(in crate::retained) fn layout_list_set(
        &mut self,
        tree: &Tree,
        mut lists: Vec<Slot>,
        scale: f32,
        window: &Window,
    ) {
        let initial: Vec<_> = lists.iter().map(|&slot| self.nodes.ticket(slot)).collect();
        self.lists.placements.begin_pass();
        self.lists.row_work.sticky_phase = self.lists.estimated.iter().any(|id| {
            props(live(tree, *id))
                .and_then(|props| props.list.as_deref())
                .is_some_and(|config| !config.row_metadata.is_empty())
        });
        let phases = if self.lists.estimated.is_empty() {
            1
        } else if self.lists.row_work.sticky_phase {
            5
        } else {
            4
        };
        let mut fixed_sizes = NodeMap::default();
        let mut phase = 0;
        while phase < phases {
            self.lists.row_phase = phase;
            lists = initial
                .iter()
                .filter_map(|&ticket| self.nodes.redeem(ticket))
                .collect();
            let mut visited = NodeSet::default();
            while !lists.is_empty() {
                // Outer lists must realize and lay out rows before nested viewports are known.
                lists.sort_by_cached_key(|&slot| {
                    let identity = self.nodes.get(slot).id;
                    let depth =
                        std::iter::successors(Some(live(tree, self.nodes.get(slot).id)), |node| {
                            node.parent()
                        })
                        .count();
                    (depth, identity)
                });
                if phase >= 2 {
                    // Discovery already ran outer-first; rotate all known viewports now,
                    // including nested ones, so depth cannot starve visible row work.
                    lists.sort_by_key(|&slot| self.nodes.get(slot).id);
                    let rotation = self.lists.measurement.rotation(lists.len());
                    lists.rotate_left(rotation);
                }
                // Rotate peers at each depth without allowing children ahead of discovery.
                let mut start = 0;
                while phase < 2 && !self.lists.estimated.is_empty() && start < lists.len() {
                    let depth = self.list_depth(tree, lists[start]);
                    let end = start
                        + lists[start..]
                            .iter()
                            .take_while(|&&slot| self.list_depth(tree, slot) == depth)
                            .count();
                    let peers = &mut lists[start..end];
                    let rotation = self.lists.measurement.rotation(peers.len());
                    peers.rotate_left(rotation);
                    start = end;
                }
                let tickets: Vec<_> = lists
                    .drain(..)
                    .map(|slot| self.nodes.ticket(slot))
                    .collect();
                for ticket in tickets {
                    // An outer list laid out earlier in this pass may have released it.
                    let Some(slot) = self.nodes.redeem(ticket) else {
                        continue;
                    };
                    if !visited.insert(self.nodes.get(slot).id) {
                        continue;
                    }
                    if self.shown(tree, self.nodes.get(slot).id) {
                        let id = self.nodes.get(slot).id;
                        // One phase is enough for a fixed list, unless a measured list
                        // resized the row it is in after that.
                        let layout::Placement { width, height, .. } = self.placement(slot);
                        let size = [width, height].map(f32::to_bits);
                        if self.lists.estimated.contains(&id)
                            || fixed_sizes.insert(id, size) != Some(size)
                        {
                            self.layout_list(tree, slot, scale, window);
                        }
                    } else {
                        // Explicit overscan must not realize rows of a hidden or detached list.
                        for row in std::mem::take(&mut self.nodes.get_mut(slot).children) {
                            self.release_row(tree, row);
                        }
                    }
                }
                // Only rows realized above can hold lists not yet laid out in this call.
                lists = self
                    .scrollers
                    .iter()
                    .copied()
                    .filter(|&slot| {
                        self.is_list(slot) && !visited.contains(&self.nodes.get(slot).id)
                    })
                    .collect();
            }
            phase += 1;
            if phase == phases && self.takes_another_turn() {
                phase = 1;
            }
        }
        self.spend_settled_places(tree);
        // Entries stay readable until the next pass clears them.
        self.lists.placements.in_pass = false;
    }

    fn list_depth(&self, tree: &Tree, slot: Slot) -> usize {
        std::iter::successors(Some(live(tree, self.nodes.get(slot).id)), |node| {
            node.parent()
        })
        .count()
    }

    /// Clamps list `slot`'s offset, applies a pending reveal into it, then releases
    /// the rows that left its window and realizes and lays out the rows inside it, in
    /// order. The list's own paint-order cache is invalidated, since its child list
    /// and row positions may change.
    fn layout_list(&mut self, tree: &Tree, slot: Slot, scale: f32, window: &Window) {
        self.nodes.get_mut(slot).order = None;
        let geometry = self.list_geometry(tree, slot, scale);
        let ListGeometry {
            axis,
            viewport,
            start,
            end,
            gap,
            length,
            ..
        } = geometry;
        let id = self.nodes.get(slot).id;
        let shape = list_shape(tree, id);
        let presented = Presented {
            geometry: anchor::Geometry {
                gap,
                padding_start: f64::from(start),
                padding_end: f64::from(end),
                viewport: f64::from(viewport),
            },
            configuration: Configuration {
                axis,
                mode: match self.list_indices.get(id).mode {
                    ExtentMode::Fixed(_) => Mode::Fixed,
                    ExtentMode::Estimated(_) => Mode::Measured,
                },
            },
        };
        let mut place = None;
        if let Some(mut state) = self.lists.windowed.remove(&id) {
            let offset = main_axis(self.list_offset(id), axis);
            let restored = state.geometry.map_or(offset, |old_geometry| {
                let map = core_invariant(state.rows.splice_map(&[]));
                let position = state.place(old_geometry, offset);
                place = Some(position);
                position
                    .restore_spliced(
                        &state.rows,
                        old_geometry,
                        &state.rows,
                        presented.geometry,
                        &map,
                        shape,
                    )
                    .offset
            });
            state.held = None;
            self.place_windowed_offset(id, axis, &state.rows, presented.geometry, restored);
            state.geometry = Some(presented.geometry);
            self.lists.windowed.insert(id, state);
        }
        // Restore before clamping, so the old maximum never limits the anchored offset.
        let current = main_axis(self.list_offset(id), axis);
        let restore = self.lists.restores.remove(&id);
        let anchored = restore
            .as_ref()
            .and_then(|restore| self.restored_offset(id, restore, presented, current, shape));
        let scroll = list_scroll_mut(&mut self.nodes, slot);
        let max = (length - f64::from(viewport)).max(0.0);
        scroll.clamp_logical(along(axis, max));
        if let Some(anchored) = anchored {
            scroll.place_logical(along(axis, anchored));
            // A commit re-establishes this list's keyed anchor, which supersedes a
            // completed reveal's hold: holding a row the commit moved, possibly out of
            // view, would let later corrections slide the visible rows instead.
            if list_row_of(tree, id, self.focus.revealed).is_some() {
                self.focus.revealed = None;
            }
        }
        let anchored_at = main_axis(self.list_offset(id), axis);
        self.pull_list(id);
        self.lists.presented.insert(id, presented);
        if !self.lists.scrolls.is_empty() || !self.focus.scroll_holds.is_empty() {
            self.apply_list_scroll(tree, slot, geometry);
        }
        self.reveal_list_row(tree, slot, geometry);
        // Until the list has its size, its place is kept as it was, unless something else
        // has decided where it goes.
        let keeps = (anchored.is_some() || place.is_some())
            && main_axis(self.list_offset(id), axis).to_bits() == anchored_at.to_bits()
            && !self.focus.scroll_holds.contains_key(&id)
            && !self.list_size_settled(tree, id);
        let blank = self
            .lists
            .windowed
            .get(&id)
            .is_some_and(|state| state.showing == Showing::Nothing);
        self.layout_list_rows(tree, slot, geometry, scale, window);
        if !keeps {
            return;
        }
        let placed = main_axis(self.list_offset(id), axis);
        if let Some(state) = self.lists.windowed.get_mut(&id) {
            // One that shows nothing has none, and may just have gone back to its edge.
            let place = place.filter(|_| !blank);
            state.held = place.map(|position| HeldPlace { position, placed });
        } else if let Some(restore) = restore {
            self.lists.restores.insert(id, restore.kept_at(placed));
        }
    }

    /// Realizes and lays out the rows of list `slot` at the offset it has now.
    fn layout_list_rows(
        &mut self,
        tree: &Tree,
        slot: Slot,
        geometry: ListGeometry,
        scale: f32,
        window: &Window,
    ) {
        let id = self.nodes.get(slot).id;
        if geometry.estimated {
            self.update_sticky(
                tree,
                id,
                geometry,
                main_axis(self.list_offset(id), geometry.axis),
                scale,
            );
            if self.lists.windowed.contains_key(&id) {
                self.layout_windowed_measured(tree, slot, geometry, window);
            } else {
                self.layout_measured_list(tree, slot, geometry, window);
            }
            self.update_sticky(
                tree,
                id,
                geometry,
                main_axis(self.list_offset(id), geometry.axis),
                scale,
            );
            self.refresh_measured_sticky(id);
            return;
        }

        self.layout_fixed_list(tree, slot, geometry, scale, window);
    }

    /// Lays out `row` at origin zero with the declared extent and list cross size.
    /// `position` is its viewport-relative main-axis placement in device pixels. The row's
    /// island is recomputed only when Taffy has it dirty, and only then are the paint
    /// order caches inside it invalidated.
    pub(super) fn layout_row(
        &mut self,
        tree: &Tree,
        row: Slot,
        operation: RowLayout,
        geometry: ListGeometry,
        window: &Window,
    ) -> Option<f64> {
        self.invalidate_placements(|renderer| renderer.row_list(row));
        self.counters.list_rows += 1;
        let scale = window.scale_factor();
        let id = self.nodes.get(row).id;
        let row_state = self.nodes.get(row);
        let row_props = row_props(tree, id);
        let effective = crate::retained::field_frame::effective(
            live(tree, id),
            row_props,
            self.activity(id, row_props),
        );
        let mut row_style = layout::container_style(
            &effective,
            layout::Flow::of(row_state, crate::retained::scroll_axes(row_props)),
            row_state.growth,
            scale,
        );
        let horizontal = geometry.horizontal;
        let position = match operation {
            RowLayout::Place(position) => position,
            RowLayout::Measure => 0.0,
        };
        let local = geometry.row_placement(&effective, position, scale);
        // Outline lists are vertical, so the row's width is its cross size.
        if let Some(outline) = row_props.outline_row {
            let gutter = layout::device(crate::retained::outline::gutter(outline), scale);
            layout::outline_gutter_style(&mut row_style, gutter, local.width);
        }
        if let Some(split) = row_props.split {
            layout::split_container_style(&mut row_style, split, scale);
        }
        if matches!(operation, RowLayout::Measure) {
            let cross = if horizontal {
                local.height
            } else {
                local.width
            };
            constrain_intrinsic_cross(&mut row_style, cross, horizontal);
            self.layout.set_style(self.nodes.get(row).layout, row_style);
            return Some(self.compute_row(
                tree,
                row,
                Island::Intrinsic { cross, horizontal },
                window,
            ));
        }
        let layout::Placement { width, height, .. } = local;
        row_style.size = taffy::Size {
            width: taffy::Dimension::length(width),
            height: taffy::Dimension::length(height),
        };
        row_style.min_size = taffy::Size {
            width: taffy::LengthPercentageAuto::length(width),
            height: taffy::LengthPercentageAuto::length(height),
        };
        row_style.max_size = row_style.min_size;
        row_style.margin = taffy::Rect::zero();
        // Placement is independent of the island's style so wheel input preserves
        // Taffy's cached layout even at large logical prefixes.
        row_style.position = taffy::Position::Relative;
        row_style.inset = taffy::Rect::auto();
        self.place_row(tree, row, row_style, local, geometry.estimated, window);
        None
    }

    fn place_row(
        &mut self,
        tree: &Tree,
        row: Slot,
        row_style: taffy::Style,
        local: layout::Placement,
        estimated: bool,
        window: &Window,
    ) {
        let node = self.nodes.get(row).layout;
        // An accepted intrinsic compute already produced the descendants' geometry.
        // Preserve it instead of doing a second definite-size layout in this pass.
        if estimated && !self.layout.dirty(node) && {
            let size = self.layout.placement(node);
            size.width.to_bits() == local.width.to_bits()
                && size.height.to_bits() == local.height.to_bits()
        } {
            self.layout.force_row_bounds(node, local);
            return;
        }
        self.layout.set_style(node, row_style);
        // The row's style fixes its available size, so a clean root's cached layout is
        // already the result: a new style, child list or text measure dirties it.
        if self.layout.dirty(node) {
            let island = Island::Definite {
                width: local.width,
                height: local.height,
                measured: estimated,
            };
            self.compute_row(tree, row, island, window);
        }
        self.layout.force_row_bounds(node, local);
    }

    /// Computes the island of `row`, whose style is set, and returns its intrinsic extent in
    /// points, or zero for a definite one. A row with splits is computed again for each tier
    /// its splits go on to, as `split::rows` describes.
    fn compute_row(&mut self, tree: &Tree, row: Slot, island: Island, window: &Window) -> f64 {
        let node = self.nodes.get(row).layout;
        let scale = window.scale_factor();
        let splits = self.start_row_layout(tree, row);
        if !splits.is_empty() {
            self.size_splits_in_row(tree, &splits, scale);
        }
        let mut passes = 0;
        loop {
            self.counters.layout_writes += 1;
            let measure = |TextLeaf(owner), known, available| {
                self.nodes.get_mut(owner).measure(
                    known,
                    available,
                    scale,
                    window.text_system(),
                    &mut self.counters,
                )
            };
            let (extent, measured) = match island {
                Island::Definite {
                    width,
                    height,
                    measured,
                } => {
                    self.layout.compute_island(node, width, height, measure);
                    (0.0, measured)
                }
                Island::Intrinsic { cross, horizontal } => {
                    let extent = self
                        .layout
                        .compute_intrinsic_island(node, cross, horizontal, scale, measure);
                    (extent, true)
                }
            };
            if splits.is_empty()
                || !self.promote_splits_in_row(tree, &splits, passes, measured, scale)
            {
                return extent;
            }
            passes += 1;
        }
    }

    /// Records that the island of `row` is laid out, and drops the paint-order caches of
    /// the row and its realized descendants. They are keyed by the outer layout generation,
    /// which an island recompute leaves alone. Nested lists are islands of their own and
    /// invalidate their rows themselves. Returns the shown splits the walk passes.
    fn start_row_layout(&mut self, tree: &Tree, row: Slot) -> Vec<Slot> {
        self.layout.row_laid_out();
        let may_split = self.rows_may_split();
        let mut splits = Vec::new();
        let mut stack = vec![row];
        while let Some(slot) = stack.pop() {
            let state = self.nodes.get_mut(slot);
            state.order = None;
            let id = state.id;
            if may_split && self.splits.containers.contains(&slot) && self.shown(tree, id) {
                splits.push(slot);
            }
            if !self.is_list(slot) {
                stack.extend_from_slice(&self.nodes.get(slot).children);
            }
        }
        splits
    }
}

/// How the island of a row is computed, in device pixels.
#[derive(Clone, Copy)]
enum Island {
    /// At the size its list gives it. `measured` says whether that is a measured list.
    Definite {
        width: f32,
        height: f32,
        measured: bool,
    },
    /// At the cross size of its list, as long as its content.
    Intrinsic { cross: f32, horizontal: bool },
}

#[derive(Clone, Copy)]
pub(super) enum RowLayout {
    Place(f32),
    Measure,
}

// Cross stretch matches fixed islands; authored main constraints and percentages
// remain intact because the estimate must never become a layout constraint.
fn constrain_intrinsic_cross(style: &mut taffy::Style, cross: f32, horizontal: bool) {
    if horizontal {
        style.size.height = taffy::Dimension::length(cross);
        style.min_size.height = taffy::LengthPercentageAuto::length(cross);
        style.max_size.height = style.min_size.height;
    } else {
        style.size.width = taffy::Dimension::length(cross);
        style.min_size.width = taffy::LengthPercentageAuto::length(cross);
        style.max_size.width = style.min_size.width;
    }
    style.margin = taffy::Rect::zero();
    style.position = taffy::Position::Relative;
    style.inset = taffy::Rect::auto();
}
