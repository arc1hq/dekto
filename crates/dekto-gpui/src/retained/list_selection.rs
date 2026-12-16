//! Native pointer and keyboard policy; snapshots never wait for a JavaScript response.
use super::list_logical::{LogicalRow, LogicalRows, Mapped, Origin, Splice, SpliceMap};
use super::{
    Renderer,
    focus::PointerFocus,
    list::row_u32,
    nodes::{RoleControl, RowOwner},
    props,
};
use dekto_core::{
    ChangeSet, Event, EventKind, ListConfig, NodeId, NodeMap, NodeRef, NodeSet, RowAction,
    SelectionMode, SelectionRange, Tree,
};
use gpui::{MouseDownEvent, Pixels, Point};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Default)]
/// Out-of-line enabled-list registry and bounded state of the current pointer gesture.
pub(super) struct PointerSelection {
    pub(super) paint: Option<Box<super::paint::selection_paint::Buffers>>,
    lists: BTreeSet<NodeId>,
    items: BTreeMap<NodeId, LogicalRows>,
    /// Lists in `lists` that the commit being applied moved here from another window:
    /// registered before its changes are read, which then index their items.
    moved: BTreeSet<NodeId>,
    deferred: Option<Deferred>,
    combobox_press: Option<RowPress>,
    extension: Option<Extension>,
}

#[derive(Clone, Copy)]
struct RowPress {
    list: NodeId,
    row: NodeId,
    index: u32,
    policy: dekto_core::SelectionConfig,
}

struct Deferred {
    list: NodeId,
    row: NodeId,
    revision: u64,
    rows_revision: u64,
}

struct Extension {
    list: NodeId,
    revision: u64,
    rows_revision: u64,
    base: Vec<SelectionRange>,
}

/// Whether a declared semantic control owns presses instead of its enclosing row.
pub(super) fn control(node: NodeRef<'_>) -> bool {
    props(node)
        .and_then(|props| props.accessibility.as_deref())
        .and_then(|declaration| declaration.role)
        .is_some_and(|role| RoleControl::of(role).owns_press())
}

fn selection_node(tree: &Tree, id: NodeId) -> Option<NodeRef<'_>> {
    test_count!(TREE_LOOKUPS);
    tree.get(id)
}

fn config(tree: &Tree, list: NodeId) -> Option<&ListConfig> {
    props(selection_node(tree, list)?)?.list.as_deref()
}

// Commit-wide grouping is independent of how many selectable lists were edited.
struct SelectionChanges<'a> {
    splices: NodeMap<&'a [dekto_core::ListSplice]>,
    edges: NodeMap<Vec<NodeId>>,
}

impl<'a> SelectionChanges<'a> {
    fn new(changes: &'a ChangeSet) -> Self {
        let splices = changes
            .list_splices
            .iter()
            .map(|(list, splices)| {
                test_count!(COMMIT_VISITS);
                (*list, splices.as_ref())
            })
            .collect();
        let mut edges = NodeMap::<Vec<NodeId>>::default();
        for edge in &changes.selection_edges {
            test_count!(COMMIT_VISITS);
            edges.entry(edge.list).or_default().push(edge.row);
        }
        Self { splices, edges }
    }
}

struct ChangedRows<'a> {
    visibility: Vec<NodeId>,
    edges: &'a [NodeId],
}

impl Renderer {
    /// Maintains enabled lists; only relevant invalidations allocate index work.
    pub(super) fn refresh_selectable_lists(&mut self, tree: &Tree, changes: &ChangeSet) {
        let mut rebuild = self.register_selectable_lists(tree, changes);
        let Some(state) = self.pointer_selection.as_mut() else {
            self.focus.selectable_list = false;
            return;
        };
        for id in &changes.destroyed {
            state.lists.remove(id);
            state.items.remove(id);
        }
        self.focus.selectable_list = self
            .focus
            .target
            .is_some_and(|id| state.lists.contains(&id));
        if state.lists.is_empty() {
            self.pointer_selection = None;
            return;
        }
        let grouped = SelectionChanges::new(changes);
        let mut edited = BTreeMap::<NodeId, Vec<NodeId>>::new();
        for change in &changes.live {
            test_count!(COMMIT_VISITS);
            if (change.list_rows || change.children) && state.lists.contains(&change.id) {
                test_count!(CANDIDATE_INSERTS);
                edited.entry(change.id).or_default();
                // A windowed mount answer can rebind unchanged identities without a
                // splice or a hidden invalidation; its mounted-only visibility must reset.
                if config(tree, change.id).is_some_and(|config| config.windowed)
                    || (change.children
                        && grouped
                            .splices
                            .get(&change.id)
                            .is_none_or(|splices| splices.is_empty()))
                {
                    test_count!(CANDIDATE_INSERTS);
                    rebuild.insert(change.id);
                }
            }
            // Inserted/moved rows are read from splice ranges below; only an
            // existing row's visibility patch needs a parent lookup here.
            if change.hidden
                && !change.created
                && let Some(node) = selection_node(tree, change.id)
                && let Some(parent) = node.parent()
                && state.lists.contains(&parent.id())
            {
                test_count!(CANDIDATE_INSERTS);
                edited.entry(parent.id()).or_default().push(change.id);
            }
        }
        if rebuild.is_empty() && edited.is_empty() {
            return;
        }
        for (list, rows) in edited {
            if rebuild.contains(&list) {
                continue;
            }
            let splices: Vec<_> = grouped
                .splices
                .get(&list)
                .into_iter()
                .flat_map(|splices| splices.iter())
                .map(|splice| Splice {
                    at: splice.at,
                    remove: splice.remove,
                    insert: splice.insert,
                })
                .collect();
            // Metadata describes final coordinates, whereas splices renumber old
            // exclusions. A stationary metadata declaration requires a fresh union.
            if !splices.is_empty()
                && config(tree, list)
                    .is_some_and(|config| !config.row_metadata.entries().is_empty())
            {
                rebuild.insert(list);
                continue;
            }
            let items = state
                .items
                .get_mut(&list)
                .unwrap_or_else(|| unreachable!("registered lists own item ranks"));
            let old = self.list_indices.get(list);
            if !edit_selection_index(
                items,
                tree,
                list,
                ChangedRows {
                    visibility: rows,
                    edges: grouped.edges.get(&list).map_or(&[], Vec::as_slice),
                },
                &splices,
                old,
                self.lists.windowed.contains_key(&list),
            ) {
                rebuild.insert(list);
            }
        }
        for list in rebuild {
            test_count!(INDEX_WORK);
            state.items.insert(list, selection_index(tree, list));
        }
    }

