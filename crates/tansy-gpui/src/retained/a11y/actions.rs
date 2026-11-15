//! Assistive-technology action requests on published nodes.
//!
//! GPUI queues a platform request on an unbounded channel and runs the listener for
//! its target from a later foreground task, so any number of commits can land between
//! the frame that published a node and the request. Every request therefore
//! re-resolves its target against the current tree and is a no-op when the target no
//! longer qualifies. Listeners only queue native events; delivery to JS happens after
//! the surface lease ends, through the same callback as keyboard and pointer events.
use super::super::{
    Renderer,
    focus::can_focus,
    list_logical::LogicalRow,
    props, role,
    slider::{Adjustment, Direction},
    split::{DIVIDER_STEP, DividerIndex, DividerMove},
};
use gpui::accesskit::{self, Action, ActionData, Node};
use tansy_core::{
    DisclosureAction, Event, EventKind, Kind, NodeId, NodeKind, Props, SliderProps, Tree,
};

/// A semantic identity and delayed action destination. Placeholder and divider keys
/// each have a separate hash domain from all core ids and from each other, and retain
/// no per-row or per-divider storage.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ActionTarget {
    /// A live core node, revalidated when the request runs.
    Node(NodeId),
    /// An arithmetic row with no core node.
    Placeholder { list: NodeId, row: LogicalRow },
    /// The `index`th divider of a split View, which has no core node.
    Divider { split: NodeId, index: DividerIndex },
}

impl std::hash::Hash for ActionTarget {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        match self {
            Self::Node(id) => id.get().hash(state),
            Self::Placeholder { list, row } => {
                // Core ids never exceed MAX_ID; this domain cannot be a core key.
                u64::MAX.hash(state);
                list.get().hash(state);
                row.hash(state);
            }
            Self::Divider { split, index } => {
                // A second domain marker below MAX_ID's range, distinct from rows'.
                (u64::MAX - 1).hash(state);
                split.get().hash(state);
                index.hash(state);
            }
        }
    }
}

impl From<NodeId> for ActionTarget {
    fn from(id: NodeId) -> Self {
        Self::Node(id)
    }
}

#[cfg(any(test, feature = "test-support"))]
impl ActionTarget {
    /// The placeholder target for logical row `row` of `list`, for tests outside the
    /// renderer, which cannot name the logical-row index.
    pub(crate) fn placeholder(list: NodeId, row: u32) -> Self {
        Self::Placeholder {
            list,
            row: LogicalRow(row),
        }
    }

    /// The target of divider `index` of `split`, for tests outside the renderer.
    #[cfg(test)]
    pub(crate) fn divider(split: NodeId, index: u16) -> Self {
        Self::Divider {
            split,
            index: DividerIndex(index),
        }
    }

    /// Identity mapping used only by headless snapshots without GPUI's namespace.
    #[cfg(test)]
    pub(super) fn get(self) -> u64 {
        use std::hash::{Hash, Hasher};
        match self {
            Self::Node(id) => id.get(),
            Self::Placeholder { .. } | Self::Divider { .. } => {
                let mut hasher = std::hash::DefaultHasher::new();
                self.hash(&mut hasher);
                hasher.finish()
            }
        }
    }
}

/// A platform accessibility request Tansy handles natively. `Copy`, so a listener
/// closure owns its request without allocating.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum AccessibilityAction {
    /// `AccessKit`'s default action: activation, or focusing a text field.
    Click,
    /// Move Tansy focus to the node, as keyboard traversal does.
    Focus,
    /// Clear Tansy focus while the surface keeps GPUI focus.
    Blur,
    /// Reveal the node in every scroll ancestor without moving focus.
    ScrollIntoView,
    /// Raise a Slider or Stepper by one native step.
    Increment,
    /// Lower a Slider or Stepper by one native step.
    Decrement,
    /// Move a slider to this value, clamped and snapped by core.
    SetValue(f64),
    /// Ask for a context menu at the node, as a secondary press does.
    ShowContextMenu,
    /// Ask JS to expand an expandable outline row, as an ordered `disclosure` intent.
    Expand,
    /// Ask JS to collapse an expandable outline row, as an ordered `disclosure` intent.
    Collapse,
}

