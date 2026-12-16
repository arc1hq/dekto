//! A reorder drag's preview: recording the dragged row's subtree again at the pointer
//! into buffers of its own, the dimmed source and the drop line in the list.

use super::{
    ClipId, ClippedQuad, Context, ListPaint, Marks, PaintOp, Scratch, Traversal, Visit, background,
    drain, emit,
};
use crate::retained::{
    Renderer,
    hit::HitIndex,
    layout::{LayoutTree, Origin},
    nodes::{Content, Decoration, Nodes, Painted, Slot},
};
use dekto_core::Tree;
use gpui::{
    App, BorderStyle, Bounds, ContentMask, Corners, Edges, Hsla, Pixels, Window, WindowTextSystem,
    px, quad,
};
use std::ops::Range;

/// What a reorder drag's preview records into, kept for the whole drag so its frames
/// do not allocate once the buffers have grown.
#[derive(Default)]
pub(in crate::retained) struct PreviewBuffers {
    pub(super) scratch: Scratch,
    /// Takes the regions the preview's subtree would record; never queried, so the
    /// preview takes no press, hover, scroll or tooltip.
    hits: HitIndex,
    /// The subtree's frame stamps, put back after the recording.
    saved: Vec<Saved>,
}

/// One preview node's state that recording it again would overwrite.
struct Saved {
    slot: Slot,
    painted: Option<Painted>,
}

impl Renderer {
    /// Records and emits the preview of a reorder drag's source, above everything the
    /// frame painted: the source's subtree at the pointer minus the grab offset, at
    /// `REORDER_PREVIEW_OPACITY` of its accumulated opacity, clipped to the window only.
    /// A source without layout to paint previews as a placeholder of its last painted
    /// size. The recording leaves the frame as it found it: its regions go to a
    /// throwaway index and its stamps are restored. A text input keeps one placement for
    /// painting and IME geometry, so the preview draws the text that input shows in place
    /// from the input's state without recording it (`record_preview_input`).
    #[expect(clippy::too_many_lines, reason = "one line per `Traversal` field")]
    #[cold]
    #[inline(never)]
    pub(super) fn paint_reorder_preview(
        &mut self,
        tree: &Tree,
        text: &WindowTextSystem,
        window: &mut Window,
        cx: &mut App,
    ) {
        let Self {
            pointer,
            nodes,
            layout,
            list_indices,
            animation,
            counters,
            root,
            frame,
            selection_look,
            system_colors,
            splits: super::super::split::Splits { split_layouts, .. },
            date_fields,
            ..
        } = self;
        let Some(preview) = super::super::drag::preview_frame(
            pointer.get_mut::<super::super::drag::ReorderSession>(),
        ) else {
            return;
        };
        let scale = window.scale_factor();
        let buffers = preview.buffers;
        let scratch = &mut buffers.scratch;
        scratch.clear_recording();
        let Some(list) = nodes.slot(preview.list) else {
            return;
        };
        let Some(inherited) = inherited_opacity(nodes, animation, list, *root) else {
            // The layer holding the list is not drawn.
            return;
        };
        let opacity = super::super::drag::REORDER_PREVIEW_OPACITY * inherited;
        let row = nodes.slot(preview.row);
        if let Some(painted) = row.and_then(|row| nodes.get(row).painted) {
            *preview.size = painted.bounds.size;
        }
        if let Some(row) =
            row.filter(|&row| preview_ready(nodes, layout, list_indices, preview.list, row))
        {
            buffers.saved.clear();
            save_subtree(nodes, row, &mut buffers.saved);
            buffers.hits.begin(window.content_mask().bounds);
            let none = dekto_core::NodeMap::default();
            let sheets = super::super::sheet::Sheets::default();
            let context = Context {
                parent: Origin {
                    x: f32::from(preview.origin.x) * scale,
                    y: f32::from(preview.origin.y) * scale,
                },
                row_root: true,
                opacity,
                clip: None,
                scroller: None,
            };
            let shadow_reach = nodes.shadow_reach() * scale;
            record_preview(
                &mut Traversal {
                    nodes,
                    popovers: &none,
                    sheets: &sheets,
                    topmost_blocking: None,
                    root_layers: &[],
                    animation,
                    list_indices: &ListPaint {
                        indices: list_indices,
                        selection: None,
                        stripes: None,
                    },
                    layout,
                    hits: &mut buffers.hits,
                    splits: split_layouts,
                    counters,
                    text,
                    date_fields,
                    tree,
                    focus_target: None,
                    focused: None,
                    inactive: false,
                    front_sheet: None,
                    ring: None,
                    ring_box: None,
                    ring_shape: super::Ring::CONTROL,
                    stepper_pressed: None,
                    emphasized: None,
                    selection_colors: selection_look.colors,
                    system_colors,
                    frame: *frame,
                    scale,
                    reorder_line: None,
                    preview: true,
                    shadow_reach,
                },
                scratch,
                row,
                context,
            );
            for saved in buffers.saved.drain(..) {
                nodes.get_mut(saved.slot).painted = saved.painted;
            }
        } else {
            // The active selection colour, at the preview's opacity, marks a row native
            // has no layout for.
            let placeholder = Decoration {
                background: Some(selection_look.colors.active),
                ..Decoration::NONE
            };
            let bounds = Bounds {
                origin: preview.origin,
                size: *preview.size,
            };
            if let Some(quad) = background(&placeholder, bounds, opacity) {
                scratch.quad(ClippedQuad { quad, clip: None });
            }
        }
        emit(
            nodes,
            counters,
            scratch,
            Marks {
                selection: None,
                caret: super::super::input_caret::Caret::NONE,
            },
            scale,
            window,
            cx,
        );
    }

