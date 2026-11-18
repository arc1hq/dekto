//! Native arrow tracking, deadlines and chrome. No borrowed tree state survives an input.
use super::{Renderer, chevron::Stroke, focus::LastInput};
use crate::selection_colors::StepperColors;
use gpui::{
    BorderStyle, Bounds, ContentMask, Corners, Edges, Hsla, PaintQuad, Path, PathVertex, Pixels,
    Point, Size, point, px, quad, size,
};
use std::f32::consts::FRAC_1_SQRT_2;
use std::sync::LazyLock;
use std::time::{Duration, Instant};
use tansy_core::{
    Batch, DateSegment, Event, EventKind, Kind, Modifiers, NodeId, NodeKind, Op, Patch,
    StepperAdjustError, StepperDirection, StepperProps, Tree, ValueChange,
};

/// Session identity, independent of both tree and numeric revisions.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Generation(u64);

#[derive(Clone, Copy)]
enum Phase {
    Initial,
    Repeating,
    Stopped,
}

/// One pointer-owned session; stopped endpoints retain only visual feedback.
pub(super) struct Hold {
    node: NodeId,
    generation: Generation,
    focus_target: Option<NodeId>,
    direction: StepperDirection,
    /// A date leaf's segment selected at press-down; every repeat steps it.
    segment: Option<DateSegment>,
    phase: Phase,
    deadline: Option<Instant>,
    inside: bool,
}

/// What `Renderer::press_stepper` did with a primary press.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum StepperPress {
    /// No Stepper is under the press: ordinary press handling runs.
    None,
    /// The Stepper took the press whole: no ancestor activates on its release.
    Consumed,
    /// A date field's text took focus and selected a segment; the press still marks
    /// and activates the pressable ancestors under it (B1).
    DateText,
}

fn declaration(tree: &Tree, id: NodeId) -> Option<&StepperProps> {
    match tree.get(id)?.kind() {
        NodeKind::Element(Kind::Stepper(props)) => Some(props),
        _ => None,
    }
}

impl Renderer {
    /// Clipped arrow bounds and device-rounded divider; the divider belongs to Down.
    /// A date Stepper's arrows are its arrow face only, the rectangle paint draws them
    /// in, and a date field without arrows has none.
    pub(crate) fn stepper_geometry(
        &self,
        tree: &Tree,
        id: NodeId,
    ) -> Option<(Bounds<Pixels>, Pixels)> {
        let props = declaration(tree, id)?;
        let mut bounds = self.painted_bounds(id)?;
        if props.date.is_some() {
            bounds = self.date_fields.arrow_bounds(id, bounds)?;
        }
        let scale = self.scale?;
        let mut ancestor = tree.get(id)?.parent();
        while let Some(node) = ancestor {
            let slot = self.nodes.slot(node.id())?;
            if self.nodes.get(slot).clips || node.parent().is_none() {
                let ancestor_bounds = self.painted_bounds(node.id())?;
                let clip = super::paint::padding_box(
                    ancestor_bounds,
                    self.layout.border(self.nodes.get(slot).layout),
                    scale,
                );
                bounds = bounds.intersect(&clip);
            }
            ancestor = node.parent();
        }
        if bounds.size.width <= Pixels::ZERO || bounds.size.height <= Pixels::ZERO {
            return None;
        }
        let midpoint = bounds.origin.y + bounds.size.height / 2.0;
        Some((bounds, px((f32::from(midpoint) * scale).round() / scale)))
    }

    fn stepper_half(
        &mut self,
        tree: &Tree,
        id: NodeId,
        position: Point<Pixels>,
    ) -> Option<StepperDirection> {
        if self.hits.hover_target(position) != Some(id) {
            return None;
        }
        let (bounds, divider) = self.stepper_geometry(tree, id)?;
        if bounds.size.width <= Pixels::ZERO
            || bounds.size.height <= Pixels::ZERO
            || !bounds.contains(&position)
        {
            return None;
        }
        Some(if position.y < divider {
            StepperDirection::Increment
        } else {
            StepperDirection::Decrement
        })
    }

    /// The held half for native paint, including a stopped endpoint until release.
    pub(crate) fn stepper_pressed_half(&self, id: NodeId) -> Option<StepperDirection> {
        self.stepper_hold
            .as_ref()
            .filter(|hold| hold.node == id && hold.inside)
            .map(|hold| hold.direction)
    }

    /// Hover half from the current pointer and last painted geometry, without tracking.
    // Unused by paint: the ST-0 captures show no hover look on an NSStepper arrow.
    #[allow(dead_code)]
    pub(crate) fn stepper_hovered_half(&self, tree: &Tree, id: NodeId) -> Option<StepperDirection> {
        if !self.interaction.hovered.contains(id) || declaration(tree, id)?.disabled {
            return None;
        }
        let position = self.interaction.pointer?;
        let (bounds, divider) = self.stepper_geometry(tree, id)?;
        bounds
            .contains(&position)
            .then_some(if position.y < divider {
                StepperDirection::Increment
            } else {
                StepperDirection::Decrement
            })
    }

    /// The held Stepper and the half paint shows pressed, if any.
    pub(super) fn stepper_pressed(&self) -> Option<(NodeId, StepperDirection)> {
        let id = self.stepper_hold.as_ref()?.node;
        self.stepper_pressed_half(id)
            .map(|direction| (id, direction))
    }

    /// Ends the owned hold; returns whether pressed feedback was removed.
    pub(crate) fn stop_stepper(&mut self, tree: &Tree) -> bool {
        if self.stepper_hold.take().is_none() {
            return false;
        }
        self.focus.pointer_press = None;
        let mut pending = super::Pending::default();
        let mut effect = super::interaction::Effect::default();
        self.set_pressed(tree, self.focus.space, &mut pending, &mut effect);
        self.settle(tree, &pending, &mut effect);
        true
    }

