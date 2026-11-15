//! List highlights are prepared once per list and recorded through the existing
//! out-of-line list paint hook. The per-node loop gains no branch or callee.
use super::{ClippedQuad, Context, Decoration, Scratch, Traversal, background, layout};
use crate::retained::{Renderer, list::RowGeometry, nodes::Slot, props};
use gpui::{Hsla, px};
use std::collections::HashMap;
use tansy_core::{ListRowKind, NodeId, SelectionHighlight, SelectionRange, Tree};

struct Highlight {
    placement: layout::Placement,
    color: Hsla,
}

#[derive(Default)]
struct Prepared {
    stamp: Option<Stamp>,
    boxes: Vec<Highlight>,
}

/// Outer layout generations exclude row-island recomputes; layout writes cover
/// those too. Scroll and native selection can change without a core commit.
#[derive(PartialEq)]
struct Stamp {
    tree_revision: u64,
    layout_generation: u64,
    layout_writes: u64,
    selection_revision: u64,
    rows_revision: u64,
    offset_x: u64,
    offset_y: u64,
    color: Hsla,
}

/// All viewport storage survives recordings; only newly larger windows grow it.
#[derive(Default)]
pub(in crate::retained) struct Buffers {
    highlights: HashMap<NodeId, Prepared>,
    viewport: crate::retained::list::AccessibleRowBuffers,
}

impl Buffers {
    fn clear_list(&mut self, list: NodeId) {
        if let Some(entry) = self.highlights.get_mut(&list) {
            entry.boxes.clear();
            entry.stamp = None;
        }
    }
}

#[cfg(test)]
impl Buffers {
    fn capacity(&self) -> usize {
        self.viewport.capacity()
            + self.highlights.capacity()
            + self
                .highlights
                .values()
                .map(|entry| entry.boxes.capacity())
                .sum::<usize>()
    }
}

/// One binary search starts a monotone row walk. Gaps in the row space do not
/// expand ranges; each intersecting range is advanced past at most once.
struct Cursor<'a> {
    ranges: &'a [SelectionRange],
    next: usize,
}

impl<'a> Cursor<'a> {
    fn new(ranges: &'a [SelectionRange], first: u32) -> Self {
        Self {
            ranges,
            next: ranges.partition_point(|range| range.start + range.count <= first),
        }
    }

    fn contains(&mut self, row: u32) -> bool {
        while self
            .ranges
            .get(self.next)
            .is_some_and(|range| range.start + range.count <= row)
        {
            self.next += 1;
        }
        self.ranges
            .get(self.next)
            .is_some_and(|range| range.start <= row)
    }
}

impl Renderer {
    #[inline(never)]
    pub(super) fn prepare_selection_highlights(&mut self, tree: &Tree) {
        let mut buffers = self
            .pointer_selection
            .as_mut()
            .unwrap_or_else(|| unreachable!("preparation requires a selectable list"))
            .paint
            .take()
            .unwrap_or_default();
        #[cfg(test)]
        let capacity = buffers.capacity();
        buffers
            .highlights
            .retain(|list, _| tree.list_selection(*list).is_some());
        #[cfg(test)]
        let mut preparations = 0;
        #[cfg(test)]
        let viewport_growths = buffers.viewport.growths;
        for list in self.selectable_lists() {
            let Some(config) = tree
                .get(list)
                .and_then(props)
                .and_then(|props| props.list.as_ref())
            else {
                continue;
            };
            let Some(policy) = config.selection else {
                continue;
            };
            if policy.highlight != SelectionHighlight::Native {
                buffers.clear_list(list);
                continue;
            }
            let selection = tree
                .list_selection(list)
                .unwrap_or_else(|| unreachable!("selectable list has selection"));
            if selection.ranges().is_empty() {
                buffers.clear_list(list);
                continue;
            }
            let Some(slot) = self.nodes.slot(list) else {
                continue;
            };
            let color = if self.list_emphasized(tree, list) {
                self.selection_look.colors.content_active
            } else {
                self.selection_look.colors.content_inactive
            };
            let stamp = self.selection_paint_stamp(tree, list, slot, color);
            let entry = buffers.highlights.entry(list).or_default();
            if entry.stamp.as_ref() == Some(&stamp) {
                continue;
            }
            #[cfg(test)]
            {
                preparations += 1;
            }
            entry.stamp = Some(stamp);
            entry.boxes.clear();
            self.accessible_rows_into(tree, slot, None, &mut buffers.viewport);
            let mut cursor = None;
            let boxes = &mut entry.boxes;
            for row in &buffers.viewport.rows {
                let logical = match row.layout {
                    RowGeometry::Placeholder { row, .. } => row.0,
                    _ => self
                        .list_row_index(list, row.id)
                        .unwrap_or_else(|| unreachable!("published mounted row is bound")),
                };
                let cursor = cursor.get_or_insert_with(|| Cursor::new(selection.ranges(), logical));
                if !cursor.contains(logical)
                    || config
                        .row_metadata
                        .entries()
                        .binary_search_by_key(&logical, |entry| entry.index())
                        .ok()
                        .and_then(|index| config.row_metadata.entries().get(index))
                        .is_some_and(|entry| entry.kind() != ListRowKind::Item)
                {
                    continue;
                }
                let placement = self.selection_row_placement(row);
                boxes.push(Highlight { placement, color });
            }
        }
        #[cfg(test)]
        if buffers.capacity() > capacity {
            self.paint.selection_growths += 1;
        }
        #[cfg(test)]
        {
            self.paint.selection_growths += buffers.viewport.growths - viewport_growths;
            self.paint.selection_preparations += preparations;
        }
        self.pointer_selection
            .as_mut()
            .unwrap_or_else(|| unreachable!("preparation preserves registry"))
            .paint = Some(buffers);
    }
    fn selection_row_placement(
        &self,
        row: &crate::retained::list::AccessibleRow,
    ) -> layout::Placement {
        match row.layout {
            RowGeometry::Realized(slot) => self.layout.placed(self.nodes.get(slot).layout, true),
            RowGeometry::Estimated(placement) | RowGeometry::Placeholder { placement, .. } => {
                placement
            }
        }
    }

