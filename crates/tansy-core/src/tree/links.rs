//! Parent and sibling links, and the bookkeeping attach and detach keep in step.

use super::{
    MAX_DEPTH, NodeKind, Slot, Tree, Undo, changes::SelectionEdge, limit, lists::list_config,
};
use crate::{Kind, NodeId, Reason, Resource};

impl Tree {
    pub(super) fn attach(
        &mut self,
        parent: NodeId,
        child: NodeId,
        before: Option<NodeId>,
        journal: &mut Vec<Undo>,
    ) -> Result<(), Reason> {
        let parent_slot = self.slot(parent)?;
        let child_slot = self.slot(child)?;
        let parent_node = self.node(parent_slot);
        let child_node = self.node(child_slot);
        if child_node.kind == NodeKind::Root {
            return Err(Reason::Kind { id: child });
        }
        if let Some(slot) = child_node.parent {
            return Err(Reason::Attached {
                id: child,
                parent: self.node(slot).id,
            });
        }
        if !matches!(
            (&parent_node.kind, &child_node.kind),
            (
                NodeKind::Root | NodeKind::Element(Kind::View(_)),
                NodeKind::Element(
                    Kind::View(_)
                        | Kind::Text(_)
                        | Kind::TextInput(_)
                        | Kind::Image(_)
                        | Kind::Slider(_)
                        | Kind::Stepper(_)
                        | Kind::ActivityIndicator(_)
                )
            ) | (
                NodeKind::Element(Kind::Text(_)),
                NodeKind::Element(Kind::Text(_) | Kind::Raw(_))
            )
        ) || (!matches!(parent_node.kind, NodeKind::Root) && has_layer(&child_node.kind))
        {
            return Err(Reason::ChildKind { parent, child });
        }
        // A leaf child cannot be an ancestor; initial mounts remain linear even at depth.
        if child_node.first_child.is_some() || parent_slot == child_slot {
            let mut cursor = Some(parent_slot);
            while let Some(slot) = cursor {
                if slot == child_slot {
                    return Err(Reason::Cycle { parent, child });
                }
                cursor = self.node(slot).parent;
            }
        }
        let before = if let Some(id) = before {
            let anchor = self
                .ids
                .get(&id)
                .copied()
                .filter(|&slot| self.node(slot).parent == Some(parent_slot))
                .ok_or(Reason::NotChild { parent, child: id })?;
            Some(anchor)
        } else {
            None
        };
        self.check_depth(parent_slot, child_slot)?;
        self.link(parent_slot, child_slot, before);
        journal.push(Undo::Attached {
            parent: parent_slot,
            child: child_slot,
        });
        Ok(())
    }

    fn check_depth(&self, parent: Slot, child: Slot) -> Result<(), Reason> {
        let mut ancestor = parent;
        let mut parent_depth = 0;
        while self.node(ancestor).kind != NodeKind::Root {
            let Some(next) = self.node(ancestor).parent else {
                return Ok(());
            };
            ancestor = next;
            parent_depth += 1;
            // A root cannot be reached beyond the accepted depth budget.
            if parent_depth > MAX_DEPTH {
                return Ok(());
            }
        }
        if self.node(child).first_child.is_none() {
            return limit(Resource::Depth, parent_depth + 1, MAX_DEPTH);
        }
        let mut pending = vec![(child, parent_depth + 1)];
        let mut deepest = parent_depth;
        while let Some((slot, depth)) = pending.pop() {
            deepest = deepest.max(depth);
            let mut child = self.node(slot).first_child;
            while let Some(slot) = child {
                pending.push((slot, depth + 1));
                child = self.node(slot).next;
            }
        }
        limit(Resource::Depth, deepest, MAX_DEPTH)
    }

    // Called only inside the selectable-list branch, so ordinary links pay no
    // allocation, hash operation or per-child tracking lookup.
    fn note_selection_edges(
        &mut self,
        parent: Slot,
        child: Slot,
        previous: Option<Slot>,
        next: Option<Slot>,
    ) {
        let list = self.node(parent).id;
        for slot in [Some(child), previous, next].into_iter().flatten() {
            self.batch.outputs.selection_edges.push(SelectionEdge {
                list,
                row: self.node(slot).id,
            });
        }
    }

    /// Marks a split, table or toolbar bar whose direct children are about to change
    /// for its batch-end check. One declaration read serves all three.
    fn note_container_children(&mut self, parent: Slot) {
        let node = self.node(parent);
        let NodeKind::Element(Kind::View(props)) = &node.kind else {
            return;
        };
        let (split, table, bar) = (
            props.split.is_some(),
            props.table.is_some(),
            props.toolbar == Some(crate::Toolbar::Bar),
        );
        let id = node.id;
        if split {
            self.batch.touched.splits.insert(id);
        }
        if table {
            self.batch.touched.tables.insert(id);
        }
        if bar {
            self.batch.touched.toolbars.insert(id);
        }
    }

