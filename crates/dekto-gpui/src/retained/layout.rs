//! Persistent Taffy tree in device pixels. Styles are converted exactly as GPUI 58e29b6
//! converts the `div` styles the element renderer produced (`crates/gpui/src/taffy.rs`),
//! including its pre-layout rounding, so geometry matches GPUI's own layout.
use super::nodes::{Content, NodeState, Slot};
use crate::style;
use dekto_core as core;
use gpui::{Bounds, Pixels, px};
use taffy::{
    AvailableSpace, TaffyTree,
    style::{
        AlignContent, AlignItems, Dimension, Display, FlexDirection, FlexWrap, JustifyContent,
        LengthPercentage, LengthPercentageAuto, Overflow,
    },
};

/// A node in this renderer's Taffy tree. Distinct from wire `NodeId`s and from store slots.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) struct LayoutNode(taffy::NodeId);

/// Measure context of a text leaf: the store slot of the paragraph that owns it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct TextLeaf(pub(super) Slot);

/// Natural content size of a ready image in device pixels. Both sides are finite and
/// positive, so the aspect ratio is always defined.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Intrinsic {
    width: f32,
    height: f32,
}

impl Intrinsic {
    /// `None` unless both sides are finite and positive.
    pub(super) fn new(width: f32, height: f32) -> Option<Self> {
        let usable = |side: f32| side.is_finite() && side > 0.0;
        (usable(width) && usable(height)).then_some(Self { width, height })
    }
}

