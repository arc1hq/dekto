//! List semantics: rows the snapshot publishes without layout, and the focused row.
//!
//! A list publishes the rows intersecting its viewport, one neighbour on each side and
//! the row holding focus (see `Renderer::accessible_rows`). Neighbours and an
//! off-window focused row usually have no derived state, so they are published here
//! as childless nodes from core state alone: an index-arithmetic box, the declared
//! label or a bounded summary of the row's text, and the actions a request can serve.
use super::{
    Index, NodeText, Realized, Shape, Snapshot, Work, actions::Actions, declared_role,
    derived_name, describe, implicit_role, physical_bounds, shared_semantics,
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
use tansy_core::{Accessibility, MAX_ACCESSIBILITY_TEXT_BYTES, NodeId, NodeRef, OutlineRow, Tree};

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
    semantics: RowSemantics,
    clip: Option<gpui::Bounds<gpui::Pixels>>,
}

/// Queues a list's published `rows` under the list's published ancestor `parent`, in
/// visible order. Every row of a list can be revealed by the list itself.
// The queue needs the list's coordinate system and clip as well as semantic ancestry.
#[allow(clippy::too_many_arguments)]
pub(super) fn queue_rows(
    tree: &Tree,
    renderer: &Renderer,
    slot: crate::retained::nodes::Slot,
    rows: AccessibleRows,
    parent: Option<Index>,
    origin: Origin,
    clip: gpui::Bounds<gpui::Pixels>,
    native_clip: gpui::Bounds<gpui::Pixels>,
    inherited_clip: Option<gpui::Bounds<gpui::Pixels>>,
    selection: Option<ListSelectionView<'_>>,
    scale: f32,
    pending: &mut Vec<Work>,
) {
    let section = renderer.section_accessibility(slot);
    // Core rejects row metadata on an outline list, so every one of its rows is an
    // item row. Its rows are read from the outline cache, one lookup per published
    // mounted row; other lists do no lookup.
    let outline = tree
        .get(renderer.nodes.get(slot).id)
        .and_then(props)
        .is_some_and(outline_list);
    for row in rows.rows.into_iter().rev() {
        let (kind, position, pinned, logical) = if let Some(sticky) = &section.index.sticky {
            let logical = section.row(row.position);
            let kind = sticky.index.kind(logical);
            (
                kind,
                (kind == tansy_core::ListRowKind::Item)
                    .then(|| section.item_rank(logical, row.position - 1) + 1),
                sticky.placement.filter(|pin| pin.row == logical),
                Some(logical),
            )
        } else {
            (
                tansy_core::ListRowKind::Item,
                Some(row.position),
                None,
                None,
            )
        };
        if kind == tansy_core::ListRowKind::Decoration {
            if matches!(row.layout, RowGeometry::Placeholder { .. }) {
                continue;
            }
            let core = tree
                .get(row.id)
                .unwrap_or_else(|| unreachable!("mounted decoration is live"));
            let meaningful = props(core)
                .is_some_and(|props| props.accessibility.is_some() || props.press)
                || !summary(tree, core, Scope::Subtree).is_empty();
            if !meaningful {
                continue;
            }
        }
        let item = kind == tansy_core::ListRowKind::Item;
        let semantics = RowSemantics {
            position,
            role: match kind {
                tansy_core::ListRowKind::Header => Role::Heading,
                tansy_core::ListRowKind::Item if outline => Role::TreeItem,
                tansy_core::ListRowKind::Item => Role::ListItem,
                tansy_core::ListRowKind::Decoration => Role::Group,
            },
            // A placeholder's structure is unknown: native never received its
            // declaration, so it publishes neither level nor expansion.
            outline: (outline && item && !matches!(row.layout, RowGeometry::Placeholder { .. }))
                .then(|| renderer.outline_row(row.id))
                .flatten(),
            // Only item rows are selectable; the logical index is read only for a
            // selectable list, so other lists do no extra row lookup.
            selection: selection.filter(|_| item).map(|selection| {
                selection.row(logical.unwrap_or_else(|| section.row(row.position)))
            }),
        };
        let transformed =
            pinned.map(|pin| pinned_geometry(tree, renderer, slot, origin, clip, scale, &row, pin));
        match row.layout {
            RowGeometry::Placeholder {
                row: logical,
                placement,
            } => pending.push(Work::Placeholder(PlaceholderRow {
                list: row.id,
                row: logical,
                parent,
                origin,
                placement: transformed.map_or(placement, |value| value.0),
                semantics,
                clip: transformed.map(|value| value.1).or(inherited_clip),
            })),
            RowGeometry::Realized(slot) => pending.push(Work::Realized(Realized {
                slot,
                parent,
                origin,
                scrolled: true,
                ancestor_clip: clip,
                native_clip,
                row: Some(semantics),
                placement: transformed.map(|value| value.0),
                clip: transformed.map(|value| value.1).or(inherited_clip),
            })),
            RowGeometry::Estimated(placement) => pending.push(Work::Estimated(EstimatedRow {
                id: row.id,
                parent,
                origin,
                placement: transformed.map_or(placement, |value| value.0),
                semantics,
                clip: transformed.map(|value| value.1).or(inherited_clip),
            })),
        }
    }
}

