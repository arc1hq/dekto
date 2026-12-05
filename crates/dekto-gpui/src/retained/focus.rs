//! Native node focus behind one GPUI surface focus handle.
use super::nodes::Slot;
use super::{Pending, Renderer, interaction::Effect, props, role};
use crate::overlay::State;
use dekto_core::{
    Event, EventKind, FocusGroup, FocusGroupActivation, FocusGroupOrientation, Key, Modifiers,
    NodeId, NodeIdState, NodeMap, NodeRef, Props, Tree,
};
use std::collections::HashMap;

/// Separates the JS key name from the text used only by native type-ahead.
#[derive(Clone, Copy)]
struct KeyInput<'a> {
    name: &'a str,
    text: &'a str,
    modifiers: Modifiers,
}

/// Controls retain editing/value keys when embedded in menus.
fn is_editing_control(node: NodeRef<'_>) -> bool {
    matches!(
        node.kind(),
        dekto_core::NodeKind::Element(
            dekto_core::Kind::TextInput(_)
                | dekto_core::Kind::Slider(_)
                | dekto_core::Kind::Stepper(_)
        )
    )
}

/// Whether `node` is an editable single-line `TextInput` that does not declare itself
/// disabled. `AppKit` rings such a field while it is first responder of the key window,
/// after a click as well as after Tab; a read-only or disabled field never becomes
/// first responder, and a text view has no ring.
pub(super) fn is_text_field(node: NodeRef<'_>) -> bool {
    matches!(
        node.kind(),
        dekto_core::NodeKind::Element(dekto_core::Kind::TextInput(input))
            if input.editable
                && input.multiline.is_none()
                && !super::nodes::declares_disabled(&input.props)
    )
}

/// One Tab waiting for JS to mount a logical row; never a queue of keystrokes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct PendingTraversal {
    pub(super) list: NodeId,
    pub(super) index: super::list_logical::LogicalRow,
    pub(super) reverse: bool,
}

/// A programmatic list scroll that a measured list keeps re-solving while its rows
/// settle. An absolute offset needs no hold, so it has no variant here.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ScrollHold {
    /// Keep this logical row at its requested alignment.
    Index(dekto_core::IndexTarget),
    /// Keep the list at its content end.
    End,
}

const _: () = assert!(size_of::<ScrollHold>() <= 24);

/// A saved focus identity and its owning modal scope, retained across target destruction.
#[derive(Clone, Copy)]
pub(super) struct ReturnTarget {
    target: Option<NodeId>,
    scope: Option<NodeId>,
}

/// Resolve each closing link at most once, including when many scopes close in one
/// batch. Links point to older records, so the chain is acyclic by construction.
fn resolve_return(
    mut returned: ReturnTarget,
    closed: &NodeMap<ReturnTarget>,
    resolved: &mut NodeMap<ReturnTarget>,
) -> ReturnTarget {
    let mut path = Vec::new();
    while let Some(scope) = returned.scope {
        if let Some(cached) = resolved.get(&scope) {
            returned = *cached;
            break;
        }
        let Some(next) = closed.get(&scope) else {
            break;
        };
        path.push(scope);
        debug_assert!(path.len() <= closed.len(), "return links are acyclic");
        returned = *next;
    }
    for scope in path {
        resolved.insert(scope, returned);
    }
    returned
}

struct ModalTransition {
    returned: Option<NodeId>,
}

/// A rectangle to reveal, in logical points relative to its node's border box.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct RevealRect {
    pub(super) left: f64,
    pub(super) top: f64,
    pub(super) width: f64,
    pub(super) height: f64,
}

/// Input modality used when a newly opened menu chooses its initial focus.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum LastInput {
    #[default]
    Pointer,
    Keyboard,
}

#[expect(
    clippy::struct_excessive_bools,
    reason = "modality, activation and two target-kind caches vary independently; none is a state"
)]
#[derive(Default)]
pub(super) struct Focus {
    pub(super) last_input: LastInput,
    pub(super) executor: Option<gpui::BackgroundExecutor>,
    pub(super) target: Option<NodeId>,
    /// Cached only on focus/declaration changes, so ordinary keys pay one flag check.
    pub(super) selectable_list: bool,
    /// Keyboard modality of the focus target. Modal and menu initial focus inherit it,
    /// so a pointer focus never sets it, a text field's included.
    pub(super) visible: bool,
    /// The focus target is a text field (`is_text_field`), which shows its focus style
    /// and ring without `visible`. Cached on focus and declaration changes.
    pub(super) text_field: bool,
    pub(super) inactive: bool,
    /// The node the next layout scrolls into view: the Tab or assistive-technology
    /// focus target, or a `ScrollIntoView` target that focus does not follow. It stays
    /// pending across frames while an estimated list cannot make its row ready.
    pub(super) reveal: Option<NodeId>,
    /// The latest completed reveal target. Estimated lists keep its row at its revealed
    /// screen position while their windows settle, instead of their leading row.
    pub(super) revealed: Option<NodeId>,
    /// A multiline input whose caret the next layout scrolls into view in its scroll
    /// ancestors, after a native edit or caret move.
    pub(super) caret: Option<NodeId>,
    pub(super) space: Option<NodeId>,
    pub(super) pointer_press: Option<NodeId>,
    pub(super) traversal: Option<PendingTraversal>,
    /// Measured lists settling a programmatic scroll, at most one hold per list. Like
    /// `revealed`, any newer navigation or user scroll ends every hold.
    pub(super) scroll_holds: NodeMap<ScrollHold>,
    pub(super) returns: NodeMap<ReturnTarget>,
    reorder_reveal: Option<ReorderReveal>,
    transition: Option<ModalTransition>,
    keys: HashMap<String, NodeId>,
    events: Vec<Event>,
    pub(super) visits: u64,
}

/// A keyboard request waits for one list commit, never for a JS response on this thread.
#[derive(Clone, Copy)]
struct ReorderReveal {
    list: NodeId,
    row: NodeId,
    target: NodeId,
    from: u32,
}

/// Whether Enter and Space activate `node` when it is focused: it has `press` and is
/// neither a `TextInput`, where both keys enter text (Enter submits, Space types a
/// space), nor a Slider, which only adjusts its value from the keyboard.
fn activates(node: NodeRef<'_>) -> bool {
    !is_editing_control(node) && props(node).is_some_and(|props| props.press)
}

impl Focus {
    /// Marks this commit's event suffix so combobox blur can order its own close.
    pub(super) fn event_boundary(&self) -> usize {
        self.events.len()
    }

