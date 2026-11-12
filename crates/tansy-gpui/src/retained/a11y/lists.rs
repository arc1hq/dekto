//! List semantics: rows the snapshot publishes without layout, and the focused row.
//!
//! A list publishes the rows intersecting its viewport, one neighbour on each side and
//! the row holding focus (see `Renderer::accessible_rows`). Neighbours and an
//! off-window focused row usually have no derived state, so they are published here
//! as childless nodes from core state alone: an index-arithmetic box, the declared
//! label or a bounded summary of the row's text, and the actions a request can serve.
use super::{
    Index, NodeText, Realized, Shape, Snapshot, Work, actions::Actions, declared_role, describe,
    implicit_role, on_slider, physical_bounds,
};
use crate::retained::{
    Renderer,
    focus::can_focus,
    layout::{Origin, Placement},
    list::{AccessibleRows, RowGeometry},
    list_logical::LogicalRow,
    props,
};
use gpui::accesskit::Role;
use tansy_core::{Accessibility, MAX_ACCESSIBILITY_TEXT_BYTES, NodeId, NodeRef, Tree};

/// Most core nodes one row summary visits. With the byte cap, this bounds the work a
/// row without layout costs per frame, however large its subtree.
const MAX_SUMMARY_NODES: usize = 512;

/// A list row the snapshot publishes without layout.
#[derive(Clone, Copy)]
pub(super) struct EstimatedRow {
    pub(super) id: NodeId,
    pub(super) parent: Option<Index>,
    /// The list's border-box origin, which `placement` is relative to.
    pub(super) origin: Origin,
    pub(super) placement: Placement,
    /// One-based visible rank.
    pub(super) position: usize,
}

/// Queues a list's published `rows` under the list's published ancestor `parent`, in
/// visible order. Every row of a list can be revealed by the list itself.
pub(super) fn queue_rows(
    rows: AccessibleRows,
    parent: Option<Index>,
    origin: Origin,
    pending: &mut Vec<Work>,
) {
    pending.extend(rows.rows.into_iter().rev().map(|row| match row.layout {
        RowGeometry::Placeholder {
            row: logical,
            placement,
        } => Work::Placeholder(PlaceholderRow {
            list: row.id,
            row: logical,
            parent,
            origin,
            placement,
            position: row.position,
        }),
        RowGeometry::Realized(slot) => Work::Realized(Realized {
            slot,
            parent,
            origin,
            scrolled: true,
            row: Some(row.position),
        }),
        RowGeometry::Estimated(placement) => Work::Estimated(EstimatedRow {
            id: row.id,
            parent,
            origin,
            placement,
            position: row.position,
        }),
    }));
}

/// Each list on the focus target's ancestor path, with its direct row that holds the
/// target (the target itself when it is a row). Costs the target's depth, once per
/// snapshot; empty without lists or focus.
pub(super) fn focused_rows(tree: &Tree, renderer: &Renderer) -> Vec<(NodeId, NodeId)> {
    let mut rows = Vec::new();
    if renderer.lists.is_empty() {
        return rows;
    }
    let Some(mut child) = renderer.focus.target.and_then(|target| tree.get(target)) else {
        return rows;
    };
    while let Some(parent) = child.parent() {
        if renderer.list_indices.contains_key(&parent.id()) {
            rows.push((parent.id(), child.id()));
        }
        child = parent;
    }
    rows
}

/// Whether `rows` include the row holding focus, which waives the list's clip.
/// `common_filter` keeps a child outside a clipping parent only when it is focused or
/// the first such sibling on its side, so a clip would drop a row holding focus beyond
/// the neighbour, the focused node inside it, and even a focused row while the adapter
/// reports the view unfocused. A list publishes only rows it means to expose, and
/// `clips_children` is read by nothing but that filter.
pub(super) fn publishes_focus(rows: &AccessibleRows, focused_row: Option<NodeId>) -> bool {
    focused_row.is_some_and(|focused| rows.rows.iter().any(|row| row.id == focused))
}

/// The row of `list` that holds focus, from `focused_rows`.
pub(super) fn focused_row(rows: &[(NodeId, NodeId)], list: NodeId) -> Option<NodeId> {
    rows.iter()
        .find(|&&(holder, _)| holder == list)
        .map(|&(_, row)| row)
}

/// A published placeholder uses the list identity and logical index as its key.
#[derive(Clone, Copy)]
pub(super) struct PlaceholderRow {
    list: NodeId,
    row: LogicalRow,
    parent: Option<Index>,
    origin: Origin,
    placement: Placement,
    position: usize,
}

