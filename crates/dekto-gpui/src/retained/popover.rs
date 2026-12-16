//! Layer-only anchor state and constant-time paint placement.
use super::{Renderer, props};
use dekto_core::{NodeId, NodeMap, PopoverAnchor, PopoverLayer, PopoverSide, Tree};
use gpui::{Bounds, Pixels, Size, point, px, size};

/// The root's layers: every root child that declares a popover, modal or sheet layer.
/// `Renderer::refresh_layers` rebuilds `open`, `order`, `popovers`, `passive`, `sheets`,
/// `front_sheet` and `topmost_blocking` together from one root-child scan on each
/// relevant commit, so the passive IDs, the ordered IDs and the popover map always name
/// the same popovers. Between commits `validate_popovers` refreshes validity and the
/// blocking layer, `settle_covered` keeps `covered`, `order_root_layers` rebuilds `root`,
/// `element` paint records `painted_blocking`, `post_shown` drains `pending_show`, and
/// popover layout, dismissal, type-ahead and `prepare_sheet_layout` edit entries in place.
#[derive(Default)]
pub(super) struct Layers {
    /// Root layer count and last committed open state, independent of visibility.
    pub(super) open: NodeMap<bool>,
    /// Root child order of popover layers, rebuilt only on relevant commits.
    pub(super) order: NodeMap<usize>,
    /// Every rooted popover declaration and the inputs of its last layout.
    pub(super) popovers: NodeMap<State>,
    /// Passive popovers in root order, rebuilt on commits; empty windows add no press
    /// ancestry work.
    pub(super) passive: Vec<NodeId>,
    /// Rooted sheet layers and the window size their caps were converted for.
    pub(super) sheets: super::sheet::Sheets,
    /// The open sheet everything behind it draws its inactive look for, if any.
    pub(super) front_sheet: Option<super::sheet::FrontSheet>,
    /// The nodes behind `front_sheet` that declare `inactive_style`: what `activity`
    /// reads, so no style lookup walks up the tree. Empty without a front sheet. A node
    /// that stopped declaring the overlay may stay in it until the sheet changes.
    pub(super) covered: dekto_core::NodeSet,
    /// Last shown open layer in root child order, refreshed only by relevant commits
    /// and by a native change of concealment (`Renderer::after_native_concealment`).
    pub(super) topmost_blocking: Option<NodeId>,
    /// Scope represented by the last completed paint, independent of later commits.
    pub(super) painted_blocking: Option<NodeId>,
    /// The root's painted layers in child order: the tail of the root's child slot list,
    /// rebuilt whenever that list is. Empty exactly when the root paints no layer, so a
    /// frame without layers tests only that.
    pub(super) root: Vec<super::paint::RootLayer>,
    /// Openings awaiting their first drawn frame, in commit/root order.
    pub(super) pending_show: Vec<NodeId>,
}

/// One rooted popover declaration and the inputs used by its last layout.
pub(super) struct State {
    pub(super) declaration: PopoverLayer,
    pub(super) valid: bool,
    /// Native close is sticky until the rooted popover identity is retired.
    pub(super) dismissed: bool,
    pub(super) width: f32,
    pub(super) window: Size<f32>,
    pub(super) type_ahead: TypeAhead,
}

impl State {
    pub(super) fn passive(&self) -> bool {
        self.declaration.navigation == dekto_core::PopoverNavigation::None
    }

    /// Preserves layout inputs while refreshing the committed declaration and validity.
    pub(super) fn new(declaration: PopoverLayer, valid: bool, previous: Option<&Self>) -> Self {
        Self {
            type_ahead: previous.map_or_else(TypeAhead::default, |state| state.type_ahead.clone()),
            declaration,
            valid,
            dismissed: previous.is_some_and(|state| state.dismissed),
            width: previous.map_or(0.0, |state| state.width),
            window: previous.map_or(Size::default(), |state| state.window),
        }
    }
}

