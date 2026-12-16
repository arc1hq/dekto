//! Bounded, native split sizing, divider bands and divider drags. Ordinary layout only
//! branches on the empty registry; all discovery and promotion live out of line here.
//!
//! Dividers. Each frame paints every divider after its split's panes, in the gap
//! between two consecutive in-flow panes, and records a pointer band over it at least
//! `DIVIDER_BAND` wide that occludes the panes and lies under anything painted later,
//! popovers and modals included. A collapsed first or last pane leaves an unpainted
//! band at the content edge, its grip. A primary press on a band starts a native drag
//! that resizes only the two panes either side, clamped to both panes' limits, and
//! collapses or restores a collapsible one at half its minimum. Under `drag: "last"`
//! a divider drag instead trades between the pane before it and the split's last
//! in-flow pane, as `NSTableView` column resizing does, and never collapses a pane;
//! `trade` is the one place that chooses the pair. The drag runs from pointer events
//! and tree state on the main thread; layout runs in the next frame. A divider's fill
//! is inset by `divider_inset` at both cross-axis ends; its band is not.
//!
//! Sizes. A pane has a size of its own, which a person, the app or a command gave it, and
//! the size it was laid out at, which is another wherever the split has more room or less
//! than the own sizes take. `tiers` says which panes take the difference, from the own
//! sizes alone, so a container resize changes none of them and the sizes in a given room
//! are the same by whatever way the split got there. What a person or a command does to
//! the panes makes the sizes on the screen the panes' own: a drag when it first moves
//! something and a collapse (`keep_own_sizes`), and a size command, which pins its pane for
//! a layout, once that layout is done. A pane that is expanded or shown again takes part
//! with the size it had of its own, and changes no other's.
//!
//! Events. After each resolution a shown, subscribed split posts one `split_change`
//! snapshot when its pane list, a pane's own size (by more than 0.01 pt) or a collapsed
//! state differs from the snapshot it last observed: a drag move, a request, a hide or
//! unhide, but not a container resize. Drag moves between two frames therefore post one
//! snapshot, and the transport keeps only the latest value per (split, `split`). A
//! drag's release posts the final `active: false` snapshot even when nothing changed.
//! The first resolution of a split posts nothing.
//!
//! Accessibility. Each divider between two in-flow panes publishes as a `Splitter`
//! whose value is its position from the content start; Increment, Decrement and
//! `SetValue` move it as a drag would, without collapsing either pane.
use super::{Pending, Renderer, concealed, layout, live, nodes::Slot, props};
use dekto_core::{
    ChangeSet, ColorValue, Direction, DividerDrag, Event, EventKind, NodeId, NodeMap, NodeRef,
    NodeSet, NonNegative, PaneCommand, PaneState, Position, SplitChange, SplitPane,
    SplitPaneSnapshot, Tree,
};
use gpui::{Bounds, CursorStyle, Pixels, Point, Window};
use std::collections::{HashMap, HashSet};
use tiers::{PINNED, Tiers, UNSIZED};

mod rows;
mod tiers;

pub(super) use tiers::Share;

/// How far one accessibility Increment or Decrement moves a divider, in points.
pub(super) const DIVIDER_STEP: f64 = 10.0;

/// Extra computes one frame spends on splits: of the window's layout, shared by every nested
/// split in it, and of each list row with a split, whose layout is its own.
pub(super) const MAX_SPLIT_PASSES: usize = 3;

/// The renderer's split state. Empty on a surface without splits, so each test of it
/// on an ordinary path costs one or two container `is_empty` checks, and in a commit a
/// flag besides.
#[derive(Default)]
pub(super) struct Splits {
    /// Every live slot whose props declare `split`; empty means layout takes the base
    /// path, with no split pass.
    pub(super) containers: HashSet<Slot>,
    /// Panes, bases and holding tier of each split container layout has seen. Named
    /// like the binding `record_frame` and `paint_reorder_preview` destructure it into.
    pub(super) split_layouts: HashMap<Slot, SplitLayout>,
    /// Whether a split's derived state was released since the last commit that read splits.
    /// A pane that left it in the same commit still has the size it gave.
    pub(super) released: bool,
    /// Panes that hold the top tiers in the next split layout, so their siblings absorb
    /// the change: those that a command sized and accessibility divider moves. Each is dropped
    /// once its split and those around it are laid out to the end; one in a row that no
    /// list has realized waits for that.
    pub(super) pins: NodeSet,
    /// The viewport split bases were last resolved for; a change rebases every split.
    viewport: Option<Viewport>,
    /// Promotion passes run in this measurement frame, shared by every nested split and
    /// capped at `MAX_SPLIT_PASSES`; a layout that starts a fresh frame resets it.
    pub(super) passes: usize,
    /// Whether the last preparation found a split in a list row, or a list realized one
    /// since.
    in_rows: bool,
    /// The measurement frame rows with splits were last laid out in.
    settled_in: Option<u64>,
}

/// Bitwise viewport identity avoids numerical tolerance in invalidation decisions.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct Viewport {
    width: u32,
    height: u32,
    scale: u32,
}

impl Viewport {
    fn of(bounds: Bounds<Pixels>, scale: f32) -> Self {
        Self {
            width: f32::from(bounds.size.width).to_bits(),
            height: f32::from(bounds.size.height).to_bits(),
            scale: scale.to_bits(),
        }
    }
}

#[derive(Clone, Copy)]
struct Pane {
    slot: Slot,
    declaration: SplitPane,
    /// Its own size within its limits, or the least it may have without one.
    basis: f32,
    tier: u16,
    share: Share,
    visited: bool,
}

/// Which laid-out sizes the panes of a split are to keep as their own.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Keep {
    #[default]
    Nothing,
    /// Those of the last layout: a command collapsed a pane that it had in flow.
    Last,
    /// Those of the next layout that is done: a pane is pinned for it.
    Next,
}

/// Retained bases and holding tier for one container. Bases are the panes' own sizes, so
/// neither a resize nor readback changes them, and a steady Taffy cache stays valid.
#[derive(Default)]
pub(super) struct SplitLayout {
    dirty: bool,
    panes: NodeMap<Pane>,
    children: Vec<NodeId>,
    /// The panes' tiers, and the one that takes the difference from their own sizes.
    tiers: Tiers,
    tier: u16,
    /// The points the panes shared in the last layout; `None` before it.
    room: Option<f64>,
    /// How often the current tier changed since the split's inputs did.
    moves: usize,
    keep: Keep,
    /// Whether the last layout ran out of computes with another tier to go on to.
    continuing: bool,
    /// Whether the split is in a list row, or is one. The row's layout sizes its panes then
    /// (`rows`), and the passes over the window leave it out.
    in_row: bool,
    direction: Option<Direction>,
    /// Pointer bands in child order, rebuilt with the panes; regions name them by index.
    bands: Vec<Band>,
    /// The last in-flow pane when the bands were built: the partner of every divider
    /// under `drag: "last"`. `None` only without in-flow panes.
    last: Option<NodeId>,
    /// The declaration the bands were built for; commits that change it dirty the cache.
    declaration: Option<dekto_core::Split>,
    phase: DragPhase,
    /// The panes as the last `split_change` would list them, kept whether or not JS
    /// subscribes; `None` until the split's first resolution, which posts nothing.
    observed: Option<Vec<SplitPaneSnapshot>>,
}

impl SplitLayout {
    /// Whether layout prepared this split's bands for its current declaration.
    pub(super) fn prepared(&self) -> bool {
        self.declaration.is_some()
    }

    /// The two panes a move of `band` trades size between, and whether the move may
    /// collapse one: the band's own panes under `drag: "adjacent"` and for edge grips,
    /// else the pane before the divider and the last in-flow pane, without collapse.
    /// The only reader of the `drag` rule, so pointer drags, cursors and
    /// accessibility moves always agree.
    fn trade(&self, band: Band) -> Trade {
        let rule = self
            .declaration
            .map_or(DividerDrag::Adjacent, |split| split.drag);
        match (rule, band.kind) {
            (DividerDrag::Adjacent, _) => Trade {
                leading: band.leading,
                trailing: band.trailing,
                collapse: true,
            },
            (DividerDrag::Last, BandKind::Divider) => {
                let Some(last) = self.last else {
                    unreachable!("a divider follows an in-flow pane, so one is last");
                };
                debug_assert_ne!(last, band.leading, "a divider's leading pane is never last");
                Trade {
                    leading: band.leading,
                    trailing: last,
                    collapse: false,
                }
            }
            // A grip's pane is already collapsed: the grip only restores it.
            (DividerDrag::Last, BandKind::LeadingGrip | BandKind::TrailingGrip) => Trade {
                leading: band.leading,
                trailing: band.trailing,
                collapse: false,
            },
        }
    }
}