impl Snapshot {
    /// Publishes only arithmetic geometry and busy semantics for an unmounted row.
    pub(super) fn placeholder(&mut self, row: PlaceholderRow, scale: f32) {
        let mut node = gpui::accesskit::Node::new(Role::ListItem);
        node.set_busy();
        let (_, bounds) = row.origin.place(row.placement, scale);
        node.set_bounds(physical_bounds(bounds, scale));
        node.set_position_in_set(row.position);
        let actions = Actions::of(false, None, false, true);
        actions.advertise(&mut node);
        // Placeholders deliberately bypass append's core-id uniqueness assertion:
        // their identity is the disjoint (list, logical row) key below.
        let index = Index(self.entries.len());
        self.entries.push(super::Entry {
            id: row.list,
            placeholder: Some(row.row),
            node,
            actions,
            parent: row.parent,
            children: Vec::new(),
        });
        #[cfg(debug_assertions)]
        debug_assert!(
            self.identities
                .insert(super::actions::ActionTarget::Placeholder {
                    list: row.list,
                    row: row.row
                })
        );
        if let Some(parent) = row.parent {
            self.entry_mut(parent).children.push(index);
        } else {
            self.roots.push(index);
        }
    }

    /// Publishes `row` as a childless node: `ListItem` unless it declares a role, at
    /// its index-arithmetic box. A row declared `none` or accessibility-hidden
    /// publishes nothing. When focus is inside the row, the focus target is published
    /// as the row's only child, at the row's box (the closest geometry known without
    /// layout), so the consumer's focus is the focused node itself.
    pub(super) fn estimated(
        &mut self,
        tree: &Tree,
        renderer: &Renderer,
        row: EstimatedRow,
        focused_rows: &[(NodeId, NodeId)],
        scale: f32,
    ) {
        let core = tree
            .get(row.id)
            .unwrap_or_else(|| unreachable!("indexed rows are live"));
        let declared = declaration(core);
        if declared.is_some_and(|declaration| declaration.hidden) {
            return;
        }
        let role = match declared.and_then(|declaration| declaration.role) {
            Some(declared) => declared_role(declared),
            None => Some(Role::ListItem),
        };
        // A transparent row lends its semantics to descendants, and without layout
        // there are none to publish.
        let Some(role) = role else {
            return;
        };
        let (_, bounds) = row.origin.place(row.placement, scale);
        let bounds = physical_bounds(bounds, scale);
        let mut node = unrealized(tree, core, role, declared);
        node.set_bounds(bounds);
        node.set_position_in_set(row.position);
        let (actions, slider) = unrealized_actions(&mut node, core);
        let index = self.append(row.id, node, actions, row.parent);
        if slider {
            self.sliders.push(index);
        }
        let Some(target) = renderer.focus.target else {
            return;
        };
        if target == row.id {
            self.focus = Some(index);
            return;
        }
        let holds_focus = focused_rows.iter().any(|&(_, focused)| focused == row.id);
        if !holds_focus {
            return;
        }
        let target = tree
            .get(target)
            .unwrap_or_else(|| unreachable!("the focus target is live"));
        // Accessibility-hidden anywhere between the row and the target removes it, as
        // it would remove it from a realized row.
        let hidden = std::iter::successors(Some(target), |node| node.parent())
            .take_while(|node| node.id() != row.id)
            .any(|node| declaration(node).is_some_and(|declaration| declaration.hidden));
        if hidden {
            return;
        }
        let declared = declaration(target);
        let role = match declared.and_then(|declaration| declaration.role) {
            Some(role) => declared_role(role),
            None => implicit_role(Shape::of_node(target), props(target), declared, false),
        };
        // A transparent focus target falls back to the host, as in a realized row.
        if let Some(role) = role {
            let mut node = unrealized(tree, target, role, declared);
            node.set_bounds(bounds);
            let (actions, slider) = unrealized_actions(&mut node, target);
            let focused = self.append(target.id(), node, actions, Some(index));
            if slider {
                self.sliders.push(focused);
            }
            self.focus = Some(focused);
        }
    }
}

fn declaration(node: NodeRef<'_>) -> Option<&Accessibility> {
    props(node).and_then(|props| props.accessibility.as_deref())
}

/// What a request can serve on a node in a list row, whether realized or not.
fn unrealized_actions(published: &mut gpui::accesskit::Node, node: NodeRef<'_>) -> (Actions, bool) {
    let actions = Actions::of(
        Shape::of_node(node) == Shape::Input,
        props(node),
        can_focus(node),
        true,
    );
    on_slider(published, node, actions)
}