/// Resolves validity with at most 256 parent steps and no sibling scans.
pub(super) fn valid_anchor(
    tree: &Tree,
    root: NodeId,
    popover: NodeId,
    anchor: PopoverAnchor,
    layer_valid: impl Fn(NodeId) -> bool,
) -> bool {
    let PopoverAnchor::Node(anchor) = anchor else {
        return true;
    };
    let Some(mut node) = tree.get(anchor) else {
        return false;
    };
    if node.parent().is_none() {
        return false;
    }
    for _ in 0..256 {
        test_count!(VALIDATION_STEPS);
        if !layer_valid(node.id())
            || node.id() == popover
            || props(node).is_some_and(|props| {
                props.hidden || super::layer_closed(props) || node.natively_concealed()
            })
        {
            return false;
        }
        if let Some(parent) = node.parent() {
            if parent.id() == root {
                return true;
            }
            node = parent;
        } else {
            return node.id() == root;
        }
    }
    false
}

impl Renderer {
    /// Earlier popovers must already be valid: their own anchors may have failed.
    pub(super) fn anchor_layer_valid(&self, popover: NodeId, layer: NodeId) -> bool {
        let Some(order) = self.layers.order.get(&layer) else {
            return true;
        };
        let own =
            self.layers.order.get(&popover).unwrap_or_else(|| {
                unreachable!("anchor validation visits registered rooted popovers")
            });
        order < own
            && self
                .layers
                .popovers
                .get(&layer)
                .unwrap_or_else(|| unreachable!("earlier popovers are validated before later ones"))
                .valid
    }

    /// Posts close only for valid-to-invalid transitions after an applied batch or a
    /// native change of concealment (`Renderer::after_native_concealment`).
    pub(super) fn validate_popovers(&mut self, tree: &Tree) {
        let root = self.nodes.get(self.root).id;
        let previous = self.layers.topmost_blocking;
        let mut ordered: Vec<_> = self.layers.popovers.keys().copied().collect();
        ordered.sort_unstable_by_key(|id| self.layers.order.get(id).copied());
        for id in ordered {
            let state = self
                .layers
                .popovers
                .get(&id)
                .unwrap_or_else(|| unreachable!("ordered IDs come from popovers"));
            let valid = valid_anchor(tree, root, id, state.declaration.anchor, |layer| {
                self.anchor_layer_valid(id, layer)
            });
            if state.valid && !state.dismissed && !valid {
                self.focus.post(dekto_core::Event {
                    node: id,
                    kind: dekto_core::EventKind::RequestClose,
                });
            }
            self.layers
                .popovers
                .get_mut(&id)
                .unwrap_or_else(|| unreachable!("ordered IDs come from popovers"))
                .valid = valid;
        }
        self.layers.topmost_blocking = super::live(tree, root)
            .children()
            .rfind(|child| {
                super::props(*child).is_some_and(|props| {
                    !props.hidden
                        && match props.layer.as_deref() {
                            Some(dekto_core::Layer::Modal(modal)) => modal.open,
                            Some(dekto_core::Layer::Popover(_)) => {
                                self.layers.popovers.get(&child.id()).is_some_and(|state| {
                                    state.valid && !state.dismissed && !state.passive()
                                })
                            }
                            Some(dekto_core::Layer::Sheet(sheet)) => sheet.open,
                            None => false,
                        }
                })
            })
            .map(dekto_core::NodeRef::id);
        self.a11y_dirty |= previous != self.layers.topmost_blocking;
        self.prepare_modal_focus(tree, previous);
    }

    /// Restyles only popovers whose window cap or painted anchor width changed.
    pub(super) fn prepare_popover_layout(&mut self, bounds: Bounds<Pixels>, scale: f32) {
        let mut dirty = Vec::new();
        for (id, state) in &mut self.layers.popovers {
            let window = size(
                f32::from(bounds.size.width) * scale,
                f32::from(bounds.size.height) * scale,
            );
            let width = anchor_width(state.declaration, &self.nodes);
            if state.window != window || state.width.to_bits() != width.to_bits() {
                state.window = window;
                state.width = width;
                dirty.push(*id);
            }
        }
        for id in dirty {
            if let Some(slot) = self.nodes.slot(id) {
                self.queue_restyle(slot);
            }
        }
    }
}

/// Where paint draws a popover layer whose parent origin is `parent`.
#[derive(Clone, Copy)]
pub(super) struct Placed {
    /// `parent` moved by the placement translation in whole device pixels; the layer
    /// and every descendant place themselves relative to it.
    pub(super) origin: super::layout::Origin,
    /// The layer's own layout placement relative to `origin`, before snapping.
    pub(super) layout: super::layout::Placement,
    /// The placed box in logical points, before device-pixel snapping.
    pub(super) bounds: Bounds<Pixels>,
}

