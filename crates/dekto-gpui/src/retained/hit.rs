//! Pointer hit testing in Rust over the interactive regions of the last painted frame.
//!
//! Regions are the border boxes of `View`s and paragraphs that take presses or
//! context-menu presses, have a hover overlay or declare a cursor, clipped to the
//! window's content mask and to every clipping ancestor; later-painted regions are on
//! top. Nodes without such interest add no region and so never occlude one, for hover
//! as for press. The topmost modal
//! always adds an occluding border-box region, even without pointer interest. Sticky
//! headers likewise occlude their occupied rectangle before descendant regions.
//!
//! Press semantics follow the GPUI element renderer exactly: a primary-button
//! press-down marks every pressable region under the pointer; the release then offers
//! the press to marked regions under the pointer, topmost first, and the first that
//! accepts wins. A paragraph accepts only when press-down and release resolve to the
//! same target.
//!
//! A context-menu press marks nothing: it resolves to the topmost region under the
//! pointer whose node the live tree says declares `context_menu`, walking down through
//! regions whose node does not and stopping at an occluder, and within a paragraph to
//! the innermost interested span. Regions carry no context-menu flag: the live check
//! is needed anyway because regions are a frame old, and the per-region flag cost
//! every frame that records many regions.
//!
//! Hover resolves to the topmost region under the pointer, pressable or not, and within
//! a paragraph to the innermost span under the pointer that has a hover overlay or a
//! cursor; the renderer's hover chain is that node and its ancestors.
//!
//! A split's divider bands are occluding regions recorded right after its panes, so
//! they lie above the panes and below anything painted later; they take no press, and
//! hover resolves on them to the split.
//!
//! An expandable outline row's disclosure slot is a region recorded right after the
//! row's subtree, so it lies above the row and its content and below anything painted
//! later, modal and sheet barriers included. It takes no press and does not occlude:
//! hover and context-menu presses resolve through it as through the row, and a
//! primary press on it is taken before ordinary press handling
//! (`Renderer::press_disclosure`).
//!
//! A `window_drag` View takes a hover-only region: hover and occlusion treat it like
//! any region, and it takes no press. A primary press-down asks `drag_hit` where a
//! window-drag claim starts before any press step runs (`Renderer::claim_window_drag`).
//!
//! A View, Image or Text whose accessibility state is `disabled` records its clipped
//! border box in a list beside the regions, with its place in their paint order. A
//! disabled Text inside another has no box of its own: the box of the paragraph is
//! recorded with the text it holds for. Only
//! `drag_hit` reads the list: a disabled box above the topmost region at a press takes
//! the press from the window-drag claim, as `AppKit`'s disabled controls do. Hover,
//! presses, cursors and context-menu presses never see it, so it occludes nothing and
//! a disabled node without pointer interest stays transparent to them.
//!
//! A shown passive popover (a `ComboBox` popup) records its placed box as an ordinary
//! occluding region right before its content, so it lies above everything painted
//! before it. Hover, presses, cursors and context-menu presses over it resolve to the
//! popover or a region inside it, as over any opaque surface, and the box also stops
//! wheel input from reaching scroll containers painted before it. It takes no press and
//! consumes none: unlike a blocking popover's box it leaves light dismiss and focus to
//! their own rules.
//!
//! The frame also records each painted scroll container with the nearest scroll
//! container around it, which is the chain wheel input is routed along.
use super::{
    nodes::{Interest, Ticket},
    text::TextHit,
};
use dekto_core::NodeId;
use gpui::{Bounds, Pixels, Point, px};
use std::rc::Rc;

/// Index of a region in paint order within one frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct RegionIndex(u32);

pub(super) enum RegionKind {
    View,
    Paragraph {
        /// Painted bounds of the text leaf, which positions are resolved against.
        leaf: Bounds<Pixels>,
        /// Hit geometry of the lines the paragraph paints in the same frame.
        text: Rc<TextHit>,
    },
}

/// What a window-drag claim finds at a press position (`Renderer::claim_window_drag`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum DragHit {
    /// No region: the walk starts at the root.
    Nothing,
    /// A divider or disclosure band, which its own press step takes, a popover's
    /// own box or full-window region, or a disabled node's box, which takes the press
    /// and does nothing.
    Taken,
    /// The full-window barrier of sheet `.0`, outside any region inside the sheet.
    Backdrop(NodeId),
    /// The node hover resolves to, where the claim's ancestor walk starts.
    Node(NodeId),
}

/// A non-interactive popover region consuming a press before normal input handling.
pub(super) enum PopoverPress {
    Dismiss(NodeId),
    Box,
}

