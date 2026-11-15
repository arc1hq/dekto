//! Native arrow tracking and deadlines. No borrowed tree state survives an input.
use super::{Renderer, focus::LastInput};
use gpui::{Bounds, Pixels, Point, px};
use std::time::{Duration, Instant};
use tansy_core::{
    Batch, Event, EventKind, Kind, Modifiers, NodeId, NodeKind, Op, Patch, StepperAdjustError,
    StepperDirection, StepperProps, Tree, ValueChange,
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
    phase: Phase,
    deadline: Option<Instant>,
    inside: bool,
}

fn declaration(tree: &Tree, id: NodeId) -> Option<&StepperProps> {
    match tree.get(id)?.kind() {
        NodeKind::Element(Kind::Stepper(props)) => Some(props),
        _ => None,
    }
}

impl Renderer {
    /// Clipped arrow bounds and device-rounded divider; the divider belongs to Down.
    pub(crate) fn stepper_geometry(
        &self,
        tree: &Tree,
        id: NodeId,
    ) -> Option<(Bounds<Pixels>, Pixels)> {
        declaration(tree, id)?;
        let mut bounds = self.painted_bounds(id)?;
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
    // ST-4 consumes this accessor when native arrow paint lands.
    #[allow(dead_code)]
    pub(crate) fn stepper_pressed_half(&self, id: NodeId) -> Option<StepperDirection> {
        self.stepper_hold
            .as_ref()
            .filter(|hold| hold.node == id && hold.inside)
            .map(|hold| hold.direction)
    }

    /// Hover half from the current pointer and last painted geometry, without tracking.
    // ST-4 consumes this when native arrow paint lands.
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

    /// Consumes a Stepper press before ancestor activation or list gestures begin.
    pub(crate) fn press_stepper(
        &mut self,
        tree: &mut Tree,
        position: Point<Pixels>,
        now: Instant,
    ) -> bool {
        let Some(id) = self
            .hits
            .hover_target(position)
            .filter(|id| declaration(tree, *id).is_some())
        else {
            return false;
        };
        if self
            .stepper_hold
            .as_ref()
            .is_some_and(|hold| hold.node == id)
        {
            return true;
        }
        self.cancel_press(tree);
        self.pointer_consumed = true;
        self.focus.last_input = LastInput::Pointer;
        self.interaction.pointer = Some(position);
        if !self.shown(tree, id)
            || !self.in_focus_scope(tree, id)
            || self.focus.inactive
            || declaration(tree, id).is_none_or(|props| props.disabled)
        {
            return true;
        }
        self.pointer_focus(tree, Some(id));
        let Some(direction) = self.stepper_half(tree, id, position) else {
            return true;
        };
        let autorepeat = declaration(tree, id).is_some_and(|props| props.autorepeat);
        self.stepper_generation.0 = self.stepper_generation.0.wrapping_add(1);
        let Some(adjust) = self.adjust_stepper(tree, id, direction) else {
            return true;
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
            phase: Phase::Initial,
            deadline: (autorepeat && repeatable).then(|| now + Duration::from_millis(500)),
            inside: true,
        });
        true
    }

    /// Native edit shared by pointer, keys and accessibility. Errors never change value.
    pub(crate) fn adjust_stepper(
        &mut self,
        tree: &mut Tree,
        id: NodeId,
        direction: StepperDirection,
    ) -> Option<tansy_core::StepperAdjust> {
        if !self.shown(tree, id) || !self.in_focus_scope(tree, id) {
            return None;
        }
        match tree.adjust_stepper(id, direction) {
            Ok(adjust) => {
                if adjust.changed() {
                    self.a11y_values_changed();
                    if let Some(props) = declaration(tree, id)
                        .filter(|props| props.value_change || props.value.is_some())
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
                Some(adjust)
            }
            Err(error) => {
                if matches!(error, StepperAdjustError::Revision { .. }) {
                    self.stepper_diagnostics
                        .push(crate::RenderDiagnostic::StepperRevision { stepper: id });
                }
                None
            }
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
        let (id, direction, inside) = (hold.node, hold.direction, hold.inside);
        let adjust = inside
            .then(|| self.adjust_stepper(tree, id, direction))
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
