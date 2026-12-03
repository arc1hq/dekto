//! Split dividers as synthetic `Splitter` nodes. Each divider between two in-flow
//! panes publishes once, between those panes in the split's children, with its
//! position from the content start as its value and the positions a drag could reach
//! without collapsing either pane as its range. Grips publish nothing: their collapsed
//! pane is concealed, and apps restore it with their own toggle.
use super::{
    Entry, Index, Realized, Snapshot, Work,
    actions::{ActionTarget, Actions},
    physical_bounds,
};
use crate::retained::{
    Renderer,
    layout::Origin,
    split::{self, DividerSemantics},
};
use dekto_core::{Direction, NodeId, Tree};
use gpui::{
    Bounds, Pixels,
    accesskit::{Node, Orientation, Role},
};
use std::collections::HashMap;

/// One divider queued under the published ancestor of its split's panes.
#[derive(Clone, Copy)]
pub(super) struct DividerRow {
    split: NodeId,
    semantics: DividerSemantics,
    direction: Direction,
    /// The divider's pointer band in logical points, clipped like its panes.
    bounds: Bounds<Pixels>,
    parent: Option<Index>,
}

/// The current semantics of each split whose dividers a snapshot published, keyed by
/// split.
pub(super) type DividerValues = HashMap<NodeId, Vec<DividerSemantics>>;

/// Whether `slot` is a split whose bands layout has prepared, so its children queue
/// through `queue_split`. Free without splits.
pub(super) fn prepared(renderer: &Renderer, slot: crate::retained::nodes::Slot) -> bool {
    !renderer.splits.split_layouts.is_empty()
        && renderer
            .splits
            .split_layouts
            .get(&slot)
            .is_some_and(split::SplitLayout::prepared)
}

impl Snapshot {
    /// Queues split `children.slot`'s realized children with one divider after each
    /// in-flow pane that one follows, so the published children read pane 0, divider
    /// 0, pane 1 and so on. `children` is the work template the split's children
    /// inherit; `absolute` is the split's device-pixel border-box origin. A split whose
    /// panes lost native state since the bands were built queues no dividers until the
    /// next layout rebuilds them. O(children).
    pub(super) fn queue_split(
        tree: &Tree,
        renderer: &Renderer,
        children: Realized,
        absolute: Origin,
        scale: f32,
        pending: &mut Vec<Work>,
    ) {
        let slot = children.slot;
        let id = renderer.nodes.get(slot).id;
        let mut bands = Vec::new();
        split::dividers(
            &renderer.splits.split_layouts,
            &renderer.nodes,
            &renderer.layout,
            slot,
            absolute,
            scale,
            |divider| {
                // Grips are bands without a divider; they publish nothing.
                if divider.ordinal.is_some() {
                    bands.push(divider.band);
                }
            },
        );
        let dividers = renderer
            .divider_semantics(tree, id)
            .map(|(direction, semantics)| {
                debug_assert_eq!(semantics.len(), bands.len(), "one band per divider");
                semantics
                    .into_iter()
                    .zip(bands)
                    .map(move |(semantics, band)| DividerRow {
                        split: id,
                        semantics,
                        direction,
                        bounds: children.clip.map_or(band, |clip| band.intersect(&clip)),
                        parent: children.parent,
                    })
            })
            .into_iter()
            .flatten();
        let mut dividers = dividers.peekable();
        let realized = &renderer.nodes.get(slot).children;
        let mut queued = Vec::with_capacity(2 * realized.len());
        for &child in realized {
            queued.push(Work::Realized(Realized {
                slot: child,
                ..children
            }));
            let child = renderer.nodes.get(child).id;
            if let Some(divider) = dividers.next_if(|divider| divider.semantics.leading == child) {
                queued.push(Work::Divider(divider));
            }
        }
        debug_assert!(
            dividers.peek().is_none(),
            "every divider follows a realized in-flow pane"
        );
        pending.extend(queued.into_iter().rev());
    }

    /// Publishes a queued divider as a `Splitter` with its value, range, orientation
    /// (vertical between side-by-side panes) and adjustment actions.
    pub(super) fn divider(&mut self, row: DividerRow, scale: f32) {
        let mut node = Node::new(Role::Splitter);
        node.set_bounds(physical_bounds(row.bounds, scale));
        node.set_orientation(match row.direction {
            Direction::Row => Orientation::Vertical,
            Direction::Column => Orientation::Horizontal,
        });
        set_values(&mut node, row.semantics);
        let actions = Actions::divider();
        actions.advertise(&mut node);
        let target = ActionTarget::Divider {
            split: row.split,
            index: row.semantics.index,
        };
        // Dividers bypass append's core-id uniqueness assertion: their identity is the
        // disjoint (split, divider) key below.
        #[cfg(debug_assertions)]
        debug_assert!(self.identities.insert(target));
        let index = Index(self.entries.len());
        self.entries.push(Entry {
            id: row.split,
            target,
            node,
            actions,
            parent: row.parent,
            children: Vec::new(),
        });
        if let Some(parent) = row.parent {
            self.entry_mut(parent).children.push(index);
        } else {
            self.roots.push(index);
        }
        self.dividers.push(index);
    }

    /// The current semantics of every split this snapshot published dividers for, or
    /// `None` when one of them can no longer be refreshed in place: it stopped being a
    /// registered split, a pane lost native state, or it has fewer dividers now. The
    /// snapshot is then rebuilt. O(published dividers).
    pub(super) fn divider_values(&self, tree: &Tree, renderer: &Renderer) -> Option<DividerValues> {
        let mut values = DividerValues::new();
        for index in &self.dividers {
            let Some(Entry {
                target: ActionTarget::Divider { split, index },
                ..
            }) = self.entries.get(index.0)
            else {
                unreachable!("divider indices name divider entries");
            };
            let (split, index) = (*split, *index);
            if let std::collections::hash_map::Entry::Vacant(vacant) = values.entry(split) {
                vacant.insert(renderer.divider_semantics(tree, split)?.1);
            }
            values
                .get(&split)
                .and_then(|semantics| semantics.get(usize::from(index.0)))?;
        }
        Some(values)
    }

    /// Rewrites every published divider's value and range from `values`, which
    /// `divider_values` built for this snapshot.
    pub(super) fn refresh_divider_values(&mut self, values: &DividerValues) {
        let Self {
            entries, dividers, ..
        } = self;
        for index in dividers.iter() {
            let Some(entry) = entries.get_mut(index.0) else {
                unreachable!("divider indices are issued by divider");
            };
            let ActionTarget::Divider { split, index } = entry.target else {
                unreachable!("divider indices name divider entries");
            };
            let Some(semantics) = values
                .get(&split)
                .and_then(|semantics| semantics.get(usize::from(index.0)))
            else {
                unreachable!("divider_values covers every published divider");
            };
            set_values(&mut entry.node, *semantics);
        }
    }
}

fn set_values(node: &mut Node, semantics: DividerSemantics) {
    node.set_numeric_value(semantics.value);
    node.set_min_numeric_value(semantics.min);
    node.set_max_numeric_value(semantics.max);
}