    /// Takes a Stepper press before ancestor activation or list gestures begin. An
    /// arrow press, and any press on a numeric, disabled or unreachable Stepper, is
    /// consumed whole. A press on an enabled date field's text selects its segment and
    /// leaves ancestor press activation to run (`StepperPress::DateText`), as
    /// `NSDatePicker` passes the click on: a `calendarOverlay` anchor opens on it. A
    /// press in the gap between its bezel and arrows focuses the field and is consumed.
    pub(crate) fn press_stepper(
        &mut self,
        tree: &mut Tree,
        position: Point<Pixels>,
        now: Instant,
    ) -> StepperPress {
        let Some(id) = self
            .hits
            .hover_target(position)
            .filter(|id| declaration(tree, *id).is_some())
        else {
            return StepperPress::None;
        };
        if self
            .stepper_hold
            .as_ref()
            .is_some_and(|hold| hold.node == id)
        {
            return StepperPress::Consumed;
        }
        self.cancel_press(tree);
        self.focus.last_input = LastInput::Pointer;
        self.interaction.pointer = Some(position);
        if !self.shown(tree, id)
            || !self.in_focus_scope(tree, id)
            || self.focus.inactive
            || declaration(tree, id).is_none_or(|props| props.disabled)
        {
            self.pointer_consumed = true;
            return StepperPress::Consumed;
        }
        self.pointer_focus(tree, Some(id));
        let date = declaration(tree, id).is_some_and(|props| props.date.is_some());
        let Some(direction) = self.stepper_half(tree, id, position) else {
            if date {
                // The gap between the bezel and the arrows takes focus and does
                // nothing else (C3-5): no segment, no ancestor press, no overlay.
                if self
                    .painted_bounds(id)
                    .is_some_and(|bounds| self.date_fields.in_arrow_gap(id, bounds, position))
                {
                    self.pointer_consumed = true;
                    return StepperPress::Consumed;
                }
                self.press_date_segment(tree, id, position);
                // Not consumed: its release completes the ancestor's press.
                return StepperPress::DateText;
            }
            self.pointer_consumed = true;
            return StepperPress::Consumed;
        };
        self.pointer_consumed = true;
        // The arrows step the selected segment: the first one when the press focused
        // the field, since a blurred leaf keeps no cursor.
        let segment = date.then(|| {
            self.settle_date_cursor(tree);
            self.date_fields.selected(id)
        });
        let autorepeat = declaration(tree, id).is_some_and(|props| props.autorepeat);
        self.stepper_generation.0 = self.stepper_generation.0.wrapping_add(1);
        let Some(adjust) = self.adjust_stepper_segment(tree, id, direction, segment) else {
            return StepperPress::Consumed;
        };
        let repeatable = adjust.repeatable();
        self.focus.pointer_press = Some(id);
        let mut pending = super::Pending::default();
        let mut effect = super::interaction::Effect::default();
        self.set_pressed(tree, Some(id), &mut pending, &mut effect);
        self.settle(tree, &pending, &mut effect);
        self.stepper_hold = Some(Hold {
            node: id,
            generation: self.stepper_generation,
            focus_target: self.focus.target,
            direction,
            segment,
            phase: Phase::Initial,
            deadline: (autorepeat && repeatable).then(|| now + Duration::from_millis(500)),
            inside: true,
        });
        StepperPress::Consumed
    }

    /// Native edit shared by pointer, keys and accessibility. Errors never change value.
    /// A date leaf commits its pending digits, then steps its selected segment (A2).
    pub(crate) fn adjust_stepper(
        &mut self,
        tree: &mut Tree,
        id: NodeId,
        direction: StepperDirection,
    ) -> Option<tansy_core::StepperAdjust> {
        let segment = declaration(tree, id)
            .is_some_and(|props| props.date.is_some())
            .then(|| {
                self.commit_date(tree, id);
                self.date_fields.selected(id)
            });
        self.adjust_stepper_segment(tree, id, direction, segment)
    }

    /// One native step: of `segment` for a date leaf (carry, day clamp, `[min, max]`),
    /// by `step` for a numeric Stepper (`segment` is `None`).
    fn adjust_stepper_segment(
        &mut self,
        tree: &mut Tree,
        id: NodeId,
        direction: StepperDirection,
        segment: Option<DateSegment>,
    ) -> Option<tansy_core::StepperAdjust> {
        if !self.shown(tree, id) || !self.in_focus_scope(tree, id) {
            return None;
        }
        let result = match segment {
            Some(segment) => tree.step_stepper_date(id, segment, direction),
            None => tree.adjust_stepper(id, direction),
        };
        match result {
            Ok(adjust) => {
                if adjust.changed() {
                    self.stepper_value_changed(tree, id);
                }
                Some(adjust)
            }
            Err(error) => {
                self.stepper_refused(id, error);
                None
            }
        }
    }

    /// After a native value change: accessibility refreshes, and a subscribed or
    /// controlled Stepper posts `value_change`.
    pub(super) fn stepper_value_changed(&mut self, tree: &Tree, id: NodeId) {
        self.a11y_values_changed();
        if let Some(props) =
            declaration(tree, id).filter(|props| props.value_change || props.value.is_some())
        {
            let state = &props.state;
            let Ok(change) = ValueChange::new(state.value(), state.revision()) else {
                unreachable!("core validates numeric snapshots");
            };
            self.focus.post(Event {
                node: id,
                kind: EventKind::ValueChange(change),
            });
        }
    }

    /// A refused native edit changes nothing; an exhausted revision is reported.
    pub(super) fn stepper_refused(&mut self, id: NodeId, error: StepperAdjustError) {
        if matches!(error, StepperAdjustError::Revision { .. }) {
            self.stepper_diagnostics
                .push(crate::RenderDiagnostic::StepperRevision { stepper: id });
        }
    }

    /// Focused Up/Down use OS key repeats and never create a native timer.
    pub(crate) fn stepper_key(
        &mut self,
        tree: &mut Tree,
        name: &str,
        modifiers: Modifiers,
    ) -> bool {
        if modifiers.control || modifiers.alt || modifiers.platform || modifiers.function {
            return false;
        }
        let direction = match name {
            "up" => StepperDirection::Increment,
            "down" => StepperDirection::Decrement,
            _ => return false,
        };
        self.focus
            .target
            .and_then(|id| self.adjust_stepper(tree, id, direction))
            .is_some_and(tansy_core::StepperAdjust::changed)
    }