impl AccessibilityAction {
    /// The request a platform `action` with `data` makes, or `None` for a combination
    /// Tansy does not handle: `SetValue` needs `ActionData::NumericValue` (macOS also
    /// sends string values, which a slider ignores). Other actions ignore their data.
    pub(crate) fn request(action: Action, data: Option<&ActionData>) -> Option<Self> {
        Some(match (action, data) {
            (Action::Click, _) => Self::Click,
            (Action::Focus, _) => Self::Focus,
            (Action::Blur, _) => Self::Blur,
            (Action::ScrollIntoView, _) => Self::ScrollIntoView,
            (Action::Increment, _) => Self::Increment,
            (Action::Decrement, _) => Self::Decrement,
            (Action::SetValue, Some(&ActionData::NumericValue(value))) => Self::SetValue(value),
            (Action::ShowContextMenu, _) => Self::ShowContextMenu,
            (Action::Expand, _) => Self::Expand,
            (Action::Collapse, _) => Self::Collapse,
            _ => return None,
        })
    }
}

/// The actions one published node advertises, fixed when its frame was built.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
// One independent flag per advertised action group, each read once by `listened`.
#[allow(clippy::struct_excessive_bools)]
pub(crate) struct Actions {
    click: bool,
    focus: bool,
    scroll_into_view: bool,
    /// Increment, Decrement and `SetValue`, on a slider that is not disabled.
    adjust: bool,
    /// Increment and Decrement only, on an enabled Stepper.
    stepper_adjust: bool,
    /// `ShowContextMenu`, where the node declares `context_menu`.
    context_menu: bool,
    /// Expand and Collapse, on a mounted expandable row of an outline list.
    disclose: bool,
}

impl Actions {
    /// Click where the node is pressable or a `TextInput` (`input`), Focus where it
    /// can hold focus, `ScrollIntoView` where some ancestor scrolls (a list included),
    /// `ShowContextMenu` where it declares `context_menu`.
    pub(super) fn of(
        input: bool,
        properties: Option<&Props>,
        focusable: bool,
        scrolled: bool,
    ) -> Self {
        Self {
            click: input || properties.is_some_and(|props| props.press),
            focus: focusable,
            scroll_into_view: scrolled,
            adjust: false,
            stepper_adjust: false,
            context_menu: properties.is_some_and(|props| props.context_menu),
            disclose: false,
        }
    }

    /// The actions of a split divider: Increment, Decrement and `SetValue` only.
    /// Dividers are not focus stops, as in `AppKit`.
    pub(super) fn divider() -> Self {
        Self {
            adjust: true,
            ..Self::default()
        }
    }

    /// These actions on a Slider declared as `slider`: no Click, since no activation
    /// adjusts it, and Increment, Decrement and `SetValue` unless it is disabled.
    pub(super) fn on_slider(self, slider: &SliderProps) -> Self {
        Self {
            click: false,
            adjust: !slider.disabled,
            ..self
        }
    }

    /// A Stepper serves discrete numeric steps, never activation or value replacement.
    pub(super) fn on_stepper(self, stepper: &tansy_core::StepperProps) -> Self {
        Self {
            click: false,
            adjust: false,
            stepper_adjust: !stepper.disabled,
            ..self
        }
    }

    /// These actions with Click added where the node is an item row of a selectable
    /// list (`selects`), which a Click selects as a plain click does. `VoiceOver`'s
    /// select and pick send Click only to a clickable, selectable item.
    pub(super) fn selects(self, selects: bool) -> Self {
        Self {
            click: self.click || selects,
            ..self
        }
    }