    /// Anchor validation can request close before focus validation discovers blur.
    /// Consolidate that one popup's close after blur without disturbing earlier events.
    pub(super) fn order_combobox_blur(
        &mut self,
        boundary: usize,
        popup: super::combobox::Resolved,
    ) {
        if !self
            .events
            .iter()
            .skip(boundary)
            .any(|event| event.node == popup.input && event.kind == EventKind::Blur)
        {
            let mut position = 0;
            let mut closed = false;
            self.events.retain(|event| {
                let own_close = position >= boundary
                    && event.node == popup.popover
                    && event.kind == EventKind::RequestClose;
                position += 1;
                if own_close {
                    let keep = !closed;
                    closed = true;
                    keep
                } else {
                    true
                }
            });
            return;
        }
        if !self
            .events
            .iter()
            .skip(boundary)
            .any(|event| event.node == popup.popover && event.kind == EventKind::RequestClose)
        {
            return;
        }
        let mut position = 0;
        self.events.retain(|event| {
            let keep = position < boundary
                || event.node != popup.popover
                || event.kind != EventKind::RequestClose;
            position += 1;
            keep
        });
        let blur = self
            .events
            .iter()
            .enumerate()
            .skip(boundary)
            .find(|(_, event)| event.node == popup.input && event.kind == EventKind::Blur)
            .map_or_else(
                || unreachable!("removing popup close events preserves the input blur"),
                |(position, _)| position,
            );
        self.events.insert(
            blur + 1,
            Event {
                node: popup.popover,
                kind: EventKind::RequestClose,
            },
        );
    }

    /// Queues a native event behind every event queued before it.
    pub(super) fn post(&mut self, event: Event) {
        self.events.push(event);
    }

    /// Newer navigation supersedes an earlier reveal, pending or settling, and every
    /// settling programmatic scroll, so neither can scroll a list back later.
    pub(super) fn cancel_reveal(&mut self) {
        self.reveal = None;
        self.reorder_reveal = None;
        self.revealed = None;
        self.caret = None;
        self.scroll_holds.clear();
    }

    /// True only for the focus target of an active window, and only while it is
    /// keyboard-visible or a text field.
    pub(super) fn shows_ring_on(&self, id: NodeId) -> bool {
        self.target == Some(id) && (self.visible || self.text_field) && !self.inactive
    }
}

impl Renderer {
    pub(crate) fn window_active(&mut self, tree: &Tree, active: bool) {
        if self.focus.inactive != active {
            return;
        }
        self.focus.inactive = !active;
        if !active {
            self.dismiss_drawn_passives();
            self.stop_stepper(tree);
            // The release may go to another window; the drag ends with no event.
            self.cancel_reorder();
            self.focus.reorder_reveal = None;
        }
        if !active
            && let Some(node) = self
                .layers
                .topmost_blocking
                .filter(|node| self.layers.popovers.contains_key(node))
        {
            self.focus.post(Event {
                node,
                kind: EventKind::RequestClose,
            });
        }
        let focused = self
            .focus
            .target
            .filter(|_| self.focus.visible || self.focus.text_field);
        if focused.is_none() && self.inactive_styled.is_empty() {
            return;
        }
        let mut pending = Pending::default();
        let mut effect = Effect::default();
        if let Some(id) = focused {
            self.restyle_state(tree, id, State::Focused, &mut pending, &mut effect);
        }
        // `inactive_style` (v53) follows the same flag in the same frame.
        self.restyle_inactive(tree, &mut pending, &mut effect);
        self.recompute_cursors(tree);
        self.update_cursor();
        self.settle(tree, &pending, &mut effect);
    }

    pub(super) fn eligible(&self, tree: &Tree, id: NodeId) -> bool {
        tree.get(id).is_some_and(can_focus) && self.shown(tree, id) && self.in_focus_scope(tree, id)
    }

    /// The common no-layer path must not add an ancestor walk to traversal.
    pub(super) fn in_focus_scope(&self, tree: &Tree, id: NodeId) -> bool {
        self.layers.open.is_empty()
            || self
                .layers
                .topmost_blocking
                .is_none_or(|modal| tree.get(id).is_some_and(|node| descendant_of(node, modal)))
    }

    /// Splice closing scopes before retiring their return records. The scope identity
    /// survives destruction of the target itself, so out-of-order closes still restore.
    pub(super) fn prepare_modal_focus(&mut self, tree: &Tree, previous: Option<NodeId>) {
        let closing: Vec<_> = self
            .focus
            .returns
            .keys()
            .copied()
            .filter(|id| {
                self.layers.open.get(id) != Some(&true)
                    || !self.shown(tree, *id)
                    || self
                        .layers
                        .popovers
                        .get(id)
                        .is_some_and(|popover| !popover.valid)
            })
            .collect();
        let mut closed = NodeMap::with_capacity_and_hasher(closing.len(), NodeIdState::default());
        for id in closing {
            let returned = self
                .focus
                .returns
                .remove(&id)
                .unwrap_or_else(|| unreachable!("closing records were collected from the map"));
            closed.insert(id, returned);
        }
        let mut resolved = NodeMap::with_capacity_and_hasher(closed.len(), NodeIdState::default());
        let restore = previous
            .and_then(|id| closed.get(&id).or_else(|| self.focus.returns.get(&id)))
            .copied()
            .map(|returned| resolve_return(returned, &closed, &mut resolved));
        for returned in self.focus.returns.values_mut() {
            *returned = resolve_return(*returned, &closed, &mut resolved);
        }
        if previous == self.layers.topmost_blocking {
            return;
        }
        self.focus.traversal = None;
        self.focus.cancel_reveal();
        let target = if let Some(modal) = self.layers.topmost_blocking {
            // A newly exposed lower modal inherits the closing scope's return
            // chain, rather than retaining focus inside that closed scope.
            let returned = if previous.is_some_and(|id| !self.focus.returns.contains_key(&id)) {
                restore.unwrap_or_else(|| {
                    unreachable!("every previous topmost modal has a return record")
                })
            } else {
                ReturnTarget {
                    target: self.focus.target,
                    scope: previous,
                }
            };
            if let std::collections::hash_map::Entry::Vacant(entry) =
                self.focus.returns.entry(modal)
            {
                entry.insert(returned);
                None
            } else {
                restore.and_then(|returned| returned.target)
            }
        } else {
            restore.and_then(|returned| returned.target)
        };
        self.focus.transition = Some(ModalTransition { returned: target });
    }