// Geometry needs both the logical placement and the enclosing list coordinate system.
#[allow(clippy::too_many_arguments)]
fn pinned_geometry(
    tree: &Tree,
    renderer: &Renderer,
    slot: crate::retained::nodes::Slot,
    origin: Origin,
    clip: gpui::Bounds<gpui::Pixels>,
    scale: f32,
    row: &crate::retained::list::AccessibleRow,
    pin: crate::retained::list_sticky::StickyPlacement,
) -> (Placement, gpui::Bounds<gpui::Pixels>) {
    let state = renderer.nodes.get(slot);
    let border = renderer.layout.border(state.layout);
    let padding = renderer.layout.padding(state.layout);
    let leading = Origin {
        x: origin.x + border.left + padding.left,
        y: origin.y + border.top + padding.top,
    };
    let occupied = pin.occupied;
    let bounds = gpui::Bounds {
        origin: gpui::point(
            gpui::px(leading.x / scale + crate::style::number(occupied.x)),
            gpui::px(leading.y / scale + crate::style::number(occupied.y)),
        ),
        size: gpui::size(
            gpui::px(crate::style::number(occupied.width)),
            gpui::px(crate::style::number(occupied.height)),
        ),
    }
    .intersect(&clip);
    let mut placement = match row.layout {
        RowGeometry::Realized(slot) => renderer.placement(slot),
        RowGeometry::Estimated(placement) | RowGeometry::Placeholder { placement, .. } => placement,
    };
    if matches!(row.layout, RowGeometry::Placeholder { .. }) {
        placement = Placement {
            x: leading.x - origin.x + crate::style::number(occupied.x) * scale,
            y: leading.y - origin.y + crate::style::number(occupied.y) * scale,
            width: crate::style::number(occupied.width) * scale,
            height: crate::style::number(occupied.height) * scale,
        };
        return (placement, bounds);
    }
    let horizontal = tree
        .get(state.id)
        .and_then(props)
        .and_then(|props| props.list.as_ref())
        .is_some_and(|config| config.axis == tansy_core::ListAxis::Horizontal);
    if horizontal {
        placement.x = leading.x - origin.x + crate::style::number(pin.origin) * scale;
    } else {
        placement.y = leading.y - origin.y + crate::style::number(pin.origin) * scale;
    }
    (placement, bounds)
}

/// Item rank and default semantic role are independent of layout rank.
#[derive(Clone, Copy)]
pub(super) struct RowSemantics {
    pub(super) position: Option<usize>,
    pub(super) role: Role,
    /// The row's native selection state: present exactly for an item row of a
    /// selectable list, so other rows publish no `selected` and advertise no
    /// selecting Click.
    pub(super) selection: Option<RowSelection>,
    /// The row's outline declaration: present exactly for a mounted item row of an
    /// outline list that declares one, so placeholders and undeclared wrappers
    /// publish no level or expansion and advertise no Expand or Collapse.
    outline: Option<OutlineRow>,
}

impl RowSemantics {
    /// Publishes the row's native state on `node`, which the snapshot built from the
    /// row's declaration. Native selection replaces any declared `selected`; an
    /// outline declaration replaces any declared `expanded` and heading level with
    /// its one-based level and, for an expandable row only, its expansion. A leaf's
    /// `expanded` is absent, since `false` would announce a collapsed branch.
    pub(super) fn publish_state(self, node: &mut gpui::accesskit::Node) {
        if let Some(selection) = self.selection {
            node.set_selected(selection.selected);
        }
        if let Some(outline) = self.outline {
            node.set_level(outline.level() as usize);
            if outline.expandable() {
                node.set_expanded(outline.expanded());
            } else {
                node.clear_expanded();
            }
        }
    }

    /// Whether the row takes Expand and Collapse: a mounted, declared, expandable
    /// outline row.
    pub(super) fn discloses(self) -> bool {
        self.outline.is_some_and(OutlineRow::expandable)
    }

    /// Whether the row is its list's cursor while the list is the focus target, so
    /// the snapshot publishes the row as the focus (the host's active descendant).
    pub(super) fn active(self) -> bool {
        self.selection.is_some_and(|selection| selection.active)
    }
}

/// One item row's place in its list's native selection.
#[derive(Clone, Copy)]
pub(super) struct RowSelection {
    selected: bool,
    active: bool,
}

