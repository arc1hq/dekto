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
mod adoption;
mod animation;
mod at_end_change;
mod autoscroll;
mod chevron;
mod combobox;
mod concealment;
mod context_menu;
pub(crate) mod date_field;
mod drag;
mod element;
mod field_frame;
mod first_click;
mod focus;
mod focus_request;
mod hit;
pub(crate) mod image;
mod indicator;
mod input;
mod input_caret;
mod input_lines;
mod interaction;
mod layout;
mod layout_events;
mod list;
mod list_anchor;
mod list_binding;
mod list_index;
mod list_logical;
mod list_selection;
mod list_sticky;
mod nodes;
mod outline;
mod paint;
mod pointer;
mod popover;
mod recolor;
mod root_layers;
mod scroll;
mod scroll_motion;
mod selection;
mod sheet;
mod slider;
mod split;
pub(crate) mod stepper;
mod stick_to_end;
mod table;
mod text;
mod text_handler;
mod toolbar;
mod tooltip;
pub(crate) mod window_drag;

#[cfg(test)]
mod tests;

#[cfg(test)]
mod debug_tests;

#[cfg(test)]
#[path = "../tests/combobox_keys.rs"]
mod combobox_keys;

#[cfg(test)]
#[path = "../tests/split.rs"]
mod split_tests;

pub(crate) use at_end_change::ToldEnds;
pub(crate) use element::{LastFrame, SurfaceElement};
#[cfg(any(test, feature = "test-support"))]
pub(crate) use input::secure_bullet;
pub(crate) use input::{KeyAction, is_secure, key_action, multiline_key_action};
pub(crate) use input_caret::{BlinkPeriods, CaretSettings};
pub(crate) use layout_events::ToldFrames;
pub(crate) use nodes::declares_disabled;
pub(crate) use root_layers::LayerPress;
#[cfg(test)]
pub(crate) use {
    debug_tests::{
        ClippedDateRow, DateRowProbe, DerivedNode, DisclosureSlot, DraggedPanes, GapRows, PaintOps,
        PreviewText, RecordedPath, ReorderProbe, TableAccessibility, TableRegistry,
        TruncationStats,
    },
    input::debug_tests::{PaintedInput, PaintedMultiline},
    layout_events::MAX_LAYOUT_EVENTS_PER_FRAME,
    list::debug_tests::{FocusState, LogicalRowState, MeasuredRow, Reveal, RowWork},
};

use crate::overlay::{self, Activity};
use concealment::{concealed, layer_closed};
use dekto_core::{
    ChangeSet, Kind, NodeId, NodeKind, NodeRef, NodeSet, Overflow, Props, Scroll, Style, Tree,
};
use gpui::{Bounds, Pixels, Point, Window};
use interaction::Interaction;
use layout::{LayoutTree, TextLeaf};
use nodes::{Content, Decoration, NodeState, Nodes, Slot, Ticket};
pub(crate) use scroll::LogicalAxes;
use scroll::{Axes, ScrollState};
use scroll_motion::Mover;
use std::collections::HashSet;
#[cfg(any(test, feature = "test-support"))]
pub(crate) use table::TableCounters;
use text::{ParagraphState, Rebuild};

