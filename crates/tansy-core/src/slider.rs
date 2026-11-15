use crate::{Patch, Props, ValueError};

/// Largest accepted magnitude of a slider number.
pub const MAX_SLIDER_NUMBER: f64 = 9_007_199_254_740_991.0;

/// Checks a finite, JavaScript-safe numeric magnitude.
///
/// # Errors
/// Rejects nonfinite values and magnitudes above 2^53−1.
pub fn validate_number(value: f64) -> Result<f64, ValueError> {
    if !value.is_finite() {
        return Err(ValueError::NonFinite { value });
    }
    if value.abs() > MAX_SLIDER_NUMBER {
        return Err(ValueError::Magnitude {
            value,
            bound: MAX_SLIDER_NUMBER,
        });
    }
    Ok(value)
}

/// Core-owned numeric value and monotonic revision, independent of the tree revision.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct SliderState {
    value: f64,
    revision: u64,
}

impl SliderState {
    /// Current snapped value.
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

    pub(crate) fn initial(props: &SliderProps) -> Self {
        Self {
            value: props.snap(props.value.or(props.default_value).unwrap_or(props.min)),
            revision: 0,
        }
    }

    // Value identity is exact: an epsilon would suppress legitimate continuous edits.
    #[allow(clippy::float_cmp)]
    pub(crate) fn set(&mut self, value: f64) -> Result<bool, crate::Reason> {
        if self.value == value {
            return Ok(false);
        }
        if self.revision == crate::MAX_ID {
            return Err(crate::Reason::Revision);
        }
        self.value = value;
        self.revision += 1;
        Ok(true)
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
pub struct SliderProps {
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
    /// Retained `disabled` declaration.
    pub disabled: bool,
    /// Retained `value_change` declaration.
    pub value_change: bool,
    /// Retained `slide` declaration.
    pub slide: bool,
    /// Retained `track_color` declaration.
    pub track_color: Option<crate::Color>,
    /// Retained `fill_color` declaration.
    pub fill_color: Option<crate::Color>,
    /// Retained `thumb_color` declaration.
    pub thumb_color: Option<crate::Color>,
    /// Native state; Tree resets this at creation and owns all subsequent mutations.
    pub state: SliderState,
}

impl Default for SliderProps {
    fn default() -> Self {
        Self {
            props: Props {
                focusable: true,
                ..Props::default()
            },
            min: 0.0,
            max: 1.0,
            step: 0.0,
            default_value: None,
            value: None,
            disabled: false,
            value_change: false,
            slide: false,
            track_color: None,
            fill_color: None,
            thumb_color: None,
            state: SliderState::default(),
        }
    }
}

impl SliderProps {
    /// Native track colour when no colour is declared.
    pub const DEFAULT_TRACK_COLOR: crate::Color = crate::Color {
        r: 200,
        g: 200,
        b: 200,
        a: 255,
    };

    /// Native filled-track colour when no colour is declared.
    pub const DEFAULT_FILL_COLOR: crate::Color = crate::Color {
        r: 0,
        g: 122,
        b: 255,
        a: 255,
    };

    /// Native thumb colour when no colour is declared.
    pub const DEFAULT_THUMB_COLOR: crate::Color = crate::Color {
        r: 255,
        g: 255,
        b: 255,
        a: 255,
    };

    /// Clamps and snaps to the nearest step from min; ties round upward and an
    /// off-step maximum is unreachable. Continuous subnormal steps cannot overflow.
    #[must_use]
    pub fn snap(&self, value: f64) -> f64 {
        let value = value.clamp(self.min, self.max);
        if self.step == 0.0 || self.min >= self.max {
            return value;
        }
        let quotient = (value - self.min) / self.step;
        if !quotient.is_finite() {
            return value;
        }
        let maximum_count = (self.max - self.min) / self.step;
        // Decimal steps can place an on-step maximum one rounding unit below an
        // integer quotient (0.3 / 0.1). Recover that endpoint without admitting a
        // genuinely off-step maximum such as 10 with step 3.
        let rounded_maximum = maximum_count.round();
        let last_step =
            if (maximum_count - rounded_maximum).abs() <= maximum_count.abs() * f64::EPSILON {
                rounded_maximum
            } else {
                maximum_count.floor()
            };
        let count = quotient.round().min(last_step);
        (self.min + count * self.step).clamp(self.min, self.max)
    }

    pub(crate) fn initialize(&mut self, id: crate::NodeId) -> Result<(), crate::Reason> {
        self.validate(id)?;
        self.state = SliderState::initial(self);
        Ok(())
    }

    pub(crate) fn validate(&self, id: crate::NodeId) -> Result<(), crate::Reason> {
        if [self.min, self.max, self.step]
            .into_iter()
            .chain(self.default_value)
            .chain(self.value)
            .any(|value| validate_number(value).is_err())
            || self.step < 0.0
            || self.max < self.min
        {
            return Err(crate::Reason::SliderRange { id });
        }
        if self.value.is_some() && self.default_value.is_some() {
            return Err(crate::Reason::SliderMode { id });
        }
        if self.props.scroll != crate::Scroll::None || self.props.list.is_some() {
            return Err(crate::Reason::Kind { id });
        }
        Ok(())
    }
}

/// Numeric patches shared by Slider and Stepper (Stepper's own flags live in `stepper`);
/// `default_value` is validated but never reinitializes state.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct SliderPatch {
    /// Stepper-only flags sharing the numeric patch allocation; non-Stepper targets reject them.
    pub stepper: Option<Box<crate::StepperPatch>>,
    /// Mounted sliders reject every non-keep value patch.
    pub value: Patch<f64>,
    /// Keep, reset or replace `min`.
    pub min: Patch<f64>,
    /// Keep, reset or replace `max`.
    pub max: Patch<f64>,
    /// Keep, reset or replace `step`.
    pub step: Patch<f64>,
    /// Keep, reset or replace `default_value`.
    pub default_value: Patch<f64>,
    /// Keep, reset or replace `disabled`.
    pub disabled: Patch<bool>,
    /// Keep, reset or replace `value_change`.
    pub value_change: Patch<bool>,
    /// Keep, reset or replace `slide`.
    pub slide: Patch<bool>,
    /// Keep, reset or replace `track_color`.
    pub track_color: Patch<crate::Color>,
    /// Keep, reset or replace `fill_color`.
    pub fill_color: Patch<crate::Color>,
    /// Keep, reset or replace `thumb_color`.
    pub thumb_color: Patch<crate::Color>,
}

impl SliderPatch {
    /// Whether no slider declaration is touched.
    #[must_use]
    pub fn is_keep(&self) -> bool {
        *self == Self::default()
    }
}

/// Validated numeric snapshot; sync survives coalescing only when both inputs sync.
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(
    feature = "serde",
    serde(try_from = "crate::protocol::MapOnly<ChangeWire>", into = "ChangeWire")
)]
pub struct ValueChange {
    value: f64,
    revision: u64,
    sync: bool,
}

