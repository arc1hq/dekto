//! Retained renderer: derived per-node state kept in step with core change sets, laid
//! out by a persistent Taffy tree and drawn by one GPUI element.
//!
//! Work per commit follows the change set: nodes it names, the owning paragraph of
//! changed inline text, one child-list re-read per structurally changed parent, and
//! percentage growth propagated only while it changes. Work per frame: style conversion
//! for nodes queued by commits, Taffy layout along dirtied paths, one clamp per scroll
//! container, and one paint pass over the visible tree that no clip culls, which is the
//! only per-frame walk. A scroll frame queues no styles and dirties no layout, so it
//! costs the clamps and the culled paint pass.
//!
//! Hover and press state (`interaction`) live here too, evaluated from the latest
//! frame's hit regions with no JS involvement. Every style read goes through the
//! node's effective style, so an active overlay is restyled, laid out and painted
//! exactly like an ordinary style update of the same fields. While the pointer is in
//! the window, a frame also scans its hit regions once to resolve hover at the pointer;
//! when that changes a drawn style (content moved under the pointer), the frame
//! records its paint pass a second time, after a layout if an overlay touched layout.
//! A pointer move costs one grid query, plus the nodes entering and leaving hover and a
//! frame only when hover changes.
pub(crate) mod a11y;
mod animation;
mod autoscroll;
mod chevron;
mod combobox;
mod context_menu;
pub(crate) mod date_field;
mod drag;
mod element;
mod focus;
mod hit;
pub(crate) mod image;
mod indicator;
mod input;
mod input_caret;
mod input_lines;
mod interaction;
mod layout;
mod list;
mod list_anchor;
mod list_binding;
mod list_index;
mod list_logical;
mod list_selection;
mod outline;
// SEC-4 exposes queries for the subsequent sticky realization stage (S5).
#[allow(dead_code)]
mod list_sticky;
mod nodes;
mod paint;
mod popover;
mod scroll;
mod selection;
mod sheet;
mod slider;
mod split;
pub(crate) mod stepper;
mod table;
mod text;
mod tooltip;
pub(crate) mod window_drag;

#[cfg(test)]
mod tests;

#[cfg(test)]
#[path = "../tests/combobox_keys.rs"]
mod combobox_keys;

#[cfg(test)]
#[path = "../tests/split.rs"]
mod split_tests;

pub(crate) use element::SurfaceElement;
pub(crate) use input::{KeyAction, key_action, multiline_key_action};
#[cfg(test)]
pub(crate) use input::{PaintedInput, PaintedMultiline};
pub(crate) use input_caret::{BlinkPeriods, CaretSettings};

use crate::overlay::{self, Activity};
use gpui::{Bounds, Hsla, Pixels, Point, Window};
use interaction::Interaction;
use layout::{LayoutTree, TextLeaf};
use nodes::{Content, Decoration, NodeState, Nodes, Slot, Ticket};
pub(crate) use scroll::LogicalAxes;
use scroll::{Axes, ScrollState};
use std::collections::{HashMap, HashSet};
#[cfg(any(test, feature = "test-support"))]
pub(crate) use table::TableCounters;
use tansy_core::{
    ChangeSet, Kind, NodeId, NodeKind, NodeMap, NodeRef, NodeSet, Overflow, Props, Scroll, Style,
    Tree,
};
use text::{ParagraphState, Rebuild};

/// Whether a commit changed nothing about a node but its accessibility declaration.
/// The declaration affects neither layout nor paint, and the accessibility snapshot is
/// invalidated by the commit while an adapter is active, so such a change
/// needs no derived-state work, not even the paragraph re-read an inline span's
/// changes otherwise cause, beyond the disabled interest flag (`refresh_disabled`).
fn accessibility_only(change: &tansy_core::NodeChange) -> bool {
    let tansy_core::NodeChange {
        id: _,
        accessibility,
        tooltip,
        created,
        style,
        layout_style,
        hover_style,
        focus_style,
        pressed_style,
        press,
        focusable,
        hidden,
        scroll,
        list,
        list_rows,
        input,
        image,
        indicator,
        input_reply,
        slider_reply,
        slider: _,
        text,
        parent,
        children,
        ..
    } = *change;
    accessibility
        && input_reply.is_none()
        && slider_reply.is_none()
        && !(tooltip
            || created
            || style
            || layout_style
            || hover_style
            || focus_style
            || pressed_style
            || press
            || focusable
            || hidden
            || scroll
            || list
            || list_rows
            || change.split()
            || change.layer()
            || change.drop_style()
            || change.selected_style()
            || input
            || image
            || indicator
            || text
            || parent
            || children)
}

/// Whether a commit changed any of a node's state overlays, applied or not.
fn overlays_changed(change: &tansy_core::NodeChange) -> bool {
    change.focus_style
        || change.hover_style
        || change.pressed_style
        // The same shared bit as `inactive_style()` (v53).
        || change.drop_style()
        || change.selected_style()
}

/// Whether a commit changed an overlay that applies to the node in `activity`, which
/// is a change of the style the node is drawn with.
fn applied_overlay_changed(change: &tansy_core::NodeChange, activity: Activity) -> bool {
    (change.focus_style && activity.focused)
        || (change.hover_style && activity.hovered)
        || (change.pressed_style && activity.pressed)
        // One shared bit reports both overlays; re-reading both costs O(1).
        || (change.drop_style() && (activity.drop_target || activity.inactive))
        || (change.selected_style() && activity.selected)
}

/// Deterministic work counters, the evidence for incrementality tests and benchmarks.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Counters {
    /// Accessibility snapshots built, only while the platform adapter is active.
    pub(crate) a11y_builds: u64,
    /// Accessibility action listeners registered with GPUI, only while it is active.
    pub(crate) a11y_listeners: u64,
    /// Nodes whose layout style was converted for Taffy.
    pub(crate) styled: u64,
    /// Additional root computes used to promote split holding tiers.
    pub(crate) split_computes: u64,
    /// Taffy writes that dirty layout: changed styles, child lists, text leaves.
    pub(crate) layout_writes: u64,
    /// Children enumerated while re-reading changed child lists.
    pub(crate) child_reads: u64,
    /// Paragraphs re-read from the core tree.
    pub(crate) paragraphs: u64,
    /// Calls into GPUI's text shaper.
    pub(crate) shapes: u64,
    /// Taffy measure callbacks for text leaves.
    pub(crate) measures: u64,
    /// Nodes visited by paint passes.
    pub(crate) painted: u64,
    /// Nodes visited while propagating percentage growth.
    pub(crate) growth: u64,
    /// Child subtree extents read by culled paint: binary-search probes, order checks
    /// and the per-child clip test.
    pub(crate) extent_reads: u64,
    /// List indices rebuilt after structural commits.
    pub(crate) list_rebuilds: u64,
    /// Window rows visited for independent layout.
    pub(crate) list_rows: u64,
    /// Core children read while propagating percentage growth outside list windows.
    pub(crate) growth_child_reads: u64,
    /// Text input scroll offsets recomputed after a text, selection, width or shape change.
    pub(crate) input_reveals: u64,
    /// Root children examined to derive the root's layer paint order. Only a commit that
    /// re-reads the root's children while it has layers does this; a frame never does.
    pub(crate) layer_order_reads: u64,
}

#[cfg(test)]
impl std::ops::Sub for Counters {
    type Output = Self;

    /// Work done between two readings, `later - earlier`.
    fn sub(self, earlier: Self) -> Self {
        Self {
            a11y_builds: self.a11y_builds - earlier.a11y_builds,
            a11y_listeners: self.a11y_listeners - earlier.a11y_listeners,
            styled: self.styled - earlier.styled,
            split_computes: self.split_computes - earlier.split_computes,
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
        }
    }
}

/// Which derived state a core node needs: fixed by its own kind and its parent's kind.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Role {
    Root,
    View,
    Paragraph,
    Input,
}

impl Role {
    /// Layout nodes `Renderer::create` makes for a node of this role.
    fn layout_nodes(self) -> usize {
        match self {
            // Registered with the window, never created by a commit.
            Role::Root => 0,
            // A container; an input's own box is its measured leaf.
            Role::View | Role::Input => 1,
            // A container and its measured text leaf.
            Role::Paragraph => 2,
        }
    }
}

/// What one commit does to a live node's derived state.
#[derive(Clone, Copy, Debug)]
enum Derivation {
    Create(Role),
    Retire(Slot),
    Keep,
}

fn role(node: NodeRef<'_>) -> Option<Role> {
    match node.kind() {
        NodeKind::Root => Some(Role::Root),
        NodeKind::Element(
            Kind::View(_)
            | Kind::Image(_)
            | Kind::ActivityIndicator(_)
            | Kind::Slider(_)
            | Kind::Stepper(_),
        ) => Some(Role::View),
        NodeKind::Element(Kind::TextInput(_)) => Some(Role::Input),
        NodeKind::Element(Kind::Text(_)) => match node.parent().map(NodeRef::kind) {
            Some(NodeKind::Root | NodeKind::Element(Kind::View(_))) => Some(Role::Paragraph),
            Some(NodeKind::Element(
                Kind::Text(_)
                | Kind::Raw(_)
                | Kind::TextInput(_)
                | Kind::Image(_)
                | Kind::ActivityIndicator(_)
                | Kind::Slider(_)
                | Kind::Stepper(_),
            ))
            | None => None,
        },
        NodeKind::Element(Kind::Raw(_)) => None,
    }
}

pub(crate) fn props(node: NodeRef<'_>) -> Option<&Props> {
    match node.kind() {
        NodeKind::Element(Kind::View(props) | Kind::Text(props)) => Some(props),
        NodeKind::Element(Kind::TextInput(input)) => Some(&input.props),
        NodeKind::Element(Kind::Image(image)) => Some(&image.props),
        NodeKind::Element(Kind::Stepper(stepper)) => Some(&stepper.props),
        NodeKind::Element(Kind::Slider(slider)) => Some(&slider.props),
        NodeKind::Element(Kind::ActivityIndicator(indicator)) => Some(&indicator.props),
        NodeKind::Root | NodeKind::Element(Kind::Raw(_)) => None,
    }
}

