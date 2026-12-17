//! Arena of derived per-node state. Only nodes that take part in layout own state: the
//! window root, every `View`, and every `Text` whose parent is a `View` or the root (a
//! paragraph). Nested spans and raw strings belong to their paragraph and own nothing.
use super::{input::InputState, layout::LayoutNode, scroll::ScrollState, text::ParagraphState};
use crate::system_colors::SystemColors;
use dekto_core::{ColorValue, NodeId, NodeMap, NodeSet, Style};
use gpui::{BorderStyle, Bounds, Corners, Edges, Hsla, Pixels};
use std::collections::HashMap;

mod shadow;

/// Index of one node's derived state. Not a wire identity and not a Taffy node.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) struct Slot(usize);

/// A slot and the generation it was issued under. Work lists that outlive a commit hold
/// tickets, because the slot may be retired and reissued to another node meanwhile.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Ticket {
    slot: Slot,
    generation: u32,
}

pub(super) enum Content {
    Root,
    View,
    Paragraph(Box<ParagraphState>),
    /// A `TextInput`: a measured leaf that draws one line of its live edit text.
    Input(Box<InputState>),
    Image(Box<super::image::ImageState>),
}

/// Paint-only style of a container, in the units GPUI's `div` painted with.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Decoration {
    pub(super) background: Option<Hsla>,
    pub(super) border_color: Option<Hsla>,
    pub(super) border_widths: Edges<Pixels>,
    /// Declared radii, unclamped: paint clamps them to each box it draws.
    pub(super) corner_radii: Corners<Pixels>,
    pub(super) border_style: BorderStyle,
    /// This node's own factor; the painter multiplies it down the ancestor chain.
    pub(super) opacity: f32,
    /// The node draws a drop shadow, kept in `Nodes` beside it. A flag, so the
    /// decoration the paint loop copies per node grows by 4 bytes, not by a shadow.
    pub(super) shadow: bool,
}

impl Decoration {
    pub(super) const NONE: Self = Self {
        background: None,
        border_color: None,
        border_widths: Edges {
            top: Pixels::ZERO,
            right: Pixels::ZERO,
            bottom: Pixels::ZERO,
            left: Pixels::ZERO,
        },
        corner_radii: Corners {
            top_left: Pixels::ZERO,
            top_right: Pixels::ZERO,
            bottom_right: Pixels::ZERO,
            bottom_left: Pixels::ZERO,
        },
        border_style: BorderStyle::Solid,
        opacity: 1.0,
        shadow: false,
    };

    /// The decoration of an effective style in a window whose colours are `system`: absent
    /// fields take the protocol defaults.
    pub(super) fn of(style: &Style, system: &SystemColors) -> Self {
        let points = |value: dekto_core::NonNegative| gpui::px(crate::style::number(value.get()));
        let widths = style
            .border_width
            .map_or(Self::NONE.border_widths, |edges| Edges {
                top: points(edges.top),
                right: points(edges.right),
                bottom: points(edges.bottom),
                left: points(edges.left),
            });
        let radii = style
            .border_radius
            .map_or(Self::NONE.corner_radii, |corners| Corners {
                top_left: points(corners.top_left),
                top_right: points(corners.top_right),
                bottom_right: points(corners.bottom_right),
                bottom_left: points(corners.bottom_left),
            });
        let color = |value: ColorValue| crate::style::resolve(value, system);
        Self {
            background: style.background.map(color),
            border_color: style.border_color.map(color),
            border_widths: widths,
            corner_radii: radii,
            border_style: match style.border_style {
                None | Some(dekto_core::BorderStyle::Solid) => BorderStyle::Solid,
                Some(dekto_core::BorderStyle::Dashed) => BorderStyle::Dashed,
            },
            opacity: crate::style::number(style.opacity.map_or(1.0, dekto_core::Opacity::get)),
            shadow: false,
        }
    }
}

/// Generation-stamped split and geometry check for binary-search paint culling.
/// Both sequences retain tree order, so merging candidates preserves hit order.
#[derive(Debug)]
pub(super) struct ChildOrder {
    /// Layout generation the check ran against; any later layout invalidates it.
    pub(super) generation: u64,
    /// Children's extents along the main axis never move backwards.
    pub(super) monotonic: bool,
    /// In-flow children and positioned exceptions, each retaining tree indices.
    pub(super) flow: Vec<OrderedChild>,
    pub(super) side: Vec<OrderedChild>,
}

