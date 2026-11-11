//! Persistent Taffy tree in device pixels. Styles are converted exactly as GPUI 58e29b6
//! converts the `div` styles the element renderer produced (`crates/gpui/src/taffy.rs`),
//! including its pre-layout rounding, so geometry matches GPUI's own layout.
use super::nodes::Slot;
use crate::style;
use gpui::{Bounds, Pixels, px};
use taffy::{
    AvailableSpace, TaffyTree,
    style::{
        AlignContent, AlignItems, Dimension, Display, FlexDirection, JustifyContent,
        LengthPercentage, LengthPercentageAuto, Overflow,
    },
};
use tansy_core as core;

/// A node in this renderer's Taffy tree. Distinct from wire `NodeId`s and from store slots.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) struct LayoutNode(taffy::NodeId);

/// Measure context of a text leaf: the store slot of the paragraph that owns it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct TextLeaf(pub(super) Slot);

/// Device-pixel geometry of one node relative to its layout parent, before snapping.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Placement {
    pub(super) x: f32,
    pub(super) y: f32,
    pub(super) width: f32,
    pub(super) height: f32,
}

/// Unsnapped device-pixel origin shared by paint, hit testing and accessibility.
#[derive(Clone, Copy)]
pub(super) struct Origin {
    pub(super) x: f32,
    pub(super) y: f32,
}

impl Origin {
    pub(super) fn place(self, placement: Placement, scale: f32) -> (Self, Bounds<Pixels>) {
        let absolute = Self {
            x: self.x + placement.x,
            y: self.y + placement.y,
        };
        (absolute, snapped(absolute.x, absolute.y, placement, scale))
    }

    pub(super) fn scrolled(self, offset: super::scroll::Axes, scale: f32) -> Self {
        Self {
            x: self.x - offset.x * scale,
            y: self.y - offset.y * scale,
        }
    }
}

/// Device-pixel box of everything a node's subtree paints, relative to the node's own
/// border-box origin: its border box united with the scrollable overflow Taffy reports
/// for it, which covers every descendant box that no clipping container cuts off.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Extent {
    pub(super) left: f32,
    pub(super) top: f32,
    pub(super) right: f32,
    pub(super) bottom: f32,
}

/// Every `LayoutNode` handed out stays live until `remove`; Taffy indexes its storage
/// with these keys and panics on stale ones, so no other code may create or keep them.
/// The tree always holds the window root, created with it and styled `root_style`;
/// nothing restyles or removes it, and only `reserve` replaces its handle.
pub(super) struct LayoutTree {
    taffy: TaffyTree<TextLeaf>,
    root: LayoutNode,
    row_bounds: std::collections::HashMap<LayoutNode, Placement>,
    scratch: Vec<taffy::NodeId>,
    #[cfg(test)]
    row_reads: std::cell::RefCell<std::collections::HashMap<LayoutNode, usize>>,
    /// Bumped by every `compute` that follows a write or runs at a new size, so caches of
    /// laid-out geometry know when they are stale.
    generation: u64,
    /// Bit patterns of the available size of the last `compute`.
    computed: Option<taffy::Size<u32>>,
}

impl LayoutTree {
    /// A tree that holds only the window root.
    pub(super) fn new() -> Self {
        let (taffy, root) = rooted_taffy(TaffyTree::new());
        Self {
            taffy,
            root,
            row_bounds: std::collections::HashMap::new(),
            scratch: Vec::new(),
            #[cfg(test)]
            row_reads: std::cell::RefCell::default(),
            generation: 0,
            computed: None,
        }
    }

    /// The window root's current handle.
    pub(super) fn root(&self) -> LayoutNode {
        self.root
    }

