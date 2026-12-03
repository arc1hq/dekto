//! Sticky list headers, pinned over a list's rows, and table body stripes beneath them.

use super::{ClippedQuad, Context, Scratch, Traversal, Visit, background, selection_paint};
use crate::retained::{
    layout::Origin,
    nodes::{Decoration, Slot},
};
use gpui::{Bounds, Corners, Pixels, px};

/// Rounded ends of table stripes: the LS-5 selection fill's radius, as TB-0 measured
/// the inset stripe and selection corners identical on screen.
const ROW_FILL_RADIUS: Pixels = px(6.0);

/// Queues the sticky pass of a list with a placement, beneath its rows so it runs
/// after them, and returns the realized header those rows must not paint again.
#[cold]
#[inline(never)]
pub(super) fn queue_sticky(
    traversal: &Traversal<'_>,
    stack: &mut Vec<Visit>,
    scratch: &mut Scratch,
    slot: Slot,
    children: Context,
) -> Option<Slot> {
    // Stripes first: selection fills paint over them.
    if let Some(stripes) = traversal.list_indices.stripes {
        record_stripes(traversal, scratch, stripes, slot, children);
    }
    if traversal.list_indices.selection.is_some() {
        selection_paint::record(traversal, scratch, slot, children);
    }
    let placement = traversal
        .list_indices
        .get(&traversal.nodes.get(slot).id)
        .and_then(super::super::list::RowIndex::sticky_placement)?;
    stack.push(Visit::Sticky {
        slot,
        context: children,
    });
    placement.node.and_then(|node| traversal.nodes.slot(node))
}

/// A table body's prepared stripes, beneath its rows in its content clip. Each
/// colour converts once per list recording; each row clamps its own radius.
#[inline(never)]
fn record_stripes(
    traversal: &Traversal<'_>,
    scratch: &mut Scratch,
    stripes: &super::super::table::Stripes,
    slot: Slot,
    context: Context,
) {
    let Some((colors, boxes)) = stripes.get(traversal.nodes.get(slot).id) else {
        return;
    };
    let template = |color| {
        let decoration = Decoration {
            background: Some(color),
            corner_radii: gpui::Corners::all(ROW_FILL_RADIUS),
            ..Decoration::NONE
        };
        background(&decoration, Bounds::default(), context.opacity)
    };
    let (even, odd) = (template(colors.even), template(colors.odd));
    for stripe in boxes {
        // A transparent colour has no quad to paint.
        let Some(template) = (if stripe.odd { &odd } else { &even }) else {
            continue;
        };
        let (_, bounds) = context.parent.place(stripe.placement, traversal.scale);
        let mut quad = template.clone();
        quad.bounds = bounds;
        quad.corner_radii = Corners::all(ROW_FILL_RADIUS).clamp_radii_for_quad_size(bounds.size);
        scratch.quad(ClippedQuad {
            quad,
            clip: context.clip,
        });
    }
}

/// Drops the header's ordinary enter among the rows queued from `queued` on, so the
/// shared child queue carries no per-child check; O(rows queued), once per list.
#[cold]
#[inline(never)]
pub(super) fn unqueue_row(stack: &mut Vec<Visit>, queued: usize, header: Slot) {
    // `queued` is the stack length taken just before this list's rows were pushed.
    debug_assert!(queued <= stack.len(), "rows are queued after `queued`");
    let rows = stack.get(queued..).unwrap_or_default();
    if let Some(position) = rows
        .iter()
        .position(|visit| matches!(visit, Visit::Enter { slot, .. } if *slot == header))
    {
        stack.remove(queued + position);
    }
}

/// Runs after ordinary rows, before indicators and the list border. The translated
/// enter uses the ordinary traversal, so text, input frames, focus rings and hits
/// all consume the same absolute origin and effective clip.
#[cold]
#[inline(never)]
pub(super) fn record_sticky(
    traversal: &mut Traversal<'_>,
    scratch: &mut Scratch,
    stack: &mut Vec<Visit>,
    slot: Slot,
    mut context: Context,
) {
    let state = traversal.nodes.get(slot);
    let placement = traversal
        .list_indices
        .get(&state.id)
        .and_then(super::super::list::RowIndex::sticky_placement)
        .unwrap_or_else(|| unreachable!("sticky visits require a placement"));
    let scale = traversal.scale;
    let border = traversal.layout.border(state.layout);
    let padding = traversal.layout.padding(state.layout);
    let leading = gpui::point(
        px((context.parent.x + border.left + padding.left) / scale),
        px((context.parent.y + border.top + padding.top) / scale),
    );
    let occupied = placement.occupied;
    let bounds = Bounds {
        origin: leading
            + gpui::point(
                px(crate::style::number(occupied.x)),
                px(crate::style::number(occupied.y)),
            ),
        size: gpui::size(
            px(crate::style::number(occupied.width)),
            px(crate::style::number(occupied.height)),
        ),
    };
    let clip = scratch
        .clips
        .bounds(context.clip)
        .unwrap_or_else(|| traversal.hits.viewport())
        .intersect(&bounds);
    if clip.is_empty() {
        return;
    }
    let owner = context
        .scroller
        .unwrap_or_else(|| unreachable!("sticky list has a scroll region"));
    traversal.hits.sticky_scroller(owner, bounds, clip);
    traversal.hits.occlude_sticky(state.id, bounds, clip);
    context.clip = Some(scratch.clips.push(clip));
    if !placement.ready {
        let decoration = traversal.animation.displayed(state.id, &state.decoration);
        let placeholder = Decoration {
            background: decoration.background,
            ..Decoration::NONE
        };
        if let Some(quad) = background(&placeholder, bounds, context.opacity) {
            scratch.quad(ClippedQuad {
                quad,
                clip: context.clip,
            });
        }
        return;
    }
    let header = placement
        .node
        .and_then(|node| traversal.nodes.slot(node))
        .unwrap_or_else(|| unreachable!("ready sticky placement has a realized header"));
    let natural = traversal
        .layout
        .placed(traversal.nodes.get(header).layout, true);
    let horizontal = super::super::props(
        traversal
            .tree
            .get(state.id)
            .unwrap_or_else(|| unreachable!("realized list is live")),
    )
    .and_then(|props| props.list.as_ref())
    .unwrap_or_else(|| unreachable!("sticky placement belongs to a list"))
    .axis
        == dekto_core::ListAxis::Horizontal;
    let mut absolute = Origin {
        x: context.parent.x + natural.x,
        y: context.parent.y + natural.y,
    };
    if horizontal {
        absolute.x = f32::from(leading.x) * scale + crate::style::number(placement.origin) * scale;
    } else {
        absolute.y = f32::from(leading.y) * scale + crate::style::number(placement.origin) * scale;
    }
    context.parent = absolute;
    stack.push(Visit::Pinned {
        slot: header,
        context,
    });
}
