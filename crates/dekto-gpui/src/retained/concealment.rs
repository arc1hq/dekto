//! The visibility rule that layout and native traversal share: a node is concealed when
//! its props hide it, its layer is closed, or native state conceals it.
use super::{Renderer, props};
use dekto_core::{ChangeSet, NodeRef, Props, Tree};

pub(super) fn layer_closed(props: &Props) -> bool {
    match props.layer.as_deref() {
        Some(dekto_core::Layer::Modal(modal)) => !modal.open,
        Some(dekto_core::Layer::Sheet(sheet)) => !sheet.open,
        _ => false,
    }
}

/// Visibility shared by layout and native traversal; collapse is inert outside a split.
pub(super) fn concealed(node: NodeRef<'_>) -> bool {
    props(node).is_some_and(|props| props.hidden || layer_closed(props))
        || node.natively_concealed()
}

/// Whether a commit that leaves the root's layers alone may still have changed whether
/// a popover anchor shows: a destroy, a hide, a move, a collapse command, or a `split`
/// or `split_pane` declaration (whose change bit outline and table declarations share).
/// O(live changes).
pub(super) fn anchors_may_change(changes: &ChangeSet) -> bool {
    !changes.destroyed.is_empty()
        || !changes.split_requests.is_empty()
        || changes
            .live
            .iter()
            .any(|change| change.hidden || change.parent || change.split())
}

impl Renderer {
    /// Brings popovers and focus in step after native state concealed or revealed nodes
    /// outside a commit (a divider drag, a toolbar overflow decision), once the concealed
    /// nodes' own derived state is synced. Popovers are revalidated in layer order as a
    /// commit does: one `request_close` per valid-to-invalid transition, and an anchor
    /// shown again re-arms its popover. Focus then returns from a blocking popover that stopped drawing, and
    /// a focus target that is no longer eligible is cleared. A path that hands focus on
    /// itself does so before calling this. O(popovers) anchor walks, none without
    /// popovers; called on a change of concealment, never per frame.
    pub(super) fn after_native_concealment(&mut self, tree: &Tree) {
        if !self.layers.popovers.is_empty() {
            self.validate_popovers(tree);
            self.settle_modal_focus(tree);
        }
        if self.focus.target.is_some_and(|id| !self.eligible(tree, id)) {
            self.change_focus(tree, None, false);
        }
        self.a11y_dirty = true;
    }
}
