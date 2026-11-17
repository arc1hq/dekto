use crate::{NodeId, Patch, Props, Reason};

/// Direction of one native Stepper adjustment, owned by core so no renderer type
/// crosses into the tree.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StepperDirection {
    /// Add `step`; past `max` the value becomes `min` when wrapping, else `max`.
    Increment,
    /// Subtract `step`; past `min` the value becomes `max` when wrapping, else `min`.
    Decrement,
}

/// Outcome of one accepted native adjustment.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StepperAdjust {
    changed: bool,
    repeatable: bool,
}

impl StepperAdjust {
    /// Whether the live value (and its revision) changed.
    #[must_use]
    pub const fn changed(self) -> bool {
        self.changed
    }

    /// Whether another adjustment in the same direction would change the value now.
    /// False at a non-wrapping endpoint, for equal bounds and when the step no longer
    /// moves the f64 value; a held arrow stops repeating then. Revision exhaustion is
    /// not predicted here: the next adjustment reports it as an error.
    #[must_use]
    pub const fn repeatable(self) -> bool {
        self.repeatable
    }
}

/// Why a native Stepper adjustment was refused. Every refusal leaves the tree unchanged.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum StepperAdjustError {
    /// No retained node has this identity.
    #[error("missing stepper {id:?}")]
    Missing {
        /// Requested identity.
        id: NodeId,
    },
    /// The node is not a Stepper.
    #[error("{id:?} is not a stepper")]
    Kind {
        /// Requested identity.
        id: NodeId,
    },
    /// The Stepper is disabled; native input never changes it.
    #[error("stepper {id:?} is disabled")]
    Disabled {
        /// Requested identity.
        id: NodeId,
    },
    /// The value revision reached 2^53−1; the value is kept.
    #[error("stepper {id:?} value revision exhausted")]
    Revision {
        /// Requested identity.
        id: NodeId,
    },
    /// A date-segment edit reached a numeric Stepper.
    #[error("stepper {id:?} is not in date mode")]
    NotDate {
        /// Requested identity.
        id: NodeId,
    },
}

/// Core-owned live value and monotonic value revision, independent of the tree revision.
/// The value always lies within the declared range and is never negative zero.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct StepperState {
    value: f64,
    revision: u64,
}

impl StepperState {
    /// Current live value.
    #[must_use]
    pub const fn value(&self) -> f64 {
        self.value
    }

    /// Revision in 0..=2^53−1.
    #[must_use]
    pub const fn revision(&self) -> u64 {
        self.revision
    }

    #[cfg(test)]
    pub(crate) fn set_revision_for_test(&mut self, revision: u64) {
        self.revision = revision;
    }

    fn initial(props: &StepperProps) -> Self {
        Self {
            value: positive_zero(
                props.clamp(
                    props
                        .value
                        .or(props.default_value)
                        .unwrap_or(if props.date.is_some() { 0.0 } else { props.min }),
                ),
            ),
            revision: 0,
        }
    }

    /// Stores `value` (normalising negative zero) and advances the revision once if
    /// it differs; an exhausted revision refuses a change and keeps the state.
    // Value identity is exact: an epsilon would hide legitimate tiny steps.
    #[allow(clippy::float_cmp)]
    pub(crate) fn set(&mut self, value: f64) -> Result<bool, Reason> {
        let value = positive_zero(value);
        if self.value == value {
            return Ok(false);
        }
        if self.revision == crate::MAX_ID {
            return Err(Reason::Revision);
        }
        self.value = value;
        self.revision += 1;
        Ok(true)
    }
}

/// A date leaf's live value and bounds as epoch days.
struct DateDays {
    value: i32,
    min: i32,
    max: i32,
}

/// `-0.0 + 0.0` is `+0.0` and every other value is unchanged.
fn positive_zero(value: f64) -> f64 {
    value + 0.0
}

/// Creation-fixed date presentation; numeric stepping flags remain stored but unused.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub struct DateMode {
    /// Whether the field includes arrow buttons; defaults true.
    #[cfg_attr(feature = "serde", serde(default = "date_arrows_default"))]
    pub arrows: bool,
}

#[cfg(feature = "serde")]
fn date_arrows_default() -> bool {
    true
}

