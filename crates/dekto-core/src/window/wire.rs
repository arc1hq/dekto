//! Serde mirror of the `window` wire shapes, compiled only with the `serde` feature: the
//! Rust test DSL and the oracle the production decoder is diffed against. Every shape is
//! exact: unknown keys, `null` for an optional field and sequences are refused.
use super::{TitlebarHeight, WindowExtent, WindowSpec, WindowTitlebar};
use crate::protocol::wire::{MapOnly, present};

const fn yes() -> bool {
    true
}

#[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "serde's skip_serializing_if passes the field by reference"
)]
fn is_true(value: &bool) -> bool {
    *value
}

fn is_standard(titlebar: &WindowTitlebar) -> bool {
    *titlebar == WindowTitlebar::Standard
}

#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct WindowSpecWire {
    width: WindowExtent,
    height: WindowExtent,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    min_width: Option<WindowExtent>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    min_height: Option<WindowExtent>,
    #[serde(default = "yes", skip_serializing_if = "is_true")]
    resizable: bool,
    #[serde(default = "yes", skip_serializing_if = "is_true")]
    closable: bool,
    #[serde(default, skip_serializing_if = "is_standard")]
    titlebar: WindowTitlebar,
}

impl From<MapOnly<WindowSpecWire>> for WindowSpec {
    fn from(MapOnly(wire): MapOnly<WindowSpecWire>) -> Self {
        Self {
            width: wire.width,
            height: wire.height,
            min_width: wire.min_width,
            min_height: wire.min_height,
            resizable: wire.resizable,
            closable: wire.closable,
            titlebar: wire.titlebar,
        }
    }
}

impl From<WindowSpec> for WindowSpecWire {
    fn from(spec: WindowSpec) -> Self {
        Self {
            width: spec.width,
            height: spec.height,
            min_width: spec.min_width,
            min_height: spec.min_height,
            resizable: spec.resizable,
            closable: spec.closable,
            titlebar: spec.titlebar,
        }
    }
}

#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct TransparentWire {
    height: TitlebarHeight,
}

/// `"standard"` or `{"transparent":{"height":H}}`, and nothing else: serde's externally
/// tagged derive would also take `{"standard":null}` and a sequence for the height.
pub(super) enum TitlebarWire {
    Standard,
    Transparent(TitlebarHeight),
}

impl From<WindowTitlebar> for TitlebarWire {
    fn from(titlebar: WindowTitlebar) -> Self {
        match titlebar {
            WindowTitlebar::Standard => Self::Standard,
            WindowTitlebar::Transparent { height } => Self::Transparent(height),
        }
    }
}

impl From<TitlebarWire> for WindowTitlebar {
    fn from(wire: TitlebarWire) -> Self {
        match wire {
            TitlebarWire::Standard => Self::Standard,
            TitlebarWire::Transparent(height) => Self::Transparent { height },
        }
    }
}

impl serde::Serialize for TitlebarWire {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeMap;
        match self {
            Self::Standard => serializer.serialize_str("standard"),
            Self::Transparent(height) => {
                let mut map = serializer.serialize_map(Some(1))?;
                map.serialize_entry("transparent", &TransparentWire { height: *height })?;
                map.end()
            }
        }
    }
}

impl<'de> serde::Deserialize<'de> for TitlebarWire {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Visitor;

        impl<'de> serde::de::Visitor<'de> for Visitor {
            type Value = TitlebarWire;

            fn expecting(&self, formatter: &mut std::fmt::Formatter) -> std::fmt::Result {
                formatter.write_str(r#""standard" or {"transparent":{"height":H}}"#)
            }

            fn visit_str<E: serde::de::Error>(self, value: &str) -> Result<Self::Value, E> {
                if value == "standard" {
                    Ok(TitlebarWire::Standard)
                } else {
                    Err(E::unknown_variant(value, &["standard"]))
                }
            }

            fn visit_map<A: serde::de::MapAccess<'de>>(
                self,
                mut map: A,
            ) -> Result<Self::Value, A::Error> {
                use serde::de::Error;
                let Some(key) = map.next_key::<String>()? else {
                    return Err(A::Error::missing_field("transparent"));
                };
                if key != "transparent" {
                    return Err(A::Error::unknown_field(&key, &["transparent"]));
                }
                let MapOnly(TransparentWire { height }) = map.next_value()?;
                if let Some(extra) = map.next_key::<String>()? {
                    return Err(A::Error::unknown_field(&extra, &["transparent"]));
                }
                Ok(TitlebarWire::Transparent(height))
            }
        }

        deserializer.deserialize_any(Visitor)
    }
}