/// Whether paint draws popover layer `node`, whose popover state is `popover`: a
/// valid anchor, not hidden and not natively dismissed. Paint and accessibility
/// both decide through it.
pub(super) fn drawn(popover: &State, node: &super::nodes::NodeState) -> bool {
    popover.valid && !popover.dismissed && !node.hidden
}

/// The one placement (§5.2) paint draws and accessibility publishes for popover layer
/// `slot` in `viewport`: the anchor's latest painted box (or its point), `placed`, and
/// the translation rounded to whole device pixels, in that float order. `None`
/// exactly where paint draws nothing: an invalid or hidden popover, or a node anchor
/// that has never painted. A caller before this frame's paint sees the previous
/// frame's anchor.
#[expect(
    clippy::cast_possible_truncation,
    reason = "wire coordinates are finite and bounded to 2^24 points"
)]
pub(super) fn placement(
    popover: &State,
    nodes: &super::nodes::Nodes,
    layout: &super::layout::LayoutTree,
    slot: super::nodes::Slot,
    parent: super::layout::Origin,
    viewport: Bounds<Pixels>,
    scale: f32,
) -> Option<Placed> {
    let state = nodes.get(slot);
    if !drawn(popover, state) {
        return None;
    }
    let anchor = match popover.declaration.anchor {
        PopoverAnchor::Node(id) => {
            nodes
                .slot(id)
                .and_then(|slot| nodes.get(slot).painted)?
                .bounds
        }
        PopoverAnchor::Point([x, y]) => Bounds {
            origin: point(px(x.get() as f32), px(y.get() as f32)),
            size: size(px(0.0), px(0.0)),
        },
    };
    let own = layout.placed(state.layout, false);
    let (_, natural) = parent.place(own, scale);
    let bounds = placed(popover.declaration, anchor, natural.size, viewport);
    Some(Placed {
        origin: super::layout::Origin {
            x: parent.x + (f32::from(bounds.origin.x - natural.origin.x) * scale).round(),
            y: parent.y + (f32::from(bounds.origin.y - natural.origin.y) * scale).round(),
        },
        layout: own,
        bounds,
    })
}

impl Renderer {
    /// [`placement`] for popover layer `slot` read from the renderer, read-only.
    pub(super) fn popover_placement(
        &self,
        slot: super::nodes::Slot,
        parent: super::layout::Origin,
        viewport: Bounds<Pixels>,
        scale: f32,
    ) -> Option<Placed> {
        let popover = self.layers.popovers.get(&self.nodes.get(slot).id)?;
        placement(
            popover,
            &self.nodes,
            &self.layout,
            slot,
            parent,
            viewport,
            scale,
        )
    }
}

/// Last painted width in logical points, or zero when width matching does not apply.
pub(super) fn anchor_width(declaration: PopoverLayer, nodes: &super::nodes::Nodes) -> f32 {
    if !declaration.match_width
        || !matches!(declaration.side, PopoverSide::Top | PopoverSide::Bottom)
    {
        return 0.0;
    }
    match declaration.anchor {
        PopoverAnchor::Node(id) => nodes
            .slot(id)
            .and_then(|slot| nodes.get(slot).painted)
            .map_or(0.0, |painted| f32::from(painted.bounds.size.width)),
        PopoverAnchor::Point(_) => 0.0,
    }
}

/// Mirrors pinned GPUI anchored.rs:186-285: strict overflow improvement, then snap.
#[expect(
    clippy::cast_possible_truncation,
    reason = "wire offsets are finite and bounded to 2^24 points"
)]
pub(super) fn placed(
    declaration: PopoverLayer,
    anchor: Bounds<Pixels>,
    extent: Size<Pixels>,
    window: Bounds<Pixels>,
) -> Bounds<Pixels> {
    place(
        Preferred {
            side: declaration.side,
            align: declaration.align,
            offset: px(declaration.offset.get() as f32),
        },
        anchor,
        extent,
        window,
    )
}

/// Which side of its anchor a placed box prefers, how it aligns there, and its gap.
#[derive(Clone, Copy)]
pub(super) struct Preferred {
    pub(super) side: PopoverSide,
    pub(super) align: dekto_core::PopoverAlign,
    pub(super) offset: Pixels,
}

