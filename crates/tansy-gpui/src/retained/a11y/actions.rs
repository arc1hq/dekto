//! Assistive-technology action requests on published nodes.
//!
//! GPUI queues a platform request on an unbounded channel and runs the listener for
//! its target from a later foreground task, so any number of commits can land between
//! the frame that published a node and the request. Every request therefore
//! re-resolves its target against the current tree and is a no-op when the target no
//! longer qualifies. Listeners only queue native events; delivery to JS happens after
//! the surface lease ends, through the same callback as keyboard and pointer events.
use super::super::{Content, Renderer, focus::can_focus, props, role};
use gpui::accesskit::{self, Action, Node};
use tansy_core::{Event, EventKind, Kind, NodeId, NodeKind, Props, Tree};

/// A platform accessibility request Tansy handles natively.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum AccessibilityAction {
    /// `AccessKit`'s default action: activation, or focusing a text field.
    Click,
    /// Move Tansy focus to the node, as keyboard traversal does.
    Focus,
    /// Clear Tansy focus while the surface keeps GPUI focus.
    Blur,
    /// Reveal the node in every scroll ancestor without moving focus.
    ScrollIntoView,
}

impl AccessibilityAction {
    fn accesskit(self) -> Action {
        match self {
            Self::Click => Action::Click,
            Self::Focus => Action::Focus,
            Self::Blur => Action::Blur,
            Self::ScrollIntoView => Action::ScrollIntoView,
        }
    }
}

/// The actions one published node advertises, fixed when its frame was built.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Actions {
    click: bool,
    focus: bool,
    scroll_into_view: bool,
}

impl Actions {
    /// Click where the node is pressable or a `TextInput`, Focus where it can hold
    /// focus, `ScrollIntoView` where some ancestor scrolls (a list included).
    pub(super) fn of(
        content: &Content,
        properties: Option<&Props>,
        focusable: bool,
        scrolled: bool,
    ) -> Self {
        Self {
            click: matches!(content, Content::Input(_))
                || properties.is_some_and(|props| props.press),
            focus: focusable,
            scroll_into_view: scrolled,
        }
    }

    /// Adds the advertised actions to `node`. `AccessKit` treats a node as clickable or
    /// focusable only when it advertises the action, and macOS offers
    /// `AXScrollToVisible` only where `ScrollIntoView` is supported.
    pub(super) fn advertise(self, node: &mut Node) {
        for action in self.listened() {
            if action != AccessibilityAction::Blur {
                node.add_action(action.accesskit());
            }
        }
    }

    /// Every action a listener is registered for. Blur is listened on every published
    /// node but never advertised: GPUI's fallback for an unhandled Blur blurs the
    /// whole window, which would end keyboard input to the surface.
    fn listened(self) -> impl Iterator<Item = AccessibilityAction> {
        [
            (self.click, AccessibilityAction::Click),
            (self.focus, AccessibilityAction::Focus),
            (self.scroll_into_view, AccessibilityAction::ScrollIntoView),
            (true, AccessibilityAction::Blur),
        ]
        .into_iter()
        .filter_map(|(listened, action)| listened.then_some(action))
    }
}

/// One published node, as paint needs it to register listeners.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Target {
    pub(super) node: accesskit::NodeId,
    pub(super) id: NodeId,
    pub(super) actions: Actions,
}

impl Target {
    /// The platform node, Tansy node and action of every listener this target needs.
    pub(crate) fn listeners(
        self,
    ) -> impl Iterator<Item = (accesskit::NodeId, Action, NodeId, AccessibilityAction)> {
        self.actions
            .listened()
            .map(move |action| (self.node, action.accesskit(), self.id, action))
    }
}

impl Renderer {
    /// Records the listeners paint registers for `targets`.
    pub(crate) fn count_a11y_listeners(&mut self, targets: &[Target]) {
        let listeners: usize = targets
            .iter()
            .map(|target| target.actions.listened().count())
            .sum();
        self.counters.a11y_listeners += u64::try_from(listeners).unwrap_or(u64::MAX);
    }

    /// Performs `action` on `target` if it still qualifies now. Returns whether any
    /// state changed or an event was queued; the caller then requests a frame and
    /// delivers `focus_events` after its lease.
    ///
    /// A target qualifies when it is live, has derived state (not inline text), is
    /// attached under this surface's root with no display-hidden or
    /// accessibility-hidden ancestor (itself included), and is not in a list row the
    /// list cannot lay out (beyond the content cap or in an empty viewport). Click
    /// additionally needs `press` or a `TextInput`; Focus needs a focusable node. Blur
    /// only clears: it acts when `target` is the focus target or the surface root
    /// (the host node's request), whatever the target's state.
    pub(crate) fn accessibility_action(
        &mut self,
        tree: &Tree,
        target: NodeId,
        action: AccessibilityAction,
    ) -> bool {
        match action {
            AccessibilityAction::Blur => self.accessibility_blur(tree, target),
            AccessibilityAction::Click => {
                self.actionable(tree, target) && self.accessibility_click(tree, target)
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
                if revealed {
                    self.focus.reveal = Some(target);
                }
                revealed
            }
        }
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

    /// Click on an actionable `target`: a `TextInput` takes focus first, as a pointer
    /// press focuses before its release delivers press; a pressable node then gets
    /// exactly one press, behind every event already queued. Focus otherwise stays
    /// where it is, as for Enter and the `AppKit` `performPress`.
    fn accessibility_click(&mut self, tree: &Tree, target: NodeId) -> bool {
        let Some(node) = tree.get(target) else {
            unreachable!("an actionable target is live");
        };
        let input = matches!(node.kind(), NodeKind::Element(Kind::TextInput(_)));
        let press = props(node).is_some_and(|props| props.press);
        let focus = input && can_focus(node);
        if focus {
            self.focus_and_reveal(tree, target);
        }
        if press {
            self.focus.post(Event {
                node: target,
                kind: EventKind::Press,
            });
        }
        focus || press
    }

    /// Keyboard-visible focus on `target`, revealed in the next layout, exactly as
    /// Tab moves it.
    fn focus_and_reveal(&mut self, tree: &Tree, target: NodeId) {
        self.change_focus(tree, Some(target), true);
        self.focus.reveal = Some(target);
    }

    /// Whether an action may address `target` now; see `accessibility_action`.
    fn actionable(&self, tree: &Tree, target: NodeId) -> bool {
        self.revealable(tree, target)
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
            .map(|(platform, action, node, _)| (platform.0, action, node.get()))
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
