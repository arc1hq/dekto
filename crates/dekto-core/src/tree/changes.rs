//! Commit reports: the `ChangeSet` an accepted batch returns and the journal scan
//! that builds it.

use super::{Node, NodeKind, NumericProps, ReportMark, Slot, Tree, Undo, common_props};
use crate::node_hash::{NodeMap, NodeSet};
use crate::{FIRST_NODE_ID, Kind, NodeId, Props};
use std::num::NonZeroU32;

#[cfg(test)]
mod tests;

/// A `set_split_pane` that a commit accepted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PaneCommand {
    /// The commanded pane, which a later op of the batch may have destroyed.
    pub id: NodeId,
    /// Whether the command gave the pane a size, not only a collapsed state.
    pub sized: bool,
}

/// Owned invalidations from one successful commit. IDs in each collection are unique;
/// collection order is unspecified unless a field states it. `live` and `destroyed` are
/// disjoint.
///
/// Read only the indicated live nodes in the post-commit tree. Initialize created nodes
/// in full, then refresh flagged fields. Re-read each flagged parent's children once,
/// after allocating all created nodes and before retiring destroyed derived state.
/// Descendant invalidation (inheritance, layout, measurement) is consumer policy.
/// Native root registration is separate: initialize roots when registering them. Roots
/// `open_window` opened or closed are reported in `windows` (MW-1).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "each flag invalidates a different consumer and any combination is valid"
)]
pub struct ChangeSet {
    /// At least one root's final menu differs from its pre-commit declaration.
    pub menu_bar: bool,
    /// At least one root's final status items differ from its pre-commit declaration
    /// (TRAY-1).
    pub status_items: bool,
    /// At least one root's final window declaration differs from its pre-commit state.
    pub window: bool,
    /// Accepted pane commands in op order, at most one per pane. State has already been
    /// applied. Consumers keep surviving panes that one sized rigid during the next
    /// resolution; destroyed targets may be ignored.
    pub split_requests: Vec<PaneCommand>,
    /// Accepted one-shot scroll requests in op order, at most one per target. After this
    /// commit each target is a list, or a View without one that has exactly one scroll
    /// axis (CTL-1), which takes no index; only the View's request may be animated.
    /// Consumers act on each once and never treat it as retained state.
    pub list_scrolls: Vec<crate::ListScroll>,
    /// Accepted focus requests in op order, any number per target (CTL-1). Each names an
    /// element with props that is live after this commit; whether it can take focus is the
    /// consumer's question. Consumers fold them in order, act on the result once and never
    /// treat them as retained state.
    pub focuses: Vec<crate::FocusRequest>,
    /// Accepted logical edits after the last mode reset, in op order, at most one per list.
    pub list_splices: Vec<(NodeId, Box<[crate::ListSplice]>)>,
    /// Lists that were there before this commit and whose logical row declaration began or
    /// started over in it, or ended, once each: nothing known of such a list's earlier rows
    /// holds. A list that only starts another selection is not among them, though
    /// `retired_channels` names it too.
    pub list_resets: Vec<NodeId>,
    /// Structural edge invalidations recorded only for selectable-list children.
    pub selection_edges: Vec<SelectionEdge>,
    /// Final live nodes requiring initialization or refresh, once per identity.
    pub live: Vec<NodeChange>,
    /// Every formerly live destroyed identity, including subtree descendants.
    /// Nodes created and destroyed within this commit are omitted: no consumer state
    /// existed for them. Slot reuse never merges different identities.
    pub destroyed: Vec<NodeId>,
    /// Identities whose pending latest values are all void: destroyed nodes that owned a
    /// latest channel, Views whose split, logical rows or selection was reset, and
    /// survivors that gave up `layout_change` or `at_end_change` and own no channel any
    /// more. Nodes created in the same commit are excluded.
    ///
    /// Retirement drops every channel of a node. A survivor that still declares
    /// `layout_change` or `at_end_change` therefore loses those pending values too:
    /// whoever posts them must treat it as never reported and post its value again.
    pub retired_channels: Vec<NodeId>,
    /// Slider and Stepper `value_change` snapshots: controlled sync replies, then
    /// native range-patch snapshots in op order.
    pub slider_events: Vec<crate::Event>,
    /// One final selection snapshot per surviving list, controlled replies first.
    pub selection_events: Vec<crate::Event>,
    /// True if this commit created an Image, even if a later op destroyed it.
    /// False guarantees consumers can skip kind reads for created Images.
    pub created_images: bool,
    /// Windows whose open state differs from before the commit, in op order, once per
    /// root (MW-1). A window opened and closed in the same commit is not reported. An
    /// opened root never appears in `live` as created (only with `children` once
    /// content is attached), and a closed root never appears in `destroyed`.
    pub windows: Vec<crate::WindowChange>,
}

/// A row whose sibling edges were touched while its parent declared selection.
/// Records may repeat and may name destroyed rows or lists; consumers group once
/// per commit and compare final edges against their retained pre-commit row space.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SelectionEdge {
    /// The selectable parent at the time of the structural edit.
    pub list: NodeId,
    /// The edited row or an immediate neighbour whose sibling edge changed.
    pub row: NodeId,
}

