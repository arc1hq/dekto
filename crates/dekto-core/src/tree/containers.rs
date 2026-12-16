//! Split panes, outline rows and tables: native pane state and the batch-end checks
//! that only touched containers pay for.

use super::{
    Node, NodeKind, NodeRef, PaneCommand, Slot, Tree, Undo, common_props, limit, lists::list_config,
};
use crate::{Kind, NodeId, Reason, Resource};

#[cfg(test)]
use super::OUTLINE_VALIDATIONS;

#[cfg(all(test, feature = "serde"))]
use super::split_validation_tests;

impl Tree {
    /// Reads native pane state, including detached panes, in O(1).
    #[must_use]
    pub fn pane_state(&self, id: NodeId) -> Option<&crate::PaneState> {
        self.panes.get(id)
    }

    /// Initializes a default pane on first native layout without advancing revision.
    /// Existing declared or resolved state is preserved. Roots and missing IDs fail.
    ///
    /// # Errors
    /// Returns `Missing` for an unknown ID or `Kind` for a native root.
    pub fn ensure_pane_state(&mut self, id: NodeId) -> Result<(), Reason> {
        let slot = self.slot(id)?;
        if matches!(self.node(slot).kind, NodeKind::Root) {
            return Err(Reason::Kind { id });
        }
        if self.panes.get(id).is_none() {
            debug_assert!(
                common_props(&self.node(slot).kind).is_none_or(|props| props.split_pane.is_none()),
                "declared panes are initialized during apply"
            );
            self.panes.replace(id, Some(crate::PaneState::default()));
        }
        Ok(())
    }

    /// Replaces existing native pane state without advancing the tree revision.
    /// Returns whether state changed; missing or uninitialized panes return false.
    pub fn set_pane_state(&mut self, id: NodeId, state: crate::PaneState) -> bool {
        let Some(previous) = self.panes.get(id) else {
            return false;
        };
        if *previous == state {
            return false;
        }
        self.panes.replace(id, Some(state));
        true
    }

    pub(super) fn sync_pane_declaration(
        &mut self,
        slot: Slot,
        previous: Option<crate::SplitPane>,
        reset: bool,
        journal: &mut Vec<Undo>,
    ) {
        let node = self.node(slot);
        let current = match &node.kind {
            NodeKind::Element(Kind::View(props)) => props.split_pane,
            _ => None,
        };
        if !reset && previous.is_some() == current.is_some() {
            return;
        }
        let id = node.id;
        let previous = self.panes.replace(id, current.map(crate::PaneState::from));
        journal.push(Undo::Pane { id, previous });
    }

    pub(super) fn validate_split_counts(&self) -> Result<(), Reason> {
        for id in &self.batch.touched.splits {
            let Some(node) = self.get(*id).filter(|node| is_split(node.kind())) else {
                continue;
            };
            let count = node
                .children()
                .take(crate::MAX_SPLIT_PANES + 1)
                .inspect(|_| {
                    #[cfg(all(test, feature = "serde"))]
                    split_validation_tests::VISITS.with(|visits| visits.set(visits.get() + 1));
                })
                .count();
            limit(Resource::SplitPanes, count, crate::MAX_SPLIT_PANES)?;
        }
        Ok(())
    }

    /// Fails with the smallest live node whose `outline_row` is not on a direct child
    /// of an outline list. Every accepted batch leaves each declared node in that
    /// place, and only a create or set of the declaration, a detach from an outline
    /// list or the removal of a list's flag can move one out of it. So this checks
    /// touched rows once each and the children of flag-removed lists once each.
    pub(super) fn validate_outline_rows(&self) -> Result<(), Reason> {
        let declares =
            |node: &Node| common_props(&node.kind).is_some_and(|props| props.outline_row.is_some());
        let rows = self
            .batch
            .touched
            .outline_rows
            .iter()
            .copied()
            .filter(|id| {
                let Some(&slot) = self.ids.get(id) else {
                    return false;
                };
                #[cfg(test)]
                OUTLINE_VALIDATIONS.with(|count| count.set(count.get() + 1));
                let node = self.node(slot);
                declares(node)
                    && !node.parent.is_some_and(|parent| {
                        list_config(&self.node(parent).kind).is_some_and(|config| {
                            // The conflict rule rejects row metadata on outline lists, so
                            // every direct child is an item row.
                            debug_assert!(!config.outline || config.row_metadata.is_empty());
                            config.outline
                        })
                    })
            });
        let orphaned = self
            .batch
            .touched
            .outline_lists
            .iter()
            .filter_map(|id| self.get(*id))
            .filter(|list| !list_config(list.kind()).is_some_and(|config| config.outline))
            .flat_map(NodeRef::children)
            .filter(|row| {
                #[cfg(test)]
                OUTLINE_VALIDATIONS.with(|count| count.set(count.get() + 1));
                declares(row.node)
            })
            .map(NodeRef::id);
        match rows.chain(orphaned).min() {
            Some(id) => Err(Reason::OutlineRow { id }),
            None => Ok(()),
        }
    }

    /// Fails with the smallest live table whose direct children break the v39 shape
    /// rule (see [`crate::table`]). Only a create or set of the declaration, a change of
    /// a table's children, or a `split` or `list` change on one of them can break an
    /// accepted table, so this reads the children of touched tables once each.
    pub(super) fn validate_tables(&self) -> Result<(), Reason> {
        self.batch
            .touched
            .tables
            .iter()
            .filter_map(|id| self.get(*id))
            .filter(|node| is_table(node.kind()))
            .filter(|table| {
                !crate::table::shape_valid(table.children().map(|child| common_props(child.kind())))
            })
            .map(NodeRef::id)
            .min()
            .map_or(Ok(()), |id| Err(Reason::Table { id }))
    }

    /// Checks a `set_split_pane` in the documented order: the target exists, is a View
    /// carrying `split_pane` at this op, and has no earlier request in the batch.
    pub(super) fn request_split_pane(
        &mut self,
        request: crate::SplitPaneRequest,
        journal: &mut Vec<Undo>,
    ) -> Result<(), Reason> {
        let id = request.id();
        let slot = self.slot(id)?;
        if !matches!(
            &self.node(slot).kind,
            NodeKind::Element(Kind::View(props)) if props.split_pane.is_some()
        ) {
            return Err(Reason::Kind { id });
        }
        if !self.batch.requests.splits.insert(id) {
            return Err(Reason::SplitRequest { id });
        }
        let previous = *self
            .panes
            .get(id)
            .unwrap_or_else(|| unreachable!("declared pane owns native state"));
        let state = crate::PaneState {
            own: request.size().or(previous.own),
            size: request.size().or(previous.size),
            collapsed: request.collapsed().unwrap_or(previous.collapsed),
        };
        self.panes.replace(id, Some(state));
        journal.push(Undo::Pane {
            id,
            previous: Some(previous),
        });
        self.batch.outputs.splits.push(PaneCommand {
            id,
            sized: request.size().is_some(),
        });
        Ok(())
    }
}

pub(super) fn is_split(kind: &NodeKind) -> bool {
    matches!(kind, NodeKind::Element(Kind::View(props)) if props.split.is_some())
}

pub(super) fn is_table(kind: &NodeKind) -> bool {
    matches!(kind, NodeKind::Element(Kind::View(props)) if props.table.is_some())
}
