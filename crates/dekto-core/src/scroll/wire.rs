//! Serde mirror of the `scroll` wire shapes, compiled only with the `serde` feature: the
//! Rust test DSL and the oracle the production decoder is diffed against.
use super::{IndexTarget, ListScroll, ScrollError, ScrollOffset, ScrollTarget};
use crate::{MAX_LIST_COUNT, NodeId};

#[derive(serde::Serialize, serde::Deserialize)]
#[serde(untagged, deny_unknown_fields)]
pub(super) enum ScrollListWire {
    Index {
        id: NodeId,
        index: f64,
        #[serde(default)]
        view_position: f64,
        #[serde(default)]
        view_offset: f64,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        animated: bool,
    },
    Offset {
        id: NodeId,
        offset: f64,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        animated: bool,
    },
    End {
        id: NodeId,
        end: bool,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        animated: bool,
    },
}

impl TryFrom<ScrollListWire> for ListScroll {
    type Error = ScrollError;

    fn try_from(wire: ScrollListWire) -> Result<Self, Self::Error> {
        Ok(match wire {
            ScrollListWire::Index {
                id,
                index,
                view_position,
                view_offset,
                animated,
            } => {
                if !index.is_finite()
                    || index.fract() != 0.0
                    || !(0.0..f64::from(MAX_LIST_COUNT)).contains(&index)
                {
                    return Err(ScrollError::Row);
                }
                #[expect(
                    clippy::cast_possible_truncation,
                    clippy::cast_sign_loss,
                    reason = "the finite integer was checked against the u32 subset above"
                )]
                let row = index as u32;
                Self {
                    id,
                    target: ScrollTarget::Index(IndexTarget::new(row, view_position, view_offset)?),
                    animated,
                }
            }
            ScrollListWire::Offset {
                id,
                offset,
                animated,
            } => Self {
                id,
                target: ScrollTarget::Offset(ScrollOffset::new(offset)?),
                animated,
            },
            ScrollListWire::End {
                id,
                end: true,
                animated,
            } => Self {
                id,
                target: ScrollTarget::End,
                animated,
            },
            ScrollListWire::End { end: false, .. } => return Err(ScrollError::End),
        })
    }
}

impl From<ListScroll> for ScrollListWire {
    fn from(request: ListScroll) -> Self {
        match request.target {
            ScrollTarget::Index(target) => Self::Index {
                id: request.id,
                index: f64::from(target.row()),
                view_position: target.view_position(),
                view_offset: target.view_offset(),
                animated: request.animated,
            },
            ScrollTarget::Offset(offset) => Self::Offset {
                id: request.id,
                offset: offset.get(),
                animated: request.animated,
            },
            ScrollTarget::End => Self::End {
                id: request.id,
                end: true,
                animated: request.animated,
            },
        }
    }
}