    /// Validates the single live session, including realization and current layer scope.
    pub(crate) fn revalidate_stepper(&mut self, tree: &Tree) -> bool {
        let Some(hold) = &self.stepper_hold else {
            return false;
        };
        let id = hold.node;
        if self.focus.target != hold.focus_target
            || self.focus.inactive
            || !self.shown(tree, id)
            || !self.in_focus_scope(tree, id)
            || declaration(tree, id).is_none_or(|props| props.disabled)
            || self.stepper_geometry(tree, id).is_none()
        {
            return self.stop_stepper(tree);
        }
        let direction = hold.direction;
        let was_inside = hold.inside;
        // A controlled replacement can reach an endpoint even while tracking is paused.
        let stopped = declaration(tree, id).is_some_and(|props| !props.repeatable(direction));
        let inside = self
            .interaction
            .pointer
            .and_then(|position| self.stepper_half(tree, id, position))
            == Some(direction);
        let changed = was_inside != inside;
        if let Some(hold) = &mut self.stepper_hold {
            hold.inside = inside;
            if stopped {
                hold.deadline = None;
                hold.phase = Phase::Stopped;
            }
        }
        changed
    }

    /// Detects even equal configuration patches before core consumes the accepted batch.
    pub(crate) fn stepper_config_patch(&self, batch: &Batch) -> bool {
        let Some(hold) = &self.stepper_hold else {
            return false;
        };
        batch.ops.iter().any(|op| match op {
            Op::Patch { id, props } if *id == hold.node => {
                props.slider.as_ref().is_some_and(|patch| {
                    patch.min != Patch::Keep
                        || patch.max != Patch::Keep
                        || patch.step != Patch::Keep
                }) || props
                    .slider
                    .as_ref()
                    .and_then(|patch| patch.stepper.as_ref())
                    .is_some_and(|patch| {
                        patch.wraps != Patch::Keep || patch.autorepeat != Patch::Keep
                    })
            }
            _ => false,
        })
    }

    /// The sole pending wake, tagged so a cancelled session cannot mutate a new one.
    pub(crate) fn stepper_deadline(&self) -> Option<(Generation, Instant)> {
        let hold = self.stepper_hold.as_ref()?;
        if matches!(hold.phase, Phase::Stopped) {
            return None;
        }
        hold.deadline.map(|deadline| (hold.generation, deadline))
    }

    /// Steps at most once, scheduling from the actual wake; exit pauses the cadence.
    pub(crate) fn expire_stepper(&mut self, now: Instant, tree: &mut Tree) -> bool {
        let feedback_changed = self.revalidate_stepper(tree);
        let Some(hold) = &self.stepper_hold else {
            return feedback_changed;
        };
        if hold.deadline.is_none_or(|deadline| now < deadline) {
            return feedback_changed;
        }
        let (id, direction, segment, inside) =
            (hold.node, hold.direction, hold.segment, hold.inside);
        let adjust = inside
            .then(|| self.adjust_stepper_segment(tree, id, direction, segment))
            .flatten();
        if inside && adjust.is_none() {
            return self.stop_stepper(tree) || feedback_changed;
        }
        let repeatable = !inside || adjust.is_some_and(tansy_core::StepperAdjust::repeatable);
        if let Some(hold) = &mut self.stepper_hold {
            hold.phase = if repeatable {
                Phase::Repeating
            } else {
                Phase::Stopped
            };
            hold.deadline = repeatable.then(|| now + Duration::from_millis(100));
        }
        adjust.is_some_and(tansy_core::StepperAdjust::changed) || feedback_changed
    }
}

/// Corner radius of the control face, in points, measured at 2x from the ST-0 capture.
const CORNER: f32 = 5.0;

/// Horizontal inset of the idle divider line from each side of the face.
const DIVIDER_INSET: f32 = 3.0;

/// Thickness of the idle divider line; at least one device pixel.
const DIVIDER: f32 = 1.0;

/// Offset of a chevron's centre-line apex from its half's centre, towards where it
/// points. This and the three constants below are fitted to the 2x ST-7 focus captures,
/// where the arms leave the apex at 45 degrees and end in round caps.
const CHEVRON_APEX: f32 = 2.25;

/// Horizontal reach of each arm's centre line from the apex.
const CHEVRON_REACH: f32 = 5.0;

/// Vertical drop of each arm's centre line from the apex.
const CHEVRON_DROP: f32 = 5.0;

/// Half the stroke width, measured perpendicular to an arm, and the end caps' radius.
const CHEVRON_RADIUS: f32 = 0.8;

/// A date field's chevron (DP-FIX-7). `NSDatePicker` strokes its arrows' chevrons as
/// `NSComboBox` does, at 45 degrees with round caps and a round join, in the same
/// 7.5 x 4.5 pt box but thinner: its offscreen 2x probe inks 13.05 pt² a chevron at both
/// sizes, where the Stepper shape scaled to 7.5 pt inked 10.2. Holding the 7.5 pt width,
/// this half stroke read 12.75 pt² through GPUI's 4x MSAA with the box centred on the
/// snapped centre (12.67 pt² of exact area; the DP-FIX-7 plateau was swept at that
/// anchor). Placed as `DATE_BOX` lays it, it reads 12.81 at 2x and 13.25 to 13.5 at 1x
/// (CHEV-ALIGN), within 5% of `AppKit`'s 13.05 and 13.03.
const DATE_STROKE: Stroke = Stroke {
    reach: 3.09,
    radius: 0.66,
};

/// `NSDatePicker`'s chevron box, 7.5 x 4.5 pt, laid `DATE_BOX_SHIFT` up and to the left
/// of its half's centre (CHEV-ALIGN). The chevron's apex touches the box edge it points
/// at, its 4.41 pt stroke leaving the 0.09 pt spare on its open side.
const DATE_BOX: Size<f32> = Size {
    width: 7.5,
    height: 4.5,
};

/// How far `DATE_BOX` sits up and to the left of its half's centre. `AppKit`'s boxes do so
/// at both control sizes and at 1x and 2x (offscreen probe): at 2x, where `Chrome::new`
/// snaps the centres to device pixels, the 15 x 9 px box then lies on whole pixels; at
/// 1x it starts on the pixel left of centre and half a pixel above it, which matches
/// `AppKit`'s 1x coverage about ten times better than either whole pixel. The same box
/// position in both halves keeps the pair as far apart as their centres, 20 px at 2x.
const DATE_BOX_SHIFT: f32 = 0.25;