/// The paragraph a span or raw string belongs to, if its chain reaches a laid-out `Text`.
fn owning_paragraph(node: NodeRef<'_>) -> Option<NodeRef<'_>> {
    let mut cursor = node;
    loop {
        let parent = cursor.parent()?;
        match parent.kind() {
            NodeKind::Element(Kind::Text(_)) => cursor = parent,
            NodeKind::Root | NodeKind::Element(Kind::View(_)) => {
                return matches!(cursor.kind(), NodeKind::Element(Kind::Text(_))).then_some(cursor);
            }
            NodeKind::Element(
                Kind::Raw(_)
                | Kind::TextInput(_)
                | Kind::Image(_)
                | Kind::ActivityIndicator(_)
                | Kind::Slider(_)
                | Kind::Stepper(_),
            ) => {
                unreachable!("leaf has no children")
            }
        }
    }
}

/// Whether a `View` with effective style `style` and `scroll` axes clips its
/// descendants; paragraphs never do.
fn view_clips(style: &Style, scroll: Scroll) -> bool {
    style.overflow == Some(Overflow::Hidden) || scroll != Scroll::None
}

fn decoration(style: &Style) -> Decoration {
    Decoration {
        background: style.background.map(crate::style::color),
        border_color: style.border_color.map(crate::style::color),
        border_width: gpui::px(crate::style::number(
            style.border_width.map_or(0.0, tansy_core::NonNegative::get),
        )),
        corner_radius: gpui::px(crate::style::number(
            style
                .border_radius
                .map_or(0.0, tansy_core::NonNegative::get),
        )),
        opacity: crate::style::number(style.opacity.map_or(1.0, tansy_core::Opacity::get)),
    }
}

/// Work collected while one change set is processed.
#[derive(Default)]
struct Pending {
    fresh: Vec<Slot>,
    resync: Vec<Slot>,
    paragraphs: Vec<Slot>,
    growth: Vec<Slot>,
    retire: Vec<Slot>,
}

/// How a layer consumed a press-down before ordinary press handling.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum LayerPress {
    /// Outside the topmost popover: it was asked to close.
    Dismissed,
    /// On a popover's padding, or while a blocking layer has not painted yet.
    Absorbed,
}

pub(crate) struct Renderer {
    a11y_cache: a11y::Cache,
    a11y_dirty: bool,
    nodes: Nodes,
    layout: LayoutTree,
    root: Slot,
    /// Root layer count and last committed open state, independent of visibility.
    layers: HashMap<NodeId, bool>,
    /// Last shown open layer in root child order, refreshed only by relevant commits.
    topmost_blocking: Option<NodeId>,
    /// Scope represented by the last completed paint, independent of later commits.
    painted_blocking: Option<NodeId>,
    pointer_consumed: bool,
    /// A press that claimed a window move, until its move, release or disarm.
    window_drag: Option<window_drag::DragArm>,
    /// Root child order of popover layers, rebuilt only on relevant commits.
    layer_order: HashMap<NodeId, usize>,
    /// The root's painted layers in child order: the tail of the root's child slot list,
    /// rebuilt whenever that list is. Empty exactly when the root paints no layer, so a
    /// frame without layers tests only that.
    root_layers: Vec<paint::RootLayer>,
    popovers: HashMap<NodeId, popover::State>,
    /// Root order, rebuilt on commits; empty windows add no press ancestry work.
    passive_popovers: Vec<NodeId>,
    combobox: Option<combobox::Resolved>,
    combobox_buttons: combobox::Buttons,
    /// Ordered ancestor paths of the focused combobox input, list and popover anchor.
    combobox_path: Vec<NodeId>,
    /// The same IDs as `combobox_path`, for per-change membership tests.
    combobox_members: HashSet<NodeId>,
    /// Rooted sheet layers and the window size their caps were converted for.
    sheets: sheet::Sheets,
    /// Openings awaiting their first drawn frame, in commit/root order.
    pending_show: Vec<NodeId>,
    /// Nodes whose Taffy style must be converted at the next frame, which knows the scale.
    restyle: Vec<Ticket>,
    /// Scale the stored Taffy styles were converted at; `None` before the first frame.
    scale: Option<f32>,
    frame: u64,
    hits: hit::HitIndex,
    paint: paint::Scratch,
    animation: animation::Animations,
    /// Every node with scroll state, clamped after each layout.
    scrollers: HashSet<Slot>,
    splits: HashSet<Slot>,
    split_layouts: HashMap<Slot, split::SplitLayout>,
    split_pins: HashSet<NodeId>,
    split_viewport: Option<split::Viewport>,
    split_passes: usize,
    /// Registered tables and their active cells; empty without tables.
    tables: table::Tables,
    /// Every live node whose props declare `list`, realized or not. Empty means no list
    /// work at all, which keeps list checks off the ordinary paths.
    lists: HashSet<NodeId>,
    /// Row order and visibility of each list in `lists` whose index has been built,
    /// kept current for every commit, whether or not the list is in a window.
    list_indices: NodeMap<list::RowIndex>,
    /// Logical geometry and mounted binding for fixed windowed lists only.
    windowed_lists: NodeMap<list::Windowed>,
    /// Declared mode, including estimated lists awaiting C7.
    windowed_configs: HashSet<NodeId>,
    /// Main-axis geometry each list was last laid out with: what the user sees, and
    /// so what the next commit that changes the list's rows or geometry anchors to.
    list_presented: HashMap<NodeId, list::Presented>,
    /// Anchors captured by commits since the list's last layout, restored by its next
    /// layout against the final geometry of every such commit. Hidden lists keep theirs.
    list_restores: NodeMap<list::Restore>,
    /// Accepted `scroll_list` requests awaiting their list's next layout, latest per
    /// list. Empty unless a commit asked for one, so layout checks only `is_empty`.
    list_scrolls: HashMap<NodeId, tansy_core::ScrollTarget>,
    /// User scroll positions survive eviction of layout and shaped text.
    dormant_scroll: HashMap<NodeId, Box<ScrollState>>,
    interaction: Interaction,
    tooltip: Option<Box<interaction::Tooltip>>,
    text_selection: Option<Box<selection::TextSelection>>,
    selection_look: SelectionLook,
    /// The file drag from another app over this window, while one is.
    file_drag: Option<drag::FileDrag>,
    /// The reorder press or drag in a list, while one is.
    reorder: Option<Box<drag::ReorderSession>>,
    pointer_selection: Option<Box<list_selection::PointerSelection>>,
    outline_rows: Option<Box<outline::OutlineRows>>,
    /// The executor clock tooltips and the caret blink read; tests advance it.
    tooltip_clock: Option<gpui::BackgroundExecutor>,
    /// The focused editable input's caret blink, written once per frame.
    blink: input_caret::Blink,
    counters: Counters,
    focus: focus::Focus,
    /// The input a primary press placed the caret in, while that press is held.
    input_drag: Option<NodeId>,
    multiline_inputs: std::collections::HashSet<NodeId>,
    /// The slider a primary press is dragging, while that press is held.
    slider_drag: Option<slider::Drag>,
    stepper_hold: Option<stepper::Hold>,
    stepper_generation: stepper::Generation,
    stepper_diagnostics: Vec<crate::RenderDiagnostic>,
    /// Date-mode Stepper fields: the parsed locale and per-leaf shaping.
    date_fields: date_field::DateFields,
    // Decoded pixels outlive culling of derived layout nodes and are never decoded twice
    // merely because visibility changes. Source replacement and destruction release them.
    ready_images: HashMap<NodeId, image::ReadyImage>,
    // Nodes whose props declare a non-empty `inactive_style` (v53), kept at commit from
    // the shared change bit: the only nodes an activation change restyles, so a window
    // that declares none does no per-node work when it gains or loses key status.
    inactive_styled: NodeSet,
    // Lists in estimated mode; empty means no measurement bookkeeping runs at all.
    estimated_lists: NodeSet,
    // Images whose natural size changed since the last layout; their owning estimated
    // rows become stale there. Filled only while some list is estimated.
    resized_images: HashSet<NodeId>,
    // Paint-time rehover shares the preceding prepaint's measurement identity.
    measurement_frame: u64,
    measurement_retry: Option<u64>,
    measurement_pending: bool,
    row_work: list::RowWorkBudget,
    row_phase: u8,
    placements: list::PlacementMemo,
    continuation_frame: Option<u64>,
    #[cfg(any(test, feature = "test-support"))]
    measurement_work: list::MeasurementCounters,
}

/// What selection fills read each frame.
#[derive(Clone, Copy)]
struct SelectionLook {
    /// The system selection colours, replaced only outside render, layout and paint.
    colors: crate::selection_colors::SelectionColors,
    /// Whether the surface holds GPUI focus, recorded at render; selections show their
    /// active colour only while it does.
    surface_focused: bool,
}

