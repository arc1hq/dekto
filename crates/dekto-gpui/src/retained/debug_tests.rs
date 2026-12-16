//! Test-only accessors for renderer state, and the named-field values that test
//! accessors in sibling modules return.

use super::*;

impl std::ops::Sub for Counters {
    type Output = Self;

    /// Work done between two readings, `later - earlier`.
    fn sub(self, earlier: Self) -> Self {
        Self {
            a11y_builds: self.a11y_builds - earlier.a11y_builds,
            a11y_listeners: self.a11y_listeners - earlier.a11y_listeners,
            styled: self.styled - earlier.styled,
            split_computes: self.split_computes - earlier.split_computes,
            toolbar_computes: self.toolbar_computes - earlier.toolbar_computes,
            layout_writes: self.layout_writes - earlier.layout_writes,
            child_reads: self.child_reads - earlier.child_reads,
            paragraphs: self.paragraphs - earlier.paragraphs,
            shapes: self.shapes - earlier.shapes,
            measures: self.measures - earlier.measures,
            painted: self.painted - earlier.painted,
            growth: self.growth - earlier.growth,
            extent_reads: self.extent_reads - earlier.extent_reads,
            list_rebuilds: self.list_rebuilds - earlier.list_rebuilds,
            list_rows: self.list_rows - earlier.list_rows,
            growth_child_reads: self.growth_child_reads - earlier.growth_child_reads,
            input_reveals: self.input_reveals - earlier.input_reveals,
            layer_order_reads: self.layer_order_reads - earlier.layer_order_reads,
            scroll_requests: self.scroll_requests - earlier.scroll_requests,
            layout_events: self.layout_events - earlier.layout_events,
            recolored: self.recolored - earlier.recolored,
        }
    }
}

impl Renderer {
    /// The nodes of this window that declare `default_action`, for tests of the index.
    pub(crate) fn default_actions(&self) -> usize {
        self.focus.default_actions.len()
    }

    /// Whether no scroll request of a View waits or travels and the latest frame read no
    /// clock.
    pub(crate) fn scroll_requests_idle(&self) -> bool {
        self.animation.motions.is_idle() && self.animation.frame_time().is_none()
    }

    /// Whether list `id` is at its end, and whether it follows that; `None` while it has no
    /// derived state. Panics for a View of no or two axes.
    pub(crate) fn list_end(&self, id: NodeId) -> Option<(bool, bool)> {
        let slot = self.nodes.slot(id)?;
        let follows =
            self.animation.followers.views.get(&id) == Some(&super::stick_to_end::Stick::Following);
        Some((self.at_end(slot), follows))
    }

    /// How many containers are kept for `stick_to_end`, and how many for `at_end_change`.
    pub(crate) fn ends_kept(&self) -> (usize, usize) {
        let animation = &self.animation;
        (
            animation.followers.views.len(),
            animation.end_watchers.len(),
        )
    }

    /// How many elements with derived state declare `layout_change`.
    pub(crate) fn layout_observers(&self) -> usize {
        self.layout_observers.nodes.len()
    }
}

/// Paint ops and quads one recording queued.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct PaintOps {
    pub(crate) ops: usize,
    pub(crate) quads: usize,
}

/// One input text row a reorder preview drew.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct PreviewText {
    pub(crate) text: gpui::SharedString,
    /// Window origin of the row.
    pub(crate) origin: Point<Pixels>,
    /// Run colour, opacity applied.
    pub(crate) color: gpui::Hsla,
}

/// Registered tables and realized cells.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct TableRegistry {
    pub(crate) tables: usize,
    pub(crate) cells: usize,
}

/// Table title passes and joined row labels accessibility snapshots made.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct TableAccessibility {
    pub(crate) titles: u64,
    pub(crate) rows: u64,
}

/// The panes a held divider drag resizes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct DraggedPanes {
    pub(crate) leading: NodeId,
    pub(crate) trailing: NodeId,
}

/// One path a recording queued.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct RecordedPath {
    pub(crate) bounds: Bounds<Pixels>,
    /// The clip the path is drawn under.
    pub(crate) clip: Bounds<Pixels>,
    pub(crate) color: gpui::Hsla,
}