    fn register_selectable_lists(&mut self, tree: &Tree, changes: &ChangeSet) -> BTreeSet<NodeId> {
        let mut rebuild = match self.pointer_selection.as_mut() {
            Some(state) => std::mem::take(&mut state.moved),
            None => BTreeSet::new(),
        };
        for change in &changes.live {
            // Core marks row-space initialization as `list`, including creations
            // that declare selection. Plain creations need no identity lookup.
            if !change.list {
                continue;
            }
            if config(tree, change.id).is_some_and(|config| config.selection.is_some()) {
                self.pointer_selection
                    .get_or_insert_default()
                    .lists
                    .insert(change.id);
                test_count!(CANDIDATE_INSERTS);
                rebuild.insert(change.id);
            } else if change.list
                && let Some(state) = self.pointer_selection.as_mut()
            {
                state.lists.remove(&change.id);
                state.items.remove(&change.id);
            }
        }
        rebuild
    }

    /// Registers selectable `list`, which another window's renderer kept until the commit
    /// about to be applied moved it here; `refresh_selectable_lists` then indexes its
    /// items, as no change of the commit need name the list.
    pub(super) fn adopt_selectable_list(&mut self, list: NodeId) {
        let state = self.pointer_selection.get_or_insert_default();
        state.lists.insert(list);
        state.moved.insert(list);
    }

    /// Handles list-owned keys out of line; descendants retain their own keys.
    #[inline(never)]
    pub(super) fn key_list_selection(
        &mut self,
        tree: &mut Tree,
        name: &str,
        modifiers: dekto_core::Modifiers,
    ) -> bool {
        if self.focus.inactive
            || self.menu_scope().is_some()
            || modifiers.alt
            || modifiers.control
            || modifiers.function
        {
            return false;
        }
        let Some(list) = self.focus.target else {
            return false;
        };
        let Some(config) = config(tree, list) else {
            return false;
        };
        let Some(policy) = config.selection else {
            return false;
        };
        if modifiers.platform {
            if name != "a" || modifiers.shift || policy.mode != SelectionMode::Multiple {
                return false;
            }
            self.select_all_rows(tree, list);
            return true;
        }
        if matches!(name, "home" | "end" | "pageup" | "pagedown") {
            self.focus.cancel_reveal();
            self.scroll_selection_list(tree, list, name);
            return true;
        }
        let after = match (config.axis, name) {
            (dekto_core::ListAxis::Vertical, "down")
            | (dekto_core::ListAxis::Horizontal, "right") => true,
            (dekto_core::ListAxis::Vertical, "up") | (dekto_core::ListAxis::Horizontal, "left") => {
                false
            }
            _ => return false,
        };
        self.move_selection_cursor(
            tree,
            list,
            after,
            modifiers.shift && policy.mode == SelectionMode::Multiple,
        );
        true
    }

    /// Whether a logical cursor names a shown item, including a native placeholder.
    pub(super) fn selection_cursor_item(&self, list: NodeId, index: u32) -> bool {
        let items = self
            .pointer_selection
            .as_ref()
            .and_then(|state| state.items.get(&list))
            .unwrap_or_else(|| unreachable!("resolved selectable lists retain their item index"));
        items
            .row_info(LogicalRow(index))
            .unwrap_or_else(|_| {
                unreachable!("core selection cursors are bounded by the logical row count")
            })
            .visible
    }

    /// Moves an explicit list with the same item index and reveal policy as focused lists.
    pub(super) fn move_selection_cursor(
        &mut self,
        tree: &mut Tree,
        list: NodeId,
        after: bool,
        extend: bool,
    ) {
        let selection = tree
            .list_selection(list)
            .unwrap_or_else(|| unreachable!("selectable list"));
        let items = self
            .pointer_selection
            .as_ref()
            .and_then(|state| state.items.get(&list))
            .unwrap_or_else(|| unreachable!("enabled lists retain their item index"));
        let Some(index) = cursor_neighbor(items, selection.cursor(), after) else {
            return;
        };
        let anchor = selection.anchor().filter(|anchor| {
            items
                .row_info(LogicalRow(*anchor))
                .is_ok_and(|info| info.visible)
        });
        let extending = extend && anchor.is_some();
        let rows_revision = tree
            .list_rows(list)
            .map_or(0, dekto_core::ListRowsState::revision);
        let revision = selection.revision();
        let base = if extending {
            self.extension_base(list, revision, rows_revision, selection.ranges())
        } else {
            Vec::new()
        };
        let anchor = if extending {
            anchor.unwrap_or(index)
        } else {
            index
        };
        let ranges = union(
            &base,
            SelectionRange {
                start: anchor.min(index),
                count: anchor.abs_diff(index) + 1,
            },
        );
        self.cancel_selection_press();
        self.replace_selection(tree, list, ranges, Some(anchor), Some(index));
        if let Some(state) = self.pointer_selection.as_mut() {
            state.extension = extending.then(|| Extension {
                list,
                rows_revision,
                base,
                revision: tree
                    .list_selection(list)
                    .map_or(revision, dekto_core::ListSelection::revision),
            });
        }
        self.focus.cancel_reveal();
        self.reveal_selection_cursor(tree, list, LogicalRow(index));
    }

