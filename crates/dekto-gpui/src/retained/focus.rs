//! Native node focus behind one GPUI surface focus handle.
//!
//! This file holds the focus state, focus changes, modal scopes and the tree walks the
//! parts share. Each child module is one part: `keys`, the one ordered key router every
//! keystroke passes through; `menu`, menu navigation and type-ahead; `group`, group and
//! grid navigation; `traversal`, Tab; `default_button`, the button Enter presses for
//! its whole window or layer; `reveal`, reveal geometry; and `reorder`, keyboard reorder.
use super::{Pending, Renderer, interaction::Effect, props, role};
use crate::overlay::State;
use crate::secure_input::Claim;
use dekto_core::{
    Event, EventKind, Focusable, NodeId, NodeIdState, NodeMap, NodeRef, NodeSet, Props, Tree,
};
use reorder::ReorderReveal;
use std::collections::HashMap;

mod default_button;
mod group;
mod keys;
mod menu;
mod reorder;
mod reveal;
mod traversal;

pub(super) use keys::plain;
pub(super) use reveal::RevealRect;

/// Controls retain editing/value keys when embedded in menus: every native editing leaf.
fn is_editing_control(node: NodeRef<'_>) -> bool {
    super::nodes::native_leaf(node).is_some()
}

/// Whether `node` is an editable `TextInput`, single-line or multiline, that does not
/// declare itself disabled. Such a field shows its focus style after a click as well as
/// after Tab, as an `AppKit` field is ringed while it is first responder of the key window;
/// a read-only or disabled field never becomes first responder. A multiline one, like a
/// text view, has no ring of its own (`paint::focus_ring`).
pub(super) fn is_text_field(node: NodeRef<'_>) -> bool {
    matches!(
        node.kind(),
        dekto_core::NodeKind::Element(dekto_core::Kind::TextInput(input))
            if input.editable
                && !super::nodes::declares_disabled(&input.props)
    )
}

/// Whether `node` shows where the focus is after a click as well as after a key: a text field,
/// and a day of a calendar, as `AppKit` rings an `NSTextField` and an `NSDatePicker` that a
/// click made first responder, and no other control (desk-23).
fn shows_focus_after_a_click(node: NodeRef<'_>) -> bool {
    is_text_field(node) || super::paint::is_calendar_day(node)
}

/// One Tab waiting for JS to mount a logical row; never a queue of keystrokes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct PendingTraversal {
    pub(super) list: NodeId,
    pub(super) index: super::list_logical::LogicalRow,
    pub(super) reverse: bool,
}

/// A programmatic list scroll that a list keeps re-solving while its rows settle, or the
/// measured row that it is in.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum ScrollHold {
    /// Keep this logical row at its requested alignment.
    Index(dekto_core::IndexTarget),
    /// Keep the list at its content end.
    End,
    /// Keep a list at this offset while that is at its end. Rows estimated too short, or a
    /// viewport that its measured row is still to shrink, end before the place that was
    /// asked for, or in view of it: the list would stop short of it, and one that declares
    /// `stick_to_end` would follow an end that is not there. Anywhere else the anchor of
    /// the leading row keeps what the list shows.
    Offset(dekto_core::ScrollOffset),
    /// Take a measured list that showed nothing when it was told this, to its row, offset or
    /// end once it has content, and keep it there until the rows around the place have
    /// settled. It knows nothing of its rows before that, and takes those above the place for
    /// what they are not. Until then it stays at the edge it keeps.
    Refill(dekto_core::ScrollTarget),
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

/// Where the layer rule puts focus after a blocking layer opened or closed.
#[derive(Clone, Copy)]
pub(super) struct LayerFocus {
    pub(super) target: Option<NodeId>,
    /// Whether the target shows keyboard focus.
    pub(super) visible: bool,
}

/// What a primary press does to the focus, resolved from the node it hit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum PointerFocus {
    /// It focuses this node, the innermost ancestor of the hit that can take the focus.
    Take(NodeId),
    /// That ancestor is for the keyboard only ([`Focusable::Keyboard`]): the press leaves
    /// the focus where it is, and no node around that one takes it instead (HUE-1).
    Keep,
    /// No ancestor of the hit can take the focus, so what the press does besides (it
    /// selects a list row or text) decides.
    Unclaimed,
}

/// Input modality used when a newly opened menu chooses its initial focus, and when a
/// focus request arrives with nothing focused.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum LastInput {
    #[default]
    Pointer,
    Keyboard,
}

