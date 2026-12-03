//! Toolbar overflow's native pass (tb-2, protocol v58). A View declaring `toolbar.bar`
//! conceals whole `item` and `space` children ("members"), with no commit and no JS,
//! when its content box cannot hold them, and its `overflow` child (the » button) shows
//! while an `item` is concealed (core's `natively_concealed`). Ordinary layout only
//! branches on an empty registry; all discovery and decisions live out of line here.
//!
//! The decision. All quantities are unrounded device pixels. With W the bar's content
//! width, g its column gap, `w` a member's margin-box width when space is short, b the
//! button's, and M what the other in-flow children need at their minimum plus one g
//! each, hiding `order[..k]` needs
//! `M + Σ shown members (w + g) + (an item among the hidden ? b + g : 0) − g`, and a bar
//! hides the smallest k whose need fits W (within `TOLERANCE` points). `order` is
//! priority first (low, standard, high; a space is standard), trailing first within a
//! priority, so the hidden set is always a prefix and k a non-increasing step function
//! of W alone: no hysteresis band is needed, and a resize back and forth across a
//! threshold toggles once per crossing.
//!
//! What is read. After a compute, the row's measured length T (in-flow margin boxes
//! plus gaps) overflows when it exceeds W. Taffy's single-line flexbox freezes every
//! shrinking child at its minimum before a row can stay overflowing (`flexbox.rs`
//! `resolve_flexible_lengths`), unless the unfrozen children's shrink factors sum below
//! one, so an overflowing row gives every attached member's width and M exactly. A row
//! that fits refreshes only members that neither grow nor shrink: a grown flexible
//! space's width is never its minimum. Concealed members and the button are detached
//! Taffy roots; one whose width is unknown is measured alone at max-content
//! (`compute_intrinsic_island`), which a commit's restyle and text rebuild keep current.
//!
//! Triggers. A bar decides only when a commit or a scale change made it stale, when its
//! content width changed, or when an Image inside it changed natural size. Hover,
//! focus and other overlays, inactive dimming and animation frames never trigger one,
//! which keeps an overlay that widens an item from looping. A sampled margin animation
//! or a transition that resizes a member is seen only at the next trigger.
//!
//! The frame. Triggered bars decide together within `MAX_TOOLBAR_PASSES` extra computes
//! per frame, shared by every bar. A stale bar that conceals something and whose row
//! fits probes first: Taffy alone attaches every member and detaches the button, one
//! shared compute measures them, and the final state is applied and computed before
//! anything reads layout, so paint and hit regions never see a probe. A probe is
//! admitted only while two passes remain. Applying writes core's concealed set, then
//! re-derives the changed members' and the button's hidden bits through `refresh_props`
//! and re-reads the bar's children once, as a divider drag's collapse does. A bar left
//! unsettled by the budget keeps its last applied, fully computed state and asks for an
//! animation frame. After all bars, a frame that changed a concealed set hands focus on
//! from what concealed (to the bar's » from a concealed member, to the bar's last
//! focusable item from a concealed »), then one `after_native_concealment` closes
//! popovers anchored to what concealed and clears a focus target nothing took over,
//! then every popover anchored to the » of a bar whose set differs from the frame's
//! start gets one `request_close`, so an open overflow menu never lists a stale set.
//!
//! Activation. Every press site posts `Renderer::activation`: `toolbar_overflow`,
//! listing the concealed items in child order, for a bar's » while its bar conceals an
//! item, and `press` otherwise.
//!
//! Spaces. While a bar conceals an item, which is while its » shows, every conversion
//! takes the grow from its `space` children (`Toolbars::hold_space`), keeping their basis
//! and minimum: the width the bar freed lies before the », whose auto margin takes it,
//! and every shown item keeps its place, as `NSToolbar` does. This never changes a
//! decision: grow acts only on a line with free space, so an overflowing row, which
//! gives M and every width, lays out the same, and a space it leaves neither growing nor
//! shrinking has, in a row that fits, the width an overflowing row gives it.
//!
//! Inert bars hide nothing and keep their button concealed: a column or wrapping bar
//! (base style), a bar whose button is missing, hidden by JS or absolutely positioned,
//! and a bar inside a list (rows are laid out as islands). A bar whose own content
//! width changes as a result of its decision freezes until the next commit or window
//! resize. Cost: a frame without bars pays one `is_empty` check; a bar with no trigger
//! O(1); a decision O(children); nothing is quadratic in a bar's children.
use super::{
    Pending, Renderer,
    layout::TextLeaf,
    live,
    nodes::{Nodes, Slot},
    props,
};
use dekto_core::{
    ChangeSet, Direction, Event, EventKind, FlexWrap, NodeId, NodeRef, PopoverAnchor, Position,
    Props, Toolbar, ToolbarOverflow, ToolbarPriority, Tree,
};
use gpui::{Bounds, Pixels, Window};
use std::collections::{HashMap, HashSet};

/// Extra layout computes one frame spends on every toolbar bar together.
pub(super) const MAX_TOOLBAR_PASSES: usize = 3;

/// How far, in points, a row may exceed its content box before it overflows: the
/// tolerance split snapshots use.
const TOLERANCE: f32 = 0.01;