/// Final-state invalidations for one live identity. Content and parent flags compare
/// pre-commit and post-commit values; reverting a value produces no invalidation.
/// Child-list flags conservatively include structural edits that cancel each other,
/// avoiding a scan or copy of an untouched sibling list during report construction.
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent invalidations can coexist; the flags are not exclusive states"
)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NodeChange {
    /// Stable identity to query after the commit.
    pub id: NodeId,
    /// Newly created; initialize all fields, regardless of the other flags.
    pub created: bool,
    /// The complete style changed. `layout_style` tells whether layout did too.
    pub style: bool,
    /// Some field `Style::same_layout` classifies as layout changed, net over the
    /// commit, in `style` or in any of the hover, pressed and focus overlays, whether
    /// or not that overlay is active. Implies at least one of those four flags; when
    /// it is false, the style changes are paint-only.
    pub layout_style: bool,
    /// The hover overlay changed.
    pub hover_style: bool,
    /// Whether focus-visible styling changed.
    pub focus_style: bool,
    /// The pressed overlay changed.
    pub pressed_style: bool,
    /// Native press, context-menu, selection or layout interest changed; all but the last
    /// decide hit regions and inline-span targets. `layout_change` (CTL-1) shares the flag
    /// because the record has no spare bit.
    pub press: bool,
    /// Which input focuses the node changed ([`crate::Focusable`]).
    pub focusable: bool,
    /// Hidden state changed.
    pub hidden: bool,
    /// Scroll axes changed, or a View's `stick_to_end` or `at_end_change` (CTL-1), which
    /// share the flag because the record has no spare bit.
    pub scroll: bool,
    /// List configuration changed or windowed mode reset within this batch.
    /// A surviving windowed list also in `list_resets` needs a fresh logical index.
    pub list: bool,
    /// Logical row declaration changed.
    pub list_rows: bool,
    /// Input declaration changed; the live edit buffer is preserved.
    pub input: bool,
    /// Image source, geometry or lifecycle interests changed.
    pub image: bool,
    /// The activity indicator animation declaration changed.
    pub indicator: bool,
    /// Slider or Stepper declaration or live value changed.
    pub slider: bool,
    /// The accessibility declaration changed. It affects layout never and paint only
    /// through a focus group cell's `selected` state, which decides whether the cell's
    /// `selected_style` overlays apply (v49).
    pub accessibility: bool,
    /// The declared tooltip text changed, net over the commit. Always reported with
    /// `accessibility`; unlike the rest of the declaration it decides whether the node
    /// takes hover, so it is a separate flag.
    pub tooltip: bool,
    // Layer and focus-group changes share a byte to preserve the 32-byte record.
    declaration_changes: u8,
    /// A `set_input_state` on this controlled input needs a reply snapshot. Unlike the
    /// other flags it is reported for created nodes too, because JS cannot know the
    /// revision an accepted request produced.
    pub input_reply: Option<InputReply>,
    /// A controlled Slider or Stepper request needs a current sync snapshot.
    pub slider_reply: Option<SliderReply>,
    /// Raw text content changed.
    pub text: bool,
    /// Parent identity changed, including attachment and detachment.
    pub parent: bool,
    /// Ordered children may have changed; re-read once for this parent per commit.
    pub children: bool,
}

impl NodeChange {
    const LAYER_CHANGED: u8 = 1;
    const FOCUS_GROUP_CHANGED: u8 = 2;
    const DROP_STYLE_CHANGED: u8 = 4;
    const SELECTED_STYLE_CHANGED: u8 = 8;
    const SELECTION_CHANGED: u8 = 16;
    const SELECTION_ACK: u8 = 32;
    const SELECTION_RESYNC: u8 = 64;
    // Shared by split, split_pane, outline_row, table, table_cell and toolbar: the
    // record has no spare bit.
    const SPLIT_OR_OUTLINE_CHANGED: u8 = 128;

    /// Whether the node's `split`, `split_pane`, `outline_row`, `table`, `table_cell` or
    /// `toolbar` (v58) declaration changed, net over the commit. The six share one bit
    /// to keep the 32-byte record; a consumer re-reads all six declarations, which costs
    /// O(1).
    #[must_use]
    pub const fn split(self) -> bool {
        self.declaration_changes & Self::SPLIT_OR_OUTLINE_CHANGED != 0
    }

    /// Same shared bit as [`NodeChange::split`], named for outline row consumers: the
    /// `outline_row` declaration may have changed, net over the commit. An equal
    /// re-declaration reports nothing. Created rows with a final declaration also
    /// report this bit, allowing flag-only discovery. The list's `outline` flag
    /// is part of its list configuration and reports through `list` instead.
    #[must_use]
    pub const fn outline_row(self) -> bool {
        self.split()
    }

    /// Same shared bit as [`NodeChange::split`], named for table consumers: the
    /// `table` or `table_cell` declaration may have changed, net over the commit. An
    /// equal re-declaration or a change reverted within the commit reports nothing.
    /// Created nodes with a final declaration also report this bit, allowing
    /// flag-only discovery. A table's shape (its children) reports through `children`.
    #[must_use]
    pub const fn table(self) -> bool {
        self.split()
    }

    /// Why this list owes a controlled selection reply, including created lists.
    #[must_use]
    pub const fn selection_reply(self) -> Option<SelectionReply> {
        if self.declaration_changes & Self::SELECTION_ACK != 0 {
            Some(SelectionReply::Ack)
        } else if self.declaration_changes & Self::SELECTION_RESYNC != 0 {
            Some(SelectionReply::Resync)
        } else {
            None
        }
    }

