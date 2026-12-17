//! The root's popover, modal and sheet layers: the scan that rebuilds them at a
//! relevant commit, their paint order behind the root's ordinary children, presses
//! they consume, and modal dismissal deadlines.
use super::sheet::FrontSheet;
use super::{Pending, Renderer, Slot, concealment, focus, hit, live, paint, popover, props};
use super::{interaction, overlay};
use dekto_core::{ChangeSet, NodeChange, NodeId, NodeRef, NodeSet, Tree};

/// How a layer consumed a press-down before ordinary press handling.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum LayerPress {
    /// Outside the topmost popover: it was asked to close.
    Dismissed,
    /// On a popover's padding, or while a blocking layer has not painted yet.
    Absorbed,
}

impl Renderer {
    /// Root-only declarations bound this scan to root children once per relevant commit.
    /// Returns whether the front sheet, or what is above it, changed.
    pub(super) fn refresh_layers(&mut self, tree: &Tree) -> bool {
        let previous_modal = self.layers.topmost_blocking;
        let previous = std::mem::take(&mut self.layers.open);
        let previous_popovers = std::mem::take(&mut self.layers.popovers);
        self.layers.topmost_blocking = None;
        self.layers.order.clear();
        self.layers.passive.clear();
        self.layers.sheets.clear();
        let previous_front = self.layers.front_sheet.take();
        for (order, child) in live(tree, self.nodes.get(self.root).id)
            .children()
            .enumerate()
        {
            if props(child).is_some_and(|props| {
                matches!(props.layer.as_deref(), Some(dekto_core::Layer::Popover(_)))
            }) {
                self.layers.order.insert(child.id(), order);
            }
        }
        for child in live(tree, self.nodes.get(self.root).id).children() {
            let Some(props) = props(child) else {
                unreachable!("core root children are styled elements");
            };
            if let Some(dekto_core::Layer::Popover(declaration)) = props.layer.as_deref() {
                let valid = popover::valid_anchor(
                    tree,
                    self.nodes.get(self.root).id,
                    child.id(),
                    declaration.anchor,
                    |layer| self.anchor_layer_valid(child.id(), layer),
                );
                if !valid
                    && previous_popovers
                        .get(&child.id())
                        .is_none_or(|state| state.valid && !state.dismissed)
                {
                    self.focus.post(dekto_core::Event {
                        node: child.id(),
                        kind: dekto_core::EventKind::RequestClose,
                    });
                }
                let state =
                    popover::State::new(*declaration, valid, previous_popovers.get(&child.id()));
                let drawn = valid && !props.hidden && !state.dismissed;
                if let Some(front) = &mut self.layers.front_sheet {
                    front.above.insert(child.id());
                }
                self.layers.popovers.insert(child.id(), state);
                self.layers.open.insert(child.id(), true);
                if declaration.navigation == dekto_core::PopoverNavigation::None {
                    self.layers.passive.push(child.id());
                } else if drawn {
                    self.layers.topmost_blocking = Some(child.id());
                }
                continue;
            }
            let (open, dismissed) = match props.layer.as_deref() {
                Some(dekto_core::Layer::Modal(modal)) => {
                    (modal.open, self.animation.refresh_modal(child.id(), *modal))
                }
                Some(dekto_core::Layer::Sheet(sheet)) => {
                    self.layers.sheets.insert(child.id());
                    (
                        sheet.open,
                        self.animation.refresh_sheet(child.id(), sheet.open),
                    )
                }
                _ => continue,
            };
            self.layers.open.insert(child.id(), open);
            if open && !props.hidden && self.layers.sheets.contains(child.id()) {
                self.layers.front_sheet = Some(FrontSheet::new(child.id()));
            } else if let Some(front) = &mut self.layers.front_sheet {
                front.above.insert(child.id());
            }
            if open && !props.hidden {
                self.layers.topmost_blocking = Some(child.id());
            }
            if open
                && (previous.get(&child.id()) != Some(&true)
                    || previous_popovers.contains_key(&child.id()))
            {
                self.layers.pending_show.push(child.id());
            }
            if dismissed {
                self.focus.post(dekto_core::Event {
                    node: child.id(),
                    kind: dekto_core::EventKind::Dismiss,
                });
            }
        }
        self.retain_layer_motion();
        self.a11y_dirty |= previous_modal != self.layers.topmost_blocking;
        self.prepare_modal_focus(tree, previous_modal);
        self.layers.pending_show.retain(|id| {
            self.layers.open.get(id) == Some(&true) && !self.layers.popovers.contains_key(id)
        });
        previous_front != self.layers.front_sheet
    }