    /// Makes room for `additional` more nodes and returns the root's handle, which
    /// callers must store in place of the old one. Taffy 0.15 sizes its per-node arrays
    /// only at construction (`TaffyTree::with_capacity`; it has no `reserve`), and
    /// growing them by doubling during a large commit copies every node record made so
    /// far, about 1.3 KB each. A tree that holds only the root can be rebuilt at the
    /// right size for the cost of one node, so that is done; a populated tree keeps its
    /// storage, because rebuilding it would copy every node and invalidate every handle.
    pub(super) fn reserve(&mut self, additional: usize) -> LayoutNode {
        if additional == 0 || self.taffy.total_node_count() != 1 {
            return self.root;
        }
        // A tree of one node has no rows, so no override names the old root.
        debug_assert!(self.row_bounds.is_empty());
        debug_assert!(
            self.taffy
                .style(self.root.0)
                .is_ok_and(|style| *style == root_style())
        );
        // Round up as doubling would: an exact fit makes the first insert after the
        // mount grow, and so copy, every node record.
        let needed = additional.saturating_add(1);
        if needed <= TAFFY_DEFAULT_CAPACITY {
            // `new` already holds this much; rebuilding would only shrink it.
            return self.root;
        }
        let capacity = needed.checked_next_power_of_two().unwrap_or(needed);
        let (taffy, root) = rooted_taffy(TaffyTree::with_capacity(capacity));
        self.taffy = taffy;
        self.root = root;
        // The new root has never been laid out: geometry cached against the old one is
        // stale, and the next compute must run even at an unchanged size.
        self.generation += 1;
        self.computed = None;
        root
    }

    /// Changes whenever laid-out geometry may have changed.
    pub(super) fn generation(&self) -> u64 {
        self.generation
    }

    pub(super) fn container(&mut self) -> LayoutNode {
        new_leaf(&mut self.taffy, taffy::Style::default())
    }

    /// A measured text leaf; `bind` names its owner once the owner has a slot.
    pub(super) fn text_leaf(&mut self) -> LayoutNode {
        new_leaf(&mut self.taffy, text_leaf_style())
    }

    pub(super) fn bind(&mut self, leaf: LayoutNode, owner: Slot) {
        if let Err(error) = self.taffy.set_node_context(leaf.0, Some(TextLeaf(owner))) {
            unreachable!("live text leaf: {error}");
        }
    }

    /// Removes a node that no parent lists any more. Its own children become parentless.
    pub(super) fn remove(&mut self, node: LayoutNode) {
        self.clear_row_bounds(node);
        debug_assert!(
            self.taffy.parent(node.0).is_none(),
            "detach before removal so Taffy never scans a sibling list"
        );
        if let Err(error) = self.taffy.remove(node.0) {
            unreachable!("live layout node removal: {error}");
        }
    }

    /// Replaces the ordered child list. Callers detach every child from its previous
    /// parent first (`set_children(previous, &[])`), which keeps this linear: Taffy
    /// otherwise searches the previous parent's list once per moved child.
    pub(super) fn set_children(&mut self, parent: LayoutNode, children: &[LayoutNode]) {
        self.scratch.clear();
        self.scratch.extend(children.iter().map(|child| child.0));
        debug_assert!(
            self.scratch
                .iter()
                .all(|child| self.taffy.parent(*child).is_none()),
            "children must be detached before they are attached"
        );
        if let Err(error) = self.taffy.set_children(parent.0, &self.scratch) {
            unreachable!("live layout parent: {error}");
        }
    }

    /// Stores a style, dirtying the node only when it changed. Returns whether it did.
    pub(super) fn set_style(&mut self, node: LayoutNode, style: taffy::Style) -> bool {
        match self.taffy.style(node.0) {
            Ok(current) if *current == style => false,
            Ok(_) => {
                if let Err(error) = self.taffy.set_style(node.0, style) {
                    unreachable!("live layout node style: {error}");
                }
                true
            }
            Err(error) => unreachable!("live layout node style: {error}"),
        }
    }

    /// Invalidates a live node only when its cache was not already empty.
    pub(super) fn mark_dirty(&mut self, node: LayoutNode) -> bool {
        match self.taffy.dirty(node.0) {
            // Newly allocated text leaves already require measurement.
            Ok(true) => false,
            Ok(false) => {
                if let Err(error) = self.taffy.mark_dirty(node.0) {
                    unreachable!("live layout node: {error}");
                }
                true
            }
            Err(error) => unreachable!("live layout node: {error}"),
        }
    }