    /// Whether live list selection changed in this commit.
    #[must_use]
    pub const fn selection(self) -> bool {
        self.declaration_changes & Self::SELECTION_CHANGED != 0
    }

    /// Whether the selected-row overlay changed.
    #[must_use]
    pub const fn selected_style(self) -> bool {
        self.declaration_changes & Self::SELECTED_STYLE_CHANGED != 0
    }

    /// Whether the resolved drop-target overlay or the inactive-window overlay (v53)
    /// changed, net over the commit. The two share one bit to keep the 32-byte record;
    /// a consumer re-reads both overlays, which costs O(1). A created node reports it
    /// when it declares a non-empty `inactive_style` (see [`NodeChange::inactive_style`]).
    #[must_use]
    pub const fn drop_style(self) -> bool {
        self.declaration_changes & Self::DROP_STYLE_CHANGED != 0
    }

    /// Same shared bit as [`NodeChange::drop_style`], named for inactive-window
    /// consumers: the `inactive_style` overlay (v53) may have changed, net over the
    /// commit. Created nodes whose final props declare a non-empty overlay also report
    /// this bit, so consumers can index declarations without reading props.
    #[must_use]
    pub const fn inactive_style(self) -> bool {
        self.drop_style()
    }

    /// Whether the overlay layer declaration changed, including open and animation.
    #[must_use]
    pub const fn layer(self) -> bool {
        self.declaration_changes & Self::LAYER_CHANGED != 0
    }

    /// Whether the native focus-group declaration, its `focus_entry` position (v52) or
    /// the `default_action` declaration (HUE-1) changed, net over the commit, without
    /// layout or paint invalidation. The three, which only keys read, share one bit to
    /// keep the 32-byte record. A created node reports it when it declares
    /// `default_action` (see [`NodeChange::default_action`]).
    #[must_use]
    pub const fn focus_group(self) -> bool {
        self.declaration_changes & Self::FOCUS_GROUP_CHANGED != 0
    }

    /// Same shared bit as [`NodeChange::focus_group`], named for default-button consumers:
    /// the `default_action` declaration may have changed, net over the commit. Created
    /// nodes that declare it also report this bit, so consumers can index declarations
    /// without reading props.
    #[must_use]
    pub const fn default_action(self) -> bool {
        self.focus_group()
    }

    fn new(id: NodeId) -> Self {
        Self {
            id,
            created: false,
            style: false,
            layout_style: false,
            hover_style: false,
            focus_style: false,
            pressed_style: false,
            press: false,
            focusable: false,
            hidden: false,
            scroll: false,
            list: false,
            list_rows: false,
            input: false,
            image: false,
            indicator: false,
            slider: false,
            accessibility: false,
            tooltip: false,
            declaration_changes: 0,
            input_reply: None,
            slider_reply: None,
            text: false,
            parent: false,
            children: false,
        }
    }
}

/// Why a controlled list selection request needs a sync snapshot.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SelectionReply {
    /// The current request changed the selection and advanced its revision once.
    Ack,
    /// The request was stale; the retained selection is unchanged.
    Resync,
}

/// Why a controlled input needs a `sync` snapshot after a commit. At most one
/// `set_input_state` per input is accepted per batch, so each input has one reply.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InputReply {
    /// The request replaced the live text or selection and advanced the edit revision
    /// once. The live edit state changed, so derived text layout is stale.
    Ack,
    /// The request was stale, or arrived during composition and would have changed
    /// the state, so nothing changed; JS learns the current state instead.
    Resync,
}

/// Whether raw text `node` ends the commit with other content than it had before the op
/// that journaled `undo`. `replaced` is the next `Undo::Text` of the node after `undo`.
fn text_differs(undo: &Undo, replaced: Option<&Undo>, node: &Node) -> bool {
    let NodeKind::Element(Kind::Raw(current)) = &node.kind else {
        unreachable!("a text op's target is raw and never changes kind");
    };
    match (undo, replaced) {
        (Undo::Text { text, .. }, _) => text != current,
        // Only appends lie between the two ops, so the content before `undo` begins
        // what the replacement took away. They all grew it, so at most one of them has a
        // `kept` as long as the final content and compares bytes.
        (Undo::AppendedText { kept, .. }, Some(Undo::Text { text, .. })) => {
            text.as_bytes().get(..*kept) != Some(current.as_bytes())
        }
        (Undo::AppendedText { .. }, None) => true,
        _ => unreachable!("only text ops change raw text"),
    }
}

impl Tree {
    fn text_only_changes(&self, journal: &[Undo]) -> Option<ChangeSet> {
        if !self.batch.outputs.scrolls.is_empty() {
            return None;
        }
        if let [undo @ (Undo::Text { slot, .. } | Undo::AppendedText { slot, .. })] = journal {
            let node = self.slots.get(*slot);
            return Some(ChangeSet {
                menu_bar: false,
                status_items: false,
                window: false,
                live: if text_differs(undo, None, node) {
                    let mut change = NodeChange::new(node.id);
                    change.text = true;
                    vec![change]
                } else {
                    Vec::new()
                },
                destroyed: Vec::new(),
                retired_channels: Vec::new(),
                slider_events: Vec::new(),
                selection_events: Vec::new(),
                created_images: false,
                list_splices: Vec::new(),
                list_resets: Vec::new(),
                selection_edges: Vec::new(),
                list_scrolls: Vec::new(),
                focuses: Vec::new(),
                split_requests: Vec::new(),
                windows: Vec::new(),
            });
        }
        None
    }