#[cfg(feature = "serde")]
impl<'de> serde::Deserialize<'de> for DateMode {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(serde::Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Wire {
            #[serde(default = "date_arrows_default")]
            arrows: bool,
        }
        let crate::protocol::MapOnly(wire) = serde::Deserialize::deserialize(deserializer)?;
        let wire: Wire = wire;
        Ok(Self {
            arrows: wire.arrows,
        })
    }
}

impl Default for DateMode {
    fn default() -> Self {
        Self { arrows: true }
    }
}

/// Native leaf declaration with fixed controlled/uncontrolled mode; live state is excluded from the wire.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(
    feature = "serde",
    serde(from = "crate::protocol::MapOnly<wire::Wire>", into = "wire::Wire")
)]
// Subscription and native interaction flags are independent.
#[allow(clippy::struct_excessive_bools)]
pub struct StepperProps {
    /// Presence fixes civil-date mode at creation, costing numeric leaves one pointer.
    pub date: Option<Box<DateMode>>,
    /// Historical controlled declaration; presence fixes controlled mode.
    pub value: Option<f64>,
    /// Common props; scroll and list are forbidden, focusable defaults true.
    pub props: Props,
    /// Retained `min` declaration.
    pub min: f64,
    /// Retained `max` declaration.
    pub max: f64,
    /// Retained `step` declaration.
    pub step: f64,
    /// Retained `default_value` declaration.
    pub default_value: Option<f64>,
    /// Whether endpoint adjustments wrap; defaults true.
    pub wraps: bool,
    /// Whether a held arrow repeats; defaults true.
    pub autorepeat: bool,
    /// Retained `disabled` declaration.
    pub disabled: bool,
    /// Retained `value_change` declaration.
    pub value_change: bool,
    /// Native state; Tree resets this at creation and owns all subsequent mutations.
    pub state: StepperState,
}

impl Default for StepperProps {
    fn default() -> Self {
        Self {
            props: Props {
                focusable: true,
                ..Props::default()
            },
            date: None,
            min: 0.0,
            max: 59.0,
            step: 1.0,
            default_value: None,
            value: None,
            wraps: true,
            autorepeat: true,
            disabled: false,
            value_change: false,
            state: StepperState::default(),
        }
    }
}

impl StepperProps {
    /// Programmatic clamp into the declared range; it never wraps. Requires a
    /// validated declaration (`min <= max`, both finite).
    #[must_use]
    pub(crate) fn clamp(&self, value: f64) -> f64 {
        debug_assert!(self.min <= self.max);
        // `max`/`min` rather than `f64::clamp`, which panics on reversed bounds.
        value.max(self.min).min(self.max)
    }

    /// The value one native adjustment from `value` produces, with `NSStepper`'s rule:
    /// `value ± step` exactly (no grid snapping), and past an endpoint the opposite
    /// endpoint when wrapping, else the crossed endpoint. Equal bounds never move.
    /// Bounded operands keep every intermediate sum finite.
    #[must_use]
    pub(crate) fn adjusted(&self, value: f64, direction: StepperDirection) -> f64 {
        // Segment-aware input uses civil::date_step; the generic native path
        // advances a day and must never read numeric step/wraps in date mode.
        if self.date.is_some() {
            let offset = match direction {
                StepperDirection::Increment => 1.0,
                StepperDirection::Decrement => -1.0,
            };
            return self.clamp(value + offset);
        }
        if self.min >= self.max {
            return self.min;
        }
        match direction {
            StepperDirection::Increment => {
                let next = value + self.step;
                if next > self.max {
                    if self.wraps { self.min } else { self.max }
                } else {
                    next
                }
            }
            StepperDirection::Decrement => {
                let next = value - self.step;
                if next < self.min {
                    if self.wraps { self.max } else { self.min }
                } else {
                    next
                }
            }
        }
    }

    /// Whether one native adjustment in `direction` would change the live value now:
    /// false at a non-wrapping endpoint, for equal bounds and when `step` no longer
    /// moves the f64 value. Renderers use it to stop a held arrow's repeat after a
    /// controlled replacement, with the same rule as [`StepperAdjust::repeatable`].
    // Exact identity decides whether an adjustment would make progress.
    #[allow(clippy::float_cmp)]
    #[must_use]
    pub fn repeatable(&self, direction: StepperDirection) -> bool {
        let value = self.state.value;
        positive_zero(self.adjusted(value, direction)) != value
    }

