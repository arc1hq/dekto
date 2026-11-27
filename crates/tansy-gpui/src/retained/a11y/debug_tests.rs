//! Test-only accessors for the accessibility snapshot.

use super::{ActionTarget, Snapshot, tests};
use crate::retained::Renderer;
use gpui::{
    Bounds, Pixels,
    accesskit::{self, Node},
};
use tansy_core::{NodeId, Tree};

impl Renderer {
    /// Physical snapshot bounds for checking the shared paint geometry in native tests.
    pub(crate) fn accessibility_bounds(
        &self,
        tree: &Tree,
        node: NodeId,
        viewport: Bounds<Pixels>,
        scale: f32,
    ) -> Option<accesskit::Rect> {
        self.accessibility_node(tree, node, viewport, scale)
            .and_then(|node| node.bounds())
    }

    /// A fresh snapshot as the host emits it: a Window root (`AccessKit` id 0) over the
    /// host Group (id 1) that holds the published roots; Tansy ids map unchanged.
    pub(crate) fn accessibility_update(
        &self,
        tree: &Tree,
        viewport: Bounds<Pixels>,
        scale: f32,
    ) -> accesskit::TreeUpdate {
        tests::update(Snapshot::build(tree, self, viewport, scale))
    }

    /// The node the cached snapshot holds for `target`, as quiet frames publish it.
    pub(crate) fn cached_accessibility_node(&self, target: ActionTarget) -> Option<Node> {
        self.a11y_cache
            .snapshot
            .as_ref()?
            .entries
            .iter()
            .find(|entry| entry.target == target)
            .map(|entry| entry.node.clone())
    }

    /// The node a fresh snapshot publishes for `node`, if it publishes one.
    pub(crate) fn accessibility_node(
        &self,
        tree: &Tree,
        node: NodeId,
        viewport: Bounds<Pixels>,
        scale: f32,
    ) -> Option<Node> {
        Snapshot::build(tree, self, viewport, scale)
            .entries
            .into_iter()
            .find(|entry| entry.id == node)
            .map(|entry| entry.node)
    }
}