    fn declaration_changes(&self, journal: &[Undo]) -> ChangeSet {
        let mut changes = ChangeSet::default();
        let mut menu_roots = NodeSet::default();
        let mut status_roots = NodeSet::default();
        let mut window_roots = NodeSet::default();
        for undo in journal {
            match undo {
                Undo::MenuBar { root, previous } if menu_roots.insert(*root) => {
                    changes.menu_bar |= previous.as_deref() != self.declarations.menu(*root);
                }
                Undo::StatusItems { root, previous } if status_roots.insert(*root) => {
                    changes.status_items |=
                        previous.as_deref() != self.declarations.status_items(*root);
                }
                Undo::Window { root, previous } if window_roots.insert(*root) => {
                    changes.window |= previous.as_deref() != self.declarations.window(*root);
                }
                _ => {}
            }
        }
        changes
    }

    pub(super) fn changes(
        &mut self,
        journal: &[Undo],
        previous_high_water: Option<NodeId>,
    ) -> ChangeSet {
        // Text-only commits are common and need neither deduplication nor identity
        // reconstruction. Avoid scratch bookkeeping and allocate exactly one result.
        if let Some(changes) = self.text_only_changes(journal) {
            return changes;
        }
        let mut changes = self.declaration_changes(journal);
        self.marks
            .0
            .resize(self.slots.0.len(), ReportMark::default());
        let is_created = |id: NodeId| {
            id.get() >= FIRST_NODE_ID && previous_high_water.is_none_or(|previous| id > previous)
        };
        // Crossing a destruction supplies the historical identity until its creation is
        // crossed. A retired identity cannot contribute live invalidations, even if its
        // slot now holds a replacement. Each final live slot has one output index.
        for (position, undo) in journal.iter().enumerate().rev() {
            match undo {
                Undo::Selection {
                    id, slot, previous, ..
                } => {
                    self.selection_change(*id, *slot, previous.as_ref(), &mut changes, is_created);
                }
                Undo::Rows {
                    id, slot, previous, ..
                } => {
                    let rows_differ = previous.as_ref() != self.rows.get(id);
                    self.update_change(*slot, &mut changes, is_created, |change, _| {
                        change.list_rows = rows_differ;
                    });
                }
                Undo::Destroyed { slot, node, .. } => {
                    self.destroyed_change(*slot, node, &mut changes, is_created);
                }
                Undo::Created { slot, .. } => self.created_change(*slot, &mut changes),
                Undo::OpenedWindow { slot, .. } => self.cross_window(*slot, None),
                Undo::ClosedWindow { slot, closed } => {
                    self.cross_window(*slot, Some(closed.node.id));
                }
                Undo::InputApplied { slot, .. } => {
                    self.reply_change(*slot, &mut changes, InputReply::Ack);
                }
                Undo::InputResync { slot } => {
                    self.reply_change(*slot, &mut changes, InputReply::Resync);
                }
                // Native concealment is not a declaration; a pruned child's bar, role or
                // parent change reports through that change.
                Undo::Pane { .. }
                | Undo::Concealed { .. }
                | Undo::MenuBar { .. }
                | Undo::StatusItems { .. }
                | Undo::Window { .. }
                | Undo::NumericRequest { .. } => {}
                Undo::SelectionReply { id, reply } => {
                    self.selection_reply_change(*id, *reply, &mut changes);
                }
                Undo::SliderReply { slot, reply } => {
                    self.slider_reply_change(*slot, &mut changes, *reply);
                }
                Undo::NumericPatch { slot, props, .. } => {
                    self.update_change(*slot, &mut changes, is_created, |change, node| {
                        change.slider = numeric_props_differ(&node.kind, props);
                    });
                }
                Undo::Indicator { slot, animating } => {
                    self.indicator_change(*slot, *animating, &mut changes, is_created);
                }
                Undo::Image { slot, props } => {
                    self.image_change(*slot, props, &mut changes, is_created);
                }
                Undo::Input { slot, props } => {
                    self.input_change(*slot, props, &mut changes, is_created);
                }
                Undo::Props { slot, props, .. } => {
                    self.props_change(*slot, props, &mut changes, is_created);
                }
                Undo::Text { slot, .. } | Undo::AppendedText { slot, .. } => {
                    let replaced = self.replaced_text(*slot, journal, position, undo);
                    self.update_change(*slot, &mut changes, is_created, |change, node| {
                        change.text = text_differs(undo, replaced, node);
                    });
                }
                Undo::Attached { parent, child } | Undo::Removed { parent, child, .. } => {
                    let parent_survives =
                        self.marks.entry(*parent, self.revision).retired.is_none();
                    self.update_change(*parent, &mut changes, is_created, |change, _| {
                        change.children = true;
                    });
                    self.update_change(*child, &mut changes, is_created, |change, node| {
                        change.parent = if matches!(undo, Undo::Attached { .. }) {
                            node.parent.is_some()
                        } else {
                            // Slot equality implies identity equality only while the
                            // historical parent is still the final occupant.
                            node.parent != Some(*parent) || !parent_survives
                        };
                    });
                }
            }
        }
        Self::rows_changes(journal, &mut changes, is_created);
        self.slider_events(journal, &mut changes);
        self.selection_events(journal, &mut changes);
        changes.live.retain(has_changes);
        changes
    }