/// What a region does beyond hover and press. One byte of `Region`'s padding holds
/// it: a `RegionKind` variant would need a tag and widen every region to 64 bytes.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Role {
    Plain,
    /// The full-window region of the topmost blocking popover.
    Dismiss,
    /// A blocking popover's own box.
    PopoverBox,
    /// The full-window region of a drawn sheet, under its panel: it blocks every region
    /// and wheel container below, and hover, presses and context-menu presses resolve
    /// on it to nothing, so the pointer outside the panel shows the arrow and a press
    /// there neither activates, focuses nor dismisses anything.
    Backdrop,
    /// A split divider's pointer band, which presses start a native drag on.
    Divider(super::split::BandIndex),
    /// An expandable outline row's disclosure slot; its frame record is in
    /// `HitIndex::disclosures`.
    Disclosure,
}

/// What a frame painted at one disclosure slot, for revalidating a press on it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct PaintedDisclosure {
    /// The row wrapper whose triangle was painted.
    pub(super) row: NodeId,
    /// The list's row revision when it was painted.
    pub(super) rows_revision: u64,
    /// The committed expansion the triangle showed.
    pub(super) expanded: bool,
}

pub(super) struct Region {
    node: NodeId,
    /// Border box clipped to the content mask, as GPUI's hit test clips hitboxes.
    bounds: Bounds<Pixels>,
    kind: RegionKind,
    /// Whether presses can resolve here; hover-only regions take none.
    press: bool,
    occludes: bool,
    role: Role,
}

/// A disabled node's painted box, which blocks only a window-drag claim beneath it.
struct DisabledBox {
    /// Border box clipped like a region.
    bounds: Bounds<Pixels>,
    /// How many regions were recorded before it: it lies above regions with a lower
    /// index and below the rest.
    above: u32,
    /// The paragraph whose disabled spans alone the box holds for; `None` for all of it.
    spans: Option<RegionKind>,
}

impl DisabledBox {
    fn holds(&self, position: Point<Pixels>) -> bool {
        self.bounds.contains(&position)
            && match &self.spans {
                Some(RegionKind::Paragraph { leaf, text }) => text.disabled_at(*leaf, position),
                Some(RegionKind::View) | None => true,
            }
    }
}

/// Cells of this size cover the viewport; most regions touch only a few of them.
const CELL: Pixels = px(32.0);

/// Regions covering more cells than this are scanned on every query instead of being
/// copied into each cell, which bounds the index to `LARGE_CELLS` entries per region.
const LARGE_CELLS: usize = 64;

/// Uniform grid over the viewport in compressed rows: cell `c` holds
/// `entries[starts[c]..starts[c + 1]]`, region indices in paint order.
struct Grid {
    columns: usize,
    rows: usize,
    starts: Vec<usize>,
    entries: Vec<RegionIndex>,
    large: Vec<RegionIndex>,
}

impl Grid {
    /// Compressed-row construction in two passes, so no per-cell vectors are allocated.
    #[expect(
        clippy::indexing_slicing,
        reason = "`cell_of` clamps every `CellSpan` cell below `columns * rows`, and `starts` holds `columns * rows + 1` prefix offsets"
    )]
    fn new(columns: usize, rows: usize, spans: &[Option<CellSpan>]) -> Self {
        let cells = columns * rows;
        let mut starts = vec![0_usize; cells + 1];
        let mut large = Vec::new();
        for (index, span) in spans.iter().enumerate() {
            match span {
                Some(span) if span.count() > LARGE_CELLS => large.push(region_index(index)),
                Some(span) => span.for_each(columns, |cell| starts[cell + 1] += 1),
                None => {}
            }
        }
        for cell in 0..cells {
            starts[cell + 1] += starts[cell];
        }
        let mut cursor = starts.clone();
        let mut entries = vec![RegionIndex(0); starts[cells]];
        for (index, span) in spans.iter().enumerate() {
            if let Some(span) = span.filter(|span| span.count() <= LARGE_CELLS) {
                span.for_each(columns, |cell| {
                    entries[cursor[cell]] = region_index(index);
                    cursor[cell] += 1;
                });
            }
        }
        debug_assert!((0..cells).all(|cell| cursor[cell] == starts[cell + 1]));
        Self {
            columns,
            rows,
            starts,
            entries,
            large,
        }
    }

    #[expect(
        clippy::indexing_slicing,
        reason = "same invariant as `new`: callers clamp cell coordinates into the grid"
    )]
    fn cell(&self, cell: usize) -> &[RegionIndex] {
        debug_assert!(cell + 1 < self.starts.len());
        &self.entries[self.starts[cell]..self.starts[cell + 1]]
    }
}

/// Inclusive cell rectangle of one region.
#[derive(Clone, Copy)]
struct CellSpan {
    first_column: usize,
    last_column: usize,
    first_row: usize,
    last_row: usize,
}

impl CellSpan {
    fn count(self) -> usize {
        (self.last_column - self.first_column + 1) * (self.last_row - self.first_row + 1)
    }

