//! Serde mirror of the `accessibility` wire shapes, compiled only with the `serde` feature: the
//! Rust test DSL and the oracle the production decoder is diffed against.
use super::{
    AccessibilityRole, AccessibilityText, AccessibilityValue, Checked,
    MAX_ACCESSIBILITY_TEXT_BYTES, canonical,
};
use crate::protocol::wire::MapOnly;

/// Decodes a present `accessibility` field into its canonical form. `null` fails,
/// because `Accessibility` only decodes from an object.
pub(crate) fn decode_declaration<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<Box<super::Accessibility>>, D::Error> {
    let declaration: super::Accessibility = serde::Deserialize::deserialize(deserializer)?;
    Ok(canonical(Some(Box::new(declaration))))
}

#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Accessibility {
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "present"
    )]
    role: Option<AccessibilityRole>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "present"
    )]
    live: Option<super::AccessibilityLive>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        serialize_with = "serialize_text",
        deserialize_with = "deserialize_text"
    )]
    label: Option<AccessibilityText>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        serialize_with = "serialize_text",
        deserialize_with = "deserialize_text"
    )]
    hint: Option<AccessibilityText>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        serialize_with = "serialize_text",
        deserialize_with = "deserialize_text"
    )]
    tooltip: Option<AccessibilityText>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "present"
    )]
    value: Option<MapOnly<Value>>,
    #[serde(default, skip_serializing_if = "is_false")]
    hidden: bool,
    #[serde(default, skip_serializing_if = "super::AccessibilityState::is_empty")]
    state: super::AccessibilityState,
}

/// An absent `text` is allowed so later keys can stand alone; with no other key the
/// object is empty and equals an absent value.
#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Value {
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        serialize_with = "serialize_text",
        deserialize_with = "deserialize_text"
    )]
    text: Option<AccessibilityText>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "present"
    )]
    now: Option<f64>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "present"
    )]
    min: Option<f64>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "present"
    )]
    max: Option<f64>,
}

#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct State {
    #[serde(default, skip_serializing_if = "is_false")]
    disabled: bool,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "present"
    )]
    selected: Option<bool>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        serialize_with = "serialize_checked",
        deserialize_with = "deserialize_checked"
    )]
    checked: Option<Checked>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "present"
    )]
    expanded: Option<bool>,
    #[serde(default, skip_serializing_if = "is_false")]
    busy: bool,
}

#[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "serde passes skipped fields by reference"
)]
fn is_false(value: &bool) -> bool {
    !*value
}

/// A present field; unlike a plain `Option` field, `null` fails.
fn present<'de, D: serde::Deserializer<'de>, T: serde::Deserialize<'de>>(
    deserializer: D,
) -> Result<Option<T>, D::Error> {
    T::deserialize(deserializer).map(Some)
}

#[expect(clippy::ref_option, reason = "serde passes the field by reference")]
fn serialize_text<S: serde::Serializer>(
    text: &Option<AccessibilityText>,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    serializer.serialize_str(text.as_ref().map_or("", AccessibilityText::as_str))
}

/// Checks the length before copying, then maps the empty string to absent.
fn deserialize_text<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<AccessibilityText>, D::Error> {
    struct Bounded;

    impl serde::de::Visitor<'_> for Bounded {
        type Value = Option<AccessibilityText>;

        fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            formatter.write_str("a string of at most 4096 UTF-8 bytes")
        }

        fn visit_str<E: serde::de::Error>(self, value: &str) -> Result<Self::Value, E> {
            if value.len() > MAX_ACCESSIBILITY_TEXT_BYTES {
                return Err(E::custom("accessibility text exceeds 4096 bytes"));
            }
            AccessibilityText::new(value.to_owned()).map_err(E::custom)
        }
    }

    deserializer.deserialize_str(Bounded)
}

#[expect(
    clippy::ref_option,
    clippy::trivially_copy_pass_by_ref,
    reason = "serde passes the field by reference"
)]
fn serialize_checked<S: serde::Serializer>(
    checked: &Option<Checked>,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    match checked {
        Some(Checked::Mixed) => serializer.serialize_str("mixed"),
        Some(Checked::True) => serializer.serialize_bool(true),
        Some(Checked::False) | None => serializer.serialize_bool(false),
    }
}

fn deserialize_checked<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<Checked>, D::Error> {
    struct CheckedVisitor;

    impl serde::de::Visitor<'_> for CheckedVisitor {
        type Value = Option<Checked>;

        fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            formatter.write_str("true, false or \"mixed\"")
        }

        fn visit_bool<E: serde::de::Error>(self, value: bool) -> Result<Self::Value, E> {
            Ok(Some(if value { Checked::True } else { Checked::False }))
        }

        fn visit_str<E: serde::de::Error>(self, value: &str) -> Result<Self::Value, E> {
            if value == "mixed" {
                Ok(Some(Checked::Mixed))
            } else {
                Err(E::invalid_value(serde::de::Unexpected::Str(value), &self))
            }
        }
    }

    deserializer.deserialize_any(CheckedVisitor)
}

impl TryFrom<MapOnly<Accessibility>> for super::Accessibility {
    type Error = super::AccessibilityValueError;

    fn try_from(MapOnly(wire): MapOnly<Accessibility>) -> Result<Self, Self::Error> {
        Ok(Self {
            role: wire.role,
            live: wire.live,
            label: wire.label,
            hint: wire.hint,
            tooltip: wire.tooltip,
            value: wire
                .value
                .map(|MapOnly(value)| {
                    AccessibilityValue::new(value.text, value.now, value.min, value.max)
                })
                .transpose()?
                .flatten(),
            hidden: wire.hidden,
            state: wire.state,
        })
    }
}

impl From<super::Accessibility> for MapOnly<Accessibility> {
    fn from(declaration: super::Accessibility) -> Self {
        MapOnly(Accessibility {
            role: declaration.role,
            live: declaration.live,
            label: declaration.label,
            hint: declaration.hint,
            tooltip: declaration.tooltip,
            value: declaration.value.map(|value| {
                MapOnly(Value {
                    now: value.now(),
                    min: value.min(),
                    max: value.max(),
                    text: value.text,
                })
            }),
            hidden: declaration.hidden,
            state: declaration.state,
        })
    }
}

impl From<MapOnly<State>> for super::AccessibilityState {
    fn from(MapOnly(wire): MapOnly<State>) -> Self {
        Self {
            disabled: wire.disabled,
            selected: wire.selected,
            checked: wire.checked,
            expanded: wire.expanded,
            busy: wire.busy,
        }
    }
}

impl From<super::AccessibilityState> for MapOnly<State> {
    fn from(state: super::AccessibilityState) -> Self {
        MapOnly(State {
            disabled: state.disabled,
            selected: state.selected,
            checked: state.checked,
            expanded: state.expanded,
            busy: state.busy,
        })
    }
}