    /// Whether the next compute that reaches `node` must lay it out again: a style,
    /// child list or measure below it changed since its last layout, or it never had one.
    pub(super) fn dirty(&self, node: LayoutNode) -> bool {
        self.taffy
            .dirty(node.0)
            .unwrap_or_else(|error| unreachable!("live layout node: {error}"))
    }

    /// Device-pixel padding widths from the last layout of `node`.
    pub(super) fn padding(&self, node: LayoutNode) -> taffy::Rect<f32> {
        self.taffy.unrounded_layout(node.0).padding
    }

    /// Overrides a row's viewport-relative placement without changing its Taffy
    /// origin or invalidating its cached layout. Also enforces the declared size
    /// when padding and border would otherwise grow the island root.
    pub(super) fn force_row_bounds(&mut self, node: LayoutNode, placement: Placement) {
        self.row_bounds.insert(node, placement);
    }

    /// Drops any `force_row_bounds` override of `node`, so its placement is Taffy's
    /// again. A no-op for nodes without one.
    pub(super) fn clear_row_bounds(&mut self, node: LayoutNode) {
        if !self.row_bounds.is_empty() {
            self.row_bounds.remove(&node);
        }
    }

    /// Placement of `node` in device pixels relative to its parent's border box, with
    /// its `force_row_bounds` override applied when it has one.
    pub(super) fn row_placement(&self, node: LayoutNode) -> Placement {
        #[cfg(test)]
        {
            *self.row_reads.borrow_mut().entry(node).or_default() += 1;
        }
        self.row_bounds
            .get(&node)
            .copied()
            .unwrap_or_else(|| self.placement(node))
    }

    /// Consult row storage only when crossing a list boundary.
    pub(super) fn placed(&self, node: LayoutNode, row_root: bool) -> Placement {
        if row_root {
            self.row_placement(node)
        } else {
            self.placement(node)
        }
    }

    #[cfg(test)]
    pub(super) fn row_reads(&self, node: LayoutNode) -> usize {
        self.row_reads.borrow().get(&node).copied().unwrap_or(0)
    }

    pub(super) fn placement(&self, node: LayoutNode) -> Placement {
        let layout = self.taffy.unrounded_layout(node.0);
        Placement {
            x: layout.location.x,
            y: layout.location.y,
            width: layout.size.width,
            height: layout.size.height,
        }
    }

    /// Subtree paint extent of `node`. A clipping node's descendants never paint outside
    /// its padding box, so its border box is its extent.
    pub(super) fn extent(&self, node: LayoutNode, clips: bool) -> Extent {
        let layout = self.taffy.unrounded_layout(node.0);
        let own = Extent {
            left: 0.0,
            top: 0.0,
            right: layout.size.width,
            bottom: layout.size.height,
        };
        if clips {
            return own;
        }
        // Taffy measures overflow from the padding-box corner.
        let overflow = layout.scrollable_overflow_rect;
        Extent {
            left: own.left.min(layout.border.left + overflow.left),
            top: own.top.min(layout.border.top + overflow.top),
            right: own.right.max(layout.border.left + overflow.right),
            bottom: own.bottom.max(layout.border.top + overflow.bottom),
        }
    }

    /// Whether a container lays its children out along the horizontal axis.
    pub(super) fn is_row(&self, node: LayoutNode) -> bool {
        match self.taffy.style(node.0) {
            Ok(style) => style.flex_direction == FlexDirection::Row,
            Err(error) => unreachable!("live layout node style: {error}"),
        }
    }

    /// Device-pixel border widths.
    pub(super) fn border(&self, node: LayoutNode) -> taffy::Rect<f32> {
        self.taffy.unrounded_layout(node.0).border
    }