    /// These actions with Expand and Collapse added where the node is a mounted row
    /// of an outline list that declares itself expandable (`discloses`). A leaf and
    /// a placeholder, whose structure native does not know, never get them.
    pub(super) fn discloses(self, discloses: bool) -> Self {
        Self {
            disclose: self.disclose || discloses,
            ..self
        }
    }

    /// These actions on a node without layout (in a list row outside the realized
    /// window): no `ShowContextMenu`, which posts at a box painted in the latest frame
    /// and so would be advertised yet always refused. A constant-time flag change, so
    /// `of` stays free of any walk.
    pub(super) fn unpainted(self) -> Self {
        Self {
            context_menu: false,
            ..self
        }
    }

    /// Adds the advertised actions to `node`. `AccessKit` treats a node as clickable or
    /// focusable only when it advertises the action, macOS offers
    /// `AXScrollToVisible` only where `ScrollIntoView` is supported, and
    /// `AXIncrement`, `AXDecrement` and a settable value only where the matching
    /// action is.
    pub(super) fn advertise(self, node: &mut Node) {
        for action in self.listened() {
            if action != Action::Blur {
                node.add_action(action);
            }
        }
    }

    /// Every action a listener is registered for. Blur is listened on every published
    /// node but never advertised: GPUI's fallback for an unhandled Blur blurs the
    /// whole window, which would end keyboard input to the surface.
    fn listened(self) -> impl Iterator<Item = Action> {
        [
            (self.click, Action::Click),
            (self.focus, Action::Focus),
            (self.scroll_into_view, Action::ScrollIntoView),
            (self.adjust || self.stepper_adjust, Action::Increment),
            (self.adjust || self.stepper_adjust, Action::Decrement),
            (self.adjust, Action::SetValue),
            (self.context_menu, Action::ShowContextMenu),
            (self.disclose, Action::Expand),
            (self.disclose, Action::Collapse),
            (true, Action::Blur),
        ]
        .into_iter()
        .filter_map(|(listened, action)| listened.then_some(action))
    }
}

/// One published node, as paint needs it to register listeners.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Target {
    pub(super) node: accesskit::NodeId,
    pub(super) id: ActionTarget,
    pub(super) actions: Actions,
}

impl Target {
    /// The platform node, platform action and Tansy node of every listener this
    /// target needs. The listener turns the request's data into an
    /// `AccessibilityAction` with `AccessibilityAction::request`.
    pub(crate) fn listeners(
        self,
    ) -> impl Iterator<Item = (accesskit::NodeId, Action, ActionTarget)> {
        self.actions
            .listened()
            // Consume unsolicited activation/focus requests too: GPUI's unhandled
            // Click fallback synthesizes pointer input at a synthetic node's box, which
            // on a divider would start a drag. A selectable placeholder already listens
            // for Click.
            .chain(
                [Action::Click, Action::Focus]
                    .into_iter()
                    .filter(move |&action| {
                        !(matches!(self.id, ActionTarget::Node(_))
                            || (action == Action::Click && self.actions.click))
                    }),
            )
            .map(move |action| (self.node, action, self.id))
    }
}

impl Renderer {
    /// Records the listeners paint registers for `targets`.
    pub(crate) fn count_a11y_listeners(&mut self, targets: &[Target]) {
        let listeners: usize = targets
            .iter()
            .map(|target| target.listeners().count())
            .sum();
        self.counters.a11y_listeners += u64::try_from(listeners).unwrap_or(u64::MAX);
    }