    pub(super) fn link(&mut self, parent: Slot, child: Slot, before: Option<Slot>) {
        let id = self.node(parent).id;
        self.note_container_children(parent);
        if let Some(config) = list_config(&self.node(parent).kind) {
            let track_children = !config.windowed && config.selection.is_some();
            let has_metadata = !config.row_metadata.entries().is_empty();
            let track_edges = config.selection.is_some();
            if track_edges {
                self.note_selection_edges(
                    parent,
                    child,
                    before.map_or(self.node(parent).last_child, |anchor| {
                        self.node(anchor).previous
                    }),
                    before,
                );
            }
            if track_children {
                self.batch.touched.rows_children.insert(id);
            }
            self.child_counts.increment(id);
            if has_metadata {
                self.batch.touched.metadata.insert(id);
            }
        }
        // Keep the windowed declaration in sync with the authoritative child count.
        if !self.rows.is_empty() {
            let id = self.node(parent).id;
            if let Some(state) = self.rows.get_mut(&id) {
                state.children += 1;
                self.batch.touched.rows.insert(id);
            }
        }
        debug_assert!(self.node(child).parent.is_none());
        let previous = before.map_or(self.node(parent).last_child, |anchor| {
            self.node(anchor).previous
        });
        if let Some(previous) = previous {
            self.node_mut(previous).next = Some(child);
        } else {
            self.node_mut(parent).first_child = Some(child);
        }
        if let Some(next) = before {
            self.node_mut(next).previous = Some(child);
        } else {
            self.node_mut(parent).last_child = Some(child);
        }
        let node = self.node_mut(child);
        node.parent = Some(parent);
        node.previous = previous;
        node.next = before;
    }

    pub(super) fn detach(&mut self, parent: Slot, child: Slot) {
        let id = self.node(parent).id;
        self.note_container_children(parent);
        // The parent's flags decide, so detaching ordinary rows reads no child
        // declaration. A list that lost the flag earlier in this batch may still hold
        // declared rows, and may no longer be a list at all.
        if !self.batch.touched.outline_lists.is_empty()
            && self.batch.touched.outline_lists.contains(&id)
        {
            let row = self.node(child).id;
            self.batch.touched.outline_rows.insert(row);
        }
        if let Some(config) = list_config(&self.node(parent).kind) {
            let track_children = !config.windowed && config.selection.is_some();
            let has_metadata = !config.row_metadata.entries().is_empty();
            let track_edges = config.selection.is_some();
            if config.outline {
                let row = self.node(child).id;
                self.batch.touched.outline_rows.insert(row);
            }
            if track_edges {
                self.note_selection_edges(
                    parent,
                    child,
                    self.node(child).previous,
                    self.node(child).next,
                );
            }
            if track_children {
                self.batch.touched.rows_children.insert(id);
            }
            self.child_counts.decrement(id);
            if has_metadata {
                self.batch.touched.metadata.insert(id);
            }
        }
        // Keep the windowed declaration in sync with the authoritative child count.
        if !self.rows.is_empty() {
            let id = self.node(parent).id;
            if let Some(state) = self.rows.get_mut(&id) {
                state.children -= 1;
                self.batch.touched.rows.insert(id);
            }
        }
        debug_assert_eq!(self.node(child).parent, Some(parent));
        let previous = self.node(child).previous;
        let next = self.node(child).next;
        if let Some(previous) = previous {
            self.node_mut(previous).next = next;
        } else {
            self.node_mut(parent).first_child = next;
        }
        if let Some(next) = next {
            self.node_mut(next).previous = previous;
        } else {
            self.node_mut(parent).last_child = previous;
        }
        let node = self.node_mut(child);
        node.parent = None;
        node.previous = None;
        node.next = None;
    }

    // Membership changes alone walk children. Retaining the previous count makes
    // rollback exact after inverse links, without walking those children again.
    pub(super) fn sync_list_count(
        &mut self,
        slot: Slot,
        was_list: bool,
        is_list: bool,
    ) -> Option<usize> {
        if was_list == is_list {
            return None;
        }
        let id = self.node(slot).id;
        let previous = self.child_counts.take(id);
        if is_list {
            let mut count = 0;
            let mut child = self.node(slot).first_child;
            while let Some(slot) = child {
                count += 1;
                child = self.node(slot).next;
            }
            if count > 0 {
                self.child_counts.set(id, count);
            }
        }
        Some(previous)
    }
}

/// Whether a node is a layer View, which only a root may parent.
fn has_layer(kind: &NodeKind) -> bool {
    matches!(kind, NodeKind::Element(Kind::View(props)) if props.layer.is_some())
}
