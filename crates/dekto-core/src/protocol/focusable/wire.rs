//! The serde form of [`Focusable`], compiled only with the `serde` feature: a boolean or
//! `"keyboard"`, as the live decoder reads it.
use super::Focusable;

// A boolean keeps the bytes it had before `"keyboard"`.
impl serde::Serialize for Focusable {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::No => serializer.serialize_bool(false),
            Self::Keyboard => serializer.serialize_str("keyboard"),
            Self::Yes => serializer.serialize_bool(true),
        }
    }
}

impl<'de> serde::Deserialize<'de> for Focusable {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Visitor;

        impl serde::de::Visitor<'_> for Visitor {
            type Value = Focusable;

            fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                formatter.write_str("true, false or \"keyboard\"")
            }

            fn visit_bool<E: serde::de::Error>(self, value: bool) -> Result<Focusable, E> {
                Ok(value.into())
            }

            fn visit_str<E: serde::de::Error>(self, value: &str) -> Result<Focusable, E> {
                if value == "keyboard" {
                    Ok(Focusable::Keyboard)
                } else {
                    Err(E::invalid_value(serde::de::Unexpected::Str(value), &self))
                }
            }
        }

        deserializer.deserialize_any(Visitor)
    }
}