/// A node of `role` for `node` without derived state: a field publishes its value;
/// anything else without a declared label is named by its subtree's summary.
fn unrealized(
    tree: &Tree,
    node: NodeRef<'_>,
    role: Role,
    declared: Option<&Accessibility>,
) -> gpui::accesskit::Node {
    if Shape::of_node(node) == Shape::Input {
        let value = tree
            .edit_state(node.id())
            .unwrap_or_else(|| unreachable!("a TextInput owns edit state"))
            .text();
        let mut described = describe(role, Some(NodeText::Value(value)), declared);
        super::input_placeholder(&mut described, node);
        return described;
    }
    let labelled = declared.is_some_and(|declaration| declaration.label.is_some());
    let summary = (!labelled).then(|| summary(tree, node));
    describe(role, summary.as_deref().map(NodeText::Content), declared)
}

/// The text of `root`'s subtree in tree order, for a node that has no layout to read.
/// Raw text inside one paragraph joins as written; paragraphs, fields and labelled
/// descendants are separated by one space. A descendant's declared label replaces its
/// subtree, as it would replace it as a name. Display-hidden and accessibility-hidden
/// subtrees are skipped. At most `MAX_SUMMARY_NODES` nodes are visited and the result
/// is cut at a character boundary to `MAX_ACCESSIBILITY_TEXT_BYTES`.
pub(super) fn summary(tree: &Tree, root: NodeRef<'_>) -> String {
    let mut text = Summary::default();
    let mut pending = vec![(root, false)];
    let mut visits = 0;
    while let Some((node, inline)) = pending.pop() {
        visits += 1;
        if visits > MAX_SUMMARY_NODES || text.full() {
            break;
        }
        let properties = props(node);
        if properties.is_some_and(|props| props.hidden) {
            continue;
        }
        let declared = properties.and_then(|props| props.accessibility.as_deref());
        if declared.is_some_and(|declaration| declaration.hidden) {
            continue;
        }
        if node.id() != root.id()
            && let Some(label) = declared.and_then(|declaration| declaration.label.as_ref())
        {
            text.block(label.as_str());
            continue;
        }
        let paragraph = match node.kind() {
            tansy_core::NodeKind::Element(tansy_core::Kind::Raw(raw)) => {
                text.push(raw);
                continue;
            }
            tansy_core::NodeKind::Element(tansy_core::Kind::TextInput(_)) => {
                if let Some(state) = tree.edit_state(node.id()) {
                    text.block(state.text());
                }
                continue;
            }
            tansy_core::NodeKind::Element(tansy_core::Kind::Text(_)) => true,
            tansy_core::NodeKind::Root
            | tansy_core::NodeKind::Element(
                tansy_core::Kind::View(_)
                | tansy_core::Kind::Image(_)
                | tansy_core::Kind::ActivityIndicator(_)
                | tansy_core::Kind::Slider(_),
            ) => false,
        };
        if paragraph && !inline {
            text.separate();
        }
        pending.extend(
            node.children()
                .rev()
                .map(|child| (child, inline || paragraph)),
        );
    }
    text.text
}

/// A summary under construction, never longer than `MAX_ACCESSIBILITY_TEXT_BYTES`.
#[derive(Default)]
struct Summary {
    text: String,
    /// A separator is owed before the next non-empty piece.
    separate: bool,
    /// A piece did not fit, so nothing after it may be added.
    cut: bool,
}

impl Summary {
    fn full(&self) -> bool {
        self.cut || self.text.len() >= MAX_ACCESSIBILITY_TEXT_BYTES
    }

    fn separate(&mut self) {
        self.separate = !self.text.is_empty();
    }

    fn block(&mut self, piece: &str) {
        self.separate();
        self.push(piece);
        self.separate();
    }