    /// Performs `action` on `target` if it still qualifies now. Returns whether any
    /// state changed or an event was queued; the caller then requests a frame and
    /// delivers `focus_events` after its lease.
    ///
    /// A target qualifies when it is live, has derived state (not inline text), is
    /// attached under this surface's root with no display-hidden or
    /// accessibility-hidden ancestor (itself included), is in the active modal scope,
    /// and is not in a list row the
    /// list cannot lay out (beyond the content cap or in an empty viewport). Click
    /// additionally needs `press` or a `TextInput` and no numeric control, and focuses a
    /// focusable target before its press (see `accessibility_click`); Focus needs a
    /// focusable node; Increment and Decrement need a Slider or Stepper, and
    /// `SetValue` needs a Slider. Core refuses disabled numeric edits; these actions
    /// post only `value_change`.
    /// `ShowContextMenu` needs `context_menu` and a box painted in the latest frame,
    /// and posts only `context_menu` at that box's bottom-left corner. Expand and
    /// Collapse need a direct row of an outline list that declares itself
    /// expandable, and post only one non-recursive `disclosure` intent (see
    /// `accessibility_disclose`); a placeholder never takes them. Blur only
    /// clears: it acts when `target` is the focus target or the surface root (the host
    /// node's request), whatever the target's state. A divider takes only Increment,
    /// Decrement (`DIVIDER_STEP` points toward the end or the start) and `SetValue`,
    /// when its split qualifies as a node target would; `adjust_divider` revalidates
    /// the divider itself and moves it without collapsing either pane.
    pub(crate) fn accessibility_action(
        &mut self,
        tree: &mut Tree,
        target: impl Into<ActionTarget>,
        action: AccessibilityAction,
    ) -> bool {
        let target = match target.into() {
            ActionTarget::Node(target) => target,
            ActionTarget::Placeholder { list, row } => {
                if !self.in_focus_scope(tree, list)
                    || !self.revealable(tree, list)
                    || accessibility_hidden(tree, list)
                {
                    return false;
                }
                if action == AccessibilityAction::Click {
                    return self.select_placeholder(tree, list, row);
                }
                if action != AccessibilityAction::ScrollIntoView {
                    return false;
                }
                if let Some((slot, pin)) = self.pinned_placeholder(list, row) {
                    self.reveal_accessibility_pin(tree, slot, pin);
                    return true;
                }
                return self.reveal_placeholder(tree, list, row);
            }
            ActionTarget::Divider { split, index } => {
                let request = match action {
                    AccessibilityAction::Increment => DividerMove::By(DIVIDER_STEP),
                    AccessibilityAction::Decrement => DividerMove::By(-DIVIDER_STEP),
                    AccessibilityAction::SetValue(position) => DividerMove::To(position),
                    // Dividers take no focus, activation, reveal or context menu.
                    _ => return false,
                };
                return self.actionable(tree, split)
                    && self.adjust_divider(tree, split, index, request);
            }
        };
        match action {
            AccessibilityAction::Blur => self.accessibility_blur(tree, target),
            AccessibilityAction::Click => {
                if !self.actionable(tree, target) {
                    return false;
                }
                // A pointer selects on press-down and presses on release.
                let selected = self.select_row(tree, target);
                self.accessibility_click(tree, target) || selected
            }
            AccessibilityAction::Focus => {
                let focusable =
                    self.actionable(tree, target) && tree.get(target).is_some_and(can_focus);
                if focusable {
                    self.focus_and_reveal(tree, target);
                }
                focusable
            }
            AccessibilityAction::ScrollIntoView => {
                let revealed = self.actionable(tree, target);
                if revealed && !self.accessibility_pinned(tree, target) {
                    self.focus.reveal = Some(target);
                }
                revealed
            }
            AccessibilityAction::Increment => {
                self.accessibility_adjust(tree, target, Adjustment::Step(Direction::Increase))
            }
            AccessibilityAction::Decrement => {
                self.accessibility_adjust(tree, target, Adjustment::Step(Direction::Decrease))
            }
            AccessibilityAction::SetValue(value) => {
                self.accessibility_adjust(tree, target, Adjustment::To(value))
            }
            AccessibilityAction::ShowContextMenu => {
                self.actionable(tree, target) && self.context_menu_at_box(tree, target)
            }
            AccessibilityAction::Expand => {
                self.actionable(tree, target)
                    && self.accessibility_disclose(tree, target, DisclosureAction::Expand)
            }
            AccessibilityAction::Collapse => {
                self.actionable(tree, target)
                    && self.accessibility_disclose(tree, target, DisclosureAction::Collapse)
            }
        }
    }

