use crate::NodeId;

#[cfg(feature = "serde")]
mod wire;

wire_enum! {
    /// Closed resource budget catalogue, encoded with stable snake-case codes.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum Resource {
        /// Entries in one list metadata table.
        ListMetadataEntries = "list_metadata_entries",
        /// Submitted metadata entries, including replacements.
        BatchListMetadataEntries = "batch_list_metadata_entries",
        /// Retained metadata entry budget.
        TotalListMetadataEntries = "total_list_metadata_entries",
        /// Bytes in one image source.
        ImageBytes = "image_bytes",
        /// Source bytes carried by a batch.
        BatchImageBytes = "batch_image_bytes",
        /// Source bytes retained in the tree.
        TotalImageBytes = "total_image_bytes",
        /// Root-relative nesting depth.
        Depth = "depth",
        /// Retained nodes.
        Nodes = "nodes",
        /// Operations in a commit.
        Ops = "ops",
        /// Bytes in one raw string.
        TextBytes = "text_bytes",
        /// Retained raw bytes.
        TotalTextBytes = "total_text_bytes",
        /// Raw bytes carried by a commit.
        BatchTextBytes = "batch_text_bytes",
        /// Children of one split View.
        SplitPanes = "split_panes",
        /// Children of one toolbar bar View (v58).
        ToolbarChildren = "toolbar_children",
        /// Open windows, the startup window included (MW-1).
        Windows = "windows",
    }
}

/// Writes the resource's wire spelling.
impl std::fmt::Display for Resource {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(crate::WireEnum::as_wire(*self))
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
        from = "crate::protocol::wire::MapOnly<wire::ReasonWire>"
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
    /// Status item declaration constraint violation (TRAY-1).
    #[error("status items at {root:?}: {reason}")]
    StatusItems {
        /// Native root identity.
        root: NodeId,
        /// Stable declaration constraint.
        reason: crate::StatusItemsError,
    },
    /// Window title is oversized, contains controls, or resets with an edited indicator.
    #[error("invalid window title at {root:?}")]
    WindowTitle {
        /// Native root identity.
        root: NodeId,
    },
    /// `open_window` or `close_window` refused for a reason only windows have (MW-1).
    #[error("window {root:?}: {reason}")]
    Window {
        /// The window root the op named.
        root: NodeId,
        /// Stable refusal reason.
        reason: crate::WindowReason,
    },
    /// A second scroll request for one target, or a final target that cannot serve its
    /// request: neither a list nor a View with exactly one scroll axis, an index past the
    /// rows or on a View without a list, or an animated request to a list (CTL-1).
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
    /// At batch end, a live toolbar `bar` View has more than one direct child declaring
    /// `overflow`; names the smallest such bar (v58).
    #[error("invalid toolbar shape at {id:?}")]
    Toolbar {
        /// Rejected bar.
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
    /// Allocation is reserved, duplicate, or below the high-water mark. For
    /// `open_window` the identity is a window root and the mark is the window
    /// high-water (MW-1).
    #[error("invalid allocation {id:?}, high water {high_water:?}")]
    Id {
        /// Attempted identity.
        id: NodeId,
        /// Last accepted JS allocation of the same kind: the last created node, or for
        /// `open_window` the last window root it opened; absent before the first.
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
    /// A View cannot combine list with non-none scroll, nor split with either, nor table
    /// with any of the three, nor a toolbar bar with any of the four or a layer.
    #[error("list, scroll, split, table, toolbar or layer conflict at {id:?}")]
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

/// Failed commit; enum variants distinguish batch and sequential-op failures. Decodes
/// from an object only, never from a sequence led by its `level`.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(
    feature = "serde",
    serde(
        tag = "level",
        rename_all = "snake_case",
        from = "crate::protocol::wire::MapOnly<wire::ApplyErrorWire>"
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