impl Renderer {
    /// Creates derived state for the registered native root `root`.
    pub(crate) fn new(tree: &Tree, root: NodeId) -> Self {
        let layout = LayoutTree::new();
        let node = layout.root();
        let mut nodes = Nodes::default();
        let root_slot = nodes.insert(NodeState::new(root, Content::Root, node));
        let mut renderer = Self {
            a11y_cache: a11y::Cache::default(),
            a11y_dirty: true,
            nodes,
            layout,
            root: root_slot,
            layers: HashMap::new(),
            topmost_blocking: None,
            painted_blocking: None,
            pointer_consumed: false,
            window_drag: None,
            layer_order: HashMap::new(),
            root_layers: Vec::new(),
            popovers: HashMap::new(),
            passive_popovers: Vec::new(),
            combobox: None,
            combobox_buttons: combobox::Buttons::default(),
            combobox_path: Vec::new(),
            combobox_members: HashSet::new(),
            sheets: sheet::Sheets::default(),
            pending_show: Vec::new(),
            restyle: Vec::new(),
            scale: None,
            frame: 0,
            hits: hit::HitIndex::default(),
            paint: paint::Scratch::default(),
            animation: animation::Animations::default(),
            scrollers: HashSet::new(),
            splits: HashSet::new(),
            split_layouts: HashMap::new(),
            split_pins: HashSet::new(),
            split_viewport: None,
            split_passes: 0,
            tables: table::Tables::default(),
            lists: HashSet::new(),
            windowed_lists: NodeMap::default(),
            windowed_configs: HashSet::new(),
            list_indices: NodeMap::default(),
            list_presented: HashMap::new(),
            list_restores: NodeMap::default(),
            list_scrolls: HashMap::new(),
            dormant_scroll: HashMap::new(),
            interaction: Interaction::default(),
            tooltip: None,
            text_selection: None,
            selection_look: SelectionLook {
                colors: crate::selection_colors::SelectionColors::FALLBACK,
                surface_focused: true,
            },
            file_drag: None,
            reorder: None,
            pointer_selection: None,
            outline_rows: None,
            tooltip_clock: None,
            blink: input_caret::Blink::default(),
            counters: Counters::default(),
            focus: focus::Focus::default(),
            input_drag: None,
            multiline_inputs: std::collections::HashSet::new(),
            slider_drag: None,
            stepper_hold: None,
            stepper_generation: stepper::Generation::default(),
            stepper_diagnostics: Vec::new(),
            date_fields: date_field::DateFields::default(),
            ready_images: HashMap::new(),
            inactive_styled: NodeSet::default(),
            estimated_lists: NodeSet::default(),
            resized_images: HashSet::new(),
            measurement_frame: 0,
            measurement_retry: None,
            measurement_pending: false,
            row_work: list::RowWorkBudget::default(),
            row_phase: 0,
            placements: list::PlacementMemo::default(),
            continuation_frame: None,
            #[cfg(any(test, feature = "test-support"))]
            measurement_work: list::MeasurementCounters::default(),
        };
        debug_assert!(
            tree.get(root)
                .is_some_and(|node| matches!(node.kind(), NodeKind::Root))
        );
        renderer.refresh_layers(tree);
        renderer.initialize_list_indices(tree);
        let mut pending = Pending::default();
        renderer.queue_resync(root_slot, &mut pending);
        renderer.finish(tree, pending, &[]);
        renderer.settle_modal_focus(tree);
        renderer
    }

    /// Replaces the selection colours. True when they changed, so a frame must redraw.
    /// New text inks re-read every paragraph and input from `tree`, so text that
    /// declares no colour repaints in them without a commit: run colours change, glyph
    /// geometry and layout do not.
    pub(crate) fn set_selection_colors(
        &mut self,
        tree: &Tree,
        colors: &crate::selection_colors::SelectionColors,
    ) -> bool {
        let changed = self.selection_look.colors != *colors;
        let inks_changed = self.selection_look.colors.ink != colors.ink;
        self.selection_look.colors = *colors;
        if inks_changed {
            self.refresh_text_inks(tree);
        }
        changed
    }

    /// Re-reads every paragraph and input with the current text inks. Only an
    /// appearance change calls it, so one pass over the live nodes is the whole cost.
    fn refresh_text_inks(&mut self, tree: &Tree) {
        let slots: Vec<Slot> = self.nodes.slots().collect();
        for slot in slots {
            let state = self.nodes.get(slot);
            match state.content {
                Content::Paragraph(_) => {
                    self.rebuild_paragraph(tree, slot);
                }
                Content::Input(_) => {
                    let node = live(tree, state.id);
                    self.refresh_input(slot, node);
                }
                Content::Root | Content::View | Content::Image(_) => {}
            }
        }
    }

    /// Records whether the surface holds GPUI focus, for the frames that follow.
    pub(crate) fn set_surface_focused(&mut self, focused: bool) {
        self.selection_look.surface_focused = focused;
    }

    /// The input whose selection shows the active colour: the focus target, while the
    /// window is active and the surface holds GPUI focus. Its caret does not depend on
    /// GPUI focus.
    fn emphasized_input(&self) -> Option<NodeId> {
        self.focus
            .target
            .filter(|_| !self.focus.inactive && self.selection_look.surface_focused)
    }

    /// The colour behind selectable Text's selection: active only while it is the
    /// surface's key responder, which a retained focus target takes from it.
    fn text_selection_color(&self) -> Hsla {
        let look = self.selection_look;
        if !self.focus.inactive && look.surface_focused && self.focus.target.is_none() {
            look.colors.active
        } else {
            look.colors.inactive
        }
    }

    /// Root-only declarations bound this scan to root children once per relevant commit.
    fn refresh_layers(&mut self, tree: &Tree) {
        let previous_modal = self.topmost_blocking;
        let previous = std::mem::take(&mut self.layers);
        let previous_popovers = std::mem::take(&mut self.popovers);
        self.topmost_blocking = None;
        self.layer_order.clear();
        self.passive_popovers.clear();
        self.sheets.clear();
        for (order, child) in live(tree, self.nodes.get(self.root).id)
            .children()
            .enumerate()
        {
            if props(child).is_some_and(|props| {
                matches!(props.layer.as_deref(), Some(tansy_core::Layer::Popover(_)))
            }) {
                self.layer_order.insert(child.id(), order);
            }
        }
        for child in live(tree, self.nodes.get(self.root).id).children() {
            let Some(props) = props(child) else {
                unreachable!("core root children are styled elements");
            };
            if let Some(tansy_core::Layer::Popover(declaration)) = props.layer.as_deref() {
                let valid = popover::valid_anchor(
                    tree,
                    self.nodes.get(self.root).id,
                    child.id(),
                    declaration.anchor,
                    |layer| self.anchor_layer_valid(child.id(), layer),
                );
                if !valid
                    && previous_popovers
                        .get(&child.id())
                        .is_none_or(|state| state.valid && !state.dismissed)
                {
                    self.focus.post(tansy_core::Event {
                        node: child.id(),
                        kind: tansy_core::EventKind::RequestClose,
                    });
                }
                let state =
                    popover::State::new(*declaration, valid, previous_popovers.get(&child.id()));
                let drawn = valid && !props.hidden && !state.dismissed;
                self.popovers.insert(child.id(), state);
                self.layers.insert(child.id(), true);
                if declaration.navigation == tansy_core::PopoverNavigation::None {
                    self.passive_popovers.push(child.id());
                } else if drawn {
                    self.topmost_blocking = Some(child.id());
                }
                continue;
            }
            let (open, dismissed) = match props.layer.as_deref() {
                Some(tansy_core::Layer::Modal(modal)) => {
                    (modal.open, self.animation.refresh_modal(child.id(), *modal))
                }
                Some(tansy_core::Layer::Sheet(sheet)) => {
                    self.sheets.insert(child.id());
                    (
                        sheet.open,
                        self.animation.refresh_sheet(child.id(), sheet.open),
                    )
                }
                _ => continue,
            };
            self.layers.insert(child.id(), open);
            if open && !props.hidden {
                self.topmost_blocking = Some(child.id());
            }
            if open
                && (previous.get(&child.id()) != Some(&true)
                    || previous_popovers.contains_key(&child.id()))
            {
                self.pending_show.push(child.id());
            }
            if dismissed {
                self.focus.post(tansy_core::Event {
                    node: child.id(),
                    kind: tansy_core::EventKind::Dismiss,
                });
            }
        }
        if self.popovers.is_empty() {
            self.animation.retain_modals(&self.layers);
        } else {
            // A declaration can change variants without changing node identity.
            let modals = self
                .layers
                .iter()
                .filter(|(id, _)| !self.popovers.contains_key(id))
                .map(|(id, open)| (*id, *open))
                .collect();
            self.animation.retain_modals(&modals);
        }
        self.a11y_dirty |= previous_modal != self.topmost_blocking;
        self.prepare_modal_focus(tree, previous_modal);
        self.pending_show
            .retain(|id| self.layers.get(id) == Some(&true) && !self.popovers.contains_key(id));
    }

    /// Takes the consumed-down marker so its matching release cannot activate.
    pub(crate) fn take_consumed_pointer(&mut self) -> bool {
        std::mem::take(&mut self.pointer_consumed)
    }

    /// Rejects release activation outside the currently committed blocking layer.
    pub(crate) fn in_pointer_scope(&self, tree: &Tree, id: NodeId) -> bool {
        if self.in_focus_scope(tree, id) {
            return true;
        }
        let Some(node) = tree.get(id).filter(|_| self.passive_ancestor(id)) else {
            return false;
        };
        // A later passive layer is pointer-accessible above a blocking scope. A
        // newly opened scope above it must still reject a stale release below.
        live(tree, self.nodes.get(self.root).id)
            .children()
            .rev()
            .take_while(|child| Some(child.id()) != self.topmost_blocking)
            .any(|child| {
                self.popovers
                    .get(&child.id())
                    .is_some_and(|state| state.passive() && state.valid && !state.dismissed)
                    && focus::descendant_of(node, child.id())
            })
    }

    /// Consumes unpainted blocking scopes and popover padding/outside presses before focus.
    #[cfg(test)]
    pub(crate) fn consume_popover_press(&mut self, position: gpui::Point<gpui::Pixels>) -> bool {
        self.consume_layer_press(position).is_some()
    }

    /// `consume_popover_press`, telling a light dismiss, after which the same press may
    /// still claim a window move, from a press absorbed whole.
    pub(crate) fn consume_layer_press(
        &mut self,
        position: gpui::Point<gpui::Pixels>,
    ) -> Option<LayerPress> {
        self.passive_outside_press(position);
        if self.topmost_blocking.is_some() && self.topmost_blocking != self.painted_blocking {
            self.pointer_consumed = true;
            return Some(LayerPress::Absorbed);
        }
        if self.popovers.is_empty() {
            return None;
        }
        match self.hits.popover_press(position) {
            Some(hit::PopoverPress::Dismiss(node)) if self.topmost_blocking == Some(node) => {
                self.focus.post(tansy_core::Event {
                    node,
                    kind: tansy_core::EventKind::RequestClose,
                });
                Some(LayerPress::Dismissed)
            }
            Some(hit::PopoverPress::Box) => Some(LayerPress::Absorbed),
            _ => None,
        }
    }

    /// Captures the executor clock and motion preference before applying layer changes.
    pub(crate) fn prepare_modal_commit(&mut self, cx: &gpui::App) {
        self.focus.executor = Some(cx.background_executor().clone());
        self.animation.prepare_modal_commit(cx);
    }