/// What a Taffy leaf's context measures.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Leaf {
    /// Shaped text, measured by the caller's callback.
    Text(TextLeaf),
    /// A replaced image box; `None` while no bitmap is ready, which measures zero.
    Image(Option<Intrinsic>),
}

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
    taffy: TaffyTree<Leaf>,
    root: LayoutNode,
    row_bounds: std::collections::HashMap<LayoutNode, Placement>,
    scratch: Vec<taffy::NodeId>,
    #[cfg(test)]
    row_reads: std::cell::RefCell<std::collections::HashMap<LayoutNode, usize>>,
    /// Bumped by every `compute` that follows a write or runs at a new size, so caches of
    /// laid-out geometry know when they are stale.
    generation: u64,
    /// The same for list rows, which `generation` leaves out: bumped when one is laid out
    /// and when one is placed at another size, never when one only moves.
    row_generation: u64,
    #[cfg(test)]
    margin_reads: std::cell::Cell<usize>,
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
            row_generation: 0,
            #[cfg(test)]
            margin_reads: std::cell::Cell::new(0),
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

    /// Changes whenever the size of a list row or the geometry inside one may have changed.
    pub(super) fn row_generation(&self) -> u64 {
        self.row_generation
    }

    /// Records that a list row was laid out, which `compute_island` cannot tell from the
    /// other islands.
    pub(super) fn row_laid_out(&mut self) {
        self.row_generation += 1;
    }

    pub(super) fn container(&mut self) -> LayoutNode {
        new_leaf(&mut self.taffy, taffy::Style::default())
    }

    /// A measured text leaf; `bind` names its owner once the owner has a slot.
    pub(super) fn text_leaf(&mut self) -> LayoutNode {
        new_leaf(&mut self.taffy, text_leaf_style())
    }

    pub(super) fn bind(&mut self, leaf: LayoutNode, owner: Slot) {
        if let Err(error) = self
            .taffy
            .set_node_context(leaf.0, Some(Leaf::Text(TextLeaf(owner))))
        {
            unreachable!("live text leaf: {error}");
        }
    }

    /// Makes a childless node an image leaf that measures zero until `set_intrinsic`.
    pub(super) fn bind_image(&mut self, leaf: LayoutNode) {
        debug_assert!(
            self.taffy
                .children(leaf.0)
                .is_ok_and(|children| children.is_empty()),
            "images have no children"
        );
        if let Err(error) = self.taffy.set_node_context(leaf.0, Some(Leaf::Image(None))) {
            unreachable!("live image leaf: {error}");
        }
    }

    /// Stores an image leaf's natural size, dirtying the leaf and its ancestors only
    /// when it changed. Returns whether it did.
    pub(super) fn set_intrinsic(&mut self, leaf: LayoutNode, intrinsic: Option<Intrinsic>) -> bool {
        let current = self.taffy.get_node_context(leaf.0).copied();
        debug_assert!(
            matches!(current, Some(Leaf::Image(_))),
            "only bound image leaves have a natural size"
        );
        if current == Some(Leaf::Image(intrinsic)) {
            return false;
        }
        // Taffy marks the leaf and every ancestor dirty with the new context.
        if let Err(error) = self
            .taffy
            .set_node_context(leaf.0, Some(Leaf::Image(intrinsic)))
        {
            unreachable!("live image leaf: {error}");
        }
        true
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

    /// Reads converted margins back into points, `None` for an edge that is not a point
    /// length (auto), which never animates. Only transition declarations need this:
    /// ordinary restyles retain no additional margin state and do no reads.
    pub(super) fn point_margin(&self, node: LayoutNode, scale: f32) -> [Option<f32>; 4] {
        test_count!(self.margin_reads);
        let style = self
            .taffy
            .style(node.0)
            .unwrap_or_else(|error| unreachable!("live layout node style: {error}"));
        let margin = style.margin;
        [margin.top, margin.right, margin.bottom, margin.left].map(|edge| match edge.expand() {
            taffy::style::ExpandedLengthPercentageAuto::Length(value) => Some(value / scale),
            taffy::style::ExpandedLengthPercentageAuto::Percent(_)
            | taffy::style::ExpandedLengthPercentageAuto::Auto => None,
        })
    }

    /// Number of converted-margin reads, including reads on nodes with no timing.
    #[cfg(test)]
    pub(crate) fn margin_reads(&self) -> usize {
        self.margin_reads.get()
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
        let resized = self
            .row_bounds
            .insert(node, placement)
            .is_none_or(|previous| {
                previous.width.to_bits() != placement.width.to_bits()
                    || previous.height.to_bits() != placement.height.to_bits()
            });
        if resized {
            self.row_generation += 1;
        }
    }

    /// The `force_row_bounds` override of `node`, without counting a placement read.
    #[cfg(test)]
    pub(super) fn forced_row_bounds(&self, node: LayoutNode) -> Option<Placement> {
        self.row_bounds.get(&node).copied()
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
        test_count!(*self.row_reads.borrow_mut().entry(node).or_default());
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

    fn style(&self, node: LayoutNode) -> &taffy::Style {
        self.taffy
            .style(node.0)
            .unwrap_or_else(|error| unreachable!("live layout node style: {error}"))
    }

    /// The device-pixel gap between the columns of a row container, a percentage
    /// resolved against its content width `inner`.
    pub(super) fn column_gap(&self, node: LayoutNode, inner: f32) -> f32 {
        match self.style(node).gap.width.expand() {
            taffy::style::ExpandedLengthPercentage::Length(value) => value,
            taffy::style::ExpandedLengthPercentage::Percent(fraction) => fraction * inner,
        }
    }

    /// Whether `node` takes part in its parent's flex line: it is not absolutely
    /// positioned.
    pub(super) fn in_flow(&self, node: LayoutNode) -> bool {
        self.style(node).position != taffy::Position::Absolute
    }

    /// Whether `node` neither grows nor shrinks, so any layout of its parent gives it
    /// the same main size.
    pub(super) fn inflexible(&self, node: LayoutNode) -> bool {
        let style = self.style(node);
        style.flex_grow == 0.0 && style.flex_shrink == 0.0
    }

    /// The device-pixel horizontal margin box width of `node` from its last layout:
    /// its border box plus its declared left and right margins, a percentage resolved
    /// against `inner` and an automatic margin counted as zero.
    pub(super) fn outer_width(&self, node: LayoutNode, inner: f32) -> f32 {
        let margin = self.style(node).margin;
        let edge = |edge: LengthPercentageAuto| match edge.expand() {
            taffy::style::ExpandedLengthPercentageAuto::Length(value) => value,
            taffy::style::ExpandedLengthPercentageAuto::Percent(fraction) => fraction * inner,
            taffy::style::ExpandedLengthPercentageAuto::Auto => 0.0,
        };
        self.taffy.unrounded_layout(node.0).size.width + edge(margin.left) + edge(margin.right)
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
                    leaf_layout(inputs, style, leaf.copied(), &mut measure)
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
                    leaf_layout(inputs, style, leaf.copied(), &mut measure)
                });
        if let Err(error) = result {
            unreachable!("Taffy layout over live nodes: {error}");
        }
    }
}

/// Lays out one childless node: text through `measure`, images as replaced boxes, and
/// anything else (an empty `View`) as an empty box.
fn leaf_layout(
    inputs: taffy::LayoutInput,
    style: &taffy::Style,
    leaf: Option<Leaf>,
    measure: &mut impl FnMut(
        TextLeaf,
        taffy::Size<Option<f32>>,
        taffy::Size<AvailableSpace>,
    ) -> taffy::Size<f32>,
) -> taffy::LayoutOutput {
    match leaf {
        Some(Leaf::Text(text)) => taffy::compute_leaf_layout(
            inputs,
            style,
            |_, _| 0.0,
            |known, available| measure(text, known, available),
        ),
        Some(Leaf::Image(intrinsic)) => {
            let content = intrinsic.map_or(taffy::Size::ZERO, |intrinsic| {
                replaced_content(inputs, style, intrinsic)
            });
            taffy::compute_leaf_layout(inputs, style, |_, _| 0.0, |_, _| content)
        }
        None => taffy::compute_leaf_layout(inputs, style, |_, _| 0.0, |_, _| taffy::Size::ZERO),
    }
}