/// A round cap's vertices as weights of the arm's outer normal and its direction: a
/// semicircle from the outer edge round the end to the inner edge, in four triangles.
/// With 45 degree arms two vertices land on the cap's lowest and outermost points, so
/// the path's bounds are the true shape's.
const CAP: [(f32, f32); 5] = [
    (1.0, 0.0),
    (FRAC_1_SQRT_2, FRAC_1_SQRT_2),
    (0.0, 1.0),
    (-FRAC_1_SQRT_2, FRAC_1_SQRT_2),
    (-1.0, 0.0),
];

/// How far the keyboard focus ring reaches outside the frame (ST-7 focus captures).
const FOCUS_RING_OUTSET: f32 = 3.0;

/// How far the ring overlaps the face: the captures tint its outermost device pixel.
const FOCUS_RING_INSET: f32 = 0.5;

/// Arrows that cannot act at the live value and so draw dimmed, as `AppKit` dims them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Unavailable {
    pub(super) increment: bool,
    pub(super) decrement: bool,
}

impl Unavailable {
    /// A non-wrapping Stepper's arrow is unavailable while one step would not change its
    /// live value (core's `repeatable` rule), so a value that reaches a bound by any path
    /// dims that arrow in the next frame. A wrapping Stepper never dims an arrow, and
    /// neither does a date Stepper: `NSDatePicker` draws both arrows alike at min and
    /// max, where a step simply changes nothing (CUA-2 N5).
    pub(super) fn of(props: &StepperProps) -> Self {
        if props.date.is_some() {
            return Self::default();
        }
        let blocked = |direction| !props.wraps && !props.repeatable(direction);
        Self {
            increment: blocked(StepperDirection::Increment),
            decrement: blocked(StepperDirection::Decrement),
        }
    }
}

/// How one Stepper draws this frame.
#[derive(Clone, Copy, Debug)]
pub(super) struct Look {
    pub(super) pressed: Option<StepperDirection>,
    /// Draws both halves in the disabled colours, with no pressed half.
    pub(super) disabled: bool,
    /// Halves drawn in the disabled colours while the control stays enabled.
    pub(super) unavailable: Unavailable,
    /// The native focus ring shows: keyboard-visible focus, no declared focus style.
    pub(super) ring: bool,
    pub(super) colors: StepperColors,
    /// Accumulated opacity of the node and its ancestors.
    pub(super) opacity: f32,
    /// The numeric Stepper's chevrons or a date field's.
    pub(super) chevrons: Chevrons,
    /// The window is inactive: enabled, available chevrons take
    /// `StepperColors::inactive_ink` (C3-3). Disabled and unavailable ink wins.
    pub(super) inactive: bool,
}

impl Look {
    /// A chevron's ink, opacity applied: the disabled ink for a disabled or unavailable
    /// arrow, else the inactive window's grey or the active ink.
    fn chevron_ink(&self, dim: bool) -> Hsla {
        let colors = &self.colors;
        if dim {
            colors.disabled_ink
        } else if self.inactive {
            colors.inactive_ink
        } else {
            colors.ink
        }
        .opacity(self.opacity)
    }
}

/// Which chevrons a Stepper face draws.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Chevrons {
    /// `NSStepper`'s, as measured from the ST-7 captures.
    Numeric,
    /// `NSDatePicker`'s (`DATE_STROKE`), `width` points across: 7.5 at both anchor
    /// sizes (N4), and scaled about each centre at other font sizes.
    Date { width: f32 },
}

/// A chevron path and the ink it fills with.
pub(super) type Inked = (Path<Pixels>, Hsla);

/// The parts of one Stepper in paint order: the face, the fills over it, the chevrons
/// and then the focus ring.
pub(super) struct Chrome {
    /// The whole face, or only the enabled half when exactly one half is dimmed.
    pub(super) face: PaintQuad,
    /// In order: the dimmed half beside a partial `face`, then the pressed half or the
    /// idle divider. The divider is split at the halves' boundary into two colours only
    /// when one half is dimmed; at 1x it lies below the boundary and stays whole.
    pub(super) fills: [Option<PaintQuad>; 3],
    /// Both chevrons as one path when they share an ink, else the Up chevron alone.
    pub(super) chevrons: Inked,
    /// The Down chevron, only when its ink differs from the Up chevron's.
    pub(super) down: Option<Inked>,
    pub(super) ring: Option<PaintQuad>,
}

impl Chrome {
    /// Chrome for a Stepper laid out at `bounds` and visible inside `visible`. The halves
    /// split at the device-rounded midpoint of the visible part, as pointer hits do
    /// (`Renderer::stepper_geometry`). `None` when nothing of it can show.
    pub(super) fn new(
        bounds: Bounds<Pixels>,
        visible: Bounds<Pixels>,
        look: Look,
        scale: f32,
    ) -> Option<Self> {
        let shown = bounds.intersect(&visible);
        if look.opacity <= 0.0 || !has_area(bounds) || !has_area(shown) {
            return None;
        }
        let snap = |value: Pixels| px((f32::from(value) * scale).round() / scale);
        let divider = snap(shown.origin.y + shown.size.height / 2.0);
        let radius = px(CORNER)
            .min(bounds.size.width / 2.0)
            .min(bounds.size.height / 2.0);
        let colors = look.colors;
        let opacity = look.opacity;
        let dim_up = look.disabled || look.unavailable.increment;
        let dim_down = look.disabled || look.unavailable.decrement;
        let top = bounds.origin.y;
        let bottom = bounds.bottom();
        let upper = || {
            (
                Bounds::new(bounds.origin, size(bounds.size.width, divider - top)),
                Corners {
                    top_left: radius,
                    top_right: radius,
                    ..Corners::default()
                },
            )
        };
        let lower = || {
            (
                Bounds::new(
                    point(bounds.origin.x, divider),
                    size(bounds.size.width, bottom - divider),
                ),
                Corners {
                    bottom_left: radius,
                    bottom_right: radius,
                    ..Corners::default()
                },
            )
        };
        let half = |(area, corners): (Bounds<Pixels>, Corners<Pixels>), color: Hsla| {
            fill(area, corners, color.opacity(opacity))
        };
        // Two halves that tile the face rather than a dimmed half over it, so inherited
        // opacity never composites one face colour over the other.
        let (face, dimmed) = match (dim_up, dim_down) {
            (true, false) => (
                half(lower(), colors.face),
                Some(half(upper(), colors.disabled_face)),
            ),
            (false, true) => (
                half(upper(), colors.face),
                Some(half(lower(), colors.disabled_face)),
            ),
            (both, _) => (
                half(
                    (bounds, Corners::all(radius)),
                    if both {
                        colors.disabled_face
                    } else {
                        colors.face
                    },
                ),
                None,
            ),
        };
        let middle = match look.pressed.filter(|_| !look.disabled) {
            Some(StepperDirection::Increment) => [Some(half(upper(), colors.pressed)), None],
            Some(StepperDirection::Decrement) => [Some(half(lower(), colors.pressed)), None],
            None => {
                let line = |dim: bool| {
                    if dim {
                        colors.disabled_divider
                    } else {
                        colors.pressed
                    }
                    .opacity(opacity)
                };
                divider_line(bounds, divider, scale, line(dim_up), line(dim_down))
            }
        };
        let [first, second] = middle;
        let fills = [dimmed, first, second].map(|part| part.filter(|part| has_area(part.bounds)));
        let centre_x = snap(bounds.origin.x + bounds.size.width / 2.0);
        let up = point(centre_x, snap(top + (divider - top) / 2.0));
        let down = point(centre_x, snap(divider + (bottom - divider) / 2.0));
        let (chevrons, down) = chevron_paths(
            up,
            down,
            look.chevron_ink(dim_up),
            look.chevron_ink(dim_down),
            look.chevrons,
        );
        let ring = look
            .ring
            .then(|| focus_ring(bounds, radius, colors.ring.opacity(opacity)));
        Some(Self {
            face,
            fills,
            chevrons,
            down,
            ring,
        })
    }
}

