//! Serde mirror of the font family wire shapes, compiled only with the `serde` feature: the
//! Rust test DSL and the oracle the production decoder is diffed against. A name decodes
//! from one JSON string by the family-name grammar; a declared set from an array of names,
//! already sorted by bytes and unique.
use super::{FamilyName, FontFamilies};

impl serde::Serialize for FamilyName {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.as_str())
    }
}

impl<'de> serde::Deserialize<'de> for FamilyName {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let name = <String as serde::Deserialize>::deserialize(deserializer)?;
        Self::new(&name).map_err(serde::de::Error::custom)
    }
}

impl serde::Serialize for FontFamilies {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_seq(self.as_slice())
    }
}

impl<'de> serde::Deserialize<'de> for FontFamilies {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let names = <Vec<FamilyName> as serde::Deserialize>::deserialize(deserializer)?;
        Self::new(names).map_err(serde::de::Error::custom)
    }
}