/// The renderer's toolbar state. Empty on a surface without bars, so ordinary paths
/// pay one `is_empty` check.
#[derive(Default)]
pub(super) struct Toolbars {
    /// Registered bars in registration order, which fixes the order bars decide in.
    bars: Vec<Bar>,
    /// Each registered bar's index in `bars`.
    index: HashMap<Slot, usize>,
    /// Bars whose declaration a commit removed: their children re-derive concealment.
    released: Vec<NodeId>,
    /// Images whose natural size changed since the last layout, while bars exist.
    resized_images: Vec<NodeId>,
    /// Extra computes spent in the frame `pass_frame`.
    passes: usize,
    pass_frame: Option<u64>,
    /// The window bounds and scale bars last laid out at; a change unfreezes them.
    viewport: Option<Viewport>,
    /// Bars core conceals an item of, whose `space` children do not grow.
    held: HashSet<Slot>,
}

/// Bitwise window identity, so invalidation needs no numerical tolerance.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Viewport {
    width: u32,
    height: u32,
    scale: u32,
}

/// One registered bar and what its last decision learned.
struct Bar {
    id: NodeId,
    slot: Slot,
    /// Members in child order.
    members: Vec<Member>,
    /// Indices into `members` in the order they leave.
    order: Vec<usize>,
    button: Option<Button>,
    /// Whether the bar may hide anything (see the module docs).
    eligible: bool,
    /// M: what the non-member in-flow children need at their minimum, plus one gap each.
    fixed: Option<f32>,
    /// How many members core conceals as the prefix `order[..concealed]`.
    concealed: usize,
    /// How many other children core conceals: none once a decision applied.
    strays: usize,
    /// Bits of the content width the bar last settled at.
    decided: Option<u32>,
    /// A commit or scale change since the last decision: members, order and
    /// eligibility must be re-read, and widths and M are unknown.
    stale: bool,
    /// Its own decision changed its content width; it waits for a commit or resize.
    frozen: bool,
    phase: Phase,
    /// The bar's Taffy children while it probes.
    probe: Vec<Slot>,
}

/// A child that may leave the bar.
struct Member {
    id: NodeId,
    slot: Slot,
    /// Whether it has a menu row (`item`, not `space`), which shows the button.
    row: bool,
    /// Its margin-box width when space is short, once known.
    width: Option<f32>,
}

/// The bar's overflow button.
struct Button {
    slot: Slot,
    width: Option<f32>,
}

/// Where a bar is within one frame's pass.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase {
    /// Nothing to do this frame.
    Settled,
    /// Read the current layout and decide.
    Decide,
    /// Its probe was computed: read it and decide.
    Probed,
    /// A state was applied and computed at content width bits `width`.
    Applied { width: u32 },
}

/// What a bar's read asks of the shared pass.
#[derive(Clone, Copy)]
enum Action {
    Probe,
    Apply(usize),
}

/// The bar's laid-out content box and gap, in device pixels.
#[derive(Clone, Copy)]
struct Content {
    width: f32,
    height: f32,
    gap: f32,
}

impl Toolbars {
    /// Whether no bar is registered and no released bar still owes its children.
    pub(super) fn is_empty(&self) -> bool {
        self.bars.is_empty() && self.released.is_empty()
    }

    /// Registers `slot` as a bar when `props` declare one, or releases it when it was
    /// one, after its props were read. Two checks on surfaces without bars.
    pub(super) fn declare(&mut self, slot: Slot, id: NodeId, props: &Props) {
        if props.toolbar == Some(Toolbar::Bar) {
            if let Some(&index) = self.index.get(&slot) {
                self.bar_mut(index).stale = true;
            } else {
                self.index.insert(slot, self.bars.len());
                self.bars.push(Bar::new(id, slot));
            }
        } else if !self.index.is_empty()
            && let Some(bar) = self.unregister(slot)
        {
            self.released.push(bar.id);
        }
    }

    /// Forgets a bar whose derived state is retired. One check without bars.
    pub(super) fn retire(&mut self, slot: Slot) {
        if !self.index.is_empty() {
            self.unregister(slot);
        }
        // Slots are reused, so a retired bar's hold leaves with it, registered or not.
        if !self.held.is_empty() {
            self.held.remove(&slot);
        }
    }

    /// Takes the grow away from `node`'s converted `style` when it is a `space` child of
    /// a bar that conceals an item, keeping its basis and minimum, so the width its bar
    /// freed lies before the » (whose auto margin takes it) and every shown item keeps
    /// its place. Applied at every conversion, so no restyle draws a grown space while
    /// its bar conceals. One check without such bars.
    pub(super) fn hold_space(&self, node: NodeRef<'_>, nodes: &Nodes, style: &mut taffy::Style) {
        if !self.held.is_empty()
            && toolbar_role(node) == Some(Toolbar::Space)
            && node
                .parent()
                .and_then(|bar| nodes.slot(bar.id()))
                .is_some_and(|bar| self.held.contains(&bar))
        {
            style.flex_grow = 0.0;
        }
    }

