use crate::{Patch, Props, ValueError};

#[cfg(feature = "serde")]
pub(crate) mod wire;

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

    #[expect(
        clippy::float_cmp,
        reason = "value identity is exact: an epsilon would suppress legitimate continuous edits"
    )]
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
    serde(
        from = "crate::protocol::wire::MapOnly<wire::Wire>",
        into = "wire::Wire"
    )
)]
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
    pub track_color: Option<crate::ColorValue>,
    /// Retained `fill_color` declaration.
    pub fill_color: Option<crate::ColorValue>,
    /// Retained `thumb_color` declaration.
    pub thumb_color: Option<crate::ColorValue>,
    /// Native state; Tree resets this at creation and owns all subsequent mutations.
    pub state: SliderState,
}

impl Default for SliderProps {
    fn default() -> Self {
        Self {
            props: Props {
                focusable: crate::Focusable::Yes,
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
    /// Native track colour when no colour is declared: `NSSlider`'s, black at 25/255 in Light
    /// and white at 25/255 in Dark (hue-5d's offscreen probe), 230 on white and 52 on the
    /// dark window's 30.
    pub const DEFAULT_TRACK_COLOR: crate::ColorValue = crate::ColorValue::Pair {
        light: crate::Color {
            r: 0,
            g: 0,
            b: 0,
            a: 25,
        },
        dark: crate::Color {
            r: 255,
            g: 255,
            b: 255,
            a: 25,
        },
    };

    /// Native filled-track colour when no colour is declared: the person's accent (HUE-1).
    pub const DEFAULT_FILL_COLOR: crate::ColorValue =
        crate::ColorValue::System(crate::SystemColor::Accent);

    /// Native thumb colour when no colour is declared.
    pub const DEFAULT_THUMB_COLOR: crate::ColorValue = crate::ColorValue::Rgba(crate::Color {
        r: 255,
        g: 255,
        b: 255,
        a: 255,
    });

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
    pub track_color: Patch<crate::ColorValue>,
    /// Keep, reset or replace `fill_color`.
    pub fill_color: Patch<crate::ColorValue>,
    /// Keep, reset or replace `thumb_color`.
    pub thumb_color: Patch<crate::ColorValue>,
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
    serde(
        try_from = "crate::protocol::wire::MapOnly<wire::ChangeWire>",
        into = "wire::ChangeWire"
    )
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