    /// Whether a sheet is presented over the window: some rooted sheet layer that is not
    /// declared hidden is open, or is closed but still in its exit fade (not yet
    /// dismissed). `AppKit` disables a window's close while a sheet is attached, whatever
    /// is above the sheet, until the sheet has ended; Tansy's sheet ends at `dismiss`.
    /// So a popover or modal opened inside a sheet keeps this `true`, and a modal or
    /// popover alone never makes it `true`. A GPUI-side read of committed layer state
    /// and the motion clock's deadlines, with no JS: O(root layers).
    pub(crate) fn sheet_presented(&self, tree: &Tree) -> bool {
        !self.sheets.is_empty()
            && self.layers.iter().any(|(&id, &open)| {
                self.sheets.contains(id)
                    && (open || self.animation.closing(id))
                    && props(live(tree, id)).is_some_and(|props| !props.hidden)
            })
    }

    /// When an overlay scroll indicator's hold ends and its fade must start, if any
    /// indicator is held without a frame driving it.
    pub(crate) fn indicator_deadline(&self) -> Option<std::time::Instant> {
        self.animation.indicator_deadline()
    }

    /// Follows the system scroller style: `true` (overlay) hides scroll indicators at
    /// rest, `false` (legacy) always shows them. Returns whether it changed.
    pub(crate) fn set_overlay_scrollers(&mut self, overlay: bool) -> bool {
        self.animation.set_overlay_scrollers(overlay)
    }

    /// Returns the earliest current closing deadline, if any.
    pub(crate) fn modal_deadline(&self) -> Option<std::time::Instant> {
        self.animation.modal_deadline()
    }

    /// Posts each due dismiss once, without requiring layout or paint.
    pub(crate) fn expire_modals(&mut self, cx: &gpui::App) {
        if self.animation.modal_deadline().is_none() {
            return;
        }
        for node in self
            .animation
            .expire_modals(cx.background_executor().now(), cx.reduce_motion())
        {
            self.focus.post(tansy_core::Event {
                node,
                kind: tansy_core::EventKind::Dismiss,
            });
        }
    }

    fn prepare_layers(&mut self, tree: &Tree, changes: &ChangeSet, pending: &mut Pending) {
        let root_id = self.nodes.get(self.root).id;
        if changes.live.iter().any(|change| {
            (change.id == root_id && change.children)
                || ((change.layer() || change.hidden || change.parent)
                    && (live(tree, change.id)
                        .parent()
                        .is_some_and(|parent| parent.id() == root_id)
                        || self.layers.contains_key(&change.id)))
        }) {
            self.refresh_layers(tree);
            self.queue_resync(self.root, pending);
        } else if !self.popovers.is_empty()
            && (!changes.destroyed.is_empty()
                || changes
                    .live
                    .iter()
                    .any(|change| change.hidden || change.parent))
        {
            self.validate_popovers(tree);
        }
    }