/// Content-box size of a replaced image box, in device pixels.
///
/// Mirrors how `compute_leaf_layout` resolves the box: a known dimension wins, then the
/// style size resolved against the parent (percentages included), each clamped by its
/// min/max. An axis that is still unknown follows the other through the natural
/// aspect ratio; with neither known, the natural size is scaled to satisfy min/max
/// as CSS 2.1 section 10.4 prescribes for replaced elements. `compute_leaf_layout` then
/// adds border and padding and clamps again, which leaves these sizes unchanged except
/// where a derived side itself violates its own min/max.
///
/// A declared `aspect_ratio` replaces the natural ratio (CSS Sizing 4 section 5.1). It
/// measures the border box, as it does on every box here and as `compute_leaf_layout`
/// applies it, while the natural ratio measures the content box. With neither axis
/// known, the natural width still sizes the box and the declared ratio its height.
fn replaced_content(
    inputs: taffy::LayoutInput,
    style: &taffy::Style,
    intrinsic: Intrinsic,
) -> taffy::Size<f32> {
    use taffy::{MaybeMath, MaybeResolve, ResolveOrZero};
    let calc = |_: *const (), _: f32| 0.0;
    let parent = inputs.parent_size;
    let inset = (style.padding.resolve_or_zero(parent.width, calc)
        + style.border.resolve_or_zero(parent.width, calc))
    .sum_axes();
    let size = match inputs.sizing_mode {
        taffy::SizingMode::ContentSize => inputs.known_dimensions,
        taffy::SizingMode::InherentSize => inputs
            .known_dimensions
            .or(style.size.maybe_resolve(parent, calc)),
    };
    // Unlike `compute_leaf_layout`, content sizing keeps the box's own min/max: flex
    // base sizes and automatic minimums are content sizes, and for a replaced box CSS
    // carries a cross-axis bound through the ratio into them (Flexbox 9.2.3 and 4.5).
    // Without it a max width would narrow the box but leave its height natural.
    let min = style.min_size.maybe_resolve(parent, calc);
    let max = style.max_size.maybe_resolve(parent, calc);
    // Every style here is border-box sized; the ratio applies to the content box.
    let resolved = taffy::Size {
        width: size
            .width
            .map(|width| (width.maybe_clamp(min.width, max.width) - inset.width).max(0.0)),
        height: size
            .height
            .map(|height| (height.maybe_clamp(min.height, max.height) - inset.height).max(0.0)),
    };
    if let Some(ratio) = style.aspect_ratio {
        return declared_ratio(resolved, ratio, inset, intrinsic, (min, max));
    }
    match (resolved.width, resolved.height) {
        (Some(width), Some(height)) => taffy::Size { width, height },
        (Some(width), None) => taffy::Size {
            width,
            height: width * intrinsic.height / intrinsic.width,
        },
        (None, Some(height)) => taffy::Size {
            width: height * intrinsic.width / intrinsic.height,
            height,
        },
        (None, None) => {
            let content = |bound: Option<f32>, inset: f32, unbounded: f32| {
                bound.map_or(unbounded, |bound| (bound - inset).max(0.0))
            };
            natural_within(
                intrinsic,
                Limits::new(
                    content(min.width, inset.width, 0.0),
                    content(max.width, inset.width, f32::INFINITY),
                ),
                Limits::new(
                    content(min.height, inset.height, 0.0),
                    content(max.height, inset.height, f32::INFINITY),
                ),
            )
        }
    }
}

/// `replaced_content` for a box that declares `ratio` (width over height of its border
/// box), given the content sizes `resolved` so far, its border and padding `inset` and
/// its resolved border-box `limits` (min, max).
fn declared_ratio(
    resolved: taffy::Size<Option<f32>>,
    ratio: f32,
    inset: taffy::Size<f32>,
    intrinsic: Intrinsic,
    (min, max): (taffy::Size<Option<f32>>, taffy::Size<Option<f32>>),
) -> taffy::Size<f32> {
    let border = match (resolved.width, resolved.height) {
        (Some(width), Some(height)) => return taffy::Size { width, height },
        (Some(width), None) => taffy::Size {
            width: width + inset.width,
            height: (width + inset.width) / ratio,
        },
        (None, Some(height)) => taffy::Size {
            width: (height + inset.height) * ratio,
            height: height + inset.height,
        },
        (None, None) => {
            let width = intrinsic.width + inset.width;
            // Core bounds the ratio to 2^-24..=2^24 and the natural width is positive, so
            // both sides are finite and positive, as `Intrinsic` requires.
            let natural = Intrinsic {
                width,
                height: width / ratio,
            };
            debug_assert!(Intrinsic::new(natural.width, natural.height).is_some());
            natural_within(
                natural,
                Limits::new(min.width.unwrap_or(0.0), max.width.unwrap_or(f32::INFINITY)),
                Limits::new(
                    min.height.unwrap_or(0.0),
                    max.height.unwrap_or(f32::INFINITY),
                ),
            )
        }
    };
    taffy::Size {
        width: (border.width - inset.width).max(0.0),
        height: (border.height - inset.height).max(0.0),
    }
}