    /// The current pin already occupies its displayed box; revealing its natural
    /// row would jump away from the section the user is reading.
    fn accessibility_pinned(&mut self, tree: &Tree, target: NodeId) -> bool {
        let mut child = tree.get(target);
        while let Some(node) = child {
            let Some(parent) = node.parent() else {
                return false;
            };
            if let Some(pin) = self
                .list_indices
                .get(&parent.id())
                .and_then(super::super::list::RowIndex::sticky_placement)
                .filter(|pin| pin.node == Some(node.id()))
            {
                let slot = self
                    .nodes
                    .slot(parent.id())
                    .unwrap_or_else(|| unreachable!("displayed list is realized"));
                self.reveal_accessibility_pin(tree, slot, pin);
                return true;
            }
            child = Some(parent);
        }
        false
    }

    /// Reveal the displayed occupied box in outer scrollers, excluding its owner.
    fn reveal_accessibility_pin(
        &mut self,
        tree: &Tree,
        slot: super::super::nodes::Slot,
        pin: super::super::list_sticky::StickyPlacement,
    ) {
        let state = self.nodes.get(slot);
        let border = self.layout.border(state.layout);
        let padding = self.layout.padding(state.layout);
        let scale = f64::from(self.scale.unwrap_or(1.0));
        // Ordinary outer scrolling changes presentation without a core revision.
        self.a11y_dirty = true;
        self.reveal_rect(
            tree,
            slot,
            super::super::focus::RevealRect {
                left: f64::from(border.left + padding.left) / scale + pin.occupied.x,
                top: f64::from(border.top + padding.top) / scale + pin.occupied.y,
                width: pin.occupied.width,
                height: pin.occupied.height,
            },
        );
    }

    fn accessibility_adjust(
        &mut self,
        tree: &mut Tree,
        target: NodeId,
        adjustment: Adjustment,
    ) -> bool {
        if !self.actionable(tree, target) {
            return false;
        }
        if matches!(
            tree.get(target).map(tansy_core::NodeRef::kind),
            Some(NodeKind::Element(Kind::Stepper(_)))
        ) {
            let direction = match adjustment {
                Adjustment::Step(Direction::Increase) => tansy_core::StepperDirection::Increment,
                Adjustment::Step(Direction::Decrease) => tansy_core::StepperDirection::Decrement,
                _ => return false,
            };
            return self
                .adjust_stepper(tree, target, direction)
                .is_some_and(tansy_core::StepperAdjust::changed);
        }
        self.adjust_slider(tree, target, adjustment)
    }

    fn accessibility_blur(&mut self, tree: &Tree, target: NodeId) -> bool {
        let root = self.nodes.get(self.root).id;
        let blurred =
            self.focus.target.is_some() && (self.focus.target == Some(target) || target == root);
        if blurred {
            self.change_focus(tree, None, false);
        }
        blurred
    }

    /// Click on an actionable `target`: a focusable `TextInput` takes keyboard-visible
    /// focus first; any other focusable pressable node takes focus exactly as a
    /// pointer press on it would (one blur/focus pair, no focus-visible, no reveal).
    /// A pressable node then gets exactly one press, behind every event already
    /// queued, so JS sees the focus move before the press. A non-focusable pressable
    /// node leaves focus where it is.
    fn accessibility_click(&mut self, tree: &Tree, target: NodeId) -> bool {
        let Some(node) = tree.get(target) else {
            unreachable!("an actionable target is live");
        };
        let input = matches!(node.kind(), NodeKind::Element(Kind::TextInput(_)));
        let numeric = matches!(
            node.kind(),
            NodeKind::Element(Kind::Slider(_) | Kind::Stepper(_))
        );
        let press = !numeric && props(node).is_some_and(|props| props.press);
        // `actionable` established shown and in scope, so this is pointer eligibility.
        let focusable = can_focus(node);
        debug_assert!(!focusable || self.eligible(tree, target));
        let focus = input && focusable;
        if focus {
            self.focus_and_reveal(tree, target);
        } else if press && focusable {
            // A popover this press opens records the focus target as the node its
            // close returns to, so focus must already be here, as after press-down.
            self.pointer_focus(tree, Some(target));
        }
        if press {
            self.focus.post(Event {
                node: target,
                kind: EventKind::Press,
            });
        }
        focus || press
    }