/// A child and its position in its parent's tree order, independent of layout order.
#[derive(Clone, Copy, Debug)]
pub(super) struct OrderedChild {
    pub(super) index: usize,
    pub(super) slot: Slot,
}

/// The pointer input a node takes a hit region for, and whether paint visits it for
/// native content beyond its decoration (a slider's parts, a split's dividers).
///
/// Two bytes of flags: paint tests the rare native-content flags with one mask test per
/// node, so a declaration only split containers carry adds no per-node branch.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Interest {
    flags: u16,
}

impl Interest {
    const PRESS: u16 = 1;

    const HOVER: u16 = 1 << 1;

    const SLIDER: u16 = 1 << 2;

    const TOOLTIP: u16 = 1 << 3;

    /// Not pointer input: the node declares a split, whose dividers paint records.
    const SPLIT: u16 = 1 << 4;

    /// Not pointer input: the node is an expandable outline row, whose disclosure
    /// triangle and hit slot paint records after its subtree.
    const OUTLINE: u16 = 1 << 5;

    /// Not pointer input on its own: the node is a Stepper, whose arrows paint records.
    /// Its hit region comes from the common hover interest.
    const STEPPER: u16 = 1 << 6;

    /// Not pointer input: the node's accessibility state is `disabled`, so paint
    /// records its box as a window-drag blocker (`HitIndex::push_disabled`), which
    /// no hover, press, cursor or context-menu query sees.
    const DISABLED: u16 = 1 << 7;

    /// Not pointer input: the View declares a `chevron`, whose mark paint records.
    const CHEVRON: u16 = 1 << 8;

    /// Interests that take a hit region.
    const POINTER: u16 = Self::PRESS | Self::HOVER | Self::SLIDER | Self::TOOLTIP;

    /// Interests paint records anything in the hit index for, tested with one mask.
    const RECORDED: u16 = Self::POINTER | Self::DISABLED;

    /// Interests whose node paint records native content for.
    const NATIVE: u16 = Self::SLIDER | Self::SPLIT | Self::OUTLINE | Self::STEPPER | Self::CHEVRON;

    pub(super) fn new(props: &dekto_core::Props, slider: bool) -> Self {
        let flag = |set: bool, flag: u16| if set { flag } else { 0 };
        Self {
            flags: flag(props.press, Self::PRESS)
                // A drop target needs a region to resolve to, as a context-menu node and
                // a window-drag region do.
                | flag(
                    props.focusable.takes_focus()
                        || props.context_menu
                        || props.window_drag()
                        || props.drop.is_some()
                        || crate::overlay::hover_relevant(props),
                    Self::HOVER,
                )
                | flag(slider, Self::SLIDER)
                | flag(
                    props
                        .accessibility
                        .as_ref()
                        .is_some_and(|declaration| declaration.tooltip.is_some()),
                    Self::TOOLTIP,
                )
                | flag(declares_disabled(props), Self::DISABLED)
                | flag(props.split.is_some(), Self::SPLIT)
                | flag(
                    props
                        .outline_row
                        .is_some_and(dekto_core::OutlineRow::expandable),
                    Self::OUTLINE,
                )
                | flag(props.chevron.is_some(), Self::CHEVRON),
        }
    }

    #[inline]
    pub(super) fn press(self) -> bool {
        self.flags & Self::PRESS != 0
    }

    #[inline]
    pub(super) fn hover(self) -> bool {
        self.flags & Self::HOVER != 0
    }

    #[inline]
    pub(super) fn slider(self) -> bool {
        self.flags & Self::SLIDER != 0
    }

    #[inline]
    pub(super) fn tooltip(self) -> bool {
        self.flags & Self::TOOLTIP != 0
    }

    /// Whether the node declares a split. Takes no hit region of its own.
    #[inline]
    pub(super) fn split(self) -> bool {
        self.flags & Self::SPLIT != 0
    }

    /// Whether the node is an expandable outline row. Takes no hit region of its own.
    #[inline]
    pub(super) fn outline(self) -> bool {
        self.flags & Self::OUTLINE != 0
    }