    /// Apply the prepared transition after all derived nodes are ready for restyling.
    pub(super) fn settle_modal_focus(&mut self, tree: &Tree) {
        let Some(ModalTransition { returned }) = self.focus.transition.take() else {
            return;
        };
        if returned.is_none_or(|id| !self.eligible(tree, id))
            && let Some(menu) = self.menu_scope()
        {
            let keyboard = self.focus.last_input == LastInput::Keyboard;
            let target = self.checked_item(tree, menu).or_else(|| {
                if keyboard {
                    self.menu_destination(tree, menu, "home")
                } else {
                    Some(menu).filter(|id| self.eligible(tree, *id))
                }
            });
            self.change_focus(tree, target, keyboard);
            self.focus.reveal = target;
            return;
        }
        let target = returned
            .filter(|id| self.eligible(tree, *id))
            // A return target toolbar overflow concealed while the layer was open.
            .or_else(|| returned.and_then(|id| self.overflow_focus_destination(tree, id)))
            .or_else(|| {
                let root = tree.get(self.layers.topmost_blocking?)?;
                let mut cursor = root;
                loop {
                    if let Some(target) = self.stop_target(cursor, false) {
                        return Some(target);
                    }
                    cursor = next(cursor, root, Walk::Stops);
                    if cursor.id() == root.id() {
                        return None;
                    }
                }
            });
        // A sheet's initial text field is an editing destination, like pointer
        // focus on TextInput, even when the opener did not use the keyboard.
        let sheet_input = self
            .layers
            .topmost_blocking
            .is_some_and(|id| self.layers.sheets.contains(id))
            && target.and_then(|id| tree.get(id)).is_some_and(|node| {
                matches!(
                    node.kind(),
                    dekto_core::NodeKind::Element(dekto_core::Kind::TextInput(_))
                )
            });
        self.change_focus(tree, target, self.focus.visible || sheet_input);
        self.focus.reveal = target;
    }

    /// Only the topmost menu can move the native highlight.
    pub(super) fn menu_scope(&self) -> Option<NodeId> {
        self.layers.topmost_blocking.filter(|id| {
            self.layers.popovers.get(id).is_some_and(|state| {
                state.declaration.navigation == dekto_core::PopoverNavigation::Menu
            })
        })
    }

    fn menu_destination(&self, tree: &Tree, menu: NodeId, key: &str) -> Option<NodeId> {
        let root = super::live(tree, menu);
        let reverse = matches!(key, "up" | "end");
        // `validate_focus` keeps focus inside the topmost blocking layer. The filter
        // still matters: a start outside the menu would never be met again and the
        // loop below would not end when the menu has nothing focusable.
        let mut cursor = if matches!(key, "home" | "end") {
            root
        } else {
            let current = self.focus.target.and_then(|id| tree.get(id));
            debug_assert!(current.is_none_or(|node| descendant_of(node, menu)));
            current
                .filter(|node| descendant_of(*node, menu))
                .unwrap_or(root)
        };
        let start = cursor.id();
        loop {
            cursor = if reverse {
                previous(cursor, root, Walk::Nodes)
            } else {
                next(cursor, root, Walk::Nodes)
            };
            if cursor.id() != menu && can_focus(cursor) {
                return Some(cursor.id());
            }
            if cursor.id() == start {
                return None;
            }
        }
    }

    /// Resolves orientation bubbling with one ancestor walk, bounded by the layer scope.
    fn group_key(&mut self, tree: &Tree, key: &str, modifiers: Modifiers) -> bool {
        if modifiers.control
            || modifiers.alt
            || modifiers.platform
            || modifiers.function
            || !matches!(key, "left" | "right" | "up" | "down" | "home" | "end")
        {
            return false;
        }
        let Some(target) = self.focus.target.and_then(|id| tree.get(id)) else {
            return false;
        };
        if is_editing_control(target) {
            return false;
        }
        let scope = self
            .layers
            .topmost_blocking
            .unwrap_or(self.nodes.get(self.root).id);
        let mut ancestor = target;
        let mut stop = target;
        // The node on the path whose parent is `ancestor`: a grid's current cell.
        let mut below = None;
        loop {
            self.focus.visits += 1;
            if is_group(ancestor) {
                let declaration = props(ancestor)
                    .and_then(|props| props.focus_group)
                    .unwrap_or_else(|| unreachable!("is_group requires a declaration"));
                let accepts = matches!(key, "home" | "end")
                    || match declaration.orientation() {
                        FocusGroupOrientation::Both => true,
                        FocusGroupOrientation::Horizontal => matches!(key, "left" | "right"),
                        FocusGroupOrientation::Vertical => matches!(key, "up" | "down"),
                    };
                if accepts {
                    let destination = match (declaration.columns(), below) {
                        (Some(columns), Some(cell)) if !matches!(key, "home" | "end") => {
                            self.grid_destination(ancestor, cell, key, declaration, columns)
                        }
                        _ => self.group_destination(ancestor, stop, key, declaration),
                    };
                    if let Some(destination) = destination
                        && destination != target.id()
                    {
                        self.change_focus(tree, Some(destination), true);
                        self.focus.reveal = Some(destination);
                        if declaration.activation() == FocusGroupActivation::Automatic
                            && tree.get(destination).is_some_and(activates)
                        {
                            self.focus.events.push(Event {
                                node: destination,
                                kind: Self::activation(tree, destination),
                            });
                        }
                    }
                    return true;
                }
                stop = ancestor;
            }
            if ancestor.id() == scope {
                return false;
            }
            let Some(parent) = ancestor.parent() else {
                return false;
            };
            below = Some(ancestor);
            ancestor = parent;
        }
    }

    /// Arrow navigation in a grid group (protocol v47). Cells are the group's direct
    /// children, counted as positions even when hidden or without a stop. The target
    /// is `columns` cells away for Up/Down and one for Left/Right. A target past the
    /// grid's ends yields nothing; one with no stop yields the stop of the cell
    /// nearest to it strictly between `cell` and the target, else nothing (the key is
    /// still consumed either way). Only
    /// Left/Right from the first/last cell wrap, and only when the group does. Every
    /// step is a sibling link, so a key costs O(`columns`) visits, never a scan of the
    /// group.
    fn grid_destination(
        &mut self,
        group: NodeRef<'_>,
        cell: NodeRef<'_>,
        key: &str,
        declaration: FocusGroup,
        columns: std::num::NonZeroU16,
    ) -> Option<NodeId> {
        let forward = matches!(key, "right" | "down");
        let horizontal = matches!(key, "left" | "right");
        let distance = if horizontal { 1 } else { columns.get() };
        let mut reached = cell;
        let mut steps = 0;
        while steps < distance {
            let Some(sibling) = sibling(reached, forward) else {
                break;
            };
            self.focus.visits += 1;
            reached = sibling;
            steps += 1;
        }
        if steps == 0 {
            return if horizontal && declaration.wrap() {
                self.grid_wrap(group, cell, forward)
            } else {
                None
            };
        }
        // A target past the grid's outer edge consumes the key without a move: the
        // cells between would be a sideways move within the current row (Mar 3 Up
        // would land on Mar 1). Only an ineligible target inside the grid clamps.
        if steps < distance {
            return None;
        }
        // `reached` is the target, the nearest candidate.
        if let Some(destination) = self.cell_stop(reached) {
            return Some(destination);
        }
        let mut probe = sibling(reached, !forward);
        while let Some(candidate) = probe.filter(|candidate| candidate.id() != cell.id()) {
            self.focus.visits += 1;
            if let Some(destination) = self.cell_stop(candidate) {
                return Some(destination);
            }
            probe = sibling(candidate, !forward);
        }
        None
    }