    /// Click on actionable `target` when it is a shown item row of a selectable list:
    /// a plain click on it. Returns whether focus, selection or an event changed.
    fn select_row(&mut self, tree: &mut Tree, target: NodeId) -> bool {
        let Some(list) = tree
            .get(target)
            .and_then(tansy_core::NodeRef::parent)
            .map(tansy_core::NodeRef::id)
            .filter(|&list| tree.list_selection(list).is_some())
        else {
            return false;
        };
        let Some(row) = self.list_row_index(list, target) else {
            unreachable!("a selectable list indexes every direct row");
        };
        if !self.selectable_row(tree, list, LogicalRow(row)) {
            return false;
        }
        self.plain_select(tree, list, target, row)
    }

    /// Click on unmounted logical `row` of `list`, which the caller found in focus
    /// scope, shown and not accessibility-hidden: a plain click on a shown item row.
    /// The request names the row space of the frame that published it; like a
    /// placeholder's `ScrollIntoView`, it cannot tell whether a later commit moved
    /// rows under that index.
    fn select_placeholder(&mut self, tree: &mut Tree, list: NodeId, row: LogicalRow) -> bool {
        let shown = self
            .windowed_lists
            .get(&list)
            .is_some_and(|state| state.rows.row_info(row).is_ok_and(|info| info.visible));
        tree.list_selection(list).is_some()
            && shown
            && self.selectable_row(tree, list, row)
            && self.plain_select(tree, list, list, row.0)
    }

    /// Whether logical `row` of selectable `list` is an item row (headers and
    /// decorations are never selected) inside the current row space.
    fn selectable_row(&self, tree: &Tree, list: NodeId, row: LogicalRow) -> bool {
        let inside = tree
            .list_rows(list)
            .is_some_and(|rows| row.0 < rows.count());
        inside
            && self
                .list_indices
                .get(&list)
                .and_then(|index| index.sticky.as_ref())
                .is_none_or(|sticky| sticky.index.kind(row) == tansy_core::ListRowKind::Item)
    }

    /// The plain click on logical `row` of selectable `list` hit at `hit` (the row,
    /// or the list for an unmounted row): focus moves as a pointer press moves it,
    /// but only when the hit or an ancestor up to the list can take focus, so an
    /// assistive Click never clears focus; then the row alone is selected, with the
    /// anchor and cursor on it, and `selection_change` (`sync: false`) is posted
    /// after any focus events. This is the native selection entry point a Click
    /// shares with pointer selection: one `Tree::select_rows` and one snapshot.
    fn plain_select(&mut self, tree: &mut Tree, list: NodeId, hit: NodeId, row: u32) -> bool {
        let previous = self.focus.target;
        let focusable = std::iter::successors(tree.get(hit), |node| {
            (node.id() != list).then(|| node.parent()).flatten()
        })
        .any(|node| self.eligible(tree, node.id()));
        if focusable {
            self.pointer_focus(tree, Some(hit));
        }
        let range = tansy_core::SelectionRange {
            start: row,
            count: 1,
        };
        let selected = self.replace_selection(tree, list, vec![range], Some(row), Some(row));
        selected || self.focus.target != previous
    }

    /// Keyboard-visible focus on `target`, revealed in the next layout, exactly as
    /// Tab moves it.
    fn focus_and_reveal(&mut self, tree: &Tree, target: NodeId) {
        self.change_focus(tree, Some(target), true);
        self.focus.reveal = Some(target);
    }