/// Both chevrons as one path in their shared ink, or each in its own path and ink,
/// centred on `up` and `down`.
fn chevron_paths(
    up: Point<Pixels>,
    down: Point<Pixels>,
    up_ink: Hsla,
    down_ink: Hsla,
    chevrons: Chevrons,
) -> (Inked, Option<Inked>) {
    let ([upper_template, lower_template], scale) = match chevrons {
        Chevrons::Numeric => (&*CHEVRONS, 1.0),
        Chevrons::Date { width } => (&*DATE_CHEVRONS, width / DATE_STROKE.size().width),
    };
    let shared = up_ink == down_ink;
    let mut upper = upper_template.path(up, if shared { 2 } else { 1 }, scale);
    if shared {
        lower_template.append(&mut upper, down, scale);
        return ((upper, up_ink), None);
    }
    let lower = lower_template.path(down, 1, scale);
    ((upper, up_ink), Some((lower, down_ink)))
}

/// The keyboard focus ring around a face at `bounds` with corner `radius`: from
/// `FOCUS_RING_OUTSET` outside the frame to `FOCUS_RING_INSET` inside it.
fn focus_ring(bounds: Bounds<Pixels>, radius: Pixels, color: Hsla) -> PaintQuad {
    let mut clear = color;
    clear.a = 0.0;
    quad(
        bounds.dilate(px(FOCUS_RING_OUTSET)),
        Corners::all(radius + px(FOCUS_RING_OUTSET)),
        clear,
        Edges::all(px(FOCUS_RING_OUTSET + FOCUS_RING_INSET)),
        color,
        BorderStyle::default(),
    )
}

/// The idle divider line of a face at `bounds` whose halves split at `divider`: the part
/// above the split in `up` and the part below in `down`, as one quad when they agree.
/// Nothing when the face is too narrow for a line.
fn divider_line(
    bounds: Bounds<Pixels>,
    divider: Pixels,
    scale: f32,
    up: Hsla,
    down: Hsla,
) -> [Option<PaintQuad>; 2] {
    let thickness = (DIVIDER * scale).round().max(1.0);
    let line_top = px((f32::from(divider) * scale - (thickness / 2.0).floor()) / scale);
    let line_bottom = line_top + px(thickness / scale);
    let left = bounds.origin.x + px(DIVIDER_INSET);
    let width = bounds.size.width - px(2.0 * DIVIDER_INSET);
    if width <= Pixels::ZERO {
        return [None, None];
    }
    let band = |from: Pixels, to: Pixels, color: Hsla| {
        Some(fill(
            Bounds::new(point(left, from), size(width, to - from)),
            Corners::default(),
            color,
        ))
    };
    if up == down {
        return [band(line_top, line_bottom, up), None];
    }
    let split = divider.max(line_top).min(line_bottom);
    [band(line_top, split, up), band(split, line_bottom, down)]
}

fn has_area(bounds: Bounds<Pixels>) -> bool {
    bounds.size.width > Pixels::ZERO && bounds.size.height > Pixels::ZERO
}

fn fill(bounds: Bounds<Pixels>, corners: Corners<Pixels>, color: Hsla) -> PaintQuad {
    let mut clear = color;
    clear.a = 0.0;
    quad(
        bounds,
        corners,
        color,
        Edges::default(),
        clear,
        BorderStyle::default(),
    )
}

/// Immutable offsets in the original triangle order. Snapping happens to the centres
/// before this point, so the same templates serve every device scale.
static CHEVRONS: LazyLock<[ChevronTemplate; 2]> =
    LazyLock::new(|| [-1.0, 1.0].map(ChevronTemplate::numeric));

/// A date field's Up and Down chevrons, offsets from their halves' centres.
static DATE_CHEVRONS: LazyLock<[ChevronTemplate; 2]> =
    LazyLock::new(|| [-1.0, 1.0].map(ChevronTemplate::date));

struct ChevronTemplate {
    vertices: Vec<Point<Pixels>>,
    minimum: Point<Pixels>,
    maximum: Point<Pixels>,
}