/// The panes one divider move resizes, in child order; every other pane keeps its
/// size because the move keeps their sum.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Trade {
    leading: NodeId,
    trailing: NodeId,
    /// Whether a collapsible pane of the pair may collapse at half its minimum.
    collapse: bool,
}

impl Trade {
    /// The pair's limits as this move applies them.
    fn constraints(self, tree: &Tree) -> (Constraint, Constraint) {
        let limit = |id: NodeId| {
            let declared = Constraint::of(live(tree, id));
            Constraint {
                collapsible: declared.collapsible && self.collapse,
                ..declared
            }
        };
        (limit(self.leading), limit(self.trailing))
    }
}

/// Narrowest pointer band of a divider or grip, in points: `AppKit` makes a thin
/// divider's effective rect larger than the one it draws.
pub(super) const DIVIDER_BAND: f32 = 7.0;

/// Index of a band in its split's band list. Regions are a frame old, so a press
/// looks the index up again and ignores one that no longer exists.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct BandIndex(u16);

/// Ordinal of a divider among its split's dividers, grips excluded: divider `n` sits
/// after the split's `n`th in-flow pane. Accessibility names a divider by it, and an
/// action revalidates it against the current band list.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct DividerIndex(pub(super) u16);

/// What a divider publishes to assistive technology, in points from the split's
/// content-box start along its axis.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct DividerSemantics {
    pub(super) index: DividerIndex,
    /// The in-flow pane the divider follows.
    pub(super) leading: NodeId,
    pub(super) value: f64,
    /// The positions a drag could reach without collapsing either pane.
    pub(super) min: f64,
    pub(super) max: f64,
}

/// An accessibility request to move one divider.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum DividerMove {
    /// By this many points toward the content end (negative: toward the start).
    By(f64),
    /// To this position from the content start.
    To(f64),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum BandKind {
    /// Drawn in the gap between two in-flow panes.
    Divider,
    /// Unpainted, at the content start: drags the collapsed first pane back out.
    LeadingGrip,
    /// Unpainted, at the content end: drags the collapsed last pane back out.
    TrailingGrip,
}

/// One pointer band and the two panes its drag resizes, in child order. A grip's
/// collapsed pane is one of them and its in-flow neighbour the other.
#[derive(Clone, Copy, Debug)]
struct Band {
    kind: BandKind,
    leading: NodeId,
    trailing: NodeId,
}

/// Where a split's divider drag stands for the `active` flag of its snapshots: a
/// release leaves `Released` until the final `active: false` snapshot is posted.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum DragPhase {
    #[default]
    Idle,
    Active,
    Released,
}

/// The direction a divider can no longer move, for its one-way cursor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Limit {
    Free,
    /// The leading pane is at its smallest: the divider moves only toward the end.
    Minimum,
    /// The trailing pane is at its smallest: the divider moves only toward the start.
    Maximum,
}

/// A divider's resize cursor, and whether a held drag shows it window-wide.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct DividerCursor {
    pub(crate) style: CursorStyle,
    pub(crate) held: bool,
}

/// A held divider drag, the pointer claim of a press on a divider band. The panes keep
/// `span`, their sizes plus the divider while both show, so no other pane moves.
#[derive(Clone, Copy, Debug)]
pub(super) struct SplitDrag {
    split: NodeId,
    leading: NodeId,
    trailing: NodeId,
    row: bool,
    /// Main-axis pointer position, in points, at which the leading pane's unclamped
    /// size is zero.
    anchor: f64,
    span: f64,
    thickness: f64,
    limit: Limit,
    /// Whether the move may collapse a pane, from its `Trade`.
    collapse: bool,
    /// Whether the drag has changed a size. Until then it pins nothing and the sizes the
    /// panes have are not yet theirs, so a click on a divider keeps no squeeze.
    moved: bool,
}

/// Divider hover state of one surface, kept with its other pointer state; a held drag
/// is the pointer claim.
#[derive(Default)]
pub(super) struct DividerInput {
    /// The band whose region was topmost under the pointer when last resolved.
    hovered: Option<(NodeId, BandIndex)>,
}

/// A pane's declared limits along the split's axis, in points.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Constraint {
    min: f64,
    max: f64,
    collapsible: bool,
}

impl Constraint {
    fn of(node: NodeRef<'_>) -> Self {
        let declaration = props(node)
            .and_then(|props| props.split_pane)
            .unwrap_or_default();
        Self {
            min: declaration.min.get(),
            max: declaration.max.map_or(f64::INFINITY, NonNegative::get),
            collapsible: declaration.collapsible,
        }
    }
}

/// The two pane sizes a drag position gives; `None` collapses that pane, which keeps
/// its stored size to return to.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Placed {
    leading: Option<f64>,
    trailing: Option<f64>,
    limit: Limit,
}

/// Sizes the two panes of a drag when the leading pane's unclamped size is `raw`,
/// keeping `span`. As `NSSplitView` documents: a collapsible pane collapses once it
/// would be under half its minimum and returns at its minimum when the pointer comes
/// back, and the other pane then takes the whole span, up to its maximum. Otherwise
/// the leading size is clamped to both panes' minimums and maximums; contradictory
/// limits favour the trailing pane's minimum.
fn place(leading: Constraint, trailing: Constraint, span: f64, thickness: f64, raw: f64) -> Placed {
    let inner = (span - thickness).max(0.0);
    if leading.collapsible && raw < leading.min / 2.0 {
        return Placed {
            leading: None,
            trailing: Some(span.min(trailing.max)),
            limit: Limit::Minimum,
        };
    }
    if trailing.collapsible && inner - raw < trailing.min / 2.0 {
        return Placed {
            leading: Some(span.min(leading.max)),
            trailing: None,
            limit: Limit::Maximum,
        };
    }
    let (low, high) = travel(leading, trailing, inner);
    let size = raw.max(low).min(high).max(0.0);
    let at_minimum = !leading.collapsible && size <= low;
    let at_maximum = !trailing.collapsible && size >= high;
    Placed {
        leading: Some(size),
        trailing: Some((inner - size).max(0.0)),
        limit: match (at_minimum, at_maximum) {
            (true, false) => Limit::Minimum,
            (false, true) => Limit::Maximum,
            _ => Limit::Free,
        },
    }
}

/// The leading pane sizes a drag between two shown panes that share `inner` points may
/// clamp to, before contradictory limits resolve toward the trailing pane's minimum.
fn travel(leading: Constraint, trailing: Constraint, inner: f64) -> (f64, f64) {
    (
        leading.min.max(inner - trailing.max),
        leading.max.min(inner - trailing.min),
    )
}

fn resize_style(row: bool, limit: Limit) -> CursorStyle {
    match (row, limit) {
        (true, Limit::Free) => CursorStyle::ResizeLeftRight,
        (true, Limit::Minimum) => CursorStyle::ResizeRight,
        (true, Limit::Maximum) => CursorStyle::ResizeLeft,
        (false, Limit::Free) => CursorStyle::ResizeUpDown,
        (false, Limit::Minimum) => CursorStyle::ResizeDown,
        (false, Limit::Maximum) => CursorStyle::ResizeUp,
    }
}

/// `size` within the limits that `declaration` sets.
fn within(size: NonNegative, declaration: &SplitPane) -> NonNegative {
    match declaration.max {
        _ if size.get() < declaration.min.get() => declaration.min,
        Some(max) if size.get() > max.get() => max,
        _ => size,
    }
}

/// The points by which a size may move and still count as the same one.
const SIZE_TOLERANCE: f64 = 0.01;

/// The size a pane occupies now, in points: none while collapsed. `None` when it has
/// no native state, as a pane whose declaration a commit just reset.
fn shown_size(tree: &Tree, id: NodeId) -> Option<f64> {
    let state = tree.pane_state(id)?;
    Some(if state.collapsed {
        0.0
    } else {
        state.size.map_or(0.0, NonNegative::get)
    })
}

/// Device-pixel extents of a split's content box relative to its border box.
#[derive(Clone, Copy)]
struct Frame {
    main_start: f32,
    main_end: f32,
    cross_start: f32,
    cross_end: f32,
}