/// Inclusive bounds of one axis, of the content box or, for a declared ratio, the border
/// box. `max` is never below `min`, which gives min the precedence the protocol
/// specifies when a style declares min above max.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Limits {
    min: f32,
    max: f32,
}

impl Limits {
    fn new(min: f32, max: f32) -> Self {
        Self {
            min,
            max: max.max(min),
        }
    }
}

/// The CSS 2.1 section 10.4 constraint table for a replaced element whose width and
/// height are both auto: the natural size, scaled uniformly into the bounds where
/// that is possible and clamped per axis only where it is not.
fn natural_within(natural: Intrinsic, horizontal: Limits, vertical: Limits) -> taffy::Size<f32> {
    let Intrinsic { width, height } = natural;
    // `Intrinsic` sides are positive, so both divisions are defined.
    let height_for = |width_side: f32| width_side * height / width;
    let width_for = |height_side: f32| height_side * width / height;
    let wide = width > horizontal.max;
    let narrow = width < horizontal.min;
    let tall = height > vertical.max;
    let short = height < vertical.min;
    let (fitted_width, fitted_height) = match (wide, narrow, tall, short) {
        (false, false, false, false) => (width, height),
        (true, _, false, false) => (horizontal.max, height_for(horizontal.max).max(vertical.min)),
        (_, true, false, false) => (horizontal.min, height_for(horizontal.min).min(vertical.max)),
        (false, false, true, _) => (width_for(vertical.max).max(horizontal.min), vertical.max),
        (false, false, _, true) => (width_for(vertical.min).min(horizontal.max), vertical.min),
        (true, _, true, _) => {
            if horizontal.max / width <= vertical.max / height {
                (horizontal.max, height_for(horizontal.max).max(vertical.min))
            } else {
                (width_for(vertical.max).max(horizontal.min), vertical.max)
            }
        }
        (_, true, _, true) => {
            if horizontal.min / width <= vertical.min / height {
                (width_for(vertical.min).min(horizontal.max), vertical.min)
            } else {
                (horizontal.min, height_for(horizontal.min).min(vertical.max))
            }
        }
        (_, true, true, _) => (horizontal.min, vertical.max),
        (true, _, _, true) => (horizontal.max, vertical.min),
    };
    taffy::Size {
        width: fitted_width,
        height: fitted_height,
    }
}