    /// Applies one native adjustment to the live state.
    pub(crate) fn adjust(
        &mut self,
        id: NodeId,
        direction: StepperDirection,
    ) -> Result<StepperAdjust, StepperAdjustError> {
        if self.disabled {
            return Err(StepperAdjustError::Disabled { id });
        }
        let changed = self
            .state
            .set(self.adjusted(self.state.value, direction))
            .map_err(|_| StepperAdjustError::Revision { id })?;
        Ok(StepperAdjust {
            changed,
            repeatable: self.repeatable(direction),
        })
    }

    /// A date leaf's live value, min and max as epoch days. Validation keeps each an
    /// integer in the civil range, so the casts are exact.
    fn date_days(&self, id: NodeId) -> Result<DateDays, StepperAdjustError> {
        if self.date.is_none() {
            return Err(StepperAdjustError::NotDate { id });
        }
        if self.disabled {
            return Err(StepperAdjustError::Disabled { id });
        }
        let day = |value: f64| {
            debug_assert!(
                value.fract() == 0.0
                    && (f64::from(crate::MIN_DAY)..=f64::from(crate::MAX_DAY)).contains(&value)
            );
            // An integer in the civil range by date-mode validation.
            #[allow(clippy::cast_possible_truncation)]
            let day = value as i32;
            day
        };
        Ok(DateDays {
            value: day(self.state.value),
            min: day(self.min),
            max: day(self.max),
        })
    }

    /// Steps one date segment with carry and the day clamp, then clamps to
    /// `[min, max]` (`civil::date_step`). `repeatable` follows the day rule, which is
    /// exact for every segment: a step changes the value unless it is at the bound
    /// it moves towards.
    pub(crate) fn step_date(
        &mut self,
        id: NodeId,
        segment: crate::DateSegment,
        direction: StepperDirection,
    ) -> Result<StepperAdjust, StepperAdjustError> {
        let days = self.date_days(id)?;
        let next = crate::date_step(days.value, segment, direction, days.min, days.max);
        let changed = self
            .state
            .set(f64::from(next))
            .map_err(|_| StepperAdjustError::Revision { id })?;
        Ok(StepperAdjust {
            changed,
            repeatable: self.repeatable(direction),
        })
    }

    /// Stores a native date edit, clamped to the civil range and `[min, max]`.
    pub(crate) fn set_date(&mut self, id: NodeId, value: i32) -> Result<bool, StepperAdjustError> {
        let days = self.date_days(id)?;
        let value = value
            .clamp(crate::MIN_DAY, crate::MAX_DAY)
            .max(days.min)
            .min(days.max);
        self.state
            .set(f64::from(value))
            .map_err(|_| StepperAdjustError::Revision { id })
    }

    pub(crate) fn validate_date_value(&self, id: NodeId, value: f64) -> Result<(), Reason> {
        if self.date.is_some()
            && (value.fract() != 0.0 || !(-719_162.0..=2_932_896.0).contains(&value))
        {
            return Err(Reason::StepperRange { id });
        }
        Ok(())
    }

    pub(crate) fn initialize(&mut self, id: NodeId) -> Result<(), Reason> {
        self.validate(id)?;
        self.state = StepperState::initial(self);
        Ok(())
    }

    /// Checks a complete prospective declaration: numbers and range
    /// (`stepper_range`), then fixed mode (`stepper_mode`), then forbidden common
    /// fields (`kind`).
    pub(crate) fn validate(&self, id: NodeId) -> Result<(), Reason> {
        if [self.min, self.max, self.step]
            .into_iter()
            .chain(self.default_value)
            .chain(self.value)
            .any(|value| crate::slider::validate_number(value).is_err())
            // Rejects negative zero too: `-0.0 <= 0.0`.
            || self.step <= 0.0
            || self.max < self.min
        {
            return Err(Reason::StepperRange { id });
        }
        if self.date.is_some() {
            for value in [self.min, self.max]
                .into_iter()
                .chain(self.value)
                .chain(self.default_value)
            {
                self.validate_date_value(id, value)?;
            }
        }
        if self.value.is_some() && self.default_value.is_some() {
            return Err(Reason::StepperMode { id });
        }
        if self.props.press || self.props.scroll != crate::Scroll::None || self.props.list.is_some()
        {
            return Err(Reason::Kind { id });
        }
        Ok(())
    }
}