    /// The same interest for a Stepper leaf, whose arrows paint records.
    #[must_use]
    pub(super) fn with_stepper(self) -> Self {
        Self {
            flags: self.flags | Self::STEPPER,
        }
    }

    /// Whether the node is a Stepper. Takes no hit region of its own.
    #[inline]
    pub(super) fn stepper(self) -> bool {
        self.flags & Self::STEPPER != 0
    }

    /// Whether the View declares a chevron. Takes no hit region of its own.
    #[inline]
    pub(super) fn chevron(self) -> bool {
        self.flags & Self::CHEVRON != 0
    }

    /// Whether the node's accessibility state is `disabled`. Takes no hit region.
    #[inline]
    pub(super) fn disabled(self) -> bool {
        self.flags & Self::DISABLED != 0
    }

    /// The same interest with the disabled flag read from `props`, for a commit that
    /// changed the accessibility declaration without refreshing the rest.
    #[must_use]
    pub(super) fn with_disabled_from(self, props: &dekto_core::Props) -> Self {
        let flags = self.flags & !Self::DISABLED;
        Self {
            flags: if declares_disabled(props) {
                flags | Self::DISABLED
            } else {
                flags
            },
        }
    }

    /// Tooltip and context-menu interest take hover without taking presses.
    #[inline]
    pub(super) fn any(self) -> bool {
        self.flags & Self::POINTER != 0
    }

    /// Whether paint records the node in the hit index at all: a hit region or a
    /// window-drag blocker. One mask test, so nodes with neither pay one branch.
    #[inline]
    pub(super) fn recorded(self) -> bool {
        self.flags & Self::RECORDED != 0
    }

    /// Whether paint records native content for the node: a slider, a split, an
    /// expandable outline row, a stepper or a chevron.
    #[inline]
    pub(super) fn native(self) -> bool {
        self.flags & Self::NATIVE != 0
    }
}

/// Whether `props` declare the accessibility state `disabled`.
pub(super) fn declares_disabled(props: &dekto_core::Props) -> bool {
    props
        .accessibility
        .as_ref()
        .is_some_and(|declaration| declaration.state.disabled)
}

/// A leaf whose editing Dekto implements natively: a `TextInput` edits text, a Slider
/// and a Stepper edit a number, and carry their declarations for the modules that edit
/// them. Each owns the keys and the press that edit it, so a menu or group keeps their
/// keys, Enter and Space do not activate them, and a press on one never moves the window.
#[derive(Clone, Copy)]
pub(super) enum NativeLeaf<'node> {
    Input,
    Slider(&'node dekto_core::SliderProps),
    Stepper(&'node dekto_core::StepperProps),
}

impl<'node> NativeLeaf<'node> {
    /// The Slider declaration, `None` for the other leaves.
    pub(super) fn slider(self) -> Option<&'node dekto_core::SliderProps> {
        match self {
            Self::Slider(slider) => Some(slider),
            Self::Input | Self::Stepper(_) => None,
        }
    }

    /// The Stepper declaration, `None` for the other leaves.
    pub(super) fn stepper(self) -> Option<&'node dekto_core::StepperProps> {
        match self {
            Self::Stepper(stepper) => Some(stepper),
            Self::Input | Self::Slider(_) => None,
        }
    }
}

/// The native editing leaf `node` is, or `None` for every other node. The match names
/// every kind, so a new kind must decide here whether it is one.
// `#[inline]` gives each caller's codegen unit its own copy (PF-4): the accessibility
// summary walk and the press walks call it per node.
#[inline]
pub(super) fn native_leaf(node: dekto_core::NodeRef<'_>) -> Option<NativeLeaf<'_>> {
    use dekto_core::{Kind, NodeKind};
    match node.kind() {
        NodeKind::Element(Kind::TextInput(_)) => Some(NativeLeaf::Input),
        NodeKind::Element(Kind::Slider(slider)) => Some(NativeLeaf::Slider(slider)),
        NodeKind::Element(Kind::Stepper(stepper)) => Some(NativeLeaf::Stepper(stepper)),
        // Image and ActivityIndicator are leaves too, but they only display: no keys,
        // and a press on one reaches its pressable ancestors.
        NodeKind::Root
        | NodeKind::Element(
            Kind::View(_)
            | Kind::Text(_)
            | Kind::Raw(_)
            | Kind::Image(_)
            | Kind::ActivityIndicator(_),
        ) => None,
    }
}

/// What a declared accessibility role makes a node, the one table behind two views:
/// whether the node owns a press inside a list row ([`Self::owns_press`]), and whether
/// it is published as its own control ([`Self::published`]). The match names every
/// role, so a new role decides both here, and the enum makes a press owner that is not
/// published unrepresentable.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum RoleControl {
    /// Not a control: structure, text, containers, `progressbar` and `none`.
    Inert,
    /// A control a press activates or toggles: both views.
    Pressed,
    /// Published as a control, but a press on it still reaches its row. Only `textbox`:
    /// on a View it declares no native editing, so nothing takes the press there, and a
    /// real `TextInput` already owns its press by kind (`native_leaf`).
    Published,
}

