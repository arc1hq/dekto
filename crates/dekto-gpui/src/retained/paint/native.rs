//! Native content recorders: slider and Stepper parts, a date Stepper's field, the
//! chevron mark, split dividers and outline disclosure triangles, which
//! `Interest::native` routes here out of the per-node loop.

use super::{ClipId, ClippedQuad, PaintOp, Scratch, Traversal, Visit, selection_paint};
use crate::retained::{
    layout::Origin,
    nodes::{Content, Slot},
    slider::Emphasis,
};
use gpui::{BorderStyle, Bounds, ContentMask, Corners, Edges, Hsla, Pixels, Window, quad};

/// Records the native content a node's `Interest::native` flag stands for: a slider's
/// or a stepper's parts, and a split container's dividers or an expandable outline
/// row's disclosure triangle queued to record after its subtree, so they paint and take
/// the pointer above it and below anything painted later.
///
/// One flag test in the per-node loop covers both, and the work is out of line. It
/// takes the few values it reads by value rather than `&Visited`: handing the loop's
/// `Visited` to an out-of-line call, or keeping its fields alive for a test placed
/// later in the loop, made every node about 20% slower even without splits.
///
/// The bounds arrive as a corner and a size, not one `Bounds`: the Rust ABI passes
/// each of those two-float pairs in registers but a whole `Bounds` behind a pointer.
/// LLVM may point that argument straight into the loop's `Visited`, and then every
/// node stores all of `Visited` to the stack: an unrelated change elsewhere once made
/// quiet sibling frames about 10% slower that way.
#[expect(clippy::too_many_arguments, reason = "scalars the loop already holds")]
#[inline(never)]
pub(super) fn record_native(
    traversal: &mut Traversal<'_>,
    scratch: &mut Scratch,
    stack: &mut Vec<Visit>,
    slot: Slot,
    corner: gpui::Point<Pixels>,
    size: gpui::Size<Pixels>,
    origin: Origin,
    opacity: f32,
    clip: Option<ClipId>,
) {
    let state = traversal.nodes.get(slot);
    let interest = state.interest;
    let container = !state.children.is_empty()
        && matches!(
            state.content,
            Content::Root | Content::View | Content::Image(_)
        );
    if interest.slider() {
        let bounds = Bounds {
            origin: corner,
            size,
        };
        record_slider(traversal, scratch, slot, bounds, opacity, clip);
    }
    if interest.stepper() {
        record_stepper(traversal, scratch, slot, corner, size, opacity, clip);
    }
    if interest.chevron() {
        let bounds = Bounds {
            origin: corner,
            size,
        };
        record_chevron(traversal, scratch, slot, bounds, opacity, clip);
    }
    // Pushed before the children, so it pops after the panes.
    if interest.split() && container && traversal.splits.contains_key(&slot) {
        stack.push(Visit::Dividers {
            slot,
            origin,
            opacity,
            clip,
        });
    }
    // Likewise after the row's content, so the slot is topmost within the row.
    if interest.outline() {
        stack.push(Visit::Disclosure {
            slot,
            opacity,
            clip,
        });
    }
}

