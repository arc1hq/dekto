//! Root layers: queuing popovers, sheets and modals after the root's ordinary children,
//! and placing a popover at its anchor or a sheet over its backdrop before entering it.

use super::{ClippedQuad, Context, Scratch, Traversal, Visit};
use crate::retained::{
    Renderer,
    layout::{self, Origin},
    nodes::Slot,
};
use gpui::{BorderStyle, Bounds, Corners, Edges, Hsla, px, quad};

/// One root layer in the root's paint order, derived at commit
/// (`Renderer::order_root_layers`) so a frame does no per-root-child work.
#[derive(Clone, Copy, Debug)]
pub(in crate::retained) struct RootLayer {
    slot: Slot,
    /// A popover or sheet, which native places before entering (`Visit::Layer`); a modal
    /// fills the root and enters like an ordinary child.
    placed: bool,
}

impl RootLayer {
    /// A layer at `slot`, a child of the root, placed by `place_layer` when `placed`.
    pub(in crate::retained) fn new(slot: Slot, placed: bool) -> Self {
        Self { slot, placed }
    }

    /// The layer's slot, which the root's child slot list ends with.
    pub(in crate::retained) fn slot(self) -> Slot {
        self.slot
    }
}

/// Queues the root's layers, in paint order, to record after its ordinary children,
/// and splits them off the end of the root's child slot list so the root's own visit
/// enters only the ordinary children. O(layers): the order was derived at commit, so
/// no root child is read here. `restore_layers` puts the tail back after the walk.
/// Only a surface with layers takes this path; the ordinary node loop is unchanged.
#[cold]
pub(super) fn queue_layers(
    traversal: &mut Traversal<'_>,
    stack: &mut Vec<Visit>,
    root: Slot,
    origin: Origin,
) {
    let Some(root_visit) = stack.pop() else {
        unreachable!("begin_stack queued the root before its layers");
    };
    let layers = traversal.root_layers;
    let children = &mut traversal.nodes.get_mut(root).children;
    let Some(ordinary) = children.len().checked_sub(layers.len()) else {
        unreachable!("the root's layers are the tail of its child slot list");
    };
    debug_assert!(children.get(ordinary..).is_some_and(|tail| {
        tail.iter()
            .copied()
            .eq(layers.iter().map(|layer| layer.slot))
    }));
    // Slots are `Copy`, so this only shortens the list; its capacity stays for the
    // restore, which therefore never reallocates.
    children.truncate(ordinary);
    let context = Context {
        parent: origin,
        row_root: false,
        opacity: 1.0,
        clip: None,
        scroller: None,
    };
    for layer in layers.iter().rev() {
        let slot = layer.slot;
        stack.push(if layer.placed {
            Visit::Layer { slot, context }
        } else {
            Visit::Enter { slot, context }
        });
    }
    stack.push(root_visit);
}

/// Appends the layers `queue_layers` split off back onto the root's child slot list.
#[cold]
pub(super) fn restore_layers(traversal: &mut Traversal<'_>, root: Slot) {
    let layers = traversal.root_layers;
    traversal
        .nodes
        .get_mut(root)
        .children
        .extend(layers.iter().map(|layer| layer.slot));
}

impl Renderer {
    /// What the latest frame's sheets laid over the page together: one wash with the effect
    /// of all their backdrops, for what lies beside the content. `None` when no sheet drew
    /// one.
    pub(crate) fn sheet_wash(&self) -> Option<Hsla> {
        self.paint.wash
    }
}

/// The pinned context a `Visit::Layer` enters with, or `None` when it draws nothing.
/// Takes the loop's scratch by reference and nothing by value larger than a register
/// pair, so the loop keeps the shape `drain` documents.
#[cold]
#[inline(never)]
pub(super) fn place_layer(
    traversal: &mut Traversal<'_>,
    scratch: &mut Scratch,
    slot: Slot,
    context: Context,
) -> Option<Context> {
    // Sheets first: the set is empty on popover-only surfaces and an empty set answers
    // without hashing, so popovers keep the single lookup `place_popover` does.
    if traversal.sheets.contains(traversal.nodes.get(slot).id) {
        place_sheet(traversal, scratch, slot, context)
    } else {
        place_popover(traversal, slot, context)
    }
}