impl Frame {
    fn of(layout: &layout::LayoutTree, node: layout::LayoutNode, row: bool) -> Self {
        let placement = layout.placement(node);
        let padding = layout.padding(node);
        let border = layout.border(node);
        let left = border.left + padding.left;
        let right = placement.width - border.right - padding.right;
        let top = border.top + padding.top;
        let bottom = placement.height - border.bottom - padding.bottom;
        if row {
            Self {
                main_start: left,
                main_end: right,
                cross_start: top,
                cross_end: bottom,
            }
        } else {
            Self {
                main_start: top,
                main_end: bottom,
                cross_start: left,
                cross_end: right,
            }
        }
    }

    /// This frame with `inset` device pixels removed from both cross-axis ends, or
    /// `None` when that leaves nothing.
    fn inset(self, inset: f32) -> Option<Self> {
        (2.0 * inset < self.cross_end - self.cross_start).then_some(Self {
            cross_start: self.cross_start + inset,
            cross_end: self.cross_end - inset,
            ..self
        })
    }

    /// Snapped logical bounds of the main-axis span `start..end` across the content.
    fn rect(
        self,
        origin: layout::Origin,
        row: bool,
        start: f32,
        end: f32,
        scale: f32,
    ) -> Bounds<Pixels> {
        let main = (end - start).max(0.0);
        let cross = (self.cross_end - self.cross_start).max(0.0);
        let (x, y, width, height) = if row {
            (start, self.cross_start, main, cross)
        } else {
            (self.cross_start, start, cross, main)
        };
        layout::snapped(
            origin.x + x,
            origin.y + y,
            layout::Placement {
                x,
                y,
                width,
                height,
            },
            scale,
        )
    }
}

/// One band as a frame records it, in logical points.
pub(super) struct Divider {
    pub(super) index: BandIndex,
    /// The divider's ordinal; none for a grip.
    pub(super) ordinal: Option<DividerIndex>,
    /// The drawn divider and its declared colour, which the painter resolves; none for a
    /// grip, a zero thickness, panes that overlap or an inset that leaves no cross extent.
    pub(super) fill: Option<(Bounds<Pixels>, ColorValue)>,
    pub(super) band: Bounds<Pixels>,
}

/// Calls `visit` with every band of the split at `slot`, whose unsnapped device-pixel
/// border-box origin is `origin`, from this frame's layout. O(bands).
pub(super) fn dividers(
    layouts: &HashMap<Slot, SplitLayout>,
    nodes: &super::Nodes,
    layout: &layout::LayoutTree,
    slot: Slot,
    origin: layout::Origin,
    scale: f32,
    mut visit: impl FnMut(Divider),
) {
    let Some(cache) = layouts.get(&slot) else {
        unreachable!("queued for a registered split");
    };
    let Some(split) = cache.declaration else {
        unreachable!("layout prepared every registered split it paints");
    };
    let row = split.direction == Direction::Row;
    let frame = Frame::of(layout, nodes.get(slot).layout, row);
    let inset = crate::style::number(split.divider_inset.get()) * scale;
    // The fill alone is inset; bands keep the full cross extent.
    let drawn_frame = if inset > 0.0 {
        frame.inset(inset)
    } else {
        Some(frame)
    };
    let thickness = crate::style::number(split.thickness.get()) * scale;
    let band = thickness.max(DIVIDER_BAND * scale);
    let extent = |id: NodeId| {
        let Some(pane) = cache.panes.get(&id) else {
            unreachable!("bands name in-flow panes beside dividers");
        };
        let placement = layout.placement(nodes.get(pane.slot).layout);
        if row {
            (placement.x, placement.x + placement.width)
        } else {
            (placement.y, placement.y + placement.height)
        }
    };
    let mut dividers = 0_u16;
    for (index, entry) in cache.bands.iter().enumerate() {
        let index =
            BandIndex(u16::try_from(index).unwrap_or_else(|_| unreachable!("at most 257 bands")));
        let ordinal = (entry.kind == BandKind::Divider).then(|| {
            dividers += 1;
            DividerIndex(dividers - 1)
        });
        let (start, end, fill) = match entry.kind {
            BandKind::Divider => {
                let leading = extent(entry.leading).1;
                let trailing = extent(entry.trailing).0.max(leading);
                let middle = f32::midpoint(leading, trailing);
                let half = (trailing - leading).max(band) / 2.0;
                let drawn = drawn_frame
                    .filter(|_| thickness > 0.0 && trailing > leading)
                    .map(|drawn| {
                        (
                            drawn.rect(origin, row, leading, trailing, scale),
                            split.divider_color,
                        )
                    });
                (middle - half, middle + half, drawn)
            }
            BandKind::LeadingGrip => (frame.main_start, frame.main_start + band, None),
            BandKind::TrailingGrip => (frame.main_end - band, frame.main_end, None),
        };
        visit(Divider {
            index,
            ordinal,
            fill,
            band: frame.rect(origin, row, start, end, scale),
        });
    }
}

/// Whether `node` is a pane that is collapsed rather than hidden or an overlay.
fn collapsed_pane(renderer: &Renderer, node: NodeRef<'_>) -> bool {
    node.natively_concealed()
        && !props(node).is_some_and(|props| props.hidden || super::layer_closed(props))
        && !absolute(renderer, node)
}

/// Rebuilds a split's bands from its in-flow panes and collapsed edge panes.
fn rebuild_bands(renderer: &Renderer, tree: &Tree, cache: &mut SplitLayout) {
    cache.bands.clear();
    let mut previous = None;
    let mut first_collapsed = None;
    let mut last_collapsed = None;
    for &id in &cache.children {
        if cache.panes.contains_key(&id) {
            match (previous, first_collapsed) {
                (Some(leading), _) => cache.bands.push(Band {
                    kind: BandKind::Divider,
                    leading,
                    trailing: id,
                }),
                (None, Some(collapsed)) => cache.bands.push(Band {
                    kind: BandKind::LeadingGrip,
                    leading: collapsed,
                    trailing: id,
                }),
                (None, None) => {}
            }
            previous = Some(id);
            last_collapsed = None;
        } else if collapsed_pane(renderer, live(tree, id)) {
            if previous.is_none() && first_collapsed.is_none() {
                first_collapsed = Some(id);
            }
            if previous.is_some() {
                last_collapsed = Some(id);
            }
        }
        // Hidden children and overlays are not panes and leave the sequence as is.
    }
    if let (Some(leading), Some(collapsed)) = (previous, last_collapsed) {
        cache.bands.push(Band {
            kind: BandKind::TrailingGrip,
            leading,
            trailing: collapsed,
        });
    }
    cache.last = previous;
}

impl Renderer {
    /// Runs split preparation and bounded resolution around the ordinary compute.
    #[cold]
    #[inline(never)]
    pub(super) fn layout_splits(
        &mut self,
        tree: &mut Tree,
        bounds: Bounds<Pixels>,
        scale: f32,
        window: &Window,
    ) {
        self.prepare_splits(tree, bounds, scale);
        self.compute_base_layout(tree, bounds, scale, window);
        self.resolve_splits(tree, bounds, scale, window);
    }

