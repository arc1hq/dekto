//! Mounted outline declarations and nonblocking, ordered structural key intents.
use super::{Renderer, list_logical::LogicalRow, props};
use std::collections::HashMap;
use tansy_core::{
    ChangeSet, Disclosure, DisclosureAction, DisclosureInput, Event, EventKind, Modifiers, NodeId,
    OutlineRow, Tree,
};

/// Identity-keyed mounted view; the list's existing binding owns logical coordinates.
#[derive(Default)]
pub(super) struct OutlineRows {
    rows: HashMap<NodeId, OutlineRow>,
}

impl Renderer {
    /// Re-reads only changed declarations. Splices change the existing list binding,
    /// so surviving declarations never need renumbering or a sibling scan here.
    pub(super) fn refresh_outline_rows(&mut self, tree: &Tree, changes: &ChangeSet) {
        for id in &changes.destroyed {
            if let Some(state) = self.outline_rows.as_mut() {
                state.rows.remove(id);
            }
        }
        for change in &changes.live {
            if !change.outline_row() {
                continue;
            }
            let declaration = tree
                .get(change.id)
                .and_then(props)
                .and_then(|props| props.outline_row);
            #[cfg(test)]
            VIEW_READS.with(|reads| reads.set(reads.get() + 1));
            if let Some(declaration) = declaration {
                self.outline_rows
                    .get_or_insert_default()
                    .rows
                    .insert(change.id, declaration);
            } else if let Some(state) = self.outline_rows.as_mut() {
                state.rows.remove(&change.id);
            }
        }
        if self
            .outline_rows
            .as_ref()
            .is_some_and(|state| state.rows.is_empty())
        {
            self.outline_rows = None;
        }
    }

    /// Routes only a focused live outline list; embedded controls keep their keys.
    pub(super) fn key_outline(&mut self, tree: &Tree, name: &str, modifiers: Modifiers) -> bool {
        if self.focus.inactive
            || self.menu_scope().is_some()
            || self.reorder.is_some()
            || modifiers.platform
            || modifiers.shift
            || modifiers.control
            || modifiers.function
        {
            return false;
        }
        let action = match name {
            "right" => DisclosureAction::Right,
            "left" => DisclosureAction::Left,
            _ => return false,
        };
        let Some(list) = self.focus.target.filter(|&list| self.eligible(tree, list)) else {
            return false;
        };
        if !tree
            .get(list)
            .and_then(props)
            .and_then(|props| props.list.as_deref())
            .is_some_and(|config| config.outline && config.selection.is_some())
        {
            return false;
        }
        let (Some(rows), Some(index)) = (
            tree.list_rows(list),
            tree.list_selection(list)
                .and_then(tansy_core::ListSelection::cursor),
        ) else {
            return false;
        };
        if index >= rows.count() {
            return false;
        }
        // Core caps mounted runs at sixteen; translate without walking children
        // or maintaining a second logical-coordinate index after every splice.
        let mut mounted_offset = 0;
        let mut mounted_slot = None;
        for run in rows.mounted() {
            if index >= run.start && index - run.start < run.count {
                mounted_slot = Some(mounted_offset + index - run.start);
                break;
            }
            mounted_offset += run.count;
        }
        let row = mounted_slot
            .and_then(|slot| self.list_indices.get(&list)?.logical_node(LogicalRow(slot)));
        let declaration = row.and_then(|row| self.outline_rows.as_ref()?.rows.get(&row));
        if declaration.is_some_and(|row| match action {
            DisclosureAction::Right => !row.expandable(),
            // Recursive collapse must clear retained descendant expansion even
            // when the root branch itself is already collapsed.
            DisclosureAction::Left => {
                row.level() == 1 && !row.expanded() && (!modifiers.alt || !row.expandable())
            }
            DisclosureAction::Expand | DisclosureAction::Collapse => false,
        }) {
            return false;
        }
        let intent = Disclosure::new(
            rows.revision(),
            index,
            action,
            modifiers.alt,
            DisclosureInput::Keyboard,
        )
        .unwrap_or_else(|_| {
            unreachable!("core row revisions and bounded cursor satisfy disclosure limits")
        });
        self.focus.post(Event {
            node: list,
            kind: EventKind::Disclosure(intent),
        });
        true
    }
}

#[cfg(test)]
thread_local! {
    static VIEW_READS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[cfg(test)]
#[path = "../tests/outline.rs"]
mod tests;