/// Records the disclosure triangle of the expandable outline row at `slot`, stamped by
/// `record_node` earlier in this recording, and its hit slot, under `clip`. The slot is
/// the gutter's marker column (`outline::disclosure_slot`); the triangle shows the
/// committed declaration, never a predicted one.
#[inline(never)]
pub(super) fn record_disclosure(
    traversal: &mut Traversal<'_>,
    scratch: &mut Scratch,
    slot: Slot,
    opacity: f32,
    clip: Option<ClipId>,
) {
    let state = traversal.nodes.get(slot);
    let id = state.id;
    let Some(painted) = state.painted else {
        unreachable!("record_node stamps a row before its disclosure visit pops");
    };
    let Some(row) = traversal.tree.get(id) else {
        unreachable!("outline interest is derived from a live row's props");
    };
    let Some(declaration) = super::super::props(row).and_then(|props| props.outline_row) else {
        unreachable!("outline interest is set only for a declared expandable row");
    };
    let Some(rows_revision) = row
        .parent()
        .and_then(|list| traversal.tree.list_rows(list.id()))
        .map(dekto_core::ListRowsState::revision)
    else {
        unreachable!("core keeps outline rows direct children of an outline list");
    };
    let border = traversal.layout.border(state.layout).left / traversal.scale;
    let bounds = super::super::outline::disclosure_slot(
        painted.bounds,
        border,
        declaration.level(),
        traversal.scale,
    );
    let viewport = traversal.hits.viewport();
    let clipped = scratch
        .clips
        .bounds(clip)
        .unwrap_or(viewport)
        .intersect(&viewport);
    if !traversal.preview {
        traversal.hits.push_disclosure(
            super::super::hit::PaintedDisclosure {
                row: id,
                rows_revision,
                expanded: declaration.expanded(),
            },
            bounds,
            clipped,
        );
    }
    if opacity <= 0.0 || clipped.intersect(&bounds).is_empty() {
        return;
    }
    let path = super::super::outline::chevron(bounds, declaration.expanded(), traversal.scale);
    scratch.ops.push(PaintOp::Path {
        path,
        color: selection_paint::disclosure_color(traversal, row).opacity(opacity),
        clip: clipped,
    });
}

/// Fills each drawn divider and records each band of the split at `slot`, whose border
/// box starts at `origin` (see `split::dividers`), under `clip`.
#[inline(never)]
pub(super) fn record_dividers(
    traversal: &mut Traversal<'_>,
    scratch: &mut Scratch,
    slot: Slot,
    origin: Origin,
    opacity: f32,
    clip: Option<ClipId>,
) {
    let id = traversal.nodes.get(slot).id;
    let clipped = scratch
        .clips
        .bounds(clip)
        .unwrap_or(traversal.hits.viewport());
    let system = traversal.system_colors;
    let hits = &mut *traversal.hits;
    super::super::split::dividers(
        traversal.splits,
        traversal.nodes,
        traversal.layout,
        slot,
        origin,
        traversal.scale,
        |divider| {
            let fill = divider
                .fill
                .map(|(bounds, color)| (bounds, crate::style::resolve(color, system)))
                .filter(|(_, color)| !color.is_transparent());
            if let Some((bounds, color)) = fill {
                let mut clear = color;
                clear.a = 0.0;
                scratch.quad(ClippedQuad {
                    quad: quad(
                        bounds,
                        Corners::default(),
                        color.opacity(opacity),
                        Edges::default(),
                        clear,
                        BorderStyle::default(),
                    ),
                    clip,
                });
            }
            hits.push_divider(id, divider.band, clipped, divider.index);
        },
    );
}

/// Queues a slider's track, fill, thumb with its shadow and focus ring between its
/// background and its border, at the live value core holds, under the clip in effect at the
/// node. The ring shows while the slider shows its focus style, unless it declares a focus
/// style of its own, which then is the indicator. A disabled slider shows no ring and a grey
/// fill; in an inactive window the fill is grey too.
fn record_slider(
    traversal: &Traversal<'_>,
    scratch: &mut Scratch,
    slot: Slot,
    bounds: Bounds<Pixels>,
    opacity: f32,
    clip: Option<ClipId>,
) {
    let state = traversal.nodes.get(slot);
    let Some(dekto_core::NodeKind::Element(dekto_core::Kind::Slider(slider))) =
        traversal.tree.get(state.id).map(dekto_core::NodeRef::kind)
    else {
        unreachable!("slider interest is set only for live sliders");
    };
    let content =
        super::super::slider::content_box(traversal.layout, state.layout, bounds, traversal.scale);
    let ring = traversal.ring == Some(state.id) && slider.props.focus_style.is_empty();
    let emphasis = if slider.disabled {
        Emphasis::Disabled
    } else if traversal.inactive {
        Emphasis::Inactive
    } else if ring {
        Emphasis::FocusRing
    } else {
        Emphasis::Plain
    };
    let system = traversal.system_colors;
    let Some(quads) = super::super::slider::quads(slider, content, opacity, emphasis, system)
    else {
        return;
    };
    for quad in [quads.track, quads.fill] {
        scratch.quad(ClippedQuad { quad, clip });
    }
    scratch.ops.push(PaintOp::ThumbShadow {
        bounds: quads.thumb.bounds,
        opacity,
        clip,
    });
    for quad in std::iter::once(quads.thumb).chain(quads.ring) {
        scratch.quad(ClippedQuad { quad, clip });
    }
}

