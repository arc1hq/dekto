//! Serde mirror of the `host_api` wire shapes, compiled only with the `serde` feature: the
//! Rust test DSL and the oracle the production decoder is diffed against.
use super::{ClipboardOperation, ClipboardRequest, LinkOperation, LinkRequest};
use crate::NodeId;

#[derive(serde::Serialize, serde::Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum ClipboardWire {
    GetString { root: NodeId },
    SetString { root: NodeId, text: String },
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct LinkWire {
    root: NodeId,
    op: LinkOperation,
    url: String,
}

impl From<crate::protocol::wire::MapOnly<LinkWire>> for LinkRequest {
    fn from(
        crate::protocol::wire::MapOnly(wire): crate::protocol::wire::MapOnly<LinkWire>,
    ) -> Self {
        Self {
            root: wire.root,
            op: wire.op,
            url: wire.url,
        }
    }
}

impl From<crate::protocol::wire::MapOnly<ClipboardWire>> for ClipboardRequest {
    fn from(
        crate::protocol::wire::MapOnly(value): crate::protocol::wire::MapOnly<ClipboardWire>,
    ) -> Self {
        match value {
            ClipboardWire::GetString { root } => Self {
                root,
                operation: ClipboardOperation::GetString,
            },
            ClipboardWire::SetString { root, text } => Self {
                root,
                operation: ClipboardOperation::SetString { text },
            },
        }
    }
}

impl From<ClipboardRequest> for ClipboardWire {
    fn from(value: ClipboardRequest) -> Self {
        match value.operation {
            ClipboardOperation::GetString => Self::GetString { root: value.root },
            ClipboardOperation::SetString { text } => Self::SetString {
                root: value.root,
                text,
            },
        }
    }
}