    fn for_each(self, columns: usize, mut visit: impl FnMut(usize)) {
        for row in self.first_row..=self.last_row {
            for column in self.first_column..=self.last_column {
                visit(row * columns + column);
            }
        }
    }
}

#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "cell coordinates of finite, viewport-clipped geometry; negative values cannot occur"
)]
fn cell_of(offset: Pixels, limit: usize) -> usize {
    ((offset / CELL).floor().max(0.0) as usize).min(limit - 1)
}

/// A passive popover's box, which wheel input inside it does not cross to the scroll
/// containers painted before it.
struct WheelBarrier {
    /// The box clipped to the viewport.
    bounds: Bounds<Pixels>,
    /// How many scroll containers were recorded before it: it lies above those.
    above: u32,
}

/// Index of a scroll region in paint order within one frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct ScrollerIndex(u32);

/// A painted scroll container: where it takes wheel input and where input goes next.
struct ScrollRegion {
    /// Tickets, not slots: a commit may retire the node before the next frame.
    container: Ticket,
    /// Border box clipped like a press region.
    bounds: Bounds<Pixels>,
    /// Nearest painted scroll container around this one.
    outer: Option<ScrollerIndex>,
}

/// The press regions of one painted frame and the presses awaiting release.
#[derive(Default)]
pub(super) struct HitIndex {
    viewport: Bounds<Pixels>,
    regions: Vec<Region>,
    grid: Option<Grid>,
    /// Regions marked by a primary press-down, with the press-down position.
    pending: Vec<(NodeId, Point<Pixels>)>,
    scrollers: Vec<ScrollRegion>,
    scroll_floor: usize,
    /// Disclosure slots painted this frame, in paint order; empty without outlines.
    disclosures: Vec<PaintedDisclosure>,
    /// Disabled boxes painted this frame, in paint order; empty without disabled nodes.
    disabled: Vec<DisabledBox>,
    /// Passive popover boxes painted this frame; empty without a shown passive popover.
    wheel_barriers: Vec<WheelBarrier>,
}

impl HitIndex {
    #[cfg(test)]
    pub(super) fn region_count(&self) -> usize {
        self.regions.len()
    }

    /// How many disabled boxes the latest frame recorded.
    #[cfg(test)]
    pub(super) fn disabled_count(&self) -> usize {
        self.disabled.len()
    }

    /// The disclosure slots the latest frame recorded, in paint order.
    #[cfg(test)]
    pub(super) fn painted_disclosures(&self) -> Vec<super::debug_tests::DisclosureSlot> {
        self.regions
            .iter()
            .filter(|region| region.role == Role::Disclosure)
            .map(|region| super::debug_tests::DisclosureSlot {
                node: region.node,
                bounds: region.bounds,
            })
            .collect()
    }

    /// Starts a frame's regions. Pending presses survive, as GPUI keeps them per element.
    pub(super) fn begin(&mut self, viewport: Bounds<Pixels>) {
        self.viewport = viewport;
        self.regions.clear();
        self.scrollers.clear();
        self.scroll_floor = 0;
        self.grid = None;
        self.disclosures.clear();
        self.disabled.clear();
        self.wheel_barriers.clear();
    }

    /// The window's content mask for this frame, the outermost clip.
    pub(super) fn viewport(&self) -> Bounds<Pixels> {
        self.viewport
    }

    /// Records an interactive region; `clip` is the frame's effective clip at the node.
    // One call per interactive text or input node from the paint loop (Views and Images
    // call `push_view`). Never inlined, so that loop compiles the same whichever codegen
    // unit this module shares with paint.
    // `occlude` and `push_scroller` follow suit; none is `#[cold]` (see
    // `paint::record_node`).
    #[inline(never)]
    pub(super) fn push(
        &mut self,
        node: NodeId,
        bounds: Bounds<Pixels>,
        clip: Bounds<Pixels>,
        kind: RegionKind,
        press: bool,
    ) {
        self.push_region(node, bounds, clip, kind, press);
    }

    /// Records a View or Image node with `Interest::recorded`: its region if it takes
    /// pointer input, then its box if it is disabled, so the box lies above its own
    /// region and below its descendants'. `clip` is the frame's effective clip there.
    // The paint loop's one call for both records, behind its one mask test, so the loop
    // keeps the single test and single call it had before disabled boxes (PF-1).
    #[inline(never)]
    pub(super) fn push_view(
        &mut self,
        node: NodeId,
        bounds: Bounds<Pixels>,
        clip: Bounds<Pixels>,
        interest: Interest,
    ) {
        if interest.any() {
            self.push_region(node, bounds, clip, RegionKind::View, interest.press());
        }
        if interest.disabled() {
            self.push_disabled(bounds, clip, None);
        }
    }

