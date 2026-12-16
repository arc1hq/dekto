//! The system's focus ring: the one box it surrounds this frame, its shape, and where a
//! clip leaves it room.
//!
//! A frame looks the box up once, from the focused node; the paint loop compares one slot
//! per node. Slider and Stepper ring their own parts with the same shape (`paint::native`,
//! `stepper::Chrome`).

use super::{
    ClipId, ClippedQuad, Scratch, Traversal, Visit,
    decoration::{radii, strokes},
};
use crate::retained::{
    focus::Focus,
    nodes::{Decoration, Nodes, Slot, native_leaf},
    props,
};
use dekto_core::{AccessibilityRole, Kind, NodeId, NodeKind, NodeRef, Tree};
use gpui::{BorderStyle, Bounds, Corners, Edges, Hsla, PaintQuad, Pixels, px, quad};

/// Where a ring lies against the box it surrounds, in logical points.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(in crate::retained) struct Ring {
    /// How far it reaches outside the box.
    outset: f32,
    /// How far it reaches inside the box.
    inset: f32,
    /// How much larger its outer corner radius is than the box's.
    radius: f32,
}

impl Ring {
    /// Every control but a text field, as `AppKit` rings a push button, a checkbox's box, a
    /// switch's track, a slider's knob, a stepper and a calendar (ST-7 and hue-11's captures):
    /// concentric with the box, its outermost device pixel inside the box's edge.
    pub(in crate::retained) const CONTROL: Self = Self {
        outset: 3.0,
        inset: 0.5,
        radius: 3.0,
    };

    /// A text field's. `AppKit` draws the ring from 3 pt outside a field's frame to 0.5 pt
    /// inside it, and its bezel line from 1 pt outside the frame to the frame; a Dekto field's
    /// border box is that line's outer edge, so the ring starts 2 pt outside it, and covers the
    /// line and 0.5 pt beyond (TI-1).
    ///
    /// The radius is measured, not derived: the bezel of `NSTextField` and `NSComboBox` fits a
    /// 6.375 pt circular corner and the ring's outer edge a 9.125 pt one (CB-FIX-4), 0.75 pt
    /// rounder than a concentric corner would be. Whether `AppKit` keeps that offset at another
    /// radius is unknown. It does not show on a `SearchField`, whose ends are round: its ring's
    /// radius is held at half the ring's height.
    const FIELD: Self = Self {
        outset: 2.0,
        inset: 1.5,
        radius: 2.75,
    };

    /// The ring around a box painted at `bounds` with corner radii `corners`, in `color`.
    ///
    /// `visible` is the part of the window its clip leaves. A side that has no room there,
    /// because the box reaches to the clip's edge or near it, moves in to that edge and keeps
    /// its width, so the ring of a control at the edge of a `ScrollView` is whole. A side on
    /// which the box itself is cut stays where it is and is cut with the box.
    pub(in crate::retained) fn around(
        self,
        bounds: Bounds<Pixels>,
        corners: Corners<Pixels>,
        color: Hsla,
        visible: Bounds<Pixels>,
        scale: f32,
    ) -> PaintQuad {
        let outset = px(self.outset);
        // Boxes are snapped to device pixels and clips are not, so a box at the edge of its
        // clip can lie a fraction of a pixel outside it.
        let rounding = px(0.5 / scale);
        let pull = |room: Pixels| {
            if room < -rounding {
                Pixels::ZERO
            } else {
                (outset - room).clamp(Pixels::ZERO, outset)
            }
        };
        let pulled = Edges {
            top: pull(bounds.top() - visible.top()),
            right: pull(visible.right() - bounds.right()),
            bottom: pull(visible.bottom() - bounds.bottom()),
            left: pull(bounds.left() - visible.left()),
        };
        let outer = Bounds::from_corners(
            gpui::point(
                bounds.left() - outset + pulled.left,
                bounds.top() - outset + pulled.top,
            ),
            gpui::point(
                bounds.right() + outset - pulled.right,
                bounds.bottom() + outset - pulled.bottom,
            ),
        );
        // At the clip's edge the ring's outline is the box's own, so its corner is too.
        let corner = |radius: Pixels, first: Pixels, second: Pixels| {
            radius + px(self.radius) * (1.0 - first.max(second) / outset)
        };
        let corners = Corners {
            top_left: corner(corners.top_left, pulled.top, pulled.left),
            top_right: corner(corners.top_right, pulled.top, pulled.right),
            bottom_right: corner(corners.bottom_right, pulled.bottom, pulled.right),
            bottom_left: corner(corners.bottom_left, pulled.bottom, pulled.left),
        };
        let mut clear = color;
        clear.a = 0.0;
        quad(
            outer,
            // A pill-shaped field would otherwise ask for more than half the ring's height;
            // `Window::paint_quad` hands radii to the shader unclamped.
            corners.clamp_radii_for_quad_size(outer.size),
            clear,
            Edges::all(px(self.outset + self.inset)),
            color,
            BorderStyle::default(),
        )
    }
}

/// The node whose focus a ring shows this frame: the focus target of a key window while the
/// focus is visible on it, unless it declares a focus style of its own, which then is its
/// indicator. It is never behind an open sheet, which takes the focus from the page.
pub(super) fn ring_target(tree: &Tree, focus: &Focus) -> Option<NodeId> {
    let id = focus.target.filter(|&id| focus.shows_ring_on(id))?;
    props(tree.get(id)?)?.focus_style.is_empty().then_some(id)
}