    /// Retires destroyed nodes' resources, then brings the inactive-overlay index and
    /// the indicator animations in step with the live changes.
    fn track_resources(
        &mut self,
        live_changes: &[(&tansy_core::NodeChange, NodeRef<'_>)],
        destroyed: &[NodeId],
    ) {
        self.retire_resources(destroyed);
        self.index_inactive_styles(live_changes);
        self.refresh_animations(live_changes);
    }

    fn retire_resources(&mut self, destroyed: &[NodeId]) {
        for id in destroyed {
            self.focus.returns.remove(id);
            self.animation.remove(*id);
            self.ready_images.remove(id);
            self.resized_images.remove(id);
            self.dormant_scroll.remove(id);
        }
        if !self.inactive_styled.is_empty() {
            for id in destroyed {
                self.inactive_styled.remove(id);
            }
        }
        if !self.date_fields.is_empty() {
            for id in destroyed {
                self.date_fields.remove(*id);
            }
        }
    }

    /// Keeps `inactive_styled` equal to the live nodes that declare `inactive_style`.
    /// Core reports the shared bit for every change of the overlay and for each created
    /// node that declares one, so only those nodes' props are read.
    fn index_inactive_styles(&mut self, changes: &[(&tansy_core::NodeChange, NodeRef<'_>)]) {
        for &(change, node) in changes {
            if !change.inactive_style() {
                continue;
            }
            if props(node).is_some_and(|props| !props.inactive_style.is_empty()) {
                self.inactive_styled.insert(change.id);
            } else {
                self.inactive_styled.remove(&change.id);
            }
        }
    }

    /// Restyles every node that declares `inactive_style` after the window gained or
    /// lost key status: O(declaring nodes), and nothing at all for a window with none.
    fn restyle_inactive(
        &mut self,
        tree: &Tree,
        pending: &mut Pending,
        effect: &mut interaction::Effect,
    ) {
        let declared = std::mem::take(&mut self.inactive_styled);
        for &id in &declared {
            self.restyle_state(tree, id, overlay::State::Inactive, pending, effect);
        }
        self.inactive_styled = declared;
    }

    /// The nodes that declare `inactive_style`, for tests of the index.
    #[cfg(test)]
    pub(crate) fn inactive_styled(&self) -> usize {
        self.inactive_styled.len()
    }

    fn refresh_animations(&mut self, changes: &[(&tansy_core::NodeChange, NodeRef<'_>)]) {
        for &(change, node) in changes {
            if change.created || change.indicator {
                self.animation.refresh(node);
            }
        }
    }

    /// Brings derived state in step with one successful commit of `tree`.
    pub(crate) fn apply(&mut self, tree: &Tree, changes: &ChangeSet) {
        let previous_popup = self.combobox_shown();
        let event_boundary = self.focus.event_boundary();
        self.a11y_dirty |= !changes.live.is_empty() || !changes.destroyed.is_empty();
        let mut pending = Pending::default();
        // List discovery needs these core lookups; reuse them in both ordinary commit
        // passes instead of paying an extra identity lookup for every mounted node.
        let live_changes: Vec<_> = changes
            .live
            .iter()
            .map(|change| (change, live(tree, change.id)))
            .collect();
        self.refresh_selectable_lists(tree, changes);
        self.refresh_outline_rows(tree, changes);
        self.prepare_layers(tree, changes, &mut pending);
        self.track_resources(&live_changes, &changes.destroyed);
        self.prepare_lists(tree, changes, &live_changes, &mut pending);
        self.invalidate_measurements(&live_changes);
        // Created nodes and changed parents can gain or lose derived state. Allocate
        // first, so child lists re-read below find every child they name.
        self.derive(&live_changes, &mut pending);
        self.refresh_fresh(tree, &mut pending);
        for &(change, node) in &live_changes {
            if change.accessibility && !change.created {
                self.refresh_disabled(node);
            }
            // Fresh paragraphs read the final core subtree in `finish`; existing
            // parents' child changes cover newly created inline content too.
            if change.created || accessibility_only(change) {
                continue;
            }
            let owned = self.nodes.slot(change.id).filter(|&slot| {
                let marks = self.nodes.get(slot).marks;
                !marks.fresh && !marks.retire
            });
            let Some(slot) = owned else {
                // Inline text, or a node whose derived state was created or dropped
                // above: the paragraph that now contains it, if any, is re-read.
                self.queue_owner(node, &mut pending);
                continue;
            };
            // An overlay change is a style change while that overlay applies. Only an
            // overlay change needs the activity lookup.
            let overlays = overlays_changed(change);
            let activity = if overlays {
                self.activity(
                    change.id,
                    props(node).unwrap_or_else(|| unreachable!("styled node has props")),
                )
            } else {
                Activity::IDLE
            };
            let restyled = change.style || applied_overlay_changed(change, activity);
            self.restyle_changed_arrows(change.slider, slot, node);
            if restyled
                || overlays
                || change.focusable
                || change.press
                || change.tooltip
                || change.hidden
                || change.layer()
                || change.split()
                || change.scroll
                || change.list
                // An input's placeholder is part of its look.
                || change.input
                || change.image
                || change.indicator
            {
                self.refresh_props(
                    slot,
                    node,
                    restyled || change.scroll || change.list || change.layer() || change.split(),
                    &mut pending,
                );
            }
            if restyled || change.parent || change.layer() {
                self.queue_growth(slot, &mut pending);
            }
            let paragraph = matches!(self.nodes.get(slot).content, Content::Paragraph(_));
            // `paragraph::paragraph` omits a hidden root, so visibility is content too,
            // and overlays decide its hover targets.
            if paragraph
                && (restyled || overlays || change.focusable || change.press || change.hidden)
            {
                self.queue_paragraph(slot, &mut pending);
            }
            if change.children || change.list {
                if paragraph {
                    self.queue_paragraph(slot, &mut pending);
                } else {
                    self.queue_resync(slot, &mut pending);
                }
            }
            if change.parent && node.parent().is_none() {
                self.nodes.get_mut(slot).parent = None;
            }
        }
        self.update_list_visibility(tree, changes);
        if !self.splits.is_empty() || !self.split_layouts.is_empty() {
            self.commit_splits(tree, changes, &mut pending);
        }
        if !self.tables.is_empty() {
            self.commit_tables(tree, changes);
        }
        self.finish(tree, pending, &changes.destroyed);
        self.commit_interaction(tree, changes);
        self.settle_modal_focus(tree);
        self.validate_focus(tree, changes);
        self.refresh_combobox(tree, changes);
        if let Some(popup) = previous_popup {
            self.focus.order_combobox_blur(event_boundary, popup);
        }
    }

    /// Reads the props of every node this commit gave derived state and queues its
    /// growth and its paragraph or child list.
    fn refresh_fresh(&mut self, tree: &Tree, pending: &mut Pending) {
        let fresh = std::mem::take(&mut pending.fresh);
        for &slot in &fresh {
            let node = live(tree, self.nodes.get(slot).id);
            self.refresh_props(slot, node, true, pending);
            self.queue_growth(slot, pending);
            match self.nodes.get(slot).content {
                Content::Paragraph(_) => self.queue_paragraph(slot, pending),
                Content::Root | Content::View | Content::Image(_) => {
                    self.queue_resync(slot, pending);
                }
                // A leaf: its look was read by `refresh_props` and it has no children.
                Content::Input(_) => {}
            }
        }
        pending.fresh = fresh;
    }

    /// Creates and retires derived state for this commit's live nodes, after sizing
    /// storage once for everything it creates.
    fn derive(
        &mut self,
        live_changes: &[(&tansy_core::NodeChange, NodeRef<'_>)],
        pending: &mut Pending,
    ) {
        let derivations = self.derivations(live_changes);
        self.reserve_created(&derivations);
        for (&(_, node), derivation) in live_changes.iter().zip(derivations) {
            match derivation {
                Derivation::Create(role) => {
                    let slot = self.create(node, role);
                    pending.fresh.push(slot);
                }
                Derivation::Retire(slot) => {
                    self.nodes.get_mut(slot).marks.retire = true;
                    pending.retire.push(slot);
                }
                Derivation::Keep => {}
            }
        }
    }

    /// Decides every live node's derived-state change before any is made. Creating one
    /// node never changes another's slot or active role (list rows gain state only
    /// through list realisation), so this matches deciding each just before making it,
    /// and storage can be sized for exactly the nodes that get state: never for
    /// unrealised list rows.
    fn derivations(
        &self,
        live_changes: &[(&tansy_core::NodeChange, NodeRef<'_>)],
    ) -> Vec<Derivation> {
        live_changes
            .iter()
            .map(
                |&(change, node)| match (self.nodes.slot(change.id), self.active_role(node)) {
                    (None, Some(role)) => Derivation::Create(role),
                    (Some(slot), None) => Derivation::Retire(slot),
                    (Some(_), Some(_)) | (None, None) => Derivation::Keep,
                },
            )
            .collect()
    }

    /// Sizes the node arena, and a layout tree that holds only the root (a window's
    /// first mount, its largest commit), for the nodes this commit creates.
    fn reserve_created(&mut self, derivations: &[Derivation]) {
        let mut states = 0_usize;
        let mut layout_nodes = 0_usize;
        for derivation in derivations {
            if let &Derivation::Create(role) = derivation {
                states += 1;
                layout_nodes += role.layout_nodes();
            }
        }
        self.nodes.reserve(states);
        self.nodes.get_mut(self.root).layout = self.layout.reserve(layout_nodes);
    }

    fn finish(&mut self, tree: &Tree, mut pending: Pending, destroyed: &[NodeId]) {
        let mut retired = std::mem::take(&mut pending.retire);
        // Spans and raw strings own no derived state.
        retired.extend(destroyed.iter().filter_map(|&id| self.nodes.slot(id)));
        // Detach before attaching anything: a child can move out of a parent that is
        // destroyed in the same commit, and destroyed parents are never re-read.
        for &slot in pending.resync.iter().chain(&retired) {
            let layout = self.nodes.get(slot).layout;
            self.layout.set_children(layout, &[]);
        }
        self.attach_children(tree, &mut pending);
        let retiring: HashSet<_> = retired.iter().copied().collect();
        let mut list_parents = HashSet::new();
        for &slot in &retired {
            if let Some(parent) = self.nodes.get(slot).parent
                && self.nodes.occupied(parent)
                && self.is_list(parent)
            {
                list_parents.insert(parent);
            }
        }
        for parent in list_parents {
            self.nodes
                .get_mut(parent)
                .children
                .retain(|child| !retiring.contains(child));
        }
        for slot in retired {
            self.retire(slot);
        }
        for slot in pending.fresh {
            self.nodes.get_mut(slot).marks.fresh = false;
        }
        self.propagate_growth(tree, &pending.growth);
        for &slot in &pending.paragraphs {
            self.rebuild_paragraph(tree, slot);
        }
    }

    fn create(&mut self, node: NodeRef<'_>, role: Role) -> Slot {
        self.animation.refresh(node);
        let container = self.layout.container();
        let slot = match role {
            Role::View => self
                .nodes
                .insert(NodeState::new(node.id(), Content::View, container)),
            Role::Paragraph => {
                let leaf = self.layout.text_leaf();
                self.layout.set_children(container, &[leaf]);
                let paragraph = Content::Paragraph(Box::new(ParagraphState::new(leaf)));
                let slot = self
                    .nodes
                    .insert(NodeState::new(node.id(), paragraph, container));
                self.layout.bind(leaf, slot);
                slot
            }
            Role::Input => {
                self.sync_combobox_button(node);
                let input = Content::Input(Box::new(input::InputState::new()));
                let slot = self
                    .nodes
                    .insert(NodeState::new(node.id(), input, container));
                // The input's own box is its measured leaf: it has no children.
                self.layout.bind(container, slot);
                slot
            }
            Role::Root => unreachable!("native roots are registered, never created by commits"),
        };
        if let NodeKind::Element(Kind::Image(props)) = node.kind() {
            self.nodes.get_mut(slot).content =
                Content::Image(Box::new(image::ImageState::new(props)));
            // An Image's own box is its measured leaf, like an input's.
            self.layout.bind_image(container);
        }
        self.nodes.get_mut(slot).marks.fresh = true;
        self.nodes.get_mut(slot).hidden = props(node).is_some_and(|props| props.hidden);
        self.queue_restyle(slot);
        slot
    }

    /// The hover and press state that selects `props`' overlays for node `id`; idle,
    /// with no lookup, for a node that declares none.
    fn activity(&self, id: NodeId, props: &Props) -> Activity {
        if overlay::has_overlays(props) {
            let mut activity = self.interaction.activity(id);
            activity.inactive = self.focus.inactive;
            activity.focused = self.focus.shows_ring_on(id);
            activity.drop_target = self.drop_target() == Some(id);
            activity
        } else {
            Activity::IDLE
        }
    }

    /// Re-reads the disabled interest of `node` after a commit changed its
    /// accessibility declaration, which skips `refresh_props` unless something else
    /// changed too. One slot lookup per such change. Inline text has no derived state
    /// and is never recorded in the hit index, so it has nothing to refresh.
    fn refresh_disabled(&mut self, node: NodeRef<'_>) {
        let Some(slot) = self.nodes.slot(node.id()) else {
            return;
        };
        let Some(props) = props(node) else {
            unreachable!("only nodes with props carry an accessibility declaration");
        };
        let state = self.nodes.get_mut(slot);
        state.interest = state.interest.with_disabled_from(props);
    }

    /// Copies paint style and clipping of the effective style, press interest,
    /// visibility and scroll axes. A visibility change re-reads the parent's child list;
    /// a style or scroll change queues layout-style conversion. Scroll state is created
    /// with the first scroll axis, keeps its offset while axes change, and is dropped
    /// when scroll is reset.
    fn refresh_props(
        &mut self,
        slot: Slot,
        node: NodeRef<'_>,
        restyle: bool,
        pending: &mut Pending,
    ) {
        let Some(props) = props(node) else {
            unreachable!("only views and paragraphs are refreshed");
        };
        if props.list.is_some() {
            self.lists.insert(node.id());
        }
        if props.split.is_some() {
            self.splits.insert(slot);
        } else if !self.splits.is_empty() {
            self.splits.remove(&slot);
        }
        if props.table.is_some() {
            self.register_table(slot);
        } else if !self.tables.is_empty() {
            self.unregister_table(slot);
        }
        self.refresh_style(slot, node);
        let preserved_scroll = self.dormant_scroll.remove(&node.id());
        let state = self.nodes.get_mut(slot);
        if state.scroll.is_none() {
            state.scroll = preserved_scroll;
        }
        if state.scroll.is_some() {
            self.scrollers.insert(slot);
        }
        state.interest =
            if matches!(node.kind(), NodeKind::Element(Kind::Stepper(_))) && !props.focusable {
                // Hit eligibility is independent of Tab eligibility. The slider flag also
                // dispatches slider paint, so use the common hover interest for this leaf.
                let hit_props = Props {
                    focusable: true,
                    ..props.clone()
                };
                nodes::Interest::new(&hit_props, false)
            } else {
                nodes::Interest::new(
                    props,
                    matches!(node.kind(), NodeKind::Element(Kind::Slider(_))),
                )
            };
        if matches!(node.kind(), NodeKind::Element(Kind::Stepper(_))) {
            state.interest = state.interest.with_stepper();
        }
        let hidden = concealed(node);
        let hidden_changed = state.hidden != hidden;
        state.hidden = hidden;
        // Core keeps `scroll` at none on Text.
        debug_assert!(
            matches!(state.content, Content::View | Content::Image(_))
                || props.scroll == Scroll::None
        );
        let axes = node_scroll_axes(node, props);
        match (
            state.scroll.as_mut(),
            ScrollState::new(axes, props.list.is_some()),
        ) {
            (Some(existing), Some(_)) => {
                existing.configure(axes, props.list.is_some());
            }
            (None, Some(fresh)) => {
                state.scroll = Some(Box::new(fresh));
                self.scrollers.insert(slot);
            }
            (Some(_), None) => {
                state.scroll = None;
                self.scrollers.remove(&slot);
            }
            (None, None) => {}
        }
        if hidden_changed
            && !hidden
            && node
                .parent()
                .and_then(crate::retained::props)
                .is_some_and(|props| props.split.is_some())
        {
            self.split_pins.insert(node.id());
        }
        if restyle {
            self.queue_restyle(slot);
        }
        if hidden_changed && let Some(parent) = node.parent() {
            let Some(parent) = self.nodes.slot(parent.id()) else {
                unreachable!("the parent of a View or paragraph owns derived state");
            };
            if !self.is_list(parent) {
                self.queue_resync(parent, pending);
            }
        }
    }

    /// Copies the paint style and clipping of `node`'s effective style. Clipping feeds
    /// layout too, so a change of it must also queue a restyle (overflow is a layout
    /// field of every overlay that can change it). A change of an animatable paint field
    /// transitions with the effective style's timing (see `transition`).
    fn refresh_style(&mut self, slot: Slot, node: NodeRef<'_>) {
        let Some(props) = props(node) else {
            unreachable!("only views and paragraphs have paint style");
        };
        let style = overlay::effective(props, self.activity(node.id(), props));
        self.animation.set_color(
            node.id(),
            style
                .color
                .unwrap_or(tansy_core::ActivityIndicatorProps::DEFAULT_COLOR),
        );
        let state = self.nodes.get_mut(slot);
        let previous = state.decoration;
        state.decoration = decoration(&style);
        let next = state.decoration;
        if let NodeKind::Element(Kind::Image(props)) = node.kind() {
            let image = state
                .image_mut()
                .unwrap_or_else(|| unreachable!("Image nodes own image state"));
            // A replaced source's bitmap and natural size are already gone: the surface
            // calls `reset_image`, which restyles the leaf, before applying the commit.
            image.refresh(props);
            if let Some(ready) = self.ready_images.get(&node.id()) {
                image.ready = Some(ready.clone());
            }
        }
        // Overflow on a paragraph has no effect.
        state.clips = matches!(state.content, Content::View | Content::Image(_))
            && view_clips(&style, scroll_axes(props));
        if matches!(state.content, Content::Input(_)) {
            self.refresh_input(slot, node);
        }
        self.transition(slot, node, &previous, &next, &style);
    }

    /// Starts, retargets or cancels `id`'s paint transitions after its decoration went
    /// from `previous` to `next` under effective style `style`, whose timing applies (the
    /// after-change style, as in CSS). A zero duration snaps everything in flight. Only
    /// a node on screen in the previous drawn frame transitions; one created, revealed,
    /// realized, re-attached or culled since shows `next` at once, as CSS never
    /// transitions out of `display: none`.
    fn transition(
        &mut self,
        slot: Slot,
        node: NodeRef<'_>,
        previous: &Decoration,
        next: &Decoration,
        style: &Style,
    ) {
        let id = node.id();
        let Some(timing) = animation::Timing::of(style) else {
            if self.animation.cancel(id) {
                self.queue_restyle(slot);
            }
            return;
        };
        // refresh_props and restyle_state call refresh_style before layout processes
        // queued conversions in convert_styles. Taffy still holds the
        // before-change margin, even when this commit first adds transition timing.
        let scale = self.scale.unwrap_or(1.0);
        let previous_margin = self
            .animation
            .margin_target(id)
            .unwrap_or_else(|| self.layout.point_margin(self.nodes.get(slot).layout, scale));
        let target_margin = style.margin.map_or([0.0; 4], |edges| {
            <[tansy_core::Finite; 4]>::from(edges).map(|edge| crate::style::number(edge.get()))
        });
        // Taffy stores rounded device pixels; compare in that same space to avoid
        // treating an unchanged fractional margin as a new target on a paint restyle.
        let device_edges =
            |edges: [f32; 4]| edges.map(|edge| layout::device(edge, scale).to_bits());
        let margin_changed = device_edges(previous_margin) != device_edges(target_margin);
        if animation::same_paint(previous, next) && !margin_changed {
            return;
        }
        if self.shown_last_frame(slot) {
            self.animation.start(id, previous, next, timing);
            // Core ancestry already reflects list configuration changes in this commit.
            let measured_row =
                std::iter::successors(node.parent(), |node| node.parent()).any(|ancestor| {
                    props(ancestor).is_some_and(|props| {
                        props.list.as_ref().is_some_and(|list| {
                            matches!(list.extent, tansy_core::ListExtent::Estimated(_))
                        })
                    })
                });
            if margin_changed && !measured_row {
                self.animation
                    .start_margin(id, previous_margin, target_margin, timing);
                self.queue_restyle(slot);
            }
        } else if self.animation.cancel(id) {
            self.queue_restyle(slot);
        }
    }

    /// Whether the previous drawn frame painted `slot`. Between frames that is the
    /// latest frame; while a frame records (rehover), its stamps already name the
    /// frame being drawn, so the node must also have been painted in the one before.
    fn shown_last_frame(&self, slot: Slot) -> bool {
        self.nodes.get(slot).painted.is_some_and(|painted| {
            painted.frame == self.frame && (painted.shown_before || !self.animation.recorded())
        })
    }

    fn queue_owner(&mut self, node: NodeRef<'_>, pending: &mut Pending) {
        // A chain that ends in a detached Text has no laid-out paragraph yet; it is built
        // in full when that Text is attached under a View or the root.
        if let Some(paragraph) = owning_paragraph(node) {
            let Some(slot) = self.nodes.slot(paragraph.id()) else {
                debug_assert!(self.active_role(paragraph).is_none());
                return;
            };
            self.queue_paragraph(slot, pending);
        }
    }

    fn queue_restyle(&mut self, slot: Slot) {
        self.a11y_dirty = true;
        let state = self.nodes.get_mut(slot);
        if !state.marks.style {
            state.marks.style = true;
            let ticket = self.nodes.ticket(slot);
            self.restyle.push(ticket);
        }
    }

    fn queue_resync(&mut self, slot: Slot, pending: &mut Pending) {
        let state = self.nodes.get_mut(slot);
        if !state.marks.children {
            state.marks.children = true;
            pending.resync.push(slot);
        }
    }

    fn queue_paragraph(&mut self, slot: Slot, pending: &mut Pending) {
        let state = self.nodes.get_mut(slot);
        if !state.marks.paragraph {
            state.marks.paragraph = true;
            pending.paragraphs.push(slot);
        }
    }

    fn queue_growth(&mut self, slot: Slot, pending: &mut Pending) {
        let state = self.nodes.get_mut(slot);
        if !state.marks.growth {
            state.marks.growth = true;
            pending.growth.push(slot);
        }
    }

    /// Re-reads each changed parent's children once and attaches the visible ones.
    /// Every child was detached first, so Taffy never searches a previous parent's list.
    fn attach_children(&mut self, tree: &Tree, pending: &mut Pending) {
        let mut layout_children = Vec::new();
        let mut cursor = 0;
        while let Some(&parent) = pending.resync.get(cursor) {
            cursor += 1;
            let id = self.nodes.get(parent).id;
            if self.lists.contains(&id) {
                debug_assert!(self.list_indices.contains_key(&id));
                self.nodes.get_mut(parent).marks.children = false;
                continue;
            }
            let state = self.nodes.get_mut(parent);
            state.marks.children = false;
            let mut visible = std::mem::take(&mut state.children);
            visible.clear();
            layout_children.clear();
            for child in live(tree, state.id).children() {
                self.counters.child_reads += 1;
                let slot = self
                    .nodes
                    .slot(child.id())
                    .unwrap_or_else(|| self.queue_realize_row(tree, child.id(), parent, pending));
                let child_state = self.nodes.get_mut(slot);
                child_state.parent = Some(parent);
                // Accessibility keeps the committed hidden bit; exits only extend painting.
                if !child_state.hidden
                    || (self.animation.closing(child.id())
                        && props(child).is_some_and(|props| !props.hidden))
                {
                    visible.push(slot);
                    layout_children.push(child_state.layout);
                }
            }
            if parent == self.root {
                self.order_root_layers(&mut visible);
            }
            let state = self.nodes.get_mut(parent);
            state.children = visible;
            let layout = state.layout;
            self.layout.set_children(layout, &layout_children);
            self.counters.layout_writes += 1;
        }
    }

    /// Moves the root's layers, in child order, behind its ordinary children in the
    /// painted slot list `visible`, and records them with their visit kind in
    /// `root_layers`; Taffy keeps core child order. Every change to the root's children
    /// or to its set or kinds of layers resyncs the root (`prepare_layers`), so this runs
    /// at each such commit, after `refresh_layers`, and a frame only splits the tail off.
    fn order_root_layers(&mut self, visible: &mut Vec<Slot>) {
        self.root_layers.clear();
        if self.layers.is_empty() {
            return;
        }
        let mut layers = std::mem::take(&mut self.root_layers);
        visible.retain(|&slot| {
            self.counters.layer_order_reads += 1;
            let id = self.nodes.get(slot).id;
            if !self.layers.contains_key(&id) {
                return true;
            }
            let placed = self.popovers.contains_key(&id) || self.sheets.contains(id);
            layers.push(paint::RootLayer::new(slot, placed));
            false
        });
        visible.extend(layers.iter().map(|layer| layer.slot()));
        self.root_layers = layers;
    }

    /// Frees derived state whose children, if any, were already detached. A scroll
    /// offset goes with it.
    fn retire(&mut self, slot: Slot) {
        if !self.splits.is_empty() || !self.split_layouts.is_empty() {
            self.splits.remove(&slot);
            self.split_layouts.remove(&slot);
        }
        if !self.tables.is_empty() {
            self.retire_table_state(slot);
        }
        self.scrollers.remove(&slot);
        let state = self.nodes.remove(slot);
        if let Content::Paragraph(paragraph) = &state.content {
            self.layout.remove(paragraph.leaf);
        }
        self.layout.remove(state.layout);
    }

    /// Recomputes percentage growth below each queued node, descending only while the
    /// growth a container hands to its children actually changes.
    fn propagate_growth(&mut self, tree: &Tree, roots: &[Slot]) {
        let mut stack: Vec<Slot> = Vec::new();
        for &root in roots {
            self.nodes.get_mut(root).marks.growth = false;
            stack.push(root);
            while let Some(slot) = stack.pop() {
                self.counters.growth += 1;
                let state = self.nodes.get(slot);
                let incoming = state
                    .parent
                    .map_or(1.0, |parent| self.nodes.get(parent).child_growth);
                let node = live(tree, state.id);
                let outgoing = match (&state.content, props(node)) {
                    (Content::View, Some(props)) if props.layer.is_some() => incoming,
                    (Content::View | Content::Image(_), Some(_))
                        if !self.lists.is_empty()
                            && state.parent.is_some_and(|parent| self.is_list(parent)) =>
                    {
                        incoming
                    }
                    (Content::View | Content::Image(_), Some(props)) => {
                        let style = overlay::effective(props, self.activity(state.id, props));
                        crate::style::bounded_percentages(&style, incoming).1
                    }
                    (Content::View | Content::Image(_), None) => unreachable!("views have props"),
                    // The root passes growth through; text leaves have no laid-out children.
                    (Content::Root | Content::Paragraph(_) | Content::Input(_), _) => incoming,
                };
                let changed_in = state.growth.to_bits() != incoming.to_bits();
                let changed_out = state.child_growth.to_bits() != outgoing.to_bits();
                let container = matches!(
                    state.content,
                    Content::Root | Content::View | Content::Image(_)
                );
                let state = self.nodes.get_mut(slot);
                state.growth = incoming;
                state.child_growth = outgoing;
                if changed_in {
                    self.queue_restyle(slot);
                }
                if changed_out && container {
                    if self.is_list(slot) {
                        // Omitted rows inherit the current growth when realized.
                        stack.extend_from_slice(&self.nodes.get(slot).children);
                    } else {
                        for child in node.children() {
                            self.counters.growth_child_reads += 1;
                            let child = self.nodes.slot(child.id()).unwrap_or_else(|| {
                                unreachable!("ordinary container children own derived state")
                            });
                            stack.push(child);
                        }
                    }
                }
            }
        }
    }

    /// Re-reads one paragraph; returns whether its measured size may have changed.
    fn rebuild_paragraph(&mut self, tree: &Tree, slot: Slot) -> bool {
        self.a11y_dirty = true;
        let ink = self.selection_look.colors.ink.label;
        let Self {
            nodes,
            layout,
            interaction,
            counters,
            ..
        } = self;
        let state = nodes.get_mut(slot);
        state.marks.paragraph = false;
        let node = live(tree, state.id);
        let Some(paragraph) = state.paragraph_mut() else {
            unreachable!("only paragraphs are queued for rebuilds");
        };
        counters.paragraphs += 1;
        let old_content = self
            .text_selection
            .as_ref()
            .filter(|selection| selection.owner == node.id())
            .map(|_| paragraph.content_shared());
        let remeasure = paragraph.rebuild(node, ink, |id| {
            let mut activity = interaction.activity(id);
            activity.inactive = self.focus.inactive;
            activity.focused = self.focus.shows_ring_on(id);
            activity
        }) == Rebuild::Remeasure;
        if old_content.is_some_and(|old| old.as_ref() != paragraph.content()) {
            self.text_selection = None;
        }
        if remeasure && layout.mark_dirty(paragraph.leaf) {
            counters.layout_writes += 1;
        }
        remeasure
    }

    /// Converts queued styles at the frame's scale and lays out the visible tree.
    /// Visits: queued nodes, then Taffy's dirtied paths and their direct children.
    pub(crate) fn layout(&mut self, tree: &mut Tree, bounds: Bounds<Pixels>, window: &Window) {
        // List rows and focus-group cells (v49) both live in the overlay table.
        if !self.interaction.selection_styles.rows.is_empty() {
            self.sync_selection_styles(tree);
        }
        let retry = self.measurement_retry.take();
        self.measurement_frame = retry.unwrap_or(self.frame);
        if retry.is_none() {
            self.row_work.reset();
            self.split_passes = 0;
        }
        self.measurement_pending = false;
        self.date_fields.bind(window.text_system());
        let scale = window.scale_factor();
        if self.scale.map(f32::to_bits) != Some(scale.to_bits()) {
            self.rescale(scale);
        }
        self.a11y_dirty |=
            self.layout.dirty(self.nodes.get(self.root).layout) || self.focus.reveal.is_some();
        for id in self.animation.sample_margins() {
            // Reparenting or a list mode change must also snap motion already in flight.
            if self.in_estimated_list(tree, id) {
                self.animation.cancel_margin(id);
            }
            if let Some(slot) = self.nodes.slot(id) {
                self.queue_restyle(slot);
            }
        }
        if self.splits.is_empty() {
            self.compute_base_layout(tree, bounds, scale, window);
        } else {
            self.layout_splits(tree, bounds, scale, window);
            // A table's header is a split: body cells take its resolved columns
            // before list layout places their rows.
            if !self.tables.is_empty() {
                self.mirror_tables(tree);
            }
        }
        self.invalidate_resized_images(tree);
        self.layout_lists(tree, scale, window);
        if !self.tables.is_empty() && self.tables.take_unresolved() {
            window.request_animation_frame();
        }
        self.clamp_scrollers(scale, window.text_system());
        // Focus overlays can resize the target; reveal its newly laid-out border box.
        if let Some(target) = self.focus.reveal {
            if let Some(slot) = self.nodes.slot(target) {
                self.focus.reveal = None;
                // Set first: the second pass below must already hold this row.
                self.focus.revealed = Some(target);
                let moved = self.reveal(tree, slot);
                if !moved.is_empty() {
                    // Their windows were computed for the old offsets; rows that the reveal
                    // brought into view must be laid out in this frame, not the next.
                    self.layout_list_set(tree, moved, scale, window);
                    self.clamp_scrollers(scale, window.text_system());
                }
            } else if self.focus_unreachable(tree, target) {
                // A capped or zero-sized viewport (including precision collapse) can
                // preserve Tab order without admitting any layout for this target.
                self.focus.reveal = None;
            } else if self.in_estimated_list(tree, target) {
                // Its row could not be made ready within this frame's shared budget; it
                // stays the top-priority candidate of the continuation frame.
                self.measurement_pending = true;
            } else {
                unreachable!("fixed windows realize a reachable, revealable target");
            }
        }
        let moved = self.reveal_input_caret(tree, window.text_system(), scale);
        if !moved.is_empty() {
            self.layout_list_set(tree, moved, scale, window);
            self.clamp_scrollers(scale, window.text_system());
        }
        if self.measurement_pending && self.continuation_frame != Some(self.measurement_frame) {
            self.continuation_frame = Some(self.measurement_frame);
            window.request_animation_frame();
        }
        if !self.measurement_pending {
            // Every window is ready, so nothing can move the revealed row any more.
            self.focus.revealed = None;
            self.release_settled_list_scrolls();
        }
    }

    fn compute_base_layout(
        &mut self,
        tree: &Tree,
        bounds: Bounds<Pixels>,
        scale: f32,
        window: &Window,
    ) {
        self.prepare_popover_layout(bounds, scale);
        self.prepare_sheet_layout(bounds, scale);
        self.convert_styles(tree, scale);
        self.sync_multiline(tree, window);
        let root = self.nodes.get(self.root).layout;
        let Self {
            nodes,
            layout,
            counters,
            ..
        } = self;
        let text = window.text_system();
        layout.compute(
            root,
            f32::from(bounds.size.width) * scale,
            f32::from(bounds.size.height) * scale,
            |TextLeaf(slot), known, available| {
                nodes
                    .get_mut(slot)
                    .measure(known, available, scale, text, counters)
            },
        );
    }

    /// Content or viewport sizes may have changed; keeps every non-list offset
    /// reachable. Lists clamp their own offsets from index arithmetic; a multiline
    /// input's extent comes from its own text model, not from Taffy.
    fn clamp_scrollers(&mut self, scale: f32, text: &gpui::WindowTextSystem) {
        for &slot in &self.scrollers {
            let row_root = self.is_row_root(slot);
            let viewport = matches!(self.nodes.get(slot).content, Content::Input(_))
                .then(|| self.input_viewport(slot, row_root, scale));
            let state = self.nodes.get_mut(slot);
            if self.list_indices.contains_key(&state.id) {
                continue;
            }
            let extent =
                if let (Content::Input(input), Some(viewport)) = (&mut state.content, viewport) {
                    Axes {
                        x: 0.0,
                        y: input.scroll_extent(viewport.height, text, scale),
                    }
                } else {
                    let extent = self.layout.scroll_extent(state.layout, row_root);
                    Axes {
                        x: extent.width / scale,
                        y: extent.height / scale,
                    }
                };
            let Some(scroll) = state.scroll.as_mut() else {
                unreachable!("registered scrollers hold scroll state");
            };
            scroll.clamp(extent);
        }
    }

    /// The content box (border box minus border and padding) of laid-out node `slot`,
    /// in logical points relative to its border box.
    fn input_viewport(&self, slot: Slot, row_root: bool, scale: f32) -> focus::RevealRect {
        let node = self.nodes.get(slot).layout;
        let placement = self.layout.placed(node, row_root);
        let border = self.layout.border(node);
        let padding = self.layout.padding(node);
        let logical = |device: f32| f64::from(device.max(0.0)) / f64::from(scale);
        focus::RevealRect {
            left: logical(border.left + padding.left),
            top: logical(border.top + padding.top),
            width: logical(
                placement.width - border.left - border.right - padding.left - padding.right,
            ),
            height: logical(
                placement.height - border.top - border.bottom - padding.top - padding.bottom,
            ),
        }
    }

    fn convert_styles(&mut self, tree: &Tree, scale: f32) {
        for ticket in std::mem::take(&mut self.restyle) {
            // A node retired after it was queued needs no style.
            let Some(slot) = self.nodes.redeem(ticket) else {
                continue;
            };
            let id = self.nodes.get(slot).id;
            let node = live(tree, id);
            let activity = props(node).map_or(Activity::IDLE, |props| self.activity(id, props));
            let state = self.nodes.get_mut(slot);
            state.marks.style = false;
            let effective = props(node).map(|props| overlay::effective(props, activity));
            let timing = effective
                .as_ref()
                .and_then(|style| animation::Timing::of(style));
            let mut style = match (&state.content, props(node), effective.as_ref()) {
                (Content::Root, _, _) => continue,
                (Content::View | Content::Image(_), Some(props), Some(style)) => {
                    layout::container_style(
                        style,
                        layout::overflow(state.clips, scroll_axes(props)),
                        state.growth,
                        scale,
                    )
                }
                (Content::Paragraph(_) | Content::Input(_), Some(_), Some(style)) => {
                    layout::container_style(
                        style,
                        layout::overflow(false, Scroll::None),
                        state.growth,
                        scale,
                    )
                }
                (
                    Content::View | Content::Image(_) | Content::Paragraph(_) | Content::Input(_),
                    _,
                    _,
                ) => {
                    unreachable!("views and paragraphs have props")
                }
            };
            if let NodeKind::Element(Kind::Stepper(stepper)) = node.kind() {
                match (stepper.date.as_deref(), effective.as_ref()) {
                    (Some(date), Some(effective)) => {
                        let native = self.date_fields.restyle(
                            id,
                            effective,
                            date.arrows,
                            &mut self.counters,
                        );
                        layout::native_intrinsic(&mut style, native, scale);
                    }
                    (None, _) => layout::stepper_intrinsic(&mut style, scale),
                    (Some(_), None) => unreachable!("steppers have props"),
                }
            }
            if let Some(chevron) = props(node).and_then(|props| props.chevron) {
                layout::native_intrinsic(&mut style, chevron::intrinsic(chevron.direction), scale);
            }
            if timing.is_some()
                && let Some(margin) = self.animation.margin(id)
            {
                layout::sampled_margin(&mut style, margin, scale);
            }
            match props(node).and_then(|props| props.layer.as_deref()) {
                Some(tansy_core::Layer::Modal(_)) => layout::layer_style(&mut style),
                Some(tansy_core::Layer::Popover(_)) => {
                    let popover = self.popovers.get(&id);
                    layout::popover_style(
                        &mut style,
                        popover.map_or(gpui::Size::default(), |state| state.window),
                        popover.map_or(0.0, |state| state.width) * scale,
                    );
                }
                Some(tansy_core::Layer::Sheet(_)) => {
                    layout::sheet_style(&mut style, self.sheets.window(), scale);
                }
                None => {}
            }
            let layout_node = state.layout;
            let intrinsic = state.image_ref().map(|image| image.intrinsic(scale));
            if !self.splits.is_empty() {
                split::override_style(node, &self.nodes, &self.split_layouts, scale, &mut style);
                // Every table's header is a split, so cells ride the split branch.
                if !self.tables.is_empty() {
                    self.override_table_cell(node, slot, &mut style);
                }
            }
            self.counters.styled += 1;
            let node = layout_node;
            if self.layout.set_style(node, style) {
                self.counters.layout_writes += 1;
            }
            if let Some(intrinsic) = intrinsic
                && self.layout.set_intrinsic(node, intrinsic)
            {
                self.counters.layout_writes += 1;
            }
        }
    }

    /// Routes one wheel delta to the scroll containers painted under `position` in the
    /// latest frame, innermost first: each takes what it can along each axis and passes
    /// the rest outwards. Positive deltas reveal content above and to the left, as GPUI
    /// reports them. Returns whether any offset moved.
    pub(crate) fn scroll(&mut self, position: Point<Pixels>, delta: Point<Pixels>) -> bool {
        // Content moving under the pointer re-resolves hover in the frame this requests.
        self.pointer_at(position);
        // Platform deltas are finite in practice; a non-finite one would poison every
        // offset on the chain, so that axis is ignored.
        let finite = |value: Pixels| {
            let value = f32::from(value);
            if value.is_finite() {
                f64::from(value)
            } else {
                0.0
            }
        };
        let mut remaining = LogicalAxes {
            x: finite(delta.x),
            y: finite(delta.y),
        };
        let mut moved = false;
        for ticket in self.hits.scroll_chain(position) {
            if scroll::spent(remaining) {
                break;
            }
            // Geometry is a frame old: a commit since may have destroyed the container
            // or reset its scroll, and then it no longer takes input.
            let Some(slot) = self.nodes.redeem(ticket) else {
                continue;
            };
            let Some(state) = self.nodes.get_mut(slot).scroll.as_mut() else {
                continue;
            };
            let input = remaining;
            let consumed = state.consume(&mut remaining);
            moved |= consumed;
            let id = self.nodes.get(slot).id;
            if consumed {
                self.animation.indicator_scrolled(id);
            }
            self.windowed_scrolled(id, input);
        }
        self.a11y_dirty |= moved;
        if moved {
            // The user's newest position wins over a pending or settling reveal.
            self.focus.cancel_reveal();
        }
        moved
    }

    /// Scroll offset of `id` in logical points, if it is a scroll container.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn scroll_offset(&self, id: NodeId) -> Option<Point<Pixels>> {
        let offset = self
            .nodes
            .get(self.nodes.slot(id)?)
            .scroll
            .as_deref()?
            .drawing_offset();
        Some(gpui::point(gpui::px(offset.x), gpui::px(offset.y)))
    }

    /// Length of the visibility undo log of list `id`'s pending anchor restore.
    #[cfg(test)]
    pub(crate) fn pending_visibility_edits(&self, id: NodeId) -> Option<usize> {
        self.list_restores
            .get(&id)
            .map(list::Restore::visibility_edits)
    }

    /// Exact logical scroll position for headless assertions, including lists.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn logical_scroll_offset(&self, id: NodeId) -> Option<LogicalAxes> {
        let offset = self
            .nodes
            .get(self.nodes.slot(id)?)
            .scroll
            .as_deref()?
            .logical_offset();
        Some(offset)
    }

    /// A display-scale change invalidates every converted style and measured size.
    fn rescale(&mut self, scale: f32) {
        self.scale = Some(scale);
        let slots: Vec<Slot> = self.nodes.slots().collect();
        for slot in slots {
            self.queue_restyle(slot);
            let state = self.nodes.get_mut(slot);
            let layout = state.layout;
            if let Some(paragraph) = state.paragraph_mut() {
                paragraph.forget_shapes();
                let leaf = paragraph.leaf;
                self.layout.mark_dirty(leaf);
            } else if let Some(input) = state.input_mut() {
                input.forget_shapes();
                self.layout.mark_dirty(layout);
            }
        }
    }

    /// Bounds `id` was painted with in the most recent frame, if it was painted.
    pub(crate) fn painted_bounds(&self, id: NodeId) -> Option<Bounds<Pixels>> {
        let slot = self.nodes.slot(id)?;
        self.nodes
            .get(slot)
            .painted
            .filter(|painted| painted.frame == self.frame)
            .map(|painted| painted.bounds)
    }

    #[cfg(test)]
    pub(crate) fn hit_regions(&self) -> usize {
        self.hits.region_count()
    }

    /// Takes every diagnostic layout queued since the last call, tagged with its list
    /// and ordered by list id, then queue order. Only measured lists queue any, so a
    /// renderer without them does no work here.
    pub(crate) fn take_diagnostics(&mut self) -> Vec<crate::RenderDiagnostic> {
        if self.estimated_lists.is_empty() {
            return std::mem::take(&mut self.stepper_diagnostics);
        }
        let mut diagnostics: Vec<_> = self
            .list_indices
            .iter_mut()
            .flat_map(|(&list, index)| {
                index.drain_diagnostics().map(move |diagnostic| {
                    let list_index::ExtentDiagnostic::InvalidExtent { row } = diagnostic;
                    crate::RenderDiagnostic::InvalidExtent { list, row }
                })
            })
            .collect();
        // Stable, so each list keeps its queue order; map iteration order is arbitrary.
        diagnostics.sort_by_key(|diagnostic| match diagnostic {
            crate::RenderDiagnostic::InvalidExtent { list, .. } => Some(*list),
            crate::RenderDiagnostic::MenuBudget
            | crate::RenderDiagnostic::MenuShortcut
            | crate::RenderDiagnostic::StepperRevision { .. } => None,
        });
        diagnostics.append(&mut self.stepper_diagnostics);
        diagnostics
    }

    #[cfg(test)]
    pub(crate) fn has_paragraph(&self, id: NodeId) -> bool {
        self.nodes
            .slot(id)
            .is_some_and(|slot| self.nodes.get(slot).paragraph_ref().is_some())
    }

    #[cfg(test)]
    pub(crate) fn layout_dirty(&self) -> bool {
        self.layout.dirty(self.nodes.get(self.root).layout)
    }

    #[cfg(test)]
    pub(crate) fn list_window(&self, id: NodeId) -> Vec<NodeId> {
        let slot = self
            .nodes
            .slot(id)
            .unwrap_or_else(|| unreachable!("test list exists"));
        self.nodes
            .get(slot)
            .children
            .iter()
            .map(|&child| self.nodes.get(child).id)
            .collect()
    }

    /// Whether this node crosses a list boundary; descendants retain Taffy placement.
    fn is_row_root(&self, slot: Slot) -> bool {
        self.nodes.get(slot).parent.is_some_and(|parent| {
            matches!(
                self.nodes.get(parent).scroll.as_deref(),
                Some(scroll::ScrollState::List { .. })
            )
        })
    }

    fn placement(&self, slot: Slot) -> layout::Placement {
        self.layout
            .placed(self.nodes.get(slot).layout, self.is_row_root(slot))
    }

    #[cfg(test)]
    pub(crate) fn row_placement_reads(&self, id: NodeId) -> usize {
        self.nodes
            .slot(id)
            .map_or(0, |slot| self.layout.row_reads(self.nodes.get(slot).layout))
    }

    #[cfg(test)]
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

    /// Frames painted so far.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn frames(&self) -> u64 {
        self.frame
    }

    /// Queries of existing margin state; stays zero without transitions.
    #[cfg(test)]
    pub(crate) fn margin_work(&self) -> usize {
        self.layout.margin_reads() + self.animation.margin_queries()
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn counters(&self) -> Counters {
        self.counters
    }

    /// Nodes that hold scroll state.
    #[cfg(test)]
    pub(crate) fn scroll_containers(&self) -> usize {
        debug_assert!(
            self.scrollers
                .iter()
                .all(|&slot| self.nodes.get(slot).scroll.is_some())
        );
        self.scrollers.len()
    }

    /// Nodes that own derived state, the root included.
    #[cfg(test)]
    pub(crate) fn derived_nodes(&self) -> usize {
        self.nodes.len()
    }

    /// Lines paragraph `id` was painted with, if it was painted in the latest frame.
    #[cfg(test)]
    pub(crate) fn painted_lines(&self, id: NodeId) -> Option<text::PaintedLines> {
        self.painted_bounds(id)?;
        self.nodes
            .get(self.nodes.slot(id)?)
            .paragraph_ref()?
            .painted
            .clone()
    }
}

fn live(tree: &Tree, id: NodeId) -> NodeRef<'_> {
    match tree.get(id) {
        Some(node) => node,
        None => unreachable!("change sets and derived state name live nodes only"),
    }
}

/// Scroll axes of `node`'s native scroll state: a multiline `TextInput` scrolls its
/// own rows vertically; every other node scrolls as its props declare.
fn node_scroll_axes(node: NodeRef<'_>, props: &Props) -> Scroll {
    match node.kind() {
        NodeKind::Element(Kind::TextInput(input)) if input.multiline.is_some() => Scroll::Vertical,
        _ => scroll_axes(props),
    }
}

fn scroll_axes(props: &Props) -> Scroll {
    props
        .list
        .as_deref()
        .map_or(props.scroll, |list| match list.axis {
            tansy_core::ListAxis::Vertical => Scroll::Vertical,
            tansy_core::ListAxis::Horizontal => Scroll::Horizontal,
        })
}

fn layer_closed(props: &Props) -> bool {
    match props.layer.as_deref() {
        Some(tansy_core::Layer::Modal(modal)) => !modal.open,
        Some(tansy_core::Layer::Sheet(sheet)) => !sheet.open,
        _ => false,
    }
}

#[cfg(all(test, feature = "test-support"))]
impl Renderer {
    /// Reads the current focus identity for prepaint input regression tests.
    pub(crate) fn blocking_test_focus_target(&self) -> Option<tansy_core::NodeId> {
        self.focus.target
    }
}

/// Visibility shared by layout and native traversal; collapse is inert outside a split.
fn concealed(node: NodeRef<'_>) -> bool {
    props(node).is_some_and(|props| props.hidden || layer_closed(props)) || node.pane_concealed()
}