// Validated finite numbers are reflexive; NaN can never enter this type.
impl Eq for ValueChange {}

impl ValueChange {
    /// Validates the number and safe-integer revision.
    ///
    /// # Errors
    /// Rejects unsafe numeric magnitudes, nonfinite values and exhausted revisions.
    pub fn new(value: f64, revision: u64) -> Result<Self, ValueError> {
        validate_number(value)?;
        if revision > crate::MAX_ID {
            return Err(ValueError::EditRevision {
                value: revision,
                maximum: crate::MAX_ID,
            });
        }
        Ok(Self {
            value,
            revision,
            sync: false,
        })
    }

    /// Snapshot value.
    #[must_use]
    pub const fn value(&self) -> f64 {
        self.value
    }

    /// Native revision.
    #[must_use]
    pub const fn revision(&self) -> u64 {
        self.revision
    }

    /// Whether this only synchronizes native state.
    #[must_use]
    pub const fn sync(&self) -> bool {
        self.sync
    }

    /// Marks a synchronization snapshot.
    #[must_use]
    pub const fn with_sync(mut self, sync: bool) -> Self {
        self.sync = sync;
        self
    }

    /// Replaces an older snapshot, preserving any user-driven change indication.
    #[must_use]
    pub const fn coalesce(self, newer: Self) -> Self {
        Self {
            sync: self.sync && newer.sync,
            ..newer
        }
    }
}

#[cfg(feature = "serde")]
#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct ChangeWire {
    value: f64,
    revision: u64,
    sync: bool,
}

