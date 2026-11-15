use crate::{Patch, Props};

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
}

impl Default for StepperProps {
    fn default() -> Self {
        Self {
            props: Props {
                focusable: true,
                ..Props::default()
            },
            min: 0.0,
            max: 59.0,
            step: 1.0,
            default_value: None,
            value: None,
            wraps: true,
            autorepeat: true,
            disabled: false,
            value_change: false,
        }
    }
}

/// Stepper-only flags in the flat patch envelope. Shared numeric fields remain in
/// `PropsPatch::slider`; the target kind validates its own step rule at apply.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct StepperPatch {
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
        #[serde(default, deserialize_with = "decode_number")]
        min: f64,
        #[serde(default = "max_default", deserialize_with = "decode_number")]
        max: f64,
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

    fn max_default() -> f64 {
        59.0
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
                min: wire.min,
                max: wire.max,
                step: wire.step,
                default_value: wire.default_value,
                value: wire.value,
                wraps: wire.wraps,
                autorepeat: wire.autorepeat,
                disabled: wire.disabled,
                value_change: wire.value_change,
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
                min: stepper.min,
                max: stepper.max,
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