    fn rows_changes(
        journal: &[Undo],
        changes: &mut ChangeSet,
        is_created: impl Fn(NodeId) -> bool,
    ) {
        // Keep only edits belonging to the final incarnation. Recording reset
        // positions avoids rescanning the journal for each list or splice.
        let mut last_reset = NodeMap::default();
        let mut retired: NodeSet = changes.retired_channels.iter().copied().collect();
        for (position, undo) in journal.iter().enumerate() {
            if let Undo::Props {
                retired_split: Some(id),
                ..
            } = undo
                && !is_created(*id)
                && retired.insert(*id)
            {
                changes.retired_channels.push(*id);
            }
            if let Undo::Rows {
                id,
                reset: true,
                previous,
                ..
            } = undo
            {
                last_reset.insert(*id, position);
                if previous.is_some() && !is_created(*id) && retired.insert(*id) {
                    changes.retired_channels.push(*id);
                }
            }
            if let Undo::Selection {
                id,
                previous: Some(_),
                reset: true,
                ..
            } = undo
                && !is_created(*id)
                && retired.insert(*id)
            {
                changes.retired_channels.push(*id);
            }
        }
        for change in &mut changes.live {
            if last_reset.contains_key(&change.id) {
                change.list = true;
                change.list_rows = true;
                if !change.created {
                    changes.list_resets.push(change.id);
                }
            }
        }
        for (position, undo) in journal.iter().enumerate() {
            if let Undo::Rows { id, splices, .. } = undo
                && !splices.is_empty()
                && last_reset.get(id).is_none_or(|reset| position > *reset)
            {
                changes.list_splices.push((*id, splices.clone()));
            }
        }
    }

    /// Slider and Stepper snapshots share one ordered collection: every controlled
    /// sync reply first, then native range-patch snapshots of both kinds in op order.
    fn slider_events(&self, journal: &[Undo], changes: &mut ChangeSet) {
        for change in &changes.live {
            if change.slider_reply.is_some() {
                let (value, revision, _) = self
                    .get(change.id)
                    .and_then(|node| numeric_state(node.kind()))
                    .unwrap_or_else(|| unreachable!("slider or stepper reply owns state"));
                changes.slider_events.push(crate::Event {
                    node: change.id,
                    kind: crate::EventKind::ValueChange(
                        crate::ValueChange::new(value, revision)
                            .unwrap_or_else(|_| unreachable!("validated numeric state"))
                            .with_sync(true),
                    ),
                });
            }
        }
        let mut emitted = NodeSet::default();
        for undo in journal {
            let Undo::NumericPatch { id, props, .. } = undo else {
                continue;
            };
            let id = *id;
            let previous_revision = props.revision();
            let Some(node) = self.get(id) else {
                continue;
            };
            let (value, revision, posts) = numeric_state(node.kind())
                .unwrap_or_else(|| unreachable!("live numeric journal identity changed kind"));
            if previous_revision != revision && posts && emitted.insert(id) {
                changes.slider_events.push(crate::Event {
                    node: id,
                    kind: crate::EventKind::ValueChange(
                        crate::ValueChange::new(value, revision)
                            .unwrap_or_else(|_| unreachable!("validated numeric state")),
                    ),
                });
            }
        }
    }

    /// Crosses a destruction in the reverse journal scan: reports a formerly live
    /// identity and supplies it to the slot until its creation is crossed.
    fn destroyed_change(
        &mut self,
        slot: Slot,
        node: &Node,
        changes: &mut ChangeSet,
        is_created: impl Fn(NodeId) -> bool,
    ) {
        if !is_created(node.id) {
            changes.destroyed.push(node.id);
            if owns_latest_channel(&node.kind) {
                changes.retired_channels.push(node.id);
            }
        }
        let mark = self.marks.entry(slot, self.revision);
        mark.retired = Some(node.id);
        mark.channel_retired = owns_latest_channel(&node.kind);
    }

    /// Crosses a window root's registration (`closed` is `None`) or its close in the
    /// reverse journal scan (MW-1). A closed root reports through `windows`, never
    /// `destroyed`, and its earlier child edits must not read the emptied slot. An opened
    /// root is never reported created, as native registration is not; crossing its
    /// registration ends what a later close retired.
    fn cross_window(&mut self, slot: Slot, closed: Option<NodeId>) {
        let mark = self.marks.entry(slot, self.revision);
        mark.retired = closed;
        mark.channel_retired = false;
    }

