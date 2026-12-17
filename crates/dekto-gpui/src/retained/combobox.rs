//! Focus-owned popup resolution and native keys; no JS responder is involved.
use super::{Renderer, props};
use dekto_core::{
    ChangeSet, Event, EventKind, Kind, Modifiers, NodeId, NodeKind, NodeMap, NodeSet, RowAction,
    SelectionMode, Tree,
};

#[derive(Clone, Copy)]
/// The focused input's validated link, refreshed only by focus and commits.
pub(super) struct Resolved {
    pub(super) input: NodeId,
    pub(super) list: NodeId,
    pub(super) popover: NodeId,
}

#[derive(Default)]
/// Only declared buttons occupy this registry; duplicate links resolve by input ID.
pub(super) struct Buttons {
    inputs: NodeMap<NodeId>,
    owners: NodeMap<std::collections::BTreeSet<NodeId>>,
}

impl Buttons {
    fn remove(&mut self, input: NodeId) {
        if let Some(button) = self.inputs.remove(&input) {
            let owners = self.owners.get_mut(&button).unwrap_or_else(|| {
                unreachable!("each registered input has a reverse button entry")
            });
            owners.remove(&input);
            if owners.is_empty() {
                self.owners.remove(&button);
            }
        }
    }
}

/// The renderer's combobox state: the focused input's resolved popup link, the
/// declared button registry, and the ancestor paths whose changes resolve the link again.
#[derive(Default)]
pub(super) struct Comboboxes {
    /// The focused input's validated link, `None` unless a focused combobox input
    /// resolves to a live list and popover.
    pub(super) link: Option<Resolved>,
    /// Declared combobox buttons and the inputs they toggle.
    buttons: Buttons,
    /// Ordered ancestor paths of the focused combobox input, list and popover anchor.
    path: Vec<NodeId>,
    /// The same IDs as `path`, for per-change membership tests.
    members: NodeSet,
}

impl Renderer {
    /// Negative resolutions must also be retried when a dangling link is mounted.
    pub(super) fn refresh_combobox(&mut self, tree: &Tree, changes: &ChangeSet) {
        // Creations registered in `create`; only declaration patches and destructions
        // remain, so a tree without combobox buttons does no per-node work here.
        if !self.comboboxes.buttons.inputs.is_empty() {
            for input in &changes.destroyed {
                // An ID destroyed and created again in one commit was registered anew.
                if tree.get(*input).is_none() {
                    self.comboboxes.buttons.remove(*input);
                }
            }
        }
        for change in &changes.live {
            if change.input
                && !change.created
                && let Some(node) = tree.get(change.id)
            {
                self.sync_combobox_button(node);
            }
        }
        let focused_combobox = self
            .focus
            .target
            .and_then(|id| tree.get(id))
            .is_some_and(|node| {
                matches!(
                    node.kind(),
                    NodeKind::Element(Kind::TextInput(input)) if input.combobox.is_some()
                )
            });
        if self.comboboxes.path.is_empty() && !focused_combobox {
            return;
        }
        // Membership is a set lookup: a commit can create tens of thousands of rows.
        if changes
            .destroyed
            .iter()
            .any(|id| self.comboboxes.members.contains(id))
            || changes.live.iter().any(|change| {
                change.layer()
                    || ((change.created
                        || change.parent
                        || change.hidden
                        || change.list
                        || change.input)
                        && self.comboboxes.members.contains(&change.id))
            })
        {
            self.resolve_combobox(tree);
        }
    }

