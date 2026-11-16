use crate::NodeId;

/// Closed resource budget catalogue, encoded with stable snake-case codes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "snake_case"))]
pub enum Resource {
    /// Entries in one list metadata table.
    ListMetadataEntries,
    /// Submitted metadata entries, including replacements.
    BatchListMetadataEntries,
    /// Retained metadata entry budget.
    TotalListMetadataEntries,
    /// Bytes in one image source.
    ImageBytes,
    /// Source bytes carried by a batch.
    BatchImageBytes,
    /// Source bytes retained in the tree.
    TotalImageBytes,
    /// Root-relative nesting depth.
    Depth,
    /// Retained nodes.
    Nodes,
    /// Operations in a commit.
    Ops,
    /// Bytes in one raw string.
    TextBytes,
    /// Retained raw bytes.
    TotalTextBytes,
    /// Raw bytes carried by a commit.
    BatchTextBytes,
    /// Children of one split View.
    SplitPanes,
}

impl std::fmt::Display for Resource {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(match self {
            Self::ListMetadataEntries => "list_metadata_entries",
            Self::BatchListMetadataEntries => "batch_list_metadata_entries",
            Self::TotalListMetadataEntries => "total_list_metadata_entries",
            Self::ImageBytes => "image_bytes",
            Self::BatchImageBytes => "batch_image_bytes",
            Self::TotalImageBytes => "total_image_bytes",
            Self::Depth => "depth",
            Self::Nodes => "nodes",
            Self::Ops => "ops",
            Self::TextBytes => "text_bytes",
            Self::TotalTextBytes => "total_text_bytes",
            Self::BatchTextBytes => "batch_text_bytes",
            Self::SplitPanes => "split_panes",
        })
    }
}