    /// Whether an action may address `target` now; see `accessibility_action`.
    fn actionable(&self, tree: &Tree, target: NodeId) -> bool {
        self.in_focus_scope(tree, target)
            && self.revealable(tree, target)
            && !accessibility_hidden(tree, target)
            && !self.focus_unreachable(tree, target)
    }

    /// Whether `target` can be a reveal target: live, with derived state, attached and
    /// shown. Such a node owns layout after the next frame's list pass unless a list
    /// cannot lay out its row, which the reveal itself checks.
    pub(in crate::retained) fn revealable(&self, tree: &Tree, target: NodeId) -> bool {
        tree.get(target)
            .is_some_and(|node| role(node).is_some() && !matches!(node.kind(), NodeKind::Root))
            && self.shown(tree, target)
    }
}

/// Whether `target` or an ancestor declares `accessibility.hidden`.
fn accessibility_hidden(tree: &Tree, target: NodeId) -> bool {
    std::iter::successors(tree.get(target), |node| node.parent()).any(|node| {
        props(node)
            .and_then(|props| props.accessibility.as_deref())
            .is_some_and(|declaration| declaration.hidden)
    })
}

#[cfg(test)]
impl Renderer {
    /// The current focus target, for checking actions against keyboard focus.
    pub(crate) fn focus_target(&self) -> Option<NodeId> {
        self.focus.target
    }

    /// Whether the focus ring would be drawn on `id` now.
    pub(crate) fn focus_ring_on(&self, id: NodeId) -> bool {
        self.focus.shows_ring_on(id)
    }
}

#[cfg(test)]
mod tests {
    use super::super::{SharedSnapshot, Snapshot, tests as fixtures};
    use super::*;
    use gpui::Bounds;

    /// Two published nodes: a pressable focusable Button and a plain focusable Group.
    fn published() -> (Tree, Renderer) {
        let mut ops = fixtures::create(
            65_536,
            Kind::View(Props {
                press: true,
                focusable: true,
                ..Props::default()
            }),
            0,
        );
        ops.extend(fixtures::create(
            65_537,
            Kind::View(Props {
                focusable: true,
                ..Props::default()
            }),
            0,
        ));
        let tree = fixtures::tree(ops);
        let renderer = Renderer::new(&tree, fixtures::id(0));
        (tree, renderer)
    }

    /// What `emit` stores, without the GPUI builder headless tests cannot construct.
    fn emitted(shared: &SharedSnapshot, tree: &Tree, renderer: &Renderer) {
        let snapshot = Snapshot::build(tree, renderer, Bounds::default(), 1.0);
        shared.0.borrow_mut().targets = snapshot.publish(|id| accesskit::NodeId(id.get())).targets;
    }

    #[test]
    fn placeholder_listeners_consume_activation_without_advertising_it() {
        let actions = Actions::of(false, None, false, true);
        let mut node = Node::new(accesskit::Role::ListItem);
        actions.advertise(&mut node);
        assert!(!node.supports_action(Action::Click));
        assert!(!node.supports_action(Action::Focus));
        let target = Target {
            node: accesskit::NodeId(123),
            id: ActionTarget::Placeholder {
                list: fixtures::id(65_536),
                row: LogicalRow(10),
            },
            actions,
        };
        let listened: Vec<_> = target.listeners().map(|(_, action, _)| action).collect();
        assert_eq!(
            listened,
            [
                Action::ScrollIntoView,
                Action::Blur,
                Action::Click,
                Action::Focus
            ]
        );
    }