    /// The input text rows the latest reorder preview drew: text, window origin and
    /// run colour, opacity applied. Empty without a drag.
    #[cfg(test)]
    pub(crate) fn preview_input_rows(&self) -> Vec<super::super::debug_tests::PreviewText> {
        match self.pointer.get::<crate::retained::drag::ReorderSession>() {
            Some(super::super::drag::ReorderSession::Dragging { preview, .. }) => preview
                .buffers
                .scratch
                .preview_rows
                .iter()
                .map(super::super::input::PreviewRow::painted)
                .collect(),
            _ => Vec::new(),
        }
    }
}

/// The opacity `list`'s rows inherit: every ancestor's displayed factor, from the list
/// up, and the modal motion of the layer holding it, as the frame's recording
/// multiplied them down. `None` when that layer is not drawn. O(depth).
fn inherited_opacity(
    nodes: &Nodes,
    animation: &mut super::super::animation::Animations,
    list: Slot,
    root: Slot,
) -> Option<f32> {
    let mut opacity = 1.0;
    let mut cursor = Some(list);
    while let Some(slot) = cursor {
        let state = nodes.get(slot);
        let modal = animation.modal_sample(state, root)?;
        if !matches!(state.content, Content::Root) {
            opacity *= animation.displayed(state.id, &state.decoration).opacity * modal.opacity;
        }
        cursor = state.parent;
    }
    Some(opacity)
}

/// Whether the realized source `row` of `list` has layout to paint: painted before,
/// laid out since its last change and, in an estimated list, measured.
fn preview_ready(
    nodes: &Nodes,
    layout: &LayoutTree,
    list_indices: &dekto_core::NodeMap<super::super::list::RowIndex>,
    list: dekto_core::NodeId,
    row: Slot,
) -> bool {
    let state = nodes.get(row);
    if state.painted.is_none() || layout.dirty(state.layout) {
        return false;
    }
    list_indices
        .get(&list)
        .is_some_and(|index| match index.mode {
            super::super::list_index::ExtentMode::Fixed(_) => true,
            super::super::list_index::ExtentMode::Estimated(_) => {
                index.core_position(state.id).is_some() && index.measured(state.id)
            }
        })
}

/// Saves the frame stamp of `row` and of every node below it, breadth first, using
/// `saved` itself as the queue.
fn save_subtree(nodes: &Nodes, row: Slot, saved: &mut Vec<Saved>) {
    let save = |slot: Slot| Saved {
        slot,
        painted: nodes.get(slot).painted,
    };
    saved.push(save(row));
    let mut next = 0;
    while let Some(entry) = saved.get(next) {
        let parent = entry.slot;
        next += 1;
        saved.extend(nodes.get(parent).children.iter().map(|&child| save(child)));
    }
}

/// Multiplies the dragged row's own displayed opacity factor, which the painter
/// carries down its subtree, and returns the slot and the target factor to restore, if
/// it scaled the target. A row whose opacity transitions keeps its target, so its tween
/// is not retargeted, and the animation scales what it displays instead.
#[cold]
#[inline(never)]
pub(super) fn dim_source(
    nodes: &mut Nodes,
    animation: &mut super::super::animation::Animations,
    slot: Slot,
) -> Option<(Slot, f32)> {
    let state = nodes.get_mut(slot);
    if animation.dim_transitioning(state.id, super::super::drag::REORDER_SOURCE_OPACITY) {
        return None;
    }
    let decoration = &mut state.decoration;
    let opacity = decoration.opacity;
    decoration.opacity = opacity * super::super::drag::REORDER_SOURCE_OPACITY;
    Some((slot, opacity))
}