impl ChevronTemplate {
    /// The numeric Stepper's chevron: arms that meet in a mitre, with round caps.
    fn numeric(pointing: f32) -> Self {
        let length = CHEVRON_REACH.hypot(CHEVRON_DROP);
        let mitre = CHEVRON_RADIUS * length / CHEVRON_REACH;
        let apex = pointing * CHEVRON_APEX;
        let outer_tip = point(px(0.0), px(pointing * (CHEVRON_APEX + mitre)));
        let inner_tip = point(px(0.0), px(apex - pointing * mitre));
        let mut vertices = Vec::with_capacity(36);
        for side in [-1.0, 1.0] {
            let end = (side * CHEVRON_REACH, apex - pointing * CHEVRON_DROP);
            let along = (end.0 / length, -pointing * CHEVRON_DROP / length);
            let normal = (
                side * CHEVRON_DROP / length,
                pointing * CHEVRON_REACH / length,
            );
            let offset = |(normal_weight, along_weight): (f32, f32)| {
                point(
                    px(end.0
                        + CHEVRON_RADIUS * (normal_weight * normal.0 + along_weight * along.0)),
                    px(end.1
                        + CHEVRON_RADIUS * (normal_weight * normal.1 + along_weight * along.1)),
                )
            };
            let end_outer = offset((1.0, 0.0));
            let end_inner = offset((-1.0, 0.0));
            vertices.extend([
                outer_tip, end_outer, end_inner, outer_tip, end_inner, inner_tip,
            ]);
            let centre_of_cap = point(px(end.0), px(end.1));
            for (from, to) in CAP.iter().zip(CAP.iter().skip(1)) {
                vertices.extend([centre_of_cap, offset(*from), offset(*to)]);
            }
        }
        Self::from_vertices(vertices)
    }

    /// The date chevron in `DATE_BOX`, its apex on the box edge it points at.
    fn date(pointing: f32) -> Self {
        let size = DATE_STROKE.size();
        debug_assert!((size.width - DATE_BOX.width).abs() < 1e-5);
        let left = -DATE_BOX.width / 2.0 - DATE_BOX_SHIFT;
        let box_top = -DATE_BOX.height / 2.0 - DATE_BOX_SHIFT;
        let top = if pointing < 0.0 {
            box_top
        } else {
            box_top + DATE_BOX.height - size.height
        };
        Self::from_vertices(
            super::chevron::chevron(DATE_STROKE, pointing)
                .into_iter()
                .map(|vertex| point(px(left + vertex.x), px(top + vertex.y)))
                .collect(),
        )
    }

    /// The template of `vertices`, whose extent is its bounds.
    fn from_vertices(vertices: Vec<Point<Pixels>>) -> Self {
        debug_assert!(!vertices.is_empty() && vertices.len().is_multiple_of(3));
        let mut minimum = point(px(f32::MAX), px(f32::MAX));
        let mut maximum = point(px(f32::MIN), px(f32::MIN));
        for vertex in &vertices {
            minimum.x = minimum.x.min(vertex.x);
            minimum.y = minimum.y.min(vertex.y);
            maximum.x = maximum.x.max(vertex.x);
            maximum.y = maximum.y.max(vertex.y);
        }
        Self {
            vertices,
            minimum,
            maximum,
        }
    }

    /// The chevron at `centre`, `scale` times the template's size (1 keeps every
    /// vertex exact), with room for `count` chevrons.
    fn path(&self, centre: Point<Pixels>, count: usize, scale: f32) -> Path<Pixels> {
        let mut path = Path::new(centre);
        path.vertices = Vec::with_capacity(self.vertices.len() * count);
        path.bounds = self.bounds(centre, scale);
        self.append_vertices(&mut path, centre, scale);
        path
    }

    fn bounds(&self, centre: Point<Pixels>, scale: f32) -> Bounds<Pixels> {
        let minimum = centre + self.minimum * scale;
        let maximum = centre + self.maximum * scale;
        Bounds::new(minimum, size(maximum.x - minimum.x, maximum.y - minimum.y))
    }

    fn append(&self, path: &mut Path<Pixels>, centre: Point<Pixels>, scale: f32) {
        path.bounds = path.bounds.union(&self.bounds(centre, scale));
        self.append_vertices(path, centre, scale);
    }