    /// Records the box of a paragraph that is disabled itself, or of one with disabled
    /// `spans`, above its own region. `clip` is the frame's effective clip there.
    #[inline(never)]
    pub(super) fn push_disabled_text(
        &mut self,
        bounds: Bounds<Pixels>,
        clip: Bounds<Pixels>,
        spans: Option<RegionKind>,
    ) {
        self.push_disabled(bounds, clip, spans);
    }

    /// The body of `push`, shared with `push_view` without a second call.
    // The second call cost about 14% of a focus frame over 20,000 siblings.
    #[expect(
        clippy::inline_always,
        reason = "under plain `#[inline]` LLVM kept it out of line, so `push_view` paid a second call and prologue per region"
    )]
    #[inline(always)]
    fn push_region(
        &mut self,
        node: NodeId,
        bounds: Bounds<Pixels>,
        clip: Bounds<Pixels>,
        kind: RegionKind,
        press: bool,
    ) {
        debug_assert!(u32::try_from(self.regions.len()).is_ok());
        self.regions.push(Region {
            node,
            bounds: bounds.intersect(&clip),
            kind,
            press,
            occludes: false,
            role: Role::Plain,
        });
    }

    /// Records a disabled node's border box above the regions recorded so far, its
    /// own included; `clip` is the frame's effective clip at the node.
    #[expect(
        clippy::inline_always,
        reason = "`push_view` calls it; forced for the same reason as `push_region`"
    )]
    #[inline(always)]
    fn push_disabled(
        &mut self,
        bounds: Bounds<Pixels>,
        clip: Bounds<Pixels>,
        spans: Option<RegionKind>,
    ) {
        let above = u32::try_from(self.regions.len())
            .unwrap_or_else(|_| unreachable!("core caps nodes far below u32::MAX"));
        self.disabled.push(DisabledBox {
            bounds: bounds.intersect(&clip),
            above,
            spans,
        });
    }

    /// Whether a disabled box contains `position` above region `floor` (or above
    /// every region without one) and at or below `ceiling`'s place in paint order.
    /// O(painted disabled boxes), once per primary press-down; free without them.
    fn disabled_between(
        &self,
        position: Point<Pixels>,
        floor: Option<RegionIndex>,
        ceiling: Option<RegionIndex>,
    ) -> bool {
        self.viewport.contains(&position)
            && self.disabled.iter().any(|blocker| {
                floor.is_none_or(|floor| blocker.above > floor.0)
                    && ceiling.is_none_or(|ceiling| blocker.above <= ceiling.0)
                    && blocker.holds(position)
            })
    }

    /// The topmost modal blocks pointer regions and wheel containers below it.
    #[inline(never)]
    pub(super) fn occlude(&mut self, node: NodeId, bounds: Bounds<Pixels>, clip: Bounds<Pixels>) {
        self.occlude_sticky(node, bounds, clip);
        self.scroll_floor = self.scrollers.len();
    }

    /// Blocks underlying pointer regions while preserving the enclosing wheel chain.
    pub(super) fn occlude_sticky(
        &mut self,
        node: NodeId,
        bounds: Bounds<Pixels>,
        clip: Bounds<Pixels>,
    ) {
        self.push(node, bounds, clip, RegionKind::View, false);
        let Some(region) = self.regions.last_mut() else {
            unreachable!("push added the occluding region");
        };
        region.occludes = true;
    }

    /// Blocks the window and wheel input without adding storage to every region.
    pub(super) fn dismiss_popover(&mut self, node: NodeId) {
        self.occlude(node, self.viewport, self.viewport);
        self.regions
            .last_mut()
            .unwrap_or_else(|| unreachable!("occlude pushed a region"))
            .role = Role::Dismiss;
    }

    /// Records a sheet's full-window barrier (see `Role::Backdrop`), before its panel.
    pub(super) fn sheet_backdrop(&mut self, node: NodeId) {
        self.occlude(node, self.viewport, self.viewport);
        self.regions
            .last_mut()
            .unwrap_or_else(|| unreachable!("occlude pushed a region"))
            .role = Role::Backdrop;
    }

    /// Prevents menu padding from resolving to the full-window dismiss region.
    pub(super) fn popover_box(&mut self, node: NodeId, bounds: Bounds<Pixels>) {
        self.occlude_sticky(node, bounds, self.viewport);
        self.regions
            .last_mut()
            .unwrap_or_else(|| unreachable!("occlude pushed a region"))
            .role = Role::PopoverBox;
    }

    /// Records passive popover `node`'s placed box, `bounds`, as an opaque surface over
    /// everything painted before it. Hover, presses, cursors and context-menu presses
    /// there resolve to the popover or a region inside it, never to what lies beneath,
    /// and wheel input there reaches only scroll containers painted inside it. Unlike
    /// `popover_box` it is an ordinary region: no press is consumed before normal
    /// handling, so a row with no region of its own resolves through `scroll_chain` to
    /// its list, which the popover encloses (`Renderer::list_press_target`).
    pub(super) fn passive_popover_box(&mut self, node: NodeId, bounds: Bounds<Pixels>) {
        self.occlude_sticky(node, bounds, self.viewport);
        let above = u32::try_from(self.scrollers.len())
            .unwrap_or_else(|_| unreachable!("core caps nodes far below u32::MAX"));
        self.wheel_barriers.push(WheelBarrier {
            bounds: bounds.intersect(&self.viewport),
            above,
        });
    }

    /// Only the topmost region can consume a popover press; descendants win normally.
    pub(super) fn popover_press(&mut self, position: Point<Pixels>) -> Option<PopoverPress> {
        let index = self.under(position).first().copied()?;
        let region = self.region(index);
        match region.role {
            Role::Dismiss => Some(PopoverPress::Dismiss(region.node)),
            Role::PopoverBox => Some(PopoverPress::Box),
            Role::Plain | Role::Divider(_) | Role::Backdrop | Role::Disclosure => None,
        }
    }

    /// Records split `node`'s divider band `index` above the regions painted before it,
    /// the split's panes among them. It occludes them and takes no press: a primary
    /// press there starts a divider drag instead (`Renderer::press_divider`).
    #[inline(never)]
    pub(super) fn push_divider(
        &mut self,
        node: NodeId,
        bounds: Bounds<Pixels>,
        clip: Bounds<Pixels>,
        index: super::split::BandIndex,
    ) {
        self.occlude_sticky(node, bounds, clip);
        self.regions
            .last_mut()
            .unwrap_or_else(|| unreachable!("occlude pushed a region"))
            .role = Role::Divider(index);
    }

    /// The split and band of the divider region topmost at `position`, if that is one.
    pub(super) fn divider_at(
        &mut self,
        position: Point<Pixels>,
    ) -> Option<(NodeId, super::split::BandIndex)> {
        let index = self.under(position).first().copied()?;
        let region = self.region(index);
        match region.role {
            Role::Divider(band) => Some((region.node, band)),
            Role::Plain | Role::Dismiss | Role::PopoverBox | Role::Backdrop | Role::Disclosure => {
                None
            }
        }
    }

    /// Records the disclosure slot `bounds` of expandable outline `row`, painted with
    /// `rows_revision` and showing `expanded`, above the regions recorded before it
    /// (the row's subtree), under the frame's effective clip `clip` at the row.
    #[inline(never)]
    pub(super) fn push_disclosure(
        &mut self,
        painted: PaintedDisclosure,
        bounds: Bounds<Pixels>,
        clip: Bounds<Pixels>,
    ) {
        self.push(painted.row, bounds, clip, RegionKind::View, false);
        self.regions
            .last_mut()
            .unwrap_or_else(|| unreachable!("push added the disclosure region"))
            .role = Role::Disclosure;
        self.disclosures.push(painted);
    }

    /// What the frame painted at the disclosure slot topmost at `position`, if the
    /// topmost region there is one. O(regions sharing the cell + painted slots).
    pub(super) fn disclosure_at(&mut self, position: Point<Pixels>) -> Option<PaintedDisclosure> {
        let index = self.under(position).first().copied()?;
        self.painted_disclosure(index)
    }

    /// `disclosure_at` by one reverse scan of the frame's regions, without the grid,
    /// for the frame's own hover resolution (see `hover_target_scan`).
    pub(super) fn disclosure_at_scan(&self, position: Point<Pixels>) -> Option<PaintedDisclosure> {
        if self.disclosures.is_empty() || !self.viewport.contains(&position) {
            return None;
        }
        let topmost = self
            .regions
            .iter()
            .rposition(|region| region.bounds.contains(&position))?;
        self.painted_disclosure(region_index(topmost))
    }

    fn painted_disclosure(&self, index: RegionIndex) -> Option<PaintedDisclosure> {
        let region = self.region(index);
        if region.role != Role::Disclosure {
            return None;
        }
        let Some(painted) = self
            .disclosures
            .iter()
            .rev()
            .find(|painted| painted.row == region.node)
        else {
            unreachable!("every disclosure region is recorded with its painted slot");
        };
        Some(*painted)
    }

    /// Records a painted scroll container inside `outer`.
    #[inline(never)]
    pub(super) fn push_scroller(
        &mut self,
        container: Ticket,
        bounds: Bounds<Pixels>,
        clip: Bounds<Pixels>,
        outer: Option<ScrollerIndex>,
    ) -> ScrollerIndex {
        let index = ScrollerIndex(
            u32::try_from(self.scrollers.len())
                .unwrap_or_else(|_| unreachable!("core caps nodes far below u32::MAX")),
        );
        self.scrollers.push(ScrollRegion {
            container,
            bounds: bounds.intersect(&clip),
            outer,
        });
        index
    }

    /// Repeats the owning list above scrollers in ordinary rows under its header.
    /// The original outer link avoids offering the wheel to the same list twice.
    pub(super) fn sticky_scroller(
        &mut self,
        owner: ScrollerIndex,
        bounds: Bounds<Pixels>,
        clip: Bounds<Pixels>,
    ) {
        let region = self
            .scrollers
            .get(owner.0 as usize)
            .unwrap_or_else(|| unreachable!("sticky owner was registered in this frame"));
        self.push_scroller(region.container, bounds, clip, region.outer);
    }

    /// The scroll containers wheel input at `position` is offered to, innermost first:
    /// the topmost painted container under the pointer, then each enclosing one. None
    /// when that container lies under a passive popover's box containing `position`.
    /// O(painted scroll containers + passive popover boxes), once per wheel event.
    pub(super) fn scroll_chain(&self, position: Point<Pixels>) -> Vec<Ticket> {
        let mut chain = Vec::new();
        if !self.viewport.contains(&position) {
            return chain;
        }
        let mut next = self
            .scrollers
            .iter()
            .rposition(|region| region.bounds.contains(&position))
            .filter(|index| *index >= self.scroll_floor)
            .filter(|index| {
                !self.wheel_barriers.iter().any(|barrier| {
                    barrier.above as usize > *index && barrier.bounds.contains(&position)
                })
            });
        while let Some(index) = next {
            let Some(region) = self.scrollers.get(index) else {
                unreachable!("outer links name earlier regions of the same frame");
            };
            chain.push(region.container);
            next = region.outer.map(|outer| outer.0 as usize);
            debug_assert!(next.is_none_or(|outer| outer < index));
        }
        chain
    }

    /// Primary press-down: mark every pressable region under `position`. Returns the
    /// target a release here would deliver to, which the pressed overlay follows.
    pub(super) fn press(&mut self, position: Point<Pixels>) -> Option<NodeId> {
        let mut target = None;
        for index in self.under(position) {
            let region = self.region(index);
            if !region.press {
                continue;
            }
            let node = region.node;
            target = target.or_else(|| match &region.kind {
                RegionKind::View => Some(node),
                RegionKind::Paragraph { leaf, text } => text.target(*leaf, position),
            });
            match self
                .pending
                .iter_mut()
                .find(|(pending, _)| *pending == node)
            {
                Some(entry) => entry.1 = position,
                None => self.pending.push((node, position)),
            }
        }
        target
    }

    /// Whether a primary press at `position` would press something ([`Self::press`]), marking
    /// nothing. Hover does not say: it passes over a link that shows no hover.
    pub(super) fn presses(&mut self, position: Point<Pixels>) -> bool {
        for index in self.under(position) {
            let region = self.region(index);
            let target = match &region.kind {
                _ if !region.press => None,
                RegionKind::View => Some(region.node),
                RegionKind::Paragraph { leaf, text } => text.target(*leaf, position),
            };
            if target.is_some() {
                return true;
            }
        }
        false
    }

    /// What a window-drag claim at `position` starts from: the topmost region, or with
    /// `beneath_dismiss` the topmost one under the popover's full-window region the
    /// press just light-dismissed. A disabled box above that region (and below the
    /// popover's) takes the press. Otherwise its role decides as the divider,
    /// disclosure and popover queries do; a plain region resolves to the span under
    /// `position` that a press or a context menu there goes to, else to its hover node.
    /// O(regions sharing the cell + large regions), as `hover_target`, plus
    /// O(painted disabled boxes).
    pub(super) fn drag_hit(&mut self, position: Point<Pixels>, beneath_dismiss: bool) -> DragHit {
        let (topmost, ceiling) = if beneath_dismiss {
            let found = self.candidates(position);
            let Some(dismiss) = found
                .iter()
                .position(|index| self.region(*index).role == Role::Dismiss)
            else {
                return DragHit::Taken;
            };
            (found.get(dismiss + 1).copied(), found.get(dismiss).copied())
        } else {
            (self.under(position).first().copied(), None)
        };
        if self.disabled_between(position, topmost, ceiling) {
            return DragHit::Taken;
        }
        let Some(index) = topmost else {
            return DragHit::Nothing;
        };
        let region = self.region(index);
        match region.role {
            Role::Backdrop => DragHit::Backdrop(region.node),
            Role::Divider(_) | Role::Disclosure | Role::Dismiss | Role::PopoverBox => {
                DragHit::Taken
            }
            Role::Plain => {
                // Hover passes over a span that has no look of its own under the pointer.
                let pressed = match &region.kind {
                    RegionKind::View => None,
                    RegionKind::Paragraph { leaf, text } => {
                        let [menu, _] = text.context_targets(*leaf, position);
                        text.target(*leaf, position).or(menu)
                    }
                };
                pressed
                    .or_else(|| self.hover_node(index, position))
                    .map_or(DragHit::Nothing, DragHit::Node)
            }
        }
    }

    /// Context-menu press at `position`: the innermost node under it that `live` says
    /// declares `context_menu` now. Walks regions topmost first through ones whose
    /// node `live` rejects and stops at the first occluder, as `under` does; in a
    /// paragraph the innermost interested span under the pointer comes before the
    /// paragraph itself. Marks nothing, so no release completes a press from it.
    pub(super) fn context_target(
        &mut self,
        position: Point<Pixels>,
        live: impl Fn(NodeId) -> bool,
    ) -> Option<NodeId> {
        // A plain loop, as `press` and `hover_target` walk `under`: an iterator adaptor
        // here instantiated `Vec<RegionIndex>`'s `IntoIter` fold anew, which changed how
        // the per-frame hover path compiled and cost about 2% of every focus frame.
        for index in self.under(position) {
            let region = self.region(index);
            if region.role == Role::Backdrop {
                return None;
            }
            let target = match &region.kind {
                RegionKind::View => Some(region.node).filter(|node| live(*node)),
                RegionKind::Paragraph { leaf, text } => text
                    .context_targets(*leaf, position)
                    .into_iter()
                    .flatten()
                    .find(|node| live(*node)),
            };
            if target.is_some() {
                return target;
            }
        }
        None
    }

    /// The innermost node hover resolves to at `position`: the topmost region, or the
    /// span under the pointer in a paragraph region. Builds the grid on the first query
    /// of a frame (see `under`), then costs O(regions sharing the cell + large regions).
    pub(super) fn hover_target(&mut self, position: Point<Pixels>) -> Option<NodeId> {
        let topmost = self.under(position).first().copied()?;
        self.hover_node(topmost, position)
    }

    /// `hover_target` by one reverse scan of the frame's regions, O(regions) with no
    /// grid. A frame resolves hover once, where building the grid would cost more.
    pub(super) fn hover_target_scan(&self, position: Point<Pixels>) -> Option<NodeId> {
        if !self.viewport.contains(&position) {
            return None;
        }
        let topmost = self
            .regions
            .iter()
            .rposition(|region| region.bounds.contains(&position))?;
        self.hover_node(region_index(topmost), position)
    }

    fn hover_node(&self, index: RegionIndex, position: Point<Pixels>) -> Option<NodeId> {
        let region = self.region(index);
        if matches!(region.role, Role::Dismiss | Role::Backdrop) {
            return None;
        }
        match &region.kind {
            RegionKind::View => Some(region.node),
            RegionKind::Paragraph { leaf, text } => {
                Some(text.hover_target(*leaf, position).unwrap_or(region.node))
            }
        }
    }

    /// Clears every mark without resolving a target, so no later release completes a
    /// press made before this call.
    pub(super) fn cancel_presses(&mut self) {
        self.pending.clear();
    }

    /// Any release clears every mark. A primary release returns the winning target.
    pub(super) fn release(&mut self, position: Point<Pixels>, primary: bool) -> Option<NodeId> {
        let pending = std::mem::take(&mut self.pending);
        if !primary || pending.is_empty() {
            return None;
        }
        for index in self.under(position) {
            let region = self.region(index);
            // A commit since press-down may have withdrawn the node's press interest
            // while it stays hoverable.
            if !region.press {
                continue;
            }
            let Some(&(_, down)) = pending.iter().find(|(node, _)| *node == region.node) else {
                continue;
            };
            match &region.kind {
                RegionKind::View => {
                    return Some(region.node);
                }
                RegionKind::Paragraph { leaf, text } => {
                    let target = text.target(*leaf, down);
                    if target.is_some() && target == text.target(*leaf, position) {
                        return target;
                    }
                }
            }
        }
        None
    }

    /// Regions containing `position`, topmost (last painted) first. Builds the grid on
    /// the first query of a frame: O(regions × covered cells, at most `LARGE_CELLS`).
    /// A query then costs O(regions sharing the cell + large regions).
    fn under(&mut self, position: Point<Pixels>) -> Vec<RegionIndex> {
        let mut found = self.candidates(position);
        if let Some(index) = found.iter().position(|index| self.region(*index).occludes) {
            found.truncate(index + 1);
        }
        found
    }

    /// Every region containing `position`, topmost first, occluded ones included.
    fn candidates(&mut self, position: Point<Pixels>) -> Vec<RegionIndex> {
        if !self.viewport.contains(&position) {
            return Vec::new();
        }
        if self.grid.is_none() {
            self.grid = Some(self.build());
        }
        let Some(grid) = &self.grid else {
            unreachable!("built above");
        };
        let column = cell_of(position.x - self.viewport.origin.x, grid.columns);
        let row = cell_of(position.y - self.viewport.origin.y, grid.rows);
        let mut found: Vec<RegionIndex> = grid
            .cell(row * grid.columns + column)
            .iter()
            .chain(&grid.large)
            .copied()
            .filter(|index| self.region(*index).bounds.contains(&position))
            .collect();
        found.sort_unstable_by(|left, right| right.cmp(left));
        found
    }

    fn build(&self) -> Grid {
        let columns = cell_count(self.viewport.size.width);
        let rows = cell_count(self.viewport.size.height);
        let origin = self.viewport.origin;
        let spans: Vec<Option<CellSpan>> = self
            .regions
            .iter()
            .map(|region| {
                (!region.bounds.is_empty()).then(|| CellSpan {
                    first_column: cell_of(region.bounds.left() - origin.x, columns),
                    last_column: cell_of(region.bounds.right() - origin.x, columns),
                    first_row: cell_of(region.bounds.top() - origin.y, rows),
                    last_row: cell_of(region.bounds.bottom() - origin.y, rows),
                })
            })
            .collect();
        Grid::new(columns, rows, &spans)
    }

    #[expect(
        clippy::indexing_slicing,
        reason = "region indices are issued by `push` for this frame's vector and never outlive it"
    )]
    fn region(&self, index: RegionIndex) -> &Region {
        debug_assert!((index.0 as usize) < self.regions.len());
        &self.regions[index.0 as usize]
    }

    #[cfg(test)]
    pub(super) fn brute_force(&self, position: Point<Pixels>) -> Vec<NodeId> {
        if !self.viewport.contains(&position) {
            return Vec::new();
        }
        self.regions
            .iter()
            .rev()
            .filter(|region| region.bounds.contains(&position))
            .map(|region| region.node)
            .collect()
    }

    #[cfg(test)]
    pub(super) fn indexed(&mut self, position: Point<Pixels>) -> Vec<NodeId> {
        self.under(position)
            .into_iter()
            .map(|index| self.region(index).node)
            .collect()
    }
}

