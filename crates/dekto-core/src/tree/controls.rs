//! Slider, Stepper and `TextInput`: native edits, controlled requests and their
//! declaration patches.

use super::{
    MAX_TEXT_BYTES, MAX_TOTAL_TEXT_BYTES, NodeKind, NumericProps, Slot, Tree, Undo,
    changes::SliderReply, lifecycle::validate_input_text, props::patch_optional, props::patch_or,
};
use crate::{Kind, NodeId, Patch, Reason};

impl Tree {
    /// Returns the live native edit buffer for an input, including detached inputs.
    #[must_use]
    pub fn edit_state(&self, id: NodeId) -> Option<&crate::editing::EditState> {
        self.get(id)?.node.edit_state.as_deref()
    }

    /// Consumes text damage in current UTF-8 coordinates since the previous take.
    /// Returns `None` for missing nodes, non-inputs or unchanged input text.
    pub fn take_input_damage(&mut self, id: NodeId) -> Option<std::ops::Range<usize>> {
        let slot = *self.ids.get(&id)?;
        self.node_mut(slot).edit_state.as_deref_mut()?.take_damage()
    }

    /// Returns live numeric state for a retained slider, including detached nodes.
    #[must_use]
    pub fn slider_state(&self, id: NodeId) -> Option<&crate::SliderState> {
        match &self.get(id)?.node.kind {
            NodeKind::Element(Kind::Slider(slider)) => Some(&slider.state),
            _ => None,
        }
    }

    /// Applies a native numeric change without changing the tree revision. Disabled
    /// sliders refuse changes. Returns whether the snapped value changed.
    ///
    /// # Errors
    /// Rejects missing/wrong kinds, invalid numbers and exhausted revisions atomically.
    pub fn set_slider_value(&mut self, id: NodeId, value: f64) -> Result<bool, Reason> {
        crate::slider::validate_number(value).map_err(|_| Reason::SliderRange { id })?;
        let slot = self.slot(id)?;
        let NodeKind::Element(Kind::Slider(slider)) = &mut self.node_mut(slot).kind else {
            return Err(Reason::Kind { id });
        };
        if slider.disabled {
            return Ok(false);
        }
        slider.state.set(slider.snap(value))
    }

    /// Returns live numeric state for a retained Stepper, including detached nodes.
    #[must_use]
    pub fn stepper_state(&self, id: NodeId) -> Option<&crate::StepperState> {
        match &self.get(id)?.node.kind {
            NodeKind::Element(Kind::Stepper(stepper)) => Some(&stepper.state),
            _ => None,
        }
    }

    /// Applies one native arrow adjustment (see [`crate::StepperDirection`]) without
    /// changing the tree revision. O(1): one identity lookup and one state update.
    /// Reports whether the value changed and whether a held arrow may repeat.
    ///
    /// # Errors
    /// Refuses a missing node, another kind, a disabled Stepper and an exhausted
    /// value revision, each leaving the tree unchanged.
    pub fn adjust_stepper(
        &mut self,
        id: NodeId,
        direction: crate::StepperDirection,
    ) -> Result<crate::StepperAdjust, crate::StepperAdjustError> {
        let slot = self
            .slot(id)
            .map_err(|_| crate::StepperAdjustError::Missing { id })?;
        let NodeKind::Element(Kind::Stepper(stepper)) = &mut self.node_mut(slot).kind else {
            return Err(crate::StepperAdjustError::Kind { id });
        };
        stepper.adjust(id, direction)
    }

    /// Steps one segment of date Stepper `id` natively (`civil::date_step`: carry,
    /// day clamp, then `[min, max]`) without changing the tree revision. O(1).
    ///
    /// # Errors
    /// Refuses a missing node, another kind, a numeric Stepper, a disabled one and an
    /// exhausted value revision, each leaving the tree unchanged.
    pub fn step_stepper_date(
        &mut self,
        id: NodeId,
        segment: crate::DateSegment,
        direction: crate::StepperDirection,
    ) -> Result<crate::StepperAdjust, crate::StepperAdjustError> {
        self.date_stepper(id)?.step_date(id, segment, direction)
    }

    /// Stores a native edit of date Stepper `id` (typed digits), clamped to
    /// `[min, max]`, without changing the tree revision. Returns whether the value
    /// changed. O(1).
    ///
    /// # Errors
    /// The same refusals as [`Tree::step_stepper_date`], each leaving the tree
    /// unchanged.
    pub fn set_stepper_date(
        &mut self,
        id: NodeId,
        value: i32,
    ) -> Result<bool, crate::StepperAdjustError> {
        self.date_stepper(id)?.set_date(id, value)
    }