    fn select_all_rows(&mut self, tree: &mut Tree, list: NodeId) {
        let count = tree
            .list_rows(list)
            .map_or(0, dekto_core::ListRowsState::count);
        let ranges = if count == 0 {
            Vec::new()
        } else {
            vec![SelectionRange { start: 0, count }]
        };
        let selection = tree
            .list_selection(list)
            .unwrap_or_else(|| unreachable!("selectable list"));
        let anchor = selection.anchor();
        let cursor = selection.cursor();
        self.cancel_selection_press();
        if let Some(state) = self.pointer_selection.as_mut() {
            state.extension = None;
        }
        self.replace_selection(tree, list, ranges, anchor, cursor);
    }

    /// Queues final core snapshots before the batch derives focus events.
    pub(crate) fn post_selection_events(&mut self, changes: &ChangeSet) {
        for event in &changes.selection_events {
            self.focus.post(event.clone());
        }
    }

    /// Discards a deferred collapse without changing the retained selection.
    pub(super) fn cancel_selection_press(&mut self) {
        if let Some(state) = self.pointer_selection.as_mut() {
            state.deferred = None;
            state.combobox_press = None;
        }
    }

    /// Applies primary-press selection policy when this renderer has selectable lists.
    /// The press walk cancelled any earlier list-selection press before it began.
    pub(super) fn press_list_selection(&mut self, tree: &mut Tree, press: &MouseDownEvent) {
        if self.pointer_selection.is_some() {
            self.select_pointer(tree, press);
        }
    }

    /// Whether the window is key by the time `press` arrives. `AppKit` makes a window behind
    /// key before it gives it a first click, but GPUI passes the notice of that on in a task,
    /// after the click. One with Command held leaves the window where it is.
    pub(super) fn press_in_key_window(&self, press: &MouseDownEvent) -> bool {
        !self.focus.inactive || (press.first_mouse && !press.modifiers.platform)
    }

    #[cold]
    #[inline(never)]
    fn select_pointer(&mut self, tree: &mut Tree, press: &MouseDownEvent) {
        let &MouseDownEvent {
            position,
            modifiers,
            click_count: clicks,
            ..
        } = press;
        if modifiers.control || (self.focus.inactive && !press.first_mouse) {
            return;
        }
        if !self.press_in_key_window(press) {
            self.select_behind(tree, position);
            return;
        }
        let Some((list, row)) = self.list_press_target(tree, position, true) else {
            return;
        };
        let Some(policy) = config(tree, list).and_then(|config| config.selection) else {
            return;
        };
        let hit = self.hits.hover_target(position);
        if self.pointer_focus_target(tree, hit) == PointerFocus::Unclaimed
            && self.eligible(tree, list)
        {
            self.pointer_focus(tree, Some(list));
        }
        let Some(row) = row else {
            if policy.allow_empty {
                self.replace_selection(tree, list, Vec::new(), None, None);
            }
            if let Some(state) = self.pointer_selection.as_mut() {
                state.extension = None;
            }
            return;
        };
        let Some(index) = self.selection_item(tree, list, row) else {
            return;
        };
        if self
            .combobox_shown()
            .is_some_and(|popup| popup.list == list)
        {
            self.replace_selection(
                tree,
                list,
                vec![SelectionRange {
                    start: index,
                    count: 1,
                }],
                Some(index),
                Some(index),
            );
            let state = self.pointer_selection.as_mut().unwrap_or_else(|| {
                unreachable!("a selectable row press belongs to the registered selection state")
            });
            state.combobox_press = Some(RowPress {
                list,
                row,
                index,
                policy,
            });
            return;
        }
        self.select_item(
            tree,
            RowPress {
                list,
                row,
                index,
                policy,
            },
            modifiers,
            clicks,
        );
    }

    /// A Command-click at `position` in a window that stays behind. As in an `NSTableView`
    /// there, it selects the row alone if that is not selected, and else changes nothing.
    fn select_behind(&mut self, tree: &mut Tree, position: Point<Pixels>) {
        let Some((list, Some(row))) = self.list_press_target(tree, position, true) else {
            return;
        };
        let Some(index) = self.selection_item(tree, list, row) else {
            return;
        };
        if tree
            .list_selection(list)
            .is_none_or(|selection| selection.contains(index))
        {
            return;
        }
        let only = SelectionRange {
            start: index,
            count: 1,
        };
        self.replace_selection(tree, list, vec![only], Some(index), Some(index));
    }

    /// Real moves track mounted item rows without requesting scroll reveal.
    pub(super) fn hover_combobox_row(&mut self, tree: &mut Tree, position: Point<Pixels>) -> bool {
        let Some(popup) = self.combobox_shown().filter(|_| !self.focus.inactive) else {
            return false;
        };
        let Some((list, Some(row))) = self.list_press_target(tree, position, true) else {
            return false;
        };
        if list != popup.list {
            return false;
        }
        let Some(index) = self.selection_item(tree, list, row) else {
            return false;
        };
        self.replace_selection(
            tree,
            list,
            vec![SelectionRange {
                start: index,
                count: 1,
            }],
            Some(index),
            Some(index),
        )
    }

