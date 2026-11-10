//! Bounds observation for the legacy oracle. A probe element shares its child's layout
//! ID, so wrapping changes no geometry, and records the bounds GPUI prepaints it with.
use super::*;
use gpui::{
    AnyElement, App, Element, ElementId, GlobalElementId, InspectorElementId, IntoElement,
    LayoutId, Pixels, Window,
};
use std::collections::HashMap;

thread_local! {
    static RECORDED: RefCell<HashMap<NodeId, Bounds<Pixels>>> = RefCell::new(HashMap::new());
}

/// Bounds the legacy renderer gave `node` in its latest frame on this thread.
pub(super) fn legacy(node: NodeId) -> Option<Bounds<Pixels>> {
    RECORDED.with(|recorded| recorded.borrow().get(&node).copied())
}

pub(super) fn observe(element: AnyElement, node: NodeId) -> AnyElement {
    Probe { element, node }.into_any_element()
}

pub(super) fn begin_frame() {
    RECORDED.with(|recorded| recorded.borrow_mut().clear());
}

struct Probe {
    element: AnyElement,
    node: NodeId,
}

impl Element for Probe {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        (self.element.request_layout(window, cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        (): &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        RECORDED.with(|recorded| recorded.borrow_mut().insert(self.node, bounds));
        self.element.prepaint(window, cx);
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        (): &mut (),
        (): &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        self.element.paint(window, cx);
    }
}