/// Undoes `dim_source` after the recording, so no restyle and no reorder preview reads
/// the dimmed factor.
#[cold]
#[inline(never)]
pub(super) fn undim_source(
    nodes: &mut Nodes,
    animation: &mut super::super::animation::Animations,
    dimmed: Option<(Slot, f32)>,
) {
    animation.undim();
    if let Some((slot, opacity)) = dimmed {
        nodes.get_mut(slot).decoration.opacity = opacity;
    }
}

/// Queues the reorder indicator of `gap` above a list's rows and sticky header,
/// inside the list's clip: a line in the accent colour across the content box.
#[cold]
#[inline(never)]
pub(super) fn queue_reorder_line(
    stack: &mut Vec<Visit>,
    scratch: &mut Scratch,
    padding: Bounds<Pixels>,
    gap: super::super::list::ReorderGap,
    accent: Hsla,
    opacity: f32,
    clip: ClipId,
) {
    let (cross_start, cross_length) = gap.cross;
    #[expect(
        clippy::cast_possible_truncation,
        reason = "logical offsets inside one list's viewport; f32 is what GPUI's points hold"
    )]
    let (line, cross_start, cross_length, thickness) = (
        gap.line as f32,
        cross_start as f32,
        cross_length as f32,
        px(super::super::list::REORDER_LINE as f32),
    );
    let bounds = if gap.horizontal {
        Bounds {
            origin: padding.origin + gpui::point(px(line), px(cross_start)),
            size: gpui::size(thickness, px(cross_length)),
        }
    } else {
        Bounds {
            origin: padding.origin + gpui::point(px(cross_start), px(line)),
            size: gpui::size(px(cross_length), thickness),
        }
    };
    // The active selection colour, opaque: a 2-point line at a translucent selection
    // alpha is too faint.
    let mut color = accent;
    color.a = opacity;
    let mut clear = color;
    clear.a = 0.0;
    stack.push(scratch.defer(ClippedQuad {
        quad: quad(
            bounds,
            Corners::default(),
            color,
            Edges::default(),
            clear,
            BorderStyle::default(),
        ),
        clip: Some(clip),
    }));
}

/// Records a reorder preview: `row`'s subtree with `context`, which pins its origin.
#[cold]
#[inline(never)]
fn record_preview(
    traversal: &mut Traversal<'_>,
    scratch: &mut Scratch,
    row: Slot,
    context: Context,
) {
    let mut stack = std::mem::take(&mut scratch.stack);
    stack.clear();
    stack.push(Visit::Pinned { slot: row, context });
    scratch.stack = drain(traversal, scratch, stack, row);
}

/// Queues the text an input shows in place, moved to a reorder preview's `content` box
/// at the preview's opacity, inside `clip`. Neither the input's placement nor its
/// shaping changes, so the in-place input and its input-method geometry stay as the
/// frame recorded them; the preview draws no caret, selection or composition.
#[cold]
#[inline(never)]
pub(super) fn record_preview_input(
    input: &super::super::input::InputState,
    scratch: &mut Scratch,
    opacity: f32,
    scale: f32,
    text: &WindowTextSystem,
    content: Bounds<Pixels>,
    clip: Bounds<Pixels>,
) {
    let start = scratch.preview_rows.len();
    input.preview_rows(content, opacity, scale, text, &mut scratch.preview_rows);
    scratch.ops.push(PaintOp::PreviewInput {
        rows: start..scratch.preview_rows.len(),
        clip,
    });
}

/// Paints the `rows` of `preview_rows` one `PaintOp::PreviewInput` names, inside
/// `clip`. Out of line, like `record_preview_input`, so `emit`'s loop for a frame
/// carries only a call for an op only a reorder preview records.
#[cold]
#[inline(never)]
pub(super) fn paint_preview_rows(
    preview_rows: &[super::super::input::PreviewRow],
    rows: Range<usize>,
    clip: Bounds<Pixels>,
    window: &mut Window,
    cx: &mut App,
) {
    let rows = preview_rows
        .get(rows)
        .unwrap_or_else(|| unreachable!("preview input ops name rows recorded with them"));
    window.with_content_mask(Some(ContentMask { bounds: clip }), |window| {
        for row in rows {
            row.paint(window, cx);
        }
    });
}