    /// Walks at most the protocol's depth bound; unrelated nodes carry no state.
    pub(super) fn resolve_combobox(&mut self, tree: &Tree) {
        self.comboboxes.path.clear();
        if let Some(input) = self.focus.target.and_then(|id| tree.get(id))
            && let NodeKind::Element(Kind::TextInput(declaration)) = input.kind()
            && let Some(link) = &declaration.combobox
        {
            for start in [Some(input.id()), link.list].into_iter().flatten() {
                self.comboboxes.path.push(start);
                let mut cursor = tree.get(start).and_then(dekto_core::NodeRef::parent);
                for _ in 0..256 {
                    let Some(node) = cursor else {
                        break;
                    };
                    self.comboboxes.path.push(node.id());
                    cursor = node.parent();
                }
            }
        }
        let anchor = self.comboboxes.path.iter().find_map(|id| {
            self.layers
                .popovers
                .get(id)
                .filter(|state| state.passive())
                .and_then(|state| match state.declaration.anchor {
                    dekto_core::PopoverAnchor::Node(anchor) => Some(anchor),
                    dekto_core::PopoverAnchor::Point(_) => None,
                })
        });
        if let Some(anchor) = anchor {
            self.comboboxes.path.push(anchor);
            let mut cursor = tree.get(anchor).and_then(dekto_core::NodeRef::parent);
            for _ in 0..256 {
                let Some(node) = cursor else {
                    break;
                };
                self.comboboxes.path.push(node.id());
                cursor = node.parent();
            }
        }
        self.comboboxes.members.clear();
        self.comboboxes
            .members
            .extend(self.comboboxes.path.iter().copied());
        self.comboboxes.link = self.resolve_popup(tree);
    }

    fn resolve_popup(&self, tree: &Tree) -> Option<Resolved> {
        let input = self.focus.target?;
        let NodeKind::Element(Kind::TextInput(declaration)) = tree.get(input)?.kind() else {
            return None;
        };
        let list = declaration.combobox.as_ref()?.list?;
        test_count!(RESOLUTIONS);
        let mut node = tree.get(list)?;
        if props(node)?.list.as_ref()?.selection?.mode != SelectionMode::Single
            || !self.shown(tree, list)
        {
            return None;
        }
        for _ in 0..256 {
            let parent = node.parent()?;
            if parent.id() == self.nodes.get(self.root).id {
                let state = self.layers.popovers.get(&node.id())?;
                return (state.passive() && state.valid && !state.dismissed).then_some(Resolved {
                    input,
                    list,
                    popover: node.id(),
                });
            }
            node = parent;
        }
        None
    }

    /// Registers `node`'s declared `combobox.button`, replacing any earlier one. Called
    /// for each created `TextInput` and each input declaration patch.
    pub(super) fn sync_combobox_button(&mut self, node: dekto_core::NodeRef<'_>) {
        let NodeKind::Element(Kind::TextInput(input)) = node.kind() else {
            return;
        };
        let id = node.id();
        if !self.comboboxes.buttons.inputs.is_empty() {
            self.comboboxes.buttons.remove(id);
        }
        if let Some(button) = input.combobox.as_ref().and_then(|link| link.button) {
            self.comboboxes.buttons.inputs.insert(id, button);
            self.comboboxes
                .buttons
                .owners
                .entry(button)
                .or_default()
                .insert(id);
        }
    }

    /// Looks only along the hit ancestry, and does no tree work without buttons.
    pub(super) fn combobox_button_input(&self, tree: &Tree, hit: Option<NodeId>) -> Option<NodeId> {
        if self.comboboxes.buttons.owners.is_empty() {
            return None;
        }
        let mut cursor = hit.and_then(|id| tree.get(id));
        while let Some(node) = cursor {
            if let Some(owners) = self.comboboxes.buttons.owners.get(&node.id())
                && let Some(input) = owners
                    .iter()
                    .copied()
                    .find(|input| self.eligible(tree, *input))
            {
                return Some(input);
            }
            cursor = node.parent();
        }
        None
    }

    /// A cached identity can outlive a native outside press or deactivation.
    pub(super) fn combobox_shown(&self) -> Option<Resolved> {
        self.comboboxes.link.filter(|popup| {
            self.layers
                .popovers
                .get(&popup.popover)
                .is_some_and(|state| state.valid && !state.dismissed)
        })
    }

    /// Whether `position` lies in the popover's placed box as last painted; an unpainted
    /// popover contains nothing.
    pub(super) fn popover_contains(
        &self,
        popover: NodeId,
        position: gpui::Point<gpui::Pixels>,
    ) -> bool {
        self.nodes
            .slot(popover)
            .and_then(|slot| self.nodes.get(slot).painted)
            .is_some_and(|painted| painted.bounds.contains(&position))
    }