    fn selection_paint_stamp(&self, tree: &Tree, list: NodeId, slot: Slot, color: Hsla) -> Stamp {
        let offset = self
            .nodes
            .get(slot)
            .scroll
            .as_deref()
            .map_or(crate::retained::scroll::LogicalAxes::ZERO, |scroll| {
                scroll.logical_offset()
            });
        Stamp {
            tree_revision: tree.revision(),
            layout_generation: self.layout.generation(),
            layout_writes: self.counters.layout_writes,
            selection_revision: tree
                .list_selection(list)
                .map_or(0, tansy_core::ListSelection::revision),
            rows_revision: tree
                .list_rows(list)
                .map_or(0, tansy_core::ListRowsState::revision),
            offset_x: offset.x.to_bits(),
            offset_y: offset.y.to_bits(),
            color,
        }
    }
}

#[inline(never)]
pub(super) fn record(
    traversal: &Traversal<'_>,
    scratch: &mut Scratch,
    slot: Slot,
    context: Context,
) {
    let Some(buffers) = traversal.list_indices.selection else {
        return;
    };
    if let Some(highlights) = buffers.highlights.get(&traversal.nodes.get(slot).id)
        && let Some(first) = highlights.boxes.first()
    {
        // Every box of one list shares a palette and inherited opacity. Convert
        // that paint once, then clamp the radius separately for each row's size.
        let decoration = Decoration {
            background: Some(first.color),
            corner_radius: px(6.0),
            ..Decoration::NONE
        };
        if let Some(template) = background(&decoration, gpui::Bounds::default(), context.opacity) {
            for highlight in &highlights.boxes {
                let (_, bounds) = context.parent.place(highlight.placement, traversal.scale);
                let mut quad = template.clone();
                quad.bounds = bounds;
                quad.corner_radii = super::radii(&decoration, bounds);
                scratch.quad(ClippedQuad {
                    quad,
                    clip: context.clip,
                });
            }
        }
    }
}

/// Uses the same emphasis predicate as list fills; only disclosure visits call this.
pub(super) fn disclosure_color(traversal: &Traversal<'_>, row: tansy_core::NodeRef<'_>) -> Hsla {
    let colors = traversal.selection_colors;
    let selected = row.parent().is_some_and(|list| {
        let emphasized = traversal
            .emphasized
            .and_then(|target| traversal.tree.get(target))
            .is_some_and(|target| {
                std::iter::successors(Some(target), |node| node.parent())
                    .any(|ancestor| ancestor.id() == list.id())
            });
        if !emphasized {
            return false;
        }
        let Some(selection) = traversal.tree.list_selection(list.id()) else {
            return false;
        };
        let position = traversal
            .list_indices
            .get(&list.id())
            .and_then(|index| index.core_position(row.id()))
            .and_then(|position| u32::try_from(position).ok())
            .unwrap_or_else(|| unreachable!("a painted outline row has a mounted index"));
        let logical = {
            let mut position = position;
            if super::super::props(list)
                .and_then(|props| props.list.as_ref())
                .is_some_and(|config| config.windowed)
            {
                let rows = traversal
                    .tree
                    .list_rows(list.id())
                    .unwrap_or_else(|| unreachable!("outline lists have committed rows"));
                let mut logical = None;
                // Core bounds mounted runs to sixteen; no sibling scan or second index.
                for run in rows.mounted() {
                    if position < run.count {
                        logical = Some(run.start + position);
                        break;
                    }
                    position -= run.count;
                }
                logical.unwrap_or_else(|| unreachable!("mounted outline row belongs to a run"))
            } else {
                position
            }
        };
        selection.contains(logical)
    });
    if selected {
        colors.alternate_selected_text
    } else {
        colors.secondary_label
    }
}

#[cfg(test)]
#[path = "../tests/list_selection_paint.rs"]
mod tests;