    fn append_vertices(&self, path: &mut Path<Pixels>, centre: Point<Pixels>, scale: f32) {
        path.vertices
            .extend(self.vertices.iter().map(|offset| PathVertex {
                xy_position: centre + *offset * scale,
                st_position: point(0.0, 1.0),
                content_mask: ContentMask::default(),
            }));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cached_chevrons_preserve_vertices_and_scaled_coverage() {
        let ink = gpui::black();
        let dim = ink.opacity(0.4);
        for scale in [1.0, 2.0] {
            for (up, down) in [
                (point(px(13.0), px(19.0)), point(px(13.0), px(32.0))),
                (point(px(-7.5), px(3.5)), point(px(-7.5), px(16.5))),
                (point(px(1001.0), px(999.5)), point(px(1001.0), px(1012.5))),
            ] {
                for down_ink in [ink, dim] {
                    let (actual, actual_down) =
                        chevron_paths(up, down, ink, down_ink, Chevrons::Numeric);
                    let mut expected = Path::new(chevron_tip(up, -1.0));
                    chevron(&mut expected, up, -1.0);
                    if ink == down_ink {
                        chevron(&mut expected, down, 1.0);
                        assert!(actual_down.is_none());
                    } else {
                        let mut expected_down = Path::new(chevron_tip(down, 1.0));
                        chevron(&mut expected_down, down, 1.0);
                        let Some((actual_down, color)) = actual_down else {
                            unreachable!("different inks split the paths");
                        };
                        assert_eq!(color, down_ink);
                        assert_path(&actual_down, &expected_down, scale);
                    }
                    assert_eq!(actual.1, ink);
                    assert_path(&actual.0, &expected, scale);
                }
            }
        }
    }

    /// Metal's standard sample positions in a device pixel of a 4x multisampled target,
    /// where GPUI rasterises paths.
    const SAMPLES: [(f32, f32); 4] = [
        (0.375, 0.125),
        (0.875, 0.375),
        (0.125, 0.625),
        (0.625, 0.875),
    ];

    /// `path`'s ink in square points as GPUI's 4x MSAA raster leaves it at `scale` device
    /// pixels a point, and as the capture scripts integrate it: each sample inside any
    /// triangle, edges included, covers a quarter of its pixel. The CUA-5 captures read
    /// this exactly for the numeric Stepper (26.875) and within one sample for the old
    /// date chevrons (10.125 against 10.1875).
    fn msaa_coverage(path: &Path<Pixels>, scale: f32) -> f32 {
        let device = |vertex: &PathVertex<Pixels>| {
            point(
                f32::from(vertex.xy_position.x) * scale,
                f32::from(vertex.xy_position.y) * scale,
            )
        };
        let (triangles, rest) = path.vertices.as_chunks::<3>();
        assert!(rest.is_empty());
        let triangles: Vec<[Point<f32>; 3]> = triangles
            .iter()
            .map(|triangle| triangle.each_ref().map(device))
            .collect();
        let cross = |a: Point<f32>, b: Point<f32>, at: Point<f32>| {
            (b.x - a.x) * (at.y - a.y) - (b.y - a.y) * (at.x - a.x)
        };
        let covers = |at: Point<f32>| {
            triangles.iter().any(|[a, b, c]| {
                let signs = [cross(*a, *b, at), cross(*b, *c, at), cross(*c, *a, at)];
                signs.iter().all(|sign| *sign >= 0.0) || signs.iter().all(|sign| *sign <= 0.0)
            })
        };
        let bounds = path.bounds;
        let left = (f32::from(bounds.origin.x) * scale).floor() - 1.0;
        let right = (f32::from(bounds.right()) * scale).ceil() + 1.0;
        let top = (f32::from(bounds.origin.y) * scale).floor() - 1.0;
        let bottom = (f32::from(bounds.bottom()) * scale).ceil() + 1.0;
        let mut covered = 0.0;
        let mut row = top;
        while row < bottom {
            let mut column = left;
            while column < right {
                for (x, y) in SAMPLES {
                    if covers(point(column + x, row + y)) {
                        covered += 0.25;
                    }
                }
                column += 1.0;
            }
            row += 1.0;
        }
        covered / (scale * scale)
    }

    /// Each chevron on its own path: different inks split them.
    fn split_paths(
        up: Point<Pixels>,
        down: Point<Pixels>,
        chevrons: Chevrons,
    ) -> [Path<Pixels>; 2] {
        let ink = gpui::black();
        let (upper, lower) = chevron_paths(up, down, ink, ink.opacity(0.4), chevrons);
        let Some((lower, _)) = lower else {
            unreachable!("different inks split the paths");
        };
        [upper.0, lower]
    }

    #[test]
    fn date_chevrons_carry_nsdatepickers_ink_through_gpuis_msaa() {
        // DP-FIX-7: `NSDatePicker`'s chevrons ink 13.05 pt² each at 2x, offscreen at
        // both sizes and on screen (CUA-5: 13.03 to 13.10). The Stepper shape scaled to
        // 7.5 pt read 10.19 here, 10.12 on screen. Centres land on device pixels, as
        // `Chrome::new` snaps them; both anchor sizes draw 7.5 pt chevrons.
        for (up, down) in [
            (point(px(13.0), px(19.0)), point(px(13.0), px(32.0))),
            (point(px(200.5), px(23.5)), point(px(200.5), px(33.5))),
            (point(px(-7.5), px(3.0)), point(px(-7.5), px(14.5))),
        ] {
            for path in split_paths(up, down, Chevrons::Date { width: 7.5 }) {
                let ink = msaa_coverage(&path, 2.0);
                assert!(
                    (ink / 13.05 - 1.0).abs() <= 0.05,
                    "{ink} pt² at {:?}",
                    path.bounds
                );
            }
        }
        // At 1x `NSDatePicker` inks 13.0 to 13.03 pt² (CHEV-ALIGN offscreen probe).
        for (up, down) in [
            (point(px(13.0), px(19.0)), point(px(13.0), px(32.0))),
            (point(px(-8.0), px(3.0)), point(px(-8.0), px(14.0))),
        ] {
            for path in split_paths(up, down, Chevrons::Date { width: 7.5 }) {
                let ink = msaa_coverage(&path, 1.0);
                assert!(
                    (ink / 13.03 - 1.0).abs() <= 0.05,
                    "{ink} pt² at {:?}",
                    path.bounds
                );
            }
        }
    }

    #[test]
    fn date_chevron_boxes_lie_on_device_pixels_as_nsdatepickers_do() {
        // CHEV-ALIGN: `AppKit`'s 7.5 x 4.5 pt boxes start 0.25 pt up and to the left of
        // each half's centre at both sizes, 1x and 2x: whole device pixels at 2x, the
        // pixel left of centre and half a pixel up at 1x. `Chrome::new` snaps the centres
        // to device pixels; the box is the Up chevron's bounds down from its top and the
        // Down chevron's up from its bottom.
        let boxes = |up: Point<Pixels>, down: Point<Pixels>| {
            let [upper, lower] = split_paths(up, down, Chevrons::Date { width: 7.5 });
            [
                point(upper.bounds.origin.x, upper.bounds.top()),
                point(lower.bounds.origin.x, lower.bounds.bottom() - px(4.5)),
            ]
        };
        for (scale, fraction_y) in [(2.0_f32, 0.0_f32), (1.0, 0.5)] {
            for (up, down) in [
                (point(px(97.0), px(18.0)), point(px(97.0), px(28.0))),
                (point(px(-7.5), px(-3.0)), point(px(-7.5), px(8.5))),
                (point(px(200.5), px(23.5)), point(px(200.5), px(33.5))),
            ] {
                // Snap as `Chrome::new` does.
                let snap = |at: Point<Pixels>| {
                    at.map(|value| px((f32::from(value) * scale).round() / scale))
                };
                let (up, down) = (snap(up), snap(down));
                for (origin, centre) in boxes(up, down).into_iter().zip([up, down]) {
                    let device = origin.map(|value| f32::from(value) * scale);
                    assert!((device.x - device.x.round()).abs() < 1e-3, "{origin:?}");
                    let fraction = device.y - device.y.floor();
                    assert!(
                        (fraction - fraction_y).abs() < 1e-3,
                        "{origin:?} at {scale}"
                    );
                    let shift = centre - origin;
                    assert!((f32::from(shift.x) - 4.0).abs() < 1e-4, "{shift:?}");
                    assert!((f32::from(shift.y) - 2.5).abs() < 1e-4, "{shift:?}");
                }
                // Both boxes sit alike in their halves, so the pair is as far apart as the
                // half centres (AppKit's regular field: 20 px top to top at 2x, where the
                // old centring gave 19).
                let [upper, lower] = boxes(up, down);
                assert!((f32::from(lower.y - upper.y) - f32::from(down.y - up.y)).abs() < 1e-4);
            }
        }
    }

    #[test]
    fn numeric_chevrons_keep_their_ink_within_nsteppers() {
        // `NSStepper`'s chevrons ink 25.6 to 25.7 pt² at 2x (CUA-5 captures and the
        // DP-FIX-7 offscreen probe); the numeric Stepper's read 26.875, 5% more, inside
        // the 6% bar, so its shape stays as ST-7 fitted it.
        for path in split_paths(
            point(px(25.0), px(16.0)),
            point(px(25.0), px(29.0)),
            Chevrons::Numeric,
        ) {
            let ink = msaa_coverage(&path, 2.0);
            assert!((ink - 26.875).abs() < 1e-3, "{ink}");
            assert!((ink / 25.65 - 1.0).abs() <= 0.06, "{ink}");
        }
    }

    #[test]
    fn date_chevrons_fill_the_7_5_by_4_5_box_with_a_1_32_point_stroke() {
        let centre = point(px(40.0), px(12.0));
        let [up, down] = &*DATE_CHEVRONS;
        for (template, pointing) in [(up, -1.0), (down, 1.0)] {
            let bounds = template.bounds(centre, 1.0);
            // As wide as before and the arrow column expects; reach plus two half
            // strokes tall, within a device pixel of 4.5 pt at 2x.
            assert!(
                (f32::from(bounds.size.width) - 7.5).abs() < 1e-5,
                "{bounds:?}"
            );
            assert!(
                (f32::from(bounds.size.height) - 4.41).abs() < 1e-5,
                "{bounds:?}"
            );
            // `DATE_BOX` sits 0.25 pt up and to the left of the centre, and the apex
            // touches its edge: the Up chevron's top, the Down chevron's bottom.
            assert!(
                (f32::from(bounds.origin.x) - 36.0).abs() < 1e-5,
                "{bounds:?}"
            );
            let apex_edge = if pointing < 0.0 {
                f32::from(bounds.top()) - 9.5
            } else {
                f32::from(bounds.bottom()) - 14.0
            };
            assert!(apex_edge.abs() < 1e-5, "{bounds:?}");
            // The first triangle is the arm's (inner apex, inner end, outer end): its
            // inner and outer edges are 1.32 pt apart at 45 degrees.
            let (Some(inner_apex), Some(inner_end), Some(outer_end)) = (
                template.vertices.first(),
                template.vertices.get(1),
                template.vertices.get(2),
            ) else {
                unreachable!("a chevron has triangles");
            };
            let edge = *inner_end - *inner_apex;
            let to_outer = *outer_end - *inner_apex;
            let length = f32::from(edge.x).hypot(f32::from(edge.y));
            let across = (f32::from(edge.x) * f32::from(to_outer.y)
                - f32::from(edge.y) * f32::from(to_outer.x))
            .abs()
                / length;
            assert!((across - 1.32).abs() < 1e-4, "{across}");
            assert!((f32::from(edge.x).abs() - f32::from(edge.y).abs()).abs() < 1e-4);
        }
        // Another font size scales the shape about each centre to its width.
        let [path, _] = split_paths(centre, centre, Chevrons::Date { width: 9.0 });
        assert!((f32::from(path.bounds.size.width) - 9.0).abs() < 1e-4);
        assert!((f32::from(path.bounds.size.height) - 4.41 * 1.2).abs() < 1e-4);
    }

    fn assert_path(actual: &Path<Pixels>, expected: &Path<Pixels>, scale: f32) {
        assert_eq!(actual.bounds, expected.bounds);
        assert_eq!(actual.vertices.len(), expected.vertices.len());
        assert_eq!(actual.vertices.capacity(), actual.vertices.len());
        for (actual, expected) in actual
            .scale(scale)
            .vertices
            .iter()
            .zip(expected.scale(scale).vertices.iter())
        {
            assert_eq!(actual.xy_position, expected.xy_position);
            assert_eq!(actual.st_position, expected.st_position);
            assert_eq!(actual.content_mask, expected.content_mask);
        }
    }
    /// The outer point of a chevron's mitre: where both arms' outer edges meet on the centre
    /// line. `pointing` is -1 for an Up chevron and 1 for a Down one.
    fn chevron_tip(centre: Point<Pixels>, pointing: f32) -> Point<Pixels> {
        let mitre = CHEVRON_RADIUS * CHEVRON_REACH.hypot(CHEVRON_DROP) / CHEVRON_REACH;
        point(centre.x, centre.y + px(pointing * (CHEVRON_APEX + mitre)))
    }

    /// Appends one chevron centred on `centre` that points up (`pointing` -1) or down (1):
    /// two arms of constant width that meet in a mitre on the centre line, each ending in a
    /// round cap. Twelve triangles that never overlap, so a translucent ink stays even.
    fn chevron(path: &mut Path<Pixels>, centre: Point<Pixels>, pointing: f32) {
        let length = CHEVRON_REACH.hypot(CHEVRON_DROP);
        let mitre = CHEVRON_RADIUS * length / CHEVRON_REACH;
        let at = |x: f32, y: f32| point(centre.x + px(x), centre.y + px(y));
        let apex = pointing * CHEVRON_APEX;
        let outer_tip = chevron_tip(centre, pointing);
        let inner_tip = at(0.0, apex - pointing * mitre);
        let solid = (point(0.0, 1.0), point(0.0, 1.0), point(0.0, 1.0));
        for side in [-1.0, 1.0] {
            let end = (side * CHEVRON_REACH, apex - pointing * CHEVRON_DROP);
            // Unit direction from the apex to the end, and the normal on the pointing side.
            let along = (end.0 / length, -pointing * CHEVRON_DROP / length);
            let normal = (
                side * CHEVRON_DROP / length,
                pointing * CHEVRON_REACH / length,
            );
            let offset = |(normal_weight, along_weight): (f32, f32)| {
                at(
                    end.0 + CHEVRON_RADIUS * (normal_weight * normal.0 + along_weight * along.0),
                    end.1 + CHEVRON_RADIUS * (normal_weight * normal.1 + along_weight * along.1),
                )
            };
            let end_outer = offset((1.0, 0.0));
            let end_inner = offset((-1.0, 0.0));
            path.push_triangle((outer_tip, end_outer, end_inner), solid);
            path.push_triangle((outer_tip, end_inner, inner_tip), solid);
            let centre_of_cap = at(end.0, end.1);
            for (from, to) in CAP.iter().zip(CAP.iter().skip(1)) {
                path.push_triangle((centre_of_cap, offset(*from), offset(*to)), solid);
            }
        }
    }
}
