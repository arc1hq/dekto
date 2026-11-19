use crate::protocol::{FocusGroup, FocusGroupActivation, FocusGroupError, FocusGroupOrientation};

#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::protocol) struct Wire {
    #[serde(default)]
    orientation: FocusGroupOrientation,
    #[serde(default = "wrap_default")]
    wrap: bool,
    #[serde(default)]
    activation: FocusGroupActivation,
    // `present` makes an explicit null a decode error rather than absence.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "super::present"
    )]
    columns: Option<u16>,
}

const fn wrap_default() -> bool {
    true
}

impl TryFrom<super::MapOnly<Wire>> for FocusGroup {
    type Error = FocusGroupError;

    fn try_from(super::MapOnly(wire): super::MapOnly<Wire>) -> Result<Self, Self::Error> {
        let group = Self::new(wire.orientation, wire.wrap, wire.activation);
        match wire.columns {
            Some(columns) => group.with_columns(columns),
            None => Ok(group),
        }
    }
}

impl From<FocusGroup> for Wire {
    fn from(group: FocusGroup) -> Self {
        Self {
            orientation: group.orientation(),
            wrap: group.wrap(),
            activation: group.activation(),
            columns: group.columns().map(std::num::NonZeroU16::get),
        }
    }
}