    /// Queues an Image whose natural size changed, so enclosing bars decide again.
    pub(super) fn image_resized(&mut self, id: NodeId) {
        if !self.bars.is_empty() {
            self.resized_images.push(id);
        }
    }

    fn unregister(&mut self, slot: Slot) -> Option<Bar> {
        let index = self.index.remove(&slot)?;
        let bar = self.bars.swap_remove(index);
        if let Some(moved) = self.bars.get(index) {
            self.index.insert(moved.slot, index);
        }
        Some(bar)
    }

    #[expect(
        clippy::indexing_slicing,
        reason = "`index` holds the position of every registered bar in `bars`"
    )]
    fn bar_mut(&mut self, index: usize) -> &mut Bar {
        &mut self.bars[index]
    }
}

impl Bar {
    fn new(id: NodeId, slot: Slot) -> Self {
        Self {
            id,
            slot,
            members: Vec::new(),
            order: Vec::new(),
            button: None,
            eligible: false,
            fixed: None,
            concealed: 0,
            strays: 0,
            decided: None,
            stale: true,
            frozen: false,
            phase: Phase::Settled,
            probe: Vec::new(),
        }
    }

    #[expect(
        clippy::indexing_slicing,
        reason = "`order` holds indices into `members`, rebuilt together"
    )]
    fn ordered(&self, position: usize) -> &Member {
        &self.members[self.order[position]]
    }

    /// The members `order[..count]`, which hiding `count` conceals.
    fn leaving(&self, count: usize) -> impl Iterator<Item = &Member> {
        (0..count.min(self.order.len())).map(|position| self.ordered(position))
    }

    /// The fewest members to hide whose need fits `available`, with every width and M
    /// known (see the module docs). O(members).
    fn decide(&self, content: Content, button: f32, available: f32) -> usize {
        let width = |member: &Member| {
            member
                .width
                .unwrap_or_else(|| unreachable!("a decision measures every member first"))
        };
        let fixed = self
            .fixed
            .unwrap_or_else(|| unreachable!("a decision learns M first"));
        let mut need = fixed - content.gap
            + self
                .members
                .iter()
                .map(|member| width(member) + content.gap)
                .sum::<f32>();
        if need <= available {
            return 0;
        }
        let mut rows = false;
        for position in 0..self.order.len() {
            let member = self.ordered(position);
            need -= width(member) + content.gap;
            if member.row && !rows {
                rows = true;
                need += button + content.gap;
            }
            if need <= available {
                return position + 1;
            }
        }
        self.order.len()
    }
}

/// The `toolbar` role `node` declares, if any.
fn toolbar_role(node: NodeRef<'_>) -> Option<Toolbar> {
    props(node).and_then(|props| props.toolbar)
}

/// The children of `bar` core conceals, in child order. O(children).
fn concealed_children(tree: &Tree, bar: NodeId) -> Vec<NodeId> {
    live(tree, bar)
        .children()
        .map(NodeRef::id)
        .filter(|&child| tree.toolbar_concealed(child))
        .collect()
}

/// A bar's set as it was before the first change a frame made to it.
struct Changed {
    bar: NodeId,
    before: Vec<NodeId>,
}

impl Renderer {
    /// The event activating `node` posts, at every press site (a pointer release,
    /// Enter, a Space release, an assistive Press and an automatic focus group):
    /// `toolbar_overflow` when `node` is a bar's `overflow` child and the bar conceals
    /// at least one `item`, listing those items in child order and never a space;
    /// otherwise `press`. Read from core at the moment of activation, so a commit that
    /// leaves nothing concealed makes it a press again. One declaration read for any
    /// other node, O(bar children) for a ».
    pub(crate) fn activation(tree: &Tree, node: NodeId) -> EventKind {
        let Some(button) = tree
            .get(node)
            .filter(|node| toolbar_role(*node) == Some(Toolbar::Overflow))
        else {
            return EventKind::Press;
        };
        let Some(bar) = button
            .parent()
            .filter(|parent| toolbar_role(*parent) == Some(Toolbar::Bar))
        else {
            return EventKind::Press;
        };
        let items: Box<[NodeId]> = bar
            .children()
            .filter(|child| {
                matches!(toolbar_role(*child), Some(Toolbar::Item { .. }))
                    && tree.toolbar_concealed(child.id())
            })
            .map(NodeRef::id)
            .collect();
        if items.is_empty() {
            return EventKind::Press;
        }
        match ToolbarOverflow::new(items) {
            Ok(overflow) => EventKind::ToolbarOverflow(Box::new(overflow)),
            Err(error) => unreachable!(
                "a bar holds at most MAX_TOOLBAR_CHILDREN children at every batch end, one of \
                 them its button: {error}"
            ),
        }
    }

    /// Follows a commit: re-derives the hidden bit of role children whose bar's
    /// declaration or children changed, or that moved, because core's pruning changes
    /// their concealment with no change flag on them, and makes every bar stale on a
    /// commit with live changes. Free without bars.
    pub(super) fn commit_toolbars(
        &mut self,
        tree: &Tree,
        changes: &ChangeSet,
        pending: &mut Pending,
    ) {
        if !self.toolbars.is_empty() {
            self.commit_toolbars_cold(tree, changes, pending);
        }
    }