impl RoleControl {
    /// The table entry of declared `role`.
    #[inline]
    pub(super) fn of(role: dekto_core::AccessibilityRole) -> Self {
        use dekto_core::AccessibilityRole;
        match role {
            AccessibilityRole::Button
            | AccessibilityRole::Link
            | AccessibilityRole::CheckBox
            | AccessibilityRole::Switch
            | AccessibilityRole::Radio
            | AccessibilityRole::Tab
            | AccessibilityRole::ComboBox
            | AccessibilityRole::MenuItem
            | AccessibilityRole::MenuItemCheckBox
            | AccessibilityRole::MenuItemRadio => Self::Pressed,
            AccessibilityRole::TextBox => Self::Published,
            // `searchbox` is valid only on a `TextInput` (core refuses it elsewhere),
            // which both views already count by kind.
            AccessibilityRole::SearchBox
            | AccessibilityRole::None
            | AccessibilityRole::Text
            | AccessibilityRole::Header
            | AccessibilityRole::Image
            | AccessibilityRole::RadioGroup
            | AccessibilityRole::TabList
            | AccessibilityRole::TabPanel
            | AccessibilityRole::List
            | AccessibilityRole::Menu
            | AccessibilityRole::Toolbar
            | AccessibilityRole::Alert
            | AccessibilityRole::Dialog
            | AccessibilityRole::AlertDialog
            | AccessibilityRole::ProgressBar
            | AccessibilityRole::Grid => Self::Inert,
        }
    }

    /// The list-selection view: a node declaring this role owns a primary press, so the
    /// row around it neither selects nor reorders (`list_selection::control`).
    #[inline]
    pub(super) fn owns_press(self) -> bool {
        matches!(self, Self::Pressed)
    }

    /// The accessibility view: a node declaring this role is published as its own
    /// control, so an enclosing row's summary leaves its content out
    /// (`a11y::lists::is_control`).
    #[inline]
    pub(super) fn published(self) -> bool {
        matches!(self, Self::Pressed | Self::Published)
    }
}

/// Bounds a node was painted with, stamped with the frame that painted it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Painted {
    pub(super) frame: u64,
    pub(super) bounds: Bounds<Pixels>,
    /// The frame before `frame` painted it too, so it was on screen when `frame` began.
    /// Fits the padding `frame` already forces, so it costs no node storage.
    pub(super) shown_before: bool,
}

/// Deduplication marks for work collected while one commit is processed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent pending-work marks, not states of one machine"
)]
pub(super) struct Marks {
    /// Queued for style conversion at the next frame.
    pub(super) style: bool,
    /// Queued for a child-list re-read in the current commit.
    pub(super) children: bool,
    /// Queued for a paragraph rebuild in the current commit.
    pub(super) paragraph: bool,
    /// Queued for percentage-growth propagation in the current commit.
    pub(super) growth: bool,
    /// Gained derived state in the current commit and was initialised in full.
    pub(super) fresh: bool,
    /// Loses derived state at the end of the current commit.
    pub(super) retire: bool,
}