    /// Reports a creation unless a later destruction in this commit retired it.
    fn created_change(&mut self, slot: Slot, changes: &mut ChangeSet) {
        let mark = self.marks.entry(slot, self.revision);
        if mark.retired.is_none() {
            let node = self.slots.get(slot);
            let id = node.id;
            // Reuse the creation's existing slot read so consumers can discover
            // outline rows by flag without looking up every ordinary creation.
            // Inactive-window overlays (v53) and default buttons (HUE-1) are discovered
            // the same way.
            let declared = common_props(&node.kind).map_or(0, |props| {
                (u8::from(
                    props.outline_row.is_some()
                        || props.table.is_some()
                        || props.table_cell.is_some(),
                ) * NodeChange::SPLIT_OR_OUTLINE_CHANGED)
                    | (u8::from(!props.inactive_style.is_empty()) * NodeChange::DROP_STYLE_CHANGED)
                    | (u8::from(props.default_action) * NodeChange::FOCUS_GROUP_CHANGED)
            });
            // Only the reply methods index a created node, for its reply.
            if let Some(index) = mark.change {
                #[expect(
                    clippy::indexing_slicing,
                    reason = "only the update methods create indices, and retain runs after all edits"
                )]
                let change = &mut changes.live[index];
                debug_assert_eq!(change.id, id);
                change.created = true;
                change.declaration_changes |= declared;
            } else {
                let mut change = NodeChange::new(id);
                change.created = true;
                change.declaration_changes |= declared;
                changes.live.push(change);
            }
        }
        mark.retired = None;
    }

    /// Records the reply a `set_input_state` owes its input, including a node created
    /// in this commit (hence `|_| false`); a node destroyed later in the commit gets none.
    fn reply_change(&mut self, slot: Slot, changes: &mut ChangeSet, reply: InputReply) {
        self.update_change(
            slot,
            changes,
            |_| false,
            |change, _| {
                // The batch accepts one request per input, so no reply is overwritten.
                debug_assert!(change.input_reply.is_none());
                change.input_reply = Some(reply);
            },
        );
    }

    /// Records the reply a controlled Slider or Stepper request owes, under the same
    /// rules as [`Tree::reply_change`]. An `Ack` also reports the changed live value.
    fn slider_reply_change(&mut self, slot: Slot, changes: &mut ChangeSet, reply: SliderReply) {
        self.update_change(
            slot,
            changes,
            |_| false,
            |change, _| {
                // The batch accepts one request per slider, so no reply is overwritten.
                debug_assert!(change.slider_reply.is_none());
                change.slider_reply = Some(reply);
                change.slider |= reply == SliderReply::Ack;
            },
        );
    }

    /// The next `Undo::Text` of `slot` after `undo`, the entry at `position` that the reverse
    /// scan of `journal` is crossing. If `undo` is one itself, it is the next for the
    /// entries before it. A slot that changes its node within the batch mixes the entries
    /// of both, and `update_change` reports neither: one is destroyed, the other created.
    fn replaced_text<'journal>(
        &mut self,
        slot: Slot,
        journal: &'journal [Undo],
        position: usize,
        undo: &Undo,
    ) -> Option<&'journal Undo> {
        let mark = self.marks.entry(slot, self.revision);
        let replaced = mark.replaced_text.map(|after| {
            journal
                .get(after.get() as usize - 1)
                .unwrap_or_else(|| unreachable!("a mark of this revision holds a crossed position"))
        });
        if matches!(undo, Undo::Text { .. }) {
            let after = u32::try_from(position + 1)
                .ok()
                .and_then(NonZeroU32::new)
                .unwrap_or_else(|| {
                    unreachable!("the op limit bounds the journal far below u32::MAX")
                });
            mark.replaced_text = Some(after);
        }
        replaced
    }

    fn update_change(
        &mut self,
        slot: Slot,
        changes: &mut ChangeSet,
        is_created: impl Fn(NodeId) -> bool,
        edit: impl FnOnce(&mut NodeChange, &Node),
    ) {
        let mark = self.marks.entry(slot, self.revision);
        if let Some(retired) = mark.retired {
            // Reverse traversal has already visited this identity's destruction.
            debug_assert!(!self.ids.contains_key(&retired));
            return;
        }
        let node = self.slots.get(slot);
        if is_created(node.id) {
            return;
        }
        let index = *mark.change.get_or_insert_with(|| {
            let index = changes.live.len();
            changes.live.push(NodeChange::new(node.id));
            index
        });
        #[expect(
            clippy::indexing_slicing,
            reason = "only this method creates indices, and retain runs after all edits finish"
        )]
        edit(&mut changes.live[index], node);
    }

    fn props_change(
        &mut self,
        slot: Slot,
        props: &Props,
        changes: &mut ChangeSet,
        is_created: impl Fn(NodeId) -> bool,
    ) {
        // A patch that gave up a channel must not strand the value posted on it: neither
        // when the node is destroyed later in the commit, nor when it survives without a
        // channel, because no later commit would retire it then. A survivor that still
        // owns a channel keeps its pending values and is retired when it gives up the last.
        let mark = self.marks.entry(slot, self.revision);
        let abandoned = if let Some(id) = mark.retired {
            declares_latest_channel(props).then_some(id)
        } else {
            let node = self.slots.get(slot);
            ((props.layout_change || props.at_end_change) && !owns_latest_channel(&node.kind))
                .then_some(node.id)
        };
        if let Some(id) = abandoned
            && !is_created(id)
            && !mark.channel_retired
        {
            changes.retired_channels.push(id);
            mark.channel_retired = true;
        }
        self.update_change(slot, changes, is_created, |change, node| {
            let current = common_props(&node.kind)
                .unwrap_or_else(|| unreachable!("props journal identity changed kind"));
            common_changes(change, props, current);
        });
    }

    fn input_change(
        &mut self,
        slot: Slot,
        props: &crate::TextInputProps,
        changes: &mut ChangeSet,
        is_created: impl Fn(NodeId) -> bool,
    ) {
        self.update_change(slot, changes, is_created, |change, node| {
            let NodeKind::Element(Kind::TextInput(current)) = &node.kind else {
                unreachable!("input journal changed kind")
            };
            change.input = props != current.as_ref();
        });
    }

    fn indicator_change(
        &mut self,
        slot: Slot,
        animating: bool,
        changes: &mut ChangeSet,
        is_created: impl Fn(NodeId) -> bool,
    ) {
        self.update_change(slot, changes, is_created, |change, node| {
            let NodeKind::Element(Kind::ActivityIndicator(current)) = &node.kind else {
                unreachable!("indicator journal changed kind");
            };
            change.indicator = animating != current.animating;
        });
    }

    fn image_change(
        &mut self,
        slot: Slot,
        props: &crate::ImageProps,
        changes: &mut ChangeSet,
        is_created: impl Fn(NodeId) -> bool,
    ) {
        self.update_change(slot, changes, is_created, |change, node| {
            let NodeKind::Element(Kind::Image(current)) = &node.kind else {
                unreachable!("image journal changed kind")
            };
            change.image = props.source != current.source
                || props.resize_mode != current.resize_mode
                || props.load_start != current.load_start
                || props.load != current.load
                || props.error != current.error;
        });
    }

    fn selection_events(&self, journal: &[Undo], changes: &mut ChangeSet) {
        // Ordinary commits do not scan the journal for a feature the tree does not use.
        if self.selections.is_empty() {
            return;
        }
        let mut candidates = NodeSet::default();
        let mut replies = NodeSet::default();
        let mut ordered = Vec::new();
        for undo in journal {
            if let Undo::SelectionReply { id, reply } = undo {
                debug_assert!(matches!(
                    reply,
                    SelectionReply::Ack | SelectionReply::Resync
                ));
                if replies.insert(*id) {
                    ordered.push(*id);
                }
            }
        }
        candidates.extend(replies.iter().copied());
        let mut selection_seen = NodeSet::default();
        let mut rows_seen = NodeSet::default();
        for undo in journal {
            let id = match undo {
                // A reset starts a new selection epoch even when its final value
                // equals the old empty state; JS must replace its old revision.
                Undo::Selection {
                    id, reset: true, ..
                } => Some(*id),
                Undo::Selection { id, previous, .. }
                    if selection_seen.insert(*id)
                        && previous.as_ref() != self.selections.get(id) =>
                {
                    Some(*id)
                }
                Undo::Rows { id, previous, .. }
                    if rows_seen.insert(*id)
                        && previous.as_ref().map(crate::ListRowsState::revision)
                            != self.rows.get(id).map(crate::ListRowsState::revision) =>
                {
                    Some(*id)
                }
                _ => None,
            };
            if let Some(id) = id
                && candidates.insert(id)
            {
                ordered.push(id);
            }
        }
        for id in ordered {
            if let Some(selection) = self.selections.get(&id) {
                let rows = self
                    .rows
                    .get(&id)
                    .unwrap_or_else(|| unreachable!("selectable list owns rows"));
                changes.selection_events.push(crate::Event {
                    node: id,
                    kind: crate::EventKind::SelectionChange(Box::new(
                        selection.snapshot(rows.revision(), replies.contains(&id)),
                    )),
                });
            }
        }
    }

    fn selection_reply_change(
        &mut self,
        id: NodeId,
        reply: SelectionReply,
        changes: &mut ChangeSet,
    ) {
        let slot = self
            .slot(id)
            .unwrap_or_else(|_| unreachable!("applied selection request owns live state"));
        self.update_change(
            slot,
            changes,
            |_| false,
            |change, _| {
                debug_assert!(change.selection_reply().is_none());
                change.declaration_changes |= match reply {
                    SelectionReply::Ack => NodeChange::SELECTION_ACK,
                    SelectionReply::Resync => NodeChange::SELECTION_RESYNC,
                };
            },
        );
    }

    fn selection_change(
        &mut self,
        id: NodeId,
        slot: Slot,
        previous: Option<&crate::ListSelection>,
        changes: &mut ChangeSet,
        is_created: impl Fn(NodeId) -> bool,
    ) {
        let differs = previous != self.selections.get(&id);
        self.update_change(slot, changes, is_created, |change, _| {
            if differs {
                change.declaration_changes |= NodeChange::SELECTION_CHANGED;
            } else {
                change.declaration_changes &= !NodeChange::SELECTION_CHANGED;
            }
        });
    }
}