    #[cold]
    #[inline(never)]
    fn commit_toolbars_cold(&mut self, tree: &Tree, changes: &ChangeSet, pending: &mut Pending) {
        let released = std::mem::take(&mut self.toolbars.released);
        let mut touched = released.clone();
        for change in &changes.live {
            if change.children || change.split() || change.style || change.hidden {
                touched.push(change.id);
            }
            let node = live(tree, change.id);
            if (change.created || change.parent || change.hidden || change.style || change.split())
                && let Some(parent) = node.parent()
            {
                touched.push(parent.id());
            }
            // A role child that left its bar keeps the hidden bit the bar gave it, and a
            // space the grow its bar held or released.
            if change.parent && !change.created {
                self.refresh_role_child(node, pending);
                if toolbar_role(node) == Some(Toolbar::Space)
                    && let Some(slot) = self.nodes.slot(change.id)
                {
                    self.queue_restyle(slot);
                }
            }
        }
        touched.sort_unstable();
        touched.dedup();
        for id in touched {
            let Some(node) = tree.get(id) else {
                continue;
            };
            let Some(slot) = self.nodes.slot(id) else {
                continue;
            };
            if !self.toolbars.index.contains_key(&slot) && !released.contains(&id) {
                continue;
            }
            for child in node.children() {
                self.refresh_role_child(child, pending);
            }
            // Core's pruning may have unconcealed the bar's last concealed item.
            self.hold_spaces(tree, slot, id);
        }
        if !changes.live.is_empty() || !changes.destroyed.is_empty() {
            for bar in &mut self.toolbars.bars {
                bar.stale = true;
                bar.frozen = false;
            }
        }
    }

    /// Holds the spaces of bar `id` (at `slot`) while it is registered and core conceals
    /// one of its items, which is exactly while its » shows, and releases them
    /// otherwise. When that changes, queues a restyle of every child declaring `space`,
    /// hidden or not, so the next conversion applies it (`Toolbars::hold_space`); a
    /// frame's pass converts and computes after every apply, and a commit's restyles
    /// reach its frame's first compute, so neither adds a compute. O(children).
    fn hold_spaces(&mut self, tree: &Tree, slot: Slot, id: NodeId) {
        let bar = live(tree, id);
        let hold = self.toolbars.index.contains_key(&slot)
            && bar.children().any(|child| {
                matches!(toolbar_role(child), Some(Toolbar::Item { .. }))
                    && tree.toolbar_concealed(child.id())
            });
        let changed = if hold {
            self.toolbars.held.insert(slot)
        } else {
            self.toolbars.held.remove(&slot)
        };
        if !changed {
            return;
        }
        for child in bar.children() {
            // A released bar that became a list in the same commit has children outside
            // its row window with no derived state; realizing one converts its style
            // under the hold as it is then.
            if toolbar_role(child) == Some(Toolbar::Space)
                && let Some(space) = self.nodes.slot(child.id())
            {
                self.queue_restyle(space);
            }
        }
    }

    /// Re-derives the hidden bit of `node` when it declares a role a bar can conceal.
    fn refresh_role_child(&mut self, node: NodeRef<'_>, pending: &mut Pending) {
        let Some(slot) = self.nodes.slot(node.id()) else {
            return;
        };
        let marks = self.nodes.get(slot).marks;
        if marks.retire
            || marks.fresh
            || !props(node).is_some_and(|props| {
                matches!(
                    props.toolbar,
                    Some(Toolbar::Item { .. } | Toolbar::Space | Toolbar::Overflow)
                )
            })
        {
            return;
        }
        self.refresh_props(slot, node, false, pending);
    }

    /// Decides every triggered bar after the frame's base or split compute. Free
    /// without bars.
    pub(super) fn layout_toolbars(
        &mut self,
        tree: &mut Tree,
        bounds: Bounds<Pixels>,
        scale: f32,
        window: &Window,
    ) {
        if !self.toolbars.bars.is_empty() {
            self.layout_toolbars_cold(tree, bounds, scale, window);
        }
    }