    fn select_item(
        &mut self,
        tree: &mut Tree,
        press: RowPress,
        modifiers: gpui::Modifiers,
        clicks: usize,
    ) {
        let RowPress {
            list,
            row,
            index,
            policy,
        } = press;
        let Some(selection) = tree.list_selection(list) else {
            unreachable!("selectable lists own selection state");
        };
        let revision = selection.revision();
        let Some(rows_revision) = tree
            .list_rows(list)
            .map(dekto_core::ListRowsState::revision)
        else {
            return;
        };
        let multiple = policy.mode == SelectionMode::Multiple;
        let anchor = selection.anchor().filter(|index| {
            self.selected_item_count(
                tree,
                list,
                &[SelectionRange {
                    start: *index,
                    count: 1,
                }],
            ) > 0
        });
        let extending = multiple && modifiers.shift && anchor.is_some();
        let base = if extending {
            self.extension_base(list, revision, rows_revision, selection.ranges())
        } else {
            if let Some(state) = self.pointer_selection.as_mut() {
                state.extension = None;
            }
            selection.ranges().to_vec()
        };
        if !modifiers.platform
            && !modifiers.shift
            && clicks < 2
            && selection.contains(index)
            && self.selected_item_count(tree, list, selection.ranges()) > 1
        {
            if let Some(state) = self.pointer_selection.as_mut() {
                state.deferred = Some(Deferred {
                    list,
                    row,
                    revision,
                    rows_revision,
                });
            }
            return;
        }
        let (ranges, new_anchor) = if extending {
            let anchor = anchor.unwrap_or(index);
            (
                union(
                    &base,
                    SelectionRange {
                        start: anchor.min(index),
                        count: anchor.abs_diff(index) + 1,
                    },
                ),
                anchor,
            )
        } else if multiple && modifiers.platform {
            (toggle(&base, index), index)
        } else {
            (
                vec![SelectionRange {
                    start: index,
                    count: 1,
                }],
                index,
            )
        };
        if policy.allow_empty || self.selected_item_count(tree, list, &ranges) > 0 {
            self.replace_selection(tree, list, ranges, Some(new_anchor), Some(index));
        }
        if extending && let Some(state) = self.pointer_selection.as_mut() {
            state.extension = Some(Extension {
                list,
                revision: tree
                    .list_selection(list)
                    .map_or(revision, dekto_core::ListSelection::revision),
                rows_revision,
                base,
            });
        }
        if clicks == 2 {
            self.focus.post(Event {
                node: list,
                kind: EventKind::RowAction(RowAction { row, index }),
            });
        }
    }

    fn visible_before(&self, list: NodeId, row: u32) -> u64 {
        if let Some(state) = self.lists.windowed.get(&list) {
            return u64::from(if row == state.rows.count() {
                state.rows.visible_count()
            } else {
                state
                    .rows
                    .rank(super::list_logical::LogicalRow(row))
                    .unwrap_or_else(|_| {
                        unreachable!("selection endpoints are within the logical row space")
                    })
            });
        }
        let index = self.list_indices.get(list);
        index.prefix(row as usize) as u64
    }

    fn selected_item_count(&self, tree: &Tree, list: NodeId, ranges: &[SelectionRange]) -> u64 {
        let entries = config(tree, list)
            .unwrap_or_else(|| unreachable!("a hit list owns its configuration"))
            .row_metadata
            .entries();
        ranges
            .iter()
            .map(|range| {
                let end = range.start + range.count;
                let mut count =
                    self.visible_before(list, end) - self.visible_before(list, range.start);
                let first = entries.partition_point(|entry| entry.index() < range.start);
                for entry in entries
                    .iter()
                    .skip(first)
                    .take_while(|entry| entry.index() < end)
                {
                    if entry.kind() != dekto_core::ListRowKind::Item {
                        count -= self.visible_before(list, entry.index() + 1)
                            - self.visible_before(list, entry.index());
                    }
                }
                count
            })
            .sum()
    }

    fn extension_base(
        &self,
        list: NodeId,
        revision: u64,
        rows_revision: u64,
        fallback: &[SelectionRange],
    ) -> Vec<SelectionRange> {
        self.pointer_selection
            .as_ref()
            .and_then(|state| state.extension.as_ref())
            .filter(|extension| {
                extension.list == list
                    && extension.revision == revision
                    && extension.rows_revision == rows_revision
            })
            .map_or_else(|| fallback.to_vec(), |extension| extension.base.clone())
    }

    fn selection_item(&self, tree: &Tree, list: NodeId, row: NodeId) -> Option<u32> {
        if !self.shown(tree, row) || tree.get(row)?.parent()?.id() != list {
            return None;
        }
        let index = self.list_row_index(list, row)?;
        let entries = config(tree, list)?.row_metadata.entries();
        entries
            .binary_search_by_key(&index, |entry| entry.index())
            .ok()
            .and_then(|position| entries.get(position))
            .is_none_or(|entry| entry.kind() == dekto_core::ListRowKind::Item)
            .then_some(index)
    }

    /// Collapses a still-valid deferred press only on an eligible primary release.
    pub(super) fn release_list_selection(
        &mut self,
        tree: &mut Tree,
        position: Point<Pixels>,
        primary: bool,
    ) {
        let pressed = self
            .pointer_selection
            .as_mut()
            .and_then(|state| state.combobox_press.take());
        if let Some(pressed) = pressed {
            let Some(popup) = self
                .combobox_shown()
                .filter(|popup| primary && !self.focus.inactive && popup.list == pressed.list)
            else {
                return;
            };
            // AppKit ends the popup's tracking on a release outside it: no commit, and
            // the popup closes. A release on another row inside it only commits nothing.
            if !self.popover_contains(popup.popover, position) {
                self.dismiss_passive(popup.popover);
                self.comboboxes.link = None;
                return;
            }
            if self.list_press_target(tree, position, true)
                == Some((pressed.list, Some(pressed.row)))
                && self.selection_item(tree, pressed.list, pressed.row) == Some(pressed.index)
            {
                self.focus.post(Event {
                    node: pressed.list,
                    kind: EventKind::RowAction(RowAction {
                        row: pressed.row,
                        index: pressed.index,
                    }),
                });
                self.dismiss_passive(popup.popover);
                self.comboboxes.link = None;
            }
            return;
        }
        let Some(deferred) = self
            .pointer_selection
            .as_mut()
            .and_then(|state| state.deferred.take())
        else {
            return;
        };
        // A window that stops being key cancelled it; one a first click has just brought
        // forward may not have heard that it is key.
        if !primary
            || tree
                .list_selection(deferred.list)
                .is_none_or(|selection| selection.revision() != deferred.revision)
            || tree
                .list_rows(deferred.list)
                .is_none_or(|rows| rows.revision() != deferred.rows_revision)
            || self.list_press_target(tree, position, true)
                != Some((deferred.list, Some(deferred.row)))
        {
            return;
        }
        if let Some(index) = self.selection_item(tree, deferred.list, deferred.row) {
            self.replace_selection(
                tree,
                deferred.list,
                vec![SelectionRange {
                    start: index,
                    count: 1,
                }],
                Some(index),
                Some(index),
            );
        }
    }