/// Stepper-only flags in the flat patch envelope. Shared numeric fields remain in
/// `PropsPatch::slider`; the target kind validates its own step rule at apply.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct StepperPatch {
    /// Date config can only be replaced on an existing date leaf.
    pub date: Patch<Box<DateMode>>,
    /// Keep, reset to true or replace endpoint wrapping.
    pub wraps: Patch<bool>,
    /// Keep, reset to true or replace pointer repetition.
    pub autorepeat: Patch<bool>,
}

impl StepperPatch {
    /// Whether neither flag is touched.
    #[must_use]
    pub fn is_keep(&self) -> bool {
        *self == Self::default()
    }
}

#[cfg(feature = "serde")]
mod wire {
    use super::StepperProps;
    use crate::{Overlay, Props};

    #[derive(serde::Serialize, serde::Deserialize)]
    #[serde(deny_unknown_fields)]
    // Common and stepper flags can vary independently.
    #[allow(clippy::struct_excessive_bools)]
    pub(super) struct Wire {
        #[serde(
            default,
            skip_serializing_if = "Option::is_none",
            deserialize_with = "decode_date"
        )]
        date: Option<Box<super::DateMode>>,
        #[serde(default)]
        style: crate::StyleStorage,
        #[serde(default)]
        hover_style: Overlay,
        #[serde(default)]
        pressed_style: Overlay,
        #[serde(default)]
        focus_style: Overlay,
        #[serde(default = "true_default")]
        focusable: bool,
        #[serde(default)]
        hidden: bool,
        #[serde(
            default,
            skip_serializing_if = "Option::is_none",
            deserialize_with = "crate::accessibility::decode_declaration"
        )]
        accessibility: Option<Box<crate::Accessibility>>,
        #[serde(default, deserialize_with = "decode_optional_number")]
        min: Option<f64>,
        #[serde(default, deserialize_with = "decode_optional_number")]
        max: Option<f64>,
        #[serde(default = "step_default", deserialize_with = "decode_step")]
        step: f64,
        #[serde(
            default,
            deserialize_with = "decode_optional_number",
            skip_serializing_if = "Option::is_none"
        )]
        default_value: Option<f64>,
        #[serde(
            default,
            deserialize_with = "decode_optional_number",
            skip_serializing_if = "Option::is_none"
        )]
        value: Option<f64>,
        #[serde(default = "true_default")]
        wraps: bool,
        #[serde(default = "true_default")]
        autorepeat: bool,
        #[serde(default)]
        disabled: bool,
        #[serde(default)]
        value_change: bool,
    }

    fn true_default() -> bool {
        true
    }

    fn decode_date<'de, D: serde::Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Option<Box<super::DateMode>>, D::Error> {
        <crate::protocol::MapOnly<super::DateMode> as serde::Deserialize>::deserialize(deserializer)
            .map(|value| Some(Box::new(value.0)))
    }

    fn step_default() -> f64 {
        1.0
    }

    fn decode_number<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<f64, D::Error> {
        let value = <f64 as serde::Deserialize>::deserialize(deserializer)?;
        crate::slider::validate_number(value).map_err(serde::de::Error::custom)?;
        Ok(value)
    }

    fn decode_step<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<f64, D::Error> {
        let value = decode_number(deserializer)?;
        // Rejects negative zero too: `-0.0 <= 0.0`.
        if value <= 0.0 {
            return Err(serde::de::Error::custom("step must be positive"));
        }
        Ok(value)
    }

    fn decode_optional_number<'de, D: serde::Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Option<f64>, D::Error> {
        decode_number(deserializer).map(Some)
    }

    impl From<crate::protocol::MapOnly<Wire>> for StepperProps {
        fn from(crate::protocol::MapOnly(wire): crate::protocol::MapOnly<Wire>) -> Self {
            Self {
                props: Props {
                    style: wire.style,
                    hover_style: wire.hover_style,
                    pressed_style: wire.pressed_style,
                    focus_style: wire.focus_style,
                    focusable: wire.focusable,
                    hidden: wire.hidden,
                    accessibility: wire.accessibility,
                    ..Props::default()
                },
                min: wire
                    .min
                    .unwrap_or(if wire.date.is_some() { -719_162.0 } else { 0.0 }),
                max: wire.max.unwrap_or(if wire.date.is_some() {
                    2_932_896.0
                } else {
                    59.0
                }),
                date: wire.date,
                step: wire.step,
                default_value: wire.default_value,
                value: wire.value,
                wraps: wire.wraps,
                autorepeat: wire.autorepeat,
                disabled: wire.disabled,
                value_change: wire.value_change,
                state: super::StepperState::default(),
            }
        }
    }

    impl From<StepperProps> for Wire {
        fn from(stepper: StepperProps) -> Self {
            Self {
                style: stepper.props.style,
                hover_style: stepper.props.hover_style,
                pressed_style: stepper.props.pressed_style,
                focus_style: stepper.props.focus_style,
                focusable: stepper.props.focusable,
                hidden: stepper.props.hidden,
                accessibility: stepper.props.accessibility,
                min: Some(stepper.min),
                max: Some(stepper.max),
                date: stepper.date,
                step: stepper.step,
                default_value: stepper.default_value,
                value: stepper.value,
                wraps: stepper.wraps,
                autorepeat: stepper.autorepeat,
                disabled: stepper.disabled,
                value_change: stepper.value_change,
            }
        }
    }
}

