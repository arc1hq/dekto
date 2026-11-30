//! The visibility rule that layout and native traversal share: a node is concealed when
//! its props hide it, its layer is closed, or native state conceals it.
use super::props;
use tansy_core::{NodeRef, Props};

pub(super) fn layer_closed(props: &Props) -> bool {
    match props.layer.as_deref() {
        Some(tansy_core::Layer::Modal(modal)) => !modal.open,
        Some(tansy_core::Layer::Sheet(sheet)) => !sheet.open,
        _ => false,
    }
}

/// Visibility shared by layout and native traversal; collapse is inert outside a split.
pub(super) fn concealed(node: NodeRef<'_>) -> bool {
    props(node).is_some_and(|props| props.hidden || layer_closed(props))
        || node.natively_concealed()
}
