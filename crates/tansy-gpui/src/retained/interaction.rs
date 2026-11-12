//! Native hover and pressed state, evaluated on the main thread from the hit regions of
//! the latest frame; nothing here calls into JS or waits for it.
//!
//! Hover follows CSS `:hover`: the node hover resolves to under the pointer (see `hit`)
//! and every ancestor up to the window root form the hovered chain. A move that changes
//! that node walks up from it only until it meets the current chain, so it costs the
//! nodes entering and leaving hover. Pressed follows CSS `:active`: a primary press-down
//! presses the node a release there would deliver to, and its ancestors, until release.
//!
//! Each node entering or leaving a state is restyled by the overlay that state applies,
//! and only as far as that overlay reaches (`overlay::reach`): paint-only fields update
//! the node's decoration, text fields rebuild its paragraph, layout fields restyle it for
//! Taffy as an ordinary style update would.
//!
//! The pointer cursor is the innermost cursor declared along the hovered chain. Each
//! chain entry stores the cursor in effect at it, so appending entries resolves it too.
use super::{Pending, Renderer, nodes::Content, props};
use crate::overlay::{self, Activity, State};
use gpui::{Pixels, Point};
use std::collections::{HashMap, HashSet};
use tansy_core::{ChangeSet, Cursor, Kind, NodeId, NodeKind, NodeRef, Tree};

/// The cursor hovered `node` declares: its effective style's, else the I-beam for a
/// `TextInput`, as a browser shows over a text field.
fn declared_cursor(node: NodeRef<'_>, pressed: bool, focused: bool) -> Option<Cursor> {
    props(node)
        .and_then(|props| overlay::own_cursor(props, pressed, focused))
        .or_else(|| {
            matches!(node.kind(), NodeKind::Element(Kind::TextInput(_))).then_some(Cursor::Text)
        })
}

/// One node of a chain and the cursor in effect at it.
#[derive(Clone, Copy, Debug)]
struct Entry {
    id: NodeId,
    /// The cursor this node declares, else the one in effect at its parent.
    cursor: Option<Cursor>,
}

/// A path of nodes from a window root down to one node, root first.
#[derive(Default)]
pub(super) struct Chain {
    entries: Vec<Entry>,
    /// Position of each entry's node in `entries`.
    positions: HashMap<NodeId, usize>,
}

impl Chain {
    pub(super) fn contains(&self, id: NodeId) -> bool {
        self.positions.contains_key(&id)
    }

    fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    fn innermost(&self) -> Option<NodeId> {
        self.entries.last().map(|entry| entry.id)
    }

    fn cursor(&self) -> Option<Cursor> {
        self.entries.last().and_then(|entry| entry.cursor)
    }

    fn ids(&self) -> impl Iterator<Item = NodeId> + '_ {
        self.entries.iter().map(|entry| entry.id)
    }

    /// Appends `id` below the current innermost entry.
    fn push(&mut self, id: NodeId, own: Option<Cursor>) {
        let cursor = own.or_else(|| self.cursor());
        let previous = self.positions.insert(id, self.entries.len());
        debug_assert!(previous.is_none(), "a chain visits each node once");
        self.entries.push(Entry { id, cursor });
    }

    /// Keeps the outermost `len` entries; the others are appended to `removed`,
    /// innermost first.
    fn truncate(&mut self, len: usize, removed: &mut Vec<NodeId>) {
        while self.entries.len() > len {
            let Some(entry) = self.entries.pop() else {
                unreachable!("the loop condition guarantees an entry");
            };
            self.positions.remove(&entry.id);
            removed.push(entry.id);
        }
    }

    /// Re-derives every entry's cursor after the cursors nodes declare changed.
    pub(super) fn recompute_cursors(&mut self, own: impl Fn(NodeId) -> Option<Cursor>) {
        let mut inherited = None;
        for entry in &mut self.entries {
            inherited = own(entry.id).or(inherited);
            entry.cursor = inherited;
        }
    }
}

/// Pointer, hover and press state of one surface.
#[derive(Default)]
pub(super) struct Interaction {
    /// Latest pointer position in window coordinates; `None` while outside the window.
    pointer: Option<Point<Pixels>>,
    /// The node hover last resolved to. Compared before any chain work, so a move that
    /// stays on the same node costs only the hit query.
    target: Option<NodeId>,
    hovered: Chain,
    /// The node a held press will deliver to, and its ancestors; empty when no press.
    pressed: Chain,
    /// A commit moved or destroyed a hovered node, so its chain may no longer be the
    /// path to the root: the next resolution rebuilds it in full.
    stale: bool,
    cursor: Option<Cursor>,
}

impl Interaction {
    /// Whether `id` is hovered and whether it is pressed.
    pub(super) fn activity(&self, id: NodeId) -> Activity {
        Activity {
            focused: false,
            hovered: self.hovered.contains(id),
            pressed: self.pressed.contains(id),
        }
    }
}