    #[test]
    fn a_selectable_placeholder_advertises_click_and_listens_for_it_once() {
        let actions = Actions::of(false, None, false, true).selects(true);
        let mut node = Node::new(accesskit::Role::ListItem);
        actions.advertise(&mut node);
        assert!(node.supports_action(Action::Click));
        assert!(!node.supports_action(Action::Focus));
        let target = Target {
            node: accesskit::NodeId(123),
            id: ActionTarget::Placeholder {
                list: fixtures::id(65_536),
                row: LogicalRow(10),
            },
            actions,
        };
        let listened: Vec<_> = target.listeners().map(|(_, action, _)| action).collect();
        assert_eq!(
            listened,
            [
                Action::Click,
                Action::ScrollIntoView,
                Action::Blur,
                Action::Focus
            ]
        );
        // A row that already serves Click gains nothing.
        let press = Props {
            press: true,
            ..Props::default()
        };
        assert_eq!(
            Actions::of(false, Some(&press), false, true).selects(true),
            Actions::of(false, Some(&press), false, true)
        );
    }

    #[test]
    fn show_context_menu_is_advertised_and_listened_only_with_interest() {
        for context_menu in [false, true] {
            let props = Props {
                context_menu,
                ..Props::default()
            };
            let actions = Actions::of(false, Some(&props), false, false);
            let mut node = Node::new(accesskit::Role::GenericContainer);
            actions.advertise(&mut node);
            assert_eq!(node.supports_action(Action::ShowContextMenu), context_menu);
            assert_eq!(
                actions
                    .listened()
                    .any(|action| action == Action::ShowContextMenu),
                context_menu
            );
        }
        assert_eq!(
            AccessibilityAction::request(Action::ShowContextMenu, None),
            Some(AccessibilityAction::ShowContextMenu)
        );
    }

    #[test]
    fn placeholder_identity_keys_are_disjoint_and_stable() {
        use std::hash::{Hash, Hasher};
        let hashed = |target: ActionTarget| {
            let mut hasher = std::hash::DefaultHasher::new();
            target.hash(&mut hasher);
            hasher.finish()
        };
        let key = ActionTarget::Placeholder {
            list: fixtures::id(65_536),
            row: LogicalRow(10),
        };
        assert_eq!(hashed(key), hashed(key));
        assert_ne!(
            hashed(key),
            hashed(ActionTarget::Node(fixtures::id(65_536)))
        );
        assert_ne!(
            hashed(key),
            hashed(ActionTarget::Placeholder {
                list: fixtures::id(65_537),
                row: LogicalRow(10)
            })
        );
        assert_ne!(
            hashed(key),
            hashed(ActionTarget::Placeholder {
                list: fixtures::id(65_536),
                row: LogicalRow(11)
            })
        );
    }

    #[test]
    fn listeners_are_handed_to_paint_only_while_the_adapter_is_active() {
        let (tree, mut renderer) = published();
        let shared = SharedSnapshot::default();
        emitted(&shared, &tree, &renderer);
        // Inactive at paint: nothing to register, and the targets are dropped.
        assert!(shared.take_targets(false).is_empty());
        assert!(shared.take_targets(true).is_empty());
        emitted(&shared, &tree, &renderer);
        let targets = shared.take_targets(true);
        let listeners: Vec<_> = targets
            .iter()
            .flat_map(|target| target.listeners())
            .map(|(platform, action, node)| (platform.0, action, node.get()))
            .collect();
        assert_eq!(
            listeners,
            [
                (65_536, Action::Click, 65_536),
                (65_536, Action::Focus, 65_536),
                (65_536, Action::Blur, 65_536),
                (65_537, Action::Focus, 65_537),
                (65_537, Action::Blur, 65_537),
            ]
        );
        renderer.count_a11y_listeners(&targets);
        assert_eq!(renderer.counters.a11y_listeners, 5);
        // Each frame registers once: a second paint of the same frame gets nothing.
        assert!(shared.take_targets(true).is_empty());
        // A build whose host never emits must not hand paint the previous frame's nodes.
        emitted(&shared, &tree, &renderer);
        shared.build(&tree, &mut renderer, Bounds::default(), 1.0);
        assert!(shared.take_targets(true).is_empty());
    }
}