/// A selectable list's native selection, as one snapshot reads it.
#[derive(Clone, Copy)]
pub(super) struct ListSelectionView<'tree> {
    state: &'tree tansy_core::ListSelection,
    /// The list View itself is the focus target, so its cursor row, not the list, is
    /// the consumer's focus.
    focused: bool,
}

impl ListSelectionView<'_> {
    fn row(self, row: LogicalRow) -> RowSelection {
        RowSelection {
            selected: self.state.contains(row.0),
            active: self.focused && self.state.cursor() == Some(row.0),
        }
    }
}

/// The set semantics of a realized list or list row: the list's item count and
/// `multiselectable`, a row's item rank and `selected`. Selection never changes the
/// count or the ranks.
pub(super) fn set_semantics(
    node: &mut gpui::accesskit::Node,
    rows: Option<&AccessibleRows>,
    properties: Option<&tansy_core::Props>,
    row: Option<RowSemantics>,
) {
    if let Some(rows) = rows {
        node.set_size_of_set(rows.visible);
        multiselectable(node, properties);
    }
    if let Some(row) = row {
        if let Some(position) = row.position {
            node.set_position_in_set(position);
        }
        row.publish_state(node);
    }
}

/// For the node at `slot` when it is a list (`is_list`), the list's selection and
/// the row the snapshot publishes as holding focus: the direct row holding the focus
/// target from `focused_rows`, or, while the list itself is focused, its cursor row
/// (see [`cursor_row`]). A focused list publishes its cursor row as the focus, so
/// that row must be published wherever it is, as a row holding focus is. Nothing
/// for any other node.
pub(super) fn list_focus<'tree>(
    tree: &'tree Tree,
    renderer: &Renderer,
    slot: crate::retained::nodes::Slot,
    is_list: bool,
    focused_rows: &[(NodeId, NodeId)],
) -> (Option<ListSelectionView<'tree>>, Option<NodeId>) {
    if !is_list {
        return (None, None);
    }
    let list = renderer.nodes.get(slot).id;
    let selection = list_selection(tree, renderer, list);
    let focused =
        focused_row(focused_rows, list).or_else(|| cursor_row(tree, renderer, slot, selection));
    (selection, focused)
}

/// The implicit role of a list: `Tree` for an outline list (macOS `AXOutline`, a
/// selectable-children container like `ListBox`), `ListBox` when it declares
/// `selection`, so the platform treats its item rows as selectable, otherwise `List`.
pub(super) fn list_role(properties: Option<&tansy_core::Props>) -> Role {
    if properties.is_some_and(outline_list) {
        Role::Tree
    } else if selection_config(properties).is_some() {
        Role::ListBox
    } else {
        Role::List
    }
}

/// Marks a list that declares `multiple` selection as multiselectable, whatever role
/// it publishes. The pinned macOS adapter does not read the flag; AT-SPI and UIA do.
fn multiselectable(node: &mut gpui::accesskit::Node, properties: Option<&tansy_core::Props>) {
    if selection_config(properties)
        .is_some_and(|config| config.mode == tansy_core::SelectionMode::Multiple)
    {
        node.set_multiselectable();
    }
}

/// Whether `properties` declare an outline list.
fn outline_list(properties: &tansy_core::Props) -> bool {
    properties
        .list
        .as_deref()
        .is_some_and(|config| config.outline)
}

fn selection_config(
    properties: Option<&tansy_core::Props>,
) -> Option<&tansy_core::SelectionConfig> {
    properties
        .and_then(|props| props.list.as_deref())
        .and_then(|config| config.selection.as_ref())
}

/// The native selection of `list`, or `None` when it declares no `selection`. Core
/// keeps state for exactly the selectable lists, so this one lookup per published
/// list is all a list without selection pays.
fn list_selection<'tree>(
    tree: &'tree Tree,
    renderer: &Renderer,
    list: NodeId,
) -> Option<ListSelectionView<'tree>> {
    tree.list_selection(list).map(|state| ListSelectionView {
        state,
        focused: renderer.focus.target == Some(list),
    })
}