    fn date_stepper(
        &mut self,
        id: NodeId,
    ) -> Result<&mut crate::StepperProps, crate::StepperAdjustError> {
        let slot = self
            .slot(id)
            .map_err(|_| crate::StepperAdjustError::Missing { id })?;
        match &mut self.node_mut(slot).kind {
            NodeKind::Element(Kind::Stepper(stepper)) => Ok(stepper.as_mut()),
            _ => Err(crate::StepperAdjustError::Kind { id }),
        }
    }

    /// Replaces the selection of input `id` from a native pointer gesture. Not reachable
    /// from the protocol. Text and composition are untouched; the edit revision
    /// advances only when the selection changes. The tree revision never changes.
    ///
    /// # Errors
    /// Rejects unknown nodes, non-inputs, endpoints past EOF or inside a scalar, and an
    /// exhausted edit revision, leaving every state unchanged.
    pub fn set_selection(
        &mut self,
        id: NodeId,
        selection: crate::editing::Selection,
    ) -> Result<crate::editing::EditEffect, crate::editing::SelectionError> {
        let slot = *self
            .ids
            .get(&id)
            .ok_or(crate::editing::SelectionError::UnknownNode { id })?;
        self.node_mut(slot)
            .edit_state
            .as_deref_mut()
            .ok_or(crate::editing::SelectionError::NotInput { id })?
            .set_selection(selection)
    }

    /// Applies one native editing command to input `id`. Not reachable from the
    /// protocol, and the tree revision never changes. Every native route (keys, IME,
    /// later paste) goes through here, so `editable: false`, `max_length_utf16`, the
    /// per-field byte limit and the tree's combined text budget hold for all of them. On
    /// a `secure` input a word move or delete acts on one grapheme (PWD-1).
    /// Returns which of text, selection and mark changed.
    ///
    /// # Errors
    /// Rejects unknown nodes, non-inputs, text-changing commands on a read-only input,
    /// and every [`crate::editing::EditError`], leaving the whole tree unchanged.
    pub fn edit_input(
        &mut self,
        id: NodeId,
        command: crate::editing::EditCommand<'_>,
    ) -> Result<crate::editing::EditEffect, crate::editing::InputEditError> {
        use crate::editing::InputEditError;
        let slot = *self
            .ids
            .get(&id)
            .ok_or(InputEditError::UnknownNode { id })?;
        let others = self.text_bytes;
        let node = self.node_mut(slot);
        let NodeKind::Element(Kind::TextInput(input)) = &node.kind else {
            return Err(InputEditError::NotInput { id });
        };
        if !input.editable && command.edits_text() {
            return Err(InputEditError::ReadOnly { id });
        }
        let command = if input.secure {
            command.masked()
        } else {
            command
        };
        let state = node
            .edit_state
            .as_deref_mut()
            .unwrap_or_else(|| unreachable!("input owns state"));
        // text_bytes includes this field's live text and never exceeds the total, so
        // the field may grow into exactly the unused remainder.
        let others = others - state.text().len();
        let budget = (MAX_TOTAL_TEXT_BYTES - others).min(MAX_TEXT_BYTES);
        let effect = state.apply(command, budget)?;
        self.text_bytes = others + state.text().len();
        Ok(effect)
    }

    /// Validates the complete prospective Slider declaration on a copy, then replaces
    /// it; a min, max or step patch re-snaps the live value. Unlike the requests, the
    /// two kinds' patches stay separate because they differ in nearly every step:
    /// this one runs for every non-Stepper target (a numeric patch on another kind is
    /// `kind`), resets to `SliderProps::default()`, owns the colour and `slide`
    /// fields, checks `default_value` before the declaration, and snaps rather than
    /// clamps.
    pub(super) fn apply_slider_props(
        &mut self,
        id: NodeId,
        slot: Slot,
        props: &crate::PropsPatch,
        journal: &mut Vec<Undo>,
    ) -> Result<(), Reason> {
        let Some(update) = props.slider.as_deref().filter(|update| !update.is_keep()) else {
            return Ok(());
        };
        let NodeKind::Element(Kind::Slider(current)) = &self.node(slot).kind else {
            return Err(Reason::Kind { id });
        };
        if update.value != Patch::Keep {
            return Err(Reason::SliderMode { id });
        }
        let defaults = crate::SliderProps::default();
        let mut next = current.clone();
        patch_or(&mut next.min, &update.min, defaults.min);
        patch_or(&mut next.max, &update.max, defaults.max);
        patch_or(&mut next.step, &update.step, defaults.step);
        patch_or(&mut next.disabled, &update.disabled, defaults.disabled);
        patch_or(
            &mut next.value_change,
            &update.value_change,
            defaults.value_change,
        );
        patch_or(&mut next.slide, &update.slide, defaults.slide);
        patch_optional(&mut next.track_color, update.track_color.clone());
        patch_optional(&mut next.fill_color, update.fill_color.clone());
        patch_optional(&mut next.thumb_color, update.thumb_color.clone());
        if let Patch::Set(value) = update.default_value {
            crate::slider::validate_number(value).map_err(|_| Reason::SliderRange { id })?;
        }
        next.validate(id)?;
        if update.min != Patch::Keep || update.max != Patch::Keep || update.step != Patch::Keep {
            next.state.set(next.snap(next.state.value()))?;
        }
        journal.push(Undo::NumericPatch {
            id,
            slot,
            props: NumericProps::Slider(current.clone()),
        });
        self.node_mut(slot).kind = NodeKind::Element(Kind::Slider(next));
        Ok(())
    }

