//! Keyboard reorder: Option-arrow moves the focused row of a reorderable list one
//! position, and the moved row is revealed once the list commits the move.
use super::is_editing_control;
use crate::retained::{Renderer, props};
use dekto_core::{Event, EventKind, Modifiers, NodeId, NodeRef, Tree};

/// A keyboard request waits for one list commit, never for a JS response on this thread.
#[derive(Clone, Copy)]
pub(super) struct ReorderReveal {
    list: NodeId,
    row: NodeId,
    target: NodeId,
    from: u32,
}

impl Renderer {
    /// Moves one eligible shown position. The protocol destination stays logical,
    /// including when hidden rows or section metadata separate the two items.
    pub(super) fn keyboard_reorder(
        &mut self,
        tree: &Tree,
        name: &str,
        modifiers: Modifiers,
    ) -> bool {
        if !modifiers.alt
            || modifiers.control
            || modifiers.platform
            || modifiers.function
            || modifiers.shift
            || self.focus.inactive
            || self.reorder.is_some()
            || self.menu_scope().is_some()
        {
            return false;
        }
        let Some(target) = self.focus.target.and_then(|id| tree.get(id)) else {
            return false;
        };
        if is_editing_control(target) {
            return false;
        }
        let mut row = target;
        while let Some(list) = row.parent() {
            if let Some(config) = props(list).and_then(|props| props.list.as_deref()) {
                if !config.reorder || !self.shown(tree, row.id()) {
                    return false;
                }
                let after = match (config.axis, name) {
                    (dekto_core::ListAxis::Vertical, "down")
                    | (dekto_core::ListAxis::Horizontal, "right") => true,
                    (dekto_core::ListAxis::Vertical, "up")
                    | (dekto_core::ListAxis::Horizontal, "left") => false,
                    _ => return false,
                };
                let Some(from) = self.list_row_index(list.id(), row.id()) else {
                    return false;
                };
                if !reorder_item(config, from) {
                    return false;
                }
                let Some(destination) =
                    self.keyboard_reorder_neighbor(list.id(), row.id(), from, after, config)
                else {
                    return true;
                };
                let gap = crate::retained::list::ReorderGap {
                    before: after.then_some(destination),
                    after: (!after).then_some(destination),
                    line: 0.0,
                    cross: (0.0, 0.0),
                    horizontal: config.axis == dekto_core::ListAxis::Horizontal,
                };
                if let Some(to) = crate::retained::drag::reorder_to(from, gap) {
                    self.focus.post(Event {
                        node: list.id(),
                        kind: EventKind::Reorder(dekto_core::Reorder {
                            row: row.id(),
                            from,
                            to,
                            input: dekto_core::ReorderInput::Keyboard,
                        }),
                    });
                    self.focus.reorder_reveal = Some(ReorderReveal {
                        list: list.id(),
                        row: row.id(),
                        target: target.id(),
                        from,
                    });
                }
                return true;
            }
            row = list;
        }
        false
    }

    fn keyboard_reorder_neighbor(
        &self,
        list: NodeId,
        row: NodeId,
        from: u32,
        after: bool,
        config: &dekto_core::ListConfig,
    ) -> Option<u32> {
        let mut destination = from;
        let mut mounted_neighbor = row;
        loop {
            destination = if let Some(windowed) = self.lists.windowed.get(&list) {
                windowed
                    .rows
                    .positive_neighbor(
                        crate::retained::list_logical::LogicalRow(destination),
                        after,
                    )
                    .unwrap_or_else(|_| {
                        unreachable!("bindings and neighbors name valid logical rows")
                    })?
                    .0
            } else {
                let index = self.list_indices.find(list)?;
                mounted_neighbor = index.positive_neighbor(mounted_neighbor, after)?;
                self.list_row_index(list, mounted_neighbor)
                    .unwrap_or_else(|| unreachable!("index neighbors belong to the same list"))
            };
            if reorder_item(config, destination) {
                return Some(destination);
            }
        }
    }

    #[cold]
    #[inline(never)]
    pub(super) fn finish_reorder_reveal(&mut self, tree: &Tree, changes: &dekto_core::ChangeSet) {
        let Some(pending) = self.focus.reorder_reveal else {
            return;
        };
        if !changes.destroyed.contains(&pending.list)
            && !changes.destroyed.contains(&pending.row)
            && !changes.live.iter().any(|change| change.id == pending.list)
        {
            return;
        }
        self.focus.reorder_reveal = None;
        if self.focus.target == Some(pending.target)
            && self.revealable(tree, pending.target)
            && tree
                .get(pending.row)
                .and_then(NodeRef::parent)
                .is_some_and(|parent| parent.id() == pending.list)
            && self
                .list_row_index(pending.list, pending.row)
                .is_some_and(|index| index != pending.from)
        {
            self.focus.reveal = Some(pending.target);
        }
    }
}

fn reorder_item(config: &dekto_core::ListConfig, index: u32) -> bool {
    let entries = config.row_metadata.entries();
    entries
        .binary_search_by_key(&index, |entry| entry.index())
        .ok()
        .and_then(|position| entries.get(position))
        .is_none_or(|entry| entry.kind() == dekto_core::ListRowKind::Item)
}