    /// Appends as much of `piece` as fits, after the owed separator; a separator is
    /// never left without the text it precedes.
    fn push(&mut self, piece: &str) {
        if piece.is_empty() || self.full() {
            return;
        }
        let separator = std::mem::take(&mut self.separate);
        let room = MAX_ACCESSIBILITY_TEXT_BYTES
            .saturating_sub(self.text.len())
            .saturating_sub(usize::from(separator));
        let end = piece.floor_char_boundary(room.min(piece.len()));
        self.cut = end < piece.len();
        if end == 0 {
            return;
        }
        if separator {
            self.text.push(' ');
        }
        self.text.push_str(
            piece
                .get(..end)
                .unwrap_or_else(|| unreachable!("a char boundary")),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{create, id, tree};
    use super::*;
    use tansy_core::{AccessibilityText, Kind, Props, TextInputProps};

    fn labelled(label: &str) -> Props {
        Props {
            accessibility: Some(Box::new(Accessibility {
                label: AccessibilityText::new(label.into())
                    .unwrap_or_else(|error| unreachable!("test label: {error}")),
                ..Accessibility::default()
            })),
            ..Props::default()
        }
    }

    fn summarized(tree: &Tree) -> String {
        summary(
            tree,
            tree.get(id(65_536))
                .unwrap_or_else(|| unreachable!("test row")),
        )
    }

    #[test]
    fn summaries_join_paragraphs_keep_spans_and_skip_hidden_subtrees() {
        let mut ops = create(65_536, Kind::View(Props::default()), 0);
        // "Hello, world" across an inline span, then a second paragraph.
        ops.extend(create(65_537, Kind::Text(Props::default()), 65_536));
        ops.extend(create(65_538, Kind::Raw("Hello, ".into()), 65_537));
        ops.extend(create(65_539, Kind::Text(Props::default()), 65_537));
        ops.extend(create(65_540, Kind::Raw("world".into()), 65_539));
        ops.extend(create(65_541, Kind::Text(Props::default()), 65_536));
        ops.extend(create(65_542, Kind::Raw("Second".into()), 65_541));
        // Display-hidden and accessibility-hidden paragraphs are not read.
        let hidden = Props {
            hidden: true,
            ..Props::default()
        };
        ops.extend(create(65_543, Kind::Text(hidden), 65_536));
        ops.extend(create(65_544, Kind::Raw("Gone".into()), 65_543));
        let mut silent = labelled("Never");
        if let Some(declaration) = silent.accessibility.as_deref_mut() {
            declaration.hidden = true;
        }
        ops.extend(create(65_545, Kind::Text(silent), 65_536));
        ops.extend(create(65_546, Kind::Raw("Silent".into()), 65_545));
        // A labelled descendant is read by its label, not its text.
        ops.extend(create(65_547, Kind::View(labelled("Avatar")), 65_536));
        ops.extend(create(65_548, Kind::Text(Props::default()), 65_547));
        ops.extend(create(65_549, Kind::Raw("Not read".into()), 65_548));
        // A field contributes its live value.
        let field = TextInputProps {
            default_value: "draft".into(),
            ..TextInputProps::default()
        };
        ops.extend(create(65_550, Kind::TextInput(Box::new(field)), 65_536));
        ops.extend(create(65_551, Kind::Text(Props::default()), 65_536));
        ops.extend(create(65_552, Kind::Raw(String::new()), 65_551));
        ops.extend(create(65_553, Kind::Text(Props::default()), 65_536));
        ops.extend(create(65_554, Kind::Raw("End".into()), 65_553));
        assert_eq!(
            summarized(&tree(ops)),
            "Hello, world Second Avatar draft End"
        );
    }

    #[test]
    fn summaries_stop_at_the_byte_cap_on_a_character_boundary() {
        let mut ops = create(65_536, Kind::View(Props::default()), 0);
        ops.extend(create(65_537, Kind::Text(Props::default()), 65_536));
        // One ASCII byte, then two-byte characters: the cap falls inside one.
        let long = format!("a{}", "é".repeat(MAX_ACCESSIBILITY_TEXT_BYTES));
        ops.extend(create(65_538, Kind::Raw(long), 65_537));
        ops.extend(create(65_539, Kind::Text(Props::default()), 65_536));
        ops.extend(create(65_540, Kind::Raw("after".into()), 65_539));
        let summary = summarized(&tree(ops));
        assert_eq!(summary.len(), MAX_ACCESSIBILITY_TEXT_BYTES - 1);
        assert!(summary.ends_with('é'));
    }

    #[test]
    fn summaries_visit_a_bounded_number_of_nodes() {
        let mut ops = create(65_536, Kind::View(Props::default()), 0);
        for paragraph in 0..1_000 {
            let text = 65_537 + paragraph * 2;
            ops.extend(create(text, Kind::Text(Props::default()), 65_536));
            ops.extend(create(text + 1, Kind::Raw("x".into()), text));
        }
        // The row, then one paragraph and its raw text per word.
        let words = (MAX_SUMMARY_NODES - 1) / 2;
        assert_eq!(summarized(&tree(ops)), vec!["x"; words].join(" "));
    }
}