    #[cold]
    #[inline(never)]
    fn layout_toolbars_cold(
        &mut self,
        tree: &mut Tree,
        bounds: Bounds<Pixels>,
        scale: f32,
        window: &Window,
    ) {
        let frame = self.lists.measurement.frame;
        if self.toolbars.pass_frame != Some(frame) {
            self.toolbars.pass_frame = Some(frame);
            self.toolbars.passes = 0;
        }
        self.observe_viewport(bounds, scale);
        self.stale_resized_image_bars(tree);
        let mut bars = std::mem::take(&mut self.toolbars.bars);
        for bar in &mut bars {
            bar.phase = Phase::Settled;
            if self.triggered(tree, bar) {
                if bar.stale {
                    self.rebuild_bar(tree, bar);
                }
                bar.phase = Phase::Decide;
            }
        }
        let mut changed: Vec<Changed> = Vec::new();
        let mut continuing = false;
        loop {
            let mut actions = Vec::new();
            for (index, bar) in bars.iter_mut().enumerate() {
                if matches!(bar.phase, Phase::Decide | Phase::Probed) {
                    match self.read_bar(bar, scale, window) {
                        Some(action) => actions.push((index, action)),
                        None => self.settle_bar(bar),
                    }
                }
            }
            let left = MAX_TOOLBAR_PASSES.saturating_sub(self.toolbars.passes);
            let mut pending = Pending::default();
            for (index, action) in actions {
                let Some(bar) = bars.get_mut(index) else {
                    unreachable!("actions name bars by their index");
                };
                match action {
                    Action::Probe if left >= 2 => {
                        self.probe(tree, bar);
                        bar.phase = Phase::Probed;
                    }
                    Action::Apply(count) if left >= 1 => {
                        if let Some(before) = self.apply_bar(tree, bar, count, &mut pending)
                            && !changed.iter().any(|entry| entry.bar == bar.id)
                        {
                            changed.push(Changed {
                                bar: bar.id,
                                before,
                            });
                        }
                        bar.phase = Phase::Applied {
                            width: self.content(bar.slot).width.to_bits(),
                        };
                    }
                    // Out of budget: the last applied state stays, fully computed.
                    Action::Probe | Action::Apply(_) => {
                        debug_assert!(
                            bar.phase != Phase::Probed,
                            "a probe is admitted only with a pass left for its final state"
                        );
                        continuing = true;
                        bar.phase = Phase::Settled;
                    }
                }
            }
            if !bars
                .iter()
                .any(|bar| matches!(bar.phase, Phase::Probed | Phase::Applied { .. }))
            {
                break;
            }
            self.finish(tree, pending, &[]);
            self.convert_styles(tree, scale);
            self.compute_full_layout(bounds, scale, window);
            self.counters.toolbar_computes += 1;
            self.toolbars.passes += 1;
            // A probe's layout is never read by another bar: what it moved is judged
            // after the probing bar's final compute.
            if !bars.iter().any(|bar| bar.phase == Phase::Probed) {
                let applied = bars
                    .iter()
                    .filter(|bar| matches!(bar.phase, Phase::Applied { .. }))
                    .count();
                for bar in &mut bars {
                    self.after_compute(tree, bar, applied, scale);
                }
            }
        }
        if continuing {
            window.request_animation_frame();
        }
        self.toolbars.bars = bars;
        if !changed.is_empty() {
            self.after_toolbar_concealment(tree, &changed, window);
        }
    }

    /// Follows a frame that changed core's concealed set: hands focus on from what
    /// concealed, then lets `after_native_concealment` revalidate popovers (a blocking
    /// popover that closes returns focus past a concealed return target the same way)
    /// and clear a focus target nothing took over, then closes the menus anchored to the
    /// » of each bar whose set now differs from the frame's start.
    fn after_toolbar_concealment(&mut self, tree: &Tree, changed: &[Changed], window: &Window) {
        let focused = self.focus.target;
        self.hand_focus_on(tree);
        self.after_native_concealment(tree);
        if self.focus.target.is_some() && self.focus.target != focused && !self.restyle.is_empty() {
            // The new target's focus style reaches layout, and this frame's last compute
            // is done: the next frame lays it out.
            window.request_animation_frame();
        }
        if !self.layers.popovers.is_empty() {
            self.close_overflow_menus(tree, changed);
        }
    }

    /// Moves focus off a node the pass concealed to its `overflow_focus_destination`,
    /// keeping focus-visible, with one blur/focus pair. With no destination, focus stays
    /// for `after_native_concealment` to clear. Only records the target and queues
    /// events, as every focus change does.
    fn hand_focus_on(&mut self, tree: &Tree) {
        let Some(destination) = self
            .focus
            .target
            .filter(|&id| !self.eligible(tree, id))
            .and_then(|target| self.overflow_focus_destination(tree, target))
        else {
            return;
        };
        let visible = self.focus.visible;
        self.change_focus(tree, Some(destination), visible);
    }

    /// Where focus belongs instead of `target` when native overflow concealed it or a
    /// member holding it: from a concealed member to its bar's », from a concealed » to
    /// the bar's last item that can take focus. The innermost concealed toolbar node on
    /// the target's path whose destination can take focus decides; `None` when none
    /// has one (a split pane on the path has no toolbar role). O(depth) walk, plus
    /// O(bar children) per concealed toolbar node on it.
    pub(super) fn overflow_focus_destination(&self, tree: &Tree, target: NodeId) -> Option<NodeId> {
        std::iter::successors(tree.get(target), |node| node.parent())
            .filter(|node| node.natively_concealed())
            .find_map(|concealed| {
                let mut siblings = concealed.parent()?.children().map(NodeRef::id);
                match toolbar_role(concealed)? {
                    Toolbar::Item { .. } | Toolbar::Space => siblings
                        .find(|&sibling| {
                            tree.get(sibling).and_then(toolbar_role) == Some(Toolbar::Overflow)
                        })
                        .filter(|&button| self.eligible(tree, button)),
                    Toolbar::Overflow => siblings.rfind(|&sibling| {
                        matches!(
                            tree.get(sibling).and_then(toolbar_role),
                            Some(Toolbar::Item { .. })
                        ) && self.eligible(tree, sibling)
                    }),
                    Toolbar::Bar => None,
                }
            })
    }