pub(super) struct NodeState {
    pub(super) id: NodeId,
    pub(super) content: Content,
    pub(super) layout: LayoutNode,
    /// Layout parent (a `View` or the root); `None` for the root and detached subtrees.
    pub(super) parent: Option<Slot>,
    /// Visible children in paint order. Always empty for paragraphs.
    pub(super) children: Vec<Slot>,
    /// Percentage growth along the ancestor path, as `style::bounded_percentages` takes it.
    pub(super) growth: f64,
    /// Growth handed to children; meaningful for `View`s only.
    pub(super) child_growth: f64,
    /// Paint style of the effective style: the base style with any active overlays.
    pub(super) decoration: Decoration,
    pub(super) interest: Interest,
    pub(super) hidden: bool,
    /// Clips descendants' paint and hits to the padding box: `overflow: hidden` or any
    /// scroll axis. Always false for the root and paragraphs.
    pub(super) clips: bool,
    /// Native scroll offset of a `View` with scroll axes; dropped with the node. Boxed
    /// because few nodes scroll and the precise list variant would otherwise widen every
    /// node by 16 bytes.
    pub(super) scroll: Option<Box<ScrollState>>,
    /// Cached child-order check used by culled paint.
    pub(super) order: Option<Box<ChildOrder>>,
    pub(super) marks: Marks,
    pub(super) painted: Option<Painted>,
}

impl NodeState {
    pub(super) fn new(id: NodeId, content: Content, layout: LayoutNode) -> Self {
        Self {
            id,
            content,
            layout,
            parent: None,
            children: Vec::new(),
            growth: 1.0,
            child_growth: 1.0,
            decoration: Decoration::NONE,
            interest: Interest::default(),
            hidden: false,
            clips: false,
            scroll: None,
            order: None,
            marks: Marks::default(),
            painted: None,
        }
    }

    #[inline]
    pub(super) fn image_ref(&self) -> Option<&super::image::ImageState> {
        match &self.content {
            Content::Image(image) => Some(image),
            Content::Root | Content::View | Content::Paragraph(_) | Content::Input(_) => None,
        }
    }

    pub(super) fn image_mut(&mut self) -> Option<&mut super::image::ImageState> {
        match &mut self.content {
            Content::Image(image) => Some(image),
            Content::Root | Content::View | Content::Paragraph(_) | Content::Input(_) => None,
        }
    }

    #[cfg(test)]
    pub(super) fn paragraph_ref(&self) -> Option<&ParagraphState> {
        match &self.content {
            Content::Paragraph(paragraph) => Some(paragraph),
            Content::Root | Content::View | Content::Image(_) | Content::Input(_) => None,
        }
    }

    pub(super) fn input_ref(&self) -> Option<&InputState> {
        match &self.content {
            Content::Input(input) => Some(input),
            Content::Root | Content::View | Content::Image(_) | Content::Paragraph(_) => None,
        }
    }

    /// Records that layout now reads the style `node` declares, an input's frame included.
    pub(super) fn begin_restyle(&mut self, node: dekto_core::NodeRef<'_>) {
        self.marks.style = false;
        if let Some(input) = self.input_mut() {
            input.lay_out_frame(node);
        }
    }

    pub(super) fn input(&self) -> Option<&InputState> {
        match &self.content {
            Content::Input(input) => Some(input),
            Content::Root | Content::View | Content::Image(_) | Content::Paragraph(_) => None,
        }
    }

    pub(super) fn input_mut(&mut self) -> Option<&mut InputState> {
        match &mut self.content {
            Content::Input(input) => Some(input),
            Content::Root | Content::View | Content::Image(_) | Content::Paragraph(_) => None,
        }
    }

    pub(super) fn paragraph_mut(&mut self) -> Option<&mut ParagraphState> {
        match &mut self.content {
            Content::Paragraph(paragraph) => Some(paragraph),
            Content::Root | Content::View | Content::Image(_) | Content::Input(_) => None,
        }
    }

    /// The measure of a text leaf: a paragraph's shaped text or an input's line.
    pub(super) fn measure(
        &mut self,
        known: taffy::Size<Option<f32>>,
        available: taffy::Size<taffy::AvailableSpace>,
        scale: f32,
        text: &gpui::WindowTextSystem,
        counters: &mut super::Counters,
    ) -> taffy::Size<f32> {
        match &mut self.content {
            Content::Paragraph(paragraph) => {
                paragraph.measure(known, available, scale, text, counters)
            }
            Content::Input(input) => input.measure(known, available, scale, text, counters),
            Content::Root | Content::View | Content::Image(_) => {
                unreachable!("only text owners have leaves")
            }
        }
    }
}

struct Entry {
    generation: u32,
    state: Option<NodeState>,
}

