//! Where a List that can be reordered leaves what is beside it (prs-1): the real React
//! bundle in the real engine, laid out by the production renderer.
use super::{TestResult, options, single_session, test_app};
use crate::Outcome;
use dekto_core::{AccessibilityLive, Kind, NodeId, NodeKind, NodeRef, Tree};
use dekto_gpui::headless::{Headless, PaintedBounds};
use dekto_js::Output;
use std::{error::Error, sync::mpsc, time::Duration};

/// The lists `reorder_layout.js` renders.
const LISTS: usize = 7;

/// Views that announce to assistive technology, and every other view, in creation order.
fn views(tree: &Tree) -> (Vec<NodeId>, Vec<NodeId>) {
    let announces = |node: &NodeRef<'_>| match node.kind() {
        NodeKind::Element(Kind::View(props)) => props
            .accessibility
            .as_ref()
            .is_some_and(|declared| declared.live == Some(AccessibilityLive::Polite)),
        _ => false,
    };
    let mut nodes: Vec<_> = tree
        .nodes()
        .filter(|node| matches!(node.kind(), NodeKind::Element(Kind::View(_))))
        .collect();
    nodes.sort_by_key(|node| node.id());
    let (regions, others): (Vec<_>, Vec<_>) = nodes.into_iter().partition(announces);
    let ids = |nodes: Vec<NodeRef<'_>>| nodes.into_iter().map(NodeRef::id).collect();
    (ids(regions), ids(others))
}

/// What `reorder_layout.js` mounted and painted.
struct Painted {
    /// How many views announce to assistive technology.
    regions: usize,
    /// The box of every other view, in creation order.
    boxes: Vec<Option<PaintedBounds>>,
}

/// Runs `reorder_layout.js` with its lists reorderable or not.
fn painted(source: &str, reorders: bool) -> Result<Painted, Box<dyn Error>> {
    let mut native = Headless::new()?;
    let mut session = single_session();
    let (submitted, batches) = mpsc::channel();
    let handler = session.output_handler(native.handle());
    session.start_with_output(
        options(&format!("globalThis.reorders = {reorders};\n{source}")),
        native.handle(),
        move |output| {
            let batch = matches!(output, Output::Batch(_));
            handler(output);
            if batch {
                let _ = submitted.send(());
            }
        },
    );
    // Failure watchdog only; channel delivery establishes ordering.
    batches.recv_timeout(Duration::from_secs(20))?;
    native.apply_next()?;
    let (regions, others) = native.inspect(views);
    let boxes = others
        .into_iter()
        .map(|node| native.painted_bounds(node))
        .collect();
    assert_eq!(session.finish(Ok(())), Outcome::Success);
    Ok(Painted {
        regions: regions.len(),
        boxes,
    })
}

#[test]
fn a_list_that_can_be_reordered_moves_nothing_beside_it() -> TestResult {
    let source = test_app::bundle("reorder_layout.js")?;
    let fixed = painted(&source, false)?;
    assert_eq!(fixed.regions, 0);
    assert!(fixed.boxes.iter().flatten().count() > LISTS);
    let reorderable = painted(&source, true)?;
    assert_eq!(reorderable.regions, LISTS);
    assert_eq!(reorderable.boxes.len(), fixed.boxes.len());
    for (view, (reorderable, fixed)) in reorderable.boxes.iter().zip(&fixed.boxes).enumerate() {
        assert_eq!(reorderable, fixed, "view {view}");
    }
    Ok(())
}
