//! A JSON value tree that keeps every object entry, so duplicate keys stay visible.
//!
//! `serde_json::Value` keeps only the last of two equal keys, which would let a manifest
//! mean different things to two parsers. Numbers keep their parsed kind: only a plain
//! non-negative integer becomes [`Json::Unsigned`]; `serde_json` bounds nesting depth.

use std::fmt;

use serde::Deserialize;
use serde::de::{self, MapAccess, SeqAccess, Visitor};

/// One parsed JSON value.
#[derive(Debug)]
pub(crate) enum Json {
    Null,
    Bool,
    Unsigned(u64),
    /// A negative integer or a number with a fraction or exponent, or out of `u64` range.
    OtherNumber,
    String(String),
    Array(Vec<Json>),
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

    fn visit_bool<E: de::Error>(self, _value: bool) -> Result<Json, E> {
        Ok(Json::Bool)
    }

    fn visit_u64<E: de::Error>(self, value: u64) -> Result<Json, E> {
        Ok(Json::Unsigned(value))
    }

    fn visit_i64<E: de::Error>(self, _value: i64) -> Result<Json, E> {
        Ok(Json::OtherNumber)
    }

    fn visit_f64<E: de::Error>(self, _value: f64) -> Result<Json, E> {
        Ok(Json::OtherNumber)
    }

    fn visit_str<E: de::Error>(self, value: &str) -> Result<Json, E> {
        Ok(Json::String(value.to_owned()))
    }

    fn visit_string<E: de::Error>(self, value: String) -> Result<Json, E> {
        Ok(Json::String(value))
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut sequence: A) -> Result<Json, A::Error> {
        let mut items = Vec::new();
        while let Some(item) = sequence.next_element()? {
            items.push(item);
        }
        Ok(Json::Array(items))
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
pub(crate) fn parse(bytes: &[u8]) -> Result<Json, serde_json::Error> {
    serde_json::from_slice(bytes)
}

/// Why an object's keys are not exactly the expected ones; `F` names fields for the caller.
#[derive(Debug, Clone, Copy)]
pub(crate) enum KeyProblem<F> {
    /// The object names one key twice.
    Duplicate { object: F },
    /// The object has a key that is not expected.
    Unknown { object: F },
    /// An expected key is absent.
    Missing { field: F },
}

/// One expected key's value, if present, and whether its object had an unknown key.
pub(crate) struct Slot<F> {
    value: Option<Json>,
    object: F,
    object_has_unknown: bool,
}

impl<F: Copy> Slot<F> {
    /// The value, once the object is known to have no unknown key.
    pub(crate) fn value(self, field: F) -> Result<Json, KeyProblem<F>> {
        self.check_known()?;
        self.take(field)
    }

    /// The value, whatever else the object holds.
    pub(crate) fn take(self, field: F) -> Result<Json, KeyProblem<F>> {
        self.value.ok_or(KeyProblem::Missing { field })
    }

    /// Fails as an unknown key of the slot's object when the key is present: for a key that
    /// only another format of the object defines.
    pub(crate) fn refuse(&self) -> Result<(), KeyProblem<F>> {
        if self.value.is_some() {
            return Err(KeyProblem::Unknown {
                object: self.object,
            });
        }
        Ok(())
    }

    /// Fails when the slot's object had a key that is not expected.
    pub(crate) fn check_known(&self) -> Result<(), KeyProblem<F>> {
        if self.object_has_unknown {
            return Err(KeyProblem::Unknown {
                object: self.object,
            });
        }
        Ok(())
    }
}

/// Splits an object's entries into one slot per expected key; a duplicate key rejects at
/// once, an unknown key rejects when a slot's value is first taken. Linear in the entries.
pub(crate) fn keys<const N: usize, F: Copy>(
    entries: Vec<(String, Json)>,
    names: [&str; N],
    object: F,
) -> Result<[Slot<F>; N], KeyProblem<F>> {
    let mut values: [Option<Json>; N] = std::array::from_fn(|_| None);
    let mut unknown = false;
    for (key, value) in entries {
        match names
            .iter()
            .zip(values.iter_mut())
            .find_map(|(name, slot)| (*name == key).then_some(slot))
        {
            Some(slot @ None) => *slot = Some(value),
            Some(Some(_)) => return Err(KeyProblem::Duplicate { object }),
            None => unknown = true,
        }
    }
    Ok(values.map(|value| Slot {
        value,
        object,
        object_has_unknown: unknown,
    }))
}