    /// The one native selection entry point for pointer, keyboard and assistive
    /// Click: replaces `list`'s selection through `Tree::select_rows` and, when that
    /// changed it, marks the accessibility snapshot stale and posts the snapshot
    /// (`sync: false`). Returns whether the selection changed. A refusal (exhausted
    /// revision or full aggregate range budget) keeps the selection and posts nothing.
    pub(super) fn replace_selection(
        &mut self,
        tree: &mut Tree,
        list: NodeId,
        ranges: Vec<SelectionRange>,
        anchor: Option<u32>,
        cursor: Option<u32>,
    ) -> bool {
        if tree.select_rows(list, ranges.into_boxed_slice(), anchor, cursor) != Ok(true) {
            return false;
        }
        self.a11y_selection_changed();
        let (Some(selection), Some(rows)) = (tree.list_selection(list), tree.list_rows(list))
        else {
            unreachable!("native selection changed a live declared list");
        };
        self.focus.post(Event {
            node: list,
            kind: EventKind::SelectionChange(Box::new(selection.snapshot(rows.revision(), false))),
        });
        true
    }
}

fn edit_selection_index(
    items: &mut LogicalRows,
    tree: &Tree,
    list: NodeId,
    changes: ChangedRows<'_>,
    splices: &[Splice],
    old: &super::list::RowIndex,
    windowed: bool,
) -> bool {
    let map = items
        .splice_map(splices)
        .unwrap_or_else(|_| unreachable!("core validates list splices"));
    let survivors = SurvivorMap::new(&map, splices);
    let mut positions = BTreeMap::new();
    // Moves within one parent need not invalidate the row itself. Splice insertion
    // ranges, rather than row flags, are authoritative for their final visibility.
    let mut collapses = if windowed {
        Vec::new()
    } else {
        let Some(collapses) =
            inserted_visibility(tree, list, old, &survivors, splices, changes.edges)
        else {
            return false;
        };
        collapses
    };
    for row in changes.visibility {
        let index = windowed.then_some(()).map_or_else(
            || changed_row_position(tree, row, old, &survivors, &mut positions),
            |()| {
                let slot = old
                    .core_position(row)
                    .unwrap_or_else(|| unreachable!("mounted row"));
                let mut remaining = row_u32(slot);
                let declaration = tree
                    .list_rows(list)
                    .unwrap_or_else(|| unreachable!("row declaration"));
                let mut logical = None;
                for run in declaration.mounted() {
                    if remaining < run.count {
                        logical = Some(run.start + remaining);
                        break;
                    }
                    remaining -= run.count;
                }
                logical
            },
        );
        let Some(index) = index.filter(|index| *index < map.new_count()) else {
            return false;
        };
        let hidden = props(tree.get(row).unwrap_or_else(|| unreachable!("live row")))
            .is_some_and(|props| props.hidden);
        let nonitem = config(tree, list).is_some_and(|config| {
            config
                .row_metadata
                .entries()
                .binary_search_by_key(&index, |entry| entry.index())
                .is_ok_and(|position| {
                    config
                        .row_metadata
                        .entries()
                        .get(position)
                        .is_some_and(|entry| entry.kind() != dekto_core::ListRowKind::Item)
                })
        });
        collapses.push((LogicalRow(index), hidden || nonitem));
    }
    collapses.sort_unstable_by_key(|(row, _)| *row);
    collapses.dedup_by_key(|(row, _)| *row);
    test_count!(INDEX_WORK);
    items
        .splice_local(splices)
        .unwrap_or_else(|_| unreachable!("core validates list splices"));
    items
        .set_collapsed_many(collapses)
        .unwrap_or_else(|_| unreachable!("live row positions are bounded"));
    true
}

// Selection needs survivor membership, not removal neighbours. SpliceMap's
// removed-row query can walk touching hunks; exclude removals by binary search
// first so changed edges and visibility patches cannot multiply splice work.
struct SurvivorMap<'a> {
    map: &'a SpliceMap,
    removed: Vec<std::ops::Range<u32>>,
}

impl<'a> SurvivorMap<'a> {
    fn new(map: &'a SpliceMap, splices: &[Splice]) -> Self {
        let mut removed = Vec::new();
        let mut old_cursor = 0;
        let mut new_cursor = 0;
        for splice in splices {
            let old_at = old_cursor + (splice.at - new_cursor);
            if splice.remove > 0 {
                removed.push(old_at..old_at + splice.remove);
            }
            old_cursor = old_at + splice.remove;
            new_cursor = splice.at + splice.insert;
        }
        Self { map, removed }
    }

    fn position(&self, index: u32) -> Option<u32> {
        let candidate = self.removed.partition_point(|range| range.end <= index);
        if self
            .removed
            .get(candidate)
            .is_some_and(|range| range.contains(&index))
        {
            return None;
        }
        match self.map.map_row(LogicalRow(index)) {
            Mapped::Kept(row) => Some(row.0),
            Mapped::Removed { .. } => unreachable!("removed coordinates excluded above"),
        }
    }
}

