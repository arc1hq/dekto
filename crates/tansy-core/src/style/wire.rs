//! Serde-only `style` helpers, compiled only with the `serde` feature: the `MapOnly`
//! conversions and the null check and field diagnostic the `style!` macro's per-field
//! decoders use.
use super::{Overlay, Style, StyleStorage};

impl From<crate::protocol::wire::MapOnly<Style>> for Overlay {
    fn from(crate::protocol::wire::MapOnly(style): crate::protocol::wire::MapOnly<Style>) -> Self {
        Self::new(style)
    }
}

pub(super) fn non_null<'de, D, T>(deserializer: D) -> Result<Option<T>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: serde::Deserialize<'de>,
{
    T::deserialize(deserializer).map(Some)
}

// serde's error trait accepts Display rather than a structured path. Keep field
// and source separate until that final formatting boundary.
pub(super) struct FieldDiagnostic<Error> {
    pub(super) field: &'static str,
    pub(super) source: Error,
}

impl<Error: std::fmt::Display> std::fmt::Display for FieldDiagnostic<Error> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "{}: {}", self.field, self.source)
    }
}

impl From<crate::protocol::wire::MapOnly<Style>> for StyleStorage {
    fn from(crate::protocol::wire::MapOnly(style): crate::protocol::wire::MapOnly<Style>) -> Self {
        style.into()
    }
}