    /// How far a scroll container's content reaches past its padding box, in device
    /// pixels per axis. Taffy includes the container's end padding.
    pub(super) fn scroll_extent(&self, node: LayoutNode, row_root: bool) -> taffy::Size<f32> {
        let mut layout = *self.taffy.unrounded_layout(node.0);
        if row_root {
            let bounds = self.row_placement(node);
            layout.size.width = bounds.width.max(layout.border.left + layout.border.right);
            layout.size.height = bounds.height.max(layout.border.top + layout.border.bottom);
        }
        taffy::Size {
            width: layout.scroll_width(),
            height: layout.scroll_height(),
        }
    }

    /// Lays out `root` in definite device-pixel space. Taffy reuses every cached result
    /// whose inputs did not change, so the work follows the dirtied paths.
    pub(super) fn compute(
        &mut self,
        root: LayoutNode,
        width: f32,
        height: f32,
        measure: impl FnMut(
            TextLeaf,
            taffy::Size<Option<f32>>,
            taffy::Size<AvailableSpace>,
        ) -> taffy::Size<f32>,
    ) {
        let dirty = self
            .taffy
            .dirty(root.0)
            .unwrap_or_else(|error| unreachable!("live root: {error}"));
        self.compute_island(root, width, height, measure);
        let size = Some(taffy::Size {
            width: width.to_bits(),
            height: height.to_bits(),
        });
        if dirty || self.computed != size {
            self.generation += 1;
        }
        self.computed = size;
    }

    /// Measures an intrinsic row island with definite cross space and an indefinite
    /// main axis, returning its unsnapped border-box main size in logical points.
    pub(super) fn compute_intrinsic_island(
        &mut self,
        root: LayoutNode,
        cross: f32,
        horizontal: bool,
        scale: f32,
        mut measure: impl FnMut(
            TextLeaf,
            taffy::Size<Option<f32>>,
            taffy::Size<AvailableSpace>,
        ) -> taffy::Size<f32>,
    ) -> f64 {
        let available = if horizontal {
            taffy::Size {
                width: AvailableSpace::MaxContent,
                height: AvailableSpace::Definite(cross),
            }
        } else {
            taffy::Size {
                width: AvailableSpace::Definite(cross),
                height: AvailableSpace::MaxContent,
            }
        };
        let result =
            self.taffy
                .compute_layout_with_measure(root.0, available, |inputs, _, leaf, style| {
                    taffy::compute_leaf_layout(
                        inputs,
                        style,
                        |_, _| 0.0,
                        |known, available| {
                            leaf.map_or(taffy::Size::ZERO, |leaf| measure(*leaf, known, available))
                        },
                    )
                });
        if let Err(error) = result {
            unreachable!("Taffy layout over live nodes: {error}");
        }
        let size = self.taffy.unrounded_layout(root.0).size;
        f64::from(if horizontal { size.width } else { size.height }) / f64::from(scale)
    }

    /// An independent row cannot invalidate geometry caches of the outer tree.
    pub(super) fn compute_island(
        &mut self,
        root: LayoutNode,
        width: f32,
        height: f32,
        mut measure: impl FnMut(
            TextLeaf,
            taffy::Size<Option<f32>>,
            taffy::Size<AvailableSpace>,
        ) -> taffy::Size<f32>,
    ) {
        let available = taffy::Size {
            width: AvailableSpace::Definite(width),
            height: AvailableSpace::Definite(height),
        };
        let result =
            self.taffy
                .compute_layout_with_measure(root.0, available, |inputs, _, leaf, style| {
                    taffy::compute_leaf_layout(
                        inputs,
                        style,
                        |_, _| 0.0,
                        |known, available| match leaf {
                            Some(leaf) => measure(*leaf, known, available),
                            None => taffy::Size::ZERO,
                        },
                    )
                });
        if let Err(error) = result {
            unreachable!("Taffy layout over live nodes: {error}");
        }
    }
}

// GPUI `util::round_half_toward_zero`, which is crate-private there.
fn round_half_toward_zero(value: f32) -> f32 {
    (value.abs() - 0.5).ceil().copysign(value)
}

/// GPUI `round_to_device_pixel`: logical points to whole device pixels.
pub(super) fn device(logical: f32, scale: f32) -> f32 {
    round_half_toward_zero(logical * scale)
}