    /// Validates the complete prospective Stepper declaration on a copy, then replaces
    /// it. Only a min/max patch moves the live value (clamping, never wrapping); the
    /// value revision advances only when the clamped value differs.
    pub(super) fn apply_stepper_props(
        &mut self,
        id: NodeId,
        slot: Slot,
        props: &crate::PropsPatch,
        journal: &mut Vec<Undo>,
    ) -> Result<(), Reason> {
        let Some(update) = props.slider.as_deref().filter(|update| !update.is_keep()) else {
            return Ok(());
        };
        let NodeKind::Element(Kind::Stepper(current)) = &self.node(slot).kind else {
            unreachable!("caller matched a stepper target");
        };
        if update.value != Patch::Keep {
            return Err(Reason::StepperMode { id });
        }
        if let Some(flags) = update.stepper.as_deref() {
            match &flags.date {
                Patch::Keep => {}
                Patch::Set(_) if current.date.is_some() => {}
                Patch::Reset | Patch::Set(_) => return Err(Reason::StepperMode { id }),
            }
        }
        let mut defaults = crate::StepperProps::default();
        if current.date.is_some() {
            defaults.min = -719_162.0;
            defaults.max = 2_932_896.0;
        }
        let mut next = current.clone();
        patch_or(&mut next.min, &update.min, defaults.min);
        patch_or(&mut next.max, &update.max, defaults.max);
        patch_or(&mut next.step, &update.step, defaults.step);
        patch_or(&mut next.disabled, &update.disabled, defaults.disabled);
        patch_or(
            &mut next.value_change,
            &update.value_change,
            defaults.value_change,
        );
        if let Some(flags) = update.stepper.as_deref() {
            if let Patch::Set(date) = &flags.date {
                next.date = Some(date.clone());
            }
            patch_or(&mut next.wraps, &flags.wraps, defaults.wraps);
            patch_or(&mut next.autorepeat, &flags.autorepeat, defaults.autorepeat);
        }
        next.validate(id)?;
        if let Patch::Set(value) = update.default_value {
            crate::slider::validate_number(value).map_err(|_| Reason::StepperRange { id })?;
            next.validate_date_value(id, value)?;
        }
        if update.min != Patch::Keep || update.max != Patch::Keep {
            let clamped = next.clamp(next.state.value());
            next.state.set(clamped)?;
        }
        journal.push(Undo::NumericPatch {
            id,
            slot,
            props: NumericProps::Stepper(current.clone()),
        });
        self.node_mut(slot).kind = NodeKind::Element(Kind::Stepper(next));
        Ok(())
    }

    /// Applies one conditional controlled Slider or Stepper request, in the order
    /// `docs/protocol.md` gives under "Stepper": existence, kind, controlled mode, one
    /// request per batch, not ahead, stale resync, settle, exact echo, exhaustion,
    /// replace. [`NumericControl`] supplies what the two kinds do differently.
    pub(super) fn request_numeric_value<Control: NumericControl>(
        &mut self,
        request: &Control::Request,
        journal: &mut Vec<Undo>,
    ) -> Result<(), Reason> {
        let (id, expected_revision, value) = Control::request(request);
        let slot = self.slot(id)?;
        let Some(current) = Control::of(&self.node(slot).kind) else {
            return Err(Reason::Kind { id });
        };
        if !current.controlled() {
            return Err(Control::mode_error(id));
        }
        let current = Box::new(current.clone());
        if !self.batch.requests.values.insert(id) || expected_revision > current.revision() {
            return Err(Control::revision_error(id));
        }
        if expected_revision < current.revision() {
            journal.push(Undo::SliderReply {
                slot,
                reply: SliderReply::Resync,
            });
            return Ok(());
        }
        let settled = current.settle(id, value)?;
        let mut next = current.clone();
        if !next
            .store(settled)
            .map_err(|_| Control::revision_error(id))?
        {
            return Ok(());
        }
        // Requests have their own journal entry: only range patches produce native events.
        journal.push(Undo::NumericRequest {
            slot,
            props: current.journal(),
        });
        journal.push(Undo::SliderReply {
            slot,
            reply: SliderReply::Ack,
        });
        self.node_mut(slot).kind = NodeKind::Element(next.into_kind());
        Ok(())
    }