    /// Left/Right wrap at a grid's edge cell: continue cell by cell from the opposite
    /// end, stopping before `cell`. With at most one stop per cell this reaches the
    /// same stop as the pre-order walk of a non-grid group.
    fn grid_wrap(
        &mut self,
        group: NodeRef<'_>,
        cell: NodeRef<'_>,
        forward: bool,
    ) -> Option<NodeId> {
        let mut probe = if forward {
            group.children().next()
        } else {
            group.children().next_back()
        };
        while let Some(candidate) = probe.filter(|candidate| candidate.id() != cell.id()) {
            self.focus.visits += 1;
            if let Some(destination) = self.cell_stop(candidate) {
                return Some(destination);
            }
            probe = sibling(candidate, forward);
        }
        None
    }

    /// The first stop of one grid cell in forward pre-order: the cell itself, a nested
    /// group's entry, or a descendant. Hidden, closed and passive subtrees have none.
    fn cell_stop(&mut self, cell: NodeRef<'_>) -> Option<NodeId> {
        self.focus.visits += 1;
        if let Some(target) = self.stop_target(cell, false) {
            return Some(target);
        }
        if is_group(cell) {
            // `group_entry` already searched the whole nested group.
            return None;
        }
        let mut cursor = next(cell, cell, Walk::Stops);
        while cursor.id() != cell.id() {
            self.focus.visits += 1;
            if let Some(target) = self.stop_target(cursor, false) {
                return Some(target);
            }
            cursor = next(cursor, cell, Walk::Stops);
        }
        None
    }

    fn group_destination(
        &mut self,
        root: NodeRef<'_>,
        stop: NodeRef<'_>,
        key: &str,
        declaration: FocusGroup,
    ) -> Option<NodeId> {
        let reverse = matches!(key, "left" | "up" | "end");
        let endpoint = matches!(key, "home" | "end");
        let mut cursor = if endpoint { root } else { stop };
        let start = cursor.id();
        loop {
            cursor = if reverse {
                previous(cursor, root, Walk::Stops)
            } else {
                next(cursor, root, Walk::Stops)
            };
            self.focus.visits += 1;
            if cursor.id() == root.id() {
                if endpoint || !declaration.wrap() || start == root.id() {
                    return None;
                }
            } else if let Some(destination) = self.stop_target(cursor, reverse) {
                return Some(destination);
            }
            if cursor.id() == start {
                return None;
            }
        }
    }

    /// Consumes printable menu keys before Space can start activation.
    fn menu_type_ahead(&mut self, tree: &Tree, name: &str, modifiers: Modifiers) -> bool {
        if self
            .focus
            .target
            .and_then(|id| tree.get(id))
            .is_some_and(is_editing_control)
            || modifiers.control
            || modifiers.alt
            || modifiers.platform
            || modifiers.function
        {
            return false;
        }
        let Some(menu) = self.menu_scope() else {
            return false;
        };
        let mut characters = name.chars();
        let character = if name == "space" {
            ' '
        } else if let Some(character) = characters
            .next()
            .filter(|character| !character.is_control())
        {
            if characters.next().is_some() {
                return false;
            }
            character
        } else {
            return false;
        };
        let Some(executor) = &self.focus.executor else {
            return false;
        };
        let now = executor.now();
        let Some(state) = self.layers.popovers.get_mut(&menu) else {
            return false;
        };
        state.type_ahead.expire(now);
        if character == ' ' && state.type_ahead.prefix.is_empty() {
            return false;
        }
        // A repeated single-character search cycles rather than building "ss".
        if state.type_ahead.prefix.chars().eq(character.to_lowercase()) {
            state.type_ahead.prefix.clear();
        }
        state.type_ahead.append(character, now);
        let prefix = &state.type_ahead.prefix;
        if state.type_ahead.overflow {
            return true;
        }
        let root = super::live(tree, menu);
        let start = self
            .focus
            .target
            .and_then(|id| tree.get(id))
            .filter(|node| descendant_of(*node, menu))
            .unwrap_or(root);
        let mut cursor = start;
        let mut search = super::a11y::PrefixSearch::new();
        if prefix.chars().count() > 1
            && start.id() != menu
            && can_focus(start)
            && super::a11y::navigation_name_matches(tree, start, prefix, &mut search)
        {
            // Keeping the item is still a keyboard selection, so focus becomes visible.
            let destination = Some(start.id());
            self.change_focus(tree, destination, true);
            self.focus.reveal = destination;
            return true;
        }
        loop {
            cursor = next(cursor, root, Walk::Nodes);
            if cursor.id() != menu
                && can_focus(cursor)
                && super::a11y::navigation_name_matches(tree, cursor, prefix, &mut search)
            {
                let destination = Some(cursor.id());
                self.change_focus(tree, destination, true);
                self.focus.reveal = destination;
                return true;
            }
            if cursor.id() == start.id() {
                return true;
            }
        }
    }

    /// The item an `initial_focus: "checked"` menu opens on: the first descendant of
    /// the layer, in pre-order, that can take focus and declares `checked: true`.
    /// `menu` is the topmost blocking layer, so it is shown and `next` skipping
    /// hidden subtrees makes every visited node shown. The walk stops at the first
    /// match and allocates nothing. The layer itself is not an item, as for arrows.
    fn checked_item(&self, tree: &Tree, menu: NodeId) -> Option<NodeId> {
        let root = super::live(tree, menu);
        let Some(state) = self.layers.popovers.get(&menu) else {
            unreachable!("`menu_scope` names a registered popover");
        };
        if state.declaration.initial_focus != dekto_core::PopoverInitialFocus::Checked {
            return None;
        }
        let mut cursor = next(root, root, Walk::Nodes);
        while cursor.id() != menu {
            if can_focus(cursor) && declares_checked(cursor) {
                debug_assert!(self.eligible(tree, cursor.id()));
                return Some(cursor.id());
            }
            cursor = next(cursor, root, Walk::Nodes);
        }
        None
    }

    /// Real pointer motion shares the menu's single focus highlight with keys.
    pub(super) fn menu_pointer_focus(
        &mut self,
        tree: &Tree,
        position: gpui::Point<gpui::Pixels>,
        hit: Option<NodeId>,
    ) -> bool {
        let Some(menu) = self.menu_scope() else {
            return false;
        };
        if !self
            .painted_bounds(menu)
            .is_some_and(|bounds| bounds.contains(&position))
        {
            return false;
        }
        let Some(hit) = hit
            .and_then(|id| tree.get(id))
            .filter(|node| descendant_of(*node, menu))
        else {
            return false;
        };
        let mut cursor = Some(hit);
        let mut target = Some(menu).filter(|id| self.eligible(tree, *id));
        while let Some(node) = cursor {
            if !descendant_of(node, menu) {
                break;
            }
            if self.eligible(tree, node.id()) {
                target = Some(node.id());
                break;
            }
            cursor = node.parent();
        }
        let changed = self.focus.target != target || !self.focus.visible;
        self.change_focus(tree, target, true);
        changed
    }