fn common_changes(change: &mut NodeChange, props: &Props, current: &Props) {
    let text_layout_changed = props.number_of_lines != current.number_of_lines
        || props.ellipsize_mode != current.ellipsize_mode;
    // A chevron's mark sets the View's intrinsic size, so a new mark is a layout change;
    // a new ink alone is a paint-only style change.
    let chevron_mark_changed = props.chevron.map(|chevron| chevron.direction)
        != current.chevron.map(|chevron| chevron.direction);
    change.style =
        props.style != current.style || text_layout_changed || props.chevron != current.chevron;
    change.hover_style = props.hover_style != current.hover_style;
    change.focus_style = props.focus_style != current.focus_style;
    change.pressed_style = props.pressed_style != current.pressed_style;
    // Selection interest shares the press flag with press and context menus so later
    // native selection stages can refresh the same hit regions and span targets.
    change.press = props.press != current.press
        || props.context_menu != current.context_menu
        || props.selectable != current.selectable
        || props.window_drag != current.window_drag
        || props.focus_ring != current.focus_ring
        || props.drop != current.drop
        || props.layout_change != current.layout_change;
    change.focusable = props.focusable != current.focusable;
    change.hidden = props.hidden != current.hidden;
    change.scroll = props.scroll != current.scroll
        || props.stick_to_end != current.stick_to_end
        || props.at_end_change != current.at_end_change;
    change.list = props.list != current.list;
    // Both sides are canonical, so an empty declaration never differs from none.
    change.accessibility = props.accessibility != current.accessibility;
    // Implies `accessibility`: equal declarations have equal tooltips.
    change.tooltip = change.accessibility && tooltip(props) != tooltip(current);
    change.declaration_changes = (u8::from(props.layer != current.layer)
        * NodeChange::LAYER_CHANGED)
        | (u8::from(
            props.focus_group != current.focus_group
                || props.focus_entry != current.focus_entry
                || props.default_action != current.default_action,
        ) * NodeChange::FOCUS_GROUP_CHANGED)
        | (u8::from(
            props.drop_style != current.drop_style
                || props.inactive_style != current.inactive_style,
        ) * NodeChange::DROP_STYLE_CHANGED)
        | (u8::from(props.selected_style != current.selected_style)
            * NodeChange::SELECTED_STYLE_CHANGED)
        | (u8::from(
            props.split != current.split
                || props.split_pane != current.split_pane
                || props.outline_row != current.outline_row
                || props.table != current.table
                || props.table_cell != current.table_cell
                || props.toolbar != current.toolbar,
        ) * NodeChange::SPLIT_OR_OUTLINE_CHANGED)
        | (change.declaration_changes
            & (NodeChange::SELECTION_CHANGED
                | NodeChange::SELECTION_ACK
                | NodeChange::SELECTION_RESYNC));
    // Classified only when a style or overlay changed; other edits pay nothing more.
    change.layout_style = text_layout_changed
        || chevron_mark_changed
        || (change.style && !props.style.same_layout(&current.style))
        || (change.hover_style && !props.hover_style.same_layout(&current.hover_style))
        || (change.focus_style && !props.focus_style.same_layout(&current.focus_style))
        || (change.pressed_style && !props.pressed_style.same_layout(&current.pressed_style))
        || (change.drop_style()
            && !(props.drop_style.same_layout(&current.drop_style)
                && props.inactive_style.same_layout(&current.inactive_style)))
        || (change.selected_style() && !props.selected_style.same_layout(&current.selected_style));
}