/// Queues a Stepper's face, dimmed half, pressed half or divider, chevrons and focus ring
/// between its background and its border, under the clip in effect at the node, in the
/// colours the appearance lane cached. The ring shows while the Stepper shows its focus
/// style, unless it is disabled or declares a focus style of its own. Arrows dim from
/// the live value each frame, so no input path needs to invalidate them. A date
/// Stepper branches once, to `record_date`.
///
/// Out of line and not `#[cold]` (see `record_node`), taking scalars as `record_native`
/// does.
#[inline(never)]
fn record_stepper(
    traversal: &mut Traversal<'_>,
    scratch: &mut Scratch,
    slot: Slot,
    corner: gpui::Point<Pixels>,
    size: gpui::Size<Pixels>,
    opacity: f32,
    clip: Option<ClipId>,
) {
    test_count!(scratch.stepper_records);
    let id = traversal.nodes.get(slot).id;
    let tree = traversal.tree;
    let Some(dekto_core::NodeKind::Element(dekto_core::Kind::Stepper(stepper))) =
        tree.get(id).map(dekto_core::NodeRef::kind)
    else {
        unreachable!("stepper interest is set only for live steppers");
    };
    let viewport = traversal.hits.viewport();
    let visible = scratch
        .clips
        .bounds(clip)
        .unwrap_or(viewport)
        .intersect(&viewport);
    let look = super::super::stepper::Look {
        pressed: traversal
            .stepper_pressed
            .filter(|(held, _)| *held == id)
            .map(|(_, direction)| direction),
        disabled: stepper.disabled,
        unavailable: super::super::stepper::Unavailable::of(stepper),
        // A date field's focus indicator is its selected segment (A7).
        ring: traversal.ring == Some(id)
            && !stepper.disabled
            && stepper.props.focus_style.is_empty()
            && stepper.date.is_none(),
        colors: traversal.selection_colors.stepper,
        opacity,
        chevrons: super::super::stepper::Chevrons::Numeric,
        inactive: traversal.inactive,
    };
    let bounds = Bounds {
        origin: corner,
        size,
    };
    if stepper.date.is_some() {
        record_date(traversal, scratch, id, stepper, bounds, visible, look, clip);
        return;
    }
    record_chrome(scratch, bounds, visible, look, traversal.scale, clip);
}

/// Queues a `chevron` View's mark, centred in its content box, after its background and
/// before its children and border, in its ink for the window's state (`chevron::ink`)
/// times `opacity`, under the clip in effect. The template is cached; recording only translates it.
#[inline(never)]
fn record_chevron(
    traversal: &Traversal<'_>,
    scratch: &mut Scratch,
    slot: Slot,
    bounds: Bounds<Pixels>,
    opacity: f32,
    clip: Option<ClipId>,
) {
    let state = traversal.nodes.get(slot);
    let Some(chevron) = traversal
        .tree
        .get(state.id)
        .and_then(super::super::props)
        .and_then(|props| props.chevron)
    else {
        unreachable!("chevron interest is set only for live Views declaring one");
    };
    if opacity <= 0.0 {
        return;
    }
    let content =
        super::super::slider::content_box(traversal.layout, state.layout, bounds, traversal.scale);
    let viewport = traversal.hits.viewport();
    let visible = scratch
        .clips
        .bounds(clip)
        .unwrap_or(viewport)
        .intersect(&viewport);
    scratch.ops.push(PaintOp::Path {
        path: super::super::chevron::path(chevron.direction, content, traversal.scale),
        color: super::super::chevron::ink(chevron, traversal.inactive, traversal.system_colors)
            .opacity(opacity),
        clip: visible,
    });
}