#[cfg(all(test, feature = "serde"))]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn defaults_and_arrows_only_fields_round_trip() -> Result<(), Box<dyn std::error::Error>> {
        let props: StepperProps = serde_json::from_value(json!({}))?;
        assert_eq!(props, StepperProps::default());
        let encoded = serde_json::to_value(&props)?;
        assert_eq!(encoded.get("min"), Some(&json!(0.0)));
        assert_eq!(encoded.get("max"), Some(&json!(59.0)));
        assert_eq!(encoded.get("step"), Some(&json!(1.0)));
        assert_eq!(encoded.get("wraps"), Some(&json!(true)));
        assert_eq!(encoded.get("autorepeat"), Some(&json!(true)));
        assert_eq!(encoded.get("focusable"), Some(&json!(true)));
        assert_eq!(encoded.get("disabled"), Some(&json!(false)));
        assert_eq!(encoded.get("value_change"), Some(&json!(false)));
        assert!(encoded.get("press").is_none());
        assert!(encoded.get("value").is_none());
        assert!(encoded.get("default_value").is_none());
        assert_eq!(serde_json::from_value::<StepperProps>(encoded)?, props);
        Ok(())
    }

    #[test]
    fn step_is_strictly_positive_and_bounds_are_independent_at_decode() {
        for step in [0.0, -0.0, -1.0, 9_007_199_254_740_992.0] {
            assert!(serde_json::from_value::<StepperProps>(json!({"step":step})).is_err());
        }
        for step in [f64::from_bits(1), 0.1, 9_007_199_254_740_991.0] {
            assert!(serde_json::from_value::<StepperProps>(json!({"step":step})).is_ok());
        }
        for bounds in [json!({"min":2,"max":1}), json!({"min":1,"max":1})] {
            assert!(serde_json::from_value::<StepperProps>(bounds).is_ok());
        }
        for field in ["min", "max", "step", "value", "default_value"] {
            let source = format!("{{\"{field}\":1e400}}");
            assert!(serde_json::from_str::<StepperProps>(&source).is_err());
        }
    }

    #[test]
    fn typed_stepper_reasons_round_trip_exactly() -> Result<(), Box<dyn std::error::Error>> {
        let id = crate::NodeId::new(65_536)?;
        for reason in [
            crate::Reason::StepperRange { id },
            crate::Reason::StepperMode { id },
            crate::Reason::StepperRevision { id },
        ] {
            let value = serde_json::to_value(&reason)?;
            assert_eq!(
                serde_json::from_value::<crate::Reason>(value.clone())?,
                reason
            );
            let mut extra = value;
            extra
                .as_object_mut()
                .ok_or("reason object")?
                .insert("extra".to_owned(), json!(true));
            assert!(serde_json::from_value::<crate::Reason>(extra).is_err());
        }
        Ok(())
    }
}

const _: () = assert!(size_of::<StepperProps>() <= 152);