/// The mounted row holding the cursor of the list at `slot` while that list is the
/// focus target. The list publishes it even outside its window, as it publishes a
/// row holding focus, because it is the consumer's focus. Only a shown item row
/// qualifies. An unmounted cursor row of a windowed list is published only inside
/// the window, as a placeholder; outside it the list itself stays the focus.
fn cursor_row(
    tree: &Tree,
    renderer: &Renderer,
    slot: crate::retained::nodes::Slot,
    selection: Option<ListSelectionView<'_>>,
) -> Option<NodeId> {
    let selection = selection.filter(|selection| selection.focused)?;
    let cursor = LogicalRow(selection.state.cursor()?);
    let section = renderer.section_accessibility(slot);
    if section
        .index
        .sticky
        .as_ref()
        .is_some_and(|sticky| sticky.index.kind(cursor) != tansy_core::ListRowKind::Item)
    {
        return None;
    }
    let list = renderer.nodes.get(slot).id;
    if let Some(logical) = section.logical {
        if !logical.row_info(cursor).is_ok_and(|info| info.visible) {
            return None;
        }
        // A windowed list's core children are exactly its JS-mounted rows, so this
        // walk is bounded by the mounted window; it runs for the one focused list,
        // once per snapshot build.
        tree.get(list)
            .unwrap_or_else(|| unreachable!("a published list is live"))
            .children()
            .map(NodeRef::id)
            .find(|&row| renderer.list_row_index(list, row) == Some(cursor.0))
    } else {
        let row = section.index.logical_node(cursor)?;
        section
            .index
            .row_info(row)
            .is_some_and(|(visible, _)| visible)
            .then_some(row)
    }
}

/// Read-only list indices used by accessibility without sibling enumeration.
pub(in crate::retained) struct SectionRows<'a> {
    pub(in crate::retained) index: &'a crate::retained::list_index::RowIndex,
    pub(in crate::retained) logical: Option<&'a crate::retained::list_logical::LogicalRows>,
}

impl SectionRows<'_> {
    fn row(&self, position: usize) -> LogicalRow {
        if let Some(logical) = self.logical {
            logical
                .select(u32::try_from(position - 1).unwrap_or_else(|_| unreachable!("row cap")))
                .unwrap_or_else(|| unreachable!("visible rank"))
        } else {
            let id = self
                .index
                .select(position - 1)
                .unwrap_or_else(|| unreachable!("visible rank"));
            LogicalRow(
                u32::try_from(
                    self.index
                        .core_position(id)
                        .unwrap_or_else(|| unreachable!("indexed row")),
                )
                .unwrap_or_else(|_| unreachable!("row cap")),
            )
        }
    }

    fn item_rank(&self, row: LogicalRow, visible: usize) -> usize {
        self.index.sticky.as_ref().map_or(visible, |state| {
            state
                .index
                .visible_item_rank(
                    row,
                    u32::try_from(visible).unwrap_or_else(|_| unreachable!("row cap")),
                )
                .0 as usize
        })
    }
}

/// Adds the pin to the existing bounded publication, preserving logical order and focus.
pub(super) fn published_rows(
    tree: &Tree,
    renderer: &Renderer,
    slot: crate::retained::nodes::Slot,
    focused: Option<NodeId>,
) -> AccessibleRows {
    let mut rows = renderer.accessible_rows(tree, slot, focused);
    let section = renderer.section_accessibility(slot);
    if let Some(pin) = section.index.sticky_placement() {
        let position = section.logical.map_or_else(
            || {
                let id = section
                    .index
                    .logical_node(pin.row)
                    .unwrap_or_else(|| unreachable!("mounted pin"));
                section.index.rank(id)
            },
            |logical| {
                logical
                    .rank(pin.row)
                    .unwrap_or_else(|_| unreachable!("logical pin")) as usize
            },
        ) + 1;
        if !rows.rows.iter().any(|row| row.position == position) {
            if let Some(id) = pin.node {
                let row = renderer
                    .accessible_rows(tree, slot, Some(id))
                    .rows
                    .into_iter()
                    .find(|row| row.position == position)
                    .unwrap_or_else(|| unreachable!("a displayed mounted pin is publishable"));
                rows.rows.push(row);
            } else {
                let list = renderer.nodes.get(slot).id;
                rows.rows.push(crate::retained::list::AccessibleRow {
                    id: list,
                    position,
                    layout: RowGeometry::Placeholder {
                        row: pin.row,
                        placement: Placement {
                            x: 0.0,
                            y: 0.0,
                            width: 0.0,
                            height: 0.0,
                        },
                    },
                });
            }
            rows.rows.sort_unstable_by_key(|row| row.position);
        }
    }
    let end = section
        .logical
        .map_or(section.index.row_count(), |logical| {
            logical.count() as usize
        });
    rows.visible = section.item_rank(
        LogicalRow(u32::try_from(end).unwrap_or_else(|_| unreachable!("row cap"))),
        rows.visible,
    );
    rows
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
    semantics: RowSemantics,
    clip: Option<gpui::Bounds<gpui::Pixels>>,
}

