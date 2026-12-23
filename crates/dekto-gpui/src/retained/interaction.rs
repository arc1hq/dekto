//! Native hover and pressed state, evaluated on the main thread from the hit regions of
//! the latest frame; nothing here calls into JS or waits for it.
//!
//! Hover follows CSS `:hover`: the node hover resolves to under the pointer (see `hit`)
//! and every ancestor up to the window root form the hovered chain. A move that changes
//! that node walks up from it only until it meets the current chain, so it costs the
//! nodes entering and leaving hover. Pressed follows CSS `:active`: a primary press-down
//! presses the node a release there would deliver to, and its ancestors, until release.
//! The Texts directly in that node are pressed with it, so a button can darken its title.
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
use dekto_core::{ChangeSet, Cursor, Kind, NodeId, NodeKind, NodeMap, NodeRef, NodeSet, Tree};
use gpui::{Pixels, Point};

/// The cursor hovered `node` declares: its effective style's, else the I-beam for a
/// `TextInput`, as a browser shows over a text field. `inactive` is the window's state,
/// which selects `inactive_style` (v53).
fn declared_cursor(
    node: NodeRef<'_>,
    pressed: bool,
    focused: bool,
    inactive: bool,
    selected: impl Fn(NodeId) -> bool,
) -> Option<Cursor> {
    let properties = props(node)?;
    if let Some(cursor) = properties
        .selected_style
        .style()
        .filter(|_| selected(node.id()))
        .and_then(|style| style.cursor)
        .or_else(|| overlay::own_cursor(properties, pressed, focused, inactive))
    {
        return Some(cursor);
    }
    if matches!(node.kind(), NodeKind::Element(Kind::TextInput(_))) {
        return Some(Cursor::Text);
    }
    let selectable_root = matches!(node.kind(), NodeKind::Element(Kind::Text(_)))
        && properties.selectable
        && !matches!(
            node.parent().map(NodeRef::kind),
            Some(NodeKind::Element(Kind::Text(_)))
        );
    if selectable_root
        && !std::iter::successors(Some(node), |node| node.parent())
            .any(|ancestor| props(ancestor).is_some_and(|properties| properties.press))
    {
        return Some(Cursor::Text);
    }
    // A pressable span suppresses the inferred I-beam, but an explicit ancestor
    // cursor still wins. Other nodes retain the ordinary inherited cursor path.
    if properties.press {
        let mut selectable = false;
        for ancestor in std::iter::successors(node.parent(), |node| node.parent()) {
            if let Some(properties) = props(ancestor) {
                if let Some(cursor) = properties
                    .selected_style
                    .style()
                    .filter(|_| selected(ancestor.id()))
                    .and_then(|style| style.cursor)
                    .or_else(|| overlay::own_cursor(properties, pressed, focused, inactive))
                {
                    return Some(cursor);
                }
                selectable |= matches!(ancestor.kind(), NodeKind::Element(Kind::Text(_)))
                    && properties.selectable;
            }
        }
        if selectable {
            return Some(Cursor::Default);
        }
    }
    None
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
    positions: NodeMap<usize>,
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

/// The nodes a held press or Space key presses; empty when neither is held.
#[derive(Default)]
struct Pressed {
    /// The node the press will deliver to, and its ancestors.
    chain: Chain,
    /// Its labels (see [`labels`]).
    labels: NodeSet,
}

impl Pressed {
    fn contains(&self, id: NodeId) -> bool {
        self.chain.contains(id) || self.labels.contains(&id)
    }

    fn ids(&self) -> impl Iterator<Item = NodeId> + '_ {
        self.chain.ids().chain(self.labels.iter().copied())
    }
}