#[expect(
    clippy::struct_excessive_bools,
    reason = "modality, activation, its change and two target-kind caches vary independently; none is a state"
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
    /// The focus target shows its focus style and ring without `visible`
    /// (`shows_focus_after_a_click`). Cached on focus and declaration changes.
    shown_after_click: bool,
    pub(super) inactive: bool,
    /// Set while `Renderer::window_active` restyles what a change of key status touched, and
    /// `Renderer::restyle_covered` what a sheet did: those styles start no transition
    /// (hue-10).
    pub(super) key_changing: bool,
    /// The window's way to the system's password protection (PWD-1), while its session
    /// runs and the process has an owner for it; see `Renderer::settle_secure_input`.
    secure_input: Option<Claim>,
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
    pub(super) traversal: Option<PendingTraversal>,
    /// Measured lists settling a programmatic scroll, at most one hold per list. Newer
    /// keyboard navigation ends every hold. Pointer input ends only those of the lists it
    /// acts on (lst-13): a press those it lies in and that of a list whose row it focuses,
    /// a wheel those it reaches. A focus request ends only those of the lists around its
    /// target (CTL-1).
    pub(super) scroll_holds: NodeMap<ScrollHold>,
    pub(super) returns: NodeMap<ReturnTarget>,
    /// The nodes that declare `default_action`, pressable or not, kept at commit from the
    /// shared change bit: a window without one pays one emptiness test for an Enter.
    pub(super) default_actions: NodeSet,
    reorder_reveal: Option<ReorderReveal>,
    transition: Option<ModalTransition>,
    keys: HashMap<String, NodeId>,
    events: Vec<Event>,
    pub(super) visits: u64,
}

/// Whether Enter and Space activate `node` when it is focused: it has `press` and is
/// not a native editing leaf: not a `TextInput`, where both keys enter text (Enter
/// submits, Space types a space), nor a Slider or Stepper, which only adjust their value
/// from the keyboard.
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
        self.supersede_reveal();
        self.scroll_holds.clear();
    }

    /// `cancel_reveal` without the settling programmatic scrolls, which go on.
    pub(super) fn supersede_reveal(&mut self) {
        self.reveal = None;
        self.reorder_reveal = None;
        self.revealed = None;
        self.caret = None;
    }

    /// True only for the focus target of an active window, and only while it is
    /// keyboard-visible, a text field or a day of a calendar.
    pub(super) fn shows_ring_on(&self, id: NodeId) -> bool {
        self.target == Some(id) && (self.visible || self.shown_after_click) && !self.inactive
    }
}

