//! Serde mirror of the `slider` wire shapes, compiled only with the `serde` feature: the
//! Rust test DSL and the oracle the production decoder is diffed against.
use super::{SliderProps, ValueChange, validate_number};
use crate::{Overlay, Patch, Props, ValueError};

#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct ChangeWire {
    value: f64,
    revision: u64,
    sync: bool,
}

impl TryFrom<crate::protocol::wire::MapOnly<ChangeWire>> for ValueChange {
    type Error = ValueError;
    fn try_from(
        crate::protocol::wire::MapOnly(wire): crate::protocol::wire::MapOnly<ChangeWire>,
    ) -> Result<Self, Self::Error> {
        Ok(Self::new(wire.value, wire.revision)?.with_sync(wire.sync))
    }
}

impl From<ValueChange> for ChangeWire {
    fn from(change: ValueChange) -> Self {
        Self {
            value: change.value,
            revision: change.revision,
            sync: change.sync,
        }
    }
}

#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "common and slider flags can vary independently"
)]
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
    focusable: crate::Focusable,
    #[serde(default)]
    hidden: bool,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "crate::accessibility::wire::decode_declaration"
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
    track_color: Option<crate::ColorValue>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "present"
    )]
    fill_color: Option<crate::ColorValue>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "present"
    )]
    thumb_color: Option<crate::ColorValue>,
}

fn focusable_default() -> crate::Focusable {
    crate::Focusable::Yes
}

fn max_default() -> f64 {
    1.0
}

fn decode_min<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<f64, D::Error> {
    let value = <f64 as serde::Deserialize>::deserialize(deserializer)?;
    validate_number(value).map_err(serde::de::Error::custom)?;
    Ok(value)
}

fn decode_max<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<f64, D::Error> {
    let value = <f64 as serde::Deserialize>::deserialize(deserializer)?;
    validate_number(value).map_err(serde::de::Error::custom)?;
    Ok(value)
}

fn decode_step<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<f64, D::Error> {
    let value = <f64 as serde::Deserialize>::deserialize(deserializer)?;
    validate_number(value).map_err(serde::de::Error::custom)?;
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

impl From<crate::protocol::wire::MapOnly<Wire>> for SliderProps {
    fn from(crate::protocol::wire::MapOnly(wire): crate::protocol::wire::MapOnly<Wire>) -> Self {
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

#[derive(Clone, serde::Serialize, serde::Deserialize)]
#[serde(untagged)]
pub(crate) enum DefaultValue {
    Text(String),
    Number(SliderNumber),
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
#[serde(try_from = "f64", into = "f64")]
pub(crate) struct SliderNumber(pub(crate) f64);

impl TryFrom<f64> for SliderNumber {
    type Error = ValueError;
    fn try_from(value: f64) -> Result<Self, Self::Error> {
        validate_number(value).map(Self)
    }
}

impl From<SliderNumber> for f64 {
    fn from(value: SliderNumber) -> Self {
        value.0
    }
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
#[serde(try_from = "f64", into = "f64")]
pub(crate) struct StepNumber(pub(crate) f64);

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

impl From<StepNumber> for f64 {
    fn from(value: StepNumber) -> Self {
        value.0
    }
}

impl<T: Into<f64>> Patch<T> {
    pub(crate) fn map_number(self) -> Patch<f64> {
        match self {
            Self::Keep => Patch::Keep,
            Self::Reset => Patch::Reset,
            Self::Set(value) => Patch::Set(value.into()),
        }
    }
}

impl Patch<f64> {
    pub(crate) fn into_number<T: NumberWire>(self) -> Patch<T> {
        match self {
            Self::Keep => Patch::Keep,
            Self::Reset => Patch::Reset,
            Self::Set(value) => Patch::Set(T::from_number(value)),
        }
    }
}

impl NumberWire for SliderNumber {
    fn from_number(value: f64) -> Self {
        Self(value)
    }
}

impl NumberWire for StepNumber {
    fn from_number(value: f64) -> Self {
        Self(value)
    }
}

pub(crate) trait NumberWire {
    fn from_number(value: f64) -> Self;
}