/// Records a drawn sheet's full-window backdrop quad and input barrier, above
/// everything painted before it, and returns its panel's pinned context: centred
/// (`sheet::place`) and clipped to the window minus the margins. The origin moves
/// descendants too, so painted bounds, hits and their geometry share the placement.
/// Every value it reads is this frame's, so a resize re-places in that frame. The front
/// sheet of a key window ends the inactive look of what is behind it.
fn place_sheet(
    traversal: &mut Traversal<'_>,
    scratch: &mut Scratch,
    slot: Slot,
    mut context: Context,
) -> Option<Context> {
    let state = traversal.nodes.get(slot);
    debug_assert!(traversal.sheets.contains(state.id));
    let id = state.id;
    let placement = traversal.layout.placed(state.layout, false);
    // What is behind it is recorded; the sheet and the layers after it draw live.
    if traversal.front_sheet == Some(id) {
        traversal.inactive = false;
    }
    let backdrop = traversal.animation.sheet_backdrop(id)?;
    let viewport = traversal.hits.viewport();
    if let Some(color) =
        super::super::sheet::backdrop(traversal.selection_colors.sheet_backdrop, backdrop)
    {
        let mut clear = color;
        clear.a = 0.0;
        scratch.quad(ClippedQuad {
            quad: quad(
                viewport,
                Corners::default(),
                color,
                Edges::default(),
                clear,
                BorderStyle::default(),
            ),
            clip: None,
        });
        scratch.wash = Some(super::super::sheet::stack(scratch.wash, color));
    }
    traversal.hits.sheet_backdrop(id);
    let scale = traversal.scale;
    let window = traversal.sheets.window();
    // The content area layout capped the panel to, in points: the root's own box.
    let area = Bounds {
        origin: gpui::point(px(context.parent.x / scale), px(context.parent.y / scale)),
        size: gpui::size(px(window.width / scale), px(window.height / scale)),
    };
    let offset =
        super::super::sheet::place(gpui::size(placement.width, placement.height), window, scale);
    context.parent.x += offset.x;
    context.parent.y += offset.y;
    context.clip = Some(scratch.clips.push(super::super::sheet::clip(area)));
    Some(context)
}

fn place_popover(
    traversal: &mut Traversal<'_>,
    slot: Slot,
    mut context: Context,
) -> Option<Context> {
    let state = traversal.nodes.get(slot);
    let popover = traversal.popovers.get(&state.id).unwrap_or_else(|| {
        unreachable!("popover visits are queued from the immutable popover map")
    });
    if !super::super::popover::drawn(popover, state) {
        return None;
    }
    let blocks = traversal.topmost_blocking == Some(state.id);
    if blocks {
        // Even an anchor that has never painted must block the whole window.
        traversal.hits.dismiss_popover(state.id);
    }
    // The accessibility snapshot publishes this same placement; one helper keeps the
    // two boxes from drifting apart.
    let placed = super::super::popover::placement(
        popover,
        traversal.nodes,
        traversal.layout,
        slot,
        context.parent,
        traversal.hits.viewport(),
        traversal.scale,
    )?;
    context.parent = placed.origin;
    let placement = placed.layout;
    let passive = popover.passive();
    if blocks || passive {
        let snapped = layout::snapped(
            context.parent.x + placement.x,
            context.parent.y + placement.y,
            placement,
            traversal.scale,
        );
        if blocks {
            traversal.hits.popover_box(state.id, snapped);
        } else {
            // A passive popup is opaque to the pointer without blocking the window.
            traversal.hits.passive_popover_box(state.id, snapped);
        }
    }
    // Pinned enters take an absolute origin; descendants inherit the translation.
    context.parent.x += placement.x;
    context.parent.y += placement.y;
    Some(context)
}