// GPUI `util::round_half_toward_zero`, which is crate-private there.
pub(super) fn round_half_toward_zero(value: f32) -> f32 {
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

/// Each side's border width, snapped like a stroke on its own.
fn border_sides(
    widths: Option<core::Edges<core::NonNegative>>,
    scale: f32,
) -> taffy::Rect<LengthPercentage> {
    let side = |width: core::NonNegative| {
        LengthPercentage::length(stroke(style::number(width.get()), scale))
    };
    widths.map_or_else(taffy::Rect::zero, |edges| taffy::Rect {
        top: side(edges.top),
        right: side(edges.right),
        bottom: side(edges.bottom),
        left: side(edges.left),
    })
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

/// One margin edge. Points scale to device pixels; auto is Taffy's auto margin.
fn margin_edge(value: core::MarginEdge, scale: f32) -> LengthPercentageAuto {
    match value {
        core::MarginEdge::Points(value) => offset(value.get(), scale),
        core::MarginEdge::Auto => LengthPercentageAuto::auto(),
    }
}

/// A row's cross-axis margins in points, before and after it: top and bottom across a
/// horizontal list, left and right across a vertical one. A list places its rows
/// itself, so an auto edge counts as zero there and the row still spans the list.
pub(super) fn cross_margins(
    margin: Option<core::Edges<core::MarginEdge>>,
    horizontal: bool,
) -> (f64, f64) {
    let points = |edge: core::MarginEdge| match edge {
        core::MarginEdge::Points(value) => value.get(),
        core::MarginEdge::Auto => 0.0,
    };
    margin.map_or((0.0, 0.0), |margin| {
        if horizontal {
            (points(margin.top), points(margin.bottom))
        } else {
            (points(margin.left), points(margin.right))
        }
    })
}

/// One box offset. Points scale to device pixels as margins do.
fn edge_offset(value: core::SignedLength, scale: f32) -> LengthPercentageAuto {
    match value {
        core::SignedLength::Auto => LengthPercentageAuto::auto(),
        core::SignedLength::Points(value) => offset(value.get(), scale),
        core::SignedLength::Percent(value) => {
            LengthPercentageAuto::percent(style::number(value.get() / 100.0))
        }
    }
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

/// What a node's kind lets its own style do to the flow of its children: its Taffy
/// overflow, and whether a declared `flex_wrap` takes effect.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Flow {
    overflow: taffy::Point<Overflow>,
    wraps: bool,
}

impl Flow {
    /// The flow of `state`'s node, which scrolls along `scroll`.
    pub(super) fn of(state: &NodeState, scroll: core::Scroll) -> Self {
        Self::from_parts(&state.content, state.clips, scroll)
    }

    /// The flow of a node holding `content`, with `overflow(clips, scroll)`. Only a View
    /// or Image that does not scroll may wrap. A paragraph or input keeps its one text
    /// leaf on one line, so wrapping lines packed at the start cannot stop the leaf
    /// stretching across it. A scroll container keeps its content on one line, so it
    /// still stretches the content across the viewport.
    pub(super) fn from_parts(content: &Content, clips: bool, scroll: core::Scroll) -> Self {
        Self {
            overflow: overflow(clips, scroll),
            wraps: matches!(content, Content::View | Content::Image(_))
                && !scroll.horizontal()
                && !scroll.vertical(),
        }
    }
}

/// Layout style of a `View` or paragraph container. Percentages are first bounded by
/// the ancestor growth `growth`; paint-only fields are ignored here. A container that
/// wraps packs its lines as its `align_content` says, at its cross start when it says
/// nothing (React Native's line packing); every other container keeps Taffy's
/// single-line defaults whatever it declares, so a style without `flex_wrap` maps as it
/// did before wrapping existed. `row_gap` and `column_gap` win over `gap` on their own
/// axis.
pub(super) fn container_style(
    input: &core::Style,
    flow: Flow,
    growth: f64,
    scale: f32,
) -> taffy::Style {
    let (style, _) = style::bounded_percentages(input, growth);
    let (flex_wrap, align_content) = lines(flow, style.flex_wrap, style.align_content);
    let row_gap = inset(
        style.resolved_row_gap().map_or(0.0, core::NonNegative::get),
        scale,
    );
    let column_gap = inset(
        style
            .resolved_column_gap()
            .map_or(0.0, core::NonNegative::get),
        scale,
    );
    let border = border_sides(style.border_width, scale);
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
            top: margin_edge(edges.top, scale),
            right: margin_edge(edges.right, scale),
            bottom: margin_edge(edges.bottom, scale),
            left: margin_edge(edges.left, scale),
        });
    let inset = style
        .inset
        .map_or_else(taffy::Rect::auto, |edges| taffy::Rect {
            top: edge_offset(edges.top, scale),
            right: edge_offset(edges.right, scale),
            bottom: edge_offset(edges.bottom, scale),
            left: edge_offset(edges.left, scale),
        });
    taffy::Style {
        display: Display::Flex,
        // Every other node stays relative, so each node is the containing block of its
        // absolute children.
        position: match style.position {
            Some(core::Position::Absolute) => taffy::Position::Absolute,
            None | Some(core::Position::Relative) => taffy::Position::Relative,
        },
        inset,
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
        border,
        align_items: match style.align {
            None | Some(core::Align::Stretch) => AlignItems::STRETCH,
            Some(core::Align::Start) => AlignItems::FLEX_START,
            Some(core::Align::Center) => AlignItems::CENTER,
            Some(core::Align::End) => AlignItems::FLEX_END,
        },
        align_self: align_self(style.align_self),
        aspect_ratio: style.aspect_ratio.map(|ratio| style::number(ratio.get())),
        align_content,
        flex_wrap,
        justify_content: match style.justify {
            None | Some(core::Justify::Start) => JustifyContent::FLEX_START,
            Some(core::Justify::Center) => JustifyContent::CENTER,
            Some(core::Justify::End) => JustifyContent::FLEX_END,
            Some(core::Justify::SpaceBetween) => JustifyContent::SPACE_BETWEEN,
            Some(core::Justify::SpaceAround) => JustifyContent::SPACE_AROUND,
            Some(core::Justify::SpaceEvenly) => JustifyContent::SPACE_EVENLY,
        },
        gap: taffy::Size {
            width: column_gap,
            height: row_gap,
        },
        flex_direction: match style.direction {
            Some(core::Direction::Row) => FlexDirection::Row,
            None | Some(core::Direction::Column) => FlexDirection::Column,
        },
        flex_basis: dimension(style.basis, scale),
        flex_grow: style::number(style.grow.map_or(0.0, core::NonNegative::get)),
        flex_shrink: style::number(style.shrink.map_or(1.0, core::NonNegative::get)),
        overflow: flow.overflow,
        scrollbar_width: 0.0,
        ..taffy::Style::default()
    }
}

/// Taffy's wrap and line packing for a container with `flow` that declares `wrap` and
/// `align`. Line packing is forced off wherever wrapping is: a container kept on one
/// line maps exactly as one that declares neither.
fn lines(
    flow: Flow,
    wrap: Option<core::FlexWrap>,
    align: Option<core::AlignContent>,
) -> (FlexWrap, AlignContent) {
    if !flow.wraps || wrap != Some(core::FlexWrap::Wrap) {
        return (FlexWrap::NoWrap, AlignContent::default());
    }
    let packing = match align {
        None | Some(core::AlignContent::Start) => AlignContent::FLEX_START,
        Some(core::AlignContent::Center) => AlignContent::CENTER,
        Some(core::AlignContent::End) => AlignContent::FLEX_END,
        Some(core::AlignContent::Stretch) => AlignContent::STRETCH,
        Some(core::AlignContent::SpaceBetween) => AlignContent::SPACE_BETWEEN,
        Some(core::AlignContent::SpaceAround) => AlignContent::SPACE_AROUND,
        Some(core::AlignContent::SpaceEvenly) => AlignContent::SPACE_EVENLY,
    };
    (FlexWrap::Wrap, packing)
}