    pub(super) fn validate_focus(&mut self, tree: &Tree, changes: &dekto_core::ChangeSet) {
        if self
            .focus
            .pointer_press
            .is_some_and(|id| !self.shown(tree, id))
        {
            self.focus.pointer_press = None;
        }
        if self.focus.target.is_some_and(|id| !self.eligible(tree, id)) {
            self.change_focus(tree, None, false);
        }
        self.refresh_text_field(tree);
        // A reveal target that is not the focus target is checked here, because layout
        // needs a live, shown node with derived state.
        if self
            .focus
            .reveal
            .is_some_and(|id| !self.revealable(tree, id))
        {
            self.focus.reveal = None;
        }
        if self
            .focus
            .revealed
            .is_some_and(|id| !self.revealable(tree, id))
        {
            self.focus.revealed = None;
        }
        if self.focus.reorder_reveal.is_some() {
            self.finish_reorder_reveal(tree, changes);
        }
        self.finish_traversal(tree);
    }

    /// Re-reads `Focus::text_field` after every commit, which may have patched the
    /// focused input's `editable` or accessibility declaration or re-created it under
    /// the same identity, and restyles the target when the answer changed. One tree
    /// read per commit; no change list is scanned.
    fn refresh_text_field(&mut self, tree: &Tree) {
        let Some(target) = self.focus.target else {
            return;
        };
        let Some(node) = tree.get(target) else {
            unreachable!("validation cleared a focus target that is not live");
        };
        let text_field = is_text_field(node);
        if text_field == self.focus.text_field {
            return;
        }
        self.focus.text_field = text_field;
        let mut pending = Pending::default();
        let mut effect = Effect::default();
        self.recompute_cursors(tree);
        self.update_cursor();
        self.restyle_state(tree, target, State::Focused, &mut pending, &mut effect);
        self.settle(tree, &pending, &mut effect);
    }

    pub(super) fn pointer_focus(&mut self, tree: &Tree, hit: Option<NodeId>) {
        self.focus.traversal = None;
        self.focus.cancel_reveal();
        if let Some(target) = self
            .combobox_button_input(tree, hit)
            .or_else(|| self.pointer_focus_target(tree, hit))
        {
            self.change_focus(tree, Some(target), false);
        }
    }

    /// Resolves the innermost eligible hit ancestor without changing focus or pending work.
    pub(super) fn pointer_focus_target(&self, tree: &Tree, hit: Option<NodeId>) -> Option<NodeId> {
        if hit.is_some_and(|id| self.passive_ancestor(id))
            || self
                .interaction
                .pointer
                .is_some_and(|position| self.passive_at(tree, position))
        {
            return None;
        }
        let mut cursor = hit.and_then(|id| tree.get(id));
        while let Some(node) = cursor {
            if self.eligible(tree, node.id()) {
                return Some(node.id());
            }
            cursor = node.parent();
        }
        None
    }

    pub(super) fn change_focus(&mut self, tree: &Tree, target: Option<NodeId>, visible: bool) {
        // Selectable text and split dividers can explicitly clear focus after the
        // ordinary pointer resolver. A passive press must preserve that responder too.
        if !self.layers.passive.is_empty()
            && target.is_none()
            && self.pointer_button_held()
            && !visible
            && self.focus.last_input == LastInput::Pointer
            && self.focus.target.is_some_and(|id| self.eligible(tree, id))
            && self
                .interaction
                .pointer
                .is_some_and(|position| self.passive_at(tree, position))
        {
            return;
        }
        let previous = self.focus.target;
        let was_visible = self.focus.visible;
        if previous != target {
            self.stop_stepper(tree);
        }
        self.focus.target = target;
        self.focus.visible = visible;
        let mut pending = Pending::default();
        let mut effect = Effect::default();
        if previous != target {
            self.focus.selectable_list = target.is_some_and(|id| tree.list_selection(id).is_some());
            self.focus.text_field = target
                .and_then(|id| tree.get(id))
                .is_some_and(is_text_field);
            self.focus.traversal = None;
            self.focus.cancel_reveal();
            self.focus.space = None;
            self.set_pressed(tree, self.focus.pointer_press, &mut pending, &mut effect);
            if let Some(node) = previous.filter(|&id| tree.get(id).is_some()) {
                self.focus.events.push(Event {
                    node,
                    kind: EventKind::Blur,
                });
            }
            self.leave_combobox(previous);
            self.resolve_combobox(tree);
            if let Some(node) = target {
                self.focus.events.push(Event {
                    node,
                    kind: EventKind::Focus,
                });
            }
        }
        if previous != target || was_visible != visible {
            self.recompute_cursors(tree);
            self.update_cursor();
            for id in previous.into_iter().chain(target) {
                self.restyle_state(tree, id, State::Focused, &mut pending, &mut effect);
            }
        }
        self.settle(tree, &pending, &mut effect);
    }

    fn tab(&mut self, tree: &Tree, reverse: bool) {
        if self.focus.traversal.is_some() {
            return;
        }
        self.tab_from(tree, reverse, self.focus.target);
    }

    fn tab_from(&mut self, tree: &Tree, reverse: bool, start: Option<NodeId>) {
        let root_id = self
            .layers
            .topmost_blocking
            .unwrap_or(self.nodes.get(self.root).id);
        let Some(root) = tree.get(root_id) else {
            unreachable!("surface root remains registered");
        };
        // A scope that is itself a group has only one Tab stop. Its initial
        // entry is settled on open; Tab from a member must not walk its members.
        if is_group(root) {
            if self.focus.target.is_none() {
                let target = self.group_entry(root, reverse);
                self.change_focus(tree, target, true);
                self.focus.reveal = target;
            }
            return;
        }
        let mut start = start.and_then(|id| tree.get(id)).unwrap_or(root);
        let mut ancestor = start;
        loop {
            if is_group(ancestor) {
                start = ancestor;
            }
            if ancestor.id() == root.id() {
                break;
            }
            let Some(parent) = ancestor.parent() else {
                break;
            };
            ancestor = parent;
        }
        let mut cursor = start;
        loop {
            self.focus.visits += 1;
            let following = if reverse {
                previous(cursor, root, Walk::Stops)
            } else {
                next(cursor, root, Walk::Stops)
            };
            if let Some(traversal) = self.traversal_at_edge(tree, cursor, following, reverse) {
                self.focus.cancel_reveal();
                self.focus.traversal = Some(traversal);
                self.reveal_traversal(tree, traversal);
                return;
            }
            cursor = following;
            if cursor.id() == start.id() && is_group(start) && start.id() != root.id() {
                return;
            }
            if let Some(target) = self.stop_target(cursor, reverse) {
                self.change_focus(tree, Some(target), true);
                self.focus.reveal = Some(target);
                return;
            }
            if cursor.id() == start.id() {
                return;
            }
        }
    }

