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
        self.post_disclosure(
            list,
            rows,
            index,
            action,
            modifiers.alt,
            DisclosureInput::Keyboard,
        );
        true
    }

    /// The mounted row's current outline declaration, from the identity-keyed cache
    /// that key routing also reads. Constant time; `None` for every row of a surface
    /// without declarations.
    pub(super) fn outline_row(&self, row: NodeId) -> Option<OutlineRow> {
        self.outline_rows.as_ref()?.rows.get(&row).copied()
    }

    /// An assistive Expand or Collapse on mounted `row`, which the caller found
    /// actionable: one non-recursive ordered intent for the row's current logical
    /// index and row revision, only while `row` is a direct row of a live outline
    /// list and declares itself expandable. Anything else (a leaf, a wrapper without
    /// a declaration, a row whose list stopped being an outline) posts nothing.
    /// The intent is posted whatever the declared state: it names a desired state,
    /// and the declaration can lag a disclosure JS has already applied.
    pub(super) fn accessibility_disclose(
        &mut self,
        tree: &Tree,
        row: NodeId,
        action: DisclosureAction,
    ) -> bool {
        debug_assert!(matches!(
            action,
            DisclosureAction::Expand | DisclosureAction::Collapse
        ));
        let Some(list) = tree
            .get(row)
            .and_then(tansy_core::NodeRef::parent)
            .map(tansy_core::NodeRef::id)
        else {
            return false;
        };
        let outline = tree
            .get(list)
            .and_then(props)
            .and_then(|props| props.list.as_deref())
            .is_some_and(|config| config.outline);
        if !outline || !self.outline_row(row).is_some_and(OutlineRow::expandable) {
            return false;
        }
        let (Some(rows), Some(index)) = (tree.list_rows(list), self.list_row_index(list, row))
        else {
            return false;
        };
        if index >= rows.count() {
            return false;
        }
        self.post_disclosure(
            list,
            rows,
            index,
            action,
            false,
            DisclosureInput::Accessibility,
        );
        true
    }

    /// Posts one ordered `disclosure` intent on `list` for logical `index` of the
    /// current row space `rows`, behind every event already queued.
    fn post_disclosure(
        &mut self,
        list: NodeId,
        rows: &tansy_core::ListRowsState,
        index: u32,
        action: DisclosureAction,
        recursive: bool,
        input: DisclosureInput,
    ) {
        debug_assert!(index < rows.count());
        let intent = Disclosure::new(rows.revision(), index, action, recursive, input)
            .unwrap_or_else(|_| {
                unreachable!("core row revisions and in-range indices satisfy disclosure limits")
            });
        self.focus.post(Event {
            node: list,
            kind: EventKind::Disclosure(intent),
        });
    }
}

#[cfg(test)]
thread_local! {
    static VIEW_READS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[cfg(test)]
#[path = "../tests/outline.rs"]
mod tests;