/// The arithmetic of [`placed`] for any box: popover layers and the native tooltip
/// share it, so the two cannot drift. Not rounded to device pixels.
pub(super) fn place(
    preferred: Preferred,
    anchor: Bounds<Pixels>,
    extent: Size<Pixels>,
    window: Bounds<Pixels>,
) -> Bounds<Pixels> {
    use dekto_core::PopoverAlign;
    let Preferred {
        side,
        align: alignment,
        offset,
    } = preferred;
    let vertical = matches!(side, PopoverSide::Top | PopoverSide::Bottom);
    let align = |start, available, length| match alignment {
        PopoverAlign::Start => start,
        PopoverAlign::Center => start + (available - length) / 2.0,
        PopoverAlign::End => start + available - length,
    };
    let cross = if vertical {
        align(anchor.left(), anchor.size.width, extent.width)
    } else {
        align(anchor.top(), anchor.size.height, extent.height)
    };
    let origin = |towards| match towards {
        PopoverSide::Top => point(cross, anchor.top() - extent.height - offset),
        PopoverSide::Bottom => point(cross, anchor.bottom() + offset),
        PopoverSide::Left => point(anchor.left() - extent.width - offset, cross),
        PopoverSide::Right => point(anchor.right() + offset, cross),
    };
    let opposite = match side {
        PopoverSide::Top => PopoverSide::Bottom,
        PopoverSide::Bottom => PopoverSide::Top,
        PopoverSide::Left => PopoverSide::Right,
        PopoverSide::Right => PopoverSide::Left,
    };
    let overflow = |bounds: Bounds<Pixels>| {
        if vertical {
            (window.top() - bounds.top()).max(px(0.0))
                + (bounds.bottom() - window.bottom()).max(px(0.0))
        } else {
            (window.left() - bounds.left()).max(px(0.0))
                + (bounds.right() - window.right()).max(px(0.0))
        }
    };
    let mut desired = Bounds {
        origin: origin(side),
        size: extent,
    };
    let flipped = Bounds {
        origin: origin(opposite),
        size: extent,
    };
    if overflow(flipped) < overflow(desired) {
        desired = flipped;
    }
    if desired.right() > window.right() {
        desired.origin.x -= desired.right() - window.right();
    }
    desired.origin.x = desired.origin.x.max(window.left());
    if desired.bottom() > window.bottom() {
        desired.origin.y -= desired.bottom() - window.bottom();
    }
    desired.origin.y = desired.origin.y.max(window.top());
    desired
}

#[cfg(test)]
thread_local! {
    /// Number of parent steps taken by anchor validation on this test thread.
    pub(super) static VALIDATION_STEPS: std::cell::Cell<usize> = const {
        std::cell::Cell::new(0)
    };
}

/// Bounded lowercase prefix; overflow cannot match any bounded accessible name.
#[derive(Clone, Default)]
pub(super) struct TypeAhead {
    pub(super) prefix: String,
    pub(super) overflow: bool,
    previous: Option<std::time::Instant>,
}

impl TypeAhead {
    /// Clears stale input before deciding whether Space extends or activates.
    pub(super) fn expire(&mut self, now: std::time::Instant) {
        if self.previous.is_some_and(|previous| {
            now.duration_since(previous) > std::time::Duration::from_secs(1)
        }) {
            self.prefix.clear();
            self.overflow = false;
        }
    }

    pub(super) fn append(&mut self, character: char, now: std::time::Instant) {
        self.expire(now);
        self.previous = Some(now);
        for lower in character.to_lowercase() {
            // A Unicode lowercase mapping has at most three scalars per input scalar.
            if self.prefix.len() + lower.len_utf8() > 3 * dekto_core::MAX_ACCESSIBILITY_TEXT_BYTES {
                self.overflow = true;
            } else if !self.overflow {
                self.prefix.push(lower);
            }
        }
    }
}

impl Renderer {
    /// Only passive windows walk ancestors on a press; paint adds no per-node work.
    pub(super) fn passive_ancestor(&self, id: NodeId) -> bool {
        if self.layers.passive.is_empty() {
            return false;
        }
        let mut cursor = self.nodes.slot(id);
        while let Some(slot) = cursor {
            let node = self.nodes.get(slot);
            if self
                .layers
                .popovers
                .get(&node.id)
                .is_some_and(State::passive)
            {
                return true;
            }
            cursor = node.parent;
        }
        false
    }

