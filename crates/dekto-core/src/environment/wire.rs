//! Serde mirror of the `environment` wire shapes, compiled only with the `serde` feature: the
//! Rust test DSL and the oracle the production decoder is diffed against.
use super::{ColorScheme, EnvironmentSnapshot, Titlebar, WindowDimensions};
use crate::{Locale, NodeId};
use std::sync::Arc;

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct SnapshotWire {
    root: NodeId,
    revision: u64,
    #[serde(deserialize_with = "required_color_scheme")]
    color_scheme: Option<ColorScheme>,
    #[serde(deserialize_with = "crate::protocol::wire::map_only")]
    window: WindowDimensions,
    #[serde(deserialize_with = "crate::protocol::wire::map_only")]
    titlebar: Titlebar,
    #[serde(deserialize_with = "crate::protocol::wire::map_only")]
    locale: Locale,
}

impl From<crate::protocol::wire::MapOnly<SnapshotWire>> for EnvironmentSnapshot {
    fn from(
        crate::protocol::wire::MapOnly(wire): crate::protocol::wire::MapOnly<SnapshotWire>,
    ) -> Self {
        Self {
            root: wire.root,
            revision: wire.revision,
            color_scheme: wire.color_scheme,
            window: wire.window,
            titlebar: wire.titlebar,
            locale: Arc::new(wire.locale),
        }
    }
}

// The workspace serde has no `rc` feature; the shared value encodes as itself.
pub(super) fn serialize_locale<S: serde::Serializer>(
    locale: &Arc<Locale>,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    serde::Serialize::serialize(&**locale, serializer)
}

// A missing field differs from an explicit null service value.
fn required_color_scheme<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<ColorScheme>, D::Error> {
    serde::Deserialize::deserialize(deserializer)
}