/// The box the ring surrounds while `target` (`ring_target`) shows it, and the ring's shape.
/// `None` for a node that has none: a text area, as a text view has none, a Slider and a
/// Stepper, which ring their own parts, and a node with no `focus_ring` at one of the places
/// a control can declare it: on itself; on its first child, for a row that is ringed at its
/// mark only, unless that child takes the focus itself and so is a control of its own; or, when
/// it is a member of a focus group, on the group or on the group's parent,
/// for a control that is ringed as a whole. At most five nodes are read.
pub(super) fn ring_box(nodes: &Nodes, tree: &Tree, target: NodeId) -> Option<(Slot, Ring)> {
    let node = tree.get(target)?;
    if let NodeKind::Element(Kind::TextInput(input)) = node.kind() {
        // Only an editable field reaches this after a click; Tab also reaches others.
        let single_line = input.multiline.is_none() && crate::retained::focus::is_text_field(node);
        return single_line
            .then(|| field_box(nodes, target))
            .flatten()
            .map(|slot| (slot, Ring::FIELD));
    }
    if native_leaf(node).is_some() {
        return None;
    }
    let ringed = own_place(node).or_else(|| whole_place(focus_group(node)?))?;
    Some((nodes.slot(ringed.id())?, Ring::CONTROL))
}

/// Whether `node` is a day of a calendar: a member of a focus group with the role of a grid
/// that is ringed as a whole. `DateCalendar` is one, which is ringed after a click too
/// (`Focus::shown_after_click`). At most four nodes are read.
pub(in crate::retained) fn is_calendar_day(node: NodeRef<'_>) -> bool {
    focus_group(node).is_some_and(|group| {
        props(group)
            .and_then(|props| props.accessibility.as_deref())
            .is_some_and(|declared| declared.role == Some(AccessibilityRole::Grid))
            && whole_place(group).is_some()
            && own_place(node).is_none()
    })
}

/// The focus group that `node` is a member of.
fn focus_group(node: NodeRef<'_>) -> Option<NodeRef<'_>> {
    node.parent()
        .filter(|parent| props(*parent).is_some_and(|props| props.focus_group.is_some()))
}

/// Where `node` declares a ring of its own: on itself or on its mark.
fn own_place(node: NodeRef<'_>) -> Option<NodeRef<'_>> {
    let mark = || {
        node.children()
            .next()
            .filter(|child| props(*child).is_some_and(|props| !props.focusable.takes_focus()))
    };
    declaring(node).or_else(|| declaring(mark()?))
}

/// Where `group` declares one ring for all its members: on itself or on its parent.
fn whole_place(group: NodeRef<'_>) -> Option<NodeRef<'_>> {
    declaring(group).or_else(|| declaring(group.parent()?))
}

/// `node`, if it declares `focus_ring`.
fn declaring(node: NodeRef<'_>) -> Option<NodeRef<'_>> {
    props(node)
        .is_some_and(dekto_core::Props::focus_ring)
        .then_some(node)
}

/// The box of the single-line text field `input` (TI-1): the field's own when it paints a
/// border (any side wider than zero in a visible colour) or a fill; otherwise its parent's when
/// that paints a border, the bezel a `SearchField` or a `ComboBox` draws around a borderless
/// input and its glyphs or chevron; otherwise its own again.
fn field_box(nodes: &Nodes, input: NodeId) -> Option<Slot> {
    // A live focus target can lack derived state: the outline headless fixture's row
    // input has none when it paints. Nothing paints such a node, so there is no box.
    let slot = nodes.slot(input)?;
    let field = nodes.get(slot);
    let paints_border = |decoration: &Decoration| {
        strokes(decoration)
            && decoration
                .border_color
                .is_some_and(|color| !color.is_transparent())
    };
    let paints_fill = |decoration: &Decoration| {
        decoration
            .background
            .is_some_and(|color| !color.is_transparent())
    };
    if paints_border(&field.decoration) || paints_fill(&field.decoration) {
        return Some(slot);
    }
    Some(
        field
            .parent
            .filter(|&parent| paints_border(&nodes.get(parent).decoration))
            .unwrap_or(slot),
    )
}

/// Defers the focus ring around a box painted at `bounds` with `decoration`, to pop after the
/// box's content and border, in the platform's keyboard focus colour. Out of line, as only
/// the one ringed box per frame reaches it.
#[cold]
#[inline(never)]
pub(super) fn record_focus_ring(
    traversal: &Traversal<'_>,
    scratch: &mut Scratch,
    stack: &mut Vec<Visit>,
    decoration: &Decoration,
    bounds: Bounds<Pixels>,
    opacity: f32,
    clip: Option<ClipId>,
) {
    let ring = traversal.ring_shape.around(
        bounds,
        radii(decoration, bounds),
        traversal.selection_colors.stepper.ring.opacity(opacity),
        scratch.visible(clip, traversal.hits.viewport()),
        traversal.scale,
    );
    stack.push(scratch.defer(ClippedQuad { quad: ring, clip }));
}