    /// Blur is queued first, including when the old input was hidden or destroyed.
    pub(super) fn leave_combobox(&mut self, previous: Option<NodeId>) {
        if let Some(popup) = self.comboboxes.link.take() {
            debug_assert_eq!(
                Some(popup.input),
                previous,
                "the popup belongs to the old focus target"
            );
            if self.layers.popovers.contains_key(&popup.popover) {
                self.dismiss_passive(popup.popover);
            }
        }
    }

    #[inline(never)]
    pub(super) fn combobox_key(
        &mut self,
        tree: &mut Tree,
        name: &str,
        modifiers: Modifiers,
        repeat: bool,
    ) -> bool {
        let Some(popup) = self.combobox_shown() else {
            return false;
        };
        if self.focus.inactive
            || tree
                .edit_state(popup.input)
                .is_none_or(|edit| edit.marked_range().is_some())
            || !super::focus::plain(modifiers)
        {
            return false;
        }
        match name {
            "up" | "down" => {
                self.move_selection_cursor(tree, popup.list, name == "down", false);
                true
            }
            "escape" => {
                self.dismiss_passive(popup.popover);
                self.comboboxes.link = None;
                true
            }
            "enter" if !repeat => {
                let cursor = tree
                    .list_selection(popup.list)
                    .and_then(dekto_core::ListSelection::cursor)
                    .filter(|index| self.selection_cursor_item(popup.list, *index));
                if let Some(index) = cursor {
                    let row = if self.lists.windowed.contains_key(&popup.list) {
                        self.traversal_row(super::focus::PendingTraversal {
                            list: popup.list,
                            index: super::list_logical::LogicalRow(index),
                            reverse: false,
                        })
                    } else {
                        let rows = self.list_indices.get(popup.list);
                        let row = rows
                            .logical_node(super::list_logical::LogicalRow(index))
                            .unwrap_or_else(|| {
                                unreachable!(
                                    "shown item cursors in a non-windowed list name mounted rows"
                                )
                            });
                        Some(row)
                    };
                    // A placeholder has no wire row identity. Keep it open until JS mounts it.
                    let Some(row) = row else {
                        return true;
                    };
                    self.focus.post(Event {
                        node: popup.list,
                        kind: EventKind::RowAction(RowAction { row, index }),
                    });
                }
                self.dismiss_passive(popup.popover);
                self.comboboxes.link = None;
                cursor.is_some()
            }
            _ => false,
        }
    }

    /// Closes the popup that a Command-click opened in a window behind, for a plain Escape that
    /// another window of this app has. Returns whether one was shown. [`Self::combobox_key`]
    /// answers the keys of a key window.
    pub(crate) fn close_combobox_behind(&mut self, name: &str, modifiers: Modifiers) -> bool {
        if !self.focus.inactive || name != "escape" || !super::focus::plain(modifiers) {
            return false;
        }
        let Some(popup) = self.combobox_shown() else {
            return false;
        };
        self.dismiss_passive(popup.popover);
        self.comboboxes.link = None;
        true
    }

    /// Only native text edits call this; JS replies and caret-only edits preserve selection.
    pub(super) fn clear_combobox_on_type(&mut self, tree: &mut Tree, input: NodeId) {
        if let Some(popup) = self.combobox_shown().filter(|popup| popup.input == input)
            && tree.list_selection(popup.list).is_some_and(|selection| {
                selection.cursor().is_some()
                    || selection.anchor().is_some()
                    || !selection.ranges().is_empty()
            })
        {
            test_count!(NATIVE_CLEARS);
            self.replace_selection(tree, popup.list, Vec::new(), None, None);
        }
    }
}

#[cfg(test)]
thread_local! {
    pub(super) static NATIVE_CLEARS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    pub(super) static RESOLUTIONS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[cfg(all(test, feature = "test-support"))]
#[path = "../tests/combobox_pointer.rs"]
mod pointer_tests;