/// Whether a commit changed nothing about a node but its accessibility declaration.
/// The declaration affects no layout, and the accessibility snapshot is
/// invalidated by the commit while an adapter is active, so such a change
/// needs no derived-state work, not even the paragraph re-read an inline span's
/// changes otherwise cause, beyond the disabled interest flag, the ink of a disabled
/// input with the native frame and the paragraph of a span that gets disabled or enabled
/// (`refresh_disabled`).
fn accessibility_only(change: &dekto_core::NodeChange) -> bool {
    let dekto_core::NodeChange {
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
fn overlays_changed(change: &dekto_core::NodeChange) -> bool {
    change.focus_style
        || change.hover_style
        || change.pressed_style
        // The same shared bit as `inactive_style()` (v53).
        || change.drop_style()
        || change.selected_style()
}

/// Whether a commit changed an overlay that applies to the node in `activity`, which
/// is a change of the style the node is drawn with.
fn applied_overlay_changed(change: &dekto_core::NodeChange, activity: Activity) -> bool {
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
    /// Additional root computes toolbar overflow decisions used (`MAX_TOOLBAR_PASSES`).
    pub(crate) toolbar_computes: u64,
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
    /// Scroll requests of Views that layouts looked at while they waited or travelled, and
    /// the nodes visited to tell whether those Views show.
    pub(crate) scroll_requests: u64,
    /// Elements that declare `layout_change` whose frame was compared with the told one.
    pub(crate) layout_events: u64,
    /// Nodes whose colours an appearance change resolved again. No commit and no frame
    /// adds to it.
    pub(crate) recolored: u64,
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

/// Work collected while one change set is processed.
#[derive(Default)]
struct Pending {
    fresh: Vec<Slot>,
    resync: Vec<Slot>,
    paragraphs: Vec<Slot>,
    growth: Vec<Slot>,
    retire: Vec<Slot>,
}

pub(crate) struct Renderer {
    a11y_cache: a11y::Cache,
    a11y_dirty: bool,
    nodes: Nodes,
    layout: LayoutTree,
    root: Slot,
    /// The root's popover, modal and sheet layers: their committed state and order, the
    /// blocking scope and the openings awaiting their first drawn frame.
    layers: popover::Layers,
    pointer_consumed: bool,
    /// The ancestor press and the one gesture that claims the pointer.
    pointer: pointer::PointerSession,
    /// The focused combobox link, its declared buttons and the paths that revalidate it.
    comboboxes: combobox::Comboboxes,
    /// Nodes whose Taffy style must be converted at the next frame, which knows the scale.
    restyle: Vec<Ticket>,
    /// Scale the stored Taffy styles were converted at; `None` before the first frame.
    scale: Option<f32>,
    frame: u64,
    hits: hit::HitIndex,
    paint: paint::Scratch,
    animation: animation::Animations,
    /// The elements with derived state that declare `layout_change`.
    layout_observers: layout_events::Observers,
    /// Every node with scroll state, clamped after each layout.
    scrollers: HashSet<Slot>,
    /// Split containers, their cached bands and the frame's split pass budget.
    splits: split::Splits,
    /// Registered tables and their active cells; empty without tables.
    tables: table::Tables,
    /// Toolbar bars and their overflow decisions; empty without bars.
    toolbars: toolbar::Toolbars,
    /// List state only list code writes, apart from `lists.measurement` (see there);
    /// `lists.is_empty()` keeps list checks off the ordinary paths.
    lists: list::Lists,
    /// Row order and visibility of each list in `lists` whose index has been built,
    /// kept current for every commit, whether or not the list is in a window. Not in
    /// `lists` because paint borrows it by this field name.
    list_indices: list::ListIndices,
    /// User scroll positions survive eviction of layout and shaped text.
    dormant_scroll: dekto_core::NodeMap<Box<ScrollState>>,
    interaction: Interaction,
    tooltip: Option<Box<interaction::Tooltip>>,
    text_selection: Option<Box<selection::TextSelection>>,
    selection_look: SelectionLook,
    /// What declared colour pairs and system colour names draw as in this window, replaced
    /// with `selection_look.colors`. Beside them, not in them: every paint copies those, and
    /// borrows this, for its native recorders and the scroll indicators alone (HUE-1, hue-5b).
    system_colors: crate::system_colors::SystemColors,
    /// The file drag from another app over this window, while one is.
    file_drag: Option<drag::FileDrag>,
    pointer_selection: Option<Box<list_selection::PointerSelection>>,
    outline_rows: Option<Box<outline::OutlineRows>>,
    /// The executor clock tooltips and the caret blink read; tests advance it.
    tooltip_clock: Option<gpui::BackgroundExecutor>,
    counters: Counters,
    focus: focus::Focus,
    /// The multiline inputs and the focused caret's blink.
    inputs: input_caret::Inputs,
    /// The latest Stepper press's generation and the diagnostics refused Stepper edits
    /// queue.
    steppers: stepper::Steppers,
    /// Date-mode Stepper fields: the parsed locale and per-leaf shaping.
    date_fields: date_field::DateFields,
    // Decoded pixels outlive culling of derived layout nodes and are never decoded twice
    // merely because visibility changes. Source replacement and destruction release them.
    ready_images: dekto_core::NodeMap<image::ReadyImage>,
    // Nodes whose props declare a non-empty `inactive_style` (v53), kept at commit from
    // the shared change bit: the only nodes an activation change restyles, so a window
    // that declares none does no per-node work when it gains or loses key status.
    inactive_styled: NodeSet,
    /// The topmost nodes of the subtrees that arrive from other windows with the commit
    /// about to be applied (`adopt_subtrees`), until it gives them derived state.
    adopted: Vec<NodeId>,
    /// The session's font families that paragraph runs and input looks were built with.
    fonts: crate::fonts::SessionFonts,
    /// Counts the times `fonts` changed. Measured lists take it as a constraint, so every
    /// row measured with other faces, realized or not, measures again.
    font_revision: u64,
}

/// What selection fills and the tooltip read each frame.
#[derive(Clone, Copy)]
struct SelectionLook {
    /// The system selection colours, replaced only outside render, layout and paint.
    colors: crate::selection_colors::SelectionColors,
    /// Whether the surface holds GPUI focus, recorded at render; selections show their
    /// active colour only while it does.
    surface_focused: bool,
    /// The tooltip's palette, recorded with `colors` on the appearance lane. One byte,
    /// in the tail padding after `surface_focused`.
    tooltip: tooltip::Palette,
}

impl Renderer {
    /// Creates derived state for the registered native root `root` and the subtree the
    /// tree holds under it now; nodes under other roots get none.
    pub(crate) fn new(tree: &Tree, root: NodeId) -> Self {
        let mut renderer = Self::underived(tree, root);
        renderer.refresh_layers(tree);
        renderer.initialize_list_indices(tree, root);
        let mut pending = Pending::default();
        let root_slot = renderer.root;
        renderer.queue_resync(root_slot, &mut pending);
        renderer.finish(tree, pending, &[]);
        renderer.settle_modal_focus(tree);
        renderer
    }

    /// A renderer for the window root `root` that the commit being applied opened
    /// (mw-6a), with derived state for the root alone. The commit's share for the window
    /// (its created nodes, and the root's `children` change once content is attached)
    /// then derives the subtree, as the startup window's first commit derives its own;
    /// deriving it here, by realisation, would skip what created changes drive.
    pub(crate) fn opening(tree: &Tree, root: NodeId) -> Self {
        Self::underived(tree, root)
    }

    /// Derived state for `root` alone, whatever the tree holds below it.
    fn underived(tree: &Tree, root: NodeId) -> Self {
        let layout = LayoutTree::new();
        let node = layout.root();
        let mut nodes = Nodes::default();
        let root_slot = nodes.insert(NodeState::new(root, Content::Root, node));
        let renderer = Self {
            a11y_cache: a11y::Cache::default(),
            a11y_dirty: true,
            nodes,
            layout,
            root: root_slot,
            layers: popover::Layers::default(),
            pointer_consumed: false,
            pointer: pointer::PointerSession::default(),
            comboboxes: combobox::Comboboxes::default(),
            restyle: Vec::new(),
            scale: None,
            frame: 0,
            hits: hit::HitIndex::default(),
            paint: paint::Scratch::default(),
            animation: animation::Animations::default(),
            layout_observers: layout_events::Observers::default(),
            scrollers: HashSet::new(),
            splits: split::Splits::default(),
            tables: table::Tables::default(),
            toolbars: toolbar::Toolbars::default(),
            lists: list::Lists::default(),
            list_indices: list::ListIndices::default(),
            dormant_scroll: dekto_core::NodeMap::default(),
            interaction: Interaction::default(),
            tooltip: None,
            text_selection: None,
            selection_look: SelectionLook::INITIAL,
            system_colors: crate::system_colors::SystemColors::measured(
                dekto_core::ColorScheme::Light,
            ),
            file_drag: None,
            pointer_selection: None,
            outline_rows: None,
            tooltip_clock: None,
            counters: Counters::default(),
            focus: focus::Focus::default(),
            inputs: input_caret::Inputs::default(),
            steppers: stepper::Steppers::default(),
            date_fields: date_field::DateFields::default(),
            ready_images: dekto_core::NodeMap::default(),
            inactive_styled: NodeSet::default(),
            adopted: Vec::new(),
            fonts: crate::fonts::SessionFonts::default(),
            font_revision: 0,
        };
        debug_assert!(
            tree.get(root)
                .is_some_and(|node| matches!(node.kind(), NodeKind::Root))
        );
        renderer
    }

    /// Builds text with the session's `fonts` from now on. When text was built with other
    /// fonts, re-reads every paragraph and input, so a run or look that names another face
    /// remeasures; the same fonts, or two sets that declare nothing, change nothing.
    pub(crate) fn use_fonts(&mut self, tree: &Tree, fonts: &crate::fonts::SessionFonts) {
        if self.fonts.same(fonts) {
            return;
        }
        self.fonts = fonts.clone();
        self.font_revision = self.font_revision.wrapping_add(1);
        self.refresh_text(tree);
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

    /// Takes the consumed-down marker so its matching release cannot activate.
    pub(crate) fn take_consumed_pointer(&mut self) -> bool {
        std::mem::take(&mut self.pointer_consumed)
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

    /// Retires destroyed nodes' resources, then brings the indexes of inactive overlays
    /// and default buttons and the indicator animations in step with the live changes.
    fn track_resources(
        &mut self,
        live_changes: &[(&dekto_core::NodeChange, NodeRef<'_>)],
        destroyed: &[NodeId],
    ) {
        self.retire_resources(destroyed);
        self.index_inactive_styles(live_changes);
        self.index_default_actions(live_changes, destroyed);
        self.refresh_animations(live_changes);
    }

    fn retire_resources(&mut self, destroyed: &[NodeId]) {
        for id in destroyed {
            self.focus.returns.remove(id);
            self.animation.remove(*id);
            self.ready_images.remove(id);
            self.lists.measurement.resized_images.remove(id);
            self.dormant_scroll.remove(id);
        }
        if !self.inactive_styled.is_empty() {
            for id in destroyed {
                self.inactive_styled.remove(id);
            }
        }
        if !self.layers.covered.is_empty() {
            for id in destroyed {
                self.layers.covered.remove(id);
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
    fn index_inactive_styles(&mut self, changes: &[(&dekto_core::NodeChange, NodeRef<'_>)]) {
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

    fn refresh_animations(&mut self, changes: &[(&dekto_core::NodeChange, NodeRef<'_>)]) {
        for &(change, node) in changes {
            if change.created {
                self.declare_end(node, true);
            }
            if change.created || change.indicator {
                self.animation.refresh(node, &self.system_colors);
            }
        }
    }

    /// Brings derived state in step with one successful commit of `tree`.
    pub(crate) fn apply(&mut self, tree: &Tree, changes: &ChangeSet) {
        let previous_popup = self.combobox_shown();
        let event_boundary = self.focus.event_boundary();
        self.a11y_dirty |= !changes.live.is_empty() || !changes.destroyed.is_empty();
        let mut pending = Pending::default();
        let live_changes = live_changes(tree, changes);
        self.refresh_selectable_lists(tree, changes);
        self.refresh_outline_rows(tree, changes);
        let relayered = self.prepare_layers(tree, changes, &mut pending);
        self.track_resources(&live_changes, &changes.destroyed);
        let flipped = self.settle_covered(tree, &live_changes, relayered);
        self.prepare_lists(tree, changes, &live_changes, &mut pending);
        self.invalidate_measurements(tree, &live_changes, &changes.split_requests);
        // Created nodes and changed parents can gain or lose derived state. Allocate
        // first, so child lists re-read below find every child they name.
        self.derive(tree, &live_changes, &mut pending);
        for &(change, node) in &live_changes {
            if change.accessibility && !change.created {
                self.refresh_disabled(node, &mut pending);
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
            let overlays = overlays_changed(change);
            let activity = self.changed_activity(change, node, &flipped);
            let restyled = self.restyled(change, activity, slot, node);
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
        if !self.splits.containers.is_empty()
            || !self.splits.split_layouts.is_empty()
            || self.splits.released
            || !changes.split_requests.is_empty()
        {
            self.commit_splits(tree, changes, &mut pending);
        }
        if !self.tables.is_empty() {
            self.commit_tables(tree, changes);
        }
        self.commit_toolbars(tree, changes, &mut pending);
        self.finish(tree, pending, &changes.destroyed);
        self.restyle_covered(tree, &flipped);
        self.declare_ends(&live_changes);
        self.commit_interaction(tree, changes);
        self.settle_requests(tree, changes);
        self.refresh_combobox(tree, changes);
        if let Some(popup) = previous_popup {
            self.focus.order_combobox_blur(event_boundary, popup);
        }
    }

    /// The activity that tells whether a changed overlay of `node` applies, which makes its
    /// change a style change. Only an overlay change needs the lookup.
    fn changed_activity(
        &self,
        change: &dekto_core::NodeChange,
        node: NodeRef<'_>,
        flipped: &NodeSet,
    ) -> Activity {
        if !overlays_changed(change) {
            return Activity::IDLE;
        }
        let mut activity = self.activity(
            change.id,
            props(node).unwrap_or_else(|| unreachable!("styled node has props")),
        );
        // A sheet that closes as the overlay goes took it off the node just now.
        activity.inactive |= flipped.contains(&change.id);
        activity
    }

    /// Whether a commit changed the style the node at `slot` is drawn with.
    fn restyled(
        &self,
        change: &dekto_core::NodeChange,
        activity: Activity,
        slot: Slot,
        node: NodeRef<'_>,
    ) -> bool {
        change.style
            || applied_overlay_changed(change, activity)
            || (change.input && self.frame_changed(slot, node))
    }

    /// Moves focus where the commit puts it, then records its scroll requests: the reveal
    /// that focus asked for is older than they are.
    fn settle_requests(&mut self, tree: &Tree, changes: &ChangeSet) {
        self.settle_commit_focus(tree, &changes.focuses);
        self.validate_focus(tree, changes);
        self.record_scroll_requests(tree, changes);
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

    /// Derives what the commit moved here from other windows, then creates and retires
    /// derived state for its live nodes, after sizing storage once for everything it
    /// creates, and reads the props of what it created.
    fn derive(
        &mut self,
        tree: &Tree,
        live_changes: &[(&dekto_core::NodeChange, NodeRef<'_>)],
        pending: &mut Pending,
    ) {
        let adopted = self.realize_adopted(tree, pending);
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
        self.refresh_fresh(tree, pending);
        pending.fresh.extend(adopted);
    }

    /// Decides every live node's derived-state change before any is made. Creating one
    /// node never changes another's slot or active role (list rows gain state only
    /// through list realisation), so this matches deciding each just before making it,
    /// and storage can be sized for exactly the nodes that get state: never for
    /// unrealised list rows.
    fn derivations(
        &self,
        live_changes: &[(&dekto_core::NodeChange, NodeRef<'_>)],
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
        self.animation.refresh(node, &self.system_colors);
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
    /// with no lookup, for a node that declares none. `inactive` is a look: it also holds
    /// behind an open sheet, where `focus.inactive`, which decides what keys and the
    /// pointer do, does not.
    fn activity(&self, id: NodeId, props: &Props) -> Activity {
        if overlay::has_overlays(props) {
            let mut activity = self.interaction.activity(id);
            activity.inactive = self.focus.inactive || self.layers.covered.contains(&id);
            activity.focused = self.focus.shows_ring_on(id);
            activity.drop_target = self.drop_target() == Some(id);
            activity
        } else {
            Activity::IDLE
        }
    }

    /// Re-reads the disabled interest of `node`, and an input's inks, after a commit changed
    /// its accessibility declaration, which skips `refresh_props` unless something else
    /// changed too. One slot lookup per such change. Inline text has no derived state: its
    /// paragraph knows the disabled spans, and is read again if this one is not as it knows.
    fn refresh_disabled(&mut self, node: NodeRef<'_>, pending: &mut Pending) {
        let Some(props) = props(node) else {
            unreachable!("only nodes with props carry an accessibility declaration");
        };
        let Some(slot) = self.nodes.slot(node.id()) else {
            let owner = owning_paragraph(node).and_then(|owner| self.nodes.slot(owner.id()));
            if let Some(owner) = owner
                && let Content::Paragraph(paragraph) = &self.nodes.get(owner).content
                && paragraph.has_disabled_span(node.id()) != declares_disabled(props)
            {
                self.queue_paragraph(owner, pending);
            }
            return;
        };
        let state = self.nodes.get_mut(slot);
        state.interest = state.interest.with_disabled_from(props);
        // A framed input greys its text.
        if matches!(state.content, Content::Input(_)) {
            self.refresh_input(slot, node);
        }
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
            self.lists.declared.insert(node.id());
        }
        if props.split.is_some() {
            self.splits.containers.insert(slot);
        } else if !self.splits.containers.is_empty() {
            self.splits.containers.remove(&slot);
        }
        if props.table.is_some() {
            self.register_table(slot);
        } else if !self.tables.is_empty() {
            self.unregister_table(slot);
        }
        self.toolbars.declare(slot, node.id(), props);
        self.layout_observers
            .declare(node.id(), props.layout_change);
        self.refresh_style(slot, node);
        let preserved_scroll = self.dormant_scroll.remove(&node.id());
        let state = self.nodes.get_mut(slot);
        if state.scroll.is_none() {
            state.scroll = preserved_scroll;
        }
        if state.scroll.is_some() {
            self.scrollers.insert(slot);
        }
        state.interest = if matches!(node.kind(), NodeKind::Element(Kind::Stepper(_)))
            && !props.focusable.takes_focus()
        {
            // Hit eligibility is independent of Tab eligibility. The slider flag also
            // dispatches slider paint, so use the common hover interest for this leaf.
            let hit_props = Props {
                focusable: dekto_core::Focusable::Yes,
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
        if restyle {
            self.queue_restyle(slot);
        }
        // What gives a node state also attaches it, after this reads whether it is concealed.
        // Its parent may be attaching it now, or have no state yet (`realize_adopted`).
        if hidden_changed
            && !self.nodes.get(slot).marks.fresh
            && let Some(parent) = node.parent()
        {
            let Some(parent) = self.nodes.slot(parent.id()) else {
                unreachable!("the parent of a settled View or paragraph owns derived state");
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
        let style = field_frame::effective(node, props, self.activity(node.id(), props));
        let (previous, next) = self.decorate(slot, node.id(), &style);
        let state = self.nodes.get_mut(slot);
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
    /// after-change style, as in CSS). A zero duration snaps everything in flight, and a
    /// change of the window's key status what it changed. Only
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
        // queued conversions in convert_styles, so Taffy holds the before-change margin.
        let scale = self.scale.unwrap_or(1.0);
        let layout = self.nodes.get(slot).layout;
        let margin = self.animation.margin_motion(id, style.margin, scale, || {
            self.layout.point_margin(layout, scale)
        });
        if animation::same_paint(previous, next) && margin.is_none() {
            return;
        }
        if self.focus.key_changing {
            self.animation.snap_changed(id, previous, next);
            if margin.is_some() {
                self.animation.cancel_margin(id);
                self.queue_restyle(slot);
            }
            return;
        }
        if self.shown_last_frame(slot) {
            self.animation.start(id, previous, next, timing);
            // Core ancestry already reflects list configuration changes in this commit.
            let measured_row =
                std::iter::successors(node.parent(), |node| node.parent()).any(|ancestor| {
                    props(ancestor).is_some_and(|props| {
                        props.list.as_ref().is_some_and(|list| {
                            matches!(list.extent, dekto_core::ListExtent::Estimated(_))
                        })
                    })
                });
            if let Some(margin) = margin
                && !measured_row
            {
                self.animation.start_margin(id, margin, timing);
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
            // Without state, the paragraph is in a row its list has not placed, or the
            // commit took it out of that row or ended that list: whatever attaches it then
            // builds it in full too, from the tree after the commit.
            let Some(slot) = self.nodes.slot(paragraph.id()) else {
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
            if self.lists.contains(id) {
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

    /// Frees derived state whose children, if any, were already detached. A scroll
    /// offset goes with it.
    fn retire(&mut self, slot: Slot) {
        if !self.splits.containers.is_empty() || !self.splits.split_layouts.is_empty() {
            self.retire_split(slot);
        }
        if !self.tables.is_empty() {
            self.retire_table_state(slot);
        }
        self.toolbars.retire(slot);
        self.scrollers.remove(&slot);
        let state = self.nodes.remove(slot);
        self.layout_observers.remove(state.id);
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
                let parent = state.parent.map(|parent| self.nodes.get(parent));
                let incoming = parent.map_or(1.0, |parent| parent.child_growth);
                let node = live(tree, state.id);
                let outgoing = match (&state.content, props(node)) {
                    (Content::View, Some(props)) if props.layer.is_some() => incoming,
                    // A fixed list row's declared extent overrides every factor of its own.
                    (Content::View | Content::Image(_), Some(_))
                        if parent.is_some_and(|list| self.lists.fixed(list.id)) =>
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
            fonts,
            system_colors,
            ..
        } = self;
        let state = nodes.get_mut(slot);
        state.marks.paragraph = false;
        let node = live(tree, state.id);
        let Some(paragraph) = state.paragraph_mut() else {
            unreachable!("only paragraphs are queued for rebuilds");
        };
        counters.paragraphs += 1;
        let remeasure = paragraph.rebuild(node, fonts, ink, system_colors, |id| {
            let mut activity = interaction.activity(id);
            activity.inactive = self.focus.inactive || self.layers.covered.contains(&id);
            activity.focused = self.focus.shows_ring_on(id);
            activity
        }) == Rebuild::Remeasure;
        if remeasure && layout.mark_dirty(paragraph.leaf) {
            counters.layout_writes += 1;
        }
        let selected = self
            .text_selection
            .as_ref()
            .is_some_and(|selection| selection.owner == node.id());
        if remeasure && selected {
            let content = paragraph.content_shared();
            self.text_selection_content(content);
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
        let retry = self.lists.measurement.retry.take();
        self.lists.measurement.frame = retry.unwrap_or(self.frame);
        if retry.is_none() {
            self.lists.row_work.reset();
            self.splits.passes = 0;
        }
        self.lists.measurement.pending = false;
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
        if self.splits.containers.is_empty() {
            self.compute_base_layout(tree, bounds, scale, window);
        } else {
            self.layout_splits(tree, bounds, scale, window);
            // A table's header is a split: body cells take its resolved columns
            // before list layout places their rows.
            if !self.tables.is_empty() {
                self.mirror_tables(tree);
            }
        }
        self.layout_toolbars(tree, bounds, scale, window);
        self.invalidate_resized_images(tree);
        self.layout_lists(tree, scale, window);
        if !self.tables.is_empty() && self.tables.take_unresolved() {
            window.request_animation_frame();
        }
        self.settle_scrollers(tree, scale, window.text_system());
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
                    self.settle_scrollers(tree, scale, window.text_system());
                }
            } else if self.focus_unreachable(tree, target) {
                // A capped or zero-sized viewport (including precision collapse) can
                // preserve Tab order without admitting any layout for this target.
                self.focus.reveal = None;
            } else if self.in_estimated_list(tree, target) {
                // Its row could not be made ready within this frame's shared budget; it
                // stays the top-priority candidate of the continuation frame.
                self.lists.measurement.pending = true;
            } else {
                unreachable!("fixed windows realize a reachable, revealable target");
            }
        }
        self.animation.motions.settle_reveal(self.focus.reveal);
        let mut moved = self.reveal_input_caret(tree, window.text_system(), scale);
        if !self.lists.measurement.pending {
            moved.extend(self.judge_landed(tree));
        }
        if !moved.is_empty() {
            self.layout_list_set(tree, moved, scale, window);
            self.settle_scrollers(tree, scale, window.text_system());
        }
        let measurement = &mut self.lists.measurement;
        if measurement.pending && measurement.continuation != Some(measurement.frame) {
            measurement.continuation = Some(measurement.frame);
            window.request_animation_frame();
        }
        if !self.lists.measurement.pending {
            // Every window is ready, so nothing can move the revealed row any more.
            self.focus.revealed = None;
            self.release_settled_list_scrolls(tree);
        }
        if !self.splits.containers.is_empty() {
            self.settle_splits_in_rows(tree, bounds, scale, window);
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
    /// reachable, and a View that follows its end there (`stick_to_end`). Lists clamp their
    /// own offsets from index arithmetic; a multiline input's extent comes from its own text
    /// model, not from Taffy.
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
            // Only a layout moves an end, and that republishes accessibility by itself.
            let animation = &mut self.animation;
            animation
                .followers
                .pull(state.id, scroll, &animation.motions);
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
            state.begin_restyle(node);
            let effective = props(node).map(|props| field_frame::effective(node, props, activity));
            let timing = effective
                .as_ref()
                .and_then(|style| animation::Timing::of(style));
            let mut style = match (&state.content, props(node), effective.as_ref()) {
                (Content::Root, _, _) => continue,
                (Content::View | Content::Image(_), Some(props), Some(style)) => {
                    layout::container_style(
                        style,
                        layout::Flow::of(state, scroll_axes(props)),
                        state.growth,
                        scale,
                    )
                }
                (Content::Paragraph(_) | Content::Input(_), Some(_), Some(style)) => {
                    layout::container_style(
                        style,
                        layout::Flow::of(state, Scroll::None),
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
                            &self.system_colors,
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
                Some(dekto_core::Layer::Modal(_)) => layout::layer_style(&mut style),
                Some(dekto_core::Layer::Popover(_)) => {
                    let popover = self.layers.popovers.get(&id);
                    layout::popover_style(
                        &mut style,
                        popover.map_or(gpui::Size::default(), |state| state.window),
                        popover.map_or(0.0, |state| state.width) * scale,
                    );
                }
                Some(dekto_core::Layer::Sheet(_)) => {
                    layout::sheet_style(&mut style, self.layers.sheets.window(), scale);
                }
                None => {}
            }
            let layout_node = state.layout;
            let intrinsic = state.image_ref().map(|image| image.intrinsic(scale));
            if !self.splits.containers.is_empty() {
                let split_layouts = &self.splits.split_layouts;
                split::override_style(node, &self.nodes, split_layouts, scale, &mut style);
                // Every table's header is a split, so cells ride the split branch.
                if !self.tables.is_empty() {
                    self.override_table_cell(node, slot, &mut style);
                }
            }
            self.counters.styled += 1;
            self.toolbars.hold_space(node, &self.nodes, &mut style);
            if self.layout.set_style(layout_node, style) {
                self.counters.layout_writes += 1;
            }
            if let Some(intrinsic) = intrinsic
                && self.layout.set_intrinsic(layout_node, intrinsic)
            {
                self.counters.layout_writes += 1;
            }
        }
    }

    /// Routes one wheel delta to the scroll containers painted under `position` in the
    /// latest frame, innermost first: each takes what it can along each axis and passes
    /// the rest outwards. Positive deltas reveal content above and to the left, as GPUI
    /// reports them. Returns whether any offset moved.
    ///
    /// A delta that moves anything ends the settling scroll of every list it reached. One
    /// that moves nothing ends only that of a list that shows nothing, which it cannot move
    /// (lst-13): a list at an end it cannot pass keeps its own.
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
        let chain = self.hits.scroll_chain(position);
        let mut reached = 0;
        for &ticket in &chain {
            if scroll::spent(remaining) {
                break;
            }
            reached += 1;
            // Geometry is a frame old: a commit since may have destroyed the container
            // or reset its scroll, and then it no longer takes input.
            let Some(slot) = self.nodes.redeem(ticket) else {
                continue;
            };
            let Some(state) = self.nodes.get_mut(slot).scroll.as_mut() else {
                continue;
            };
            let input = remaining;
            let before = state.logical_offset();
            state.consume(&mut remaining);
            moved |= self.scrolled(slot, before, Mover::Native);
            let id = self.nodes.get(slot).id;
            self.windowed_scrolled(id, input);
            if self.showing(id) == list::Showing::Nothing
                && matches!(
                    self.focus.scroll_holds.get(&id),
                    Some(focus::ScrollHold::Refill(_))
                )
            {
                self.focus.scroll_holds.remove(&id);
            }
        }
        self.a11y_dirty |= moved;
        if moved {
            // The user's newest position wins over a pending or settling reveal, and in the
            // lists the wheel reached over what they were told.
            self.focus.supersede_reveal();
            for &ticket in chain.iter().take(reached) {
                if let Some(slot) = self.nodes.redeem(ticket) {
                    let id = self.nodes.get(slot).id;
                    self.focus.scroll_holds.remove(&id);
                }
            }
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

    /// Takes every diagnostic layout queued since the last call, tagged with its list
    /// and ordered by list id, then queue order. Only measured lists queue any, so a
    /// renderer without them does no work here.
    pub(crate) fn take_diagnostics(&mut self) -> Vec<crate::RenderDiagnostic> {
        if self.lists.estimated.is_empty() {
            return std::mem::take(&mut self.steppers.diagnostics);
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
            | crate::RenderDiagnostic::StepperRevision { .. }
            | crate::RenderDiagnostic::WindowOpen { .. }
            | crate::RenderDiagnostic::StatusIcon { .. } => None,
        });
        diagnostics.append(&mut self.steppers.diagnostics);
        diagnostics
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

    /// Frames painted so far.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn frames(&self) -> u64 {
        self.frame
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn counters(&self) -> Counters {
        self.counters
    }
}

/// Each live change of `changes` with its node. List discovery needs these core lookups;
/// the commit passes reuse them instead of paying an extra one for every mounted node.
fn live_changes<'change, 'tree>(
    tree: &'tree Tree,
    changes: &'change ChangeSet,
) -> Vec<(&'change dekto_core::NodeChange, NodeRef<'tree>)> {
    changes
        .live
        .iter()
        .map(|change| (change, live(tree, change.id)))
        .collect()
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
            dekto_core::ListAxis::Vertical => Scroll::Vertical,
            dekto_core::ListAxis::Horizontal => Scroll::Horizontal,
        })
}