impl Snapshot {
    /// Publishes only arithmetic geometry and busy semantics for an unmounted row.
    pub(super) fn placeholder(&mut self, row: PlaceholderRow, scale: f32) {
        let mut node = describe(row.semantics.role, None, None, Shape::View);
        node.set_busy();
        let (_, bounds) = row.origin.place(row.placement, scale);
        let bounds = row.clip.map_or(bounds, |clip| bounds.intersect(&clip));
        node.set_bounds(physical_bounds(bounds, scale));
        if let Some(position) = row.semantics.position {
            node.set_position_in_set(position);
        }
        row.semantics.publish_state(&mut node);
        let actions =
            Actions::of(false, None, false, true).selects(row.semantics.selection.is_some());
        actions.advertise(&mut node);
        // Placeholders deliberately bypass append's core-id uniqueness assertion:
        // their identity is the disjoint (list, logical row) key below.
        let index = Index(self.entries.len());
        self.entries.push(super::Entry {
            id: row.list,
            target: super::actions::ActionTarget::Placeholder {
                list: row.list,
                row: row.row,
            },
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
        if row.semantics.active() {
            self.focus = Some(index);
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
            None => Some(row.semantics.role),
        };
        // A transparent row lends its semantics to descendants, and without layout
        // there are none to publish.
        let Some(role) = role else {
            return;
        };
        let (_, bounds) = row.origin.place(row.placement, scale);
        let bounds = physical_bounds(
            row.clip.map_or(bounds, |clip| bounds.intersect(&clip)),
            scale,
        );
        let mut node = unrealized(tree, renderer, core, role, declared);
        self.table_names
            .publish(tree, renderer, core, true, &mut node);
        node.set_bounds(bounds);
        if let Some(position) = row.semantics.position {
            node.set_position_in_set(position);
        }
        row.semantics.publish_state(&mut node);
        let (actions, numeric) = unrealized_actions(&mut node, core, Some(row.semantics));
        let index = self.append(row.id, node, actions, row.parent);
        if numeric {
            self.native_values.push(index);
        }
        if row.semantics.active() {
            // The focus target is the list itself, so nothing inside the row holds it.
            self.focus = Some(index);
            return;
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
            let mut node = unrealized(tree, renderer, target, role, declared);
            node.set_bounds(bounds);
            let (actions, numeric) = unrealized_actions(&mut node, target, None);
            let focused = self.append(target.id(), node, actions, Some(index));
            if numeric {
                self.native_values.push(focused);
            }
            self.focus = Some(focused);
        }
    }
}

fn declaration(node: NodeRef<'_>) -> Option<&Accessibility> {
    props(node).and_then(|props| props.accessibility.as_deref())
}

/// What a request can serve on a node in a list row that has no layout: everything
/// a realized node serves except what needs a painted box, plus a selecting Click
/// where the node is an item row of a selectable list and Expand and Collapse where
/// it is an expandable outline row (`row`'s semantics; `None` off a row).
fn unrealized_actions(
    published: &mut gpui::accesskit::Node,
    node: NodeRef<'_>,
    row: Option<RowSemantics>,
) -> (Actions, bool) {
    let actions = Actions::of(
        Shape::of_node(node) == Shape::Input,
        props(node),
        can_focus(node),
        true,
    )
    .unpainted()
    .selects(row.is_some_and(|row| row.selection.is_some()))
    .discloses(row.is_some_and(RowSemantics::discloses));
    shared_semantics(published, node, actions)
}

/// A node of `role` for `node` without derived state: a field publishes its value;
/// anything else without a declared label is named by its subtree's summary, a
/// heading by the same content-only name it has when realized.
fn unrealized(
    tree: &Tree,
    renderer: &Renderer,
    node: NodeRef<'_>,
    role: Role,
    declared: Option<&Accessibility>,
) -> gpui::accesskit::Node {
    if Shape::of_node(node) == Shape::Input {
        let value = tree
            .edit_state(node.id())
            .unwrap_or_else(|| unreachable!("a TextInput owns edit state"))
            .text();
        let mut described = describe(role, Some(NodeText::Value(value)), declared, Shape::Input);
        super::input_semantics(&mut described, node, renderer);
        return described;
    }
    let labelled = declared.is_some_and(|declaration| declaration.label.is_some());
    let summary = if !renderer.tables.is_empty() && renderer.accessibility_row_table(node).is_some()
    {
        None
    } else {
        derived_name(tree, renderer, node, role, declared)
            .or_else(|| (!labelled).then(|| summary(tree, node, Scope::Subtree)))
    };
    describe(
        role,
        summary.as_deref().map(NodeText::Content),
        declared,
        Shape::of_node(node),
    )
}

/// Which descendants a [`summary`] reads.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Scope {
    /// Everything a row or a switch shows, nested controls' labels and field values
    /// included: such a node is read as one control, or has no children to read.
    Subtree,
    /// Only the content that titles a heading: nested controls (see [`is_control`])
    /// are skipped with their subtrees, since they publish as separate elements with
    /// their own names, and folding "Mark section 2" into a heading's title would
    /// announce an action label as part of every section title.
    Content,
}

/// The text of `root`'s subtree in tree order, for a node that has no layout to read
/// or that the platform does not name from its children. Raw text inside one
/// paragraph joins as written; paragraphs, fields and labelled descendants are
/// separated by one space. A descendant's declared label replaces its subtree, as it
/// would replace it as a name. Display-hidden and accessibility-hidden subtrees are
/// skipped, as are nested Steppers under either scope and other nested controls
/// under [`Scope::Content`]. At most
/// `MAX_SUMMARY_NODES` nodes are visited and the result is cut at a character
/// boundary to `MAX_ACCESSIBILITY_TEXT_BYTES`.
pub(super) fn summary(tree: &Tree, root: NodeRef<'_>, scope: Scope) -> String {
    let mut result = String::new();
    let mut text = Summary::new(|piece: &str| {
        result.push_str(piece);
        true
    });
    walk_summary(tree, root, scope, &mut text, &mut Vec::new());
    result
}

/// Reuses traversal storage across candidates and stops as soon as a prefix is decided.
pub(in crate::retained) struct PrefixSearch<'tree> {
    pending: Vec<(NodeRef<'tree>, bool)>,
}

impl<'tree> PrefixSearch<'tree> {
    /// Starts a scan with storage that grows only to the bounded traversal demand.
    pub(in crate::retained) fn new() -> Self {
        Self {
            pending: Vec::new(),
        }
    }