fn tooltip(props: &Props) -> Option<&crate::AccessibilityText> {
    props
        .accessibility
        .as_deref()
        .and_then(|declaration| declaration.tooltip.as_ref())
}

/// Whether a Slider or Stepper declaration or live state differs from its journal entry.
fn numeric_props_differ(kind: &NodeKind, previous: &NumericProps) -> bool {
    match (kind, previous) {
        (NodeKind::Element(Kind::Slider(current)), NumericProps::Slider(props)) => props != current,
        (NodeKind::Element(Kind::Stepper(current)), NumericProps::Stepper(props)) => {
            props != current
        }
        _ => unreachable!("numeric journal changed kind"),
    }
}

/// Live value, value revision and whether changes post `value_change`, for a Slider or
/// Stepper; `None` for any other kind.
fn numeric_state(kind: &NodeKind) -> Option<(f64, u64, bool)> {
    match kind {
        NodeKind::Element(Kind::Slider(current)) => Some((
            current.state.value(),
            current.state.revision(),
            current.value_change || current.value.is_some(),
        )),
        NodeKind::Element(Kind::Stepper(current)) => Some((
            current.state.value(),
            current.state.revision(),
            current.value_change || current.value.is_some(),
        )),
        _ => None,
    }
}

/// Whether a node can have a pending latest value. Leaf state owners do by kind, every
/// other element by declaration.
fn owns_latest_channel(kind: &NodeKind) -> bool {
    match kind {
        NodeKind::Element(
            Kind::TextInput(_) | Kind::Image(_) | Kind::Slider(_) | Kind::Stepper(_),
        ) => true,
        NodeKind::Element(Kind::View(props) | Kind::Text(props)) => declares_latest_channel(props),
        NodeKind::Element(Kind::ActivityIndicator(_) | Kind::Raw(_)) | NodeKind::Root => false,
    }
}

/// Whether these props declare anything native answers on a latest channel.
fn declares_latest_channel(props: &Props) -> bool {
    props.split.is_some()
        || props.layout_change
        || props.at_end_change
        || props
            .list
            .as_ref()
            .is_some_and(|list| list.windowed || list.selection.is_some())
}

// `NodeChange::new` sets every flag to its empty value, so comparing against it covers
// each field, including any added later; a hand-written list could silently miss one.
// A 32-byte field-by-field compare: O(1), no allocation.
fn has_changes(change: &NodeChange) -> bool {
    *change != NodeChange::new(change.id)
}

/// Conditional slider request reply; each slider owes at most one per batch.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SliderReply {
    /// A current request changed the live state.
    Ack,
    /// A stale request needs the latest native state.
    Resync,
}