    /// Posts one `request_close`, in layer order, to every popover that is valid and not
    /// natively dismissed whose anchor is the » of a bar whose concealed set differs from
    /// what it was when the frame began. A popover whose » concealed was invalidated, and
    /// asked to close, by `after_native_concealment`, so it gets nothing more here.
    /// O(popovers + changed bars' children).
    fn close_overflow_menus(&mut self, tree: &Tree, changed: &[Changed]) {
        let buttons: Vec<NodeId> = changed
            .iter()
            .filter(|entry| concealed_children(tree, entry.bar) != entry.before)
            .filter_map(|entry| {
                live(tree, entry.bar)
                    .children()
                    .find(|child| toolbar_role(*child) == Some(Toolbar::Overflow))
                    .map(NodeRef::id)
            })
            .collect();
        if buttons.is_empty() {
            return;
        }
        let mut menus: Vec<NodeId> = self
            .layers
            .popovers
            .iter()
            .filter(|(_, state)| {
                state.valid
                    && !state.dismissed
                    && matches!(state.declaration.anchor,
                        PopoverAnchor::Node(anchor) if buttons.contains(&anchor))
            })
            .map(|(&id, _)| id)
            .collect();
        menus.sort_unstable_by_key(|id| self.layers.order.get(id).copied());
        for node in menus {
            self.focus.post(Event {
                node,
                kind: EventKind::RequestClose,
            });
        }
    }

    /// Unfreezes every bar when the window's bounds or scale changed, and makes every
    /// bar stale when its scale did, since widths are device pixels.
    fn observe_viewport(&mut self, bounds: Bounds<Pixels>, scale: f32) {
        let viewport = Viewport {
            width: f32::from(bounds.size.width).to_bits(),
            height: f32::from(bounds.size.height).to_bits(),
            scale: scale.to_bits(),
        };
        let Some(previous) = self.toolbars.viewport.replace(viewport) else {
            return;
        };
        if previous == viewport {
            return;
        }
        for bar in &mut self.toolbars.bars {
            bar.frozen = false;
            bar.stale |= previous.scale != viewport.scale;
        }
    }

    /// Makes every bar around an Image whose natural size changed stale. O(depth) per
    /// queued Image.
    fn stale_resized_image_bars(&mut self, tree: &Tree) {
        for id in std::mem::take(&mut self.toolbars.resized_images) {
            // A destroyed Image has nothing around it any more.
            let Some(image) = tree.get(id) else {
                continue;
            };
            for ancestor in std::iter::successors(image.parent(), |node| node.parent()) {
                if let Some(slot) = self.nodes.slot(ancestor.id())
                    && let Some(&index) = self.toolbars.index.get(&slot)
                {
                    self.toolbars.bar_mut(index).stale = true;
                }
            }
        }
    }

    /// Re-reads `bar`'s members, button, order, eligibility and core's concealed set.
    /// O(children + depth).
    fn rebuild_bar(&self, tree: &Tree, bar: &mut Bar) {
        bar.fixed = None;
        bar.members.clear();
        bar.order.clear();
        bar.button = None;
        let node = live(tree, bar.id);
        let Some(declared) = props(node) else {
            unreachable!("a registered bar is a View");
        };
        let mut button_shown = false;
        let mut core_concealed = 0_usize;
        let mut priorities = Vec::new();
        for child in node.children() {
            core_concealed += usize::from(tree.toolbar_concealed(child.id()));
            let Some(child_props) = props(child) else {
                continue;
            };
            let in_flow =
                !child_props.hidden && child_props.style.position != Some(Position::Absolute);
            let Some(slot) = self.nodes.slot(child.id()) else {
                unreachable!("a bar's element children own derived state");
            };
            let (row, priority) = match child_props.toolbar {
                Some(Toolbar::Item { priority }) => (true, priority),
                Some(Toolbar::Space) => (false, ToolbarPriority::Standard),
                Some(Toolbar::Overflow) => {
                    bar.button = Some(Button { slot, width: None });
                    button_shown = in_flow;
                    continue;
                }
                Some(Toolbar::Bar) | None => continue,
            };
            if in_flow {
                priorities.push(priority);
                bar.members.push(Member {
                    id: child.id(),
                    slot,
                    row,
                    width: None,
                });
            }
        }
        for wanted in [
            ToolbarPriority::Low,
            ToolbarPriority::Standard,
            ToolbarPriority::High,
        ] {
            bar.order.extend(
                priorities
                    .iter()
                    .enumerate()
                    .rev()
                    .filter(|(_, priority)| **priority == wanted)
                    .map(|(index, _)| index),
            );
        }
        let style = &declared.style;
        bar.eligible = button_shown
            && style.direction == Some(Direction::Row)
            && style.flex_wrap != Some(FlexWrap::Wrap)
            && !std::iter::successors(node.parent(), |ancestor| ancestor.parent())
                .any(|ancestor| props(ancestor).is_some_and(|props| props.list.is_some()));
        bar.concealed = (0..bar.order.len())
            .take_while(|&position| tree.toolbar_concealed(bar.ordered(position).id))
            .count();
        bar.strays = core_concealed - bar.concealed;
    }