/// Stable application failure codes and diagnostic payloads. Decode failures are separate.
/// Decodes from an object only, never from a sequence led by its `code`.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(
    feature = "serde",
    serde(
        tag = "code",
        rename_all = "snake_case",
        from = "crate::protocol::MapOnly<ReasonWire>"
    )
)]
pub enum Reason {
    /// Menu declaration constraint violation.
    #[error("menu bar at {root:?}: {reason}")]
    MenuBar {
        /// Native root identity.
        root: NodeId,
        /// Stable declaration constraint.
        reason: crate::MenuBarError,
    },
    /// Window title is oversized, contains controls, or resets with an edited indicator.
    #[error("invalid window title at {root:?}")]
    WindowTitle {
        /// Native root identity.
        root: NodeId,
    },
    /// Duplicate request or invalid final list target or row.
    #[error("invalid scroll request at {id:?}")]
    ScrollRequest {
        /// Rejected target identity.
        id: NodeId,
    },
    /// Final list metadata/count mismatch.
    #[error("invalid list metadata at {id:?}")]
    ListMetadata {
        /// Rejected list.
        id: NodeId,
    },
    /// Invalid windowed rows revision, splice, run or final child binding.
    #[error("invalid list rows at {id:?}")]
    ListRows {
        /// Rejected list.
        id: NodeId,
    },
    /// Invalid list-selection request or final row-space binding.
    #[error("invalid list selection at {id:?}")]
    ListSelection {
        /// Rejected list.
        id: NodeId,
    },
    /// At batch end, a live `outline_row` View is not a direct child of an outline list;
    /// names the smallest such ID.
    #[error("invalid outline row at {id:?}")]
    OutlineRow {
        /// Rejected wrapper.
        id: NodeId,
    },
    /// At batch end, a live `table` View does not have exactly one row-split header
    /// and one vertical fixed-extent non-outline list body among its direct children;
    /// names the smallest such ID.
    #[error("invalid table shape at {id:?}")]
    Table {
        /// Rejected table.
        id: NodeId,
    },
    /// A `split_pane` declaration's `max` is below its `min`.
    #[error("invalid split pane range at {id:?}")]
    SplitRange {
        /// Rejected pane.
        id: NodeId,
    },
    /// A second `set_split_pane` for one pane in one batch.
    #[error("duplicate split pane request at {id:?}")]
    SplitRequest {
        /// Rejected pane.
        id: NodeId,
    },
    /// Controlled/uncontrolled and numeric/date stepper modes cannot change.
    #[error("invalid stepper mode at {id:?}")]
    StepperMode {
        /// Rejected stepper.
        id: NodeId,
    },
    /// Stepper request revision is ahead, duplicated or exhausted.
    #[error("invalid stepper revision at {id:?}")]
    StepperRevision {
        /// Rejected stepper.
        id: NodeId,
    },
    /// Stepper maximum is below its minimum.
    #[error("invalid stepper range at {id:?}")]
    StepperRange {
        /// Rejected stepper.
        id: NodeId,
    },
    /// Controlled slider mode cannot change.
    #[error("invalid slider mode at {id:?}")]
    SliderMode {
        /// Rejected slider.
        id: NodeId,
    },
    /// Slider request revision is ahead, duplicated or exhausted.
    #[error("invalid slider revision at {id:?}")]
    SliderRevision {
        /// Rejected slider.
        id: NodeId,
    },
    /// Slider maximum is below its minimum.
    #[error("invalid slider range at {id:?}")]
    SliderRange {
        /// Rejected slider.
        id: NodeId,
    },
    /// Request decreased or changed source reused the committed request identity.
    #[error("image request reused at {id:?}")]
    ImageRequest {
        /// Rejected node.
        id: NodeId,
    },
    /// Required image source cannot be reset.
    #[error("image source reset at {id:?}")]
    ImageSource {
        /// Rejected node.
        id: NodeId,
    },
    /// The input's mode does not allow the operation: a create with both a controlled
    /// `value` and a non-empty `default_value`, a `value` patch on a mounted input, or
    /// `set_input_state` on an uncontrolled input.
    #[error("input mode does not allow this operation at {id:?}")]
    InputMode {
        /// Input identity whose mode was rejected.
        id: NodeId,
    },
    /// Input text or selection violates single-line, UTF-16 length or scalar-boundary
    /// constraints.
    #[error("invalid input text or selection at {id:?}")]
    InputText {
        /// Input identity whose declaration or state request was rejected.
        id: NodeId,
    },
    /// `set_input_state` names an edit revision the input has not reached, is the
    /// second request for that input in one batch, or would advance an exhausted
    /// edit revision.
    #[error("invalid input edit revision at {id:?}")]
    InputRevision {
        /// Input identity whose request was rejected.
        id: NodeId,
    },
    /// Unsupported contract version.
    #[error("version {actual}, expected {expected}")]
    Version {
        /// Received version.
        actual: u32,
        /// Supported version.
        expected: u32,
    },
    /// Resource budget exceeded before mutation.
    #[error("{resource}: {value} exceeds {limit}")]
    Limit {
        /// Budget name from the protocol catalogue.
        resource: Resource,
        /// Maximum permitted value.
        limit: usize,
        /// Attempted value.
        value: usize,
    },
    /// Allocation is reserved, duplicate, or below the high-water mark.
    #[error("invalid allocation {id:?}, high water {high_water:?}")]
    Id {
        /// Attempted identity.
        id: NodeId,
        /// Last accepted JS allocation.
        #[cfg_attr(feature = "serde", serde(skip_serializing_if = "Option::is_none"))]
        high_water: Option<NodeId>,
    },
    /// Referenced node does not exist.
    #[error("missing {id:?}")]
    Missing {
        /// Absent identity.
        id: NodeId,
    },
    /// Target content does not support the operation.
    #[error("wrong kind at {id:?}")]
    Kind {
        /// Target identity.
        id: NodeId,
    },
    /// A View cannot combine list with non-none scroll, nor split with either.
    #[error("list, scroll or split conflict at {id:?}")]
    Conflict {
        /// Conflicting View identity.
        id: NodeId,
    },
    /// Structural mutation requires a detached subtree.
    #[error("{id:?} attached to {parent:?}")]
    Attached {
        /// Attached target.
        id: NodeId,
        /// Current parent.
        parent: NodeId,
    },
    /// Pair violates the parent/child matrix.
    #[error("illegal child {child:?} of {parent:?}")]
    ChildKind {
        /// Requested parent.
        parent: NodeId,
        /// Requested child.
        child: NodeId,
    },
    /// Attachment would create a cycle.
    #[error("cycle attaching {child:?} to {parent:?}")]
    Cycle {
        /// Requested parent.
        parent: NodeId,
        /// Requested child.
        child: NodeId,
    },
    /// Removal target or insertion anchor is not a direct child.
    #[error("{child:?} is not a child of {parent:?}")]
    NotChild {
        /// Requested parent.
        parent: NodeId,
        /// Child or insertion anchor.
        child: NodeId,
    },
    /// Revision cannot advance without wrapping.
    #[error("revision exhausted")]
    Revision,
}