    /// Matches the lowercase prefix against exactly the bounded subtree summary.
    pub(in crate::retained) fn matches(
        &mut self,
        tree: &'tree Tree,
        root: NodeRef<'tree>,
        prefix: &str,
    ) -> bool {
        if prefix.is_empty() {
            return true;
        }
        let mut remaining = prefix.chars().peekable();
        let mut matched = true;
        let mut text = Summary::new(|piece: &str| {
            for character in piece.chars().flat_map(char::to_lowercase) {
                if remaining.next() != Some(character) {
                    matched = false;
                    return false;
                }
                if remaining.peek().is_none() {
                    return false;
                }
            }
            true
        });
        walk_summary(tree, root, Scope::Subtree, &mut text, &mut self.pending);
        matched && remaining.next().is_none()
    }
}

fn walk_summary<'tree>(
    tree: &'tree Tree,
    root: NodeRef<'tree>,
    scope: Scope,
    text: &mut Summary<impl FnMut(&str) -> bool>,
    pending: &mut Vec<(NodeRef<'tree>, bool)>,
) {
    pending.clear();
    pending.push((root, false));
    while let Some((node, inline)) = pending.pop() {
        if text.visits >= MAX_SUMMARY_NODES || text.full() {
            break;
        }
        text.visits += 1;
        let properties = props(node);
        if properties.is_some_and(|props| props.hidden) {
            continue;
        }
        let declared = properties.and_then(|props| props.accessibility.as_deref());
        if declared.is_some_and(|declaration| declaration.hidden) {
            continue;
        }
        let nested = node.id() != root.id();
        if nested
            && (matches!(
                node.kind(),
                tansy_core::NodeKind::Element(tansy_core::Kind::Stepper(_))
            ) || (scope == Scope::Content && is_control(node)))
        {
            continue;
        }
        if nested && let Some(label) = declared.and_then(|declaration| declaration.label.as_ref()) {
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
                | tansy_core::Kind::Slider(_)
                | tansy_core::Kind::Stepper(_),
            ) => false,
        };
        if paragraph && !inline {
            text.separate();
        }
        // Nodes beyond the visit budget cannot contribute; retain only the earliest
        // children rather than allocating a stack proportional to sibling count.
        let start = pending.len();
        pending.extend(
            node.children()
                .take(MAX_SUMMARY_NODES - text.visits)
                .map(|child| (child, inline || paragraph)),
        );
        // `start` was the length before extending, so it remains a valid boundary.
        #[allow(clippy::indexing_slicing)]
        pending[start..].reverse();
    }
}

/// Whether `node` is a control that publishes as its own element: a field, slider or stepper,
/// a node whose declared role is interactive, or, without a declared role, a node that
/// takes a press or keyboard focus. A declared non-interactive role (or `none`) wins
/// over `press` and `focusable`, as it does for the published role.
fn is_control(node: NodeRef<'_>) -> bool {
    if matches!(
        node.kind(),
        tansy_core::NodeKind::Element(
            tansy_core::Kind::TextInput(_)
                | tansy_core::Kind::Slider(_)
                | tansy_core::Kind::Stepper(_)
        )
    ) {
        return true;
    }
    let properties = props(node);
    match properties
        .and_then(|props| props.accessibility.as_deref())
        .and_then(|declaration| declaration.role)
    {
        Some(role) => declared_role(role).is_some_and(|role| {
            matches!(
                role,
                Role::Button
                    | Role::ComboBox
                    | Role::Link
                    | Role::CheckBox
                    | Role::Switch
                    | Role::RadioButton
                    | Role::Tab
                    | Role::MenuItem
                    | Role::MenuItemCheckBox
                    | Role::MenuItemRadio
                    | Role::TextInput
            )
        }),
        None => properties.is_some_and(|props| props.press || props.focusable),
    }
}

