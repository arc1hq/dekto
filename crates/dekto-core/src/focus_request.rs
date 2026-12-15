//! The `focus` op: one request to focus or blur an element (CTL-1).
use crate::NodeId;

/// One accepted request to give the focus of its window to an element, or to take it from
/// that element. Never retained. A batch may carry any number of them, also for one
/// element: core keeps their op order, and a consumer folds them in that order into one
/// result per window. Core checks that the target exists and is an element with props; it
/// does not know whether the target can take focus, so naming one that cannot is no error.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(deny_unknown_fields))]
pub struct FocusRequest {
    /// Target identity, checked when the op runs.
    pub id: NodeId,
    /// True asks for focus. False drops focus if this element has it when the request's
    /// turn comes.
    pub focused: bool,
}