fn inserted_visibility(
    tree: &Tree,
    list: NodeId,
    old: &super::list::RowIndex,
    survivors: &SurvivorMap<'_>,
    splices: &[Splice],
    edges: &[NodeId],
) -> Option<Vec<(LogicalRow, bool)>> {
    let map = survivors.map;
    let mut inserted = BTreeMap::new();
    let mut collapses = Vec::new();
    for splice in splices.iter().filter(|splice| splice.insert > 0) {
        let mut cursor = if let Some(previous) = splice.at.checked_sub(1) {
            let id = match map.origin(LogicalRow(previous)) {
                Origin::Survived(row) => old.logical_node(row)?,
                Origin::Inserted { .. } => *inserted.get(&previous)?,
            };
            let predecessor = tree.get(id)?;
            if predecessor.parent().map(NodeRef::id) != Some(list) {
                return None;
            }
            predecessor.next_sibling()
        } else {
            tree.get(list)
                .unwrap_or_else(|| unreachable!("live list"))
                .children()
                .next()
        };
        for index in splice.at..splice.at + splice.insert {
            let row = cursor?;
            if let Some(position) = old.core_position(row.id()) {
                let index = u32::try_from(position).ok()?;
                if index >= map.old_count() || survivors.position(index).is_some() {
                    return None;
                }
            }
            inserted.insert(index, row.id());
            collapses.push((
                LogicalRow(index),
                props(row).is_some_and(|props| props.hidden),
            ));
            cursor = row.next_sibling();
        }
    }
    // A same-parent move has no parent invalidation. Core records the touched
    // sibling edges, including neighbours, even when row identity survives.
    // Check those final edges against the splice map without walking survivors.
    let inserted_positions: NodeMap<_> = inserted
        .into_iter()
        .map(|(index, id)| (id, index))
        .collect();
    let position_of = |id| {
        inserted_positions.get(&id).copied().or_else(|| {
            let position = u32::try_from(old.core_position(id)?).ok()?;
            survivors.position(position)
        })
    };
    for &id in edges {
        test_count!(COMMIT_VISITS);
        let position = position_of(id);
        let node = tree
            .get(id)
            .filter(|node| node.parent().map(NodeRef::id) == Some(list));
        let Some(node) = node else {
            if position.is_some() {
                return None;
            }
            continue;
        };
        let position = position?;
        let previous = node
            .previous_sibling()
            .and_then(|node| position_of(node.id()));
        let next = node.next_sibling().and_then(|node| position_of(node.id()));
        if previous != position.checked_sub(1)
            || next != (position + 1 < map.new_count()).then_some(position + 1)
        {
            return None;
        }
    }
    Some(collapses)
}

// The old mounted index and the splice map locate surviving rows without updating
// every sibling's coordinate. Newly inserted runs walk forward once: memoized suffix
// positions bound total work by changed rows, even for a reversed invalidation order.
fn changed_row_position(
    tree: &Tree,
    row: NodeId,
    old: &super::list::RowIndex,
    survivors: &SurvivorMap<'_>,
    positions: &mut BTreeMap<NodeId, u32>,
) -> Option<u32> {
    let map = survivors.map;
    let mut pending = Vec::new();
    let mut cursor = Some(row);
    let mut position = loop {
        let Some(id) = cursor else {
            break map.new_count();
        };
        if let Some(position) = positions.get(&id) {
            break *position;
        }
        if let Some(index) = old.core_position(id)
            && let Some(index) = survivors.position(row_u32(index))
        {
            break index;
        }
        pending.push(id);
        cursor = tree.get(id)?.next_sibling().map(NodeRef::id);
    };
    for id in pending.into_iter().rev() {
        position = position.checked_sub(1)?;
        positions.insert(id, position);
    }
    Some(position)
}