impl Renderer {
    /// The window gained or lost key status. The looks that follow it change in the next
    /// frame and never fade, as `AppKit`'s do: a transition is for a change of the app's or of
    /// the pointer's, and a fading face would be apart from its text, whose ink has none.
    pub(crate) fn window_active(&mut self, tree: &Tree, active: bool) {
        let changed = self.focus.inactive == active;
        self.focus.inactive = !active;
        self.settle_secure_input(tree);
        if !changed {
            return;
        }
        if !active {
            self.dismiss_drawn_passives();
            self.stop_stepper(tree);
            // The release may go to another window; the drag ends with no event.
            self.cancel_reorder();
            self.disarm_window_drag();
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
            .filter(|_| self.focus.visible || self.focus.shown_after_click);
        if focused.is_none() && self.inactive_styled.is_empty() {
            return;
        }
        let mut pending = Pending::default();
        let mut effect = Effect::default();
        self.focus.key_changing = true;
        if let Some(id) = focused {
            self.restyle_state(tree, id, State::Focused, &mut pending, &mut effect);
        }
        // `inactive_style` (v53) follows the same flag in the same frame.
        self.restyle_inactive(tree, &mut pending, &mut effect);
        self.focus.key_changing = false;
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
        if let Some(choice) = self.choose_layer_focus(tree) {
            self.apply_layer_focus(tree, choice);
        }
    }

    /// Moves focus to the layer rule's choice, revealed in the next layout.
    pub(super) fn apply_layer_focus(&mut self, tree: &Tree, choice: LayerFocus) {
        self.change_focus(tree, choice.target, choice.visible);
        self.focus.reveal = choice.target;
    }

    /// Takes the prepared transition and resolves its focus without moving it. `None`
    /// when no blocking layer opened or closed.
    pub(super) fn choose_layer_focus(&mut self, tree: &Tree) -> Option<LayerFocus> {
        let ModalTransition { returned } = self.focus.transition.take()?;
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
            return Some(LayerFocus {
                target,
                visible: keyboard,
            });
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
        Some(LayerFocus {
            target,
            visible: self.focus.visible
                || target.is_some_and(|target| self.is_sheet_input(tree, target)),
        })
    }

    /// Whether the topmost layer is a sheet and `target` a `TextInput`. A sheet's initial
    /// text field is an editing destination, like pointer focus on `TextInput`, even when
    /// the opener did not use the keyboard.
    pub(super) fn is_sheet_input(&self, tree: &Tree, target: NodeId) -> bool {
        self.layers
            .topmost_blocking
            .is_some_and(|id| self.layers.sheets.contains(id))
            && tree.get(target).is_some_and(|node| {
                matches!(
                    node.kind(),
                    dekto_core::NodeKind::Element(dekto_core::Kind::TextInput(_))
                )
            })
    }

    pub(super) fn validate_focus(&mut self, tree: &Tree, changes: &dekto_core::ChangeSet) {
        if self.pointer.press.is_some_and(|id| !self.shown(tree, id)) {
            self.pointer.press = None;
        }
        if self.focus.target.is_some_and(|id| !self.eligible(tree, id)) {
            self.change_focus(tree, None, false);
        }
        self.refresh_shown_after_click(tree);
        self.settle_secure_input(tree);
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

    /// Re-reads `Focus::shown_after_click` after every commit, which may have patched the
    /// focused input's `editable` or accessibility declaration, a calendar's ring, or
    /// re-created the target under the same identity, and restyles the target when the
    /// answer changed. At most four nodes are read per commit; no change list is scanned.
    fn refresh_shown_after_click(&mut self, tree: &Tree) {
        let Some(target) = self.focus.target else {
            return;
        };
        let Some(node) = tree.get(target) else {
            unreachable!("validation cleared a focus target that is not live");
        };
        let shown = shows_focus_after_a_click(node);
        if shown == self.focus.shown_after_click {
            return;
        }
        self.focus.shown_after_click = shown;
        let mut pending = Pending::default();
        let mut effect = Effect::default();
        self.recompute_cursors(tree);
        self.update_cursor();
        self.restyle_state(tree, target, State::Focused, &mut pending, &mut effect);
        self.settle(tree, &pending, &mut effect);
    }

    /// Has `claim` follow this window from now on. The window's first
    /// [`Renderer::window_active`] settles it.
    pub(crate) fn follow_secure_input(&mut self, claim: Option<Claim>) {
        self.focus.secure_input = claim;
    }

    /// Gives up the system's password protection for good: the window closed, or its
    /// session failed, stopped or was replaced. Its frame may still take focus changes.
    pub(crate) fn end_secure_input(&mut self) {
        self.focus.secure_input = None;
    }

    /// Whether the person may be typing a secret in this window now: the window is key and
    /// its focus target is an editable `secure` input. A read-only one takes no keys.
    fn takes_secret(&self, tree: &Tree) -> bool {
        !self.focus.inactive
            && self
                .focus
                .target
                .and_then(|id| tree.get(id))
                .is_some_and(|node| {
                    matches!(
                        node.kind(),
                        dekto_core::NodeKind::Element(dekto_core::Kind::TextInput(input))
                            if input.secure && input.editable
                    )
                })
    }

    /// Holds or releases secure event input and the Roman input sources (PWD-1), in this
    /// call and without asking JS: the one decision behind both. It runs after every focus
    /// change (`move_focus` is the only one that sets the target), after every commit, which
    /// may have patched the focused input, and at every activation change. The session's
    /// end is the claim's.
    fn settle_secure_input(&self, tree: &Tree) {
        if let Some(claim) = &self.focus.secure_input {
            claim.set(self.takes_secret(tree));
        }
    }

    /// A press on `hit`: it ends any reveal, and the settling scroll of the lists `hit` is
    /// in (`end_holds_along`) and of those that the focus it takes is in. Other lists go on
    /// settling (lst-13).
    pub(super) fn pointer_focus(&mut self, tree: &Tree, hit: Option<NodeId>) {
        self.focus.traversal = None;
        self.focus.supersede_reveal();
        self.end_holds_along(tree, hit);
        if let PointerFocus::Take(target) = self.press_focus(tree, hit) {
            self.press_change_focus(tree, Some(target));
        }
    }

    /// `change_focus` for a press: a new target ends the settling scroll only of the lists it
    /// is in, as the press has ended those of the lists it lies in (lst-13).
    pub(super) fn press_change_focus(&mut self, tree: &Tree, target: Option<NodeId>) {
        if self.keeps_passive_responder(tree, target, false) {
            return;
        }
        if self.focus.target != target {
            self.end_holds_along(tree, target);
        }
        self.move_focus(tree, target, false);
    }

    /// Ends the settling scroll of `node`, if it is a list, and of every list it is inside.
    pub(super) fn end_holds_along(&mut self, tree: &Tree, node: Option<NodeId>) {
        if self.focus.scroll_holds.is_empty() {
            return;
        }
        let node = node.and_then(|id| tree.get(id));
        for node in std::iter::successors(node, |node| node.parent()) {
            self.focus.scroll_holds.remove(&node.id());
        }
    }

    /// Ends the settling scroll of every list that the latest frame painted under `position`,
    /// those a wheel there would be offered to (lst-13).
    pub(super) fn end_holds_under(&mut self, position: gpui::Point<gpui::Pixels>) {
        if self.focus.scroll_holds.is_empty() {
            return;
        }
        for ticket in self.hits.scroll_chain(position) {
            // Geometry is a frame old: a container a commit has destroyed since holds nothing.
            if let Some(slot) = self.nodes.redeem(ticket) {
                let id = self.nodes.get(slot).id;
                self.focus.scroll_holds.remove(&id);
            }
        }
    }

    /// `pointer_focus_target`, except that a combobox's button focuses its input.
    pub(super) fn press_focus(&self, tree: &Tree, hit: Option<NodeId>) -> PointerFocus {
        self.combobox_button_input(tree, hit)
            .map_or_else(|| self.pointer_focus_target(tree, hit), PointerFocus::Take)
    }

    /// Resolves the innermost eligible hit ancestor without changing focus or pending work.
    pub(super) fn pointer_focus_target(&self, tree: &Tree, hit: Option<NodeId>) -> PointerFocus {
        if hit.is_some_and(|id| self.passive_ancestor(id))
            || self
                .interaction
                .pointer
                .is_some_and(|position| self.passive_at(tree, position))
        {
            return PointerFocus::Unclaimed;
        }
        let mut cursor = hit.and_then(|id| tree.get(id));
        while let Some(node) = cursor {
            if self.eligible(tree, node.id()) {
                return if props(node).is_some_and(|props| props.focusable == Focusable::Keyboard) {
                    PointerFocus::Keep
                } else {
                    PointerFocus::Take(node.id())
                };
            }
            cursor = node.parent();
        }
        PointerFocus::Unclaimed
    }

    pub(super) fn change_focus(&mut self, tree: &Tree, target: Option<NodeId>, visible: bool) {
        if self.keeps_passive_responder(tree, target, visible) {
            return;
        }
        if self.focus.target != target {
            self.focus.scroll_holds.clear();
        }
        self.move_focus(tree, target, visible);
    }

    /// Selectable text and split dividers can explicitly clear focus after the ordinary
    /// pointer resolver. A passive press must preserve that responder too.
    fn keeps_passive_responder(&self, tree: &Tree, target: Option<NodeId>, visible: bool) -> bool {
        !self.layers.passive.is_empty()
            && target.is_none()
            && self.pointer_button_held()
            && !visible
            && self.focus.last_input == LastInput::Pointer
            && self.focus.target.is_some_and(|id| self.eligible(tree, id))
            && self
                .interaction
                .pointer
                .is_some_and(|position| self.passive_at(tree, position))
    }

    /// The focus change itself: one blur and focus pair when the target changes. Unlike
    /// `change_focus` it clears focus whatever the pointer is doing, and it leaves every
    /// list's settling scroll alone.
    pub(super) fn move_focus(&mut self, tree: &Tree, target: Option<NodeId>, visible: bool) {
        let previous = self.focus.target;
        let was_visible = self.focus.visible;
        if previous != target {
            self.stop_stepper(tree);
        }
        self.focus.target = target;
        self.focus.visible = visible;
        self.settle_secure_input(tree);
        let mut pending = Pending::default();
        let mut effect = Effect::default();
        if previous != target {
            self.focus.selectable_list = target.is_some_and(|id| tree.list_selection(id).is_some());
            self.focus.shown_after_click = target
                .and_then(|id| tree.get(id))
                .is_some_and(shows_focus_after_a_click);
            self.focus.traversal = None;
            self.focus.supersede_reveal();
            self.focus.space = None;
            self.set_pressed(tree, self.pointer.press, &mut pending, &mut effect);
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
            props.focusable.takes_focus()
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

/// Passive root layers have no keyboard entry, including a focusable layer itself.
pub(super) fn passive(props: &Props) -> bool {
    matches!(props.layer.as_deref(), Some(dekto_core::Layer::Popover(layer))
        if layer.navigation == dekto_core::PopoverNavigation::None)
}