#[cfg(feature = "serde")]
impl TryFrom<crate::protocol::MapOnly<ChangeWire>> for ValueChange {
    type Error = ValueError;
    fn try_from(
        crate::protocol::MapOnly(wire): crate::protocol::MapOnly<ChangeWire>,
    ) -> Result<Self, Self::Error> {
        Ok(Self::new(wire.value, wire.revision)?.with_sync(wire.sync))
    }
}

#[cfg(feature = "serde")]
impl From<ValueChange> for ChangeWire {
    fn from(change: ValueChange) -> Self {
        Self {
            value: change.value,
            revision: change.revision,
            sync: change.sync,
        }
    }
}

#[cfg(feature = "serde")]
mod wire {
    use super::SliderProps;
    use crate::{Overlay, Props};
    #[derive(serde::Serialize, serde::Deserialize)]
    #[serde(deny_unknown_fields)]
    // Common and slider flags can vary independently.
    #[allow(clippy::struct_excessive_bools)]
    pub(super) struct Wire {
        #[serde(default)]
        style: crate::StyleStorage,
        #[serde(default)]
        hover_style: Overlay,
        #[serde(default)]
        pressed_style: Overlay,
        #[serde(default)]
        focus_style: Overlay,
        #[serde(default)]
        press: bool,
        #[serde(default = "focusable_default")]
        focusable: bool,
        #[serde(default)]
        hidden: bool,
        #[serde(
            default,
            skip_serializing_if = "Option::is_none",
            deserialize_with = "crate::accessibility::decode_declaration"
        )]
        accessibility: Option<Box<crate::Accessibility>>,
        #[serde(default, deserialize_with = "decode_min")]
        min: f64,
        #[serde(default = "max_default", deserialize_with = "decode_max")]
        max: f64,
        #[serde(default, deserialize_with = "decode_step")]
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
        #[serde(default)]
        disabled: bool,
        #[serde(default)]
        value_change: bool,
        #[serde(default)]
        slide: bool,
        #[serde(
            default,
            skip_serializing_if = "Option::is_none",
            deserialize_with = "present"
        )]
        track_color: Option<crate::Color>,
        #[serde(
            default,
            skip_serializing_if = "Option::is_none",
            deserialize_with = "present"
        )]
        fill_color: Option<crate::Color>,
        #[serde(
            default,
            skip_serializing_if = "Option::is_none",
            deserialize_with = "present"
        )]
        thumb_color: Option<crate::Color>,
    }

    fn focusable_default() -> bool {
        true
    }
    fn max_default() -> f64 {
        1.0
    }
    fn decode_min<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<f64, D::Error> {
        let value = <f64 as serde::Deserialize>::deserialize(deserializer)?;
        super::validate_number(value).map_err(serde::de::Error::custom)?;
        Ok(value)
    }
    fn decode_max<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<f64, D::Error> {
        let value = <f64 as serde::Deserialize>::deserialize(deserializer)?;
        super::validate_number(value).map_err(serde::de::Error::custom)?;
        Ok(value)
    }
    fn decode_step<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<f64, D::Error> {
        let value = <f64 as serde::Deserialize>::deserialize(deserializer)?;
        super::validate_number(value).map_err(serde::de::Error::custom)?;
        if value < 0.0 {
            return Err(serde::de::Error::custom("step must be nonnegative"));
        }
        Ok(value)
    }
    fn decode_optional_number<'de, D: serde::Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Option<f64>, D::Error> {
        decode_min(deserializer).map(Some)
    }
    fn present<'de, D: serde::Deserializer<'de>, T: serde::Deserialize<'de>>(
        deserializer: D,
    ) -> Result<Option<T>, D::Error> {
        T::deserialize(deserializer).map(Some)
    }

    impl From<crate::protocol::MapOnly<Wire>> for SliderProps {
        fn from(crate::protocol::MapOnly(wire): crate::protocol::MapOnly<Wire>) -> Self {
            Self {
                props: Props {
                    style: wire.style,
                    hover_style: wire.hover_style,
                    pressed_style: wire.pressed_style,
                    focus_style: wire.focus_style,
                    press: wire.press,
                    focusable: wire.focusable,
                    hidden: wire.hidden,
                    accessibility: wire.accessibility,
                    ..Props::default()
                },
                min: wire.min,
                max: wire.max,
                step: wire.step,
                default_value: wire.default_value,
                value: wire.value,
                disabled: wire.disabled,
                value_change: wire.value_change,
                slide: wire.slide,
                track_color: wire.track_color,
                fill_color: wire.fill_color,
                thumb_color: wire.thumb_color,
                state: super::SliderState::default(),
            }
        }
    }
    impl From<SliderProps> for Wire {
        fn from(slider: SliderProps) -> Self {
            Self {
                style: slider.props.style,
                hover_style: slider.props.hover_style,
                pressed_style: slider.props.pressed_style,
                focus_style: slider.props.focus_style,
                press: slider.props.press,
                focusable: slider.props.focusable,
                hidden: slider.props.hidden,
                accessibility: slider.props.accessibility,
                min: slider.min,
                max: slider.max,
                step: slider.step,
                default_value: slider.default_value,
                value: slider.value,
                disabled: slider.disabled,
                value_change: slider.value_change,
                slide: slider.slide,
                track_color: slider.track_color,
                fill_color: slider.fill_color,
                thumb_color: slider.thumb_color,
            }
        }
    }
}

