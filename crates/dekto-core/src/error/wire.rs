//! Serde mirror of the `error` wire shapes, compiled only with the `serde` feature: the
//! Rust test DSL and the oracle the production decoder is diffed against.
use super::{ApplyError, Reason, Resource};
use crate::NodeId;

fn decode_high_water<'de, D>(deserializer: D) -> Result<Option<NodeId>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    <NodeId as serde::Deserialize>::deserialize(deserializer).map(Some)
}

// Internally tagged derives also accept a sequence led by the tag, so decoding goes
// through these mirrors behind `MapOnly`; the public enums keep their derived
// serialization.
#[derive(serde::Deserialize)]
#[serde(tag = "code", rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum ReasonWire {
    MenuBar {
        root: NodeId,
        reason: crate::MenuBarError,
    },
    StatusItems {
        root: NodeId,
        reason: crate::StatusItemsError,
    },
    WindowTitle {
        root: NodeId,
    },
    Window {
        root: NodeId,
        reason: crate::WindowReason,
    },
    ScrollRequest {
        id: NodeId,
    },
    ListMetadata {
        id: NodeId,
    },
    ListRows {
        id: NodeId,
    },
    ListSelection {
        id: NodeId,
    },
    OutlineRow {
        id: NodeId,
    },
    Table {
        id: NodeId,
    },
    Toolbar {
        id: NodeId,
    },
    SplitRange {
        id: NodeId,
    },
    SplitRequest {
        id: NodeId,
    },
    StepperMode {
        id: NodeId,
    },
    StepperRevision {
        id: NodeId,
    },
    StepperRange {
        id: NodeId,
    },
    SliderMode {
        id: NodeId,
    },
    SliderRevision {
        id: NodeId,
    },
    SliderRange {
        id: NodeId,
    },
    ImageRequest {
        id: NodeId,
    },
    ImageSource {
        id: NodeId,
    },
    InputMode {
        id: NodeId,
    },
    InputText {
        id: NodeId,
    },
    InputRevision {
        id: NodeId,
    },
    Version {
        actual: u32,
        expected: u32,
    },
    Limit {
        resource: Resource,
        limit: usize,
        value: usize,
    },
    Id {
        id: NodeId,
        #[serde(default, deserialize_with = "decode_high_water")]
        high_water: Option<NodeId>,
    },
    Missing {
        id: NodeId,
    },
    Kind {
        id: NodeId,
    },
    Conflict {
        id: NodeId,
    },
    Attached {
        id: NodeId,
        parent: NodeId,
    },
    ChildKind {
        parent: NodeId,
        child: NodeId,
    },
    Cycle {
        parent: NodeId,
        child: NodeId,
    },
    NotChild {
        parent: NodeId,
        child: NodeId,
    },
    Revision,
}

impl From<crate::protocol::wire::MapOnly<ReasonWire>> for Reason {
    fn from(
        crate::protocol::wire::MapOnly(wire): crate::protocol::wire::MapOnly<ReasonWire>,
    ) -> Self {
        match wire {
            ReasonWire::MenuBar { root, reason } => Self::MenuBar { root, reason },
            ReasonWire::StatusItems { root, reason } => Self::StatusItems { root, reason },
            ReasonWire::WindowTitle { root } => Self::WindowTitle { root },
            ReasonWire::Window { root, reason } => Self::Window { root, reason },
            ReasonWire::ScrollRequest { id } => Self::ScrollRequest { id },
            ReasonWire::ListMetadata { id } => Self::ListMetadata { id },
            ReasonWire::ListRows { id } => Self::ListRows { id },
            ReasonWire::ListSelection { id } => Self::ListSelection { id },
            ReasonWire::OutlineRow { id } => Self::OutlineRow { id },
            ReasonWire::Table { id } => Self::Table { id },
            ReasonWire::Toolbar { id } => Self::Toolbar { id },
            ReasonWire::SplitRange { id } => Self::SplitRange { id },
            ReasonWire::SplitRequest { id } => Self::SplitRequest { id },
            ReasonWire::StepperMode { id } => Self::StepperMode { id },
            ReasonWire::StepperRevision { id } => Self::StepperRevision { id },
            ReasonWire::StepperRange { id } => Self::StepperRange { id },
            ReasonWire::SliderMode { id } => Self::SliderMode { id },
            ReasonWire::SliderRevision { id } => Self::SliderRevision { id },
            ReasonWire::SliderRange { id } => Self::SliderRange { id },
            ReasonWire::ImageRequest { id } => Self::ImageRequest { id },
            ReasonWire::ImageSource { id } => Self::ImageSource { id },
            ReasonWire::InputMode { id } => Self::InputMode { id },
            ReasonWire::InputText { id } => Self::InputText { id },
            ReasonWire::InputRevision { id } => Self::InputRevision { id },
            ReasonWire::Version { actual, expected } => Self::Version { actual, expected },
            ReasonWire::Limit {
                resource,
                limit,
                value,
            } => Self::Limit {
                resource,
                limit,
                value,
            },
            ReasonWire::Id { id, high_water } => Self::Id { id, high_water },
            ReasonWire::Missing { id } => Self::Missing { id },
            ReasonWire::Kind { id } => Self::Kind { id },
            ReasonWire::Conflict { id } => Self::Conflict { id },
            ReasonWire::Attached { id, parent } => Self::Attached { id, parent },
            ReasonWire::ChildKind { parent, child } => Self::ChildKind { parent, child },
            ReasonWire::Cycle { parent, child } => Self::Cycle { parent, child },
            ReasonWire::NotChild { parent, child } => Self::NotChild { parent, child },
            ReasonWire::Revision => Self::Revision,
        }
    }
}

#[derive(serde::Deserialize)]
#[serde(tag = "level", rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum ApplyErrorWire {
    Batch { reason: Reason },
    Op { op: usize, reason: Reason },
}

impl From<crate::protocol::wire::MapOnly<ApplyErrorWire>> for ApplyError {
    fn from(
        crate::protocol::wire::MapOnly(wire): crate::protocol::wire::MapOnly<ApplyErrorWire>,
    ) -> Self {
        match wire {
            ApplyErrorWire::Batch { reason } => Self::Batch { reason },
            ApplyErrorWire::Op { op, reason } => Self::Op { op, reason },
        }
    }
}