    /// Invalidates direct split inputs and synchronizes command concealment atomically.
    #[cold]
    #[inline(never)]
    pub(super) fn commit_splits(
        &mut self,
        tree: &Tree,
        changes: &ChangeSet,
        pending: &mut Pending,
    ) {
        self.splits.released = false;
        self.splits.pins.extend(
            changes
                .split_requests
                .iter()
                .filter(|command| command.sized)
                .map(|command| command.id),
        );
        let mut affected = NodeSet::default();
        for change in &changes.live {
            if change.children || change.split() || change.style {
                affected.insert(change.id);
            }
            if change.created || change.parent || change.hidden || change.style || change.split() {
                if let Some(parent) = live(tree, change.id).parent() {
                    affected.insert(parent.id());
                }
                // The split it left sized it and may have concealed it.
                if change.parent
                    && let Some(slot) = self.nodes.slot(change.id)
                {
                    self.queue_restyle(slot);
                    let node = live(tree, change.id);
                    let state = self.nodes.get(slot);
                    let settled = !state.marks.fresh && !state.marks.retire;
                    if settled && state.hidden != concealed(node) {
                        self.refresh_props(slot, node, false, pending);
                    }
                }
            }
        }
        for PaneCommand { id, .. } in &changes.split_requests {
            let Some(parent) = tree.get(*id).and_then(NodeRef::parent) else {
                continue;
            };
            affected.insert(parent.id());
            if let Some(cache) = self
                .nodes
                .slot(parent.id())
                .and_then(|slot| self.splits.split_layouts.get_mut(&slot))
            {
                let collapses = cache.panes.contains_key(id)
                    && tree.pane_state(*id).is_some_and(|state| state.collapsed);
                if collapses {
                    cache.keep = Keep::Last;
                }
            }
        }
        let containers: Vec<_> = self.splits.containers.iter().copied().collect();
        for slot in containers {
            let id = self.nodes.get(slot).id;
            if affected.contains(&id) {
                self.splits.split_layouts.entry(slot).or_default().dirty = true;
                self.refresh_split_children(tree, slot, false, pending);
            }
        }
        // Clearing a container declaration restores ordinary child sizing and reveals
        // collapsed children without dropping their native stored sizes.
        let removed: Vec<_> = self
            .splits
            .split_layouts
            .keys()
            .copied()
            .filter(|slot| !self.splits.containers.contains(slot))
            .collect();
        for slot in removed {
            self.splits.split_layouts.remove(&slot);
            if self.nodes.occupied(slot) {
                self.queue_restyle(slot);
                self.refresh_split_children(tree, slot, true, pending);
            }
        }
    }

    /// Reads the props of each child of `slot`, which is or was a split, as native state
    /// may conceal it now or no longer. A child may have no derived state yet, or none any
    /// more, if the commit re-reads its parent's children: `finish` then derives it from the
    /// same tree, or it became a row, which the list's window realizes. Or the commit
    /// releases the split, and what it took in has no state to bring in step.
    fn refresh_split_children(
        &mut self,
        tree: &Tree,
        slot: Slot,
        restyle: bool,
        pending: &mut Pending,
    ) {
        let state = self.nodes.get(slot);
        let unsettled = state.marks.children || state.marks.retire;
        for child in live(tree, state.id).children() {
            if let Some(child_slot) = self.nodes.slot(child.id()) {
                self.refresh_props(child_slot, child, restyle, pending);
            } else if !unsettled {
                unreachable!("a settled split's children own derived state");
            }
        }
    }

    /// Rebases native sizes and tiers only when layout inputs change.
    #[cold]
    #[inline(never)]
    pub(super) fn prepare_splits(&mut self, tree: &mut Tree, bounds: Bounds<Pixels>, scale: f32) {
        let viewport = Viewport::of(bounds, scale);
        // Queued styles may resize an ancestor without changing the window. Rebase
        // nested splits together before Taffy runs, rather than chasing parent
        // dimensions with one compute per nesting level.
        let resized = self.splits.viewport != Some(viewport)
            || !self.restyle.is_empty()
            || self.splits.split_layouts.values().any(|cache| cache.dirty);
        self.splits.viewport = Some(viewport);
        let mut layouts = std::mem::take(&mut self.splits.split_layouts);
        for &slot in &self.splits.containers {
            // New with this commit, or in a row a list realized without laying it out.
            layouts.entry(slot).or_insert_with(|| SplitLayout {
                dirty: true,
                ..SplitLayout::default()
            });
        }
        self.splits.in_rows = false;
        let mut invalidated = NodeSet::default();
        for (&slot, cache) in &mut layouts {
            if cache.keep == Keep::Last && self.shown(tree, self.nodes.get(slot).id) {
                keep_own_sizes(tree, cache);
            }
            // A split that a commit takes out of a row is read again below, as `resized` holds:
            // the node that moved, or that is no longer a row, has its style converted.
            cache.in_row = self.in_row(slot);
            if cache.in_row {
                self.splits.in_rows = true;
                self.prepare_split_in_row(tree, slot, cache, resized, &mut invalidated);
            } else if cache.dirty || resized {
                self.rebase_split(tree, slot, cache);
            }
        }
        self.splits.split_layouts = layouts;
    }

    /// Reads the panes of the split at `slot` again, with the sizes they have of their own,
    /// and picks the tier for the room the last layout gave them: the same one in a frame
    /// that does not resize the split. Queues the conversion of each pane whose sizing
    /// changes; returns whether one did, or anything else that decides the split's own size.
    fn rebase_split(&mut self, tree: &Tree, slot: Slot, cache: &mut SplitLayout) -> bool {
        cache.dirty = false;
        cache.continuing = false;
        cache.moves = 0;
        for pane in cache.panes.values_mut() {
            pane.visited = false;
        }
        let id = self.nodes.get(slot).id;
        let declaration = props(live(tree, id)).and_then(|props| props.split);
        let gap = |split: Option<dekto_core::Split>| split.map(|split| split.thickness);
        let mut resized = gap(cache.declaration) != gap(declaration);
        cache.declaration = declaration;
        let direction = cache.declaration.map(|split| split.direction);
        let direction_changed = cache.direction != direction;
        resized |= direction_changed;
        cache.direction = direction;
        if direction_changed {
            cache.room = None;
        }
        cache.tiers.clear();
        cache.keep = Keep::Nothing;
        cache.children.clear();
        cache
            .children
            .extend(live(tree, id).children().map(NodeRef::id));
        for &id in &cache.children {
            let node = live(tree, id);
            if concealed(node) || absolute(self, node) {
                continue;
            }
            let Some(child_slot) = self.nodes.slot(id) else {
                unreachable!("split children own derived state");
            };
            let declaration = props(node)
                .and_then(|props| props.split_pane)
                .unwrap_or_default();
            // An undeclared pane has no native state before its first layout.
            let state = tree.pane_state(id).copied().unwrap_or_default();
            let tier = if self.splits.pins.contains(&id) || self.divider_drags(id) {
                PINNED + declaration.priority.get()
            } else if state.own.is_none() {
                UNSIZED
            } else {
                declaration.priority.get()
            };
            let basis = within(state.own.unwrap_or(NonNegative::ZERO), &declaration);
            cache.tiers.add(
                tier,
                basis.get(),
                declaration.min.get(),
                declaration.max.map_or(f64::INFINITY, NonNegative::get),
            );
            if tier >= PINNED {
                cache.keep = Keep::Next;
            }
            let basis = crate::style::number(basis.get());
            let pane = Pane {
                slot: child_slot,
                declaration,
                basis,
                tier,
                share: Share::default(),
                visited: true,
            };
            let previous = cache.panes.insert(id, pane);
            let changed = direction_changed
                || previous.is_none_or(|old| {
                    old.declaration != declaration || old.basis.to_bits() != basis.to_bits()
                });
            if changed {
                self.queue_restyle(child_slot);
                resized = true;
            } else if let (Some(old), Some(pane)) = (previous, cache.panes.get_mut(&id)) {
                pane.share = old.share;
            }
        }
        cache.panes.retain(|_, pane| {
            resized |= !pane.visited;
            pane.visited
        });
        rebuild_bands(self, tree, cache);
        cache.tiers.finish();
        let current = cache.tiers.current(cache.room);
        resized |= self.share_tiers(cache, current);
        resized
    }

    /// Makes `current` the tier that takes the difference from the panes' own sizes. Queues
    /// the conversion of each pane whose share that changes; returns whether one did.
    fn share_tiers(&mut self, cache: &mut SplitLayout, current: u16) -> bool {
        cache.tier = current;
        let mut changed = false;
        for pane in cache.panes.values_mut() {
            let share = Share::of(pane.tier, current);
            if pane.share != share {
                pane.share = share;
                self.queue_restyle(pane.slot);
                changed = true;
            }
        }
        changed
    }

    /// Reads the room that the layout just computed left the panes of the split at `slot`,
    /// and returns the tier to go on to if its own is not the one for that room.
    fn next_tier(&self, slot: Slot, cache: &mut SplitLayout, scale: f32) -> Option<u16> {
        let Some(declaration) = cache.declaration else {
            unreachable!("layout prepared every split it computes");
        };
        let row = declaration.direction == Direction::Row;
        let frame = Frame::of(&self.layout, self.nodes.get(slot).layout, row);
        let gaps = cache.panes.len().saturating_sub(1);
        // The protocol caps this count at 255.
        let gaps = f64::from(u8::try_from(gaps).unwrap_or_else(|_| unreachable!("bounded panes")));
        let room = f64::from((frame.main_end - frame.main_start) / scale)
            - declaration.thickness.get() * gaps;
        cache.room = Some(room);
        // A split whose room follows only its ancestors settles once those have, so it moves
        // at most once for each of them. One whose room followed its own tier might never.
        let settling = cache.moves <= self.splits.containers.len();
        let next = cache.tiers.current(cache.room);
        (next != cache.tier && settling).then_some(next)
    }