// GPUI `round_stroke_to_device_pixel`; core border widths are never negative.
fn stroke(logical: f32, scale: f32) -> f32 {
    if logical > 0.0 {
        device(logical, scale).max(1.0)
    } else {
        0.0
    }
}

/// GPUI `TaffyLayoutEngine::layout_bounds`: snap both absolute edges of the outer box.
pub(super) fn snapped(
    origin_x: f32,
    origin_y: f32,
    placement: Placement,
    scale: f32,
) -> Bounds<Pixels> {
    let left = round_half_toward_zero(origin_x);
    let top = round_half_toward_zero(origin_y);
    let right = round_half_toward_zero(origin_x + placement.width);
    let bottom = round_half_toward_zero(origin_y + placement.height);
    Bounds {
        origin: gpui::point(px(left / scale), px(top / scale)),
        size: gpui::size(px((right - left) / scale), px((bottom - top) / scale)),
    }
}

fn dimension(value: Option<core::Length>, scale: f32) -> Dimension {
    match value {
        None | Some(core::Length::Auto) => Dimension::auto(),
        Some(core::Length::Points(value)) => {
            Dimension::length(device(style::number(value.get()), scale))
        }
        Some(core::Length::Percent(value)) => {
            Dimension::percent(style::number(value.get() / 100.0))
        }
    }
}

fn bound(value: Option<core::Length>, scale: f32) -> LengthPercentageAuto {
    match value {
        None | Some(core::Length::Auto) => LengthPercentageAuto::auto(),
        Some(core::Length::Points(value)) => {
            LengthPercentageAuto::length(device(style::number(value.get()), scale))
        }
        Some(core::Length::Percent(value)) => {
            LengthPercentageAuto::percent(style::number(value.get() / 100.0))
        }
    }
}

fn inset(value: f64, scale: f32) -> LengthPercentage {
    LengthPercentage::length(device(style::number(value), scale))
}

fn offset(value: f64, scale: f32) -> LengthPercentageAuto {
    LengthPercentageAuto::length(device(style::number(value), scale))
}

/// Taffy overflow of a container. A scroll axis is `Scroll` with no scrollbar gutter
/// (`container_style` sets `scrollbar_width` to zero); every other axis of a clipping
/// container is `Hidden`. Both make the box a CSS scroll container, whose automatic
/// minimum size is zero and whose own overflow does not propagate to its ancestors.
pub(super) fn overflow(clips: bool, scroll: core::Scroll) -> taffy::Point<Overflow> {
    let axis = |scrolls: bool| match (scrolls, clips) {
        (true, _) => Overflow::Scroll,
        (false, true) => Overflow::Hidden,
        (false, false) => Overflow::Visible,
    };
    taffy::Point {
        x: axis(scroll.horizontal()),
        y: axis(scroll.vertical()),
    }
}