    /// Resolves one stop without retaining group state or consulting JS.
    fn stop_target(&mut self, node: NodeRef<'_>, reverse: bool) -> Option<NodeId> {
        if is_group(node) {
            self.group_entry(node, reverse)
        } else {
            can_focus(node).then_some(node.id())
        }
    }

    fn group_entry(&mut self, root: NodeRef<'_>, reverse: bool) -> Option<NodeId> {
        if let Some(target) = self.declared_entry(root) {
            return Some(target);
        }
        // Selection always uses forward order, including on Shift+Tab. Nested
        // selections matter only if fallback actually enters that nested group.
        let mut cursor = next(root, root, Walk::Stops);
        while cursor.id() != root.id() {
            self.focus.visits += 1;
            if can_focus(cursor) && declares_selection(cursor) {
                return Some(cursor.id());
            }
            cursor = next(cursor, root, Walk::Stops);
        }
        cursor = if reverse {
            previous(root, root, Walk::Stops)
        } else {
            next(root, root, Walk::Stops)
        };
        while cursor.id() != root.id() {
            self.focus.visits += 1;
            if let Some(target) = self.stop_target(cursor, reverse) {
                return Some(target);
            }
            cursor = if reverse {
                previous(cursor, root, Walk::Stops)
            } else {
                next(cursor, root, Walk::Stops)
            };
        }
        can_focus(root).then_some(root.id())
    }

    /// The stop of the direct child `focus_entry` names (v52), for Tab and Shift+Tab
    /// alike: the cell itself, a nested group's entry or the first stop inside it, as
    /// for a grid cell. A group without the declaration costs no visit, so its entry
    /// walk is exactly the selection rule's. A position past the last child or a cell
    /// with no stop yields nothing, and the selection rule decides. Each hop is one
    /// sibling link and one visit, so the cost is linear in the position.
    fn declared_entry(&mut self, group: NodeRef<'_>) -> Option<NodeId> {
        let position = props(group)?.focus_entry?;
        let mut cell = group.children().next()?;
        for _ in 0..position {
            self.focus.visits += 1;
            cell = cell.next_sibling()?;
        }
        self.cell_stop(cell)
    }

    fn finish_traversal(&mut self, tree: &Tree) {
        let Some(traversal) = self.focus.traversal else {
            return;
        };
        if !self.in_focus_scope(tree, traversal.list)
            || !self.shown(tree, traversal.list)
            || !self.traversal_valid(traversal)
        {
            self.focus.traversal = None;
            return;
        }
        let Some(row) = self.traversal_row(traversal) else {
            return;
        };
        let row = tree
            .get(row)
            .unwrap_or_else(|| unreachable!("committed bindings name live children"));
        self.focus.traversal = None;
        // Search only this row, then resume from its boundary without revisiting the
        // old focused row. Hidden subtrees obey the ordinary Tab rules.
        let mut cursor = row;
        let mut target = None;
        loop {
            if let Some(destination) = self.stop_target(cursor, traversal.reverse) {
                target = Some(destination);
                break;
            }
            let following = next(cursor, row, Walk::Stops);
            if following.id() == row.id() || !descendant_of(following, row.id()) {
                break;
            }
            cursor = following;
        }
        if let Some(target) = target {
            self.change_focus(tree, Some(target), true);
            self.focus.reveal = Some(target);
        } else if traversal.reverse {
            self.tab_from(tree, true, Some(row.id()));
        } else {
            self.tab_from(tree, false, Some(cursor.id()));
        }
    }

    /// Scrolls every scroll container around the laid-out reveal target `slot`,
    /// innermost first, so the target's border box is in view: a box that starts before
    /// a viewport or is longer than it is aligned to its start, one that ends after it
    /// to its end. Returns the lists whose offset changed; their windows were computed
    /// for the old offset.
    pub(super) fn reveal(&mut self, tree: &Tree, slot: Slot) -> Vec<Slot> {
        let scale = f64::from(self.scale.unwrap_or(1.0));
        let placement = self.placement(slot);
        self.reveal_rect(
            tree,
            slot,
            RevealRect {
                left: 0.0,
                top: 0.0,
                width: f64::from(placement.width) / scale,
                height: f64::from(placement.height) / scale,
            },
        )
    }

    /// Scrolls every scroll container around the laid-out node `slot`, innermost
    /// first and excluding `slot`'s own scroll, so `rect` (logical points relative to
    /// `slot`'s border box) is in view by the rules of `reveal`. Returns the lists whose
    /// offset changed.
    pub(super) fn reveal_rect(&mut self, tree: &Tree, slot: Slot, rect: RevealRect) -> Vec<Slot> {
        let mut moved_lists = Vec::new();
        let scale = self.scale.unwrap_or(1.0);
        let placement = self.placement(slot);
        let logical = |device: f32| f64::from(device) / f64::from(scale);
        let mut left = logical(placement.x) + rect.left;
        let mut top = logical(placement.y) + rect.top;
        let width = rect.width;
        let height = rect.height;
        let mut child = slot;
        let mut parent = self.nodes.get(slot).parent;
        while let Some(slot) = parent {
            let list = self.is_list(slot);
            // A list with row metadata decides its own main axis (sticky headers).
            let mut list_reveal = None;
            if list {
                let (horizontal, start) = self.logical_row_start(tree, slot, child);
                let row = self.layout.row_placement(self.nodes.get(child).layout);
                let border = self.layout.border(self.nodes.get(slot).layout);
                // Replace the row's small drawing translation with its exact logical
                // prefix before comparing against the precise scroll offset.
                if horizontal {
                    left += start + logical(border.left) - logical(row.x);
                } else {
                    top += start + logical(border.top) - logical(row.y);
                }
                let (main_start, main_length) = if horizontal {
                    (left - logical(border.left), width)
                } else {
                    (top - logical(border.top), height)
                };
                let reveal = self.list_reveal(tree, slot, child, main_start, main_length);
                // A target in the pinned header is presented at its translated
                // position, which outer scroll containers must reveal instead.
                if let Some(super::list::ListReveal::Pinned { translation }) = reveal {
                    if horizontal {
                        left += translation;
                    } else {
                        top += translation;
                    }
                }
                list_reveal = reveal.map(|reveal| (horizontal, reveal));
            }
            let placement = self.placement(slot);
            let state = self.nodes.get_mut(slot);
            let border = self.layout.border(state.layout);
            let mut moved = false;
            if let Some(scroll) = state.scroll.as_mut() {
                let offset = scroll.logical_offset();
                let mut delta = super::scroll::LogicalAxes {
                    x: adjustment(
                        left - logical(border.left),
                        width,
                        logical(placement.width - border.left - border.right),
                        offset.x,
                    ),
                    y: adjustment(
                        top - logical(border.top),
                        height,
                        logical(placement.height - border.top - border.bottom),
                        offset.y,
                    ),
                };
                // The list decides its main axis itself: a pinned header shortens the
                // viewport, and a target inside that header keeps the offset.
                if let Some((horizontal, reveal)) = list_reveal {
                    let current = if horizontal { offset.x } else { offset.y };
                    let main = match reveal {
                        super::list::ListReveal::Offset(desired) => current - desired,
                        super::list::ListReveal::Pinned { .. } => 0.0,
                    };
                    if horizontal {
                        delta.x = main;
                    } else {
                        delta.y = main;
                    }
                }
                moved = if list {
                    scroll.consume(&mut delta)
                } else {
                    scroll.consume_drawing(super::Axes {
                        x: crate::style::number(delta.x),
                        y: crate::style::number(delta.y),
                    })
                };
                let offset = scroll.logical_offset();
                left -= offset.x;
                top -= offset.y;
            }
            left += logical(placement.x);
            top += logical(placement.y);
            parent = state.parent;
            child = slot;
            if moved {
                self.animation.indicator_scrolled(state.id);
            }
            if moved && list {
                moved_lists.push(slot);
            }
        }
        moved_lists
    }