    /// Moves a split on to tier `next`.
    fn move_to_tier(&mut self, cache: &mut SplitLayout, next: u16) {
        cache.moves += 1;
        self.share_tiers(cache, next);
    }

    /// Moves every split on to the tier for its room within one shared budget, and stores
    /// the sizes.
    #[cold]
    #[inline(never)]
    pub(super) fn resolve_splits(
        &mut self,
        tree: &mut Tree,
        bounds: Bounds<Pixels>,
        scale: f32,
        window: &Window,
    ) {
        loop {
            let mut layouts = std::mem::take(&mut self.splits.split_layouts);
            let mut moved = false;
            for (&slot, cache) in &mut layouts {
                if cache.in_row {
                    continue;
                }
                cache.continuing = false;
                if !self.shown(tree, self.nodes.get(slot).id) {
                    continue;
                }
                if let Some(next) = self.next_tier(slot, cache, scale) {
                    if self.splits.passes == MAX_SPLIT_PASSES {
                        cache.continuing = true;
                        continue;
                    }
                    self.move_to_tier(cache, next);
                    moved = true;
                }
            }
            self.splits.split_layouts = layouts;
            if !moved {
                break;
            }
            self.convert_styles(tree, scale);
            self.compute_full_layout(bounds, scale, window);
            self.counters.split_computes += 1;
            self.splits.passes += 1;
        }
        self.store_resolved_sizes(tree, scale, window, false);
        self.drop_pins(tree, false);
        self.observe_splits(tree, false);
    }

    /// Whether a shown split, of those in list rows or of the others, goes on in the next
    /// frame. The room of any split in it may still change then, so none keeps sizes yet.
    fn unsettled(&self, tree: &Tree, in_rows: bool) -> bool {
        self.splits.split_layouts.iter().any(|(&slot, cache)| {
            cache.continuing && cache.in_row == in_rows && self.shown(tree, self.nodes.get(slot).id)
        })
    }

    /// Drops the pins of the panes whose splits were just laid out to the end, those in list
    /// rows or the others, and of panes that are gone.
    fn drop_pins(&mut self, tree: &Tree, in_rows: bool) {
        if self.splits.pins.is_empty() {
            return;
        }
        let unsettled = self.unsettled(tree, in_rows);
        let mut pins = std::mem::take(&mut self.splits.pins);
        pins.retain(|&id| match self.nodes.slot(id) {
            Some(slot) => unsettled || self.in_row(slot) != in_rows,
            None => tree.get(id).is_some(),
        });
        self.splits.pins = pins;
    }

    /// Stores every shown pane's laid-out size that moved by more than 0.01 pt, has the
    /// panes keep the sizes that are theirs now if every split is done, and asks for the
    /// frame a capped resolution continues in. Of the splits in list rows, or of the
    /// others, as `in_rows` says. Returns whether a size moved.
    fn store_resolved_sizes(
        &mut self,
        tree: &mut Tree,
        scale: f32,
        window: &Window,
        in_rows: bool,
    ) -> bool {
        let mut values_changed = false;
        let unsettled = self.unsettled(tree, in_rows);
        let mut layouts = std::mem::take(&mut self.splits.split_layouts);
        for (&slot, cache) in &mut layouts {
            if cache.in_row != in_rows || !self.shown(tree, self.nodes.get(slot).id) {
                continue;
            }
            let row = self.layout.is_row(self.nodes.get(slot).layout);
            // A split that never had any room gave its panes no sizes to keep.
            let sized = !unsettled && cache.room.is_some_and(|room| room > 0.0);
            for (&id, pane) in &cache.panes {
                let size = f64::from(
                    main(self.layout.placement(self.nodes.get(pane.slot).layout), row) / scale,
                );
                // Taffy may overflow for hostile constraints; protocol state stays in
                // its finite point domain even when the visual box is larger.
                let size = NonNegative::new(size.clamp(0.0, 16_777_216.0))
                    .unwrap_or_else(|_| unreachable!("finite layout size"));
                let mut state = tree.pane_state(id).copied().unwrap_or_default();
                let previous = state;
                if state
                    .size
                    .is_none_or(|old| (old.get() - size.get()).abs() > SIZE_TOLERANCE)
                {
                    state.size = Some(size);
                    values_changed = true;
                }
                if sized {
                    match state.own {
                        None => state.own = Some(size),
                        // What was asked for holds, also where there was no room for it.
                        Some(own) if pane.tier >= PINNED => {
                            state.own = Some(within(own, &pane.declaration));
                        }
                        Some(_) if cache.keep == Keep::Next => state.own = Some(size),
                        Some(_) => {}
                    }
                }
                if state != previous {
                    tree.ensure_pane_state(id)
                        .unwrap_or_else(|error| unreachable!("live pane: {error}"));
                    tree.set_pane_state(id, state);
                }
            }
            if sized {
                cache.keep = Keep::Nothing;
            }
        }
        self.splits.split_layouts = layouts;
        if unsettled {
            window.request_animation_frame();
        }
        if values_changed {
            // Geometry changed with the sizes, so the layout generation rebuilds the
            // snapshot anyway; a value-only change refreshes divider values in place.
            self.a11y_values_changed();
        }
        values_changed
    }

    /// Posts one `split_change` for each shown, subscribed split whose panes differ
    /// from the snapshot it last observed, and the final `active: false` snapshot that a
    /// released drag owes even when nothing changed. The first observation of a split
    /// posts nothing. A hidden or detached split owes nothing: its pending release
    /// snapshot is dropped. Allocates only when a snapshot changes; O(children) per
    /// registered split, after the resolution that already read every pane. Of the splits in
    /// list rows, or of the others, as `in_rows` says.
    fn observe_splits(&mut self, tree: &Tree, in_rows: bool) {
        let mut layouts = std::mem::take(&mut self.splits.split_layouts);
        for (&slot, cache) in &mut layouts {
            if cache.in_row != in_rows {
                continue;
            }
            let id = self.nodes.get(slot).id;
            let released = cache.phase == DragPhase::Released;
            if released {
                cache.phase = DragPhase::Idle;
            }
            // An unprepared cache has no child list yet; it must not become the
            // first observation, which would make the real first resolution post.
            if !cache.prepared() || !self.shown(tree, id) {
                continue;
            }
            let first = cache.observed.is_none();
            let changed = !self.observation_current(tree, cache);
            if changed {
                let mut observed = cache.observed.take().unwrap_or_default();
                observed.clear();
                self.snapshot_panes(tree, cache, |pane| observed.push(pane));
                cache.observed = Some(observed);
            }
            let subscribed = props(live(tree, id))
                .and_then(|props| props.split)
                .is_some_and(|split| split.split_change);
            let observed = cache.observed.as_deref().unwrap_or_default();
            // Every child of a split may be hidden; an empty snapshot is not wire.
            if first || !(changed || released) || !subscribed || observed.is_empty() {
                continue;
            }
            let Ok(change) = SplitChange::new(observed.into(), cache.phase == DragPhase::Active)
            else {
                unreachable!("core caps a split View at MAX_SPLIT_PANES children");
            };
            self.focus.post(Event {
                node: id,
                kind: EventKind::SplitChange(Box::new(change)),
            });
        }
        self.splits.split_layouts = layouts;
    }

    /// Whether `cache`'s observed snapshot still lists the split's panes: the same
    /// nodes in order, collapsed states, and own sizes within 0.01 pt. Allocates nothing.
    fn observation_current(&self, tree: &Tree, cache: &SplitLayout) -> bool {
        let Some(observed) = &cache.observed else {
            return false;
        };
        let mut panes = observed.iter();
        let mut current = true;
        self.snapshot_panes(tree, cache, |pane| {
            current &= panes.next().is_some_and(|old| {
                old.node == pane.node
                    && old.collapsed == pane.collapsed
                    && (old.size.get() - pane.size.get()).abs() <= SIZE_TOLERANCE
            });
        });
        current && panes.next().is_none()
    }