    /// Drops the motion of what is no longer a rooted modal or sheet.
    fn retain_layer_motion(&mut self) {
        if self.layers.popovers.is_empty() {
            self.animation.retain_modals(&self.layers.open);
        } else {
            // A declaration can change variants without changing node identity.
            let modals = self
                .layers
                .open
                .iter()
                .filter(|(id, _)| !self.layers.popovers.contains_key(id))
                .map(|(id, open)| (*id, *open))
                .collect();
            self.animation.retain_modals(&modals);
        }
    }

    /// Brings `layers.covered` in step with a commit, after the nodes it declared, dropped
    /// and adopted are indexed and before any style is derived, so every read of the
    /// commit sees the new look. Returns the nodes whose look the sheet changed, which
    /// `restyle_covered` restyles once the commit is drawn up; a node the commit gave its
    /// overlay, or created, is styled by the commit itself. One test without a sheet.
    /// Otherwise O(declaring nodes) when the front sheet changed (`relayered`), else
    /// O(changes and the subtrees they moved).
    pub(super) fn settle_covered(
        &mut self,
        tree: &Tree,
        changes: &[(&NodeChange, NodeRef<'_>)],
        relayered: bool,
    ) -> NodeSet {
        let Some(front) = &self.layers.front_sheet else {
            return std::mem::take(&mut self.layers.covered);
        };
        let covered = &mut self.layers.covered;
        if relayered {
            let now: NodeSet = self
                .inactive_styled
                .iter()
                .copied()
                .filter(|&id| front.covers(live(tree, id)))
                .collect();
            let flipped = now.symmetric_difference(covered).copied().collect();
            *covered = now;
            return flipped;
        }
        let mut flipped = NodeSet::default();
        let mut settle = |id: NodeId, behind: bool| {
            if behind {
                covered.insert(id)
            } else {
                covered.remove(&id)
            }
        };
        for &(change, node) in changes {
            // What another window handed over arrives as such a move too.
            if change.parent && !change.created && node.parent().is_some() {
                let behind = front.covers(node);
                for moved in node.walk().map(NodeRef::id) {
                    if self.inactive_styled.contains(&moved) && settle(moved, behind) {
                        flipped.insert(moved);
                    }
                }
            } else if change.inactive_style() && self.inactive_styled.contains(&change.id) {
                settle(change.id, front.covers(node));
            }
        }
        flipped
    }

    /// Restyles the nodes whose look a sheet changed, as an activation change restyles
    /// every node that declares `inactive_style`: in one frame, whatever transition it has.
    pub(super) fn restyle_covered(&mut self, tree: &Tree, flipped: &NodeSet) {
        if flipped.is_empty() {
            return;
        }
        let mut pending = Pending::default();
        let mut effect = interaction::Effect::default();
        self.focus.key_changing = true;
        for &id in flipped {
            self.restyle_state(
                tree,
                id,
                overlay::State::Inactive,
                &mut pending,
                &mut effect,
            );
        }
        self.focus.key_changing = false;
        self.settle(tree, &pending, &mut effect);
    }

    /// Rejects release activation outside the currently committed blocking layer.
    pub(crate) fn in_pointer_scope(&self, tree: &Tree, id: NodeId) -> bool {
        if self.in_focus_scope(tree, id) {
            return true;
        }
        let Some(node) = tree.get(id).filter(|_| self.passive_ancestor(id)) else {
            return false;
        };
        // A later passive layer is pointer-accessible above a blocking scope. A
        // newly opened scope above it must still reject a stale release below.
        live(tree, self.nodes.get(self.root).id)
            .children()
            .rev()
            .take_while(|child| Some(child.id()) != self.layers.topmost_blocking)
            .any(|child| {
                self.layers
                    .popovers
                    .get(&child.id())
                    .is_some_and(|state| state.passive() && state.valid && !state.dismissed)
                    && focus::descendant_of(node, child.id())
            })
    }

    /// Consumes unpainted blocking scopes and popover padding/outside presses before focus.
    #[cfg(test)]
    pub(crate) fn consume_popover_press(&mut self, position: gpui::Point<gpui::Pixels>) -> bool {
        self.consume_layer_press(position).is_some()
    }

    /// `consume_popover_press`, telling a light dismiss, after which the same press may
    /// still claim a window move, from a press absorbed whole.
    pub(crate) fn consume_layer_press(
        &mut self,
        position: gpui::Point<gpui::Pixels>,
    ) -> Option<LayerPress> {
        self.passive_outside_press(position);
        if self.layers.topmost_blocking.is_some()
            && self.layers.topmost_blocking != self.layers.painted_blocking
        {
            self.pointer_consumed = true;
            return Some(LayerPress::Absorbed);
        }
        if self.layers.popovers.is_empty() {
            return None;
        }
        match self.hits.popover_press(position) {
            Some(hit::PopoverPress::Dismiss(node))
                if self.layers.topmost_blocking == Some(node) =>
            {
                self.focus.post(dekto_core::Event {
                    node,
                    kind: dekto_core::EventKind::RequestClose,
                });
                Some(LayerPress::Dismissed)
            }
            Some(hit::PopoverPress::Box) => Some(LayerPress::Absorbed),
            _ => None,
        }
    }

    /// Captures the executor clock and motion preference before applying layer changes.
    pub(crate) fn prepare_modal_commit(&mut self, cx: &gpui::App) {
        self.focus.executor = Some(cx.background_executor().clone());
        self.animation.prepare_modal_commit(cx);
    }

    /// Whether a sheet is presented over the window: some rooted sheet layer that is not
    /// declared hidden is open, or is closed but still in its exit fade (not yet
    /// dismissed). `AppKit` disables a window's close while a sheet is attached, whatever
    /// is above the sheet, until the sheet has ended; Dekto's sheet ends at `dismiss`.
    /// So a popover or modal opened inside a sheet keeps this `true`, and a modal or
    /// popover alone never makes it `true`. A GPUI-side read of committed layer state
    /// and the motion clock's deadlines, with no JS: O(root layers).
    pub(crate) fn sheet_presented(&self, tree: &Tree) -> bool {
        !self.layers.sheets.is_empty()
            && self
                .layers
                .open
                .keys()
                .any(|&id| self.sheet_stands(tree, id))
    }

    /// Whether root layer `id` is a sheet that is not declared hidden and is open, or
    /// closed but still in its exit fade.
    pub(super) fn sheet_stands(&self, tree: &Tree, id: NodeId) -> bool {
        self.layers.sheets.contains(id)
            && (self.layers.open.get(&id) == Some(&true) || self.animation.closing(id))
            && props(live(tree, id)).is_some_and(|props| !props.hidden)
    }

    /// Returns the earliest current closing deadline, if any.
    pub(crate) fn modal_deadline(&self) -> Option<std::time::Instant> {
        self.animation.modal_deadline()
    }

    /// Posts each due dismiss once, without requiring layout or paint.
    pub(crate) fn expire_modals(&mut self, cx: &gpui::App) {
        if self.animation.modal_deadline().is_none() {
            return;
        }
        for node in self
            .animation
            .expire_modals(cx.background_executor().now(), cx.reduce_motion())
        {
            self.focus.post(dekto_core::Event {
                node,
                kind: dekto_core::EventKind::Dismiss,
            });
        }
    }

    /// Re-reads the root's layers when the commit changed one. Returns whether the front
    /// sheet, or what is above it, changed.
    pub(super) fn prepare_layers(
        &mut self,
        tree: &Tree,
        changes: &ChangeSet,
        pending: &mut Pending,
    ) -> bool {
        let root_id = self.nodes.get(self.root).id;
        if changes.live.iter().any(|change| {
            (change.id == root_id && change.children)
                || ((change.layer() || change.hidden || change.parent)
                    && (live(tree, change.id)
                        .parent()
                        .is_some_and(|parent| parent.id() == root_id)
                        || self.layers.open.contains_key(&change.id)))
        }) {
            let relayered = self.refresh_layers(tree);
            self.queue_resync(self.root, pending);
            return relayered;
        }
        if !self.layers.popovers.is_empty() && concealment::anchors_may_change(changes) {
            self.validate_popovers(tree);
        }
        false
    }

    /// Moves the root's layers, in child order, behind its ordinary children in the
    /// painted slot list `visible`, and records them with their visit kind in
    /// `layers.root`; Taffy keeps core child order. Every change to the root's children
    /// or to its set or kinds of layers resyncs the root (`prepare_layers`), so this runs
    /// at each such commit, after `refresh_layers`, and a frame only splits the tail off.
    pub(super) fn order_root_layers(&mut self, visible: &mut Vec<Slot>) {
        self.layers.root.clear();
        if self.layers.open.is_empty() {
            return;
        }
        let mut layers = std::mem::take(&mut self.layers.root);
        visible.retain(|&slot| {
            self.counters.layer_order_reads += 1;
            let id = self.nodes.get(slot).id;
            if !self.layers.open.contains_key(&id) {
                return true;
            }
            let placed = self.layers.popovers.contains_key(&id) || self.layers.sheets.contains(id);
            layers.push(paint::RootLayer::new(slot, placed));
            false
        });
        visible.extend(layers.iter().map(|layer| layer.slot()));
        self.layers.root = layers;
    }
}
