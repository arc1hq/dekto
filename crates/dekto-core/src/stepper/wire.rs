//! Serde mirror of the `stepper` wire shapes, compiled only with the `serde` feature: the
//! Rust test DSL and the oracle the production decoder is diffed against.
use super::{DateMode, StepperProps};
use crate::{Overlay, Props};

pub(super) fn date_arrows_default() -> bool {
    true
}

impl<'de> serde::Deserialize<'de> for DateMode {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(serde::Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Wire {
            #[serde(default = "date_arrows_default")]
            arrows: bool,
        }
        let crate::protocol::wire::MapOnly(wire) = serde::Deserialize::deserialize(deserializer)?;
        let wire: Wire = wire;
        Ok(Self {
            arrows: wire.arrows,
        })
    }
}

#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "common and stepper flags can vary independently"
)]
pub(super) struct Wire {
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "decode_date"
    )]
    date: Option<Box<DateMode>>,
    #[serde(default)]
    style: crate::StyleStorage,
    #[serde(default)]
    hover_style: Overlay,
    #[serde(default)]
    pressed_style: Overlay,
    #[serde(default)]
    focus_style: Overlay,
    #[serde(default = "focusable_default")]
    focusable: crate::Focusable,
    #[serde(default)]
    hidden: bool,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "crate::accessibility::wire::decode_declaration"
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

fn focusable_default() -> crate::Focusable {
    crate::Focusable::Yes
}

fn true_default() -> bool {
    true
}

fn decode_date<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<Box<DateMode>>, D::Error> {
    <crate::protocol::wire::MapOnly<DateMode> as serde::Deserialize>::deserialize(deserializer)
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

impl From<crate::protocol::wire::MapOnly<Wire>> for StepperProps {
    fn from(crate::protocol::wire::MapOnly(wire): crate::protocol::wire::MapOnly<Wire>) -> Self {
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