#[cfg(test)]
thread_local! {
    static TREE_LOOKUPS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    static CANDIDATE_INSERTS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    static COMMIT_VISITS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    static INDEX_WORK: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

fn cursor_neighbor(items: &LogicalRows, cursor: Option<u32>, after: bool) -> Option<u32> {
    let rank = if let Some(cursor) = cursor {
        let rank = items
            .rank(LogicalRow(cursor))
            .unwrap_or_else(|_| unreachable!("core cursor is bounded"));
        if after {
            Some(
                rank + u32::from(
                    items
                        .row_info(LogicalRow(cursor))
                        .is_ok_and(|info| info.visible),
                ),
            )
        } else {
            rank.checked_sub(1)
        }
    } else if after {
        Some(0)
    } else {
        items.visible_count().checked_sub(1)
    };
    rank.and_then(|rank| items.select(rank)).map(|row| row.0)
}

fn union(ranges: &[SelectionRange], added: SelectionRange) -> Vec<SelectionRange> {
    let mut result = Vec::<SelectionRange>::with_capacity(ranges.len() + 1);
    let split = ranges.partition_point(|range| range.start < added.start);
    for range in ranges
        .iter()
        .take(split)
        .chain(std::iter::once(&added))
        .chain(ranges.iter().skip(split))
    {
        if let Some(last) = result
            .last_mut()
            .filter(|last| last.start + last.count >= range.start)
        {
            last.count = (last.start + last.count).max(range.start + range.count) - last.start;
        } else {
            result.push(*range);
        }
    }
    result
}

fn toggle(ranges: &[SelectionRange], index: u32) -> Vec<SelectionRange> {
    if !ranges
        .iter()
        .any(|range| index >= range.start && index - range.start < range.count)
    {
        return union(
            ranges,
            SelectionRange {
                start: index,
                count: 1,
            },
        );
    }
    let mut result = Vec::with_capacity(ranges.len() + 1);
    for range in ranges {
        let end = range.start + range.count;
        if index < range.start || index >= end {
            result.push(*range);
            continue;
        }
        if index > range.start {
            result.push(SelectionRange {
                start: range.start,
                count: index - range.start,
            });
        }
        if index + 1 < end {
            result.push(SelectionRange {
                start: index + 1,
                count: end - index - 1,
            });
        }
    }
    result
}

// This sparse retained rank index shares LogicalRows' bounded prefix/select machinery.
// Placeholders are items unless metadata excludes them; hidden state is mounted-only,
// matching the layout index's rebind policy. No key rebuilds or walks logical rows.
fn selection_index(tree: &Tree, list: NodeId) -> LogicalRows {
    let declaration = tree
        .list_rows(list)
        .unwrap_or_else(|| unreachable!("selectable row space"));
    let config = config(tree, list).unwrap_or_else(|| unreachable!("selectable configuration"));
    let mut items = LogicalRows::new(declaration.count(), 1.0)
        .unwrap_or_else(|_| unreachable!("core bounds logical counts"));
    let mut excluded: Vec<_> = config
        .row_metadata
        .entries()
        .iter()
        .filter(|entry| entry.kind() != dekto_core::ListRowKind::Item)
        .map(|entry| entry.index())
        .collect();
    let logical = declaration
        .mounted()
        .iter()
        .flat_map(|run| run.start..run.start + run.count);
    for (index, node) in logical.zip(
        tree.get(list)
            .unwrap_or_else(|| unreachable!("live list"))
            .children(),
    ) {
        if props(node).is_some_and(|props| props.hidden) {
            excluded.push(index);
        }
    }
    excluded.sort_unstable();
    excluded.dedup();
    items
        .set_collapsed_many(excluded.into_iter().map(|index| (LogicalRow(index), true)))
        .unwrap_or_else(|_| unreachable!("sorted bounded metadata and mounted rows"));
    items
}

#[cfg(test)]
#[path = "../tests/list_selection_index.rs"]
mod tests;

impl Renderer {
    /// Only declared selectable lists need paint preparation; plain lists pay no scan.
    pub(super) fn selectable_lists(&self) -> impl Iterator<Item = NodeId> + '_ {
        self.pointer_selection
            .iter()
            .flat_map(|state| state.lists.iter().copied())
    }

    /// Emphasis follows retained focus, including focus in a row's controls.
    pub(super) fn list_emphasized(&self, tree: &Tree, list: NodeId) -> bool {
        !self.focus.inactive
            && self.selection_look.surface_focused
            && (self
                .combobox_shown()
                .is_some_and(|popup| popup.list == list)
                || self.focus_within(tree, list))
    }

    /// Retained focus is on `owner` or a descendant. O(depth of the focus target).
    fn focus_within(&self, tree: &Tree, owner: NodeId) -> bool {
        self.focus
            .target
            .and_then(|target| tree.get(target))
            .is_some_and(|node| {
                std::iter::successors(Some(node), |node| node.parent())
                    .any(|ancestor| ancestor.id() == owner)
            })
    }

    /// Whether `owner`'s selected rows show their `selected_style`, before the per-row
    /// selection test: an emphasized list, or a focus group that holds retained focus
    /// in the active window while the surface holds GPUI focus.
    fn owner_emphasized(&self, tree: &Tree, owner: RowOwner) -> bool {
        match owner {
            RowOwner::List(list) => self.list_emphasized(tree, list),
            RowOwner::Group(group) => {
                !self.focus.inactive
                    && self.selection_look.surface_focused
                    && self.focus_within(tree, group)
            }
        }
    }

    /// Leaves the row of `node`, which declares `selected_style` and which the commit about
    /// to be applied moved here from another window, to `commit_selection_styles`.
    pub(super) fn adopt_selected_style(&mut self, node: NodeRef<'_>) {
        let styles = &mut self.interaction.selection_styles;
        styles.declared = true;
        styles
            .adopted
            .extend(selected_row(node).map(|(row, _)| row.id()));
    }

    /// Rebuilds overlay ownership only for rows touched by a commit. Stored ancestor
    /// paths find the old row when a subtree moved or was destroyed.
    pub(super) fn commit_selection_styles(&mut self, tree: &Tree, changes: &ChangeSet) {
        if !self.interaction.selection_styles.declared {
            // Until some node declares the overlay no row can exist, so nothing else
            // here has work to do.
            if !changes.live.iter().any(|change| {
                change.selected_style() || (change.created && declares(tree, change.id))
            }) {
                return;
            }
            self.interaction.selection_styles.declared = true;
        }
        let mut touched = std::mem::take(&mut self.interaction.selection_styles.adopted);
        let structural: NodeSet = changes
            .live
            .iter()
            .filter(|change| change.parent || change.hidden || change.list || change.focus_group())
            .map(|change| change.id)
            .chain(changes.destroyed.iter().copied())
            .collect();
        let modified_ids: NodeSet = changes
            .live
            .iter()
            .map(|change| change.id)
            .chain(changes.destroyed.iter().copied())
            .collect();
        for (&row, entry) in &self.interaction.selection_styles.rows {
            if modified_ids.contains(&row)
                || structural.contains(&entry.owner.id())
                || entry.nodes.iter().any(|node| {
                    modified_ids.contains(&node.id)
                        || node
                            .ancestors
                            .iter()
                            .any(|ancestor| structural.contains(ancestor))
                })
            {
                touched.insert(row);
            }
        }
        for change in &changes.live {
            if (change.selected_style()
                || (change.created && declares(tree, change.id))
                || (!change.created && (change.parent || change.hidden)))
                && let Some((row, _)) = tree.get(change.id).and_then(selected_row)
            {
                touched.insert(row.id());
            }
            // A cell's own accessibility `selected` state decides its group row.
            if change.accessibility
                && let Some(cell) = tree.get(change.id)
                && cell
                    .parent()
                    .and_then(props)
                    .is_some_and(|props| props.focus_group.is_some())
            {
                touched.insert(cell.id());
            }
            if change.list
                && let Some(list) = tree.get(change.id)
                && props(list)
                    .and_then(|props| props.list.as_ref())
                    .is_some_and(|config| config.selection.is_some())
            {
                touched.extend(list.children().map(NodeRef::id));
            }
            // A new group owns its children, a former one releases them. Rare: the
            // declaration is fixed in practice, so O(children) here is bounded by it.
            if change.focus_group()
                && let Some(group) = tree.get(change.id)
            {
                touched.extend(group.children().map(NodeRef::id));
            }
        }
        let mut pending = super::Pending::default();
        let mut effect = super::interaction::Effect::default();
        for row in touched {
            // A rebuilt row starts unselected, so its owner's next sync must revisit it.
            // Other owners keep their stamps: a touched cell of one focus group never
            // makes a list re-check its rows.
            if let Some(old) = self.interaction.selection_styles.rows.remove(&row) {
                self.interaction
                    .selection_styles
                    .observed
                    .remove(&old.owner);
                for entry in old.nodes {
                    if self.interaction.selection_styles.active.remove(&entry.id)
                        && let Some(node) = tree.get(entry.id)
                    {
                        self.restyle_overlay(node, &entry.style, &mut pending, &mut effect);
                    }
                }
            }
            if let Some(entry) = self.selection_style_row(tree, row) {
                self.interaction
                    .selection_styles
                    .observed
                    .remove(&entry.owner);
                self.interaction.selection_styles.rows.insert(row, entry);
            }
        }
        self.interaction.selection_styles.owners = self
            .interaction
            .selection_styles
            .rows
            .values()
            .map(|row| row.owner)
            .collect();
        self.settle(tree, &pending, &mut effect);
    }

    fn selection_style_row(&self, tree: &Tree, row: NodeId) -> Option<super::nodes::SelectionRow> {
        let (node, owner) = tree.get(row).and_then(owned_row)?;
        if let RowOwner::List(list) = owner {
            config(tree, list)?.selection.as_ref()?;
            self.list_row_index(list, row)?;
        }
        let mut nodes = Vec::new();
        let mut stack = vec![node];
        while let Some(descendant) = stack.pop() {
            let declared = props(descendant);
            if let Some(style) = declared.and_then(|props| props.selected_style.style()) {
                nodes.push(super::nodes::SelectedNode {
                    id: descendant.id(),
                    ancestors: std::iter::successors(Some(descendant), |node| node.parent())
                        .map(NodeRef::id)
                        .collect(),
                    style: style.clone(),
                });
            }
            // Descendants of a nested list or focus group have their own nearest row.
            if declared.is_none_or(|props| props.list.is_none() && props.focus_group.is_none()) {
                stack.extend(descendant.children());
            }
        }
        (!nodes.is_empty()).then_some(super::nodes::SelectionRow {
            owner,
            nodes,
            selected: false,
        })
    }

    /// Whether `row`'s overlays apply now: emphasis already checked by the caller.
    fn row_selected(&self, tree: &Tree, row: NodeId, owner: RowOwner) -> bool {
        match owner {
            RowOwner::List(list) => {
                self.selection_item(tree, list, row).is_some()
                    && self.list_row_index(list, row).is_some_and(|index| {
                        tree.list_selection(list)
                            .is_some_and(|selection| selection.contains(index))
                    })
            }
            RowOwner::Group(_) => tree
                .get(row)
                .and_then(props)
                .and_then(|props| props.accessibility.as_deref())
                .is_some_and(|accessibility| accessibility.state.selected == Some(true)),
        }
    }

    /// Quiet frames compare owner state only; only nodes whose row changed are restyled.
    /// No node without an overlay occupies the table or incurs an activity lookup.
    #[inline(never)]
    pub(super) fn sync_selection_styles(&mut self, tree: &Tree) {
        if self.interaction.selection_styles.rows.is_empty() {
            return;
        }
        let mut stamps = Vec::new();
        for &owner in &self.interaction.selection_styles.owners {
            // A group's selection changes only through commits, which clear the stamps.
            let stamp = match owner {
                RowOwner::List(list) => super::nodes::SelectionStamp {
                    revision: tree
                        .list_selection(list)
                        .map_or(0, dekto_core::ListSelection::revision),
                    rows_revision: tree
                        .list_rows(list)
                        .map_or(0, dekto_core::ListRowsState::revision),
                    emphasized: self.owner_emphasized(tree, owner),
                },
                RowOwner::Group(_) => super::nodes::SelectionStamp {
                    revision: 0,
                    rows_revision: 0,
                    emphasized: self.owner_emphasized(tree, owner),
                },
            };
            if self.interaction.selection_styles.observed.get(&owner) != Some(&stamp) {
                stamps.push((owner, stamp));
            }
        }
        if stamps.is_empty() {
            return;
        }
        let emphasis: BTreeMap<_, _> = stamps
            .iter()
            .map(|(owner, stamp)| (*owner, stamp.emphasized))
            .collect();
        let mut changed = Vec::new();
        for (&row, entry) in &self.interaction.selection_styles.rows {
            let Some(&emphasized) = emphasis.get(&entry.owner) else {
                continue;
            };
            let selected = emphasized && self.row_selected(tree, row, entry.owner);
            if selected != entry.selected {
                changed.push((row, selected));
            }
        }
        self.interaction.selection_styles.observed.extend(stamps);
        let mut pending = super::Pending::default();
        let mut effect = super::interaction::Effect::default();
        for (row, selected) in changed {
            let entry = self
                .interaction
                .selection_styles
                .rows
                .get_mut(&row)
                .unwrap_or_else(|| unreachable!("collected row remains in table"));
            entry.selected = selected;
            let nodes: Vec<_> = entry.nodes.iter().map(|node| node.id).collect();
            for id in nodes {
                if selected {
                    self.interaction.selection_styles.active.insert(id);
                } else {
                    self.interaction.selection_styles.active.remove(&id);
                }
                self.restyle_state(
                    tree,
                    id,
                    crate::overlay::State::Selected,
                    &mut pending,
                    &mut effect,
                );
            }
        }
        self.recompute_cursors(tree);
        self.update_cursor();
        self.settle(tree, &pending, &mut effect);
    }
}

/// `id` exists and declares a `selected_style`.
fn declares(tree: &Tree, id: NodeId) -> bool {
    tree.get(id)
        .and_then(props)
        .is_some_and(|props| !props.selected_style.is_empty())
}

/// The nearest row at or above `node` and its owner: a child of a list, or a child
/// (cell) of a focus group, whichever is nearer.
fn selected_row(mut node: NodeRef<'_>) -> Option<(NodeRef<'_>, RowOwner)> {
    loop {
        if let Some(found) = owned_row(node) {
            return Some(found);
        }
        node = node.parent()?;
    }
}

/// `node` and its owner when its parent is a list or a focus group.
fn owned_row(node: NodeRef<'_>) -> Option<(NodeRef<'_>, RowOwner)> {
    let parent = node.parent()?;
    let declared = props(parent)?;
    if declared.list.is_some() {
        Some((node, RowOwner::List(parent.id())))
    } else if declared.focus_group.is_some() {
        Some((node, RowOwner::Group(parent.id())))
    } else {
        None
    }
}

#[cfg(test)]
#[path = "../tests/group_selected_style.rs"]
mod group_selected_style_tests;
