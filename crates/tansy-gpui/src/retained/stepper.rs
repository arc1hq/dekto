//! Native arrow tracking, deadlines and chrome. No borrowed tree state survives an input.
use super::{
    Renderer,
    chevron::{DATE_STROKE, TEMPLATES},
    focus::LastInput,
};
use crate::selection_colors::StepperColors;
use gpui::{
    BorderStyle, Bounds, Corners, Edges, Hsla, PaintQuad, Path, Pixels, Point, point, px, quad,
    size,
};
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

/// The renderer's Stepper state: at most one held press, the generation of the latest
/// press, and the diagnostics refused edits queue until the next take.
#[derive(Default)]
pub(super) struct Steppers {
    /// The pointer-owned press, while one is held or its stopped endpoint shows.
    pub(super) hold: Option<Hold>,
    /// Session identity of the latest press, bumped by every press; the hold and its
    /// timer deadline carry it.
    generation: Generation,
    /// Exhausted-revision reports, drained with the renderer's other diagnostics.
    pub(super) diagnostics: Vec<crate::RenderDiagnostic>,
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
        self.steppers
            .hold
            .as_ref()
            .filter(|hold| hold.node == id && hold.inside)
            .map(|hold| hold.direction)
    }

    /// The held Stepper and the half paint shows pressed, if any.
    pub(super) fn stepper_pressed(&self) -> Option<(NodeId, StepperDirection)> {
        let id = self.steppers.hold.as_ref()?.node;
        self.stepper_pressed_half(id)
            .map(|direction| (id, direction))
    }

    /// Ends the owned hold; returns whether pressed feedback was removed.
    pub(crate) fn stop_stepper(&mut self, tree: &Tree) -> bool {
        if self.steppers.hold.take().is_none() {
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
            .steppers
            .hold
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
        self.steppers.generation.0 = self.steppers.generation.0.wrapping_add(1);
        let Some(adjust) = self.adjust_stepper_segment(tree, id, direction, segment) else {
            return StepperPress::Consumed;
        };
        let repeatable = adjust.repeatable();
        self.focus.pointer_press = Some(id);
        let mut pending = super::Pending::default();
        let mut effect = super::interaction::Effect::default();
        self.set_pressed(tree, Some(id), &mut pending, &mut effect);
        self.settle(tree, &pending, &mut effect);
        self.steppers.hold = Some(Hold {
            node: id,
            generation: self.steppers.generation,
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
            self.steppers
                .diagnostics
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
        let Some(hold) = &self.steppers.hold else {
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
        if let Some(hold) = &mut self.steppers.hold {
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
        let Some(hold) = &self.steppers.hold else {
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
        let hold = self.steppers.hold.as_ref()?;
        if matches!(hold.phase, Phase::Stopped) {
            return None;
        }
        hold.deadline.map(|deadline| (hold.generation, deadline))
    }

    /// Steps at most once, scheduling from the actual wake; exit pauses the cadence.
    pub(crate) fn expire_stepper(&mut self, now: Instant, tree: &mut Tree) -> bool {
        let feedback_changed = self.revalidate_stepper(tree);
        let Some(hold) = &self.steppers.hold else {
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
        if let Some(hold) = &mut self.steppers.hold {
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
    /// `NSDatePicker`'s (`chevron::DATE_STROKE`), `width` points across: 7.5 at both
    /// anchor sizes (N4), and scaled about each centre at other font sizes.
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
        Chevrons::Numeric => (&TEMPLATES.numeric, 1.0),
        Chevrons::Date { width } => (&TEMPLATES.date, width / DATE_STROKE.size().width),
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

#[cfg(test)]
mod tests;