#[cfg(feature = "serde")]
#[derive(Clone, serde::Serialize, serde::Deserialize)]
#[serde(untagged)]
pub(crate) enum DefaultValue {
    Text(String),
    Number(SliderNumber),
}

#[cfg(feature = "serde")]
#[derive(Clone, serde::Serialize, serde::Deserialize)]
#[serde(try_from = "f64", into = "f64")]
pub(crate) struct SliderNumber(pub(crate) f64);

#[cfg(feature = "serde")]
impl TryFrom<f64> for SliderNumber {
    type Error = ValueError;
    fn try_from(value: f64) -> Result<Self, Self::Error> {
        validate_number(value).map(Self)
    }
}

#[cfg(feature = "serde")]
impl From<SliderNumber> for f64 {
    fn from(value: SliderNumber) -> Self {
        value.0
    }
}

#[cfg(feature = "serde")]
#[derive(Clone, serde::Serialize, serde::Deserialize)]
#[serde(try_from = "f64", into = "f64")]
pub(crate) struct StepNumber(pub(crate) f64);

#[cfg(feature = "serde")]
impl TryFrom<f64> for StepNumber {
    type Error = ValueError;
    fn try_from(value: f64) -> Result<Self, Self::Error> {
        validate_number(value)?;
        if value < 0.0 {
            return Err(ValueError::BelowMinimum {
                value,
                minimum: 0.0,
            });
        }
        Ok(Self(value))
    }
}

#[cfg(feature = "serde")]
impl From<StepNumber> for f64 {
    fn from(value: StepNumber) -> Self {
        value.0
    }
}

#[cfg(feature = "serde")]
impl<T: Into<f64>> Patch<T> {
    pub(crate) fn map_number(self) -> Patch<f64> {
        match self {
            Self::Keep => Patch::Keep,
            Self::Reset => Patch::Reset,
            Self::Set(value) => Patch::Set(value.into()),
        }
    }
}

#[cfg(feature = "serde")]
impl Patch<f64> {
    pub(crate) fn into_number<T: NumberWire>(self) -> Patch<T> {
        match self {
            Self::Keep => Patch::Keep,
            Self::Reset => Patch::Reset,
            Self::Set(value) => Patch::Set(T::from_number(value)),
        }
    }
}

#[cfg(feature = "serde")]
impl NumberWire for SliderNumber {
    fn from_number(value: f64) -> Self {
        Self(value)
    }
}

#[cfg(feature = "serde")]
impl NumberWire for StepNumber {
    fn from_number(value: f64) -> Self {
        Self(value)
    }
}

#[cfg(feature = "serde")]
pub(crate) trait NumberWire {
    fn from_number(value: f64) -> Self;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exhausted_revision_refuses_changed_value_atomically() {
        let mut state = SliderState {
            value: 0.0,
            revision: crate::MAX_ID,
        };
        let before = state;
        assert_eq!(state.set(1.0), Err(crate::Reason::Revision));
        assert_eq!(state, before);
        assert_eq!(state.set(0.0), Ok(false));
        assert_eq!(state, before);
    }
}
