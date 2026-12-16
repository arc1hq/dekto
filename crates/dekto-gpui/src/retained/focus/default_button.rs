//! The default button (HUE-1): an Enter presses the first View of the key's scope that
//! declares `default_action` and `press`, also while another control has the focus, unless
//! the focused node does more with the key than be pressed.
use super::{Walk, activates, descends, next};
use crate::retained::{Renderer, live, props};
use dekto_core::{
    AccessibilityRole, Event, FocusGroupActivation, Kind, Modifiers, NodeChange, NodeId, NodeKind,
    NodeRef, Tree,
};

impl Renderer {
    /// Keeps `Focus::default_actions` equal to this window's live nodes that declare
    /// `default_action`. Core reports the shared bit for every change of the declaration
    /// and for each created node that makes it, so only those nodes' props are read.
    pub(in crate::retained) fn index_default_actions(
        &mut self,
        changes: &[(&NodeChange, NodeRef<'_>)],
        destroyed: &[NodeId],
    ) {
        if !self.focus.default_actions.is_empty() {
            for id in destroyed {
                self.focus.default_actions.remove(id);
            }
        }
        for &(change, node) in changes {
            if !change.default_action() {
                continue;
            }
            if props(node).is_some_and(|props| props.default_action) {
                self.focus.default_actions.insert(change.id);
            } else {
                self.focus.default_actions.remove(&change.id);
            }
        }
    }

    /// Posts one ordinary press of the default button for a first, unmodified Enter that
    /// the focused node does not keep. Returns whether it did; if not, the key goes on to
    /// `Activation`. One emptiness test in a window without a default button.
    pub(super) fn default_button_key(
        &mut self,
        tree: &Tree,
        name: &str,
        modifiers: Modifiers,
        repeat: bool,
        target: Option<NodeId>,
    ) -> bool {
        if self.focus.default_actions.is_empty()
            || name != "enter"
            || repeat
            || modifiers != Modifiers::default()
            || target.is_some_and(|id| self.keeps_enter(tree, id))
        {
            return false;
        }
        let Some(node) = self.default_button(tree) else {
            return false;
        };
        self.focus.post(Event {
            node,
            kind: Self::activation(tree, node),
        });
        true
    }

    /// Whether Enter does more to the focused node `id` than press it, which Space does
    /// too. No handler before this one consumes such an Enter: an input acts in the
    /// surface's later editing stage, `Activation` presses what `keeps_its_press` names,
    /// and for the last two JS acts on the `key_down`: a `List` runs `onRowAction` for its
    /// cursor's row (api-1) and a `DatePicker` opens its calendar. Whether the app asked for
    /// either is not on the wire, so a list with a cursor and a date field keep the key in
    /// any case.
    fn keeps_enter(&self, tree: &Tree, id: NodeId) -> bool {
        let node = live(tree, id);
        if let NodeKind::Element(Kind::TextInput(input)) = node.kind() {
            return input.multiline.is_some()
                || input.submit
                || tree
                    .edit_state(id)
                    .is_some_and(|edit| edit.marked_range().is_some());
        }
        (activates(node) && self.keeps_its_press(node))
            || tree
                .list_selection(id)
                .is_some_and(|selection| selection.cursor().is_some())
            || self.focused_date() == Some(id)
    }

    /// Whether Enter, and not only Space, stays the key that presses the pressable `node`:
    ///
    /// - A menu's highlighted item. Enter takes it, and Space may belong to type-ahead.
    /// - A declared link, whose key Enter is on the Mac and on the web.
    /// - A cell of a grid that presses its cells as the arrows move. `DateCalendar` records
    ///   Enter's `key_down` and ignores the one press that follows it, so without that press
    ///   it would ignore the next click on the cell.
    fn keeps_its_press(&self, node: NodeRef<'_>) -> bool {
        self.menu_scope().is_some()
            || props(node)
                .and_then(|props| props.accessibility.as_deref())
                .is_some_and(|declared| declared.role == Some(AccessibilityRole::Link))
            || node
                .parent()
                .and_then(props)
                .and_then(|props| props.focus_group)
                .is_some_and(|group| {
                    group.columns().is_some()
                        && group.activation() == FocusGroupActivation::Automatic
                })
    }

    /// The first pressable default button, in tree order, of the topmost blocking layer,
    /// or else of the window outside its layers, which are children of its root. One walk
    /// over that scope at most, however many nodes declare one.
    fn default_button(&mut self, tree: &Tree) -> Option<NodeId> {
        if let Some(layer) = self.layers.topmost_blocking {
            return self.first_default_action(live(tree, layer));
        }
        live(tree, self.nodes.get(self.root).id)
            .children()
            .filter(|child| props(*child).is_none_or(|props| props.layer.is_none()))
            .find_map(|child| self.first_default_action(child))
    }

    /// The first node at or below `root` that can answer Enter, skipping every subtree
    /// that is hidden or concealed.
    fn first_default_action(&mut self, root: NodeRef<'_>) -> Option<NodeId> {
        let mut cursor = root;
        loop {
            self.focus.visits += 1;
            if descends(cursor, root, Walk::Nodes)
                && props(cursor).is_some_and(|props| props.default_action && props.press)
            {
                return Some(cursor.id());
            }
            cursor = next(cursor, root, Walk::Nodes);
            if cursor.id() == root.id() {
                return None;
            }
        }
    }
}