    /// Applies one conditional controlled-input request (see `docs/protocol.md`,
    /// "Controlled `TextInput`"). Validation that depends only on the request and the
    /// input's declaration runs before the revision comparison, so whether a batch
    /// fails never depends on how far native editing has advanced; only the retained
    /// budget, checked when the request actually replaces text, does.
    pub(super) fn set_input_state(
        &mut self,
        request: crate::InputStateRequest,
        journal: &mut Vec<Undo>,
    ) -> Result<(), Reason> {
        let id = request.id();
        let slot = self.slot(id)?;
        let NodeKind::Element(Kind::TextInput(input)) = &self.node(slot).kind else {
            return Err(Reason::Kind { id });
        };
        if input.value.is_none() {
            return Err(Reason::InputMode { id });
        }
        // Text over `max_length_utf16` is accepted: the app sets it (a formatter, an
        // uppercase ß), and the limit bounds only what the user adds (`EditState`).
        if let Some(text) = request.text() {
            validate_input_text(id, text, input.multiline.is_some())?;
        }
        // A second request could only name a revision this batch produced, which JS has
        // never observed; refusing it also bounds per-batch selection scans by the
        // retained text budget.
        if !self.batch.requests.values.insert(id) {
            return Err(Reason::InputRevision { id });
        }
        let state = self
            .node(slot)
            .edit_state
            .as_deref()
            .unwrap_or_else(|| unreachable!("input owns state"));
        let expected = request.expected_revision();
        if expected > state.revision() {
            return Err(Reason::InputRevision { id });
        }
        if expected < state.revision() {
            // Stale: JS computed this against text it no longer sees, so neither its
            // selection nor its budget is checked against the current buffer.
            journal.push(Undo::InputResync { slot });
            return Ok(());
        }
        let resulting = request.text().unwrap_or(state.text());
        let selection = match request.selection() {
            Some(selection) => Some(crate::editing::Selection {
                anchor: crate::editing::utf16_boundary_to_utf8(resulting, selection.anchor)
                    .ok_or(Reason::InputText { id })?,
                head: crate::editing::utf16_boundary_to_utf8(resulting, selection.head)
                    .ok_or(Reason::InputText { id })?,
            }),
            None => None,
        };
        let text_changes = request.text().is_some_and(|text| text != state.text());
        let selection = selection.unwrap_or_else(|| {
            if text_changes {
                crate::editing::Selection::caret(resulting.len())
            } else {
                state.selection()
            }
        });
        if !text_changes && selection == state.selection() {
            // Exact echo: nothing changes, not even the mark, and JS needs no reply.
            return Ok(());
        }
        if state.marked_range().is_some() {
            // Replacing text or moving the selection would tear down the preedit.
            journal.push(Undo::InputResync { slot });
            return Ok(());
        }
        let old_bytes = state.text().len();
        let text = request.into_text().filter(|_| text_changes);
        let text_bytes = match &text {
            Some(text) => self.text_total(old_bytes, text.len())?,
            None => self.text_bytes,
        };
        let replaced = self
            .node_mut(slot)
            .edit_state
            .as_deref_mut()
            .unwrap_or_else(|| unreachable!("input owns state"))
            .replace_state(text, selection)
            .map_err(|error| match error {
                crate::editing::EditError::RevisionExhausted => Reason::InputRevision { id },
                crate::editing::EditError::TextTooLong
                | crate::editing::EditError::MaxLengthExceeded { .. }
                | crate::editing::EditError::TreeTextBudget => {
                    unreachable!("the tree validated the replacement text")
                }
            })?;
        self.text_bytes = text_bytes;
        journal.push(Undo::InputApplied {
            slot,
            replaced: Box::new(replaced),
        });
        Ok(())
    }
}