#[cfg(feature = "serde")]
fn decode_high_water<'de, D>(deserializer: D) -> Result<Option<NodeId>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    <NodeId as serde::Deserialize>::deserialize(deserializer).map(Some)
}

/// Failed commit; enum variants distinguish batch and sequential-op failures. Decodes
/// from an object only, never from a sequence led by its `level`.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(
    feature = "serde",
    serde(
        tag = "level",
        rename_all = "snake_case",
        from = "crate::protocol::MapOnly<ApplyErrorWire>"
    )
)]
pub enum ApplyError {
    /// Failure before operations execute.
    #[error("batch: {reason}")]
    Batch {
        /// Stable wire code plus context.
        reason: Reason,
    },
    /// First failed operation; all earlier mutations have been undone.
    #[error("op {op}: {reason}")]
    Op {
        /// Zero-based operation index.
        op: usize,
        /// Stable wire code plus context.
        reason: Reason,
    },
}

// Internally tagged derives also accept a sequence led by the tag, so decoding goes
// through these private mirrors behind `MapOnly`; the public enums keep their derived
// serialization.
#[cfg(feature = "serde")]
#[derive(serde::Deserialize)]
#[serde(tag = "code", rename_all = "snake_case", deny_unknown_fields)]
enum ReasonWire {
    MenuBar {
        root: NodeId,
        reason: crate::MenuBarError,
    },
    WindowTitle {
        root: NodeId,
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

#[cfg(feature = "serde")]
impl From<crate::protocol::MapOnly<ReasonWire>> for Reason {
    fn from(crate::protocol::MapOnly(wire): crate::protocol::MapOnly<ReasonWire>) -> Self {
        match wire {
            ReasonWire::MenuBar { root, reason } => Self::MenuBar { root, reason },
            ReasonWire::WindowTitle { root } => Self::WindowTitle { root },
            ReasonWire::ScrollRequest { id } => Self::ScrollRequest { id },
            ReasonWire::ListMetadata { id } => Self::ListMetadata { id },
            ReasonWire::ListRows { id } => Self::ListRows { id },
            ReasonWire::ListSelection { id } => Self::ListSelection { id },
            ReasonWire::OutlineRow { id } => Self::OutlineRow { id },
            ReasonWire::Table { id } => Self::Table { id },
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

#[cfg(feature = "serde")]
#[derive(serde::Deserialize)]
#[serde(tag = "level", rename_all = "snake_case", deny_unknown_fields)]
enum ApplyErrorWire {
    Batch { reason: Reason },
    Op { op: usize, reason: Reason },
}

#[cfg(feature = "serde")]
impl From<crate::protocol::MapOnly<ApplyErrorWire>> for ApplyError {
    fn from(crate::protocol::MapOnly(wire): crate::protocol::MapOnly<ApplyErrorWire>) -> Self {
        match wire {
            ApplyErrorWire::Batch { reason } => Self::Batch { reason },
            ApplyErrorWire::Op { op, reason } => Self::Op { op, reason },
        }
    }
}