/// A focused date leaf's cursor segment and typed-digit buffer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct DateCursor {
    pub(crate) segment: dekto_core::DateSegment,
    pub(crate) pending: Option<dekto_core::PendingDigits>,
}

/// What a test reads of a recorded date row.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct DateRowProbe {
    /// Each glyph's byte index and the x it paints at.
    pub(crate) glyphs: Vec<(usize, Pixels)>,
    pub(crate) text: String,
    pub(crate) origin: Point<Pixels>,
    pub(crate) line_height: Pixels,
    pub(crate) runs: Vec<(std::ops::Range<usize>, gpui::Hsla)>,
}

/// One date row a recording queued.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct ClippedDateRow {
    pub(crate) row: DateRowProbe,
    /// The clip the row paints under.
    pub(crate) clip: Bounds<Pixels>,
}

/// A running reorder press.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ReorderProbe {
    /// False while the press is only armed.
    pub(crate) dragging: bool,
    /// The rows around the drag's gap, once it has one.
    pub(crate) gap: Option<GapRows>,
}

impl ReorderProbe {
    /// A press that has armed and not yet dragged.
    pub(crate) const ARMED: Self = Self {
        dragging: false,
        gap: None,
    };

    /// A drag whose gap lies between logical rows `before` and `after`.
    pub(crate) const fn drag(before: Option<u32>, after: Option<u32>) -> Self {
        Self {
            dragging: true,
            gap: Some(GapRows { before, after }),
        }
    }
}

/// The logical rows before and after a reorder gap.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct GapRows {
    pub(crate) before: Option<u32>,
    pub(crate) after: Option<u32>,
}

/// One disclosure slot a frame recorded.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct DisclosureSlot {
    /// The row the disclosure belongs to.
    pub(crate) node: NodeId,
    pub(crate) bounds: Bounds<Pixels>,
}

/// Truncation work on one test thread since the last `take_truncation_stats`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct TruncationStats {
    /// Truncation shape calls.
    pub(crate) shapes: usize,
    /// Fallback searches.
    pub(crate) fallbacks: usize,
}

/// What one node's derived state is linked to, and the growth it was handed.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct DerivedNode {
    pub(crate) id: NodeId,
    pub(crate) parent: Option<NodeId>,
    /// The visible children, or a list's realized rows.
    pub(crate) children: Vec<NodeId>,
    pub(crate) growth: f64,
}

impl Renderer {
    /// Every node that owns derived state, by ID. Panics on a link to a released slot.
    pub(crate) fn derived(&self) -> Vec<DerivedNode> {
        let mut nodes: Vec<_> = self
            .nodes
            .slots()
            .map(|slot| {
                let state = self.nodes.get(slot);
                let linked = |link: Slot| {
                    let occupied = self.nodes.slots().any(|slot| slot == link);
                    assert!(occupied, "{} links to a released slot", state.id.get());
                    self.nodes.get(link).id
                };
                DerivedNode {
                    id: state.id,
                    parent: state.parent.map(linked),
                    children: state.children.iter().copied().map(linked).collect(),
                    growth: state.growth,
                }
            })
            .collect();
        nodes.sort_by_key(|node| node.id);
        nodes
    }

    /// The lists this renderer has declared and indexed, realized or not.
    pub(crate) fn declared_lists(&self) -> Vec<NodeId> {
        let declared = self.lists.declared.iter().copied();
        declared
            .filter(|&id| self.list_indices.contains_key(&id))
            .collect()
    }

