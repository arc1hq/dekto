//! Layer-only anchor state and constant-time paint placement.
use super::{Renderer, props};
use gpui::{Bounds, Pixels, Size, point, px, size};
use tansy_core::{NodeId, PopoverAnchor, PopoverLayer, PopoverSide, Tree};

/// One rooted popover declaration and the inputs used by its last layout.
pub(super) struct State {
    pub(super) declaration: PopoverLayer,
    pub(super) valid: bool,
    pub(super) width: f32,
    pub(super) window: Size<f32>,
    pub(super) type_ahead: TypeAhead,
}

impl State {
    /// Preserves layout inputs while refreshing the committed declaration and validity.
    pub(super) fn new(declaration: PopoverLayer, valid: bool, previous: Option<&Self>) -> Self {
        Self {
            type_ahead: previous.map_or_else(TypeAhead::default, |state| state.type_ahead.clone()),
            declaration,
            valid,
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
        #[cfg(test)]
        VALIDATION_STEPS.with(|steps| steps.set(steps.get() + 1));
        if node.id() == popover
            || props(node).is_some_and(|props| props.hidden || super::layer_closed(props))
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
    /// Posts close only for valid-to-invalid transitions after an applied batch.
    pub(super) fn validate_popovers(&mut self, tree: &Tree) {
        let root = self.nodes.get(self.root).id;
        let previous = self.topmost_blocking;
        for (id, state) in &mut self.popovers {
            let valid = valid_anchor(tree, root, *id, state.declaration.anchor);
            if state.valid && !valid {
                self.focus.post(tansy_core::Event {
                    node: *id,
                    kind: tansy_core::EventKind::RequestClose,
                });
            }
            state.valid = valid;
        }
        self.topmost_blocking = super::live(tree, root)
            .children()
            .rfind(|child| {
                super::props(*child).is_some_and(|props| {
                    !props.hidden
                        && match props.layer.as_deref() {
                            Some(tansy_core::Layer::Modal(modal)) => modal.open,
                            Some(tansy_core::Layer::Popover(_)) => self
                                .popovers
                                .get(&child.id())
                                .is_some_and(|state| state.valid),
                            None => false,
                        }
                })
            })
            .map(tansy_core::NodeRef::id);
        self.a11y_dirty |= previous != self.topmost_blocking;
        self.prepare_modal_focus(tree, previous);
    }

    /// Restyles only popovers whose window cap or painted anchor width changed.
    pub(super) fn prepare_popover_layout(&mut self, bounds: Bounds<Pixels>, scale: f32) {
        let mut dirty = Vec::new();
        for (id, state) in &mut self.popovers {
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
// Wire offsets are finite and bounded to 2^24 points.
#[allow(clippy::cast_possible_truncation)]
pub(super) fn placed(
    declaration: PopoverLayer,
    anchor: Bounds<Pixels>,
    extent: Size<Pixels>,
    window: Bounds<Pixels>,
) -> Bounds<Pixels> {
    use tansy_core::{PopoverAlign, PopoverSide};
    let offset = px(declaration.offset.get() as f32);
    let vertical = matches!(declaration.side, PopoverSide::Top | PopoverSide::Bottom);
    let align = |start, available, length| match declaration.align {
        PopoverAlign::Start => start,
        PopoverAlign::Center => start + (available - length) / 2.0,
        PopoverAlign::End => start + available - length,
    };
    let cross = if vertical {
        align(anchor.left(), anchor.size.width, extent.width)
    } else {
        align(anchor.top(), anchor.size.height, extent.height)
    };
    let origin = |side| match side {
        PopoverSide::Top => point(cross, anchor.top() - extent.height - offset),
        PopoverSide::Bottom => point(cross, anchor.bottom() + offset),
        PopoverSide::Left => point(anchor.left() - extent.width - offset, cross),
        PopoverSide::Right => point(anchor.right() + offset, cross),
    };
    let opposite = match declaration.side {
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
        origin: origin(declaration.side),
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
            if self.prefix.len() + lower.len_utf8() > 3 * tansy_core::MAX_ACCESSIBILITY_TEXT_BYTES {
                self.overflow = true;
            } else if !self.overflow {
                self.prefix.push(lower);
            }
        }
    }
}