/// Queues the arrow chrome of a Stepper face laid out at `bounds`.
fn record_chrome(
    scratch: &mut Scratch,
    bounds: Bounds<Pixels>,
    visible: Bounds<Pixels>,
    look: super::super::stepper::Look,
    scale: f32,
    clip: Option<ClipId>,
) {
    let Some(chrome) = super::super::stepper::Chrome::new(bounds, visible, look, scale) else {
        return;
    };
    for quad in std::iter::once(chrome.face).chain(chrome.fills.into_iter().flatten()) {
        scratch.quad(ClippedQuad { quad, clip });
    }
    for (path, color) in std::iter::once(chrome.chevrons).chain(chrome.down) {
        scratch.ops.push(PaintOp::Path {
            path,
            color,
            clip: visible,
        });
    }
    if let Some(quad) = chrome.ring {
        scratch.quad(ClippedQuad { quad, clip });
    }
}

/// Queues a date Stepper laid out at `bounds`: the text area's bezel, the arrow face
/// (Stepper chrome on its own rectangle with smaller chevrons, never a ring), then the
/// selected segment's fill, then the field text, the fill and text clipped to the leaf
/// inside the clip in effect.
/// The fill shows only while the leaf is the emphasized focus target (A7).
#[expect(clippy::too_many_arguments, reason = "values `record_stepper` holds")]
#[inline(never)]
fn record_date(
    traversal: &mut Traversal<'_>,
    scratch: &mut Scratch,
    id: dekto_core::NodeId,
    stepper: &dekto_core::StepperProps,
    bounds: Bounds<Pixels>,
    visible: Bounds<Pixels>,
    look: super::super::stepper::Look,
    clip: Option<ClipId>,
) {
    let shown = bounds.intersect(&visible);
    if look.opacity <= 0.0 || shown.size.width <= Pixels::ZERO || shown.size.height <= Pixels::ZERO
    {
        return;
    }
    let frame = super::super::date_field::Frame {
        bounds,
        scale: traversal.scale,
        emphasized: traversal.emphasized == Some(id),
        colors: &traversal.selection_colors,
        opacity: look.opacity,
        preview: traversal.preview,
    };
    let recorded =
        traversal
            .date_fields
            .record(id, stepper, &frame, traversal.text, traversal.counters);
    let bezel = recorded.bezel;
    scratch.quad(ClippedQuad {
        quad: quad(
            bezel.bounds,
            Corners::all(bezel.radius),
            bezel.colors.fill,
            Edges::all(super::super::date_field::BEZEL_BORDER),
            bezel.colors.border,
            BorderStyle::default(),
        ),
        clip,
    });
    if let Some(arrows) = recorded.arrows {
        let look = super::super::stepper::Look {
            chevrons: super::super::stepper::Chevrons::Date {
                width: arrows.chevron_width,
            },
            ..look
        };
        record_chrome(scratch, arrows.face, visible, look, traversal.scale, clip);
    }
    if let Some((fill, color)) = recorded.fill {
        let leaf = scratch.clips.push(shown);
        scratch.quad(ClippedQuad {
            quad: quad(
                fill,
                Corners::all(super::super::date_field::SEGMENT_RADIUS),
                color,
                Edges::default(),
                Hsla::transparent_black(),
                BorderStyle::default(),
            ),
            clip: Some(leaf),
        });
    }
    scratch.ops.push(PaintOp::Date {
        row: scratch.date_rows.len(),
        clip: shown,
    });
    scratch.date_rows.push(recorded.row);
}

/// Paints date row `row` inside `clip`. Out of line, so `emit`'s loop carries only a
/// call for an op that only date Steppers record.
#[inline(never)]
pub(super) fn paint_date_row(
    rows: &[super::super::date_field::DateRow],
    row: usize,
    clip: Bounds<Pixels>,
    window: &mut Window,
) {
    let row = rows
        .get(row)
        .unwrap_or_else(|| unreachable!("date ops name rows recorded with them"));
    window.with_content_mask(Some(ContentMask { bounds: clip }), |window| {
        row.paint(window);
    });
}