/// Slots in `ids` and in every `NodeState` link always name occupied entries: links are
/// written only by the renderer, which frees a subtree whole and, before a commit frees
/// any, unlinks the nodes that commit takes out of their parents
/// (`Renderer::unlink_departed`). Generations distinguish reissued slots for tickets.
#[derive(Default)]
pub(super) struct Nodes {
    entries: Vec<Entry>,
    free: Vec<Slot>,
    ids: NodeMap<Slot>,
    /// The shadow of every occupied slot whose decoration flags one, and no other.
    shadows: shadow::Shadows,
}

impl Nodes {
    /// Makes room for `additional` more inserts, so they never grow storage. Reissued
    /// free slots need no new entry. Growth rounds the capacity up to a power of two, as
    /// doubling would: an exact fit would make the next insert copy every entry, and
    /// repeated calls stay linear.
    pub(super) fn reserve(&mut self, additional: usize) {
        let needed = self
            .entries
            .len()
            .saturating_add(additional.saturating_sub(self.free.len()));
        if needed > self.entries.capacity() {
            let capacity = needed.checked_next_power_of_two().unwrap_or(needed);
            self.entries.reserve_exact(capacity - self.entries.len());
        }
        self.ids.reserve(additional);
    }

    pub(super) fn insert(&mut self, state: NodeState) -> Slot {
        let id = state.id;
        let slot = if let Some(slot) = self.free.pop() {
            let entry = self.entry_mut(slot);
            debug_assert!(entry.state.is_none());
            entry.state = Some(state);
            slot
        } else {
            self.entries.push(Entry {
                generation: 0,
                state: Some(state),
            });
            Slot(self.entries.len() - 1)
        };
        let previous = self.ids.insert(id, slot);
        debug_assert!(previous.is_none(), "one derived state per identity");
        slot
    }

    pub(super) fn remove(&mut self, slot: Slot) -> NodeState {
        let entry = self.entry_mut(slot);
        // Wrapping is harmless: a ticket lives for at most one frame, far fewer reissues.
        entry.generation = entry.generation.wrapping_add(1);
        let Some(state) = entry.state.take() else {
            unreachable!("removed slot was occupied");
        };
        self.ids.remove(&state.id);
        self.free.push(slot);
        if state.decoration.shadow {
            self.shadows.set(slot, None);
        }
        state
    }

    /// Writes `slot`'s decoration and shadow from its effective `style`, with its
    /// colours out of `system`, and returns its decoration before and after.
    pub(super) fn decorate(
        &mut self,
        slot: Slot,
        style: &Style,
        system: &SystemColors,
    ) -> (Decoration, Decoration) {
        let shadow = style.shadow.as_ref().and_then(crate::style::shadow);
        let next = Decoration {
            shadow: shadow.is_some(),
            ..Decoration::of(style, system)
        };
        let state = self.get_mut(slot);
        let previous = std::mem::replace(&mut state.decoration, next);
        if previous.shadow || next.shadow {
            self.shadows.set(slot, shadow);
        }
        (previous, next)
    }

    /// `slot`'s drop shadow, present exactly while its decoration flags one.
    pub(super) fn shadow(&self, slot: Slot) -> Option<&gpui::BoxShadow> {
        self.shadows.get(slot)
    }

    /// How far past a clip a node can lie and still draw a shadow inside it, in logical
    /// points (`Shadows::reach`).
    pub(super) fn shadow_reach(&self) -> f32 {
        self.shadows.reach()
    }

    pub(super) fn slot(&self, id: NodeId) -> Option<Slot> {
        self.ids.get(&id).copied()
    }

    /// Whether `slot` holds a node. The split and table records, which name slots of their
    /// own, ask before they restyle one; a `NodeState` link never has to.
    pub(super) fn occupied(&self, slot: Slot) -> bool {
        self.entry(slot).state.is_some()
    }

    // These accessors run several times per painted node. `#[inline]` makes them
    // available to the paint loop in every codegen unit, not only in this module's.
    #[inline]
    pub(super) fn get(&self, slot: Slot) -> &NodeState {
        match &self.entry(slot).state {
            Some(state) => state,
            None => unreachable!("linked slot is occupied"),
        }
    }