/// Stepper's target-specific patch restrictions, checked before any field applies:
/// a non-keep `press` or Slider-only field is the wrong kind, and a step patch must
/// stay strictly positive (the shared envelope admits Slider's zero step).
pub(super) fn validate_stepper_patch_kind(
    id: NodeId,
    props: &crate::PropsPatch,
) -> Result<(), Reason> {
    if props.press != Patch::Keep {
        return Err(Reason::Kind { id });
    }
    let Some(numeric) = props.slider.as_deref() else {
        return Ok(());
    };
    if numeric.slide != Patch::Keep
        || numeric.track_color != Patch::Keep
        || numeric.fill_color != Patch::Keep
        || numeric.thumb_color != Patch::Keep
    {
        return Err(Reason::Kind { id });
    }
    Ok(())
}

/// What a controlled Slider request and a controlled Stepper request do differently;
/// [`Tree::request_numeric_value`] holds the order they share.
pub(super) trait NumericControl: Clone {
    /// The op payload of a controlled request for this kind.
    type Request;

    /// A request's target, expected value revision and requested value.
    fn request(request: &Self::Request) -> (NodeId, u64, f64);

    /// This kind's declaration on `kind`, or `None` for another kind (`kind`).
    fn of(kind: &NodeKind) -> Option<&Self>;

    /// Whether the declaration has a controlled `value`.
    fn controlled(&self) -> bool;

    /// The live value revision.
    fn revision(&self) -> u64;

    /// `slider_mode` or `stepper_mode`.
    fn mode_error(id: NodeId) -> Reason;

    /// `slider_revision` or `stepper_revision`.
    fn revision_error(id: NodeId) -> Reason;

    /// The value a current request stores. Slider snaps to its step. Stepper first
    /// refuses a date value that is not a whole day in range (`stepper_range`), then
    /// clamps without wrapping.
    ///
    /// # Errors
    /// Only Stepper fails, and only as described.
    fn settle(&self, id: NodeId, value: f64) -> Result<f64, Reason>;

    /// Stores a settled value and advances the value revision if it changed.
    ///
    /// # Errors
    /// Fails when the value revision is exhausted.
    fn store(&mut self, value: f64) -> Result<bool, Reason>;

    /// The node kind that holds this declaration.
    fn into_kind(self: Box<Self>) -> Kind;

    /// The journal payload that restores this declaration.
    fn journal(self: Box<Self>) -> NumericProps;
}

impl NumericControl for crate::SliderProps {
    type Request = crate::SliderValueRequest;

    fn request(request: &Self::Request) -> (NodeId, u64, f64) {
        (request.id, request.expected_revision, request.value)
    }

    fn of(kind: &NodeKind) -> Option<&Self> {
        match kind {
            NodeKind::Element(Kind::Slider(slider)) => Some(slider),
            _ => None,
        }
    }

    fn controlled(&self) -> bool {
        self.value.is_some()
    }

    fn revision(&self) -> u64 {
        self.state.revision()
    }

    fn mode_error(id: NodeId) -> Reason {
        Reason::SliderMode { id }
    }

    fn revision_error(id: NodeId) -> Reason {
        Reason::SliderRevision { id }
    }

    fn settle(&self, _id: NodeId, value: f64) -> Result<f64, Reason> {
        Ok(self.snap(value))
    }

    fn store(&mut self, value: f64) -> Result<bool, Reason> {
        self.state.set(value)
    }

    fn into_kind(self: Box<Self>) -> Kind {
        Kind::Slider(self)
    }

    fn journal(self: Box<Self>) -> NumericProps {
        NumericProps::Slider(self)
    }
}

impl NumericControl for crate::StepperProps {
    type Request = crate::StepperValueRequest;

    fn request(request: &Self::Request) -> (NodeId, u64, f64) {
        (request.id, request.expected_revision, request.value)
    }

    fn of(kind: &NodeKind) -> Option<&Self> {
        match kind {
            NodeKind::Element(Kind::Stepper(stepper)) => Some(stepper),
            _ => None,
        }
    }

    fn controlled(&self) -> bool {
        self.value.is_some()
    }

    fn revision(&self) -> u64 {
        self.state.revision()
    }

    fn mode_error(id: NodeId) -> Reason {
        Reason::StepperMode { id }
    }

    fn revision_error(id: NodeId) -> Reason {
        Reason::StepperRevision { id }
    }

    fn settle(&self, id: NodeId, value: f64) -> Result<f64, Reason> {
        self.validate_date_value(id, value)?;
        Ok(self.clamp(value))
    }

    fn store(&mut self, value: f64) -> Result<bool, Reason> {
        self.state.set(value)
    }

    fn into_kind(self: Box<Self>) -> Kind {
        Kind::Stepper(self)
    }

    fn journal(self: Box<Self>) -> NumericProps {
        NumericProps::Stepper(self)
    }
}