    /// Processes a native keystroke; returns whether native navigation consumed it.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn key(
        &mut self,
        tree: &mut Tree,
        name: &str,
        modifiers: Modifiers,
        down: bool,
        repeat: bool,
    ) -> bool {
        self.key_input(
            tree,
            KeyInput {
                name,
                text: name,
                modifiers,
            },
            down,
            repeat,
        )
    }

    /// Uses typed text for menu search while preserving key names for JS and defaults.
    pub(crate) fn key_with_character(
        &mut self,
        tree: &mut Tree,
        keystroke: &gpui::Keystroke,
        modifiers: Modifiers,
        down: bool,
        repeat: bool,
    ) -> bool {
        self.key_input(
            tree,
            KeyInput {
                name: &keystroke.key,
                text: keystroke.key_char.as_deref().unwrap_or(&keystroke.key),
                modifiers,
            },
            down,
            repeat,
        )
    }

    fn key_input(
        &mut self,
        tree: &mut Tree,
        input: KeyInput<'_>,
        down: bool,
        repeat: bool,
    ) -> bool {
        if self.reorder.is_none() {
            return self.route_key(tree, input, down, repeat);
        }
        self.reorder_key(tree, input, down, repeat)
    }

    /// A key during a reorder press. A plain Escape key-down ends the session before the
    /// modal `request_close` rule sees it, and the key events still reach the focused
    /// node as for every consumed key; a key that moves focus ends the gesture.
    #[cold]
    #[inline(never)]
    fn reorder_key(
        &mut self,
        tree: &mut Tree,
        input: KeyInput<'_>,
        down: bool,
        repeat: bool,
    ) -> bool {
        let focused = self.focus.target;
        let modifiers = input.modifiers;
        let escape = down
            && input.name == "escape"
            && !modifiers.control
            && !modifiers.alt
            && !modifiers.platform
            && !modifiers.function;
        if escape {
            // Route before cancelling, so the modal rule skips this session's Escape.
            self.route_key(tree, input, down, repeat);
            self.cancel_reorder();
            return true;
        }
        let consumed = self.route_key(tree, input, down, repeat);
        if self.focus.target != focused {
            self.cancel_reorder();
        }
        consumed
    }

    fn route_key(
        &mut self,
        tree: &mut Tree,
        input: KeyInput<'_>,
        down: bool,
        repeat: bool,
    ) -> bool {
        let KeyInput {
            name,
            text,
            modifiers,
        } = input;
        let key = Key::new(name.to_owned()).ok();
        if down {
            self.focus.last_input = LastInput::Keyboard;
            let target = self.focus.target;
            if key.is_some()
                && !repeat
                && let Some(node) = target
            {
                self.focus.keys.insert(name.to_owned(), node);
            }
            if let Some(node) = target {
                self.change_focus(tree, target, true);
                if let Some(key) = key {
                    self.focus.events.push(Event {
                        node,
                        kind: EventKind::KeyDown {
                            key,
                            modifiers,
                            repeat,
                        },
                    });
                }
            }
            if self.comboboxes.link.is_some() && self.combobox_key(tree, name, modifiers, repeat) {
                return true;
            }
            if layer_cancel(name, modifiers)
                && !repeat
                && self.reorder.is_none()
                && let Some(node) = self.layers.topmost_blocking
            {
                self.focus.post(Event {
                    node,
                    kind: EventKind::RequestClose,
                });
                // Reserve cancel keys ahead of app menu shortcuts while a layer blocks.
                return true;
            }
            if self.menu_type_ahead(tree, text, modifiers) {
                return true;
            }
            if let Some(menu) = self.menu_scope()
                && (matches!(name, "up" | "down")
                    || (matches!(name, "home" | "end")
                        && !target
                            .and_then(|id| tree.get(id))
                            .is_some_and(is_editing_control)))
            {
                if let Some(destination) = self.menu_destination(tree, menu, name) {
                    self.change_focus(tree, Some(destination), true);
                    self.focus.reveal = Some(destination);
                }
                return true;
            } else if self.navigation_key(tree, name, text, modifiers) {
                return true;
            } else if name == "tab" {
                if self.menu_scope().is_none() {
                    self.tab(tree, modifiers.shift);
                }
            } else if let Some(node) = target.filter(|&id| tree.get(id).is_some_and(activates)) {
                if name == "enter" && !repeat {
                    self.focus.events.push(Event {
                        node,
                        kind: Self::activation(tree, node),
                    });
                } else if name == "space" && !repeat {
                    self.focus.space = Some(node);
                    self.keyboard_pressed(tree);
                }
            }
        } else {
            if let Some(key) = key
                && let Some(node) = self
                    .focus
                    .keys
                    .remove(name)
                    .filter(|&id| self.eligible(tree, id))
            {
                self.focus.events.push(Event {
                    node,
                    kind: EventKind::KeyUp { key, modifiers },
                });
            }
            if name == "space" {
                if let Some(node) = self.focus.space.take().filter(|&id| {
                    self.focus.target == Some(id) && tree.get(id).is_some_and(activates)
                }) {
                    self.focus.events.push(Event {
                        node,
                        kind: Self::activation(tree, node),
                    });
                }
                self.keyboard_pressed(tree);
            }
        }
        false
    }

    /// Field and navigation keys of the focused node, after layers, menus and type-ahead
    /// and before Tab traversal and Enter/Space activation. A focused date field goes
    /// first, so it owns its segment keys before reorder, list and group navigation;
    /// that costs one emptiness test while the tree has no date leaf.
    fn navigation_key(
        &mut self,
        tree: &mut Tree,
        name: &str,
        text: &str,
        modifiers: Modifiers,
    ) -> bool {
        (!self.date_fields.is_empty() && self.route_date_key(tree, name, text, modifiers))
            || self.keyboard_reorder(tree, name, modifiers)
            || (self.focus.selectable_list && self.key_outline(tree, name, modifiers))
            || (self.focus.selectable_list && self.key_list_selection(tree, name, modifiers))
            || self.group_key(tree, name, modifiers)
    }

    /// Moves one eligible shown position. The protocol destination stays logical,
    /// including when hidden rows or section metadata separate the two items.
    fn keyboard_reorder(&mut self, tree: &Tree, name: &str, modifiers: Modifiers) -> bool {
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
                let gap = super::list::ReorderGap {
                    before: after.then_some(destination),
                    after: (!after).then_some(destination),
                    line: 0.0,
                    cross: (0.0, 0.0),
                    horizontal: config.axis == dekto_core::ListAxis::Horizontal,
                };
                if let Some(to) = super::drag::reorder_to(from, gap) {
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
                    .positive_neighbor(super::list_logical::LogicalRow(destination), after)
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
    fn finish_reorder_reveal(&mut self, tree: &Tree, changes: &dekto_core::ChangeSet) {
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

    fn keyboard_pressed(&mut self, tree: &Tree) {
        let mut pending = Pending::default();
        let mut effect = Effect::default();
        self.set_pressed(
            tree,
            self.focus.pointer_press.or(self.focus.space),
            &mut pending,
            &mut effect,
        );
        self.settle(tree, &pending, &mut effect);
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn focus_visits(&self) -> u64 {
        self.focus.visits
    }

    pub(crate) fn focus_events(&mut self) -> Vec<Event> {
        std::mem::take(&mut self.focus.events)
    }

    /// Queues the native snapshots commit `changes` caused itself: one `value_change`
    /// for each controlled reply (`sync: true`), then native range changes
    /// (`sync: false`) in op order. Controlled snapshots bypass subscriptions. Call
    /// once per accepted batch, after input replies and before derived focus events.
    pub(crate) fn post_slider_events(&mut self, changes: &dekto_core::ChangeSet) {
        for event in &changes.slider_events {
            // A snapshot owns no heap data; the clone copies a few words.
            self.focus.post(event.clone());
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

/// Menus visit every node; Tab treats a declared group as one stop.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Walk {
    Nodes,
    Stops,
}

fn is_group(node: NodeRef<'_>) -> bool {
    props(node).is_some_and(|props| {
        props.focus_group.is_some()
            && !props.hidden
            && !super::layer_closed(props)
            && !passive(props)
            && !node.natively_concealed()
    })
}

fn sibling(node: NodeRef<'_>, forward: bool) -> Option<NodeRef<'_>> {
    if forward {
        node.next_sibling()
    } else {
        node.previous_sibling()
    }
}

fn descends(node: NodeRef<'_>, root: NodeRef<'_>, walk: Walk) -> bool {
    !props(node).is_some_and(|props| {
        props.hidden || super::layer_closed(props) || passive(props) || node.natively_concealed()
    }) && (walk == Walk::Nodes || node.id() == root.id() || !is_group(node))
}

fn declares_selection(node: NodeRef<'_>) -> bool {
    declares_checked(node)
        || props(node)
            .and_then(|props| props.accessibility.as_deref())
            .is_some_and(|declared| declared.state.selected == Some(true))
}

fn next<'tree>(mut node: NodeRef<'tree>, root: NodeRef<'tree>, walk: Walk) -> NodeRef<'tree> {
    if descends(node, root, walk)
        && let Some(child) = node.children().next()
    {
        return child;
    }
    loop {
        if node.id() == root.id() {
            return root;
        }
        if let Some(sibling) = node.next_sibling() {
            return sibling;
        }
        let Some(parent) = node.parent() else {
            return root;
        };
        node = parent;
    }
}

fn previous<'tree>(node: NodeRef<'tree>, root: NodeRef<'tree>, walk: Walk) -> NodeRef<'tree> {
    let mut cursor = if node.id() == root.id() {
        root
    } else if let Some(sibling) = node.previous_sibling() {
        sibling
    } else {
        return node.parent().unwrap_or(root);
    };
    while descends(cursor, root, walk) {
        let Some(child) = cursor.children().next_back() else {
            break;
        };
        cursor = child;
    }
    cursor
}

pub(super) fn can_focus(node: NodeRef<'_>) -> bool {
    !matches!(node.kind(), dekto_core::NodeKind::Element(dekto_core::Kind::Stepper(props)) if props.disabled)
        && role(node).is_some()
        && props(node).is_some_and(|props| {
            props.focusable
                && !props.hidden
                && !super::layer_closed(props)
                && !passive(props)
                && !node.natively_concealed()
        })
}

/// Whether `node`'s declared accessibility state is `checked: true`; `mixed` is not.
fn declares_checked(node: NodeRef<'_>) -> bool {
    props(node)
        .and_then(|props| props.accessibility.as_deref())
        .is_some_and(|declared| declared.state.checked == Some(dekto_core::Checked::True))
}

/// Includes the ancestor itself, so reverse traversal stops before focusing the list.
pub(super) fn descendant_of(mut node: NodeRef<'_>, ancestor: NodeId) -> bool {
    loop {
        if node.id() == ancestor {
            return true;
        }
        let Some(parent) = node.parent() else {
            return false;
        };
        node = parent;
    }
}

/// How far a scroll container at `offset` with a `viewport`-long view along one axis
/// moves so `length` points from `start` are in view: to the start when the range
/// begins before the view or is longer than it, to the end when it ends after it.
fn adjustment(start: f64, length: f64, viewport: f64, offset: f64) -> f64 {
    if start < offset || length > viewport {
        offset - start
    } else if start + length > offset + viewport {
        offset + viewport - start - length
    } else {
        0.0
    }
}

#[cfg(test)]
#[path = "../tests/menu_checked.rs"]
mod menu_checked_tests;

#[cfg(test)]
#[path = "../tests/focus_group.rs"]
mod focus_group_tests;

#[cfg(test)]
#[path = "../tests/focus_entry.rs"]
mod focus_entry_tests;

#[cfg(test)]
#[path = "../tests/reorder_keys.rs"]
mod reorder_keys_tests;

#[cfg(test)]
impl Renderer {
    /// Pending production events, for disclosure/selection ordering assertions.
    pub(super) fn outline_test_events(&self) -> &[Event] {
        &self.focus.events
    }
}

/// The platform cancel bindings share modifier rules across every blocking layer.
fn layer_cancel(name: &str, modifiers: Modifiers) -> bool {
    !modifiers.control
        && !modifiers.alt
        && !modifiers.function
        && ((name == "escape" && !modifiers.platform) || (name == "." && modifiers.platform))
}

/// Passive root layers have no keyboard entry, including a focusable layer itself.
fn passive(props: &Props) -> bool {
    matches!(props.layer.as_deref(), Some(dekto_core::Layer::Popover(layer))
        if layer.navigation == dekto_core::PopoverNavigation::None)
}