    /// Whether `bar` must decide this frame: shown, and stale or at a new content width.
    fn triggered(&self, tree: &Tree, bar: &Bar) -> bool {
        if bar.frozen {
            return false;
        }
        let width = self.content(bar.slot).width.to_bits();
        (bar.stale || bar.decided != Some(width)) && self.shown(tree, bar.id)
    }

    /// Records that `bar` settled at its current content width.
    fn settle_bar(&self, bar: &mut Bar) {
        bar.decided = Some(self.content(bar.slot).width.to_bits());
        bar.stale = false;
        bar.phase = Phase::Settled;
    }

    /// The bar's content box and resolved column gap from its last layout.
    fn content(&self, slot: Slot) -> Content {
        let node = self.nodes.get(slot).layout;
        let placement = self.layout.placement(node);
        let padding = self.layout.padding(node);
        let border = self.layout.border(node);
        let width = placement.width - padding.left - padding.right - border.left - border.right;
        Content {
            width,
            height: placement.height - padding.top - padding.bottom - border.top - border.bottom,
            gap: self.layout.column_gap(node, width),
        }
    }

    /// Measures `bar`'s current row T (in-flow margin boxes plus the gaps between
    /// them) and returns whether it overflows. Refreshes the widths it gives (every
    /// attached member's and the button's when it overflows, only inflexible ones'
    /// when it fits) and learns M from an overflowing row. A probing bar has every
    /// member attached and the button detached. O(children).
    fn measure_bar_row(&self, bar: &mut Bar, content: Content, scale: f32) -> bool {
        let probing = bar.phase == Phase::Probed;
        let children = if probing {
            &bar.probe
        } else {
            &self.nodes.get(bar.slot).children
        };
        let mut length = 0.0;
        let mut count = 0_u16;
        for &slot in children {
            let node = self.nodes.get(slot).layout;
            if self.layout.in_flow(node) {
                length += self.layout.outer_width(node, content.width);
                count += 1;
            }
        }
        if count > 0 {
            length += content.gap * f32::from(count - 1);
        }
        let overflows = length > content.width + TOLERANCE * scale;
        let mut fixed = length + content.gap;
        for member in &mut bar.members {
            let node = self.nodes.get(member.slot).layout;
            if (probing || !self.nodes.get(member.slot).hidden) && self.layout.in_flow(node) {
                let width = self.layout.outer_width(node, content.width);
                if overflows || self.layout.inflexible(node) {
                    member.width = Some(width);
                }
                fixed -= width + content.gap;
            }
        }
        if let Some(button) = &mut bar.button
            && !probing
            && !self.nodes.get(button.slot).hidden
        {
            let node = self.nodes.get(button.slot).layout;
            let width = self.layout.outer_width(node, content.width);
            if overflows || self.layout.inflexible(node) {
                button.width = Some(width);
            }
            fixed -= width + content.gap;
        }
        if overflows {
            bar.fixed = Some(fixed);
        }
        overflows
    }

    /// Reads `bar`'s layout and decides: `None` when it settles as it is.
    fn read_bar(&mut self, bar: &mut Bar, scale: f32, window: &Window) -> Option<Action> {
        if !bar.eligible {
            return (bar.concealed > 0 || bar.strays > 0).then_some(Action::Apply(0));
        }
        let content = self.content(bar.slot);
        let overflows = self.measure_bar_row(bar, content, scale);
        let probed = bar.phase == Phase::Probed;
        if !overflows {
            if probed {
                return Some(Action::Apply(0));
            }
            if bar.concealed == 0 && bar.strays == 0 {
                return None;
            }
            // M or a concealed width may have changed since they were learned.
            if bar.stale || bar.strays > 0 || bar.fixed.is_none() {
                return Some(Action::Probe);
            }
        }
        self.measure_unknown(bar, content, scale, window);
        let button = bar
            .button
            .as_ref()
            .and_then(|button| button.width)
            .unwrap_or_else(|| unreachable!("an eligible bar's button is measured"));
        let count = bar.decide(content, button, content.width + TOLERANCE * scale);
        (probed || count != bar.concealed || bar.strays > 0).then_some(Action::Apply(count))
    }

    /// Fills in each member's and the button's unknown width: a detached one (a
    /// concealed member, or the button outside a probe) is measured alone with the
    /// bar's content height across, as a Taffy root that leaves the outer tree's caches
    /// untouched; an attached one (whose row fits and which grows or shrinks) takes its
    /// laid-out width.
    fn measure_unknown(&mut self, bar: &mut Bar, content: Content, scale: f32, window: &Window) {
        let probing = bar.phase == Phase::Probed;
        for member in &mut bar.members {
            if member.width.is_none() {
                let attached = probing || !self.nodes.get(member.slot).hidden;
                member.width = Some(self.width_of(member.slot, attached, content, scale, window));
            }
        }
        if let Some(button) = &mut bar.button
            && button.width.is_none()
        {
            let attached = !probing && !self.nodes.get(button.slot).hidden;
            button.width = Some(self.width_of(button.slot, attached, content, scale, window));
        }
    }