    /// Calls `visit` with each pane of the split as `split_change` lists it, in child
    /// order: in-flow and collapsed panes, never hidden children or overlays. Each reports
    /// its own size within its limits, which a collapsed one returns to.
    fn snapshot_panes(
        &self,
        tree: &Tree,
        cache: &SplitLayout,
        mut visit: impl FnMut(SplitPaneSnapshot),
    ) {
        for &id in &cache.children {
            let declaration = if let Some(pane) = cache.panes.get(&id) {
                pane.declaration
            } else if collapsed_pane(self, live(tree, id)) {
                props(live(tree, id))
                    .and_then(|props| props.split_pane)
                    .unwrap_or_default()
            } else {
                continue;
            };
            let state = tree.pane_state(id).copied().unwrap_or_default();
            let size = state.own.or(state.size).unwrap_or(NonNegative::ZERO);
            visit(SplitPaneSnapshot {
                node: id,
                size: within(size, &declaration),
                collapsed: state.collapsed,
            });
        }
    }

    /// Lays the whole tree out again at the frame's bounds after split or toolbar
    /// passes changed styles or child lists; Taffy reuses every result they left clean.
    pub(super) fn compute_full_layout(
        &mut self,
        bounds: Bounds<Pixels>,
        scale: f32,
        window: &Window,
    ) {
        let root = self.nodes.get(self.root).layout;
        let Self {
            layout,
            nodes,
            counters,
            ..
        } = self;
        layout.compute(
            root,
            f32::from(bounds.size.width) * scale,
            f32::from(bounds.size.height) * scale,
            |layout::TextLeaf(slot), known, available| {
                nodes
                    .get_mut(slot)
                    .measure(known, available, scale, window.text_system(), counters)
            },
        );
    }
}

/// Whether `node` is absolutely positioned, which takes it out of its split's panes.
pub(super) fn absolute(renderer: &Renderer, node: NodeRef<'_>) -> bool {
    props(node).is_some_and(|props| {
        super::overlay::effective(props, renderer.activity(node.id(), props)).position
            == Some(Position::Absolute)
    })
}

fn main(placement: layout::Placement, row: bool) -> f32 {
    if row {
        placement.width
    } else {
        placement.height
    }
}

#[cold]
#[inline(never)]
pub(super) fn override_style(
    node: NodeRef<'_>,
    nodes: &super::Nodes,
    layouts: &HashMap<Slot, SplitLayout>,
    scale: f32,
    style: &mut taffy::Style,
) {
    if let Some(split) = props(node).and_then(|props| props.split) {
        layout::split_container_style(style, split, scale);
    }
    if let Some(parent) = node.parent().and_then(|parent| nodes.slot(parent.id()))
        && let Some(cache) = layouts.get(&parent)
        && let Some(pane) = cache.panes.get(&node.id())
    {
        layout::split_pane_style(
            style,
            pane.declaration,
            pane.basis,
            pane.share,
            node.parent()
                .and_then(props)
                .and_then(|props| props.split)
                .is_some_and(|split| split.direction == Direction::Row),
            scale,
        );
    }
}

impl Renderer {
    /// Whether a held drag that has moved resizes pane `id`, which layout then keeps rigid.
    fn divider_drags(&self, id: NodeId) -> bool {
        self.pointer
            .get::<SplitDrag>()
            .is_some_and(|drag| drag.moved && (drag.leading == id || drag.trailing == id))
    }

    /// A primary press at `position`, before it would focus, press, select or arm a
    /// reorder: on a divider band, starts a drag and returns true, so the caller skips
    /// all of those. The press changes no size. Free without splits.
    pub(crate) fn press_divider(&mut self, tree: &Tree, position: Point<Pixels>) -> bool {
        if self.splits.split_layouts.is_empty() {
            return false;
        }
        // A press while a drag is held means its release never arrived.
        self.end_split_drag(true);
        let Some((split, index)) = self.hits.divider_at(position) else {
            return false;
        };
        let Some(slot) = self.nodes.slot(split) else {
            return false;
        };
        let Some((band, trade)) = self.splits.split_layouts.get(&slot).and_then(|cache| {
            let band = cache.bands.get(usize::from(index.0)).copied()?;
            Some((band, cache.trade(band)))
        }) else {
            return false;
        };
        if !self.drag_valid(tree, split, trade.leading, trade.trailing) {
            return false;
        }
        let Some(declaration) = props(live(tree, split)).and_then(|props| props.split) else {
            unreachable!("drag_valid checked the declaration");
        };
        let Some(painted) = self.nodes.get(slot).painted else {
            return false;
        };
        let row = declaration.direction == Direction::Row;
        let thickness = declaration.thickness.get();
        let Some(leading) = shown_size(tree, trade.leading) else {
            unreachable!("drag_valid checked native state");
        };
        let span = span(tree, trade.leading, trade.trailing, thickness);
        let scale = self.scale.unwrap_or(1.0);
        let frame = Frame::of(&self.layout, self.nodes.get(slot).layout, row);
        let edge = |offset: f32| {
            let origin = if row {
                painted.bounds.origin.x
            } else {
                painted.bounds.origin.y
            };
            f64::from(f32::from(origin) + offset / scale)
        };
        let pointer = main_pointer(position, row);
        let anchor = match band.kind {
            BandKind::Divider => pointer - leading,
            BandKind::LeadingGrip => edge(frame.main_start),
            BandKind::TrailingGrip => edge(frame.main_end) - (span - thickness).max(0.0),
        };
        let limit = match band.kind {
            BandKind::Divider => {
                let (leading_limits, trailing_limits) = trade.constraints(tree);
                place(leading_limits, trailing_limits, span, thickness, leading).limit
            }
            BandKind::LeadingGrip => Limit::Minimum,
            BandKind::TrailingGrip => Limit::Maximum,
        };
        self.start_claim(
            tree,
            SplitDrag {
                split,
                leading: trade.leading,
                trailing: trade.trailing,
                row,
                anchor,
                span,
                thickness,
                limit,
                collapse: trade.collapse,
                moved: false,
            },
        );
        self.cache_mut(slot).phase = DragPhase::Active;
        true
    }

    /// A pointer move to `position` with the primary button `held` or not: moves a
    /// held divider drag there. A move without the button ends the drag as a release
    /// does, because that release went elsewhere. Writes both panes' native state and
    /// restyles nothing itself: the next frame lays them out. Returns whether a frame
    /// is needed. Free without a drag.
    pub(crate) fn drag_split(
        &mut self,
        tree: &mut Tree,
        position: Point<Pixels>,
        held: bool,
    ) -> bool {
        let Some(drag) = self.pointer.get_mut::<SplitDrag>() else {
            return false;
        };
        if !held {
            self.end_split_drag(true);
            return true;
        }
        let (leading_limits, trailing_limits) = Trade {
            leading: drag.leading,
            trailing: drag.trailing,
            collapse: drag.collapse,
        }
        .constraints(tree);
        if !drag.moved {
            // The split may have been resized since the press.
            drag.span = span(tree, drag.leading, drag.trailing, drag.thickness);
        }
        let placed = place(
            leading_limits,
            trailing_limits,
            drag.span,
            drag.thickness,
            main_pointer(position, drag.row) - drag.anchor,
        );
        let cursor = placed.limit != drag.limit;
        drag.limit = placed.limit;
        let first = !drag.moved;
        if first
            && !moves(tree, drag.leading, placed.leading)
            && !moves(tree, drag.trailing, placed.trailing)
        {
            return cursor;
        }
        drag.moved = true;
        let drag = *drag;
        let Some(slot) = self.nodes.slot(drag.split) else {
            unreachable!("commits end a drag whose split is destroyed");
        };
        if first {
            keep_own_sizes(tree, self.cache_mut(slot));
        }
        let leading = write_pane(tree, drag.leading, placed.leading);
        let trailing = write_pane(tree, drag.trailing, placed.trailing);
        if leading.concealment {
            self.sync_concealment(tree, drag.leading);
        }
        if trailing.concealment {
            self.sync_concealment(tree, drag.trailing);
        }
        if leading.concealment || trailing.concealment {
            self.after_native_concealment(tree);
        }
        let changed = leading.changed || trailing.changed;
        if changed {
            self.cache_mut(slot).dirty = true;
        }
        changed || cursor
    }

    /// Ends a held divider drag, if any, and unpins its panes. A release (`released`)
    /// leaves the split owing its final `active: false` snapshot; a teardown owes none.
    /// Returns whether a drag ended, which changes the cursor.
    pub(super) fn end_split_drag(&mut self, released: bool) -> bool {
        let Some(drag) = self.pointer.take::<SplitDrag>() else {
            return false;
        };
        self.finish_split_drag(drag, released);
        true
    }

