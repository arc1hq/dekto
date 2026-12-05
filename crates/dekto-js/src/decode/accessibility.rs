//! The `accessibility` declaration: role, label, hint, tooltip, state, value and live
//! region, with its text bounded by the batch text budget.
use super::{
    Atom, Budget, DecodeError, Decoder, Field, Keys, Persistent, Presence, Reason, Scanned,
    boolean, fail, number, text, variant,
};
use dekto_core::{
    Accessibility, AccessibilityRole, AccessibilityState, AccessibilityText, AccessibilityValue,
    Checked, MAX_ACCESSIBILITY_TEXT_BYTES,
};
use rquickjs::Value;

impl Decoder<'_> {
    /// Decodes the `accessibility` field, `field` in the props shape's list, into its
    /// canonical form: an empty declaration is `None`.
    pub(super) fn declaration(
        &mut self,
        object: &Scanned<'_, '_>,
        field: Field,
    ) -> Result<Option<Box<Accessibility>>, DecodeError> {
        let Some(declaration) = object.optional(field, |value| self.accessibility(value))? else {
            return Ok(None);
        };
        Ok((!declaration.is_empty()).then(|| Box::new(declaration)))
    }

    pub(super) fn accessibility(&mut self, value: Value<'_>) -> Result<Accessibility, DecodeError> {
        scan_list! { accessibility { role, label, hint, hidden, state, tooltip, value, live } }

        let object = self.scanned(value, &accessibility::keys(self.keys))?;
        let mut result = Accessibility::default();
        if let Some(role) =
            object.optional(accessibility::field::role, variant::<AccessibilityRole, 32>)?
        {
            result.role = Some(role);
        }
        if let Some(label) = object.optional(accessibility::field::label, |value| {
            self.accessibility_text(value)
        })? {
            result.label = label;
        }
        if let Some(hint) = object.optional(accessibility::field::hint, |value| {
            self.accessibility_text(value)
        })? {
            result.hint = hint;
        }
        if let Some(hidden) = object.optional(accessibility::field::hidden, boolean)? {
            result.hidden = hidden;
        }
        if let Some(state) = object.optional(accessibility::field::state, |value| {
            self.accessibility_state(value)
        })? {
            result.state = state;
        }
        if let Some(tooltip) = object.optional(accessibility::field::tooltip, |value| {
            self.accessibility_text(value)
        })? {
            result.tooltip = tooltip;
        }
        if let Some(value) = object.optional(accessibility::field::value, |value| {
            self.accessibility_value(value)
        })? {
            result.value = value;
        }
        if let Some(live) = object.optional(
            accessibility::field::live,
            variant::<dekto_core::AccessibilityLive, 16>,
        )? {
            result.live = Some(live);
        }
        Ok(result)
    }

    /// Decodes the bounded text and complete validated numeric range.
    fn accessibility_value(
        &mut self,
        value: Value<'_>,
    ) -> Result<Option<Box<AccessibilityValue>>, DecodeError> {
        scan_list! { accessibility_value { text, now, min, max } }

        let object = self.scanned(value, &accessibility_value::keys(self.keys))?;
        let text = object
            .optional(accessibility_value::field::text, |value| {
                self.accessibility_text(value)
            })?
            .flatten();
        let now = object.optional(accessibility_value::field::now, number)?;
        let min = object.optional(accessibility_value::field::min, number)?;
        let max = object.optional(accessibility_value::field::max, number)?;
        AccessibilityValue::new(text, now, min, max)
            .map_err(|error| fail(Reason::AccessibilityValue(error)))
    }

    fn accessibility_state(&self, value: Value<'_>) -> Result<AccessibilityState, DecodeError> {
        scan_list! { accessibility_state { disabled, selected, checked, expanded, busy } }

        let object = self.scanned(value, &accessibility_state::keys(self.keys))?;
        let mut result = AccessibilityState::default();
        if let Some(disabled) = object.optional(accessibility_state::field::disabled, boolean)? {
            result.disabled = disabled;
        }
        if let Some(selected) = object.optional(accessibility_state::field::selected, boolean)? {
            result.selected = Some(selected);
        }
        if let Some(checked) = object.optional(accessibility_state::field::checked, checked)? {
            result.checked = Some(checked);
        }
        if let Some(expanded) = object.optional(accessibility_state::field::expanded, boolean)? {
            result.expanded = Some(expanded);
        }
        if let Some(busy) = object.optional(accessibility_state::field::busy, boolean)? {
            result.busy = busy;
        }
        Ok(result)
    }

    /// A label, hint, tooltip or value text: the length is checked against the per-string cap and the
    /// remaining batch text budget before the string is copied out of the engine.
    fn accessibility_text(
        &mut self,
        value: Value<'_>,
    ) -> Result<Option<AccessibilityText>, DecodeError> {
        let limit = MAX_ACCESSIBILITY_TEXT_BYTES.min(self.text_left);
        let string = text(value, limit).map_err(|mut error| {
            if matches!(error.reason, Reason::Budget(_)) {
                error.reason = Reason::Budget(if self.text_left < MAX_ACCESSIBILITY_TEXT_BYTES {
                    Budget::BatchTextBytes
                } else {
                    Budget::StringBytes
                });
            }
            error
        })?;
        self.text_left -= string.len();
        AccessibilityText::new(string).map_err(|error| fail(error.into()))
    }
}

fn checked(value: Value<'_>) -> Result<Checked, DecodeError> {
    if let Some(value) = value.as_bool() {
        return Ok(if value { Checked::True } else { Checked::False });
    }
    if !value.is_string() {
        return Err(fail(Reason::Type("boolean or \"mixed\"")));
    }
    match text(value, 32)?.as_str() {
        "mixed" => Ok(Checked::Mixed),
        _ => Err(fail(Reason::UnknownVariant)),
    }
}