/// A summary under construction, never longer than `MAX_ACCESSIBILITY_TEXT_BYTES`.
struct Summary<Emit> {
    emit: Emit,
    bytes: usize,
    visits: usize,
    stopped: bool,
    /// A separator is owed before the next non-empty piece.
    separate: bool,
    /// A piece did not fit, so nothing after it may be added.
    cut: bool,
}

impl<Emit: FnMut(&str) -> bool> Summary<Emit> {
    fn new(emit: Emit) -> Self {
        Self {
            emit,
            bytes: 0,
            visits: 0,
            stopped: false,
            separate: false,
            cut: false,
        }
    }

    fn full(&self) -> bool {
        self.stopped || self.cut || self.bytes >= MAX_ACCESSIBILITY_TEXT_BYTES
    }

    fn separate(&mut self) {
        self.separate = self.bytes != 0;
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
            .saturating_sub(self.bytes)
            .saturating_sub(usize::from(separator));
        let end = piece.floor_char_boundary(room.min(piece.len()));
        self.cut = end < piece.len();
        if end == 0 {
            return;
        }
        if separator {
            self.stopped = !(self.emit)(" ");
            self.bytes += 1;
            if self.stopped {
                return;
            }
        }
        self.stopped = !(self.emit)(
            piece
                .get(..end)
                .unwrap_or_else(|| unreachable!("a char boundary")),
        );
        self.bytes += end;
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{create, id, tree};
    use super::*;
    use tansy_core::{AccessibilityRole, AccessibilityText, Kind, Props, TextInputProps};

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
        let root = tree
            .get(id(65_536))
            .unwrap_or_else(|| unreachable!("test row"));
        let result = summary(tree, root, Scope::Subtree);
        let folded = result
            .chars()
            .flat_map(char::to_lowercase)
            .collect::<String>();
        let mut search = PrefixSearch::new();
        for boundary in folded
            .char_indices()
            .map(|(index, _)| index)
            .chain([folded.len()])
        {
            let prefix = folded
                .get(..boundary)
                .unwrap_or_else(|| unreachable!("char boundary"));
            assert!(search.matches(tree, root, prefix), "prefix {prefix:?}");
            assert!(!search.matches(tree, root, &format!("{prefix}\0")));
        }
        result
    }