/// What a change of hover or press state needs before it shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Effect {
    /// A node's drawn style or the cursor changed: draw a frame.
    pub(super) repaint: bool,
    /// A layout-affecting overlay was applied or removed: lay out before drawing.
    pub(super) relayout: bool,
}

/// The outcome of a button release.
pub(crate) struct Release {
    /// The press target the release completes, if any.
    pub(crate) target: Option<NodeId>,
    /// The pressed overlays it removed need a frame.
    pub(crate) repaint: bool,
}

/// `node` and every ancestor, root first.
fn path(node: NodeRef<'_>) -> Vec<NodeRef<'_>> {
    let mut nodes: Vec<NodeRef<'_>> =
        std::iter::successors(Some(node), |node| node.parent()).collect();
    nodes.reverse();
    nodes
}

impl Renderer {
    /// The pointer moved to `position` in window coordinates. Returns whether a frame
    /// must be drawn. Replayed positions do not recompute hover or menu focus.
    pub(crate) fn pointer_moved(&mut self, tree: &Tree, position: Point<Pixels>) -> bool {
        if self.interaction.pointer == Some(position) {
            return false;
        }
        self.interaction.pointer = Some(position);
        let target = self.hits.hover_target(position);
        let focus_changed = self.menu_pointer_focus(tree, position, target);
        self.hover(tree, target).repaint || focus_changed
    }

    /// The pointer left the window: nothing is hovered. Returns whether a frame must be
    /// drawn.
    pub(crate) fn pointer_left(&mut self, tree: &Tree) -> bool {
        self.interaction.pointer = None;
        self.hover(tree, None).repaint
    }

    /// Primary-button press-down at `position` in window coordinates: marks the press
    /// regions under it and presses the node a release there would deliver to. Returns
    /// whether a frame must be drawn.
    pub(crate) fn press(&mut self, tree: &Tree, position: Point<Pixels>) -> bool {
        self.focus.last_input = super::focus::LastInput::Pointer;
        self.interaction.pointer = Some(position);
        let hit = self.hits.hover_target(position);
        self.pointer_focus(tree, hit);
        let target = self.hits.press(position);
        self.focus.pointer_press = target;
        let mut pending = Pending::default();
        let mut effect = Effect::default();
        self.set_pressed(tree, target, &mut pending, &mut effect);
        self.settle(tree, &pending, &mut effect);
        effect.repaint
    }

    /// Button release at `position`. Any release ends the press, as it clears every
    /// press mark, and any slider drag, queueing its `slide_end`; a primary release
    /// also returns the press target it completes.
    pub(crate) fn release(
        &mut self,
        tree: &Tree,
        position: Point<Pixels>,
        primary: bool,
    ) -> Release {
        self.interaction.pointer = Some(position);
        let target = self.hits.release(position, primary);
        let mut pending = Pending::default();
        let mut effect = Effect::default();
        self.focus.pointer_press = None;
        self.input_drag = None;
        self.end_slider_drag(tree);
        self.set_pressed(tree, self.focus.space, &mut pending, &mut effect);
        self.settle(tree, &pending, &mut effect);
        Release {
            target,
            repaint: effect.repaint,
        }
    }

    /// The cursor the latest state resolves to.
    pub(crate) fn cursor(&self) -> Cursor {
        self.interaction.cursor.unwrap_or(Cursor::Default)
    }

    /// Records the pointer position carried by an input event that resolves no hover
    /// itself, such as a wheel event; the frame it causes resolves hover there.
    pub(super) fn pointer_at(&mut self, position: Point<Pixels>) {
        self.interaction.pointer = Some(position);
    }

    /// Resolves hover at the stationary pointer against regions just recorded, for a
    /// frame whose content may have moved under it. Applies what changed and reports
    /// what the frame must redo.
    pub(super) fn rehover(&mut self, tree: &Tree) -> Effect {
        let target = self
            .interaction
            .pointer
            .and_then(|pointer| self.hits.hover_target_scan(pointer));
        let effect = self.hover(tree, target);
        if effect.relayout {
            self.measurement_retry = Some(self.measurement_frame);
        }
        effect
    }

    /// Moves hover to `target` and its ancestors.
    fn hover(&mut self, tree: &Tree, target: Option<NodeId>) -> Effect {
        // Regions are a frame old: a target destroyed since then hovers nothing.
        let target = target.and_then(|id| tree.get(id));
        let id = target.map(NodeRef::id);
        if id == self.interaction.target && !self.interaction.stale {
            return Effect::default();
        }
        self.interaction.target = id;
        let mut left = Vec::new();
        let mut entered = Vec::new();
        if std::mem::take(&mut self.interaction.stale) {
            self.rebuild_hover(target, &mut left, &mut entered);
        } else {
            self.extend_hover(target, &mut left, &mut entered);
        }
        let mut pending = Pending::default();
        let mut effect = Effect::default();
        for &id in left.iter().chain(&entered) {
            self.restyle_state(tree, id, State::Hovered, &mut pending, &mut effect);
        }
        effect.repaint |= self.update_cursor();
        self.settle(tree, &pending, &mut effect);
        effect
    }

    /// Replaces the hovered chain below its deepest node that is an ancestor of
    /// `target`, walking up only that far: O(nodes entering + nodes leaving).
    fn extend_hover(
        &mut self,
        target: Option<NodeRef<'_>>,
        left: &mut Vec<NodeId>,
        entered: &mut Vec<NodeId>,
    ) {
        let chain = &self.interaction.hovered;
        let mut kept = 0;
        let mut above: Vec<NodeRef<'_>> = Vec::new();
        let mut cursor = target;
        while let Some(node) = cursor {
            if let Some(&position) = chain.positions.get(&node.id()) {
                kept = position + 1;
                break;
            }
            above.push(node);
            cursor = node.parent();
        }
        self.interaction.hovered.truncate(kept, left);
        for node in above.into_iter().rev() {
            self.push_hovered(node);
            entered.push(node.id());
        }
    }

    /// Rebuilds the hovered chain from `target` to the root, for a chain a commit may
    /// have broken: O(depth). Nodes in both the old and new chain neither leave nor enter.
    fn rebuild_hover(
        &mut self,
        target: Option<NodeRef<'_>>,
        left: &mut Vec<NodeId>,
        entered: &mut Vec<NodeId>,
    ) {
        let mut old = Vec::new();
        self.interaction.hovered.truncate(0, &mut old);
        for node in target.map(path).unwrap_or_default() {
            self.push_hovered(node);
        }
        let hovered = &self.interaction.hovered;
        left.extend(old.iter().copied().filter(|&id| !hovered.contains(id)));
        let old: HashSet<NodeId> = old.into_iter().collect();
        entered.extend(hovered.ids().filter(|id| !old.contains(id)));
    }

    fn push_hovered(&mut self, node: NodeRef<'_>) {
        let pressed = self.interaction.pressed.contains(node.id());
        let own = declared_cursor(node, pressed, self.focus.shows_ring_on(node.id()));
        self.interaction.hovered.push(node.id(), own);
    }

    /// Presses `target` and its ancestors, or releases when `None`. O(depth).
    pub(super) fn set_pressed(
        &mut self,
        tree: &Tree,
        target: Option<NodeId>,
        pending: &mut Pending,
        effect: &mut Effect,
    ) {
        let mut old = Vec::new();
        self.interaction.pressed.truncate(0, &mut old);
        let target = target.and_then(|id| tree.get(id));
        let space = self
            .focus
            .space
            .filter(|&id| self.shown(tree, id))
            .and_then(|id| tree.get(id));
        for node in target
            .map(path)
            .unwrap_or_default()
            .into_iter()
            .chain(space.map(path).unwrap_or_default())
        {
            if !self.interaction.pressed.contains(node.id()) {
                self.interaction.pressed.push(node.id(), None);
            }
        }
        let pressed = &self.interaction.pressed;
        let mut changed: Vec<NodeId> = old
            .iter()
            .copied()
            .filter(|&id| !pressed.contains(id))
            .collect();
        let old: HashSet<NodeId> = old.into_iter().collect();
        changed.extend(pressed.ids().filter(|id| !old.contains(id)));
        if changed.is_empty() {
            return;
        }
        for &id in &changed {
            self.restyle_state(tree, id, State::Pressed, pending, effect);
        }
        // Pressed overlays may declare cursors of hovered nodes.
        self.recompute_cursors(tree);
        effect.repaint |= self.update_cursor();
    }

    /// Restyles node `id`, whose `state` just changed, by that state's overlay.
    pub(super) fn restyle_state(
        &mut self,
        tree: &Tree,
        id: NodeId,
        state: State,
        pending: &mut Pending,
        effect: &mut Effect,
    ) {
        // Destroyed nodes and the root have no style to change.
        let Some(node) = tree.get(id) else {
            return;
        };
        let Some(overlay) = props(node).and_then(|props| state.overlay(props)) else {
            return;
        };
        let reach = overlay::reach(overlay);
        if reach.layout
            || overlay.font_size.is_some()
            || overlay.font_weight.is_some()
            || overlay.line_height.is_some()
        {
            self.invalidate_row_ancestry(node, &mut HashSet::new());
        }
        let Some(slot) = self.nodes.slot(id) else {
            // A span draws through its paragraph's runs.
            if reach.text {
                self.queue_owner(node, pending);
                effect.repaint = true;
            }
            return;
        };
        if reach.paint
            || reach.layout
            // Indicator color is paint data, although text owns color for other kinds.
            || (overlay.color.is_some()
                && matches!(
                    node.kind(),
                    tansy_core::NodeKind::Element(tansy_core::Kind::ActivityIndicator(_))
                ))
        {
            self.refresh_style(slot, node);
            effect.repaint = true;
        }
        if reach.layout {
            self.queue_restyle(slot);
            self.queue_growth(slot, pending);
            effect.relayout = true;
        }
        if reach.text && matches!(self.nodes.get(slot).content, Content::Paragraph(_)) {
            self.queue_paragraph(slot, pending);
            effect.repaint = true;
        }
        if reach.text && matches!(self.nodes.get(slot).content, Content::Input(_)) {
            // A font size or line height overlay changes the input's measure.
            let writes = self.counters.layout_writes;
            self.refresh_input(slot, node);
            effect.repaint = true;
            effect.relayout |= self.counters.layout_writes != writes;
        }
    }

    /// Runs the growth propagation and paragraph rebuilds an overlay change queued.
    pub(super) fn settle(&mut self, tree: &Tree, pending: &Pending, effect: &mut Effect) {
        debug_assert!(pending.fresh.is_empty() && pending.retire.is_empty());
        debug_assert!(
            pending.resync.is_empty(),
            "overlays never change visibility"
        );
        self.propagate_growth(tree, &pending.growth);
        for &slot in &pending.paragraphs {
            effect.relayout |= self.rebuild_paragraph(tree, slot);
        }
    }

    pub(super) fn recompute_cursors(&mut self, tree: &Tree) {
        let Interaction {
            hovered, pressed, ..
        } = &mut self.interaction;
        hovered.recompute_cursors(|id| {
            tree.get(id).and_then(|node| {
                declared_cursor(node, pressed.contains(id), self.focus.shows_ring_on(id))
            })
        });
    }

    /// Stores the cursor the hovered chain resolves to; returns whether it changed.
    pub(super) fn update_cursor(&mut self) -> bool {
        let cursor = self.interaction.hovered.cursor();
        let changed = cursor != self.interaction.cursor;
        self.interaction.cursor = cursor;
        changed
    }

    /// Keeps hover and press state consistent with a commit already applied to derived
    /// state: a press ends when its target is destroyed, detached or hidden and follows
    /// it when it moves; a moved or destroyed hovered node makes the next resolution
    /// rebuild the chain; changed styles along the chain re-derive the cursor. Free with
    /// nothing hovered or pressed; otherwise two set lookups per changed node, plus
    /// O(depth) while a press is held or when a chain is affected.
    pub(super) fn commit_interaction(&mut self, tree: &Tree, changes: &ChangeSet) {
        self.commit_slider_drag(tree);
        if self.interaction.hovered.is_empty() && self.interaction.pressed.is_empty() {
            return;
        }
        let mut press_moved = false;
        let mut cursors = false;
        for change in &changes.live {
            let hovered = self.interaction.hovered.contains(change.id);
            let pressed = self.interaction.pressed.contains(change.id);
            if change.parent {
                self.interaction.stale |= hovered;
                press_moved |= pressed;
            }
            cursors |= (hovered || pressed)
                && (change.style
                    || change.focus_style
                    || change.hover_style
                    || change.pressed_style);
        }
        for &id in &changes.destroyed {
            self.interaction.stale |= self.interaction.hovered.contains(id);
            press_moved |= self.interaction.pressed.contains(id);
        }
        let mut pending = Pending::default();
        let mut effect = Effect::default();
        if let Some(target) = self.interaction.pressed.innermost() {
            if !self.shown(tree, target) {
                self.set_pressed(tree, None, &mut pending, &mut effect);
            } else if press_moved {
                self.set_pressed(tree, Some(target), &mut pending, &mut effect);
            }
        }
        if cursors {
            self.recompute_cursors(tree);
            self.update_cursor();
        }
        self.settle(tree, &pending, &mut effect);
    }

    /// Whether `id` is live, attached under this surface's root and has no hidden
    /// ancestor, itself included.
    pub(super) fn shown(&self, tree: &Tree, id: NodeId) -> bool {
        let root = self.nodes.get(self.root).id;
        let mut cursor = tree.get(id);
        while let Some(node) = cursor {
            if props(node).is_some_and(|props| props.hidden || super::layer_closed(props)) {
                return false;
            }
            if node.id() == root {
                return true;
            }
            cursor = node.parent();
        }
        false
    }

    /// Nodes in the hovered chain, root first.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn hovered(&self) -> Vec<NodeId> {
        self.interaction.hovered.ids().collect()
    }

    /// Nodes in the pressed chain, root first.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn pressed(&self) -> Vec<NodeId> {
        self.interaction.pressed.ids().collect()
    }
}