/// The labels of a View a press goes to: the Texts directly in it that take no press of
/// their own. O(its children), once for each press.
fn labels(target: NodeRef<'_>) -> impl Iterator<Item = NodeId> + '_ {
    let view = matches!(target.kind(), NodeKind::Element(Kind::View(_)));
    target
        .children()
        .filter(move |child| {
            view && matches!(child.kind(), NodeKind::Element(Kind::Text(props)) if !props.press)
        })
        .map(NodeRef::id)
}

/// Pointer, hover and press state of one surface.
#[derive(Default)]
pub(super) struct Interaction {
    pub(super) selection_styles: super::nodes::SelectionStyles,
    /// Latest pointer position in window coordinates; `None` while outside the window.
    pub(super) pointer: Option<Point<Pixels>>,
    /// The node hover last resolved to. Compared before any chain work, so a move that
    /// stays on the same node costs only the hit query.
    target: Option<NodeId>,
    pub(super) hovered: Chain,
    pressed: Pressed,
    /// A commit moved or destroyed a hovered node, so its chain may no longer be the
    /// path to the root: the next resolution rebuilds it in full.
    stale: bool,
    cursor: Option<Cursor>,
    tooltip_owner: Option<NodeId>,
    button_held: bool,
    pub(super) divider: super::split::DividerInput,
    /// The pointer rests on an outline disclosure slot, which shows the arrow.
    pub(super) over_disclosure: bool,
}

impl Interaction {
    /// Latest pointer position in window coordinates; `None` while outside the window.
    pub(super) fn pointer_position(&self) -> Option<Point<Pixels>> {
        self.pointer
    }

    /// Whether `id` is hovered and whether it is pressed.
    pub(super) fn activity(&self, id: NodeId) -> Activity {
        Activity {
            // The window's state is the renderer's; callers set it.
            inactive: false,
            focused: false,
            hovered: self.hovered.contains(id),
            pressed: self.pressed.contains(id),
            drop_target: false,
            selected: self.selection_styles.active.contains(&id),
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
        let hover = self.hover(tree, target).repaint;
        let tooltip_changed = self.move_tooltip(position);
        let divider_changed = self.hover_divider(position);
        let disclosure_changed = self.hover_disclosure(Some(position), false);
        // Only shown overlay indicators have strips to hold, so at rest this is free.
        let indicator_changed = self.animation.hover_indicators(Some(position));
        hover
            || focus_changed
            || tooltip_changed
            || divider_changed
            || disclosure_changed
            || indicator_changed
    }

    /// Runs only for real `MouseMove` dispatch, before the ordinary hover position updates.
    pub(super) fn combobox_pointer_moved(
        &mut self,
        tree: &mut Tree,
        position: Point<Pixels>,
    ) -> bool {
        if self.comboboxes.link.is_none() || self.interaction.pointer == Some(position) {
            return false;
        }
        self.hover_combobox_row(tree, position)
    }

    /// The pointer left the window: nothing is hovered. Returns whether a frame must be
    /// drawn.
    pub(crate) fn pointer_left(&mut self, tree: &Tree) -> bool {
        let shown = self.shown_tooltip().is_some();
        self.interaction.pointer = None;
        let effect = self.hover(tree, None);
        self.hide_tooltip(false);
        let disclosure = self.hover_disclosure(None, false);
        let stepper = self.pointer.holds::<super::stepper::Hold>();
        self.revalidate_stepper(tree);
        let indicator = self.animation.hover_indicators(None);
        effect.repaint || shown || disclosure || stepper || indicator
    }

    /// Whether a press is held, so pointer-only responder rules do not affect other actions.
    pub(super) fn pointer_button_held(&self) -> bool {
        self.interaction.button_held
    }

    /// Primary-button press-down at `position` in window coordinates: marks the press
    /// regions under it and presses the node a release there would deliver to. Returns
    /// whether a frame must be drawn.
    pub(crate) fn press(&mut self, tree: &Tree, position: Point<Pixels>) -> bool {
        self.tooltip_press();
        self.focus.last_input = super::focus::LastInput::Pointer;
        self.interaction.pointer = Some(position);
        let hit = self.hits.hover_target(position);
        // A list of empty rows has no hit region of its own.
        self.end_holds_under(position);
        self.pointer_focus(tree, hit);
        let target = self.hits.press(position);
        self.pointer.press = target;
        let mut pending = Pending::default();
        let mut effect = Effect::default();
        self.set_pressed(tree, target, &mut pending, &mut effect);
        self.settle(tree, &pending, &mut effect);
        effect.repaint
    }

    /// Button release at `position`. Any release ends the press, as it clears every
    /// press mark, and the held claim, queueing a slider's `slide_end`; a primary
    /// release also returns the press target it completes. The surface's release
    /// listener ends a window move or a reorder before this runs.
    pub(crate) fn release(
        &mut self,
        tree: &Tree,
        position: Point<Pixels>,
        primary: bool,
    ) -> Release {
        self.interaction.button_held = false;
        self.interaction.pointer = Some(position);
        let target = self.hits.release(position, primary);
        let mut pending = Pending::default();
        let mut effect = Effect::default();
        self.pointer.press = None;
        let claim = self.end_held_claim(tree);
        self.set_pressed(tree, self.focus.space, &mut pending, &mut effect);
        self.settle(tree, &pending, &mut effect);
        Release {
            target,
            repaint: effect.repaint || claim,
        }
    }

    /// Ends a held press without completing it, for a release this surface will not
    /// see: an alert sheet or another window takes the input. Clears every press mark,
    /// so no later release completes it, the pressed chain of a pointer or Space press,
    /// a list-selection press, and the held claim as `release` does: an input or text
    /// drag keeps its selection, a slider queues its `slide_end`. A window move or a
    /// reorder stays (see `Claim`). Posts no `press`. Returns whether a frame must be
    /// drawn; with nothing held it changes nothing and returns false.
    pub(crate) fn cancel_press(&mut self, tree: &Tree) -> bool {
        self.hits.cancel_presses();
        self.cancel_selection_press();
        self.interaction.button_held = false;
        // The consumed press's release will not arrive, so it must not swallow the next.
        self.pointer_consumed = false;
        self.pointer.press = None;
        // The Space key-up goes elsewhere too; a later one finds no press to complete.
        self.focus.space = None;
        let claim = self.end_held_claim(tree);
        let mut pending = Pending::default();
        let mut effect = Effect::default();
        self.set_pressed(tree, None, &mut pending, &mut effect);
        self.settle(tree, &pending, &mut effect);
        effect.repaint || claim
    }

    /// The cursor the latest state resolves to: the arrow over a disclosure slot.
    pub(crate) fn cursor(&self) -> Cursor {
        if self.interaction.over_disclosure {
            return Cursor::Default;
        }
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
        if self.file_drag.is_some() {
            // Hover stays off during a file drag; its target follows content that
            // moved under the still pointer instead.
            let hit = self
                .interaction
                .pointer
                .and_then(|pointer| self.hits.hover_target_scan(pointer));
            let effect = self.retarget_drop(tree, hit);
            if effect.relayout {
                self.lists.measurement.request_retry();
            }
            return effect;
        }
        let target = self
            .interaction
            .pointer
            .and_then(|pointer| self.hits.hover_target_scan(pointer));
        let old_owner = self.interaction.tooltip_owner;
        // Read at render after this pass, so a slot that moved under the pointer
        // changes the cursor in this frame.
        self.hover_disclosure(self.interaction.pointer, true);
        let effect = self.hover(tree, target);
        if old_owner != self.interaction.tooltip_owner {
            self.hide_tooltip(self.interaction.button_held);
        }
        if effect.relayout {
            self.lists.measurement.request_retry();
        }
        effect
    }

    /// Nothing is hovered while the pointer stays put, as at the start of a file drag.
    /// Returns whether a frame must be drawn.
    pub(super) fn clear_hover(&mut self, tree: &Tree) -> bool {
        let effect = self.hover(tree, None);
        effect.repaint || effect.relayout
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
        self.resolve_tooltip_owner(tree);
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
        let old: NodeSet = old.into_iter().collect();
        entered.extend(hovered.ids().filter(|id| !old.contains(id)));
    }

    fn push_hovered(&mut self, node: NodeRef<'_>) {
        let pressed = self.interaction.pressed.contains(node.id());
        let own = declared_cursor(
            node,
            pressed,
            self.focus.shows_ring_on(node.id()),
            self.focus.inactive,
            |id| self.interaction.selection_styles.active.contains(&id),
        );
        self.interaction.hovered.push(node.id(), own);
    }

    /// Presses `target`, its ancestors and its labels, or releases when `None`. O(depth +
    /// the target's children).
    pub(super) fn set_pressed(
        &mut self,
        tree: &Tree,
        target: Option<NodeId>,
        pending: &mut Pending,
        effect: &mut Effect,
    ) {
        let mut old = Vec::new();
        self.interaction.pressed.chain.truncate(0, &mut old);
        old.extend(self.interaction.pressed.labels.drain());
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
            if !self.interaction.pressed.chain.contains(node.id()) {
                self.interaction.pressed.chain.push(node.id(), None);
            }
        }
        for node in target.into_iter().chain(space) {
            self.interaction.pressed.labels.extend(labels(node));
        }
        let pressed = &self.interaction.pressed;
        let mut changed: Vec<NodeId> = old
            .iter()
            .copied()
            .filter(|&id| !pressed.contains(id))
            .collect();
        let old: NodeSet = old.into_iter().collect();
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
        #[cfg(feature = "test-support")]
        crate::headless::record_restyle();
        // Destroyed nodes and the root have no style to change.
        let Some(node) = tree.get(id) else {
            return;
        };
        let Some(overlay) = props(node).and_then(|props| state.overlay(props)) else {
            return;
        };
        self.restyle_overlay(node, overlay, pending, effect);
    }

    /// Applies the consequences of an overlay, including one just removed by a commit.
    pub(super) fn restyle_overlay(
        &mut self,
        node: NodeRef<'_>,
        overlay: &dekto_core::Style,
        pending: &mut Pending,
        effect: &mut Effect,
    ) {
        let id = node.id();
        let reach = overlay::reach(overlay);
        if reach.layout
            || overlay.font_size.is_some()
            || overlay.font_weight.is_some()
            || overlay.font_family.is_some()
            || overlay.font_style.is_some()
            || overlay.font_numeric_spacing.is_some()
            || overlay.line_height.is_some()
        {
            self.invalidate_row_ancestry(node, &mut NodeSet::default());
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
                    dekto_core::NodeKind::Element(dekto_core::Kind::ActivityIndicator(_))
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
            hovered,
            pressed,
            selection_styles,
            ..
        } = &mut self.interaction;
        hovered.recompute_cursors(|id| {
            tree.get(id).and_then(|node| {
                declared_cursor(
                    node,
                    pressed.contains(id),
                    self.focus.shows_ring_on(id),
                    self.focus.inactive,
                    |id| selection_styles.active.contains(&id),
                )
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
    /// rebuild the chain; changed styles along the chain re-derive the cursor. A label that
    /// comes or goes while its node is held is pressed or released with the commit. Free with
    /// nothing hovered or pressed; otherwise a few set lookups per changed node, plus
    /// O(depth) while a press is held or when a chain is affected.
    pub(super) fn commit_interaction(&mut self, tree: &Tree, changes: &ChangeSet) {
        self.commit_window_drag(tree);
        self.commit_selection_styles(tree, changes);
        self.commit_text_selection(tree, changes);
        self.commit_slider_drag(tree);
        self.revalidate_stepper(tree);
        self.commit_split_drag(tree);
        let tooltip_changed = changes
            .live
            .iter()
            .any(|change| change.tooltip && self.interaction.hovered.contains(change.id));
        if tooltip_changed {
            self.retarget_tooltip(tree);
        }
        if self
            .interaction
            .tooltip_owner
            .is_some_and(|owner| !self.shown(tree, owner))
        {
            self.interaction.tooltip_owner = None;
            // A second batch can restore visibility before rehover sees the loss.
            // Force the next hover to resolve ownership even at the same target.
            self.interaction.stale = true;
            self.hide_tooltip(false);
        }
        let held = !self.interaction.pressed.chain.is_empty();
        if self.interaction.hovered.is_empty() && !held {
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
            press_moved |= held
                && (change.created || change.parent || change.press)
                && tree
                    .get(change.id)
                    .and_then(NodeRef::parent)
                    .is_some_and(|parent| self.interaction.pressed.chain.contains(parent.id()));
            cursors |= (hovered || pressed)
                && (change.press
                    || change.style
                    || change.focus_style
                    || change.hover_style
                    || change.pressed_style
                    || change.inactive_style()
                    || change.selected_style());
        }
        for &id in &changes.destroyed {
            self.interaction.stale |= self.interaction.hovered.contains(id);
            press_moved |= self.interaction.pressed.contains(id);
        }
        let mut pending = Pending::default();
        let mut effect = Effect::default();
        if let Some(target) = self.interaction.pressed.chain.innermost() {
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

    /// Follows a tooltip text change on the hovered chain: a new owner hides the box,
    /// the same owner keeps it shown and marks its shaping stale. Cold and out of line,
    /// and it only sets a flag: dropping the memo here put its drop glue on the commit
    /// path, which measured 20k-row list insert and remove frames 4-15% slower
    /// (TIP-T3R2). The next frame checks the stale memo's content before replacing it.
    #[cold]
    #[inline(never)]
    fn retarget_tooltip(&mut self, tree: &Tree) {
        let old_owner = self.interaction.tooltip_owner;
        self.resolve_tooltip_owner(tree);
        if old_owner != self.interaction.tooltip_owner {
            self.hide_tooltip(false);
        } else if let Some(Tooltip {
            phase: Some(TooltipPhase::Shown { stale_shape, .. }),
            ..
        }) = self.tooltip.as_deref_mut()
        {
            *stale_shape = true;
        }
    }

    /// Whether `id` is live, attached under this surface's root and has no hidden
    /// ancestor, itself included.
    pub(super) fn shown(&self, tree: &Tree, id: NodeId) -> bool {
        let root = self.nodes.get(self.root).id;
        let mut cursor = tree.get(id);
        while let Some(node) = cursor {
            if props(node).is_some_and(|props| {
                props.hidden || super::layer_closed(props) || node.natively_concealed()
            }) {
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
        self.interaction.pressed.chain.ids().collect()
    }
}

/// Surface-only tooltip state. No allocation or timer exists before the first owner.
pub(super) struct Tooltip {
    owner: Option<NodeId>,
    phase: Option<TooltipPhase>,
    warm_until: Option<std::time::Instant>,
    pressed_owner: Option<NodeId>,
}

enum TooltipPhase {
    Pending(std::time::Instant),
    /// The memo lives in the phase so that every way out of `Shown` drops it: a
    /// shaping is only ever reused for the same uninterrupted showing.
    Shown {
        point: Point<Pixels>,
        shaped: Memo,
        /// Set by a commit that changed the owner's text while shown. A freed text
        /// allocation can be reused at the same address, so a stale memo requires
        /// a content comparison even when its key matches.
        stale_shape: bool,
    },
}

/// The shown tooltip's shaping, absent until its first frame draws it.
type Memo = Option<Box<super::tooltip::Shaped>>;

/// The shown tooltip, as the end-of-frame paint reads and updates it.
pub(super) struct ShownTooltip<'tooltip> {
    pub(super) owner: NodeId,
    /// The frozen pointer point the box is placed from.
    pub(super) point: Point<Pixels>,
    pub(super) shaped: &'tooltip mut Memo,
    /// Whether the memo's content must be checked even if its key matches; the
    /// next paint clears this after checking or replacing it.
    pub(super) stale_shape: &'tooltip mut bool,
}

impl Tooltip {
    /// The shown owner, frozen point and shaping memo, for the end-of-frame paint.
    pub(super) fn shown_mut(&mut self) -> Option<ShownTooltip<'_>> {
        match (&mut self.phase, self.owner) {
            (
                Some(TooltipPhase::Shown {
                    point,
                    shaped,
                    stale_shape,
                }),
                Some(owner),
            ) => Some(ShownTooltip {
                owner,
                point: *point,
                shaped,
                stale_shape,
            }),
            _ => None,
        }
    }

    /// The memo of the shown tooltip, for tests that check what the frame drew.
    #[cfg(test)]
    pub(super) fn shown_shape(&self) -> Option<&super::tooltip::Shaped> {
        match &self.phase {
            Some(TooltipPhase::Shown { shaped, .. }) => shaped.as_deref(),
            _ => None,
        }
    }
}

const TOOLTIP_DELAY: std::time::Duration = std::time::Duration::from_millis(500);

impl Renderer {
    pub(crate) fn tooltip_clock(&mut self, executor: gpui::BackgroundExecutor) {
        self.tooltip_clock = Some(executor);
    }

    fn resolve_tooltip_owner(&mut self, tree: &Tree) {
        self.interaction.tooltip_owner = self.interaction.target.and_then(|target| {
            std::iter::successors(tree.get(target), |node| node.parent())
                .find(|node| {
                    self.nodes
                        .slot(node.id())
                        .is_some_and(|slot| self.nodes.get(slot).interest.tooltip())
                })
                .map(NodeRef::id)
        });
    }

    /// Cold dismissal never starts a new wait. A press additionally requires leaving
    /// the current owner before another real move may show its tooltip.
    pub(crate) fn hide_tooltip(&mut self, press: bool) -> bool {
        let shown = self.shown_tooltip().is_some();
        if !press
            && self
                .tooltip
                .as_ref()
                .is_some_and(|tooltip| tooltip.pressed_owner.is_none())
        {
            self.tooltip = None;
            return shown;
        }
        if let Some(tooltip) = &mut self.tooltip {
            tooltip.phase = None;
            tooltip.warm_until = None;
            let owner = self.interaction.tooltip_owner;
            if tooltip.owner != owner {
                tooltip.owner = owner;
                tooltip.pressed_owner = None;
            }
            if press {
                tooltip.pressed_owner = self.interaction.tooltip_owner;
            }
        } else if press && self.interaction.tooltip_owner.is_some() {
            self.tooltip = Some(Box::new(Tooltip {
                owner: self.interaction.tooltip_owner,
                phase: None,
                warm_until: None,
                pressed_owner: self.interaction.tooltip_owner,
            }));
        }
        shown
    }

    pub(crate) fn tooltip_press(&mut self) -> bool {
        self.interaction.button_held = true;
        self.hide_tooltip(true)
    }

    pub(crate) fn tooltip_button_held(&mut self, held: bool) -> bool {
        self.interaction.button_held = held;
        held && self.hide_tooltip(true)
    }

    fn move_tooltip(&mut self, point: Point<Pixels>) -> bool {
        let owner = self.interaction.tooltip_owner;
        if owner.is_none() && self.tooltip.is_none() {
            return false;
        }
        let Some(clock) = &self.tooltip_clock else {
            return false;
        };
        let now = clock.now();
        let tooltip = self.tooltip.get_or_insert_with(|| {
            Box::new(Tooltip {
                owner: None,
                phase: None,
                warm_until: None,
                pressed_owner: None,
            })
        });
        let changed = tooltip.owner != owner;
        if changed {
            if matches!(tooltip.phase, Some(TooltipPhase::Shown { .. })) {
                tooltip.warm_until = Some(now + TOOLTIP_DELAY);
            }
            tooltip.phase = None;
            tooltip.owner = owner;
            tooltip.pressed_owner = None;
        }
        if self.interaction.button_held {
            tooltip.phase = None;
            tooltip.warm_until = None;
            tooltip.pressed_owner = owner;
            return changed;
        }
        if self.focus.inactive || tooltip.pressed_owner.is_some() {
            return changed;
        }
        if owner.is_some() && tooltip.phase.is_none() {
            tooltip.phase = Some(if tooltip.warm_until.is_some_and(|until| now < until) {
                TooltipPhase::Shown {
                    point,
                    shaped: None,
                    stale_shape: false,
                }
            } else {
                TooltipPhase::Pending(now + TOOLTIP_DELAY)
            });
            return true;
        }
        if owner.is_none() && tooltip.warm_until.is_none_or(|until| now >= until) {
            self.tooltip = None;
        }
        changed
    }

    pub(crate) fn tooltip_deadline(&self) -> Option<std::time::Instant> {
        self.tooltip
            .as_ref()
            .and_then(|tooltip| match tooltip.phase {
                Some(TooltipPhase::Pending(due)) => Some(due),
                _ => None,
            })
    }

    pub(crate) fn tooltip_due(&mut self, now: std::time::Instant) {
        if let Some(tooltip) = &mut self.tooltip
            && let Some(TooltipPhase::Pending(due)) = tooltip.phase
            && now >= due
            && tooltip.owner == self.interaction.tooltip_owner
            && !self.interaction.button_held
            && !self.focus.inactive
            && let Some(point) = self.interaction.pointer
        {
            tooltip.phase = Some(TooltipPhase::Shown {
                point,
                shaped: None,
                stale_shape: false,
            });
        }
    }

    /// The shown owner and frozen pointer point the box is placed from.
    pub(crate) fn shown_tooltip(&self) -> Option<(NodeId, Point<Pixels>)> {
        let tooltip = self.tooltip.as_ref()?;
        if let Some(TooltipPhase::Shown { point, .. }) = tooltip.phase {
            tooltip.owner.map(|owner| (owner, point))
        } else {
            None
        }
    }
}
