//! A JSON value tree that keeps every object entry, so a duplicate key stays visible:
//! `serde_json::Value` keeps only the last of two equal keys. The rules are those of
//! dekto-updates' tree for `latest.json`, whose module is private to that crate; this one
//! keeps a number's and a boolean's value, because a window's size and `menuBarApp` need
//! them. `serde_json` bounds the nesting depth.

use super::{LaunchError, LaunchObject};
use serde::Deserialize;
use serde::de::{self, MapAccess, SeqAccess, Visitor};
use std::fmt;

/// One parsed JSON value; what a launch setting never is keeps no contents.
#[derive(Debug)]
pub(super) enum Json {
    Null,
    Bool(bool),
    Number(serde_json::Number),
    String(String),
    Array,
    /// Entries in document order, duplicates kept.
    Object(Vec<(String, Json)>),
}

impl<'de> Deserialize<'de> for Json {
    fn deserialize<D: de::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer.deserialize_any(JsonVisitor)
    }
}

struct JsonVisitor;

impl<'de> Visitor<'de> for JsonVisitor {
    type Value = Json;

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("a JSON value")
    }

    fn visit_unit<E: de::Error>(self) -> Result<Json, E> {
        Ok(Json::Null)
    }

    fn visit_bool<E: de::Error>(self, value: bool) -> Result<Json, E> {
        Ok(Json::Bool(value))
    }

    fn visit_u64<E: de::Error>(self, value: u64) -> Result<Json, E> {
        Ok(Json::Number(value.into()))
    }

    fn visit_i64<E: de::Error>(self, value: i64) -> Result<Json, E> {
        Ok(Json::Number(value.into()))
    }

    fn visit_f64<E: de::Error>(self, value: f64) -> Result<Json, E> {
        // JSON text has no infinity or NaN, and serde_json refuses a number it cannot hold.
        serde_json::Number::from_f64(value)
            .map(Json::Number)
            .ok_or_else(|| E::custom("a number that is not finite"))
    }

    fn visit_str<E: de::Error>(self, value: &str) -> Result<Json, E> {
        Ok(Json::String(value.to_owned()))
    }

    fn visit_string<E: de::Error>(self, value: String) -> Result<Json, E> {
        Ok(Json::String(value))
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut sequence: A) -> Result<Json, A::Error> {
        while sequence.next_element::<Json>()?.is_some() {}
        Ok(Json::Array)
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Json, A::Error> {
        let mut entries = Vec::new();
        while let Some(entry) = map.next_entry()? {
            entries.push(entry);
        }
        Ok(Json::Object(entries))
    }
}

/// Parses one JSON document; trailing non-whitespace is an error.
pub(super) fn parse(text: &str) -> Result<Json, serde_json::Error> {
    serde_json::from_str(text)
}

/// An object's values for its expected keys, in their order, and whether it had another.
pub(super) struct Keys<const N: usize> {
    pub(super) values: [Option<Json>; N],
    pub(super) unknown: bool,
}

/// Splits `object`'s entries into one value per name; a duplicate key rejects, and the
/// caller decides when an unknown one does. Linear in the entries.
pub(super) fn keys<const N: usize>(
    entries: Vec<(String, Json)>,
    names: [&str; N],
    object: LaunchObject,
) -> Result<Keys<N>, LaunchError> {
    let mut values: [Option<Json>; N] = std::array::from_fn(|_| None);
    let mut unknown = false;
    for (key, value) in entries {
        match names
            .iter()
            .zip(values.iter_mut())
            .find_map(|(name, slot)| (*name == key).then_some(slot))
        {
            Some(slot @ None) => *slot = Some(value),
            Some(Some(_)) => return Err(LaunchError::DuplicateKey { object }),
            None => unknown = true,
        }
    }
    Ok(Keys { values, unknown })
}