/// Taffy's `align_self`; `None` defers to the parent's `align_items`.
fn align_self(value: Option<core::AlignSelf>) -> Option<AlignItems> {
    match value {
        None | Some(core::AlignSelf::Auto) => None,
        Some(core::AlignSelf::Start) => Some(AlignItems::FLEX_START),
        Some(core::AlignSelf::Center) => Some(AlignItems::CENTER),
        Some(core::AlignSelf::End) => Some(AlignItems::FLEX_END),
        Some(core::AlignSelf::Stretch) => Some(AlignItems::STRETCH),
    }
}

/// Native `NSStepper` frame after `sizeToFit`, in points (ST-0 probe).
pub(super) const STEPPER_WIDTH: f32 = 20.0;

/// See `STEPPER_WIDTH`.
pub(super) const STEPPER_HEIGHT: f32 = 26.0;

/// Gives a Stepper leaf its native frame on each axis its style leaves auto, rounded to
/// device pixels as declared points are. A declared width or height wins; min/max still
/// clamp. On an auto axis the frame is also the minimum (unless the style sets one), so
/// flex pressure never shrinks the control below its native size, as content-sized
/// leaves keep theirs. Applied at style conversion only, so a value change does no
/// layout work.
pub(super) fn stepper_intrinsic(style: &mut taffy::Style, scale: f32) {
    native_intrinsic(
        style,
        gpui::size(px(STEPPER_WIDTH), px(STEPPER_HEIGHT)),
        scale,
    );
}

/// Gives a native leaf the logical frame `native` on each axis its style leaves auto,
/// with `stepper_intrinsic`'s rules: device-rounded once, a declared side wins, and
/// on an auto axis the frame is also the minimum unless the style sets one. A date
/// Stepper passes its locale- and font-derived frame, which never follows the value,
/// so typing does no layout work.
pub(super) fn native_intrinsic(style: &mut taffy::Style, native: gpui::Size<Pixels>, scale: f32) {
    let length = |side: Pixels| Dimension::length(device(f32::from(side), scale));
    let floor = |side: Pixels| LengthPercentageAuto::length(device(f32::from(side), scale));
    if style.size.width == Dimension::auto() {
        style.size.width = length(native.width);
        if style.min_size.width == LengthPercentageAuto::auto() {
            style.min_size.width = floor(native.width);
        }
    }
    if style.size.height == Dimension::auto() {
        style.size.height = length(native.height);
        if style.min_size.height == LengthPercentageAuto::auto() {
            style.min_size.height = floor(native.height);
        }
    }
}

/// Overrides the point edges of the converted target margin with sampled values, using
/// the same scaling and bounds as target conversion. An auto edge keeps Taffy's auto
/// while its siblings animate.
pub(super) fn sampled_margin(style: &mut taffy::Style, sampled: [f32; 4], scale: f32) {
    let margin = &mut style.margin;
    for (edge, value) in [
        &mut margin.top,
        &mut margin.right,
        &mut margin.bottom,
        &mut margin.left,
    ]
    .into_iter()
    .zip(sampled)
    {
        if *edge != LengthPercentageAuto::auto() {
            *edge = offset(f64::from(value), scale);
        }
    }
}

/// `taffy` configured as every layout tree is, holding only a root styled `root_style`.
fn rooted_taffy(mut taffy: TaffyTree<Leaf>) -> (TaffyTree<Leaf>, LayoutNode) {
    // GPUI snaps absolute edges after layout; Taffy's own rounding would differ.
    taffy.disable_rounding();
    debug_assert_eq!(taffy.total_node_count(), 0);
    let root = new_leaf(&mut taffy, root_style());
    (taffy, root)
}

fn new_leaf(taffy: &mut TaffyTree<Leaf>, style: taffy::Style) -> LayoutNode {
    match taffy.new_leaf(style) {
        Ok(node) => LayoutNode(node),
        Err(error) => unreachable!("leaf creation is infallible: {error}"),
    }
}

/// Node capacity of `TaffyTree::new` in Taffy 0.15.0 (`src/tree/taffy_tree.rs:592`).
const TAFFY_DEFAULT_CAPACITY: usize = 16;

/// Ignore flex-item geometry so the root is the layer's sole containing block. The
/// ratio goes too: Taffy would carry a stretched width through it to an absolute box
/// whose insets already size it, so a modal would stop filling the window.
pub(super) fn layer_style(style: &mut taffy::Style) {
    style.position = taffy::Position::Absolute;
    style.inset = taffy::Rect::zero();
    style.size = taffy::Size::auto();
    style.min_size = taffy::Size::auto();
    style.max_size = taffy::Size::auto();
    style.margin = taffy::Rect::zero();
    style.flex_grow = 0.0;
    style.flex_shrink = 0.0;
    style.flex_basis = Dimension::auto();
    style.align_self = None;
    style.aspect_ratio = None;
}