    #[inline]
    pub(super) fn get_mut(&mut self, slot: Slot) -> &mut NodeState {
        match &mut self.entry_mut(slot).state {
            Some(state) => state,
            None => unreachable!("linked slot is occupied"),
        }
    }

    #[inline]
    pub(super) fn ticket(&self, slot: Slot) -> Ticket {
        Ticket {
            slot,
            generation: self.entry(slot).generation,
        }
    }

    /// The ticket's slot if it still holds the node it was issued for.
    pub(super) fn redeem(&self, ticket: Ticket) -> Option<Slot> {
        let entry = self.entry(ticket.slot);
        (entry.generation == ticket.generation && entry.state.is_some()).then_some(ticket.slot)
    }

    /// Every occupied slot, in storage order.
    pub(super) fn slots(&self) -> impl Iterator<Item = Slot> + '_ {
        self.entries
            .iter()
            .enumerate()
            .filter(|(_, entry)| entry.state.is_some())
            .map(|(index, _)| Slot(index))
    }

    #[cfg(test)]
    pub(super) fn len(&self) -> usize {
        self.ids.len()
    }

    #[expect(
        clippy::indexing_slicing,
        reason = "slots are created only by `insert` and never index past the entry vector"
    )]
    #[inline]
    fn entry(&self, slot: Slot) -> &Entry {
        debug_assert!(slot.0 < self.entries.len());
        &self.entries[slot.0]
    }

    #[expect(clippy::indexing_slicing, reason = "same invariant as `entry`")]
    #[inline]
    fn entry_mut(&mut self, slot: Slot) -> &mut Entry {
        debug_assert!(slot.0 < self.entries.len());
        &mut self.entries[slot.0]
    }
}

#[cfg(test)]
mod size_tests {
    use super::{Decoration, NodeState};

    #[test]
    fn node_state_size_stays_compact() {
        // v63's per-side widths, per-corner radii and border style grew it from 200.
        assert_eq!(size_of::<NodeState>(), 232);
        // v64's shadow flag adds 4; the shadow itself lives in `Nodes`.
        assert_eq!(size_of::<Decoration>(), 84);
    }
}

#[cfg(test)]
mod tests {
    use super::Interest;

    mod role_tests;

    #[test]
    fn a_split_declaration_is_native_paint_but_takes_no_hit_region() {
        let split = dekto_core::Props {
            view: dekto_core::ViewDeclarations {
                split: Some(dekto_core::Split::default()),
                ..dekto_core::ViewDeclarations::default()
            }
            .into(),
            ..dekto_core::Props::default()
        };
        let interest = Interest::new(&split, false);
        assert!(interest.split() && interest.native());
        assert!(!interest.any() && !interest.press() && !interest.hover());
        assert!(!interest.slider() && !interest.tooltip());

        let slider = Interest::new(&dekto_core::Props::default(), true);
        assert!(slider.slider() && slider.native() && slider.any());
        assert!(!slider.split());

        let plain = Interest::new(&dekto_core::Props::default(), false);
        assert_eq!(plain, Interest::default());
        assert!(!plain.native() && !plain.any());
    }

    #[test]
    fn a_chevron_declaration_is_native_paint_but_takes_no_hit_region() {
        let props = dekto_core::Props {
            view: dekto_core::ViewDeclarations {
                chevron: Some(dekto_core::Chevron {
                    direction: dekto_core::ChevronDirection::Down,
                    color: dekto_core::Color {
                        r: 0,
                        g: 0,
                        b: 0,
                        a: 255,
                    }
                    .into(),
                    inactive_color: None,
                }),
                ..dekto_core::ViewDeclarations::default()
            }
            .into(),
            ..dekto_core::Props::default()
        };
        let interest = Interest::new(&props, false);
        assert!(interest.chevron() && interest.native());
        assert!(!interest.any() && !interest.recorded() && !interest.split());
        assert!(!interest.stepper() && !interest.outline() && !interest.slider());
        assert!(!Interest::new(&dekto_core::Props::default(), false).chevron());
    }