    /// What this renderer keeps by node ID for a node with or without derived state, with
    /// the name of each store.
    pub(crate) fn kept(&self) -> Vec<(&'static str, NodeId)> {
        let lists = &self.lists;
        let focus = &self.focus;
        let mut kept = Vec::new();
        let mut keep = |store: &'static str, ids: &mut dyn Iterator<Item = &NodeId>| {
            kept.extend(ids.map(|&id| (store, id)));
        };
        keep("windowed", &mut lists.windowed.keys());
        keep("windowed_configs", &mut lists.windowed_configs.iter());
        keep("presented", &mut lists.presented.keys());
        keep("restores", &mut lists.restores.keys());
        keep("scrolls", &mut lists.scrolls.keys());
        keep("estimated", &mut lists.estimated.iter());
        keep("dormant_scroll", &mut self.dormant_scroll.keys());
        keep("scroll_holds", &mut focus.scroll_holds.keys());
        keep("default_actions", &mut focus.default_actions.iter());
        keep("followers", &mut self.animation.followers.views.keys());
        keep("inactive_styled", &mut self.inactive_styled.iter());
        keep("covered", &mut self.layers.covered.iter());
        keep("adopted", &mut self.adopted.iter());
        kept
    }

    /// Whether the renderer draws the active window's look.
    pub(crate) fn shows_window_active(&self) -> bool {
        !self.focus.inactive
    }

    /// The committed state of rooted popover `id`; `None` when `id` is not one. Its only
    /// readers, the popover tests, need test-support.
    #[cfg(feature = "test-support")]
    pub(super) fn popover_state(&self, id: NodeId) -> Option<&popover::State> {
        self.layers.popovers.get(&id)
    }

    /// Hit regions registered by the latest frame.
    pub(crate) fn hit_regions(&self) -> usize {
        self.hits.region_count()
    }

    /// Whether `id` holds paragraph state.
    pub(crate) fn has_paragraph(&self, id: NodeId) -> bool {
        self.nodes
            .slot(id)
            .is_some_and(|slot| self.nodes.get(slot).paragraph_ref().is_some())
    }

    /// Whether the root's layout is dirty.
    pub(crate) fn layout_dirty(&self) -> bool {
        self.layout.dirty(self.nodes.get(self.root).layout)
    }

    /// The realized rows of list `id`, in child order.
    pub(crate) fn list_window(&self, id: NodeId) -> Vec<NodeId> {
        let slot = self.nodes.slot(id).expect("test list exists");
        self.nodes
            .get(slot)
            .children
            .iter()
            .map(|&child| self.nodes.get(child).id)
            .collect()
    }

    /// Placement reads of row `id`'s layout so far; zero for an unrealized node.
    pub(crate) fn row_placement_reads(&self, id: NodeId) -> usize {
        self.nodes
            .slot(id)
            .map_or(0, |slot| self.layout.row_reads(self.nodes.get(slot).layout))
    }

    /// Snapped bounds of `id`'s placement, in logical pixels.
    pub(crate) fn row_layout(&self, id: NodeId) -> Option<Bounds<Pixels>> {
        let slot = self.nodes.slot(id)?;
        let placement = self.placement(slot);
        Some(layout::snapped(
            placement.x,
            placement.y,
            placement,
            self.scale.unwrap_or(1.0),
        ))
    }

    /// Queries of existing margin state; stays zero without transitions.
    pub(crate) fn margin_work(&self) -> usize {
        self.layout.margin_reads() + self.animation.margin_queries()
    }

    /// Nodes that hold scroll state.
    pub(crate) fn scroll_containers(&self) -> usize {
        debug_assert!(
            self.scrollers
                .iter()
                .all(|&slot| self.nodes.get(slot).scroll.is_some())
        );
        self.scrollers.len()
    }

    /// Nodes that own derived state, the root included.
    pub(crate) fn derived_nodes(&self) -> usize {
        self.nodes.len()
    }

    /// Every path the latest frame recorded, in paint order.
    pub(crate) fn recorded_paths(&self) -> Vec<RecordedPath> {
        self.paint.recorded_paths()
    }

    /// Reads the current focus identity for prepaint input regression tests.
    pub(crate) fn blocking_test_focus_target(&self) -> Option<NodeId> {
        self.focus.target
    }

    /// Lines paragraph `id` was painted with, if it was painted in the latest frame.
    pub(crate) fn painted_lines(&self, id: NodeId) -> Option<text::debug_tests::PaintedLines> {
        self.painted_bounds(id)?;
        self.nodes
            .get(self.nodes.slot(id)?)
            .paragraph_ref()?
            .painted
            .clone()
    }
}