    pub(super) fn passive_at(&self, tree: &Tree, position: gpui::Point<Pixels>) -> bool {
        if self.layers.passive.is_empty() {
            return false;
        }
        // Geometry alone cannot distinguish a passive box covered by a newer modal.
        // Find the blocking order once, rather than scanning siblings per popover.
        let blocking_order = self.layers.topmost_blocking.map(|blocking| {
            super::live(tree, self.nodes.get(self.root).id)
                .children()
                .position(|child| child.id() == blocking)
                .unwrap_or_else(|| unreachable!("blocking layers are rooted children"))
        });
        self.layers.passive.iter().any(|id| {
            let order =
                self.layers.order.get(id).unwrap_or_else(|| {
                    unreachable!("rooted popovers have a registered layer order")
                });
            if blocking_order.is_some_and(|blocking| *order < blocking) {
                return false;
            }
            let state = self.layers.popovers.get(id).unwrap_or_else(|| {
                unreachable!("passive IDs are rebuilt together with the popover map")
            });
            let slot = self
                .nodes
                .slot(*id)
                .unwrap_or_else(|| unreachable!("rooted popovers have retained nodes"));
            drawn(state, self.nodes.get(slot))
                && self
                    .nodes
                    .get(slot)
                    .painted
                    .is_some_and(|painted| painted.bounds.contains(&position))
        })
    }

    /// Requests native close once while JS retains ownership of removal.
    pub(super) fn dismiss_passive(&mut self, id: NodeId) {
        let state = self.layers.popovers.get_mut(&id).unwrap_or_else(|| {
            unreachable!("passive IDs are rebuilt together with the popover map")
        });
        if !state.dismissed {
            state.dismissed = true;
            self.a11y_dirty = true;
            self.focus.post(dekto_core::Event {
                node: id,
                kind: dekto_core::EventKind::RequestClose,
            });
        }
    }

    /// Window deactivation closes shown passive popovers, as it closes the drawn
    /// topmost one; a hidden or invalid layer is not shown and gets no request.
    pub(super) fn dismiss_drawn_passives(&mut self) {
        let passive = std::mem::take(&mut self.layers.passive);
        for &id in &passive {
            let state = self.layers.popovers.get(&id).unwrap_or_else(|| {
                unreachable!("passive IDs are rebuilt together with the popover map")
            });
            let slot = self
                .nodes
                .slot(id)
                .unwrap_or_else(|| unreachable!("rooted popovers have retained nodes"));
            if drawn(state, self.nodes.get(slot)) {
                self.dismiss_passive(id);
            }
        }
        self.layers.passive = passive;
    }

    pub(super) fn passive_outside_press(&mut self, position: gpui::Point<Pixels>) {
        for index in 0..self.layers.passive.len() {
            let id = *self.layers.passive.get(index).unwrap_or_else(|| {
                unreachable!("index is bounded by the passive ID vector length")
            });
            let state = self.layers.popovers.get(&id).unwrap_or_else(|| {
                unreachable!("passive IDs are rebuilt together with the popover map")
            });
            let slot = self
                .nodes
                .slot(id)
                .unwrap_or_else(|| unreachable!("rooted popovers have retained nodes"));
            if !drawn(state, self.nodes.get(slot)) {
                continue;
            }
            if self
                .nodes
                .get(slot)
                .painted
                .is_some_and(|painted| painted.bounds.contains(&position))
            {
                continue;
            }
            if let PopoverAnchor::Node(anchor) = state.declaration.anchor {
                // Geometry includes padding and non-interactive descendants, which need
                // not record any hit region of their own.
                if self
                    .nodes
                    .slot(anchor)
                    .and_then(|slot| self.nodes.get(slot).painted)
                    .is_some_and(|painted| painted.bounds.contains(&position))
                {
                    continue;
                }
                let mut cursor = self
                    .hits
                    .hover_target(position)
                    .and_then(|hit| self.nodes.slot(hit));
                let mut inside = false;
                while let Some(slot) = cursor {
                    let node = self.nodes.get(slot);
                    if node.id == anchor {
                        inside = true;
                        break;
                    }
                    cursor = node.parent;
                }
                if inside {
                    continue;
                }
            }
            self.dismiss_passive(id);
        }
    }
}