fn region_index(index: usize) -> RegionIndex {
    RegionIndex(u32::try_from(index).unwrap_or_else(|_| unreachable!("regions fit in u32")))
}

#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "viewport extents are finite and at most a few thousand points"
)]
fn cell_count(extent: Pixels) -> usize {
    ((extent / CELL).ceil().max(1.0) as usize).max(1)
}

impl super::Renderer {
    /// The list and direct row a press at `position` lands in: the nearest list around
    /// the topmost region under the pointer, or, when no region of a row lies there
    /// (rows without pointer interest), the innermost scroll container under it if
    /// that is a list and the region, if any, encloses it. Regions honour occluders,
    /// so a modal or popover above the list hides it. Text inputs, sliders and
    /// selectable text keep their own drags. O(depth) plus one O(log n) row lookup.
    pub(super) fn list_press_target(
        &mut self,
        tree: &dekto_core::Tree,
        position: Point<Pixels>,
        controls: bool,
    ) -> Option<(NodeId, Option<NodeId>)> {
        use super::{
            nodes::{NativeLeaf, native_leaf},
            props,
        };
        use dekto_core::{Kind, NodeKind};
        let hit = self.hits.hover_target(position);
        let mut child: Option<NodeId> = None;
        let mut cursor = hit.and_then(|id| tree.get(id));
        while let Some(node) = cursor {
            match native_leaf(node) {
                Some(NativeLeaf::Input | NativeLeaf::Slider(_)) => return None,
                // Unlike the other editing leaves, a Stepper is not refused: it keeps no
                // drag, and the press walk's Stepper step ends the walk before the list
                // steps, so they never see a press on one. A release over one still
                // lands in its row, so a deferred row press completes there.
                Some(NativeLeaf::Stepper(_)) | None => {}
            }
            if matches!(node.kind(), NodeKind::Element(Kind::Text(_)))
                && props(node).is_some_and(|props| props.selectable)
            {
                return None;
            }
            if controls && super::list_selection::control(node) {
                return None;
            }
            if self.lists.contains(node.id()) {
                let row = match child {
                    Some(row) => Some(row),
                    None => self.list_row_at(tree, node.id(), position),
                };
                return Some((node.id(), row));
            }
            child = Some(node.id());
            cursor = node.parent();
        }
        let ticket = self.hits.scroll_chain(position).into_iter().next()?;
        let list = self.nodes.get(self.nodes.redeem(ticket)?).id;
        if !self.lists.contains(list) {
            return None;
        }
        // A region that does not enclose the list lies above it, as a floating button.
        if let Some(hit) = hit
            && !std::iter::successors(tree.get(list), |node| node.parent())
                .any(|node| node.id() == hit)
        {
            return None;
        }
        Some((list, self.list_row_at(tree, list, position)))
    }
}

#[cfg(test)]
#[path = "../tests/popover_hit.rs"]
mod popover_hit_tests;

#[cfg(test)]
mod size_tests {
    #[test]
    fn region_stays_56_bytes() {
        assert_eq!(size_of::<super::Region>(), 56);
    }
}