    /// Ends `drag`, already out of the pointer claim, as `end_split_drag` does.
    pub(super) fn finish_split_drag(&mut self, drag: SplitDrag, released: bool) {
        let cache = self
            .nodes
            .slot(drag.split)
            .and_then(|slot| self.splits.split_layouts.get_mut(&slot));
        match (cache, released) {
            (Some(cache), _) => {
                cache.dirty = true;
                cache.phase = if released {
                    DragPhase::Released
                } else {
                    DragPhase::Idle
                };
            }
            // Commits end a drag whose split they destroy or unregister before any
            // release can see it.
            (None, true) => unreachable!("a released drag's split is registered"),
            (None, false) => {}
        }
    }

    /// Forgets retiring derived state `slot` as a split: a commit releases it, or a list
    /// that scrolled its row away. A drag of one of its dividers ends silently, as the
    /// split has no layout left to move. O(1).
    pub(super) fn retire_split(&mut self, slot: Slot) {
        let declared = self.splits.containers.remove(&slot);
        let laid_out = self.splits.split_layouts.remove(&slot).is_some();
        self.splits.released |= declared || laid_out;
        let id = self.nodes.get(slot).id;
        if self
            .pointer
            .get::<SplitDrag>()
            .is_some_and(|drag| drag.split == id)
        {
            self.end_split_drag(false);
        }
    }

    /// Ends, silently, a drag whose split or panes a commit destroyed, detached, hid,
    /// unregistered or reset. O(depth) per commit while a drag is held, free otherwise.
    pub(super) fn commit_split_drag(&mut self, tree: &Tree) {
        if let Some(drag) = self.pointer.get::<SplitDrag>().copied()
            && !self.drag_valid(tree, drag.split, drag.leading, drag.trailing)
        {
            self.end_split_drag(false);
        }
    }

    /// Updates the band under the pointer at `position`; returns whether it changed,
    /// which changes the cursor. Free without splits.
    pub(super) fn hover_divider(&mut self, position: Point<Pixels>) -> bool {
        if self.splits.split_layouts.is_empty() {
            return false;
        }
        let hovered = self.hits.divider_at(position);
        let changed = hovered != self.interaction.divider.hovered;
        self.interaction.divider.hovered = hovered;
        changed
    }

    /// The cursor a divider imposes this frame, if any: a held drag's, window-wide,
    /// else the hovered band's against this frame's regions. `None` leaves the declared
    /// cursor. Free without splits or a drag.
    pub(crate) fn divider_cursor(&mut self, tree: &Tree) -> Option<DividerCursor> {
        if let Some(drag) = self.pointer.get::<SplitDrag>() {
            return Some(DividerCursor {
                style: resize_style(drag.row, drag.limit),
                held: true,
            });
        }
        if self.splits.split_layouts.is_empty() {
            return None;
        }
        // Content may have moved under a still pointer since the last move.
        self.interaction.divider.hovered = self
            .interaction
            .pointer_position()
            .and_then(|pointer| self.hits.divider_at(pointer));
        let (split, index) = self.interaction.divider.hovered?;
        let cache = self.splits.split_layouts.get(&self.nodes.slot(split)?)?;
        let band = cache.bands.get(usize::from(index.0)).copied()?;
        let trade = cache.trade(band);
        let declaration = props(tree.get(split)?)?.split?;
        let row = declaration.direction == Direction::Row;
        let limit = match band.kind {
            BandKind::Divider => {
                let leading = shown_size(tree, trade.leading)?;
                let trailing = shown_size(tree, trade.trailing)?;
                // A pane a commit destroyed since the last frame has no limits.
                if tree.get(trade.leading).is_none() || tree.get(trade.trailing).is_none() {
                    return None;
                }
                let (leading_limits, trailing_limits) = trade.constraints(tree);
                let thickness = declaration.thickness.get();
                place(
                    leading_limits,
                    trailing_limits,
                    leading + trailing + thickness,
                    thickness,
                    leading,
                )
                .limit
            }
            BandKind::LeadingGrip => Limit::Minimum,
            BandKind::TrailingGrip => Limit::Maximum,
        };
        Some(DividerCursor {
            style: resize_style(row, limit),
            held: false,
        })
    }

    /// Whether a drag of `leading` and `trailing` in `split` can run: the split is shown
    /// and declares `split`, and both are its children with native state that are
    /// neither hidden nor inside a closed layer. Collapse does not count: a drag
    /// collapses and restores its panes. O(depth).
    fn drag_valid(&self, tree: &Tree, split: NodeId, leading: NodeId, trailing: NodeId) -> bool {
        let pane = |id: NodeId| {
            tree.get(id).is_some_and(|node| {
                node.parent().is_some_and(|parent| parent.id() == split)
                    && tree.pane_state(id).is_some()
                    && !props(node).is_some_and(|props| props.hidden || super::layer_closed(props))
            })
        };
        tree.get(split)
            .and_then(props)
            .is_some_and(|props| props.split.is_some())
            && self.shown(tree, split)
            && pane(leading)
            && pane(trailing)
    }

    /// Applies a drag's native collapse or restore of `pane` to its own derived state as
    /// a commit would: its hidden bit and its parent's Taffy children. Popovers and focus
    /// follow once per move, in `after_native_concealment`.
    fn sync_concealment(&mut self, tree: &Tree, pane: NodeId) {
        let node = live(tree, pane);
        let Some(slot) = self.nodes.slot(pane) else {
            unreachable!("a dragged pane owns derived state");
        };
        let mut pending = Pending::default();
        self.refresh_props(slot, node, false, &mut pending);
        if matches!(
            self.nodes.get(slot).content,
            super::nodes::Content::Paragraph(_)
        ) {
            self.queue_paragraph(slot, &mut pending);
        }
        self.finish(tree, pending, &[]);
    }

    /// The semantics of every divider of split `split`, in order, from its band list
    /// and the panes' native sizes, with the split's direction. `None` when `split` is
    /// not a registered split or a pane beside a divider lost its native state since
    /// the bands were built. O(bands).
    pub(super) fn divider_semantics(
        &self,
        tree: &Tree,
        split: NodeId,
    ) -> Option<(Direction, Vec<DividerSemantics>)> {
        let cache = self.splits.split_layouts.get(&self.nodes.slot(split)?)?;
        let declaration = props(tree.get(split)?)?.split?;
        let thickness = declaration.thickness.get();
        let mut start = 0.0;
        let mut dividers = Vec::new();
        for &band in cache
            .bands
            .iter()
            .filter(|band| band.kind == BandKind::Divider)
        {
            let trade = cache.trade(band);
            let leading = shown_size(tree, trade.leading)?;
            let trailing = shown_size(tree, trade.trailing)?;
            let (low, high) = travel(
                Constraint::of(tree.get(trade.leading)?),
                Constraint::of(tree.get(trade.trailing)?),
                leading + trailing,
            );
            let index = DividerIndex(
                u16::try_from(dividers.len())
                    .unwrap_or_else(|_| unreachable!("at most 255 dividers")),
            );
            dividers.push(DividerSemantics {
                index,
                leading: band.leading,
                value: start + leading,
                // As `place` clamps: contradictory limits leave only `high`.
                min: start + low.min(high).max(0.0),
                max: start + high.max(0.0),
            });
            start += leading + thickness;
        }
        Some((declaration.direction, dividers))
    }