    #[test]
    fn only_an_expandable_outline_row_is_native_paint_and_none_takes_a_hit_region()
    -> Result<(), dekto_core::ValueError> {
        let row = |expandable: bool| -> Result<Interest, dekto_core::ValueError> {
            let props = dekto_core::Props {
                view: dekto_core::ViewDeclarations {
                    outline_row: Some(dekto_core::OutlineRow::new(3, expandable, false)?),
                    ..dekto_core::ViewDeclarations::default()
                }
                .into(),
                ..dekto_core::Props::default()
            };
            Ok(Interest::new(&props, false))
        };
        let branch = row(true)?;
        assert!(branch.outline() && branch.native());
        assert!(!branch.any() && !branch.split() && !branch.slider());
        let leaf = row(false)?;
        assert_eq!(leaf, Interest::default());
        Ok(())
    }

    #[test]
    fn a_stepper_is_native_paint_and_takes_no_hit_region_of_its_own() {
        let bare = Interest::new(&dekto_core::Props::default(), false).with_stepper();
        assert!(bare.stepper() && bare.native());
        assert!(!bare.any() && !bare.slider() && !bare.split() && !bare.outline());
        let focusable = dekto_core::Props {
            focusable: true.into(),
            ..dekto_core::Props::default()
        };
        let stepper = Interest::new(&focusable, false).with_stepper();
        assert!(stepper.stepper() && stepper.hover() && stepper.any());
        assert!(!Interest::new(&focusable, false).stepper());
    }

    #[test]
    fn a_disabled_state_is_recorded_but_takes_no_hit_region() {
        let disabled = dekto_core::Props {
            accessibility: Some(Box::new(dekto_core::Accessibility {
                state: dekto_core::AccessibilityState {
                    disabled: true,
                    ..dekto_core::AccessibilityState::default()
                },
                ..dekto_core::Accessibility::default()
            })),
            ..dekto_core::Props::default()
        };
        let interest = Interest::new(&disabled, false);
        assert!(interest.disabled() && interest.recorded());
        assert!(!interest.any() && !interest.press() && !interest.hover());
        assert!(!interest.native() && !interest.tooltip());

        let plain = dekto_core::Props::default();
        assert!(!Interest::new(&plain, false).recorded());
        // The accessibility-only refresh sets and clears the flag alone.
        let pressable = dekto_core::Props {
            press: true,
            ..dekto_core::Props::default()
        };
        let enabled = Interest::new(&pressable, false);
        let flipped = enabled.with_disabled_from(&disabled);
        assert!(flipped.disabled() && flipped.press());
        assert_eq!(flipped.with_disabled_from(&plain), enabled);
    }
}

/// Only nodes declaring `selected_style` occupy this side table. Row ownership and
/// ancestor paths are rebuilt on commits touching the row, never during paint.
#[derive(Default)]
pub(super) struct SelectionStyles {
    /// Keyed by the row: a list row, or a cell (direct child) of a focus group.
    pub(super) rows: NodeMap<SelectionRow>,
    pub(super) active: NodeSet,
    pub(super) observed: HashMap<RowOwner, SelectionStamp>,
    pub(super) owners: std::collections::BTreeSet<RowOwner>,
    /// Some commit has declared `selected_style`. Until then commits skip ownership
    /// entirely, so a tree that never declares it pays one flag test per change.
    pub(super) declared: bool,
    /// Rows with overlays that the commit being applied moved here from another window,
    /// for it to build once its tree and lists are in place: its changes name only the
    /// root of what moved.
    pub(super) adopted: NodeSet,
}

/// What decides whether a row's `selected_style` overlays apply (protocol v49).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(super) enum RowOwner {
    /// The row is a row of this selectable list: it applies while the list's selection
    /// holds the row and the list is emphasized.
    List(NodeId),
    /// The row is a cell of this focus group: it applies while the cell declares
    /// accessibility `selected` and the group holds focus in the key window.
    Group(NodeId),
}

impl RowOwner {
    pub(super) const fn id(self) -> NodeId {
        match self {
            Self::List(id) | Self::Group(id) => id,
        }
    }
}

pub(super) struct SelectionRow {
    pub(super) owner: RowOwner,
    pub(super) nodes: Vec<SelectedNode>,
    pub(super) selected: bool,
}

pub(super) struct SelectedNode {
    pub(super) id: NodeId,
    pub(super) ancestors: Vec<NodeId>,
    pub(super) style: dekto_core::Style,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct SelectionStamp {
    pub(super) revision: u64,
    pub(super) rows_revision: u64,
    pub(super) emphasized: bool,
}