/// Layout style of a `View` or paragraph container. Percentages are first bounded by
/// the ancestor growth `growth`; paint-only fields are ignored here.
pub(super) fn container_style(
    input: &core::Style,
    overflow: taffy::Point<Overflow>,
    growth: f64,
    scale: f32,
) -> taffy::Style {
    let (style, _) = style::bounded_percentages(input, growth);
    let gap = inset(style.gap.map_or(0.0, core::NonNegative::get), scale);
    let border = LengthPercentage::length(stroke(
        style::number(style.border_width.map_or(0.0, core::NonNegative::get)),
        scale,
    ));
    let padding = style
        .padding
        .map_or_else(taffy::Rect::zero, |edges| taffy::Rect {
            top: inset(edges.top.get(), scale),
            right: inset(edges.right.get(), scale),
            bottom: inset(edges.bottom.get(), scale),
            left: inset(edges.left.get(), scale),
        });
    let margin = style
        .margin
        .map_or_else(taffy::Rect::zero, |edges| taffy::Rect {
            top: offset(edges.top.get(), scale),
            right: offset(edges.right.get(), scale),
            bottom: offset(edges.bottom.get(), scale),
            left: offset(edges.left.get(), scale),
        });
    taffy::Style {
        display: Display::Flex,
        size: taffy::Size {
            width: dimension(style.width, scale),
            height: dimension(style.height, scale),
        },
        min_size: taffy::Size {
            width: bound(style.min_width, scale),
            height: bound(style.min_height, scale),
        },
        max_size: taffy::Size {
            width: bound(style.max_width, scale),
            height: bound(style.max_height, scale),
        },
        margin,
        padding,
        border: taffy::Rect {
            top: border,
            right: border,
            bottom: border,
            left: border,
        },
        align_items: match style.align {
            None | Some(core::Align::Stretch) => AlignItems::STRETCH,
            Some(core::Align::Start) => AlignItems::FLEX_START,
            Some(core::Align::Center) => AlignItems::CENTER,
            Some(core::Align::End) => AlignItems::FLEX_END,
        },
        align_content: AlignContent::default(),
        justify_content: match style.justify {
            None | Some(core::Justify::Start) => JustifyContent::FLEX_START,
            Some(core::Justify::Center) => JustifyContent::CENTER,
            Some(core::Justify::End) => JustifyContent::FLEX_END,
            Some(core::Justify::SpaceBetween) => JustifyContent::SPACE_BETWEEN,
            Some(core::Justify::SpaceAround) => JustifyContent::SPACE_AROUND,
            Some(core::Justify::SpaceEvenly) => JustifyContent::SPACE_EVENLY,
        },
        gap: taffy::Size {
            width: gap,
            height: gap,
        },
        flex_direction: match style.direction {
            Some(core::Direction::Row) => FlexDirection::Row,
            None | Some(core::Direction::Column) => FlexDirection::Column,
        },
        flex_basis: dimension(style.basis, scale),
        flex_grow: style::number(style.grow.map_or(0.0, core::NonNegative::get)),
        flex_shrink: style::number(style.shrink.map_or(1.0, core::NonNegative::get)),
        overflow,
        scrollbar_width: 0.0,
        ..taffy::Style::default()
    }
}

/// `taffy` configured as every layout tree is, holding only a root styled `root_style`.
fn rooted_taffy(mut taffy: TaffyTree<TextLeaf>) -> (TaffyTree<TextLeaf>, LayoutNode) {
    // GPUI snaps absolute edges after layout; Taffy's own rounding would differ.
    taffy.disable_rounding();
    debug_assert_eq!(taffy.total_node_count(), 0);
    let root = new_leaf(&mut taffy, root_style());
    (taffy, root)
}

fn new_leaf(taffy: &mut TaffyTree<TextLeaf>, style: taffy::Style) -> LayoutNode {
    match taffy.new_leaf(style) {
        Ok(node) => LayoutNode(node),
        Err(error) => unreachable!("leaf creation is infallible: {error}"),
    }
}

/// Node capacity of `TaffyTree::new` in Taffy 0.15.0 (`src/tree/taffy_tree.rs:592`).
const TAFFY_DEFAULT_CAPACITY: usize = 16;

/// The window root: a column filling its definite available space, as the element
/// renderer's `div().flex().flex_col().size_full()` did.
fn root_style() -> taffy::Style {
    taffy::Style {
        display: Display::Flex,
        flex_direction: FlexDirection::Column,
        size: taffy::Size {
            width: Dimension::percent(1.0),
            height: Dimension::percent(1.0),
        },
        align_items: AlignItems::default(),
        align_content: AlignContent::default(),
        justify_content: JustifyContent::default(),
        ..taffy::Style::default()
    }
}

/// GPUI's `StyledText` requests a measured leaf with `gpui::Style::default()`.
fn text_leaf_style() -> taffy::Style {
    taffy::Style {
        display: Display::Block,
        flex_direction: FlexDirection::Row,
        align_items: AlignItems::default(),
        align_content: AlignContent::default(),
        justify_content: JustifyContent::default(),
        ..taffy::Style::default()
    }
}