    #[test]
    fn summary_prefixes_cross_lowercase_expansions_and_paragraph_separators() {
        let mut ops = create(65_536, Kind::View(Props::default()), 0);
        ops.extend(create(65_537, Kind::Text(Props::default()), 65_536));
        ops.extend(create(65_538, Kind::Raw("İSTANBUL".into()), 65_537));
        ops.extend(create(65_539, Kind::Text(Props::default()), 65_536));
        ops.extend(create(65_540, Kind::Raw("Über".into()), 65_539));
        assert_eq!(summarized(&tree(ops)), "İSTANBUL Über");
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
    fn content_summaries_skip_controls_by_published_role_and_read_everything_else() {
        let role = |role: Option<AccessibilityRole>, press: bool, focusable: bool| Props {
            press,
            focusable,
            accessibility: role.map(|role| {
                Box::new(Accessibility {
                    role: Some(role),
                    ..Accessibility::default()
                })
            }),
            ..Props::default()
        };
        let mut ops = create(65_536, Kind::View(Props::default()), 0);
        let mut next = 65_537;
        for (props, text) in [
            // Controls: an undeclared press or focus target, and declared controls.
            (role(None, true, false), "pressed"),
            (role(None, false, true), "focused"),
            (
                role(Some(AccessibilityRole::CheckBox), false, false),
                "checked",
            ),
            (
                role(Some(AccessibilityRole::MenuItem), false, false),
                "menu",
            ),
            (
                role(Some(AccessibilityRole::MenuItemCheckBox), false, false),
                "wrap",
            ),
            (
                role(Some(AccessibilityRole::MenuItemRadio), false, false),
                "small",
            ),
            (
                role(Some(AccessibilityRole::ComboBox), false, false),
                "choice",
            ),
            // Content: a declared role that is not a control wins over press and
            // focus, and `none` publishes nothing of its own, so its text is content.
            (role(Some(AccessibilityRole::None), true, true), "Plain"),
            (role(Some(AccessibilityRole::Text), true, false), "Caption"),
            (
                role(Some(AccessibilityRole::Toolbar), false, false),
                "Tools",
            ),
        ] {
            ops.extend(create(next, Kind::View(props), 65_536));
            ops.extend(create(next + 1, Kind::Text(Props::default()), next));
            ops.extend(create(next + 2, Kind::Raw(text.into()), next + 1));
            next += 3;
        }
        let slider = tansy_core::SliderProps {
            max: 10.0,
            default_value: Some(3.0),
            ..tansy_core::SliderProps::default()
        };
        ops.extend(create(next, Kind::Slider(Box::new(slider)), 65_536));
        let tree = tree(ops);
        let root = tree
            .get(id(65_536))
            .unwrap_or_else(|| unreachable!("test row"));
        assert_eq!(summary(&tree, root, Scope::Content), "Plain Caption Tools");
        assert_eq!(
            summary(&tree, root, Scope::Subtree),
            "pressed focused checked menu wrap small choice Plain Caption Tools"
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

/// Header names live only for one snapshot, including rows without derived state.
/// Lazy indirection keeps the fresh snapshot small and plain surfaces allocation-free.
#[derive(Clone, Default)]
pub(super) struct TableNames {
    cache: Option<Box<TableTitleCache>>,
}

#[derive(Clone, Default)]
struct TableTitleCache {
    by_table: std::collections::HashMap<NodeId, Vec<String>>,
}

impl TableNames {
    fn titles(&mut self, tree: &Tree, renderer: &Renderer, table: NodeId) -> &[String] {
        self.cache
            .get_or_insert_with(Default::default)
            .by_table
            .entry(table)
            .or_insert_with(|| {
                renderer.accessibility_table_titles(tree, table, |pane| {
                    declaration(pane)
                        .and_then(|declared| declared.label.as_ref())
                        .map_or_else(
                            || summary(tree, pane, Scope::Subtree),
                            |label| label.as_str().to_owned(),
                        )
                })
            })
    }

    /// Adds table names without changing roles, children, state or actions.
    pub(super) fn publish(
        &mut self,
        tree: &Tree,
        renderer: &Renderer,
        core: NodeRef<'_>,
        row: bool,
        node: &mut gpui::accesskit::Node,
    ) {
        if renderer.tables.is_empty()
            || declaration(core).is_some_and(|declared| declared.label.is_some())
        {
            return;
        }
        if row {
            if let Some(table) = renderer.accessibility_row_table(core) {
                let label =
                    table_row_semantics(tree, renderer, core, self.titles(tree, renderer, table));
                renderer.count_table_row_name();
                if label.is_empty() {
                    node.clear_label();
                } else {
                    node.set_label(label);
                }
            }
        } else if let Some((table, column)) = renderer.accessibility_cell_column(core)
            && let Some(title) = self
                .titles(tree, renderer, table)
                .get(usize::from(column))
                .filter(|title| !title.is_empty())
        {
            node.set_label(title.clone());
        }
    }
}

/// Keeps the v1 `ListItem` shape while joining cell content in column order.
fn table_row_semantics(
    tree: &Tree,
    renderer: &Renderer,
    row: NodeRef<'_>,
    titles: &[String],
) -> String {
    let mut cells: Vec<_> = row
        .children()
        .filter_map(|cell| {
            renderer
                .accessibility_cell_column(cell)
                .map(|(_, column)| (column, cell))
        })
        .collect();
    cells.sort_by_key(|(column, _)| *column);
    let mut result = String::new();
    let mut visits = 0;
    let mut pending = Vec::new();
    for (column, cell) in cells {
        if visits >= MAX_SUMMARY_NODES || result.len() >= MAX_ACCESSIBILITY_TEXT_BYTES {
            break;
        }
        let mut content = String::new();
        let mut text = Summary::new(|piece: &str| {
            content.push_str(piece);
            true
        });
        text.visits = visits;
        if let Some(label) = declaration(cell).and_then(|declared| declared.label.as_ref()) {
            text.visits += 1;
            if !props(cell).is_some_and(|props| props.hidden)
                && !declaration(cell).is_some_and(|declared| declared.hidden)
            {
                text.push(label.as_str());
            }
        } else {
            walk_summary(tree, cell, Scope::Subtree, &mut text, &mut pending);
        }
        visits = text.visits;
        if content.is_empty() {
            continue;
        }
        let title = titles.get(usize::from(column)).map_or("", String::as_str);
        let separator = if result.is_empty() { "" } else { ", " };
        for piece in [
            separator,
            title,
            if title.is_empty() { "" } else { ": " },
            &content,
        ] {
            let room = MAX_ACCESSIBILITY_TEXT_BYTES - result.len();
            let end = piece.floor_char_boundary(room.min(piece.len()));
            result.push_str(
                piece
                    .get(..end)
                    .unwrap_or_else(|| unreachable!("bounded character boundary")),
            );
            if end < piece.len() {
                return result;
            }
        }
    }
    result
}