/// The window root: a column filling its definite available space, as the element
/// renderer's `div().flex().flex_col().size_full()` did, and the containing block of
/// every layer.
fn root_style() -> taffy::Style {
    taffy::Style {
        position: taffy::Position::Relative,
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

/// Content-sized layer, independent of root flex placement and capped to the window.
pub(super) fn popover_style(style: &mut taffy::Style, window: gpui::Size<f32>, anchor_width: f32) {
    style.position = taffy::Position::Absolute;
    style.inset = taffy::Rect::auto();
    style.margin = taffy::Rect::zero();
    style.flex_grow = 0.0;
    style.flex_shrink = 0.0;
    style.flex_basis = Dimension::auto();
    style.align_self = None;
    let resolve = |dimension: LengthPercentageAuto, context| {
        dimension.resolve_to_option(context, |_, _| {
            unreachable!("Dekto never creates calc dimensions")
        })
    };
    style.max_size.width = LengthPercentageAuto::length(
        resolve(style.max_size.width, window.width)
            .unwrap_or(window.width)
            .min(window.width),
    );
    style.max_size.height = LengthPercentageAuto::length(
        resolve(style.max_size.height, window.height)
            .unwrap_or(window.height)
            .min(window.height),
    );
    if anchor_width > 0.0 {
        style.min_size.width = LengthPercentageAuto::length(
            resolve(style.min_size.width, window.width)
                .unwrap_or(0.0)
                .max(anchor_width),
        );
    }
}

/// A sheet panel: content-sized and out of root flex flow like a popover, with its
/// declared size and minimum honoured and its maximum capped to `window` (device
/// pixels) minus `SHEET_MARGIN` on every side. Paint places it (`sheet::place`), so
/// declared margins and insets are ignored. A percentage maximum resolves against the
/// window.
pub(super) fn sheet_style(style: &mut taffy::Style, window: gpui::Size<f32>, scale: f32) {
    style.position = taffy::Position::Absolute;
    style.inset = taffy::Rect::auto();
    style.margin = taffy::Rect::zero();
    style.flex_grow = 0.0;
    style.flex_shrink = 0.0;
    style.flex_basis = Dimension::auto();
    style.align_self = None;
    let margins = 2.0 * device(super::sheet::SHEET_MARGIN, scale);
    let cap = |dimension: LengthPercentageAuto, window: f32| {
        let available = (window - margins).max(0.0);
        let declared = dimension.resolve_to_option(window, |_, _| {
            unreachable!("Dekto never creates calc dimensions")
        });
        LengthPercentageAuto::length(declared.map_or(available, |max| max.min(available)))
    };
    style.max_size.width = cap(style.max_size.width, window.width);
    style.max_size.height = cap(style.max_size.height, window.height);
}

/// An outline row's native leading gutter (`outline::gutter`), `gutter` device pixels,
/// added before its declared leading padding, so the row's content starts after the
/// indentation and marker slot native paints and hits. `width` is the row's border-box
/// width in device pixels. Core paddings are points; the percentage arm only keeps the
/// match total, resolving as Taffy would for an island root. The gutter saturates at
/// `width`, so extreme levels leave the content zero wide instead of widening the row.
/// V1 is left to right.
pub(super) fn outline_gutter_style(style: &mut taffy::Style, gutter: f32, width: f32) {
    let declared = match style.padding.left.expand() {
        taffy::style::ExpandedLengthPercentage::Length(value) => value,
        taffy::style::ExpandedLengthPercentage::Percent(fraction) => fraction * width,
    };
    style.padding.left = LengthPercentage::length(declared + gutter.min(width.max(0.0)));
}

/// Split declarations own the main direction, both gaps and the single line of panes,
/// independently of style: a split's `gap`, `row_gap`, `column_gap`, `flex_wrap` and
/// `align_content` are stored without effect.
pub(super) fn split_container_style(style: &mut taffy::Style, split: core::Split, scale: f32) {
    let row = split.direction == core::Direction::Row;
    style.flex_wrap = FlexWrap::NoWrap;
    style.align_content = AlignContent::default();
    style.flex_direction = if row {
        FlexDirection::Row
    } else {
        FlexDirection::Column
    };
    let gap = LengthPercentage::length(crate::style::number(split.thickness.get()) * scale);
    style.gap = if row {
        taffy::Size {
            width: gap,
            height: LengthPercentage::length(0.0),
        }
    } else {
        taffy::Size {
            width: LengthPercentage::length(0.0),
            height: gap,
        }
    };
}

/// An active table cell's native geometry: an absolutely placed box `width` device
/// pixels wide, `left` device pixels from its row's padding-box start, filling the
/// row's padding box vertically. Owns position, inset, width and its limits, height,
/// margins, flex sizing, its own cross alignment and aspect ratio (which would derive
/// its height from its width and stop it filling the row); padding, border, the
/// alignment of its children, overflow and paint stay the app's.
pub(super) fn table_cell_style(style: &mut taffy::Style, left: f32, width: f32) {
    style.position = taffy::Position::Absolute;
    style.align_self = None;
    style.aspect_ratio = None;
    style.inset = taffy::Rect {
        left: LengthPercentageAuto::length(left),
        right: LengthPercentageAuto::auto(),
        top: LengthPercentageAuto::length(0.0),
        bottom: LengthPercentageAuto::length(0.0),
    };
    style.size = taffy::Size {
        width: Dimension::length(width),
        height: Dimension::auto(),
    };
    style.min_size.width = LengthPercentageAuto::length(width);
    style.max_size.width = LengthPercentageAuto::length(width);
    style.margin = taffy::Rect::zero();
    style.flex_basis = Dimension::auto();
    style.flex_grow = 0.0;
    style.flex_shrink = 0.0;
}

/// Replaces pane main-axis sizing, with `basis` points and the pane's `share` in what its
/// split has beyond the bases or short of them, and drops the aspect ratio, through which Taffy would
/// carry the native main-axis min and max to the cross size; other cross-axis
/// declarations remain effective.
pub(super) fn split_pane_style(
    style: &mut taffy::Style,
    pane: core::SplitPane,
    basis: f32,
    share: super::split::Share,
    row: bool,
    scale: f32,
) {
    style.aspect_ratio = None;
    style.flex_basis = Dimension::length(basis * scale);
    style.flex_grow = basis.max(1.0) * share.weight();
    style.flex_shrink = share.weight();
    let minimum = LengthPercentageAuto::length(crate::style::number(pane.min.get()) * scale);
    let maximum = pane.max.map_or(LengthPercentageAuto::auto(), |value| {
        LengthPercentageAuto::length(crate::style::number(value.get()) * scale)
    });
    if row {
        style.size.width = Dimension::auto();
        style.min_size.width = minimum;
        style.max_size.width = maximum;
        style.margin.left = LengthPercentageAuto::length(0.0);
        style.margin.right = LengthPercentageAuto::length(0.0);
    } else {
        style.size.height = Dimension::auto();
        style.min_size.height = minimum;
        style.max_size.height = maximum;
        style.margin.top = LengthPercentageAuto::length(0.0);
        style.margin.bottom = LengthPercentageAuto::length(0.0);
    }
}

#[cfg(test)]
mod tests {
    use super::{Intrinsic, Limits, natural_within};

    fn fit(min_width: f32, max_width: f32, min_height: f32, max_height: f32) -> (f32, f32) {
        let natural = Intrinsic::new(40.0, 20.0).expect("positive");
        let size = natural_within(
            natural,
            Limits::new(min_width, max_width),
            Limits::new(min_height, max_height),
        );
        (size.width, size.height)
    }

    #[test]
    fn every_row_of_the_replaced_constraint_table() {
        let open = f32::INFINITY;
        // Within bounds.
        assert_eq!(fit(0.0, open, 0.0, open), (40.0, 20.0));
        // One violation: scaled uniformly, then floored or capped by the other axis.
        assert_eq!(fit(0.0, 20.0, 0.0, open), (20.0, 10.0));
        assert_eq!(fit(0.0, 20.0, 15.0, open), (20.0, 15.0));
        assert_eq!(fit(80.0, open, 0.0, open), (80.0, 40.0));
        assert_eq!(fit(80.0, open, 0.0, 30.0), (80.0, 30.0));
        assert_eq!(fit(0.0, open, 0.0, 10.0), (20.0, 10.0));
        assert_eq!(fit(30.0, open, 0.0, 10.0), (30.0, 10.0));
        assert_eq!(fit(0.0, open, 40.0, open), (80.0, 40.0));
        assert_eq!(fit(0.0, 60.0, 40.0, open), (60.0, 40.0));
        // Both too large: the tighter ratio wins.
        assert_eq!(fit(0.0, 20.0, 0.0, 15.0), (20.0, 10.0));
        assert_eq!(fit(0.0, 30.0, 0.0, 10.0), (20.0, 10.0));
        // Both too small: the larger ratio wins.
        assert_eq!(fit(60.0, open, 40.0, open), (80.0, 40.0));
        assert_eq!(fit(100.0, open, 30.0, open), (100.0, 50.0));
        // Opposite violations: both bounds apply.
        assert_eq!(fit(50.0, open, 0.0, 10.0), (50.0, 10.0));
        assert_eq!(fit(0.0, 30.0, 30.0, open), (30.0, 30.0));
    }

    #[test]
    fn min_takes_precedence_over_a_smaller_max_and_sides_must_be_positive() {
        assert_eq!(fit(50.0, 10.0, 0.0, f32::INFINITY), (50.0, 25.0));
        for (width, height) in [
            (0.0, 1.0),
            (1.0, 0.0),
            (f32::NAN, 1.0),
            (1.0, f32::INFINITY),
        ] {
            assert!(Intrinsic::new(width, height).is_none());
        }
    }
}