    /// The margin-box width of `slot`: from the last layout when `attached`, else laid
    /// out alone at max-content.
    fn width_of(
        &mut self,
        slot: Slot,
        attached: bool,
        content: Content,
        scale: f32,
        window: &Window,
    ) -> f32 {
        let root = self.nodes.get(slot).layout;
        if attached {
            return self.layout.outer_width(root, content.width);
        }
        let Self {
            nodes,
            layout,
            counters,
            ..
        } = self;
        let text = window.text_system();
        layout.compute_intrinsic_island(
            root,
            content.height,
            true,
            scale,
            |TextLeaf(leaf), known, available| {
                nodes
                    .get_mut(leaf)
                    .measure(known, available, scale, text, counters)
            },
        );
        layout.outer_width(root, content.width)
    }

    /// Attaches, in Taffy only, every member and every other attached child in child
    /// order, with the button detached. Writes no core state, hidden bit, focus or
    /// accessibility; the final state replaces it before anything reads layout.
    fn probe(&mut self, tree: &Tree, bar: &mut Bar) {
        let attached: std::collections::HashSet<Slot> =
            self.nodes.get(bar.slot).children.iter().copied().collect();
        let button = bar.button.as_ref().map(|button| button.slot);
        bar.probe.clear();
        let mut member = bar.members.iter().peekable();
        for child in live(tree, bar.id).children() {
            let Some(slot) = self.nodes.slot(child.id()) else {
                continue;
            };
            let is_member = member.peek().is_some_and(|next| next.slot == slot);
            if is_member {
                member.next();
            }
            if is_member || (attached.contains(&slot) && Some(slot) != button) {
                bar.probe.push(slot);
            }
        }
        let layouts: Vec<_> = bar
            .probe
            .iter()
            .map(|&slot| self.nodes.get(slot).layout)
            .collect();
        let parent = self.nodes.get(bar.slot).layout;
        self.layout.set_children(parent, &[]);
        self.layout.set_children(parent, &layouts);
        self.counters.layout_writes += 1;
    }

    /// Makes core conceal exactly `order[..count]` of `bar`, re-derives the hidden bit
    /// of every child whose concealment changed and of the button, and queues the bar's
    /// children for one re-read. Returns the set core concealed before, in child order,
    /// when it changed. O(children).
    fn apply_bar(
        &mut self,
        tree: &mut Tree,
        bar: &mut Bar,
        count: usize,
        pending: &mut Pending,
    ) -> Option<Vec<NodeId>> {
        let count = if bar.eligible { count } else { 0 };
        let before = concealed_children(tree, bar.id);
        let wanted: Vec<NodeId> = bar.leaving(count).map(|member| member.id).collect();
        let changed = tree
            .set_toolbar_concealed(bar.id, &wanted)
            .unwrap_or_else(|reason| {
                unreachable!("the pass conceals live members of a live bar: {reason}")
            });
        if changed {
            for id in before.iter().chain(&wanted) {
                let node = live(tree, *id);
                self.refresh_role_child(node, pending);
            }
            if let Some(button) = &bar.button {
                let id = self.nodes.get(button.slot).id;
                self.refresh_role_child(live(tree, id), pending);
            }
            self.hold_spaces(tree, bar.slot, bar.id);
        }
        bar.concealed = count;
        bar.strays = 0;
        self.queue_resync(bar.slot, pending);
        changed.then_some(before)
    }

    /// Moves `bar` on after a shared compute that no probe shaped. An applied bar whose
    /// own decision moved its content width freezes when it alone applied since the
    /// last such compute, else decides again; one whose row still overflows learns M
    /// and decides again (a percentage minimum); any other applied bar settles. A
    /// settled bar whose width another bar's decision moved decides again.
    fn after_compute(&self, tree: &Tree, bar: &mut Bar, applied: usize, scale: f32) {
        let width = self.content(bar.slot).width.to_bits();
        match bar.phase {
            Phase::Applied { width: decided } if decided != width => {
                if applied == 1 {
                    bar.frozen = true;
                    self.settle_bar(bar);
                } else {
                    bar.phase = Phase::Decide;
                }
            }
            Phase::Applied { .. } => {
                let content = self.content(bar.slot);
                let overflows = self.measure_bar_row(bar, content, scale);
                if bar.eligible && overflows && bar.concealed < bar.members.len() {
                    bar.phase = Phase::Decide;
                } else {
                    self.settle_bar(bar);
                }
            }
            Phase::Settled => {
                if !bar.frozen
                    && bar.decided.is_some_and(|decided| decided != width)
                    && self.shown(tree, bar.id)
                {
                    // A bar hidden when the frame began was not rebuilt; a commit since
                    // its last decision may have destroyed or re-roled its members.
                    if bar.stale {
                        self.rebuild_bar(tree, bar);
                    }
                    bar.phase = Phase::Decide;
                }
            }
            Phase::Decide | Phase::Probed => {}
        }
    }
}