    /// Moves divider `index` of `split` for an accessibility request, as one drag
    /// move of the two panes `SplitLayout::trade` pairs it with that never collapses
    /// either and clamps to both panes' limits, then pins both for the next
    /// resolution. A stale request is a no-op: `split` is not a shown split the
    /// latest frame painted, `index` is beyond its dividers, a pane beside it is no
    /// longer an in-flow child with native state, or the target is not finite.
    /// Returns whether a size changed; the next resolution then posts the split's
    /// `split_change` snapshot.
    pub(super) fn adjust_divider(
        &mut self,
        tree: &mut Tree,
        split: NodeId,
        index: DividerIndex,
        request: DividerMove,
    ) -> bool {
        let Some(slot) = self.nodes.slot(split) else {
            return false;
        };
        let painted = self
            .nodes
            .get(slot)
            .painted
            .is_some_and(|painted| painted.frame == self.frame);
        let Some(trade) = self.splits.split_layouts.get(&slot).and_then(|cache| {
            let band = cache
                .bands
                .iter()
                .filter(|band| band.kind == BandKind::Divider)
                .nth(usize::from(index.0))
                .copied()?;
            Some(cache.trade(band))
        }) else {
            return false;
        };
        let in_flow = |id: NodeId| !live(tree, id).natively_concealed();
        if !painted
            || !self.drag_valid(tree, split, trade.leading, trade.trailing)
            || !in_flow(trade.leading)
            || !in_flow(trade.trailing)
        {
            return false;
        }
        let Some(divider) = self
            .divider_semantics(tree, split)
            .and_then(|(_, dividers)| dividers.get(usize::from(index.0)).copied())
        else {
            unreachable!("drag_valid checked both panes' native state");
        };
        let Some(thickness) = props(live(tree, split))
            .and_then(|props| props.split)
            .map(|split| split.thickness.get())
        else {
            unreachable!("drag_valid checked the declaration");
        };
        let (Some(leading), Some(trailing)) = (
            shown_size(tree, trade.leading),
            shown_size(tree, trade.trailing),
        ) else {
            unreachable!("drag_valid checked native state");
        };
        let raw = match request {
            DividerMove::By(delta) => leading + delta,
            DividerMove::To(position) => position - (divider.value - leading),
        };
        if !raw.is_finite() {
            return false;
        }
        let (leading_limits, trailing_limits) = Trade {
            collapse: false,
            ..trade
        }
        .constraints(tree);
        let placed = place(
            leading_limits,
            trailing_limits,
            leading + trailing + thickness,
            thickness,
            raw,
        );
        let leading = write_pane(tree, trade.leading, placed.leading);
        let trailing = write_pane(tree, trade.trailing, placed.trailing);
        debug_assert!(
            !leading.concealment && !trailing.concealment,
            "an accessibility move never collapses"
        );
        let changed = leading.changed || trailing.changed;
        if changed {
            self.splits.pins.extend([trade.leading, trade.trailing]);
            self.cache_mut(slot).dirty = true;
            self.a11y_values_changed();
        }
        changed
    }

    fn cache_mut(&mut self, slot: Slot) -> &mut SplitLayout {
        self.splits
            .split_layouts
            .get_mut(&slot)
            .unwrap_or_else(|| unreachable!("registered splits own a layout cache"))
    }
}

#[cfg(test)]
impl Renderer {
    /// Split `id`'s divider drag phase.
    pub(crate) fn split_phase(&self, id: NodeId) -> Option<&'static str> {
        Some(
            match self.splits.split_layouts.get(&self.nodes.slot(id)?)?.phase {
                DragPhase::Idle => "idle",
                DragPhase::Active => "active",
                DragPhase::Released => "released",
            },
        )
    }

    /// The split whose divider band is topmost at `position` in the latest frame.
    pub(crate) fn divider_split_at(&mut self, position: Point<Pixels>) -> Option<NodeId> {
        self.hits.divider_at(position).map(|(split, _)| split)
    }

    /// The panes a held divider drag resizes.
    pub(crate) fn dragged_panes(&self) -> Option<super::debug_tests::DraggedPanes> {
        self.pointer
            .get::<SplitDrag>()
            .map(|drag| super::debug_tests::DraggedPanes {
                leading: drag.leading,
                trailing: drag.trailing,
            })
    }
}

/// What writing a pane's drag result changed.
struct Written {
    changed: bool,
    concealment: bool,
}

/// The points two panes that trade size share, with the divider between them if both show.
fn span(tree: &Tree, leading: NodeId, trailing: NodeId, thickness: f64) -> f64 {
    let pane = |id| {
        let Some(state) = tree.pane_state(id) else {
            unreachable!("drag_valid checked native state");
        };
        (!state.collapsed).then(|| state.size.map_or(0.0, NonNegative::get))
    };
    match (pane(leading), pane(trailing)) {
        (Some(leading), Some(trailing)) => leading + trailing + thickness,
        (leading, trailing) => leading.or(trailing).unwrap_or(0.0),
    }
}

/// Has the panes that the last layout of a split, `cache`, had in flow keep the sizes it
/// gave them as their own, as a person sees them. One collapsed since keeps the size it
/// returns to. O(panes).
fn keep_own_sizes(tree: &mut Tree, cache: &SplitLayout) {
    for &id in cache.panes.keys() {
        // A commit since that layout may have destroyed the pane or its declaration.
        if let Some(&state) = tree.pane_state(id)
            && !state.collapsed
        {
            let own = state.size;
            tree.set_pane_state(id, PaneState { own, ..state });
        }
    }
}

/// Whether `size`, or collapse for `None`, is not what pane `id` has now.
fn moves(tree: &Tree, id: NodeId, size: Option<f64>) -> bool {
    let Some(state) = tree.pane_state(id) else {
        unreachable!("drag_valid checked native state");
    };
    match size {
        None => !state.collapsed,
        Some(size) => {
            let now = state.size.map_or(0.0, NonNegative::get);
            state.collapsed || (now - size).abs() > SIZE_TOLERANCE
        }
    }
}

/// Stores `size` for pane `id` as its own, or collapses it at its own size for `None`.
fn write_pane(tree: &mut Tree, id: NodeId, size: Option<f64>) -> Written {
    let Some(&previous) = tree.pane_state(id) else {
        unreachable!("drag_valid checked native state");
    };
    let state = match size {
        None => PaneState {
            collapsed: true,
            ..previous
        },
        Some(size) => {
            let size = NonNegative::new(size.clamp(0.0, 16_777_216.0))
                .unwrap_or_else(|_| unreachable!("finite clamped size"));
            PaneState {
                own: Some(size),
                size: Some(size),
                collapsed: false,
            }
        }
    };
    Written {
        changed: tree.set_pane_state(id, state),
        concealment: state.collapsed != previous.collapsed,
    }
}

fn main_pointer(position: Point<Pixels>, row: bool) -> f64 {
    f64::from(f32::from(if row { position.x } else { position.y }))
}

#[cfg(test)]
mod tests {
    use super::{Constraint, Limit, Placed, place};

    fn pane(min: f64, max: f64, collapsible: bool) -> Constraint {
        Constraint {
            min,
            max,
            collapsible,
        }
    }

    #[test]
    fn place_clamps_to_both_panes_and_collapses_at_half_the_minimum() {
        let open = f64::INFINITY;
        let fixed = pane(50.0, 300.0, false);
        let other = pane(100.0, 450.0, false);
        // 600 across with a 1-point divider: 599 to share.
        let at = |raw| place(fixed, other, 600.0, 1.0, raw);
        assert_eq!(
            at(250.0),
            Placed {
                leading: Some(250.0),
                trailing: Some(349.0),
                limit: Limit::Free
            }
        );
        // The trailing maximum binds before the leading minimum, then the leading
        // maximum before the trailing minimum.
        assert_eq!(at(0.0).leading, Some(149.0));
        assert_eq!(at(0.0).limit, Limit::Minimum);
        assert_eq!(at(900.0).leading, Some(300.0));
        assert_eq!(at(900.0).limit, Limit::Maximum);
        // Contradictory limits never panic and favour the trailing minimum.
        let tight = place(
            pane(400.0, open, false),
            pane(400.0, open, false),
            600.0,
            1.0,
            300.0,
        );
        assert_eq!(tight.leading, Some(199.0));
        assert_eq!(tight.limit, Limit::Free);
        // Collapse below half the minimum; the other pane takes the span up to its max.
        let collapsible = pane(100.0, open, true);
        let collapsed = place(collapsible, pane(0.0, 500.0, false), 600.0, 1.0, 49.0);
        assert_eq!(
            collapsed,
            Placed {
                leading: None,
                trailing: Some(500.0),
                limit: Limit::Minimum
            }
        );
        // At or past half the minimum the pane shows again, at its minimum.
        let back = place(collapsible, pane(0.0, open, false), 600.0, 1.0, 50.0);
        assert_eq!(back.leading, Some(100.0));
        assert_eq!(back.limit, Limit::Free);
        let trailing = place(pane(0.0, open, false), collapsible, 600.0, 1.0, 560.0);
        assert_eq!(trailing.leading, Some(600.0));
        assert_eq!(trailing.trailing, None);
        assert_eq!(trailing.limit, Limit::Maximum);
    }
}
