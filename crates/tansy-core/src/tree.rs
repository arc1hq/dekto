use crate::node_hash::{NodeMap, NodeSet};
use crate::{
    ApplyError, Batch, FIRST_NODE_ID, Kind, NodeId, Op, PROTOCOL_VERSION, Patch, Props, Reason,
    Resource, Scroll,
};

/// Maximum ancestors of a node reachable from a native root.
pub const MAX_DEPTH: usize = 256;

/// Maximum retained nodes, including roots and detached subtrees.
pub const MAX_NODES: usize = 100_000;

/// Maximum operations per commit.
pub const MAX_OPS: usize = 100_000;

/// Maximum UTF-8 bytes per raw string.
pub const MAX_TEXT_BYTES: usize = 1_048_576;

/// Maximum retained raw UTF-8 bytes.
pub const MAX_TOTAL_TEXT_BYTES: usize = 16_777_216;

/// Maximum retained selection ranges across all lists, including detached lists.
pub const MAX_TOTAL_SELECTION_RANGES: usize = 262_144;

/// Maximum raw UTF-8 bytes carried in one commit.
pub const MAX_BATCH_TEXT_BYTES: usize = 16_777_216;

/// Explicit retained content; native roots cannot occur in a Create operation.
#[derive(Debug, Clone, PartialEq)]
// Keeping content inline avoids a heap allocation and pointer chase per rendered node.
#[allow(clippy::large_enum_variant)]
pub enum NodeKind {
    /// Immutable native window attachment point without props.
    Root,
    /// JS-created view, text span/paragraph, or raw text.
    Element(Kind),
}

#[derive(Debug, Clone, PartialEq)]
struct Node {
    id: NodeId,
    kind: NodeKind,
    edit_state: Option<Box<crate::editing::EditState>>,
    parent: Option<Slot>,
    first_child: Option<Slot>,
    last_child: Option<Slot>,
    previous: Option<Slot>,
    next: Option<Slot>,
}

// Arena nodes are inline; growing each record penalizes mounts even without lists.
// Shared out-of-line style keeps elements compact without changing sibling links.
// The out-of-line layer pointer in Props (protocol v20) is the only growth: +8 bytes.
const _: () = assert!(size_of::<Node>() <= 168);

/// Borrowed slot handle. Cannot survive a mutable tree borrow or expose stale slots.
#[derive(Clone, Copy)]
pub struct NodeRef<'a> {
    tree: &'a Tree,
    node: &'a Node,
}

impl<'a> NodeRef<'a> {
    /// Stable wire identity, independent of slot reuse.
    #[must_use]
    pub fn id(self) -> NodeId {
        self.node.id
    }

    /// Content borrowed without an ID lookup or allocation.
    #[must_use]
    pub fn kind(self) -> &'a NodeKind {
        &self.node.kind
    }

    /// Whether native collapse conceals this node under its current split parent.
    /// A detached pane or a pane under an ordinary parent remains visible.
    #[must_use]
    pub fn pane_concealed(self) -> bool {
        self.node
            .parent
            .is_some_and(|parent| is_split(&self.tree.node(parent).kind))
            && self
                .tree
                .panes
                .get(self.node.id)
                .is_some_and(|state| state.collapsed)
    }

    /// Parent handle, or None for native roots and detached subtree roots.
    #[must_use]
    pub fn parent(self) -> Option<Self> {
        self.node.parent.map(|slot| self.tree.handle(slot))
    }

    /// Next child of the same parent in tree order, in constant time without an ID
    /// lookup. Returns None for the last child, roots and detached subtree roots.
    #[must_use]
    pub fn next_sibling(self) -> Option<Self> {
        self.node.next.map(|slot| self.tree.handle(slot))
    }

    /// Previous child of the same parent in tree order, in constant time without an
    /// ID lookup. Returns None for the first child, roots and detached subtree roots.
    #[must_use]
    pub fn previous_sibling(self) -> Option<Self> {
        self.node.previous.map(|slot| self.tree.handle(slot))
    }

    /// Ordered layout/paint children; resolves slots directly without hashing.
    #[must_use]
    pub fn children(self) -> impl DoubleEndedIterator<Item = Self> + 'a {
        Children {
            tree: self.tree,
            front: self.node.first_child,
            back: self.node.last_child,
        }
    }
}

struct Children<'a> {
    tree: &'a Tree,
    front: Option<Slot>,
    back: Option<Slot>,
}

impl<'a> Iterator for Children<'a> {
    type Item = NodeRef<'a>;

    fn next(&mut self) -> Option<Self::Item> {
        let slot = self.front?;
        let node = self.tree.handle(slot);
        self.front = if Some(slot) == self.back {
            self.back = None;
            None
        } else {
            node.node.next
        };
        Some(node)
    }
}

impl DoubleEndedIterator for Children<'_> {
    fn next_back(&mut self) -> Option<Self::Item> {
        let slot = self.back?;
        let node = self.tree.handle(slot);
        self.back = if Some(slot) == self.front {
            self.front = None;
            None
        } else {
            node.node.previous
        };
        Some(node)
    }
}

/// Constant-space pre-order walk, confined to the requested subtree.
pub struct Walk<'a> {
    root: NodeId,
    next: Option<NodeRef<'a>>,
}

impl<'a> Iterator for Walk<'a> {
    type Item = NodeRef<'a>;

    fn next(&mut self) -> Option<Self::Item> {
        let current = self.next.take()?;
        self.next = current.children().next();
        if self.next.is_none() {
            let mut cursor = current;
            while cursor.id() != self.root {
                if let Some(slot) = cursor.node.next {
                    self.next = Some(cursor.tree.handle(slot));
                    break;
                }
                let Some(parent) = cursor.parent() else {
                    unreachable!("subtree walk lost its root");
                };
                cursor = parent;
            }
        }
        Some(current)
    }
}

impl<'a> NodeRef<'a> {
    /// Visits this node and descendants in paint order, with no allocation or ID lookup.
    #[must_use]
    pub fn walk(self) -> Walk<'a> {
        Walk {
            root: self.id(),
            next: Some(self),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct Slot(usize);

/// Only allocated Slot values enter tree links. Live access requires an occupied
/// entry; take/restore are paired by the journal before any link is read again.
#[derive(Debug, Clone, PartialEq, Default)]
struct Storage(Vec<Option<Node>>);

#[cfg(test)]
std::thread_local! {
    static CHILD_COUNT_MAP_OPERATIONS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    static METADATA_VALIDATIONS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    static OUTLINE_VALIDATIONS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    static STORAGE_ACCESSES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

impl Storage {
    fn reserve(&mut self, additional: usize) {
        let required = self.0.len() + additional;
        debug_assert!(required <= MAX_NODES);
        let capacity = self.0.capacity();
        if required > capacity {
            // Compact ops release less batch memory on apply. Keep arena slack bounded
            // too, while geometric growth still amortizes repeated small insertions.
            let grown = capacity + capacity.div_ceil(2);
            self.0.reserve_exact(required.max(grown) - self.0.len());
        }
    }

    // Slots are created only by allocate and remain in bounds until journal rollback.
    #[allow(clippy::indexing_slicing)]
    fn entry(&mut self, slot: Slot) -> &mut Option<Node> {
        #[cfg(test)]
        STORAGE_ACCESSES.with(|accesses| accesses.set(accesses.get() + 1));
        debug_assert!(slot.0 < self.0.len());
        &mut self.0[slot.0]
    }

    // Live links and the identity map always name occupied entries.
    #[allow(clippy::indexing_slicing)]
    fn get(&self, slot: Slot) -> &Node {
        #[cfg(test)]
        STORAGE_ACCESSES.with(|accesses| accesses.set(accesses.get() + 1));
        debug_assert!(self.0[slot.0].is_some());
        match &self.0[slot.0] {
            Some(node) => node,
            None => unreachable!("live slot is empty"),
        }
    }

    // Mutation uses the same occupied-slot invariant as get.
    fn get_mut(&mut self, slot: Slot) -> &mut Node {
        let entry = self.entry(slot);
        debug_assert!(entry.is_some());
        match entry {
            Some(node) => node,
            None => unreachable!("live slot is empty"),
        }
    }

    // Each take retires a currently live node exactly once.
    fn take(&mut self, slot: Slot) -> Node {
        let entry = self.entry(slot);
        debug_assert!(entry.is_some());
        match entry.take() {
            Some(node) => node,
            None => unreachable!("live slot is empty"),
        }
    }

    fn restore(&mut self, slot: Slot, node: Node) {
        let entry = self.entry(slot);
        debug_assert!(entry.is_none());
        *entry = Some(node);
    }
}

// Sparse counts keep ordinary parents off the list bookkeeping path.
#[derive(Debug, Clone, Default, PartialEq)]
struct ListChildCounts(NodeMap<usize>);

impl ListChildCounts {
    fn access() {
        #[cfg(test)]
        CHILD_COUNT_MAP_OPERATIONS.with(|count| count.set(count.get() + 1));
    }

    fn get(&self, id: NodeId) -> usize {
        Self::access();
        self.0.get(&id).copied().unwrap_or(0)
    }

    fn take(&mut self, id: NodeId) -> usize {
        Self::access();
        self.0.remove(&id).unwrap_or(0)
    }

    fn set(&mut self, id: NodeId, children: usize) {
        Self::access();
        if children == 0 {
            self.0.remove(&id);
        } else {
            self.0.insert(id, children);
        }
    }

    fn increment(&mut self, id: NodeId) {
        Self::access();
        *self.0.entry(id).or_default() += 1;
    }

    fn decrement(&mut self, id: NodeId) {
        Self::access();
        let count = self
            .0
            .get_mut(&id)
            .unwrap_or_else(|| unreachable!("attached list child has a counted parent"));
        debug_assert!(*count > 0);
        *count -= 1;
        if *count == 0 {
            Self::access();
            self.0.remove(&id);
        }
    }
}

// Large payloads are boxed so a structural inverse stays small for wide lists.
#[derive(Debug, Clone, PartialEq)]
enum Undo {
    Pane {
        id: NodeId,
        previous: Option<crate::PaneState>,
    },
    Selection {
        id: NodeId,
        slot: Slot,
        previous: Option<crate::ListSelection>,
        reset: bool,
    },
    SelectionReply {
        id: NodeId,
        reply: SelectionReply,
    },
    MenuBar {
        root: NodeId,
        previous: Option<Box<crate::MenuBar>>,
    },
    Window {
        root: NodeId,
        previous: Option<Box<crate::WindowDeclaration>>,
    },
    Rows {
        id: NodeId,
        slot: Slot,
        previous: Option<crate::ListRowsState>,
        reset: bool,
        splices: Box<[crate::ListSplice]>,
    },
    Created {
        slot: Slot,
        reused: bool,
    },
    Text {
        slot: Slot,
        text: String,
    },
    Slider {
        id: NodeId,
        slot: Slot,
        props: Box<crate::SliderProps>,
    },
    Stepper {
        id: NodeId,
        slot: Slot,
        props: Box<crate::StepperProps>,
    },
    Indicator {
        slot: Slot,
        animating: bool,
    },
    Image {
        slot: Slot,
        props: Box<crate::ImageProps>,
    },
    Input {
        slot: Slot,
        props: Box<crate::TextInputProps>,
    },
    Props {
        slot: Slot,
        props: Box<Props>,
        children: Option<usize>,
        retired_split: Option<NodeId>,
    },
    Attached {
        parent: Slot,
        child: Slot,
    },
    Removed {
        parent: Slot,
        child: Slot,
        before: Option<Slot>,
    },
    Destroyed {
        slot: Slot,
        node: Box<Node>,
        children: usize,
    },
    /// An accepted `set_input_state`; the replaced state is boxed like other payloads.
    InputApplied {
        slot: Slot,
        replaced: Box<crate::editing::ReplacedState>,
    },
    /// A controlled request replaces the boxed declaration and live state atomically.
    SliderApplied {
        slot: Slot,
        props: Box<crate::SliderProps>,
    },
    /// A controlled Stepper request, journalled like `SliderApplied`.
    StepperApplied {
        slot: Slot,
        props: Box<crate::StepperProps>,
    },
    /// The reply a controlled Slider or Stepper request owes; both kinds share it.
    SliderReply {
        slot: Slot,
        reply: SliderReply,
    },
    /// A stale or composition-deferred `set_input_state`: nothing to undo, but the
    /// commit report owes the input a resync.
    InputResync {
        slot: Slot,
    },
}

/// Owned invalidations from one successful commit. IDs in each collection are unique;
/// collection order is unspecified. `live` and `destroyed` are disjoint.
///
/// Read only the indicated live nodes in the post-commit tree. Initialize created nodes
/// in full, then refresh flagged fields. Re-read each flagged parent's children once,
/// after allocating all created nodes and before retiring destroyed derived state.
/// Descendant invalidation (inheritance, layout, measurement) is consumer policy.
/// Native root registration is separate: initialize roots when registering them.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ChangeSet {
    /// At least one root's final menu differs from its pre-commit declaration.
    pub menu_bar: bool,
    /// At least one root's final window declaration differs from its pre-commit state.
    pub window: bool,
    /// Panes pinned by accepted commands, in op order, at most once per identity.
    /// State has already been applied. Consumers keep surviving panes rigid during
    /// the next resolution; destroyed targets may be ignored.
    pub split_requests: Vec<NodeId>,
    /// Accepted one-shot scroll requests in op order, at most one per list.
    /// Consumers act on each once and never treat it as retained state.
    pub list_scrolls: Vec<crate::ListScroll>,
    /// Accepted logical edits after the last mode reset, in op order, at most one per list.
    pub list_splices: Vec<(NodeId, Box<[crate::ListSplice]>)>,
    /// Structural edge invalidations recorded only for selectable-list children.
    pub selection_edges: Vec<SelectionEdge>,
    /// Final live nodes requiring initialization or refresh, once per identity.
    pub live: Vec<NodeChange>,
    /// Every formerly live destroyed identity, including subtree descendants.
    /// Nodes created and destroyed within this commit are omitted: no consumer state
    /// existed for them. Slot reuse never merges different identities.
    pub destroyed: Vec<NodeId>,
    /// Identities whose latest-value channels were destroyed or left windowed mode.
    /// This subset excludes nodes created and destroyed in the same commit.
    pub retired_channels: Vec<NodeId>,
    /// Slider and Stepper `value_change` snapshots: controlled sync replies, then
    /// native range-patch snapshots in op order.
    pub slider_events: Vec<crate::Event>,
    /// One final selection snapshot per surviving list, controlled replies first.
    pub selection_events: Vec<crate::Event>,
    /// True if this commit created an Image, even if a later op destroyed it.
    /// False guarantees consumers can skip kind reads for created Images.
    pub created_images: bool,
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
// Independent invalidations can coexist; these flags are not mutually exclusive states.
#[allow(clippy::struct_excessive_bools)]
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
    /// Native press, context-menu or selection interest changed; these declarations
    /// decide hit regions and inline-span targets as native behavior is implemented.
    pub press: bool,
    /// Whether focus eligibility changed.
    pub focusable: bool,
    /// Hidden state changed.
    pub hidden: bool,
    /// Scroll axes changed.
    pub scroll: bool,
    /// List configuration changed or windowed mode reset within this batch.
    /// A surviving windowed list also in `retired_channels` needs a fresh logical index.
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
    // Shared by split, split_pane, outline_row, table and table_cell: the record has
    // no spare bit.
    const SPLIT_OR_OUTLINE_CHANGED: u8 = 128;

    /// Whether the node's `split`, `split_pane`, `outline_row`, `table` or `table_cell`
    /// declaration changed, net over the commit. The five share one bit to keep the
    /// 32-byte record; a consumer re-reads all five declarations, which costs O(1).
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

    /// Whether the native focus-group declaration or its `focus_entry` position (v52)
    /// changed, net over the commit, without layout or paint invalidation. The two
    /// share one bit to keep the 32-byte record.
    #[must_use]
    pub const fn focus_group(self) -> bool {
        self.declaration_changes & Self::FOCUS_GROUP_CHANGED != 0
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

#[derive(Debug, Clone, PartialEq, Default)]
struct ReportMark {
    revision: u64,
    retired: Option<NodeId>,
    channel_retired: bool,
    change: Option<usize>,
}

/// Slot-indexed report scratch; epochs avoid clearing untouched nodes each commit.
#[derive(Debug, Clone, PartialEq, Default)]
struct ReportMarks(Vec<ReportMark>);

impl ReportMarks {
    // Every journal slot was allocated before report construction sizes the marks.
    #[allow(clippy::indexing_slicing)]
    fn entry(&mut self, slot: Slot, revision: u64) -> &mut ReportMark {
        debug_assert!(slot.0 < self.0.len());
        let mark = &mut self.0[slot.0];
        if mark.revision != revision {
            *mark = ReportMark {
                revision,
                ..ReportMark::default()
            };
        }
        mark
    }
}

/// Flat slot arena. Hashing is confined to commit processing and explicit ID lookup.
#[derive(Debug, Clone, Default)]
pub struct Tree {
    declarations: crate::menu_bar::RootDeclarations,
    slots: Storage,
    marks: ReportMarks,
    // Empty outside apply; retain the allocation so tiny commits avoid journal malloc.
    journal: Vec<Undo>,
    ids: NodeMap<Slot>,
    batch: BatchState,
    // Counts only nonempty list parents, including detached subtrees.
    child_counts: ListChildCounts,
    panes: crate::split::PaneStates,
    rows: NodeMap<crate::ListRowsState>,
    selections: NodeMap<crate::ListSelection>,
    total_selection_ranges: usize,
    free: Vec<Slot>,
    roots: Vec<Slot>,
    high_water: Option<NodeId>,
    revision: u64,
    text_bytes: usize,
    image_bytes: usize,
    list_metadata_entries: usize,
}

/// State that lives only while one batch is applied: empty outside `apply`, with its
/// allocations retained across commits like the journal's. Each part has one role,
/// and a new field must pick one, which puts it under `is_empty`.
#[derive(Debug, Clone, Default)]
struct BatchState {
    requests: Requests,
    touched: Touched,
    outputs: Outputs,
}

impl BatchState {
    fn is_empty(&self) -> bool {
        self.requests.is_empty() && self.touched.is_empty() && self.outputs.is_empty()
    }
}

/// Requests the batch's ops admitted, at most one per node and kind. Cleared at the end
/// of every batch, accepted or not.
#[derive(Debug, Clone, Default)]
struct Requests {
    /// Targets of `Op::SetInputState`, `Op::SetSliderValue` and `Op::SetStepperValue`.
    values: NodeSet,
    /// Targets of `Op::ScrollList`.
    scrolls: NodeSet,
    /// Targets of `Op::SetListSelection`.
    selections: NodeSet,
    /// `Op::SetListSelection` requests, applied once every op has run.
    selection_queue: Vec<crate::ListSelectionRequest>,
    /// Targets of `Op::SetSplitPane`.
    splits: NodeSet,
    /// Targets of `Op::ListRows`.
    rows: NodeSet,
}

impl Requests {
    fn is_empty(&self) -> bool {
        let Self {
            values,
            scrolls,
            selections,
            selection_queue,
            splits,
            rows,
        } = self;
        values.is_empty()
            && scrolls.is_empty()
            && selections.is_empty()
            && selection_queue.is_empty()
            && splits.is_empty()
            && rows.is_empty()
    }

    fn clear(&mut self) {
        let Self {
            values,
            scrolls,
            selections,
            selection_queue,
            splits,
            rows,
        } = self;
        values.clear();
        scrolls.clear();
        selections.clear();
        selection_queue.clear();
        splits.clear();
        rows.clear();
    }
}

/// Nodes that ops, `link` and `detach` marked for a batch-end check. Rollback's own
/// `link` and `detach` mark them again, so rollback clears them once it has run.
#[derive(Debug, Clone, Default)]
struct Touched {
    /// Splits whose direct children changed.
    splits: NodeSet,
    /// Views whose table shape may have changed: created or set with `table`, whose
    /// children changed, or a direct child of which changed `split` or `list`. Entries
    /// may have lost the declaration or died since.
    tables: NodeSet,
    /// Nodes that may hold an `outline_row` whose final parent is unverified: created
    /// or set with one, or detached from an outline list.
    outline_rows: NodeSet,
    /// Lists whose `outline` flag was removed in this batch; their final children must
    /// carry no `outline_row`.
    outline_lists: NodeSet,
    /// Fixed selectable lists whose children changed.
    rows_children: NodeSet,
    /// Lists whose row metadata must be checked against their final rows.
    metadata: NodeSet,
    /// Windowed lists whose rows state or child count changed.
    rows: NodeSet,
}

impl Touched {
    fn is_empty(&self) -> bool {
        let Self {
            splits,
            tables,
            outline_rows,
            outline_lists,
            rows_children,
            metadata,
            rows,
        } = self;
        splits.is_empty()
            && tables.is_empty()
            && outline_rows.is_empty()
            && outline_lists.is_empty()
            && rows_children.is_empty()
            && metadata.is_empty()
            && rows.is_empty()
    }

    fn clear(&mut self) {
        let Self {
            splits,
            tables,
            outline_rows,
            outline_lists,
            rows_children,
            metadata,
            rows,
        } = self;
        splits.clear();
        tables.clear();
        outline_rows.clear();
        outline_lists.clear();
        rows_children.clear();
        metadata.clear();
        rows.clear();
    }
}

/// What an accepted batch hands to its `ChangeSet`; a failed batch discards it.
#[derive(Debug, Clone, Default)]
struct Outputs {
    /// Admitted `Op::ScrollList` requests.
    scrolls: Vec<crate::ListScroll>,
    /// Panes whose `Op::SetSplitPane` request was admitted.
    splits: Vec<NodeId>,
    /// Rows that joined, left or moved within a selectable list.
    selection_edges: Vec<SelectionEdge>,
}

impl Outputs {
    fn is_empty(&self) -> bool {
        let Self {
            scrolls,
            splits,
            selection_edges,
        } = self;
        scrolls.is_empty() && splits.is_empty() && selection_edges.is_empty()
    }

    fn clear(&mut self) {
        let Self {
            scrolls,
            splits,
            selection_edges,
        } = self;
        scrolls.clear();
        splits.clear();
        selection_edges.clear();
    }

    /// Moves the accepted batch's queued scroll and split requests and its selection
    /// edge records into `changes`, leaving the per-batch buffers empty.
    fn hand_off(&mut self, changes: &mut ChangeSet) {
        changes.list_scrolls.append(&mut self.scrolls);
        changes.selection_edges = std::mem::take(&mut self.selection_edges);
        changes.split_requests.append(&mut self.splits);
    }
}

/// Tree totals a failed batch restores; the journal restores everything else.
#[derive(Clone, Copy)]
struct Totals {
    high_water: Option<NodeId>,
    text_bytes: usize,
    image_bytes: usize,
    list_metadata_entries: usize,
}

impl PartialEq for Tree {
    fn eq(&self, other: &Self) -> bool {
        let Self {
            declarations,
            slots,
            // Reusable scratch allocations and marks are not retained application state.
            marks: _,
            journal: _,
            batch: _,
            ids,
            child_counts,
            panes,
            rows,
            selections,
            total_selection_ranges,
            free,
            roots,
            high_water,
            revision,
            text_bytes,
            image_bytes,
            list_metadata_entries,
        } = self;
        *declarations == other.declarations
            && *child_counts == other.child_counts
            && *list_metadata_entries == other.list_metadata_entries
            && *rows == other.rows
            && *panes == other.panes
            && *selections == other.selections
            && *total_selection_ranges == other.total_selection_ranges
            && *slots == other.slots
            && *ids == other.ids
            && *free == other.free
            && *roots == other.roots
            && *high_water == other.high_water
            && *revision == other.revision
            && *text_bytes == other.text_bytes
            && *image_bytes == other.image_bytes
    }
}

fn limit(resource: Resource, value: usize, max: usize) -> Result<(), Reason> {
    if value > max {
        Err(Reason::Limit {
            resource,
            limit: max,
            value,
        })
    } else {
        Ok(())
    }
}

impl Tree {
    /// Empty tree; native registers windows before publishing startup data.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers a native root and advances revision once.
    ///
    /// # Errors
    /// Rejects duplicate/non-root IDs, exhausted node budget or revision.
    pub fn add_root(&mut self, id: NodeId) -> Result<(), Reason> {
        if id.get() >= FIRST_NODE_ID || self.ids.contains_key(&id) {
            return Err(Reason::Id {
                id,
                high_water: self.high_water,
            });
        }
        limit(Resource::Nodes, self.ids.len() + 1, MAX_NODES)?;
        let revision = self.revision.checked_add(1).ok_or(Reason::Revision)?;
        let (slot, _) = self.allocate(Node {
            id,
            kind: NodeKind::Root,
            edit_state: None,
            parent: None,
            first_child: None,
            last_child: None,
            previous: None,
            next: None,
        });
        self.roots.push(slot);
        self.revision = revision;
        Ok(())
    }

    fn handle(&self, slot: Slot) -> NodeRef<'_> {
        NodeRef {
            tree: self,
            node: self.slots.get(slot),
        }
    }

    /// Explicit identity lookup, including detached nodes; destroyed IDs return None.
    #[must_use]
    pub fn get(&self, id: NodeId) -> Option<NodeRef<'_>> {
        Some(self.handle(*self.ids.get(&id)?))
    }

    /// Returns the live native edit buffer for an input, including detached inputs.
    #[must_use]
    pub fn edit_state(&self, id: NodeId) -> Option<&crate::editing::EditState> {
        self.get(id)?.node.edit_state.as_deref()
    }

    /// Consumes text damage in current UTF-8 coordinates since the previous take.
    /// Returns `None` for missing nodes, non-inputs or unchanged input text.
    pub fn take_input_damage(&mut self, id: NodeId) -> Option<std::ops::Range<usize>> {
        let slot = *self.ids.get(&id)?;
        self.node_mut(slot).edit_state.as_deref_mut()?.take_damage()
    }

    /// Reads native pane state, including detached panes, in O(1).
    #[must_use]
    pub fn pane_state(&self, id: NodeId) -> Option<&crate::PaneState> {
        self.panes.get(id)
    }

    /// Initializes a default pane on first native layout without advancing revision.
    /// Existing declared or resolved state is preserved. Roots and missing IDs fail.
    ///
    /// # Errors
    /// Returns `Missing` for an unknown ID or `Kind` for a native root.
    pub fn ensure_pane_state(&mut self, id: NodeId) -> Result<(), Reason> {
        let slot = self.slot(id)?;
        if matches!(self.node(slot).kind, NodeKind::Root) {
            return Err(Reason::Kind { id });
        }
        if self.panes.get(id).is_none() {
            debug_assert!(
                common_props(&self.node(slot).kind).is_none_or(|props| props.split_pane.is_none()),
                "declared panes are initialized during apply"
            );
            self.panes.replace(id, Some(crate::PaneState::default()));
        }
        Ok(())
    }

    /// Replaces existing native pane state without advancing the tree revision.
    /// Returns whether state changed; missing or uninitialized panes return false.
    pub fn set_pane_state(&mut self, id: NodeId, state: crate::PaneState) -> bool {
        let Some(previous) = self.panes.get(id) else {
            return false;
        };
        if *previous == state {
            return false;
        }
        self.panes.replace(id, Some(state));
        true
    }

    /// Returns live numeric state for a retained slider, including detached nodes.
    #[must_use]
    pub fn slider_state(&self, id: NodeId) -> Option<&crate::SliderState> {
        match &self.get(id)?.node.kind {
            NodeKind::Element(Kind::Slider(slider)) => Some(&slider.state),
            _ => None,
        }
    }

    /// Applies a native numeric change without changing the tree revision. Disabled
    /// sliders refuse changes. Returns whether the snapped value changed.
    ///
    /// # Errors
    /// Rejects missing/wrong kinds, invalid numbers and exhausted revisions atomically.
    pub fn set_slider_value(&mut self, id: NodeId, value: f64) -> Result<bool, Reason> {
        crate::slider::validate_number(value).map_err(|_| Reason::SliderRange { id })?;
        let slot = self.slot(id)?;
        let NodeKind::Element(Kind::Slider(slider)) = &mut self.node_mut(slot).kind else {
            return Err(Reason::Kind { id });
        };
        if slider.disabled {
            return Ok(false);
        }
        slider.state.set(slider.snap(value))
    }

    /// Returns live numeric state for a retained Stepper, including detached nodes.
    #[must_use]
    pub fn stepper_state(&self, id: NodeId) -> Option<&crate::StepperState> {
        match &self.get(id)?.node.kind {
            NodeKind::Element(Kind::Stepper(stepper)) => Some(&stepper.state),
            _ => None,
        }
    }

    /// Applies one native arrow adjustment (see [`crate::StepperDirection`]) without
    /// changing the tree revision. O(1): one identity lookup and one state update.
    /// Reports whether the value changed and whether a held arrow may repeat.
    ///
    /// # Errors
    /// Refuses a missing node, another kind, a disabled Stepper and an exhausted
    /// value revision, each leaving the tree unchanged.
    pub fn adjust_stepper(
        &mut self,
        id: NodeId,
        direction: crate::StepperDirection,
    ) -> Result<crate::StepperAdjust, crate::StepperAdjustError> {
        let slot = self
            .slot(id)
            .map_err(|_| crate::StepperAdjustError::Missing { id })?;
        let NodeKind::Element(Kind::Stepper(stepper)) = &mut self.node_mut(slot).kind else {
            return Err(crate::StepperAdjustError::Kind { id });
        };
        stepper.adjust(id, direction)
    }

    /// Steps one segment of date Stepper `id` natively (`civil::date_step`: carry,
    /// day clamp, then `[min, max]`) without changing the tree revision. O(1).
    ///
    /// # Errors
    /// Refuses a missing node, another kind, a numeric Stepper, a disabled one and an
    /// exhausted value revision, each leaving the tree unchanged.
    pub fn step_stepper_date(
        &mut self,
        id: NodeId,
        segment: crate::DateSegment,
        direction: crate::StepperDirection,
    ) -> Result<crate::StepperAdjust, crate::StepperAdjustError> {
        self.date_stepper(id)?.step_date(id, segment, direction)
    }

    /// Stores a native edit of date Stepper `id` (typed digits), clamped to
    /// `[min, max]`, without changing the tree revision. Returns whether the value
    /// changed. O(1).
    ///
    /// # Errors
    /// The same refusals as [`Tree::step_stepper_date`], each leaving the tree
    /// unchanged.
    pub fn set_stepper_date(
        &mut self,
        id: NodeId,
        value: i32,
    ) -> Result<bool, crate::StepperAdjustError> {
        self.date_stepper(id)?.set_date(id, value)
    }

    fn date_stepper(
        &mut self,
        id: NodeId,
    ) -> Result<&mut crate::StepperProps, crate::StepperAdjustError> {
        let slot = self
            .slot(id)
            .map_err(|_| crate::StepperAdjustError::Missing { id })?;
        match &mut self.node_mut(slot).kind {
            NodeKind::Element(Kind::Stepper(stepper)) => Ok(stepper.as_mut()),
            _ => Err(crate::StepperAdjustError::Kind { id }),
        }
    }

    /// Replaces the selection of input `id` from a native pointer gesture. Not reachable
    /// from the protocol. Text and composition are untouched; the edit revision
    /// advances only when the selection changes. The tree revision never changes.
    ///
    /// # Errors
    /// Rejects unknown nodes, non-inputs, endpoints past EOF or inside a scalar, and an
    /// exhausted edit revision, leaving every state unchanged.
    pub fn set_selection(
        &mut self,
        id: NodeId,
        selection: crate::editing::Selection,
    ) -> Result<crate::editing::EditEffect, crate::editing::SelectionError> {
        let slot = *self
            .ids
            .get(&id)
            .ok_or(crate::editing::SelectionError::UnknownNode { id })?;
        self.node_mut(slot)
            .edit_state
            .as_deref_mut()
            .ok_or(crate::editing::SelectionError::NotInput { id })?
            .set_selection(selection)
    }

    /// Applies one native editing command to input `id`. Not reachable from the
    /// protocol, and the tree revision never changes. Every native route (keys, IME,
    /// later paste) goes through here, so `editable: false`, `max_length_utf16`, the
    /// per-field byte limit and the tree's combined text budget hold for all of them.
    /// Returns which of text, selection and mark changed.
    ///
    /// # Errors
    /// Rejects unknown nodes, non-inputs, text-changing commands on a read-only input,
    /// and every [`crate::editing::EditError`], leaving the whole tree unchanged.
    pub fn edit_input(
        &mut self,
        id: NodeId,
        command: crate::editing::EditCommand<'_>,
    ) -> Result<crate::editing::EditEffect, crate::editing::InputEditError> {
        use crate::editing::InputEditError;
        let slot = *self
            .ids
            .get(&id)
            .ok_or(InputEditError::UnknownNode { id })?;
        let others = self.text_bytes;
        let node = self.node_mut(slot);
        let NodeKind::Element(Kind::TextInput(input)) = &node.kind else {
            return Err(InputEditError::NotInput { id });
        };
        if !input.editable && command.edits_text() {
            return Err(InputEditError::ReadOnly { id });
        }
        let state = node
            .edit_state
            .as_deref_mut()
            .unwrap_or_else(|| unreachable!("input owns state"));
        // text_bytes includes this field's live text and never exceeds the total, so
        // the field may grow into exactly the unused remainder.
        let others = others - state.text().len();
        let budget = (MAX_TOTAL_TEXT_BYTES - others).min(MAX_TEXT_BYTES);
        let effect = state.apply(command, budget)?;
        self.text_bytes = others + state.text().len();
        Ok(effect)
    }

    /// Returns borrowed native roots in registration order.
    pub fn roots(&self) -> impl Iterator<Item = NodeRef<'_>> {
        self.roots.iter().map(|&slot| self.handle(slot))
    }

    /// All live nodes in storage order, including detached nodes; intended for inspection.
    pub fn nodes(&self) -> impl Iterator<Item = NodeRef<'_>> {
        self.slots
            .0
            .iter()
            .flatten()
            .map(|node| NodeRef { tree: self, node })
    }

    /// Advances once per accepted batch, including an empty one, and per root registration.
    #[must_use]
    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// Retained image source bytes, including detached and hidden images.
    #[must_use]
    pub fn image_bytes(&self) -> usize {
        self.image_bytes
    }

    /// Retained raw UTF-8 bytes, including detached nodes.
    #[must_use]
    pub fn text_bytes(&self) -> usize {
        self.text_bytes
    }

    /// Retained custom menu for a native root; absence means native defaults.
    #[must_use]
    pub fn menu_bar(&self, root: NodeId) -> Option<&crate::MenuBar> {
        self.declarations.menu(root)
    }

    /// Retained title and edited state; absence preserves the native initial title.
    #[must_use]
    pub fn window_declaration(&self, root: NodeId) -> Option<&crate::WindowDeclaration> {
        self.declarations.window(root)
    }

    /// Applies atomically and returns owned final-state invalidations.
    /// Cost follows changed data, ancestor checks and destroyed descendants, never all nodes
    /// or an untouched sibling list. Report scratch storage is reused across commits.
    ///
    /// # Errors
    /// Returns the first failure, restores all logical state and publishes no report.
    pub fn apply(&mut self, batch: Batch) -> Result<ChangeSet, ApplyError> {
        let fail = |reason| ApplyError::Batch { reason };
        if batch.version != PROTOCOL_VERSION {
            return Err(fail(Reason::Version {
                actual: batch.version,
                expected: PROTOCOL_VERSION,
            }));
        }
        limit(Resource::Ops, batch.ops.len(), MAX_OPS).map_err(fail)?;
        let mut bytes = 0usize;
        let mut creates = 0usize;
        let mut created_images = false;
        let mut image_bytes = 0usize;
        let mut metadata_entries = 0usize;
        for op in &batch.ops {
            charge_batch_image(op, &mut image_bytes).map_err(fail)?;
            charge_batch_metadata(op, &mut metadata_entries).map_err(fail)?;
            creates += usize::from(matches!(op, Op::Create { .. }));
            created_images |= creates_image(op);
            let op_bytes = match op {
                Op::Create {
                    kind: Kind::Raw(text),
                    ..
                }
                | Op::Text { text, .. } => text.len(),
                Op::Create {
                    kind: Kind::TextInput(input),
                    ..
                } => {
                    input.default_value.len()
                        + input.placeholder.len()
                        + input.value.as_ref().map_or(0, String::len)
                }
                Op::SetInputState(request) => request.text().map_or(0, str::len),
                Op::Patch { props, .. } => props.input.as_deref().map_or(0, |input| {
                    [&input.default_value, &input.placeholder, &input.value]
                        .iter()
                        .map(|update| match update {
                            Patch::Set(text) => text.len(),
                            _ => 0,
                        })
                        .sum()
                }),
                _ => 0,
            } + batch_accessibility_bytes(op);
            bytes = bytes.checked_add(op_bytes).ok_or_else(|| {
                fail(Reason::Limit {
                    resource: Resource::BatchTextBytes,
                    limit: MAX_BATCH_TEXT_BYTES,
                    value: usize::MAX,
                })
            })?;
            limit(Resource::BatchTextBytes, bytes, MAX_BATCH_TEXT_BYTES).map_err(fail)?;
        }
        let revision = self
            .revision
            .checked_add(1)
            .ok_or_else(|| fail(Reason::Revision))?;
        let previous_high_water = self.high_water;
        let saved = Totals {
            high_water: previous_high_water,
            text_bytes: self.text_bytes,
            image_bytes: self.image_bytes,
            list_metadata_entries: self.list_metadata_entries,
        };
        // The validation pass already visits every op. Reserve bounded mount storage
        // once instead of repeatedly copying the large inline node arena and journal.
        // Creates take free slots first, so the arena grows only by what they cannot
        // cover; the identity map holds live nodes only and grows by every create.
        let additional = creates.min(MAX_NODES - self.ids.len());
        self.slots
            .reserve(additional.saturating_sub(self.free.len()));
        self.ids.reserve(additional);
        let mut journal = std::mem::take(&mut self.journal);
        debug_assert!(journal.is_empty());
        journal.reserve(batch.ops.len());
        debug_assert!(
            self.batch.is_empty(),
            "per-batch state survived the last apply"
        );
        for (op, value) in batch.ops.into_iter().enumerate() {
            if let Err(reason) = self.apply_op(value, &mut journal) {
                self.abort(journal, saved);
                return Err(ApplyError::Op { op, reason });
            }
        }
        if let Err(reason) = self
            .validate_split_counts()
            .and_then(|()| self.validate_list_counts())
            .and_then(|()| self.validate_outline_rows())
            .and_then(|()| self.validate_tables())
            .and_then(|()| self.apply_selection_requests(&mut journal))
        {
            self.abort(journal, saved);
            return Err(fail(reason));
        }
        self.batch.requests.clear();
        self.batch.touched.clear();
        self.revision = revision;
        let mut changes = self.changes(&journal, previous_high_water);
        self.batch.outputs.hand_off(&mut changes);
        changes.created_images = created_images;
        journal.clear();
        self.journal = journal;
        Ok(changes)
    }

    /// Undoes a failed batch: clears the per-batch state, rolls the journal back and
    /// restores the totals saved before its first op.
    fn abort(&mut self, mut journal: Vec<Undo>, saved: Totals) {
        // Cleared before rollback, whose `detach` reads `touched.outline_lists`.
        self.batch.requests.clear();
        self.batch.touched.clear();
        self.batch.outputs.clear();
        self.rollback(&mut journal);
        self.journal = journal;
        self.high_water = saved.high_water;
        self.text_bytes = saved.text_bytes;
        self.image_bytes = saved.image_bytes;
        self.list_metadata_entries = saved.list_metadata_entries;
    }

    /// Retained sparse entries across all live lists, including detached lists.
    #[must_use]
    pub fn list_metadata_entries(&self) -> usize {
        self.list_metadata_entries
    }

    fn metadata_mismatch(&self) -> Option<NodeId> {
        self.batch
            .touched
            .metadata
            .iter()
            .copied()
            .filter(|id| {
                let Some(&slot) = self.ids.get(id) else {
                    return false;
                };
                let Some(config) =
                    common_props(&self.node(slot).kind).and_then(|props| props.list.as_deref())
                else {
                    return false;
                };
                #[cfg(test)]
                METADATA_VALIDATIONS.with(|count| count.set(count.get() + 1));
                let count = if config.windowed {
                    self.rows
                        .get(id)
                        .unwrap_or_else(|| unreachable!("windowed list owns rows"))
                        .count as usize
                } else {
                    self.child_counts.get(*id)
                };
                // Construction guarantees sorted indices, so only the maximum can fail.
                config
                    .row_metadata
                    .entries()
                    .last()
                    .is_some_and(|entry| entry.index() as usize >= count)
            })
            .min()
    }

    fn metadata_total(&self, old: usize, new: usize) -> Result<usize, Reason> {
        debug_assert!(old <= self.list_metadata_entries);
        let total = self.list_metadata_entries - old + new;
        limit(
            Resource::TotalListMetadataEntries,
            total,
            crate::MAX_TOTAL_LIST_METADATA_ENTRIES,
        )?;
        Ok(total)
    }

    fn validate_list_counts(&self) -> Result<(), Reason> {
        if let Some(id) = self.rows_mismatch() {
            return Err(Reason::ListRows { id });
        }
        if let Some(id) = self
            .batch
            .requests
            .selection_queue
            .iter()
            .filter(|request| self.selection_request_invalid(request))
            .map(|request| request.id)
            .min()
        {
            return Err(Reason::ListSelection { id });
        }
        if let Some(id) = self.metadata_mismatch() {
            return Err(Reason::ListMetadata { id });
        }
        if let Some(id) = self.scroll_mismatch() {
            return Err(Reason::ScrollRequest { id });
        }
        Ok(())
    }

    /// Checks final selectable-list membership, row bounds and single-mode cardinality.
    fn selection_request_invalid(&self, request: &crate::ListSelectionRequest) -> bool {
        let Some(config) = self
            .ids
            .get(&request.id)
            .and_then(|slot| list_config(&self.node(*slot).kind))
        else {
            return true;
        };
        let Some(state) = self.rows.get(&request.id) else {
            return true;
        };
        config.selection.is_none()
            || !crate::selection_ranges_valid(&request.ranges)
            || request.expected_revision > crate::MAX_ID
            || request.ranges.iter().any(|range| {
                u64::from(range.start) + u64::from(range.count) > u64::from(state.count)
            })
            || request
                .anchor
                .into_iter()
                .chain(request.cursor)
                .any(|index| index >= state.count)
            || (config
                .selection
                .is_some_and(|selection| selection.mode == crate::SelectionMode::Single)
                && (request.ranges.len() > 1
                    || request.ranges.first().is_some_and(|range| range.count != 1)))
    }

    fn scroll_mismatch(&self) -> Option<NodeId> {
        self.batch
            .outputs
            .scrolls
            .iter()
            .filter(|request| {
                let Some(&slot) = self.ids.get(&request.id) else {
                    return true;
                };
                let NodeKind::Element(Kind::View(props)) = &self.node(slot).kind else {
                    return true;
                };
                let Some(config) = props.list.as_deref() else {
                    return true;
                };
                let crate::ScrollTarget::Index(target) = request.target else {
                    return false;
                };
                let count = if config.windowed {
                    self.rows
                        .get(&request.id)
                        .unwrap_or_else(|| unreachable!("windowed list owns rows"))
                        .count as usize
                } else {
                    self.child_counts.get(request.id)
                };
                target.row() as usize >= count
            })
            .map(|request| request.id)
            .min()
    }

    fn rows_mismatch(&self) -> Option<NodeId> {
        self.batch
            .touched
            .rows
            .iter()
            .copied()
            .filter(|id| {
                self.rows.get(id).is_some_and(|state| {
                    let slot = self
                        .ids
                        .get(id)
                        .copied()
                        .unwrap_or_else(|| unreachable!("rows own a node"));
                    let selectable_fixed = list_config(&self.node(slot).kind)
                        .is_some_and(|config| !config.windowed && config.selection.is_some());
                    (selectable_fixed
                        && !self.batch.requests.rows.contains(id)
                        && self.batch.touched.rows_children.contains(id))
                        || state
                            .mounted
                            .iter()
                            .map(|run| u64::from(run.count))
                            .sum::<u64>()
                            != self.child_counts.get(*id) as u64
                })
            })
            .min()
    }

    fn text_only_changes(&self, journal: &[Undo]) -> Option<ChangeSet> {
        if !self.batch.outputs.scrolls.is_empty() {
            return None;
        }
        if let [Undo::Text { slot, text }] = journal {
            let node = self.slots.get(*slot);
            let NodeKind::Element(Kind::Raw(current)) = &node.kind else {
                unreachable!("text journal target changed kind");
            };
            return Some(ChangeSet {
                menu_bar: false,
                window: false,
                live: if text == current {
                    Vec::new()
                } else {
                    let mut change = NodeChange::new(node.id);
                    change.text = true;
                    vec![change]
                },
                destroyed: Vec::new(),
                retired_channels: Vec::new(),
                slider_events: Vec::new(),
                selection_events: Vec::new(),
                created_images: false,
                list_splices: Vec::new(),
                selection_edges: Vec::new(),
                list_scrolls: Vec::new(),
                split_requests: Vec::new(),
            });
        }
        None
    }

    fn declaration_changes(&self, journal: &[Undo]) -> ChangeSet {
        let mut changes = ChangeSet::default();
        let mut menu_roots = NodeSet::default();
        let mut window_roots = NodeSet::default();
        for undo in journal {
            match undo {
                Undo::MenuBar { root, previous } if menu_roots.insert(*root) => {
                    changes.menu_bar |= previous.as_deref() != self.declarations.menu(*root);
                }
                Undo::Window { root, previous } if window_roots.insert(*root) => {
                    changes.window |= previous.as_deref() != self.declarations.window(*root);
                }
                _ => {}
            }
        }
        changes
    }

    fn changes(&mut self, journal: &[Undo], previous_high_water: Option<NodeId>) -> ChangeSet {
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
        for undo in journal.iter().rev() {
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
                    if !is_created(node.id) {
                        changes.destroyed.push(node.id);
                        if owns_latest_channel(&node.kind) {
                            changes.retired_channels.push(node.id);
                        }
                    }
                    let mark = self.marks.entry(*slot, self.revision);
                    mark.retired = Some(node.id);
                    mark.channel_retired = owns_latest_channel(&node.kind);
                }
                Undo::Created { slot, .. } => self.created_change(*slot, &mut changes),
                Undo::InputApplied { slot, .. } => {
                    self.reply_change(*slot, &mut changes, InputReply::Ack);
                }
                Undo::InputResync { slot } => {
                    self.reply_change(*slot, &mut changes, InputReply::Resync);
                }
                Undo::Pane { .. }
                | Undo::MenuBar { .. }
                | Undo::Window { .. }
                | Undo::SliderApplied { .. }
                | Undo::StepperApplied { .. } => {}
                Undo::SelectionReply { id, reply } => {
                    self.selection_reply_change(*id, *reply, &mut changes);
                }
                Undo::SliderReply { slot, reply } => {
                    self.slider_reply_change(*slot, &mut changes, *reply);
                }
                Undo::Slider { slot, .. } | Undo::Stepper { slot, .. } => {
                    self.update_change(*slot, &mut changes, is_created, |change, node| {
                        change.slider = numeric_props_differ(&node.kind, undo);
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
                Undo::Text { slot, text } => {
                    self.update_change(*slot, &mut changes, is_created, |change, node| {
                        let NodeKind::Element(Kind::Raw(current)) = &node.kind else {
                            unreachable!("text journal identity changed kind");
                        };
                        change.text = text != current;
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
                let (value, revision) = self
                    .numeric_state(change.id)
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
            let (id, previous_revision) = match undo {
                Undo::Slider { id, props, .. } => (*id, props.state.revision()),
                Undo::Stepper { id, props, .. } => (*id, props.state.revision()),
                _ => continue,
            };
            let Some(node) = self.get(id) else {
                continue;
            };
            let (value, revision, posts) = match &node.node.kind {
                NodeKind::Element(Kind::Slider(current)) => (
                    current.state.value(),
                    current.state.revision(),
                    current.value_change || current.value.is_some(),
                ),
                NodeKind::Element(Kind::Stepper(current)) => (
                    current.state.value(),
                    current.state.revision(),
                    current.value_change || current.value.is_some(),
                ),
                _ => unreachable!("live numeric journal identity changed kind"),
            };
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

    /// Live value and value revision of a Slider or Stepper.
    fn numeric_state(&self, id: NodeId) -> Option<(f64, u64)> {
        match &self.get(id)?.node.kind {
            NodeKind::Element(Kind::Slider(slider)) => {
                Some((slider.state.value(), slider.state.revision()))
            }
            NodeKind::Element(Kind::Stepper(stepper)) => {
                Some((stepper.state.value(), stepper.state.revision()))
            }
            _ => None,
        }
    }

    /// Reports a creation unless a later destruction in this commit retired it.
    fn created_change(&mut self, slot: Slot, changes: &mut ChangeSet) {
        let mark = self.marks.entry(slot, self.revision);
        if mark.retired.is_none() {
            let node = self.slots.get(slot);
            let id = node.id;
            // Reuse the creation's existing slot read so consumers can discover
            // outline rows by flag without looking up every ordinary creation.
            // Inactive-window overlays (v53) are discovered the same way.
            let outline_change = common_props(&node.kind).map_or(0, |props| {
                (u8::from(
                    props.outline_row.is_some()
                        || props.table.is_some()
                        || props.table_cell.is_some(),
                ) * NodeChange::SPLIT_OR_OUTLINE_CHANGED)
                    | (u8::from(!props.inactive_style.is_empty()) * NodeChange::DROP_STYLE_CHANGED)
            });
            // Only `reply_change` indexes a created node, for its reply.
            if let Some(index) = mark.change {
                // Only the update methods create indices, and retain runs after all edits.
                #[allow(clippy::indexing_slicing)]
                let change = &mut changes.live[index];
                debug_assert_eq!(change.id, id);
                change.created = true;
                change.declaration_changes |= outline_change;
            } else {
                let mut change = NodeChange::new(id);
                change.created = true;
                change.declaration_changes |= outline_change;
                changes.live.push(change);
            }
        }
        mark.retired = None;
    }

    /// Records the reply a `set_input_state` owes its input, including a node created
    /// in this commit; a node destroyed later in the commit gets none.
    fn reply_change(&mut self, slot: Slot, changes: &mut ChangeSet, reply: InputReply) {
        let mark = self.marks.entry(slot, self.revision);
        if let Some(retired) = mark.retired {
            debug_assert!(!self.ids.contains_key(&retired));
            return;
        }
        let id = self.slots.get(slot).id;
        let index = *mark.change.get_or_insert_with(|| {
            let index = changes.live.len();
            changes.live.push(NodeChange::new(id));
            index
        });
        // Only the update methods create indices, and retain runs after all edits.
        #[allow(clippy::indexing_slicing)]
        let change = &mut changes.live[index];
        // The batch accepts one request per input, so no reply is overwritten.
        debug_assert!(change.input_reply.is_none());
        change.input_reply = Some(reply);
    }

    fn slider_reply_change(&mut self, slot: Slot, changes: &mut ChangeSet, reply: SliderReply) {
        let mark = self.marks.entry(slot, self.revision);
        if let Some(retired) = mark.retired {
            debug_assert!(!self.ids.contains_key(&retired));
            return;
        }
        let id = self.slots.get(slot).id;
        let index = *mark.change.get_or_insert_with(|| {
            let index = changes.live.len();
            changes.live.push(NodeChange::new(id));
            index
        });
        // Only the update methods create indices, and retain runs after all edits.
        #[allow(clippy::indexing_slicing)]
        let change = &mut changes.live[index];
        // The batch accepts one request per slider, so no reply is overwritten.
        debug_assert!(change.slider_reply.is_none());
        change.slider_reply = Some(reply);
        change.slider |= reply == SliderReply::Ack;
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
        // Only this method creates indices, and retain runs after all edits finish.
        #[allow(clippy::indexing_slicing)]
        edit(&mut changes.live[index], node);
    }

    fn slot(&self, id: NodeId) -> Result<Slot, Reason> {
        self.ids.get(&id).copied().ok_or(Reason::Missing { id })
    }

    fn node(&self, slot: Slot) -> &Node {
        self.slots.get(slot)
    }

    fn node_mut(&mut self, slot: Slot) -> &mut Node {
        self.slots.get_mut(slot)
    }

    fn allocate(&mut self, node: Node) -> (Slot, bool) {
        let id = node.id;
        let reused = self.free.pop();
        let slot = if let Some(slot) = reused {
            self.slots.restore(slot, node);
            slot
        } else {
            let slot = Slot(self.slots.0.len());
            self.slots.0.push(Some(node));
            slot
        };
        self.ids.insert(id, slot);
        (slot, reused.is_some())
    }

    fn text_total(&self, old: usize, new: usize) -> Result<usize, Reason> {
        limit(Resource::TextBytes, new, MAX_TEXT_BYTES)?;
        // old is live raw/input text or a placeholder included in text_bytes.
        let remaining = self.text_bytes - old;
        let total = remaining.checked_add(new).ok_or(Reason::Limit {
            resource: Resource::TotalTextBytes,
            limit: MAX_TOTAL_TEXT_BYTES,
            value: usize::MAX,
        })?;
        limit(Resource::TotalTextBytes, total, MAX_TOTAL_TEXT_BYTES)?;
        Ok(total)
    }

    fn props_change(
        &mut self,
        slot: Slot,
        props: &Props,
        changes: &mut ChangeSet,
        is_created: impl Fn(NodeId) -> bool,
    ) {
        // A mode patch before destroy must not strand a previously posted range.
        let mark = self.marks.entry(slot, self.revision);
        if let Some(id) = mark.retired
            && !is_created(id)
            && !mark.channel_retired
            && (props.split.is_some()
                || props
                    .list
                    .as_ref()
                    .is_some_and(|list| list.windowed || list.selection.is_some()))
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

    fn apply_slider_props(
        &mut self,
        id: NodeId,
        slot: Slot,
        props: &crate::PropsPatch,
        journal: &mut Vec<Undo>,
    ) -> Result<(), Reason> {
        let Some(update) = props.slider.as_deref().filter(|update| !update.is_keep()) else {
            return Ok(());
        };
        let NodeKind::Element(Kind::Slider(current)) = &self.node(slot).kind else {
            return Err(Reason::Kind { id });
        };
        if update.value != Patch::Keep {
            return Err(Reason::SliderMode { id });
        }
        let mut next = current.clone();
        match update.min {
            Patch::Keep => {}
            Patch::Reset => next.min = 0.0,
            Patch::Set(value) => next.min = value,
        }
        match update.max {
            Patch::Keep => {}
            Patch::Reset => next.max = 1.0,
            Patch::Set(value) => next.max = value,
        }
        match update.step {
            Patch::Keep => {}
            Patch::Reset => next.step = 0.0,
            Patch::Set(value) => next.step = value,
        }
        match update.disabled {
            Patch::Keep => {}
            Patch::Reset => next.disabled = false,
            Patch::Set(value) => next.disabled = value,
        }
        match update.value_change {
            Patch::Keep => {}
            Patch::Reset => next.value_change = false,
            Patch::Set(value) => next.value_change = value,
        }
        match update.slide {
            Patch::Keep => {}
            Patch::Reset => next.slide = false,
            Patch::Set(value) => next.slide = value,
        }
        match update.track_color {
            Patch::Keep => {}
            Patch::Reset => next.track_color = None,
            Patch::Set(value) => next.track_color = Some(value),
        }
        match update.fill_color {
            Patch::Keep => {}
            Patch::Reset => next.fill_color = None,
            Patch::Set(value) => next.fill_color = Some(value),
        }
        match update.thumb_color {
            Patch::Keep => {}
            Patch::Reset => next.thumb_color = None,
            Patch::Set(value) => next.thumb_color = Some(value),
        }
        if let Patch::Set(value) = update.default_value {
            crate::slider::validate_number(value).map_err(|_| Reason::SliderRange { id })?;
        }
        next.validate(id)?;
        if update.min != Patch::Keep || update.max != Patch::Keep || update.step != Patch::Keep {
            next.state.set(next.snap(next.state.value()))?;
        }
        journal.push(Undo::Slider {
            id,
            slot,
            props: current.clone(),
        });
        self.node_mut(slot).kind = NodeKind::Element(Kind::Slider(next));
        Ok(())
    }

    /// Validates the complete prospective Stepper declaration on a copy, then replaces
    /// it. Only a min/max patch moves the live value (clamping, never wrapping); the
    /// value revision advances only when the clamped value differs.
    fn apply_stepper_props(
        &mut self,
        id: NodeId,
        slot: Slot,
        props: &crate::PropsPatch,
        journal: &mut Vec<Undo>,
    ) -> Result<(), Reason> {
        let Some(update) = props.slider.as_deref().filter(|update| !update.is_keep()) else {
            return Ok(());
        };
        let NodeKind::Element(Kind::Stepper(current)) = &self.node(slot).kind else {
            unreachable!("caller matched a stepper target");
        };
        if update.value != Patch::Keep {
            return Err(Reason::StepperMode { id });
        }
        if let Some(flags) = update.stepper.as_deref() {
            match &flags.date {
                Patch::Keep => {}
                Patch::Set(_) if current.date.is_some() => {}
                Patch::Reset | Patch::Set(_) => return Err(Reason::StepperMode { id }),
            }
        }
        let mut defaults = crate::StepperProps::default();
        if current.date.is_some() {
            defaults.min = -719_162.0;
            defaults.max = 2_932_896.0;
        }
        let mut next = current.clone();
        patch_or(&mut next.min, &update.min, defaults.min);
        patch_or(&mut next.max, &update.max, defaults.max);
        patch_or(&mut next.step, &update.step, defaults.step);
        patch_or(&mut next.disabled, &update.disabled, defaults.disabled);
        patch_or(
            &mut next.value_change,
            &update.value_change,
            defaults.value_change,
        );
        if let Some(flags) = update.stepper.as_deref() {
            if let Patch::Set(date) = &flags.date {
                next.date = Some(date.clone());
            }
            patch_or(&mut next.wraps, &flags.wraps, defaults.wraps);
            patch_or(&mut next.autorepeat, &flags.autorepeat, defaults.autorepeat);
        }
        next.validate(id)?;
        if let Patch::Set(value) = update.default_value {
            crate::slider::validate_number(value).map_err(|_| Reason::StepperRange { id })?;
            next.validate_date_value(id, value)?;
        }
        if update.min != Patch::Keep || update.max != Patch::Keep {
            let clamped = next.clamp(next.state.value());
            next.state.set(clamped)?;
        }
        journal.push(Undo::Stepper {
            id,
            slot,
            props: current.clone(),
        });
        self.node_mut(slot).kind = NodeKind::Element(Kind::Stepper(next));
        Ok(())
    }

    fn apply_leaf_props(
        &mut self,
        id: NodeId,
        slot: Slot,
        props: &mut crate::PropsPatch,
        journal: &mut Vec<Undo>,
    ) -> Result<(), Reason> {
        let numeric = match &self.node(slot).kind {
            NodeKind::Element(Kind::Slider(_)) => Some(Reason::SliderMode { id }),
            NodeKind::Element(Kind::Stepper(_)) => Some(Reason::StepperMode { id }),
            _ => None,
        };
        let stepper = matches!(numeric, Some(Reason::StepperMode { .. }));
        if stepper {
            validate_stepper_patch_kind(id, props)?;
        } else if props
            .slider
            .as_ref()
            .and_then(|numeric| numeric.stepper.as_ref())
            .is_some_and(|patch| !patch.is_keep())
        {
            return Err(Reason::Kind { id });
        }
        if let Some(mode) = numeric {
            // The TextInput half of the shared value fields: string sets are the wrong
            // kind, a value reset is a mode change, a default reset is ignored.
            if let Some(input) = &mut props.input {
                match input.default_value {
                    Patch::Keep => {}
                    Patch::Reset => input.default_value = Patch::Keep,
                    Patch::Set(_) => return Err(Reason::Kind { id }),
                }
                if input.value != Patch::Keep {
                    return Err(mode);
                }
            }
        }
        if stepper {
            self.apply_stepper_props(id, slot, props, journal)?;
        } else {
            self.apply_slider_props(id, slot, props, journal)?;
        }
        self.apply_input_props(id, slot, props, journal)?;
        self.apply_image_props(id, slot, props, journal)?;
        if props.animating != Patch::Keep {
            let NodeKind::Element(Kind::ActivityIndicator(current)) = &mut self.node_mut(slot).kind
            else {
                return Err(Reason::Kind { id });
            };
            journal.push(Undo::Indicator {
                slot,
                animating: current.animating,
            });
            match props.animating {
                Patch::Keep => {}
                Patch::Reset => current.animating = true,
                Patch::Set(value) => current.animating = value,
            }
        }
        if matches!(
            self.node(slot).kind,
            NodeKind::Element(Kind::TextInput(_) | Kind::Slider(_) | Kind::Stepper(_))
        ) && props.focusable == Patch::Reset
        {
            props.focusable = Patch::Set(true);
        }
        Ok(())
    }

    fn apply_props(
        &mut self,
        id: NodeId,
        mut props: crate::PropsPatch,
        journal: &mut Vec<Undo>,
    ) -> Result<(), Reason> {
        let metadata_changed = props
            .list
            .as_deref()
            .is_some_and(|update| *update != Patch::Keep);
        let slot = self.slot(id)?;
        validate_searchbox_patch(id, &self.node(slot).kind, props.accessibility.as_deref())?;
        let old_metadata = metadata_len(&self.node(slot).kind);
        self.apply_leaf_props(id, slot, &mut props, journal)?;
        let Some(current) = patch_target(&mut self.node_mut(slot).kind, &props) else {
            return Err(Reason::Kind { id });
        };
        // Preserve reset history even when a later set restores the declaration.
        let retired_split = (current.split.is_some() && props.split == Patch::Reset).then_some(id);
        let old = current.clone();
        patch(&mut current.style, props.style);
        patch(&mut current.hover_style, props.hover_style);
        patch(&mut current.focus_style, props.focus_style);
        patch(&mut current.pressed_style, props.pressed_style);
        patch(&mut current.press, props.press);
        patch(&mut current.context_menu, props.context_menu);
        patch(&mut current.selectable, props.selectable);
        patch(&mut current.focusable, props.focusable);
        patch(&mut current.hidden, props.hidden);
        patch(&mut current.scroll, props.scroll);
        match props.list.map(|update| *update).unwrap_or_default() {
            Patch::Keep => {}
            Patch::Reset => current.list = None,
            Patch::Set(value) => current.list = Some(Box::new(value)),
        }
        apply_view_patch(current, props.view);
        match props.accessibility.map(|accessibility| *accessibility) {
            None | Some(Patch::Keep) => {}
            Some(Patch::Reset) => current.accessibility = None,
            Some(Patch::Set(value)) => {
                current.accessibility = crate::accessibility::canonical(Some(Box::new(value)));
            }
        }
        let conflict = view_conflict(current);
        let split_range = !split_range_valid(current);
        let layered = current.layer.is_some();
        let declared = (
            crate::accessibility::declaration_bytes(old.accessibility.as_deref()),
            crate::accessibility::declaration_bytes(current.accessibility.as_deref()),
        );
        let was_list = old.list.is_some();
        let is_list = current.list.is_some();
        let children = self.sync_list_count(slot, was_list, is_list);
        journal.push(Undo::Props {
            slot,
            props: Box::new(old),
            children,
            retired_split,
        });
        if conflict {
            return Err(Reason::Conflict { id });
        }
        if split_range {
            return Err(Reason::SplitRange { id });
        }
        // Attached nodes never change parent, so this and the attach check are the only
        // places a layer View can end up under something other than a root.
        if layered
            && let Some(parent) = self.node(slot).parent
            && !matches!(self.node(parent).kind, NodeKind::Root)
        {
            return Err(Reason::ChildKind {
                parent: self.node(parent).id,
                child: id,
            });
        }
        if metadata_changed {
            self.batch.touched.metadata.insert(id);
            self.list_metadata_entries =
                self.metadata_total(old_metadata, metadata_len(&self.node(slot).kind))?;
        }
        // The journal entry above restores the old declaration if this fails.
        self.text_bytes = self.text_total(declared.0, declared.1)?;
        if let NodeKind::Element(Kind::Image(image)) = &self.node(slot).kind {
            validate_image(id, image)?;
        }
        Ok(())
    }

    fn apply_image_props(
        &mut self,
        id: NodeId,
        slot: Slot,
        props: &crate::PropsPatch,
        journal: &mut Vec<Undo>,
    ) -> Result<(), Reason> {
        let update = props.image.as_deref().filter(|image| !image.is_keep());
        let NodeKind::Element(Kind::Image(current)) = &self.node(slot).kind else {
            return if update.is_some() {
                Err(Reason::Kind { id })
            } else {
                Ok(())
            };
        };
        let Some(update) = update else { return Ok(()) };
        let mut next = current.clone();
        match &update.source {
            Patch::Reset => return Err(Reason::ImageSource { id }),
            Patch::Set(source) => {
                if source.request < current.source.request
                    || (source.request == current.source.request
                        && source.value != current.source.value)
                {
                    return Err(Reason::ImageRequest { id });
                }
                next.source = std::sync::Arc::new(source.clone());
            }
            Patch::Keep => {}
        }
        patch_field(&mut next.resize_mode, &update.resize_mode);
        patch_field(&mut next.load_start, &update.load_start);
        patch_field(&mut next.load, &update.load);
        patch_field(&mut next.error, &update.error);
        validate_image(id, &next)?;
        let total = self.image_bytes - current.source.value.as_str().len()
            + next.source.value.as_str().len();
        limit(
            Resource::TotalImageBytes,
            total,
            crate::MAX_TOTAL_IMAGE_BYTES,
        )?;
        journal.push(Undo::Image {
            slot,
            props: current.clone(),
        });
        self.image_bytes = total;
        self.node_mut(slot).kind = NodeKind::Element(Kind::Image(next));
        Ok(())
    }

    fn apply_input_props(
        &mut self,
        id: NodeId,
        slot: Slot,
        props: &crate::PropsPatch,
        journal: &mut Vec<Undo>,
    ) -> Result<(), Reason> {
        let patch = props.input.as_deref().filter(|input| !input.is_keep());
        let NodeKind::Element(Kind::TextInput(input)) = &self.node(slot).kind else {
            return match patch {
                Some(_) => Err(Reason::Kind { id }),
                None => Ok(()),
            };
        };
        let Some(patch) = patch else {
            return Ok(());
        };
        if patch.value != Patch::Keep
            || matches!(patch.multiline, Patch::Reset)
            || (input.multiline.is_none() && patch.multiline != Patch::Keep)
            || (input.multiline.is_some() && patch.combobox != Patch::Keep)
        {
            return Err(Reason::InputMode { id });
        }
        let mut next = input.clone();
        if let Patch::Set(config) = patch.multiline {
            next.multiline = Some(config);
        }
        match &patch.combobox {
            Patch::Keep => {}
            Patch::Reset => next.combobox = None,
            Patch::Set(value) => next.combobox = Some(value.clone()),
        }
        match &patch.default_value {
            Patch::Set(text) => {
                let mut validation = next.clone();
                validation.default_value.clone_from(text);
                validate_input(id, &validation)?;
            }
            Patch::Keep | Patch::Reset => {}
        }
        patch_field(&mut next.placeholder, &patch.placeholder);
        match patch.editable {
            Patch::Keep => {}
            Patch::Reset => next.editable = true,
            Patch::Set(value) => next.editable = value,
        }
        match patch.max_length_utf16 {
            Patch::Keep => {}
            Patch::Reset => next.max_length_utf16 = None,
            Patch::Set(value) => next.max_length_utf16 = Some(value),
        }
        patch_field(&mut next.change_text, &patch.change_text);
        patch_field(&mut next.submit, &patch.submit);
        validate_input_text(id, &next.placeholder, next.multiline.is_some())?;
        // default_value is historical, and live text over a lowered limit is kept: the
        // limit constrains later insertions only (`EditState::set_max_length`).
        if next
            .max_length_utf16
            .is_some_and(|limit| limit > MAX_TEXT_BYTES)
        {
            return Err(Reason::InputText { id });
        }
        let text_bytes = self.text_total(input.placeholder.len(), next.placeholder.len())?;
        journal.push(Undo::Input {
            slot,
            props: input.clone(),
        });
        self.text_bytes = text_bytes;
        let node = self.node_mut(slot);
        node.edit_state
            .as_mut()
            .unwrap_or_else(|| unreachable!("input owns state"))
            .set_max_length(next.max_length_utf16);
        node.kind = NodeKind::Element(Kind::TextInput(next));
        Ok(())
    }

    /// Stores a created node's declaration in canonical form and charges its label and
    /// hint to the retained text budget.
    fn charge_declaration(&mut self, kind: &mut Kind) -> Result<(), Reason> {
        if let Some(props) = kind_props_mut(kind) {
            props.accessibility = crate::accessibility::canonical(props.accessibility.take());
            let declared = crate::accessibility::declaration_bytes(props.accessibility.as_deref());
            self.text_bytes = self.text_total(0, declared)?;
        }
        Ok(())
    }

    /// Rows live outside the inline arena so non-list node sizes stay fixed.
    fn sync_rows_mode(&mut self, slot: Slot, journal: &mut Vec<Undo>, selection_changed: bool) {
        let id = self.node(slot).id;
        if selection_changed {
            let mode = list_config(&self.node(slot).kind)
                .and_then(|config| config.selection)
                .map(|config| config.mode);
            let previous_mode = self.selections.get(&id).map(|selection| selection.mode);
            if mode != previous_mode {
                let previous = self.selections.remove(&id);
                self.total_selection_ranges -=
                    previous.as_ref().map_or(0, |state| state.ranges().len());
                if let Some(mode) = mode {
                    self.selections.insert(id, crate::ListSelection::new(mode));
                }
                journal.push(Undo::Selection {
                    id,
                    slot,
                    previous,
                    reset: true,
                });
            }
        }
        let id = self.node(slot).id;
        let windowed = matches!(
            &self.node(slot).kind,
            NodeKind::Element(Kind::View(props))
                if props.list.as_ref().is_some_and(|list| list.windowed || list.selection.is_some())
        );
        // Every create and patch passes here: without a windowed list anywhere there
        // is no mode to leave, so ordinary trees pay no hash lookup.
        if !windowed && self.rows.is_empty() {
            return;
        }
        if windowed {
            self.batch.touched.rows.insert(id);
        }
        if windowed != self.rows.contains_key(&id) {
            let previous = self.rows.remove(&id);
            if windowed {
                let children = self.child_counts.get(id);
                self.rows.insert(
                    id,
                    crate::ListRowsState {
                        children,
                        ..crate::ListRowsState::default()
                    },
                );
            }
            self.batch.touched.rows.insert(id);
            journal.push(Undo::Rows {
                id,
                slot,
                previous,
                reset: true,
                splices: Box::default(),
            });
        }
    }

    /// Borrow the logical declaration of a windowed list, including detached lists.
    #[must_use]
    pub fn list_rows(&self, id: NodeId) -> Option<&crate::ListRowsState> {
        self.rows.get(&id)
    }

    fn apply_rows(
        &mut self,
        request: &crate::ListRowsRequest,
        journal: &mut Vec<Undo>,
    ) -> Result<(), Reason> {
        let id = request.id;
        let slot = self.slot(id)?;
        if let Some(config) = list_config(&self.node(slot).kind)
            && !config.windowed
            && config.selection.is_some()
            && !(if request.count == 0 {
                request.mounted.is_empty()
            } else {
                request.mounted.as_ref()
                    == [crate::ListRun {
                        start: 0,
                        count: request.count,
                    }]
            })
        {
            return Err(Reason::ListRows { id });
        }
        let state = self.rows.get_mut(&id).ok_or(Reason::Kind { id })?;
        if !self.batch.requests.rows.insert(id) {
            return Err(Reason::ListRows { id });
        }
        let previous = state.clone();
        state.update(request)?;
        journal.push(Undo::Rows {
            id,
            slot,
            previous: Some(previous),
            reset: false,
            splices: request.splices.clone(),
        });
        if list_config(&self.node(slot).kind).is_some_and(|config| config.selection.is_some()) {
            let selection = self
                .selections
                .get_mut(&id)
                .unwrap_or_else(|| unreachable!("selectable list owns state"));
            let previous = selection.clone();
            journal.push(Undo::Selection {
                id,
                slot,
                previous: Some(previous),
                reset: false,
            });
            let previous_count = selection.ranges().len();
            let budget =
                MAX_TOTAL_SELECTION_RANGES - (self.total_selection_ranges - previous_count);
            selection.remap(
                id,
                &request.splices,
                budget.min(crate::MAX_SELECTION_RANGES),
            )?;
            self.total_selection_ranges =
                self.total_selection_ranges - previous_count + selection.ranges().len();
        }
        self.batch.touched.rows.insert(id);
        self.batch.touched.metadata.insert(id);
        Ok(())
    }

    fn apply_create(
        &mut self,
        id: NodeId,
        mut kind: Kind,
        journal: &mut Vec<Undo>,
    ) -> Result<(), Reason> {
        if id.get() < FIRST_NODE_ID || self.high_water.is_some_and(|high_water| id <= high_water) {
            return Err(Reason::Id {
                id,
                high_water: self.high_water,
            });
        }
        validate_create_kind(id, &kind)?;
        limit(Resource::Nodes, self.ids.len() + 1, MAX_NODES)?;
        if let Kind::Raw(text) = &kind {
            self.text_bytes = self.text_total(0, text.len())?;
        }
        if let Kind::Image(image) = &kind {
            validate_image(id, image)?;
            let total = self
                .image_bytes
                .saturating_add(image.source.value.as_str().len());
            limit(
                Resource::TotalImageBytes,
                total,
                crate::MAX_TOTAL_IMAGE_BYTES,
            )?;
            self.image_bytes = total;
        }
        let edit_state = if let Kind::TextInput(input) = &kind {
            validate_input(id, input)?;
            let initial = input.value.as_deref().unwrap_or(&input.default_value);
            let state = crate::editing::EditState::new_with_multiline(
                initial,
                input.max_length_utf16,
                input.multiline.is_some(),
            )
            .map_err(|_| Reason::InputText { id })?;
            self.text_bytes = self.text_total(0, state.text().len())?;
            self.text_bytes = self.text_total(0, input.placeholder.len())?;
            Some(Box::new(state))
        } else {
            None
        };
        if let Kind::Slider(slider) = &mut kind {
            slider.initialize(id)?;
        }
        if let Kind::Stepper(stepper) = &mut kind {
            stepper.initialize(id)?;
        }
        self.charge_declaration(&mut kind)?;
        let entries = kind_props_mut(&mut kind)
            .and_then(|props| props.list.as_deref())
            .map_or(0, |config| config.row_metadata.entries().len());
        self.list_metadata_entries = self.metadata_total(0, entries)?;
        if entries > 0 {
            self.batch.touched.metadata.insert(id);
        }
        // Read once from the owned kind: ordinary creates then skip the split and
        // outline paths without re-reading the arena slot or calling into pane
        // synchronisation.
        let (declares_split, declares_pane, declares_outline_row, declares_table) = match &kind {
            Kind::View(props) => (
                props.split.is_some(),
                props.split_pane.is_some(),
                props.outline_row.is_some(),
                props.table.is_some(),
            ),
            _ => (false, false, false, false),
        };
        let (slot, reused) = self.allocate(Node {
            edit_state,
            id,
            kind: NodeKind::Element(kind),
            parent: None,
            first_child: None,
            last_child: None,
            previous: None,
            next: None,
        });
        journal.push(Undo::Created { slot, reused });
        if declares_split {
            self.batch.touched.splits.insert(id);
        }
        if declares_pane {
            self.sync_pane_declaration(slot, None, false, journal);
        }
        if declares_outline_row {
            self.batch.touched.outline_rows.insert(id);
        }
        // A new node has no parent yet; attaching it marks the table it joins.
        if declares_table {
            self.batch.touched.tables.insert(id);
        }
        self.sync_rows_mode(
            slot,
            journal,
            list_config(&self.node(slot).kind).is_some_and(|config| config.selection.is_some()),
        );
        self.high_water = Some(id);
        Ok(())
    }

    fn sync_pane_declaration(
        &mut self,
        slot: Slot,
        previous: Option<crate::SplitPane>,
        reset: bool,
        journal: &mut Vec<Undo>,
    ) {
        let node = self.node(slot);
        let current = match &node.kind {
            NodeKind::Element(Kind::View(props)) => props.split_pane,
            _ => None,
        };
        if !reset && previous.is_some() == current.is_some() {
            return;
        }
        let id = node.id;
        let previous = self.panes.replace(id, current.map(crate::PaneState::from));
        journal.push(Undo::Pane { id, previous });
    }

    fn validate_split_counts(&self) -> Result<(), Reason> {
        for id in &self.batch.touched.splits {
            let Some(node) = self.get(*id).filter(|node| is_split(node.kind())) else {
                continue;
            };
            let count = node
                .children()
                .take(crate::MAX_SPLIT_PANES + 1)
                .inspect(|_| {
                    #[cfg(all(test, feature = "serde"))]
                    split_validation_tests::VISITS.with(|visits| visits.set(visits.get() + 1));
                })
                .count();
            limit(Resource::SplitPanes, count, crate::MAX_SPLIT_PANES)?;
        }
        Ok(())
    }

    /// Fails with the smallest live node whose `outline_row` is not on a direct child
    /// of an outline list. Every accepted batch leaves each declared node in that
    /// place, and only a create or set of the declaration, a detach from an outline
    /// list or the removal of a list's flag can move one out of it. So this checks
    /// touched rows once each and the children of flag-removed lists once each.
    fn validate_outline_rows(&self) -> Result<(), Reason> {
        let declares =
            |node: &Node| common_props(&node.kind).is_some_and(|props| props.outline_row.is_some());
        let rows = self
            .batch
            .touched
            .outline_rows
            .iter()
            .copied()
            .filter(|id| {
                let Some(&slot) = self.ids.get(id) else {
                    return false;
                };
                #[cfg(test)]
                OUTLINE_VALIDATIONS.with(|count| count.set(count.get() + 1));
                let node = self.node(slot);
                declares(node)
                    && !node.parent.is_some_and(|parent| {
                        list_config(&self.node(parent).kind).is_some_and(|config| {
                            // The conflict rule rejects row metadata on outline lists, so
                            // every direct child is an item row.
                            debug_assert!(!config.outline || config.row_metadata.is_empty());
                            config.outline
                        })
                    })
            });
        let orphaned = self
            .batch
            .touched
            .outline_lists
            .iter()
            .filter_map(|id| self.get(*id))
            .filter(|list| !list_config(list.kind()).is_some_and(|config| config.outline))
            .flat_map(NodeRef::children)
            .filter(|row| {
                #[cfg(test)]
                OUTLINE_VALIDATIONS.with(|count| count.set(count.get() + 1));
                declares(row.node)
            })
            .map(NodeRef::id);
        match rows.chain(orphaned).min() {
            Some(id) => Err(Reason::OutlineRow { id }),
            None => Ok(()),
        }
    }

    /// Fails with the smallest live table whose direct children break the v39 shape
    /// rule (see [`crate::table`]). Only a create or set of the declaration, a change of
    /// a table's children, or a `split` or `list` change on one of them can break an
    /// accepted table, so this reads the children of touched tables once each.
    fn validate_tables(&self) -> Result<(), Reason> {
        self.batch
            .touched
            .tables
            .iter()
            .filter_map(|id| self.get(*id))
            .filter(|node| is_table(node.kind()))
            .filter(|table| {
                !crate::table::shape_valid(table.children().map(|child| common_props(child.kind())))
            })
            .map(NodeRef::id)
            .min()
            .map_or(Ok(()), |id| Err(Reason::Table { id }))
    }

    /// Returns the retained range count across attached and detached lists in O(1).
    #[must_use]
    pub const fn total_selection_ranges(&self) -> usize {
        self.total_selection_ranges
    }

    /// Reads native selection for a selectable list, including detached lists.
    #[must_use]
    pub fn list_selection(&self, id: NodeId) -> Option<&crate::ListSelection> {
        self.selections.get(&id)
    }

    /// Applies a native replacement without advancing the tree revision.
    ///
    /// # Errors
    /// Rejects missing/nonselectable targets, invalid ranges/endpoints/cardinality,
    /// aggregate range budget overflow, and exhausted selection revisions.
    /// Failure leaves the state unchanged.
    pub fn select_rows(
        &mut self,
        id: NodeId,
        ranges: Box<[crate::SelectionRange]>,
        anchor: Option<u32>,
        cursor: Option<u32>,
    ) -> Result<bool, Reason> {
        let slot = self.slot(id)?;
        if list_config(&self.node(slot).kind).is_none_or(|config| config.selection.is_none()) {
            return Err(Reason::Kind { id });
        }
        let request = crate::ListSelectionRequest::new(id, 0, ranges, anchor, cursor)
            .map_err(|_| Reason::ListSelection { id })?;
        if self.selection_request_invalid(&request) {
            return Err(Reason::ListSelection { id });
        }
        let selection = self
            .selections
            .get_mut(&id)
            .unwrap_or_else(|| unreachable!("selectable list owns state"));
        let total = self.total_selection_ranges - selection.ranges().len() + request.ranges.len();
        if total > MAX_TOTAL_SELECTION_RANGES {
            return Err(Reason::ListSelection { id });
        }
        let changed = selection.replace(&request)?;
        self.total_selection_ranges = total;
        Ok(changed)
    }

    fn apply_selection_requests(&mut self, journal: &mut Vec<Undo>) -> Result<(), Reason> {
        for request in std::mem::take(&mut self.batch.requests.selection_queue) {
            let slot = self.slot(request.id)?;
            let selection = self
                .selections
                .get_mut(&request.id)
                .ok_or(Reason::ListSelection { id: request.id })?;
            match request.expected_revision.cmp(&selection.revision()) {
                std::cmp::Ordering::Less => {
                    journal.push(Undo::SelectionReply {
                        id: request.id,
                        reply: SelectionReply::Resync,
                    });
                }
                std::cmp::Ordering::Greater => {
                    return Err(Reason::ListSelection { id: request.id });
                }
                std::cmp::Ordering::Equal => {
                    let total = self.total_selection_ranges - selection.ranges().len()
                        + request.ranges.len();
                    if total > MAX_TOTAL_SELECTION_RANGES {
                        return Err(Reason::ListSelection { id: request.id });
                    }
                    let previous = selection.clone();
                    if selection.replace(&request)? {
                        self.total_selection_ranges = total;
                        journal.push(Undo::Selection {
                            id: request.id,
                            slot,
                            previous: Some(previous),
                            reset: false,
                        });
                        journal.push(Undo::SelectionReply {
                            id: request.id,
                            reply: SelectionReply::Ack,
                        });
                    }
                }
            }
        }
        Ok(())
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

    fn request_list_selection(
        &mut self,
        request: crate::ListSelectionRequest,
    ) -> Result<(), Reason> {
        let slot = self.slot(request.id)?;
        if list_config(&self.node(slot).kind).is_none_or(|config| config.selection.is_none()) {
            return Err(Reason::Kind { id: request.id });
        }
        let revision = self
            .selections
            .get(&request.id)
            .unwrap_or_else(|| unreachable!("selectable list owns state"))
            .revision();
        if !self.batch.requests.selections.insert(request.id)
            || request.expected_revision > revision
        {
            return Err(Reason::ListSelection { id: request.id });
        }
        self.batch.requests.selection_queue.push(request);
        Ok(())
    }

    /// Checks a `set_split_pane` in the documented order: the target exists, is a View
    /// carrying `split_pane` at this op, and has no earlier request in the batch.
    fn request_split_pane(
        &mut self,
        request: crate::SplitPaneRequest,
        journal: &mut Vec<Undo>,
    ) -> Result<(), Reason> {
        let id = request.id();
        let slot = self.slot(id)?;
        if !matches!(
            &self.node(slot).kind,
            NodeKind::Element(Kind::View(props)) if props.split_pane.is_some()
        ) {
            return Err(Reason::Kind { id });
        }
        if !self.batch.requests.splits.insert(id) {
            return Err(Reason::SplitRequest { id });
        }
        let previous = *self
            .panes
            .get(id)
            .unwrap_or_else(|| unreachable!("declared pane owns native state"));
        let state = crate::PaneState {
            size: request.size().or(previous.size),
            collapsed: request.collapsed().unwrap_or(previous.collapsed),
        };
        self.panes.replace(id, Some(state));
        journal.push(Undo::Pane {
            id,
            previous: Some(previous),
        });
        self.batch.outputs.splits.push(id);
        Ok(())
    }

    fn apply_patch_and_modes(
        &mut self,
        id: NodeId,
        props: crate::PropsPatch,
        journal: &mut Vec<Undo>,
    ) -> Result<(), Reason> {
        let slot = self.slot(id)?;
        let selection_changed = props
            .list
            .as_deref()
            .is_some_and(|patch| !matches!(patch, Patch::Keep))
            && (list_config(&self.node(slot).kind)
                .is_some_and(|config| config.selection.is_some())
                || matches!(props.list.as_deref(), Some(Patch::Set(config)) if config.selection.is_some()));
        let pane_changed = props.split_pane != Patch::Keep;
        let pane_reset = props.split_pane == Patch::Reset;
        let split_changed = props.split != Patch::Keep;
        let outline_row_set = matches!(props.outline_row, Patch::Set(_));
        let table_set = matches!(props.table, Patch::Set(_));
        // A header or body candidate changed, so its parent's shape may have.
        let shape_changed = split_changed
            || props
                .list
                .as_deref()
                .is_some_and(|patch| *patch != Patch::Keep);
        // Only a list patch can remove the flag, so other patches skip the read.
        let was_outline = props
            .list
            .as_deref()
            .is_some_and(|patch| *patch != Patch::Keep)
            && list_config(&self.node(slot).kind).is_some_and(|config| config.outline);
        let previous_pane = if pane_changed {
            common_props(&self.node(slot).kind).and_then(|props| props.split_pane)
        } else {
            None
        };
        self.apply_props(id, props, journal)?;
        if split_changed && is_split(&self.node(slot).kind) {
            self.batch.touched.splits.insert(id);
        }
        if outline_row_set {
            self.batch.touched.outline_rows.insert(id);
        }
        if table_set {
            self.batch.touched.tables.insert(id);
        }
        if shape_changed
            && let Some(parent) = self.node(slot).parent
            && is_table(&self.node(parent).kind)
        {
            self.batch.touched.tables.insert(self.node(parent).id);
        }
        if was_outline && !list_config(&self.node(slot).kind).is_some_and(|config| config.outline) {
            self.batch.touched.outline_lists.insert(id);
        }
        if pane_changed {
            self.sync_pane_declaration(slot, previous_pane, pane_reset, journal);
        }
        self.sync_rows_mode(slot, journal, selection_changed);
        Ok(())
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

    fn apply_op(&mut self, op: Op, journal: &mut Vec<Undo>) -> Result<(), Reason> {
        match op {
            Op::MenuBar { root, menu } => {
                let slot = self.slot(root)?;
                if !matches!(self.node(slot).kind, NodeKind::Root) {
                    return Err(Reason::Kind { id: root });
                }
                if let Some(menu) = &menu {
                    menu.validate()
                        .map_err(|reason| Reason::MenuBar { root, reason })?;
                }
                let previous = self.declarations.replace_menu(root, menu);
                journal.push(Undo::MenuBar { root, previous });
            }
            Op::Window {
                root,
                title,
                edited,
            } => {
                let slot = self.slot(root)?;
                if !matches!(self.node(slot).kind, NodeKind::Root) {
                    return Err(Reason::Kind { id: root });
                }
                if title
                    .as_ref()
                    .is_some_and(|title| !crate::menu_bar::valid_title(title))
                    || (title.is_none() && edited)
                {
                    return Err(Reason::WindowTitle { root });
                }
                let previous = self.declarations.replace_window(
                    root,
                    title.map(|title| Box::new(crate::WindowDeclaration { title, edited })),
                );
                journal.push(Undo::Window { root, previous });
            }
            Op::ScrollList(request) => {
                if !self.ids.contains_key(&request.id) {
                    return Err(Reason::Missing { id: request.id });
                }
                if !self.batch.requests.scrolls.insert(request.id) {
                    return Err(Reason::ScrollRequest { id: request.id });
                }
                self.batch.outputs.scrolls.push(request);
            }
            Op::ListRows(request) => self.apply_rows(&request, journal)?,
            Op::SetListSelection(request) => self.request_list_selection(*request)?,
            Op::SetSplitPane(request) => self.request_split_pane(request, journal)?,
            Op::Create { id, kind } => self.apply_create(id, kind, journal)?,
            Op::Patch { id, props } => self.apply_patch_and_modes(id, props, journal)?,
            Op::Text { id, text } => {
                let slot = self.slot(id)?;
                let NodeKind::Element(Kind::Raw(old)) = &self.node(slot).kind else {
                    return Err(Reason::Kind { id });
                };
                self.text_bytes = self.text_total(old.len(), text.len())?;
                let NodeKind::Element(Kind::Raw(current)) = &mut self.node_mut(slot).kind else {
                    unreachable!("validated text target changed kind");
                };
                let previous = std::mem::replace(current, text);
                journal.push(Undo::Text {
                    slot,
                    text: previous,
                });
            }
            Op::Append { parent, child } => self.attach(parent, child, None, journal)?,
            Op::Insert {
                parent,
                child,
                before,
            } => self.attach(parent, child, Some(before), journal)?,
            Op::Remove { parent, child } => {
                let child_slot = self.slot(child)?;
                let Some(parent_slot) = self.node(child_slot).parent else {
                    return Err(Reason::NotChild { parent, child });
                };
                if self.node(parent_slot).id != parent {
                    return Err(Reason::NotChild { parent, child });
                }
                let before = self.node(child_slot).next;
                self.detach(parent_slot, child_slot);
                journal.push(Undo::Removed {
                    parent: parent_slot,
                    child: child_slot,
                    before,
                });
            }
            Op::Destroy { id } => {
                self.destroy(id, journal)?;
            }
            Op::SetInputState(request) => self.set_input_state(request, journal)?,
            Op::SetStepperValue(request) => self.request_stepper_value(&request, journal)?,
            Op::SetSliderValue(request) => self.request_slider_value(&request, journal)?,
        }
        Ok(())
    }

    fn request_slider_value(
        &mut self,
        request: &crate::SliderValueRequest,
        journal: &mut Vec<Undo>,
    ) -> Result<(), Reason> {
        let id = request.id;
        let slot = self.slot(id)?;
        let NodeKind::Element(Kind::Slider(current)) = &self.node(slot).kind else {
            return Err(Reason::Kind { id });
        };
        if current.value.is_none() {
            return Err(Reason::SliderMode { id });
        }
        let current = current.clone();
        if !self.batch.requests.values.insert(id)
            || request.expected_revision > current.state.revision()
        {
            return Err(Reason::SliderRevision { id });
        }
        if request.expected_revision < current.state.revision() {
            journal.push(Undo::SliderReply {
                slot,
                reply: SliderReply::Resync,
            });
            return Ok(());
        }
        let mut next = current.clone();
        if !next
            .state
            .set(next.snap(request.value))
            .map_err(|_| Reason::SliderRevision { id })?
        {
            return Ok(());
        }
        // Requests have their own journal entry: only range patches produce native events.
        journal.push(Undo::SliderApplied {
            slot,
            props: current,
        });
        journal.push(Undo::SliderReply {
            slot,
            reply: SliderReply::Ack,
        });
        self.node_mut(slot).kind = NodeKind::Element(Kind::Slider(next));
        Ok(())
    }

    /// Applies one conditional controlled Stepper request in Slider's order (see
    /// `docs/protocol.md`, "Stepper"): existence, kind, controlled mode, one request
    /// per batch, not ahead, stale resync, clamp, exact echo, exhaustion, replace.
    fn request_stepper_value(
        &mut self,
        request: &crate::StepperValueRequest,
        journal: &mut Vec<Undo>,
    ) -> Result<(), Reason> {
        let id = request.id;
        let slot = self.slot(id)?;
        let NodeKind::Element(Kind::Stepper(current)) = &self.node(slot).kind else {
            return Err(Reason::Kind { id });
        };
        if current.value.is_none() {
            return Err(Reason::StepperMode { id });
        }
        let current = current.clone();
        if !self.batch.requests.values.insert(id)
            || request.expected_revision > current.state.revision()
        {
            return Err(Reason::StepperRevision { id });
        }
        if request.expected_revision < current.state.revision() {
            journal.push(Undo::SliderReply {
                slot,
                reply: SliderReply::Resync,
            });
            return Ok(());
        }
        current.validate_date_value(id, request.value)?;
        let mut next = current.clone();
        let clamped = next.clamp(request.value);
        if !next
            .state
            .set(clamped)
            .map_err(|_| Reason::StepperRevision { id })?
        {
            return Ok(());
        }
        // Requests have their own journal entry: only range patches produce native events.
        journal.push(Undo::StepperApplied {
            slot,
            props: current,
        });
        journal.push(Undo::SliderReply {
            slot,
            reply: SliderReply::Ack,
        });
        self.node_mut(slot).kind = NodeKind::Element(Kind::Stepper(next));
        Ok(())
    }

    /// Applies one conditional controlled-input request (see `docs/protocol.md`,
    /// "Controlled `TextInput`"). Validation that depends only on the request and the
    /// input's declaration runs before the revision comparison, so whether a batch
    /// fails never depends on how far native editing has advanced; only the retained
    /// budget, checked when the request actually replaces text, does.
    fn set_input_state(
        &mut self,
        request: crate::InputStateRequest,
        journal: &mut Vec<Undo>,
    ) -> Result<(), Reason> {
        let id = request.id();
        let slot = self.slot(id)?;
        let NodeKind::Element(Kind::TextInput(input)) = &self.node(slot).kind else {
            return Err(Reason::Kind { id });
        };
        if input.value.is_none() {
            return Err(Reason::InputMode { id });
        }
        if let Some(text) = request.text() {
            validate_input_text(id, text, input.multiline.is_some())?;
            if input
                .max_length_utf16
                .is_some_and(|limit| text.encode_utf16().count() > limit)
            {
                return Err(Reason::InputText { id });
            }
        }
        // A second request could only name a revision this batch produced, which JS has
        // never observed; refusing it also bounds per-batch selection scans by the
        // retained text budget.
        if !self.batch.requests.values.insert(id) {
            return Err(Reason::InputRevision { id });
        }
        let state = self
            .node(slot)
            .edit_state
            .as_deref()
            .unwrap_or_else(|| unreachable!("input owns state"));
        let expected = request.expected_revision();
        if expected > state.revision() {
            return Err(Reason::InputRevision { id });
        }
        if expected < state.revision() {
            // Stale: JS computed this against text it no longer sees, so neither its
            // selection nor its budget is checked against the current buffer.
            journal.push(Undo::InputResync { slot });
            return Ok(());
        }
        let resulting = request.text().unwrap_or(state.text());
        let selection = match request.selection() {
            Some(selection) => Some(crate::editing::Selection {
                anchor: crate::editing::utf16_boundary_to_utf8(resulting, selection.anchor)
                    .ok_or(Reason::InputText { id })?,
                head: crate::editing::utf16_boundary_to_utf8(resulting, selection.head)
                    .ok_or(Reason::InputText { id })?,
            }),
            None => None,
        };
        let text_changes = request.text().is_some_and(|text| text != state.text());
        let selection = selection.unwrap_or_else(|| {
            if text_changes {
                crate::editing::Selection::caret(resulting.len())
            } else {
                state.selection()
            }
        });
        if !text_changes && selection == state.selection() {
            // Exact echo: nothing changes, not even the mark, and JS needs no reply.
            return Ok(());
        }
        if state.marked_range().is_some() {
            // Replacing text or moving the selection would tear down the preedit.
            journal.push(Undo::InputResync { slot });
            return Ok(());
        }
        let old_bytes = state.text().len();
        let text = request.into_text().filter(|_| text_changes);
        let text_bytes = match &text {
            Some(text) => self.text_total(old_bytes, text.len())?,
            None => self.text_bytes,
        };
        let replaced = self
            .node_mut(slot)
            .edit_state
            .as_deref_mut()
            .unwrap_or_else(|| unreachable!("input owns state"))
            .replace_state(text, selection)
            .map_err(|error| match error {
                crate::editing::EditError::RevisionExhausted => Reason::InputRevision { id },
                crate::editing::EditError::TextTooLong
                | crate::editing::EditError::MaxLengthExceeded { .. }
                | crate::editing::EditError::TreeTextBudget => {
                    unreachable!("the tree validated the replacement text")
                }
            })?;
        self.text_bytes = text_bytes;
        journal.push(Undo::InputApplied {
            slot,
            replaced: Box::new(replaced),
        });
        Ok(())
    }

    fn destroy(&mut self, id: NodeId, journal: &mut Vec<Undo>) -> Result<(), Reason> {
        let slot = self.slot(id)?;
        let node = self.node(slot);
        if node.kind == NodeKind::Root {
            return Err(Reason::Kind { id });
        }
        if let Some(parent_slot) = node.parent {
            return Err(Reason::Attached {
                id,
                parent: self.node(parent_slot).id,
            });
        }
        let mut stack = vec![slot];
        while let Some(slot) = stack.pop() {
            let mut child = self.node(slot).first_child;
            while let Some(slot) = child {
                stack.push(slot);
                child = self.node(slot).next;
            }
            let id = self.node(slot).id;
            // Destroying a large subtree must not pay a lookup per node when no
            // windowed list exists.
            if let Some(previous) = (!self.rows.is_empty())
                .then(|| self.rows.remove(&id))
                .flatten()
            {
                journal.push(Undo::Rows {
                    id,
                    slot,
                    previous: Some(previous),
                    reset: false,
                    splices: Box::default(),
                });
            }
            if list_config(&self.node(slot).kind).is_some_and(|config| config.selection.is_some()) {
                let previous = self
                    .selections
                    .remove(&id)
                    .unwrap_or_else(|| unreachable!("selectable list owns state"));
                self.total_selection_ranges -= previous.ranges().len();
                journal.push(Undo::Selection {
                    id,
                    slot,
                    previous: Some(previous),
                    reset: false,
                });
            }
            if !self.panes.is_empty()
                && let Some(previous) = self.panes.replace(id, None)
            {
                journal.push(Undo::Pane {
                    id,
                    previous: Some(previous),
                });
            }
            let node = self.slots.take(slot);
            self.text_bytes -= owned_text_bytes(&node);
            self.list_metadata_entries -= metadata_len(&node.kind);
            let children = if list_config(&node.kind).is_some() {
                self.child_counts.take(id)
            } else {
                0
            };
            if let NodeKind::Element(Kind::Image(image)) = &node.kind {
                self.image_bytes -= image.source.value.as_str().len();
            }
            self.ids.remove(&node.id);
            self.free.push(slot);
            journal.push(Undo::Destroyed {
                slot,
                node: Box::new(node),
                children,
            });
        }
        Ok(())
    }

    fn attach(
        &mut self,
        parent: NodeId,
        child: NodeId,
        before: Option<NodeId>,
        journal: &mut Vec<Undo>,
    ) -> Result<(), Reason> {
        let parent_slot = self.slot(parent)?;
        let child_slot = self.slot(child)?;
        let parent_node = self.node(parent_slot);
        let child_node = self.node(child_slot);
        if child_node.kind == NodeKind::Root {
            return Err(Reason::Kind { id: child });
        }
        if let Some(slot) = child_node.parent {
            return Err(Reason::Attached {
                id: child,
                parent: self.node(slot).id,
            });
        }
        if !matches!(
            (&parent_node.kind, &child_node.kind),
            (
                NodeKind::Root | NodeKind::Element(Kind::View(_)),
                NodeKind::Element(
                    Kind::View(_)
                        | Kind::Text(_)
                        | Kind::TextInput(_)
                        | Kind::Image(_)
                        | Kind::Slider(_)
                        | Kind::Stepper(_)
                        | Kind::ActivityIndicator(_)
                )
            ) | (
                NodeKind::Element(Kind::Text(_)),
                NodeKind::Element(Kind::Text(_) | Kind::Raw(_))
            )
        ) || (!matches!(parent_node.kind, NodeKind::Root) && has_layer(&child_node.kind))
        {
            return Err(Reason::ChildKind { parent, child });
        }
        // A leaf child cannot be an ancestor; initial mounts remain linear even at depth.
        if child_node.first_child.is_some() || parent_slot == child_slot {
            let mut cursor = Some(parent_slot);
            while let Some(slot) = cursor {
                if slot == child_slot {
                    return Err(Reason::Cycle { parent, child });
                }
                cursor = self.node(slot).parent;
            }
        }
        let before = if let Some(id) = before {
            let anchor = self
                .ids
                .get(&id)
                .copied()
                .filter(|&slot| self.node(slot).parent == Some(parent_slot))
                .ok_or(Reason::NotChild { parent, child: id })?;
            Some(anchor)
        } else {
            None
        };
        self.check_depth(parent_slot, child_slot)?;
        self.link(parent_slot, child_slot, before);
        journal.push(Undo::Attached {
            parent: parent_slot,
            child: child_slot,
        });
        Ok(())
    }

    fn check_depth(&self, parent: Slot, child: Slot) -> Result<(), Reason> {
        let mut ancestor = parent;
        let mut parent_depth = 0;
        while self.node(ancestor).kind != NodeKind::Root {
            let Some(next) = self.node(ancestor).parent else {
                return Ok(());
            };
            ancestor = next;
            parent_depth += 1;
            // A root cannot be reached beyond the accepted depth budget.
            if parent_depth > MAX_DEPTH {
                return Ok(());
            }
        }
        if self.node(child).first_child.is_none() {
            return limit(Resource::Depth, parent_depth + 1, MAX_DEPTH);
        }
        let mut pending = vec![(child, parent_depth + 1)];
        let mut deepest = parent_depth;
        while let Some((slot, depth)) = pending.pop() {
            deepest = deepest.max(depth);
            let mut child = self.node(slot).first_child;
            while let Some(slot) = child {
                pending.push((slot, depth + 1));
                child = self.node(slot).next;
            }
        }
        limit(Resource::Depth, deepest, MAX_DEPTH)
    }

    // Called only inside the selectable-list branch, so ordinary links pay no
    // allocation, hash operation or per-child tracking lookup.
    fn note_selection_edges(
        &mut self,
        parent: Slot,
        child: Slot,
        previous: Option<Slot>,
        next: Option<Slot>,
    ) {
        let list = self.node(parent).id;
        for slot in [Some(child), previous, next].into_iter().flatten() {
            self.batch.outputs.selection_edges.push(SelectionEdge {
                list,
                row: self.node(slot).id,
            });
        }
    }

    /// Marks a split or table whose direct children are about to change for its
    /// batch-end check. One declaration read serves both.
    fn note_container_children(&mut self, parent: Slot) {
        let node = self.node(parent);
        let NodeKind::Element(Kind::View(props)) = &node.kind else {
            return;
        };
        let (split, table) = (props.split.is_some(), props.table.is_some());
        let id = node.id;
        if split {
            self.batch.touched.splits.insert(id);
        }
        if table {
            self.batch.touched.tables.insert(id);
        }
    }

    fn link(&mut self, parent: Slot, child: Slot, before: Option<Slot>) {
        let id = self.node(parent).id;
        self.note_container_children(parent);
        if let Some(config) = list_config(&self.node(parent).kind) {
            let track_children = !config.windowed && config.selection.is_some();
            let has_metadata = !config.row_metadata.entries().is_empty();
            let track_edges = config.selection.is_some();
            if track_edges {
                self.note_selection_edges(
                    parent,
                    child,
                    before.map_or(self.node(parent).last_child, |anchor| {
                        self.node(anchor).previous
                    }),
                    before,
                );
            }
            if track_children {
                self.batch.touched.rows_children.insert(id);
            }
            self.child_counts.increment(id);
            if has_metadata {
                self.batch.touched.metadata.insert(id);
            }
        }
        // Keep the windowed declaration in sync with the authoritative child count.
        if !self.rows.is_empty() {
            let id = self.node(parent).id;
            if let Some(state) = self.rows.get_mut(&id) {
                state.children += 1;
                self.batch.touched.rows.insert(id);
            }
        }
        debug_assert!(self.node(child).parent.is_none());
        let previous = before.map_or(self.node(parent).last_child, |anchor| {
            self.node(anchor).previous
        });
        if let Some(previous) = previous {
            self.node_mut(previous).next = Some(child);
        } else {
            self.node_mut(parent).first_child = Some(child);
        }
        if let Some(next) = before {
            self.node_mut(next).previous = Some(child);
        } else {
            self.node_mut(parent).last_child = Some(child);
        }
        let node = self.node_mut(child);
        node.parent = Some(parent);
        node.previous = previous;
        node.next = before;
    }

    fn detach(&mut self, parent: Slot, child: Slot) {
        let id = self.node(parent).id;
        self.note_container_children(parent);
        // The parent's flags decide, so detaching ordinary rows reads no child
        // declaration. A list that lost the flag earlier in this batch may still hold
        // declared rows, and may no longer be a list at all.
        if !self.batch.touched.outline_lists.is_empty()
            && self.batch.touched.outline_lists.contains(&id)
        {
            let row = self.node(child).id;
            self.batch.touched.outline_rows.insert(row);
        }
        if let Some(config) = list_config(&self.node(parent).kind) {
            let track_children = !config.windowed && config.selection.is_some();
            let has_metadata = !config.row_metadata.entries().is_empty();
            let track_edges = config.selection.is_some();
            if config.outline {
                let row = self.node(child).id;
                self.batch.touched.outline_rows.insert(row);
            }
            if track_edges {
                self.note_selection_edges(
                    parent,
                    child,
                    self.node(child).previous,
                    self.node(child).next,
                );
            }
            if track_children {
                self.batch.touched.rows_children.insert(id);
            }
            self.child_counts.decrement(id);
            if has_metadata {
                self.batch.touched.metadata.insert(id);
            }
        }
        // Keep the windowed declaration in sync with the authoritative child count.
        if !self.rows.is_empty() {
            let id = self.node(parent).id;
            if let Some(state) = self.rows.get_mut(&id) {
                state.children -= 1;
                self.batch.touched.rows.insert(id);
            }
        }
        debug_assert_eq!(self.node(child).parent, Some(parent));
        let previous = self.node(child).previous;
        let next = self.node(child).next;
        if let Some(previous) = previous {
            self.node_mut(previous).next = next;
        } else {
            self.node_mut(parent).first_child = next;
        }
        if let Some(next) = next {
            self.node_mut(next).previous = previous;
        } else {
            self.node_mut(parent).last_child = previous;
        }
        let node = self.node_mut(child);
        node.parent = None;
        node.previous = None;
        node.next = None;
    }

    // Membership changes alone walk children. Retaining the previous count makes
    // rollback exact after inverse links, without walking those children again.
    fn sync_list_count(&mut self, slot: Slot, was_list: bool, is_list: bool) -> Option<usize> {
        if was_list == is_list {
            return None;
        }
        let id = self.node(slot).id;
        let previous = self.child_counts.take(id);
        if is_list {
            let mut count = 0;
            let mut child = self.node(slot).first_child;
            while let Some(slot) = child {
                count += 1;
                child = self.node(slot).next;
            }
            if count > 0 {
                self.child_counts.set(id, count);
            }
        }
        Some(previous)
    }

    fn restore_props(&mut self, slot: Slot, props: Props, children: Option<usize>) {
        if let Some(children) = children {
            let id = self.node(slot).id;
            self.child_counts.set(id, children);
        }
        let target = match &mut self.node_mut(slot).kind {
            NodeKind::Element(Kind::View(target) | Kind::Text(target)) => target,
            NodeKind::Element(Kind::TextInput(input)) => &mut input.props,
            NodeKind::Element(Kind::Stepper(stepper)) => &mut stepper.props,
            NodeKind::Element(Kind::Slider(slider)) => &mut slider.props,
            NodeKind::Element(Kind::Image(image)) => &mut image.props,
            NodeKind::Element(Kind::ActivityIndicator(indicator)) => &mut indicator.props,
            _ => unreachable!("props journal target changed kind"),
        };
        *target = props;
    }

    fn restore_selection(&mut self, id: NodeId, previous: Option<crate::ListSelection>) {
        if let Some(current) = self.selections.remove(&id) {
            self.total_selection_ranges -= current.ranges().len();
        }
        if let Some(previous) = previous {
            self.total_selection_ranges += previous.ranges().len();
            self.selections.insert(id, previous);
        }
    }

    fn restore_rows(&mut self, id: NodeId, previous: Option<crate::ListRowsState>) {
        self.rows.remove(&id);
        if let Some(previous) = previous {
            self.rows.insert(id, previous);
        }
    }

    fn rollback_created(&mut self, slot: Slot, reused: bool) {
        let node = self.slots.take(slot);
        self.ids.remove(&node.id);
        if reused {
            self.free.push(slot);
        } else {
            debug_assert_eq!(slot.0 + 1, self.slots.0.len());
            self.slots.0.pop();
        }
    }

    fn rollback(&mut self, journal: &mut Vec<Undo>) {
        for undo in journal.drain(..).rev() {
            match undo {
                Undo::Pane { id, previous } => {
                    self.panes.replace(id, previous);
                }
                Undo::MenuBar { root, previous } => {
                    self.declarations.replace_menu(root, previous);
                }
                Undo::Window { root, previous } => {
                    self.declarations.replace_window(root, previous);
                }
                Undo::Selection { id, previous, .. } => self.restore_selection(id, previous),
                Undo::Rows { id, previous, .. } => self.restore_rows(id, previous),
                Undo::Created { slot, reused } => self.rollback_created(slot, reused),
                Undo::Text { slot, text } => {
                    let NodeKind::Element(Kind::Raw(current)) = &mut self.node_mut(slot).kind
                    else {
                        unreachable!("text journal target changed kind");
                    };
                    *current = text;
                }
                Undo::Slider { slot, props, .. } | Undo::SliderApplied { slot, props } => {
                    self.node_mut(slot).kind = NodeKind::Element(Kind::Slider(props));
                }
                Undo::Stepper { slot, props, .. } | Undo::StepperApplied { slot, props } => {
                    self.node_mut(slot).kind = NodeKind::Element(Kind::Stepper(props));
                }
                Undo::Indicator { slot, animating } => {
                    let NodeKind::Element(Kind::ActivityIndicator(current)) =
                        &mut self.node_mut(slot).kind
                    else {
                        unreachable!("indicator journal changed kind");
                    };
                    current.animating = animating;
                }
                Undo::Image { slot, props } => {
                    self.node_mut(slot).kind = NodeKind::Element(Kind::Image(props));
                }
                Undo::Input { slot, props } => {
                    let node = self.node_mut(slot);
                    node.edit_state
                        .as_mut()
                        .unwrap_or_else(|| unreachable!("input journal owns state"))
                        .set_max_length(props.max_length_utf16);
                    node.kind = NodeKind::Element(Kind::TextInput(props));
                }
                Undo::Props {
                    slot,
                    props,
                    children,
                    ..
                } => self.restore_props(slot, *props, children),
                Undo::Attached { child, .. } => {
                    // link creates the parent before recording this inverse.
                    let parent = self.node(child).parent;
                    let parent = parent
                        .unwrap_or_else(|| unreachable!("attached journal target lost parent"));
                    self.detach(parent, child);
                }
                Undo::Removed {
                    parent,
                    child,
                    before,
                } => self.link(parent, child, before),
                Undo::Destroyed {
                    slot,
                    node,
                    children,
                } => {
                    if children > 0 {
                        self.child_counts.set(node.id, children);
                    }
                    let retired = self.free.pop();
                    debug_assert_eq!(retired, Some(slot));
                    self.ids.insert(node.id, slot);
                    self.slots.restore(slot, *node);
                }
                Undo::InputApplied { slot, replaced } => {
                    self.node_mut(slot)
                        .edit_state
                        .as_deref_mut()
                        .unwrap_or_else(|| unreachable!("input journal owns state"))
                        .restore_state(*replaced);
                }
                Undo::SelectionReply { .. }
                | Undo::SliderReply { .. }
                | Undo::InputResync { .. } => {}
            }
        }
        // The `link` and `detach` calls above recorded these again.
        self.batch.touched.clear();
        self.batch.outputs.selection_edges.clear();
    }
}

fn creates_image(op: &Op) -> bool {
    matches!(
        op,
        Op::Create {
            kind: Kind::Image(_),
            ..
        }
    )
}

fn list_config(kind: &NodeKind) -> Option<&crate::ListConfig> {
    common_props(kind).and_then(|props| props.list.as_deref())
}

fn metadata_len(kind: &NodeKind) -> usize {
    list_config(kind).map_or(0, |config| config.row_metadata.entries().len())
}

fn validate_searchbox_patch(
    id: NodeId,
    kind: &NodeKind,
    update: Option<&Patch<crate::Accessibility>>,
) -> Result<(), Reason> {
    if matches!(update, Some(Patch::Set(declaration))
        if declaration.role == Some(crate::AccessibilityRole::SearchBox))
        && !matches!(kind, NodeKind::Element(Kind::TextInput(_)))
    {
        return Err(Reason::Kind { id });
    }
    Ok(())
}

fn patch<T: Default>(target: &mut T, update: Patch<T>) {
    match update {
        Patch::Keep => {}
        Patch::Reset => *target = T::default(),
        Patch::Set(value) => *target = value,
    }
}

fn apply_view_patch(current: &mut Props, storage: crate::ViewPatchStorage) {
    let update = crate::ViewPatch::from(storage);
    patch(&mut current.window_drag, update.window_drag);
    patch_optional(&mut current.drop, update.drop);
    patch(&mut current.drop_style, update.drop_style);
    patch(&mut current.selected_style, update.selected_style);
    patch(&mut current.inactive_style, update.inactive_style);
    patch_optional(&mut current.number_of_lines, update.number_of_lines);
    patch(&mut current.ellipsize_mode, update.ellipsize_mode);
    patch_optional(&mut current.split, update.split);
    patch_optional(&mut current.outline_row, update.outline_row);
    patch_optional(&mut current.table, update.table);
    patch_optional(&mut current.table_cell, update.table_cell);
    patch_optional(&mut current.chevron, update.chevron);
    patch_optional(&mut current.focus_group, update.focus_group);
    patch_optional(&mut current.focus_entry, update.focus_entry);
    apply_split_pane_patch(&mut current.split_pane, update.split_pane);
    match update.layer.map(|layer| *layer).unwrap_or_default() {
        Patch::Keep => {}
        Patch::Reset => current.layer = None,
        Patch::Set(value) => current.layer = Some(Box::new(value)),
    }
}

/// A set over an existing declaration keeps that declaration's `default_size` and
/// `default_collapsed`: they initialize live state once, when the declaration first
/// appears, so later values are validated by decoding and then ignored.
fn apply_split_pane_patch(current: &mut Option<crate::SplitPane>, update: Patch<crate::SplitPane>) {
    match (current.as_mut(), update) {
        (_, Patch::Keep) => {}
        (_, Patch::Reset) => *current = None,
        (Some(previous), Patch::Set(next)) => {
            *previous = crate::SplitPane {
                default_size: previous.default_size,
                default_collapsed: previous.default_collapsed,
                ..next
            };
        }
        (None, Patch::Set(next)) => *current = Some(next),
    }
}

/// A View cannot combine `list` with non-none `scroll`, nor `split` with either, nor
/// `table` with any of the three.
fn view_conflict(props: &Props) -> bool {
    let scrolls = props.scroll != Scroll::None;
    (props.list.is_some() && scrolls)
        || (props.split.is_some() && (scrolls || props.list.is_some()))
        || (props.table.is_some() && (scrolls || props.list.is_some() || props.split.is_some()))
        || props
            .list
            .as_deref()
            .is_some_and(crate::outline::outline_conflicts)
}

/// Whether a declared pane range has `max` at least `min`; no declaration is valid.
fn split_range_valid(props: &Props) -> bool {
    props
        .split_pane
        .as_ref()
        .is_none_or(crate::SplitPane::range_valid)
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
        || props.drop != current.drop;
    change.focusable = props.focusable != current.focusable;
    change.hidden = props.hidden != current.hidden;
    change.scroll = props.scroll != current.scroll;
    change.list = props.list != current.list;
    // Both sides are canonical, so an empty declaration never differs from none.
    change.accessibility = props.accessibility != current.accessibility;
    // Implies `accessibility`: equal declarations have equal tooltips.
    change.tooltip = change.accessibility && tooltip(props) != tooltip(current);
    change.declaration_changes = (u8::from(props.layer != current.layer)
        * NodeChange::LAYER_CHANGED)
        | (u8::from(
            props.focus_group != current.focus_group || props.focus_entry != current.focus_entry,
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
                || props.table_cell != current.table_cell,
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

fn common_props(kind: &NodeKind) -> Option<&Props> {
    match kind {
        NodeKind::Element(kind) => kind_props(kind),
        NodeKind::Root => None,
    }
}

fn owned_text_bytes(node: &Node) -> usize {
    let declared = crate::accessibility::declaration_bytes(
        common_props(&node.kind).and_then(|props| props.accessibility.as_deref()),
    );
    declared
        + match &node.kind {
            NodeKind::Element(Kind::Raw(text)) => text.len(),
            NodeKind::Element(Kind::TextInput(input)) => {
                node.edit_state
                    .as_ref()
                    .unwrap_or_else(|| unreachable!("input owns state"))
                    .text()
                    .len()
                    + input.placeholder.len()
            }
            _ => 0,
        }
}

/// Common props of every kind that has them; Raw has none.
fn kind_props(kind: &Kind) -> Option<&Props> {
    match kind {
        Kind::View(props) | Kind::Text(props) => Some(props),
        Kind::TextInput(input) => Some(&input.props),
        Kind::Image(image) => Some(&image.props),
        Kind::Stepper(stepper) => Some(&stepper.props),
        Kind::Slider(slider) => Some(&slider.props),
        Kind::ActivityIndicator(indicator) => Some(&indicator.props),
        Kind::Raw(_) => None,
    }
}

fn kind_props_mut(kind: &mut Kind) -> Option<&mut Props> {
    match kind {
        Kind::View(props) | Kind::Text(props) => Some(props),
        Kind::TextInput(input) => Some(&mut input.props),
        Kind::Image(image) => Some(&mut image.props),
        Kind::Stepper(stepper) => Some(&mut stepper.props),
        Kind::Slider(slider) => Some(&mut slider.props),
        Kind::ActivityIndicator(indicator) => Some(&mut indicator.props),
        Kind::Raw(_) => None,
    }
}

/// Label and hint bytes an op carries, charged to the batch text budget: every
/// declaration in a create and every replacement in a patch, even an unchanged one.
fn batch_accessibility_bytes(op: &Op) -> usize {
    match op {
        Op::Create { kind, .. } => crate::accessibility::declaration_bytes(
            kind_props(kind).and_then(|props| props.accessibility.as_deref()),
        ),
        Op::Patch { props, .. } => match props.accessibility.as_deref() {
            Some(Patch::Set(declaration)) => declaration.text_bytes(),
            Some(Patch::Keep | Patch::Reset) | None => 0,
        },
        _ => 0,
    }
}

fn validate_input_text(id: NodeId, text: &str, multiline: bool) -> Result<(), Reason> {
    limit(Resource::TextBytes, text.len(), MAX_TEXT_BYTES)?;
    if text.contains(['\r', '\u{2028}', '\u{2029}']) || (!multiline && text.contains('\n')) {
        return Err(Reason::InputText { id });
    }
    Ok(())
}

/// Create-time declaration rules. An empty `default_value` is its default, so it is
/// indistinguishable from absence and does not conflict with a controlled `value`.
fn validate_input(id: NodeId, input: &crate::TextInputProps) -> Result<(), Reason> {
    if (input.value.is_some() && !input.default_value.is_empty())
        || (input.multiline.is_some() && input.combobox.is_some())
    {
        return Err(Reason::InputMode { id });
    }
    if input.props.scroll != Scroll::None || input.props.list.is_some() {
        return Err(Reason::Kind { id });
    }
    let initial = input.value.as_deref().unwrap_or(&input.default_value);
    validate_input_text(id, initial, input.multiline.is_some())?;
    validate_input_text(id, &input.placeholder, input.multiline.is_some())?;
    if input
        .max_length_utf16
        .is_some_and(|limit| limit > MAX_TEXT_BYTES || initial.encode_utf16().count() > limit)
    {
        return Err(Reason::InputText { id });
    }
    Ok(())
}

fn patch_field<T: Default + Clone>(target: &mut T, update: &Patch<T>) {
    patch(target, update.clone());
}

fn validate_image(id: NodeId, image: &crate::ImageProps) -> Result<(), Reason> {
    let props = &image.props;
    if props.scroll != Scroll::None
        || props.list.is_some()
        || props.style.padding.is_some()
        || props
            .hover_style
            .style()
            .is_some_and(|style| style.padding.is_some())
        || props
            .focus_style
            .style()
            .is_some_and(|style| style.padding.is_some())
        || props
            .pressed_style
            .style()
            .is_some_and(|style| style.padding.is_some())
    {
        return Err(Reason::Kind { id });
    }
    limit(
        Resource::ImageBytes,
        image.source.value.as_str().len(),
        image.source.value.byte_limit(),
    )
}

fn charge_batch_image(op: &Op, image_bytes: &mut usize) -> Result<(), Reason> {
    let source = match op {
        Op::Create {
            kind: Kind::Image(image),
            ..
        } => Some(image.source.as_ref()),
        Op::Patch { props, .. } => props
            .image
            .as_deref()
            .and_then(|image| match &image.source {
                Patch::Set(source) => Some(source),
                _ => None,
            }),
        _ => None,
    };
    if let Some(source) = source {
        limit(
            Resource::ImageBytes,
            source.value.as_str().len(),
            source.value.byte_limit(),
        )?;
        *image_bytes = image_bytes.saturating_add(source.value.as_str().len());
        limit(
            Resource::BatchImageBytes,
            *image_bytes,
            crate::MAX_BATCH_IMAGE_BYTES,
        )?;
    }
    Ok(())
}

fn validate_create_kind(id: NodeId, kind: &Kind) -> Result<(), Reason> {
    if !matches!(kind, Kind::Text(_))
        && kind_props(kind).is_some_and(|props| {
            props.selectable
                || props.number_of_lines.is_some()
                || props.ellipsize_mode != crate::EllipsizeMode::Tail
        })
    {
        return Err(Reason::Kind { id });
    }
    if !matches!(kind, Kind::View(_))
        && kind_props(kind).is_some_and(|props| {
            props.layer.is_some()
                || props.focus_group.is_some()
                || props.window_drag
                || props.drop.is_some()
                || !props.drop_style.is_empty()
                || props.split.is_some()
                || props.outline_row.is_some()
                || props.split_pane.is_some()
                || props.table.is_some()
                || props.table_cell.is_some()
                || props.chevron.is_some()
                || props.focus_entry.is_some()
        })
    {
        return Err(Reason::Kind { id });
    }
    if !matches!(kind, Kind::View(_) | Kind::Text(_))
        && kind_props(kind)
            .is_some_and(|props| props.context_menu || !props.selected_style.is_empty())
    {
        return Err(Reason::Kind { id });
    }
    if !matches!(
        kind,
        Kind::View(_) | Kind::Text(_) | Kind::TextInput(_) | Kind::Image(_)
    ) && kind_props(kind).is_some_and(|props| !props.inactive_style.is_empty())
    {
        return Err(Reason::Kind { id });
    }
    if let Kind::ActivityIndicator(indicator) = kind
        && (indicator.props.scroll != Scroll::None || indicator.props.list.is_some())
    {
        return Err(Reason::Kind { id });
    }
    if let Kind::Text(props) = kind
        && (props.scroll != Scroll::None || props.list.is_some())
    {
        return Err(Reason::Kind { id });
    }
    if let Kind::View(props) = kind {
        if view_conflict(props) {
            return Err(Reason::Conflict { id });
        }
        if !split_range_valid(props) {
            return Err(Reason::SplitRange { id });
        }
    }
    Ok(())
}

/// Whether a Slider or Stepper declaration or live state differs from its journal entry.
fn numeric_props_differ(kind: &NodeKind, undo: &Undo) -> bool {
    match (kind, undo) {
        (NodeKind::Element(Kind::Slider(current)), Undo::Slider { props, .. }) => props != current,
        (NodeKind::Element(Kind::Stepper(current)), Undo::Stepper { props, .. }) => {
            props != current
        }
        _ => unreachable!("numeric journal changed kind"),
    }
}

/// The common props a patch may edit on this node, or `None` when the patch
/// touches a field the kind does not have (`kind`).
fn patch_target<'kind>(
    kind: &'kind mut NodeKind,
    props: &crate::PropsPatch,
) -> Option<&'kind mut Props> {
    match kind {
        NodeKind::Element(Kind::View(current)) if keeps_text_only(props) => Some(current),
        NodeKind::Element(Kind::ActivityIndicator(indicator)) if keeps_control_only(props) => {
            Some(&mut indicator.props)
        }
        NodeKind::Element(Kind::Slider(slider)) if keeps_control_only(props) => {
            Some(&mut slider.props)
        }
        NodeKind::Element(Kind::Stepper(stepper))
            if keeps_control_only(props) && props.press == Patch::Keep =>
        {
            Some(&mut stepper.props)
        }
        NodeKind::Element(Kind::Image(image)) if keeps_leaf_only(props) => Some(&mut image.props),
        NodeKind::Element(Kind::TextInput(input)) if keeps_leaf_only(props) => {
            Some(&mut input.props)
        }
        NodeKind::Element(Kind::Text(current)) if keeps_view_only(props) => Some(current),
        NodeKind::Root
        | NodeKind::Element(
            Kind::View(_)
            | Kind::Text(_)
            | Kind::Raw(_)
            | Kind::TextInput(_)
            | Kind::Image(_)
            | Kind::ActivityIndicator(_)
            | Kind::Slider(_)
            | Kind::Stepper(_),
        ) => None,
    }
}

/// Keep, reset to `default` or replace one declaration field.
fn patch_or<Value: Copy>(target: &mut Value, update: &Patch<Value>, default: Value) {
    match *update {
        Patch::Keep => {}
        Patch::Reset => *target = default,
        Patch::Set(value) => *target = value,
    }
}

/// Stepper's target-specific patch restrictions, checked before any field applies:
/// a non-keep `press` or Slider-only field is the wrong kind, and a step patch must
/// stay strictly positive (the shared envelope admits Slider's zero step).
fn validate_stepper_patch_kind(id: NodeId, props: &crate::PropsPatch) -> Result<(), Reason> {
    if props.press != Patch::Keep {
        return Err(Reason::Kind { id });
    }
    let Some(numeric) = props.slider.as_deref() else {
        return Ok(());
    };
    if numeric.slide != Patch::Keep
        || numeric.track_color != Patch::Keep
        || numeric.fill_color != Patch::Keep
        || numeric.thumb_color != Patch::Keep
    {
        return Err(Reason::Kind { id });
    }
    Ok(())
}

fn is_split(kind: &NodeKind) -> bool {
    matches!(kind, NodeKind::Element(Kind::View(props)) if props.split.is_some())
}

fn is_table(kind: &NodeKind) -> bool {
    matches!(kind, NodeKind::Element(Kind::View(props)) if props.table.is_some())
}

// Leaf state owners and windowed Views are disjoint; each owns one latest channel.
fn owns_latest_channel(kind: &NodeKind) -> bool {
    match kind {
        NodeKind::Element(
            Kind::TextInput(_) | Kind::Image(_) | Kind::Slider(_) | Kind::Stepper(_),
        ) => true,
        NodeKind::Element(Kind::View(props)) => {
            props.split.is_some()
                || props
                    .list
                    .as_ref()
                    .is_some_and(|list| list.windowed || list.selection.is_some())
        }
        _ => false,
    }
}

fn patch_optional<Value>(target: &mut Option<Value>, update: Patch<Value>) {
    match update {
        Patch::Keep => {}
        Patch::Reset => *target = None,
        Patch::Set(value) => *target = Some(value),
    }
}

/// Whether a patch leaves every View-only prop (`scroll`, `list`, `layer`, `focus_group`,
/// `window_drag`, `drop`, `drop_style`, `split`, `split_pane`, `outline_row`, `table`, `table_cell`,
/// `chevron`, `focus_entry`) unchanged, as a patch must on every other kind with props.
fn keeps_view_only(props: &crate::PropsPatch) -> bool {
    props.window_drag == Patch::Keep
        && props.chevron == Patch::Keep
        && props.focus_entry == Patch::Keep
        && props.drop == Patch::Keep
        && props.split == Patch::Keep
        && props.outline_row == Patch::Keep
        && props.table == Patch::Keep
        && props.table_cell == Patch::Keep
        && props.split_pane == Patch::Keep
        && props.drop_style == Patch::Keep
        && props.focus_group == Patch::Keep
        && props.scroll == Patch::Keep
        && props
            .list
            .as_deref()
            .is_none_or(|update| *update == Patch::Keep)
        && props
            .layer
            .as_deref()
            .is_none_or(|update| *update == Patch::Keep)
}

/// Whether a patch leaves every Text-only declaration unchanged.
fn keeps_text_only(props: &crate::PropsPatch) -> bool {
    props.selectable == Patch::Keep
        && props.number_of_lines == Patch::Keep
        && props.ellipsize_mode == Patch::Keep
}

/// Whether a leaf patch leaves View/Text-only declarations unchanged.
fn keeps_leaf_only(props: &crate::PropsPatch) -> bool {
    keeps_view_only(props)
        && props.context_menu == Patch::Keep
        && keeps_text_only(props)
        && props.selected_style == Patch::Keep
}

/// Whether a Slider, Stepper or `ActivityIndicator` patch leaves every declaration those
/// kinds lack unchanged: the leaf-only ones and `inactive_style` (v53), which only View,
/// Text, `TextInput` and Image take.
fn keeps_control_only(props: &crate::PropsPatch) -> bool {
    keeps_leaf_only(props) && props.inactive_style == Patch::Keep
}

/// Whether a node is a layer View, which only a root may parent.
fn has_layer(kind: &NodeKind) -> bool {
    matches!(kind, NodeKind::Element(Kind::View(props)) if props.layer.is_some())
}

fn has_changes(change: &NodeChange) -> bool {
    change.created
        || change.style
        || change.layout_style
        || change.hover_style
        || change.focus_style
        || change.pressed_style
        || change.press
        || change.focusable
        || change.hidden
        || change.scroll
        || change.list
        || change.list_rows
        || change.input
        || change.slider
        || change.indicator
        || change.image
        || change.accessibility
        || change.tooltip
        || change.focus_group()
        || change.drop_style()
        || change.selected_style()
        || change.split()
        || change.selection()
        || change.selection_reply().is_some()
        || change.layer()
        || change.input_reply.is_some()
        || change.slider_reply.is_some()
        || change.text
        || change.parent
        || change.children
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn child_change_tracking_only_visits_nonwindowed_selectable_lists()
    -> Result<(), Box<dyn std::error::Error>> {
        let extent = crate::ListExtent::Fixed(crate::ItemExtent::new(28.0)?);
        let config = |windowed, selectable: bool| crate::ListConfig {
            outline: false,
            axis: crate::ListAxis::Vertical,
            extent,
            windowed,
            selection: selectable.then_some(crate::SelectionConfig {
                mode: crate::SelectionMode::Multiple,
                allow_empty: true,
                highlight: crate::SelectionHighlight::Native,
            }),
            overscan: None,
            reorder: false,
            row_metadata: crate::ListMetadata::default(),
        };
        for declaration in [
            None,
            Some(config(false, false)),
            Some(config(true, false)),
            Some(config(true, true)),
            Some(config(false, true)),
        ] {
            let mut tree = Tree::new();
            let parent = NodeId::new(FIRST_NODE_ID)?;
            let child = NodeId::new(FIRST_NODE_ID + 1)?;
            let needs_tracking = declaration
                .as_ref()
                .is_some_and(|config| !config.windowed && config.selection.is_some());
            let tracks_edges = declaration
                .as_ref()
                .is_some_and(|config| config.selection.is_some());
            let props = Props {
                list: declaration.map(Box::new),
                ..Props::default()
            };
            tree.apply(Batch {
                version: PROTOCOL_VERSION,
                ops: vec![
                    Op::Create {
                        id: parent,
                        kind: Kind::View(props),
                    },
                    Op::Create {
                        id: child,
                        kind: Kind::View(Props::default()),
                    },
                ],
            })?;
            let parent_slot = *tree.ids.get(&parent).ok_or("parent missing")?;
            let child_slot = *tree.ids.get(&child).ok_or("child missing")?;
            // Inspect before batch cleanup so an unnecessary insertion cannot be hidden.
            tree.link(parent_slot, child_slot, None);
            assert_eq!(
                tree.batch.touched.rows_children.contains(&parent),
                needs_tracking
            );
            assert_eq!(!tree.batch.outputs.selection_edges.is_empty(), tracks_edges);
            tree.batch.outputs.selection_edges.clear();
            tree.batch.touched.rows_children.clear();
            tree.detach(parent_slot, child_slot);
            assert_eq!(
                tree.batch.touched.rows_children.contains(&parent),
                needs_tracking
            );
            assert_eq!(!tree.batch.outputs.selection_edges.is_empty(), tracks_edges);
        }
        Ok(())
    }

    #[test]
    fn selection_edges_are_commit_local_and_rollback_discards_them()
    -> Result<(), Box<dyn std::error::Error>> {
        let mut tree = Tree::new();
        let parent = NodeId::new(FIRST_NODE_ID)?;
        let child = NodeId::new(FIRST_NODE_ID + 1)?;
        let batch = |ops| Batch {
            version: PROTOCOL_VERSION,
            ops,
        };
        tree.apply(batch(vec![
            Op::Create {
                id: parent,
                kind: Kind::View(Props {
                    list: Some(Box::new(crate::ListConfig {
                        outline: false,
                        axis: crate::ListAxis::Vertical,
                        extent: crate::ListExtent::Fixed(crate::ItemExtent::new(20.0)?),
                        windowed: false,
                        reorder: false,
                        overscan: None,
                        row_metadata: crate::ListMetadata::default(),
                        selection: Some(crate::SelectionConfig {
                            mode: crate::SelectionMode::Multiple,
                            allow_empty: true,
                            highlight: crate::SelectionHighlight::Native,
                        }),
                    })),
                    ..Props::default()
                }),
            },
            Op::Create {
                id: child,
                kind: Kind::View(Props::default()),
            },
        ]))?;
        let attach = Op::Append { parent, child };
        assert!(
            tree.apply(batch(vec![attach.clone(), attach.clone()]))
                .is_err()
        );
        assert!(tree.batch.outputs.selection_edges.is_empty());
        assert!(tree.get(child).ok_or("child missing")?.parent().is_none());
        assert!(tree.apply(batch(Vec::new()))?.selection_edges.is_empty());
        let changes = tree.apply(batch(vec![
            attach,
            Op::ListRows(Box::new(crate::ListRowsRequest::new(
                parent,
                1,
                1,
                vec![crate::ListRun { start: 0, count: 1 }].into(),
                vec![crate::ListSplice {
                    at: 0,
                    remove: 0,
                    insert: 1,
                }]
                .into(),
            )?)),
        ]))?;
        assert_eq!(
            changes.selection_edges,
            vec![SelectionEdge {
                list: parent,
                row: child
            }]
        );
        assert!(tree.batch.outputs.selection_edges.is_empty());
        assert!(tree.apply(batch(Vec::new()))?.selection_edges.is_empty());
        Ok(())
    }

    #[test]
    fn every_per_batch_field_counts_until_its_part_is_cleared()
    -> Result<(), Box<dyn std::error::Error>> {
        let id = NodeId::new(FIRST_NODE_ID)?;
        let selection = crate::ListSelectionRequest {
            id,
            expected_revision: 0,
            ranges: Box::default(),
            anchor: None,
            cursor: None,
        };
        let scroll = crate::ListScroll {
            id,
            target: crate::ScrollTarget::End,
        };
        let edge = SelectionEdge { list: id, row: id };
        let marks: [&dyn Fn(&mut BatchState); 16] = [
            &|batch| _ = batch.requests.values.insert(id),
            &|batch| _ = batch.requests.scrolls.insert(id),
            &|batch| _ = batch.requests.selections.insert(id),
            &|batch| batch.requests.selection_queue.push(selection.clone()),
            &|batch| _ = batch.requests.splits.insert(id),
            &|batch| _ = batch.requests.rows.insert(id),
            &|batch| _ = batch.touched.splits.insert(id),
            &|batch| _ = batch.touched.tables.insert(id),
            &|batch| _ = batch.touched.outline_rows.insert(id),
            &|batch| _ = batch.touched.outline_lists.insert(id),
            &|batch| _ = batch.touched.rows_children.insert(id),
            &|batch| _ = batch.touched.metadata.insert(id),
            &|batch| _ = batch.touched.rows.insert(id),
            &|batch| batch.outputs.scrolls.push(scroll),
            &|batch| batch.outputs.splits.push(id),
            &|batch| batch.outputs.selection_edges.push(edge),
        ];
        for mark in marks {
            let mut batch = BatchState::default();
            mark(&mut batch);
            assert!(!batch.is_empty());
            batch.requests.clear();
            batch.touched.clear();
            batch.outputs.clear();
            assert!(batch.is_empty());
        }
        Ok(())
    }

    #[test]
    #[cfg(debug_assertions)]
    #[should_panic(expected = "per-batch state survived the last apply")]
    fn apply_asserts_that_no_per_batch_state_is_left_over() {
        let mut tree = Tree::new();
        // Any dirty field trips the assertion; `touched.metadata` stands in for all of them.
        tree.batch
            .touched
            .metadata
            .insert(NodeId::new(FIRST_NODE_ID).unwrap());
        let applied = tree.apply(Batch {
            version: PROTOCOL_VERSION,
            ops: Vec::new(),
        });
        // Reached only if the assertion did not fire.
        assert!(applied.is_err(), "{applied:?}");
    }

    #[test]
    fn sibling_navigation_is_linear_in_both_directions() -> Result<(), Box<dyn std::error::Error>> {
        let mut tree = Tree::new();
        let root = NodeId::new(0)?;
        tree.add_root(root)?;
        let count = 20_000;
        let mut ops = Vec::new();
        for offset in 0..count {
            let child = NodeId::new(FIRST_NODE_ID + offset)?;
            ops.push(Op::Create {
                id: child,
                kind: Kind::View(Props::default()),
            });
            ops.push(Op::Append {
                parent: root,
                child,
            });
        }
        tree.apply(Batch {
            version: PROTOCOL_VERSION,
            ops,
        })?;
        let root = tree.get(root).ok_or("root missing")?;
        assert!(root.next_sibling().is_none());
        assert!(root.previous_sibling().is_none());
        STORAGE_ACCESSES.with(|accesses| accesses.set(0));
        let mut cursor = root.children().next();
        for offset in 0..count {
            let node = cursor.ok_or("forward traversal ended early")?;
            assert_eq!(node.id(), NodeId::new(FIRST_NODE_ID + offset)?);
            cursor = node.next_sibling();
        }
        assert!(cursor.is_none());
        let forward = STORAGE_ACCESSES.with(std::cell::Cell::get);
        assert_eq!(forward, usize::try_from(count)?);
        STORAGE_ACCESSES.with(|accesses| accesses.set(0));
        cursor = root.children().next_back();
        for offset in (0..count).rev() {
            let node = cursor.ok_or("reverse traversal ended early")?;
            assert_eq!(node.id(), NodeId::new(FIRST_NODE_ID + offset)?);
            cursor = node.previous_sibling();
        }
        assert!(cursor.is_none());
        let reverse = STORAGE_ACCESSES.with(std::cell::Cell::get);
        assert_eq!(reverse, usize::try_from(count)?);
        Ok(())
    }

    fn empty() -> Batch {
        Batch {
            version: PROTOCOL_VERSION,
            ops: vec![],
        }
    }

    #[test]
    fn created_images_reports_only_commits_with_image_creates()
    -> Result<(), Box<dyn std::error::Error>> {
        let mut tree = Tree::new();
        let raw = NodeId::new(FIRST_NODE_ID)?;
        let image = NodeId::new(FIRST_NODE_ID + 1)?;
        let create_image = Op::Create {
            id: image,
            kind: Kind::Image(Box::new(crate::ImageProps {
                props: Props::default(),
                source: std::sync::Arc::new(crate::ImageRequest {
                    request: crate::ImageRequestId::new(1)?,
                    value: crate::ImageSource::Bundle("test.png".into()),
                }),
                resize_mode: crate::ResizeMode::Contain,
                load_start: false,
                load: false,
                error: false,
            })),
        };
        let apply = |tree: &mut Tree, ops| {
            tree.apply(Batch {
                version: crate::PROTOCOL_VERSION,
                ops,
            })
        };
        assert!(
            !apply(
                &mut tree,
                vec![Op::Create {
                    id: raw,
                    kind: Kind::Raw("before".into()),
                }]
            )?
            .created_images
        );
        assert!(
            !apply(
                &mut tree,
                vec![Op::Text {
                    id: raw,
                    text: "after".into(),
                }]
            )?
            .created_images
        );
        let mut ephemeral = tree.clone();
        let changes = apply(
            &mut ephemeral,
            vec![create_image.clone(), Op::Destroy { id: image }],
        )?;
        assert!(changes.created_images);
        assert!(changes.live.is_empty());
        assert!(apply(&mut tree, vec![create_image])?.created_images);
        assert!(!apply(&mut tree, vec![])?.created_images);
        let before = tree.clone();
        assert!(
            apply(
                &mut tree,
                vec![Op::Destroy { id: image }, Op::Destroy { id: image }]
            )
            .is_err()
        );
        assert_eq!(tree, before);
        assert!(!apply(&mut tree, vec![])?.created_images);
        Ok(())
    }

    #[test]
    fn rows_splice_validation_and_binding_do_not_scan_mounted_children()
    -> Result<(), Box<dyn std::error::Error>> {
        let list = NodeId::new(FIRST_NODE_ID)?;
        let mut accesses_by_count = Vec::new();
        for count in [2_000_u32, 20_000] {
            let mut tree = Tree::new();
            let config = crate::ListConfig {
                outline: false,
                row_metadata: crate::ListMetadata::default(),
                reorder: false,
                selection: None,
                windowed: true,
                axis: crate::ListAxis::Vertical,
                extent: crate::ListExtent::Fixed(crate::ItemExtent::new(40.0)?),
                overscan: None,
            };
            let mut ops = vec![Op::Create {
                id: list,
                kind: Kind::View(Props {
                    list: Some(Box::new(config.clone())),
                    ..Props::default()
                }),
            }];
            for offset in 0..count {
                let child = NodeId::new(FIRST_NODE_ID + 1 + u64::from(offset))?;
                ops.push(Op::Create {
                    id: child,
                    kind: Kind::View(Props::default()),
                });
                ops.push(Op::Append {
                    parent: list,
                    child,
                });
            }
            let mounted: Box<[_]> = Box::new([crate::ListRun { start: 0, count }]);
            ops.push(Op::ListRows(Box::new(crate::ListRowsRequest::new(
                list,
                1,
                count,
                mounted.clone(),
                Box::new([crate::ListSplice {
                    at: 0,
                    remove: 0,
                    insert: count,
                }]),
            )?)));
            tree.apply(Batch {
                version: PROTOCOL_VERSION,
                ops,
            })?;
            let splices = (0..u32::try_from(crate::MAX_LIST_SPLICES)?)
                .map(|at| crate::ListSplice {
                    at,
                    remove: 1,
                    insert: 1,
                })
                .collect();
            STORAGE_ACCESSES.with(|accesses| accesses.set(0));
            tree.apply(Batch {
                version: PROTOCOL_VERSION,
                ops: vec![Op::ListRows(Box::new(crate::ListRowsRequest::new(
                    list, 2, count, mounted, splices,
                )?))],
            })?;
            accesses_by_count.push(STORAGE_ACCESSES.with(std::cell::Cell::get));
        }
        assert_eq!(accesses_by_count.first(), accesses_by_count.last());
        assert!(accesses_by_count.into_iter().all(|accesses| accesses < 20));
        Ok(())
    }

    #[test]
    fn mode_toggle_child_scans_are_bounded_once_per_batch() -> Result<(), Box<dyn std::error::Error>>
    {
        let list = NodeId::new(FIRST_NODE_ID)?;
        for count in [100_u32, 2_000] {
            let config = crate::ListConfig {
                outline: false,
                row_metadata: crate::ListMetadata::default(),
                reorder: false,
                selection: None,
                windowed: false,
                axis: crate::ListAxis::Vertical,
                extent: crate::ListExtent::Fixed(crate::ItemExtent::new(40.0)?),
                overscan: None,
            };
            let mut tree = Tree::new();
            let mut ops = vec![Op::Create {
                id: list,
                kind: Kind::View(Props {
                    list: Some(Box::new(config.clone())),
                    ..Props::default()
                }),
            }];
            for offset in 0..count {
                let child = NodeId::new(FIRST_NODE_ID + 1 + u64::from(offset))?;
                ops.push(Op::Create {
                    id: child,
                    kind: Kind::View(Props::default()),
                });
                ops.push(Op::Append {
                    parent: list,
                    child,
                });
            }
            tree.apply(Batch {
                version: PROTOCOL_VERSION,
                ops,
            })?;
            let mut work = Vec::new();
            for toggles in [1_usize, 100] {
                let mut candidate = tree.clone();
                let mut ops = Vec::new();
                for _ in 0..toggles {
                    for windowed in [true, false] {
                        ops.push(Op::Patch {
                            id: list,
                            props: crate::PropsPatch {
                                list: Some(Box::new(Patch::Set(crate::ListConfig {
                                    reorder: false,
                                    selection: None,
                                    row_metadata: crate::ListMetadata::default(),
                                    windowed,
                                    ..config
                                }))),
                                ..Default::default()
                            },
                        });
                    }
                }
                STORAGE_ACCESSES.with(|accesses| accesses.set(0));
                candidate.apply(Batch {
                    version: PROTOCOL_VERSION,
                    ops,
                })?;
                work.push(STORAGE_ACCESSES.with(std::cell::Cell::get));
            }
            let extra_toggles = work.get(1).ok_or("missing repeated work")?
                - work.first().ok_or("missing baseline work")?;
            // Repeated toggles may visit the list and its journal, never its children.
            assert!(extra_toggles < 100 * 100);
        }
        Ok(())
    }

    #[test]
    fn equality_ignores_report_scratch() -> Result<(), Box<dyn std::error::Error>> {
        let mut tree = Tree::new();
        tree.add_root(NodeId::new(0)?)?;
        tree.apply(empty())?;
        let mut other = tree.clone();
        other.marks = ReportMarks::default();
        assert_eq!(tree, other);
        Ok(())
    }

    #[test]
    fn revision_exhaustion_preserves_tree() -> Result<(), crate::ValueError> {
        let mut tree = Tree {
            revision: u64::MAX,
            ..Tree::default()
        };
        let before = tree.clone();
        assert_eq!(
            tree.apply(empty()),
            Err(ApplyError::Batch {
                reason: Reason::Revision
            })
        );
        assert_eq!(tree, before);
        assert_eq!(tree.add_root(NodeId::new(0)?), Err(Reason::Revision));
        assert_eq!(tree, before);
        Ok(())
    }

    #[test]
    fn exhausted_slider_requests_preserve_state_and_allow_echoes()
    -> Result<(), Box<dyn std::error::Error>> {
        let id = NodeId::new(FIRST_NODE_ID)?;
        let mut tree = Tree::new();
        tree.apply(Batch {
            version: PROTOCOL_VERSION,
            ops: vec![Op::Create {
                id,
                kind: Kind::Slider(Box::new(crate::SliderProps {
                    value: Some(0.0),
                    ..crate::SliderProps::default()
                })),
            }],
        })?;
        let slot = tree.slot(id)?;
        let NodeKind::Element(Kind::Slider(slider)) = &mut tree.node_mut(slot).kind else {
            unreachable!("test created a slider");
        };
        slider.state.set_revision_for_test(crate::MAX_ID);
        let before = tree.clone();
        let request = |value| -> Result<Batch, crate::ValueError> {
            Ok(Batch {
                version: PROTOCOL_VERSION,
                ops: vec![Op::SetSliderValue(Box::new(
                    crate::SliderValueRequest::new(id, crate::MAX_ID, value)?,
                ))],
            })
        };
        assert_eq!(
            tree.apply(request(1.0)?),
            Err(ApplyError::Op {
                op: 0,
                reason: Reason::SliderRevision { id }
            })
        );
        assert_eq!(tree, before);
        let changes = tree.apply(request(0.0)?)?;
        assert!(changes.live.is_empty());
        assert!(changes.slider_events.is_empty());
        Ok(())
    }

    #[test]
    fn input_damage_accessor_consumes_only_live_input_damage()
    -> Result<(), Box<dyn std::error::Error>> {
        let id = NodeId::new(FIRST_NODE_ID)?;
        let mut tree = Tree::new();
        assert_eq!(tree.take_input_damage(id), None);
        tree.apply(Batch {
            version: PROTOCOL_VERSION,
            ops: vec![Op::Create {
                id,
                kind: Kind::TextInput(Box::new(crate::TextInputProps {
                    default_value: "abc".into(),
                    ..crate::TextInputProps::default()
                })),
            }],
        })?;
        assert_eq!(tree.take_input_damage(id), Some(0..3));
        assert_eq!(tree.take_input_damage(id), None);
        tree.edit_input(
            id,
            crate::editing::EditCommand::Replace {
                range: None,
                text: "x",
            },
        )?;
        assert_eq!(tree.take_input_damage(id), Some(3..4));
        assert_eq!(tree.take_input_damage(id), None);
        Ok(())
    }

    #[test]
    fn a_rolled_back_controlled_request_widens_input_damage_to_the_whole_text()
    -> Result<(), Box<dyn std::error::Error>> {
        let id = NodeId::new(FIRST_NODE_ID)?;
        let mut tree = Tree::new();
        tree.apply(Batch {
            version: PROTOCOL_VERSION,
            ops: vec![Op::Create {
                id,
                kind: Kind::TextInput(Box::new(crate::TextInputProps {
                    value: Some("ab\ncd".into()),
                    multiline: Some(crate::Multiline::new(crate::InputEnter::Newline, 1, None)?),
                    ..crate::TextInputProps::default()
                })),
            }],
        })?;
        let slot = tree.slot(id)?;
        let damage = |tree: &mut Tree| -> Result<Option<std::ops::Range<usize>>, &str> {
            Ok(tree
                .node_mut(slot)
                .edit_state
                .as_deref_mut()
                .ok_or("input owns state")?
                .take_damage())
        };
        damage(&mut tree)?;
        let before = tree.clone();
        // The request applies, then the duplicate creation rejects the whole batch.
        let rejected = tree.apply(Batch {
            version: PROTOCOL_VERSION,
            ops: vec![
                Op::SetInputState(crate::InputStateRequest::new(
                    id,
                    0,
                    Some("ab\nXd".into()),
                    None,
                )?),
                Op::Create {
                    id,
                    kind: Kind::Raw("duplicate".into()),
                },
            ],
        });
        assert!(rejected.is_err());
        assert_eq!(tree, before);
        assert_eq!(damage(&mut tree)?, Some(0..5));
        // An accepted request reports only its own change.
        tree.apply(Batch {
            version: PROTOCOL_VERSION,
            ops: vec![Op::SetInputState(crate::InputStateRequest::new(
                id,
                0,
                Some("ab\nXd".into()),
                None,
            )?)],
        })?;
        assert_eq!(damage(&mut tree)?, Some(3..4));
        Ok(())
    }

    #[test]
    fn an_exhausted_edit_revision_rejects_only_changing_requests()
    -> Result<(), Box<dyn std::error::Error>> {
        let id = NodeId::new(FIRST_NODE_ID)?;
        let mut tree = Tree::new();
        tree.apply(Batch {
            version: PROTOCOL_VERSION,
            ops: vec![Op::Create {
                id,
                kind: Kind::TextInput(Box::new(crate::TextInputProps {
                    value: Some("a".into()),
                    ..crate::TextInputProps::default()
                })),
            }],
        })?;
        let slot = tree.slot(id)?;
        let maximum = crate::editing::MAX_EDIT_REVISION;
        tree.node_mut(slot)
            .edit_state
            .as_deref_mut()
            .ok_or("input owns state")?
            .set_revision_for_test(maximum);
        let request = |text: &str| -> Result<Batch, crate::ValueError> {
            Ok(Batch {
                version: PROTOCOL_VERSION,
                ops: vec![
                    Op::Create {
                        id: NodeId::new(FIRST_NODE_ID + 1)?,
                        kind: Kind::Raw("rolled back".into()),
                    },
                    Op::SetInputState(crate::InputStateRequest::new(
                        id,
                        maximum,
                        Some(text.into()),
                        None,
                    )?),
                ],
            })
        };
        let before = tree.clone();
        assert_eq!(
            tree.apply(request("b")?),
            Err(ApplyError::Op {
                op: 1,
                reason: Reason::InputRevision { id },
            })
        );
        assert_eq!(tree, before);
        // An exact echo needs no new revision, so exhaustion does not refuse it.
        tree.apply(request("a")?)?;
        assert_eq!(
            tree.edit_state(id).map(crate::editing::EditState::text),
            Some("a")
        );
        Ok(())
    }

    #[test]
    fn remount_reuses_free_slots_without_growing_the_arena()
    -> Result<(), Box<dyn std::error::Error>> {
        let count = 5_000;
        let mut tree = Tree::new();
        let root = NodeId::new(0)?;
        tree.add_root(root)?;
        let mount = |base: u64| -> Result<Batch, crate::ValueError> {
            let mut ops = Vec::new();
            for offset in 0..count {
                let child = NodeId::new(FIRST_NODE_ID + base + offset)?;
                ops.push(Op::Create {
                    id: child,
                    kind: Kind::View(Props::default()),
                });
                ops.push(Op::Append {
                    parent: root,
                    child,
                });
            }
            Ok(Batch {
                version: PROTOCOL_VERSION,
                ops,
            })
        };
        let unmount = |base: u64| -> Result<Batch, crate::ValueError> {
            let mut ops = Vec::new();
            for offset in 0..count {
                let child = NodeId::new(FIRST_NODE_ID + base + offset)?;
                ops.push(Op::Remove {
                    parent: root,
                    child,
                });
                ops.push(Op::Destroy { id: child });
            }
            Ok(Batch {
                version: PROTOCOL_VERSION,
                ops,
            })
        };
        tree.apply(mount(0)?)?;
        tree.apply(unmount(0)?)?;
        let capacity = tree.slots.0.capacity();
        assert!(capacity >= 5_001);
        tree.apply(mount(count)?)?;
        assert_eq!(
            tree.slots.0.capacity(),
            capacity,
            "free slots cover the remount"
        );
        // A mount larger than the free list grows the arena by the difference only.
        tree.apply(unmount(count)?)?;
        let mut larger = mount(2 * count)?;
        larger.ops.extend(mount(3 * count)?.ops);
        tree.apply(larger)?;
        assert!(tree.slots.0.capacity() >= 10_001);
        Ok(())
    }

    #[test]
    fn sibling_mutations_touch_a_fixed_number_of_slots() -> Result<(), Box<dyn std::error::Error>> {
        let mut measured = Vec::new();
        for count in [2_000, 20_000] {
            let mut tree = Tree::new();
            let root = NodeId::new(0)?;
            tree.add_root(root)?;
            let mut ops = Vec::new();
            for offset in 0..count {
                let child = NodeId::new(FIRST_NODE_ID + offset)?;
                ops.push(Op::Create {
                    id: child,
                    kind: Kind::View(Props::default()),
                });
                ops.push(Op::Append {
                    parent: root,
                    child,
                });
            }
            tree.apply(Batch {
                version: PROTOCOL_VERSION,
                ops,
            })?;
            STORAGE_ACCESSES.with(|accesses| accesses.set(0));
            tree.apply(Batch {
                version: PROTOCOL_VERSION,
                ops: vec![
                    Op::Remove {
                        parent: root,
                        child: NodeId::new(FIRST_NODE_ID)?,
                    },
                    Op::Insert {
                        parent: root,
                        child: NodeId::new(FIRST_NODE_ID)?,
                        before: NodeId::new(FIRST_NODE_ID + count - 1)?,
                    },
                ],
            })?;
            measured.push(STORAGE_ACCESSES.with(std::cell::Cell::get));
        }
        assert_eq!(measured.first(), measured.last());
        assert!(measured.into_iter().all(|accesses| accesses < 40));
        Ok(())
    }

    #[test]
    fn compact_arena_keeps_geometric_slack_below_doubling() {
        let mut storage = Storage(Vec::with_capacity(1_000));
        storage.0.resize_with(1_000, || None);
        storage.reserve(1);
        assert_eq!(storage.0.capacity(), 1_500);
        storage.0.resize_with(1_500, || None);
        storage.reserve(1);
        assert_eq!(storage.0.capacity(), 2_250);
        storage.reserve(4_000);
        assert_eq!(storage.0.capacity(), 5_500);
    }

    #[test]
    fn node_record_size_stays_compact() {
        assert_eq!(size_of::<Node>(), 168);
        assert_eq!(size_of::<NodeChange>(), 32);
        println!(
            "Node={} NodeChange={}",
            size_of::<Node>(),
            size_of::<NodeChange>()
        );
    }
}

/// Conditional slider request reply; each slider owes at most one per batch.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SliderReply {
    /// A current request changed the live state.
    Ack,
    /// A stale request needs the latest native state.
    Resync,
}

fn charge_batch_metadata(op: &Op, entries: &mut usize) -> Result<(), Reason> {
    *entries = entries.saturating_add(crate::protocol::submitted_metadata_entries(op));
    limit(
        Resource::BatchListMetadataEntries,
        *entries,
        crate::MAX_BATCH_LIST_METADATA_ENTRIES,
    )?;
    Ok(())
}

#[cfg(all(test, feature = "serde"))]
mod metadata_validation_tests {
    // Fixture decoding and application are assertions in this focused counter test.
    #![allow(clippy::unwrap_used)]
    use super::*;
    use serde_json::json;

    fn decode(ops: Vec<serde_json::Value>) -> Batch {
        serde_json::from_value(
            json!({"version":PROTOCOL_VERSION,"ops":serde_json::Value::Array(ops)}),
        )
        .unwrap()
    }

    #[test]
    fn non_list_mount_does_not_access_child_count_map() {
        let mut tree = Tree::new();
        tree.add_root(NodeId::new(0).unwrap()).unwrap();
        let mut ops = Vec::new();
        for id in 65_536..85_536 {
            ops.push(json!({"op":"create","id":id,"kind":{"view":{}}}));
            ops.push(json!({"op":"append","parent":if id == 65_536 {0} else {65_536},"child":id}));
        }
        CHILD_COUNT_MAP_OPERATIONS.with(|count| count.set(0));
        tree.apply(decode(ops)).unwrap();
        CHILD_COUNT_MAP_OPERATIONS.with(|count| assert_eq!(count.get(), 0));
        assert!(tree.child_counts.0.is_empty());
    }

    #[test]
    fn list_membership_counts_are_removed_and_restored_by_rollback() {
        let mut tree = Tree::new();
        let list = json!({"axis":"vertical","item_extent":20});
        let setup = vec![
            json!({"op":"create","id":65536,"kind":{"view":{"list":list}}}),
            json!({"op":"create","id":65537,"kind":{"view":{}}}),
            json!({"op":"append","parent":65536,"child":65537}),
        ];
        let empty = tree.clone();
        let mut rejected = setup.clone();
        rejected.push(json!({"op":"destroy","id":99999}));
        assert!(tree.apply(decode(rejected)).is_err());
        assert_eq!(tree, empty);
        assert!(tree.child_counts.0.is_empty());
        tree.apply(decode(setup)).unwrap();
        let mounted = tree.clone();
        let reset = json!({"op":"patch","id":65536,"props":{"list":"reset"}});
        assert!(
            tree.apply(decode(vec![
                reset.clone(),
                json!({"op":"remove","parent":65536,"child":65537}),
                json!({"op":"destroy","id":99999}),
            ]))
            .is_err()
        );
        assert_eq!(tree, mounted);
        tree.apply(decode(vec![reset])).unwrap();
        assert!(tree.child_counts.0.is_empty());
        let ordinary = tree.clone();
        assert!(
            tree.apply(decode(vec![
                json!({"op":"patch","id":65536,"props":{"list":{"set":list}}}),
                json!({"op":"remove","parent":65536,"child":65537}),
                json!({"op":"destroy","id":99999}),
            ]))
            .is_err()
        );
        assert_eq!(tree, ordinary);
        assert!(tree.child_counts.0.is_empty());
    }

    #[test]
    fn unrelated_commits_do_not_visit_metadata_and_repeated_edits_validate_once() {
        let mut tree = Tree::new();
        let batch = |ops| {
            serde_json::from_value::<Batch>(json!({"version":PROTOCOL_VERSION,"ops":ops})).unwrap()
        };
        tree.apply(batch(json!([
            {"op":"create","id":65536,"kind":{"view":{"list":{"axis":"vertical","item_extent":20,"row_metadata":[{"index":0,"kind":"header"}]}}}},
            {"op":"create","id":65537,"kind":{"view":{}}},
            {"op":"append","parent":65536,"child":65537},
            {"op":"create","id":65538,"kind":{"raw":"old"}}
        ]))).unwrap();
        METADATA_VALIDATIONS.with(|count| count.set(0));
        tree.apply(batch(json!([{"op":"text","id":65538,"text":"new"}])))
            .unwrap();
        METADATA_VALIDATIONS.with(|count| assert_eq!(count.get(), 0));
        tree.apply(batch(json!([
            {"op":"remove","parent":65536,"child":65537},
            {"op":"append","parent":65536,"child":65537},
            {"op":"remove","parent":65536,"child":65537},
            {"op":"append","parent":65536,"child":65537}
        ])))
        .unwrap();
        METADATA_VALIDATIONS.with(|count| assert_eq!(count.get(), 1));
    }
}

#[cfg(all(test, feature = "serde"))]
mod split_validation_tests {
    use super::*;
    use serde_json::{Value, json};

    thread_local! {
        pub(super) static VISITS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    }

    fn apply(tree: &mut Tree, ops: Value) -> Result<ChangeSet, ApplyError> {
        let mut object = serde_json::Map::new();
        object.insert("version".into(), json!(PROTOCOL_VERSION));
        object.insert("ops".into(), ops);
        let batch = serde_json::from_value(Value::Object(object))
            .unwrap_or_else(|error| unreachable!("valid test batch: {error}"));
        tree.apply(batch)
    }

    #[test]
    fn split_validation_visits_only_touched_splits_once_and_stops_at_257() {
        let mut tree = Tree::new();
        let mut ops = vec![json!({"op":"create","id":65536,"kind":{"view":{"split":{}}}})];
        for child in 65537..65793 {
            ops.push(json!({"op":"create","id":child,"kind":{"view":{}}}));
            ops.push(json!({"op":"append","parent":65536,"child":child}));
        }
        VISITS.with(|visits| visits.set(0));
        assert!(apply(&mut tree, ops.into()).is_ok());
        VISITS.with(|visits| assert_eq!(visits.replace(0), 256));
        // An ordinary patch, pane declaration, request and new detached node leave
        // the untouched container's children alone.
        assert!(
            apply(
                &mut tree,
                json!([
                    {"op":"patch","id":65537,"props":{"hidden":{"set":true}}},
                    {"op":"patch","id":65538,"props":{"split_pane":{"set":{}}}},
                    {"op":"set_split_pane","id":65538,"size":3},
                    {"op":"create","id":70000,"kind":{"view":{}}}
                ])
            )
            .is_ok()
        );
        VISITS.with(|visits| assert_eq!(visits.replace(0), 0));
        assert!(
            apply(
                &mut tree,
                json!([
                    {"op":"append","parent":65536,"child":70000},
                    {"op":"remove","parent":65536,"child":65537},
                    {"op":"append","parent":65536,"child":65537}
                ])
            )
            .is_err()
        );
        VISITS.with(|visits| assert_eq!(visits.replace(0), 257));
        // Rollback's link operations must not leave touched scratch for next apply.
        assert!(apply(&mut tree, json!([])).is_ok());
        VISITS.with(|visits| assert_eq!(visits.replace(0), 0));
    }
}

#[cfg(all(test, feature = "serde"))]
mod outline_validation_tests {
    use super::*;
    use serde_json::{Value, json};

    const ROWS: u64 = 20_000;

    const ROW_VISITS: usize = 20_000;

    const LIST: u64 = 65536;

    fn apply(tree: &mut Tree, ops: Vec<Value>) -> Result<ChangeSet, ApplyError> {
        let mut object = serde_json::Map::new();
        object.insert("version".into(), json!(PROTOCOL_VERSION));
        object.insert("ops".into(), Value::Array(ops));
        let batch = serde_json::from_value(Value::Object(object))
            .unwrap_or_else(|error| unreachable!("valid test batch: {error}"));
        tree.apply(batch)
    }

    fn visits() -> usize {
        OUTLINE_VALIDATIONS.with(|count| count.replace(0))
    }

    fn rows_op(revision: u64, count: u64, splice: [u64; 3]) -> Value {
        let [at, remove, insert] = splice;
        json!({"op":"list_rows","id":LIST,"revision":revision,"count":count,
            "mounted":[{"start":0,"count":count}],
            "splices":[{"at":at,"remove":remove,"insert":insert}]})
    }

    fn mount(outline: bool) -> Tree {
        let mut config = json!({"axis":"vertical","item_extent":20,"selection":{"mode":"single"}});
        let mut declaration = json!({});
        if outline {
            if let Some(object) = config.as_object_mut() {
                object.insert("outline".into(), json!(true));
            }
            declaration = json!({"outline_row":{"level":1,"expandable":false,"expanded":false}});
        }
        let mut ops = vec![json!({"op":"create","id":LIST,"kind":{"view":{"list":config}}})];
        for row in LIST + 1..=LIST + ROWS {
            ops.push(json!({"op":"create","id":row,"kind":{"view":declaration}}));
            ops.push(json!({"op":"append","parent":LIST,"child":row}));
        }
        ops.push(rows_op(1, ROWS, [0, 0, ROWS]));
        let mut tree = Tree::new();
        visits();
        assert!(apply(&mut tree, ops).is_ok());
        tree
    }

    #[test]
    fn plain_lists_never_validate_outline_rows() {
        let mut tree = mount(false);
        assert_eq!(visits(), 0);
        let middle = LIST + ROWS / 2;
        assert!(
            apply(
                &mut tree,
                vec![
                    json!({"op":"create","id":LIST + ROWS + 1,"kind":{"view":{}}}),
                    json!({"op":"insert","parent":LIST,"child":LIST + ROWS + 1,"before":middle}),
                    json!({"op":"remove","parent":LIST,"child":middle}),
                    json!({"op":"destroy","id":middle}),
                    rows_op(2, ROWS, [ROWS / 2 - 1, 1, 1]),
                ]
            )
            .is_ok()
        );
        assert_eq!(visits(), 0);
    }

    #[test]
    fn outline_validation_is_linear_in_touched_rows_and_flag_removed_lists() {
        let mut tree = mount(true);
        assert_eq!(visits(), ROW_VISITS);
        let middle = LIST + ROWS / 2;
        // One row changes: one visit, not a scan of its 19,999 siblings.
        let declared = |level: u32| json!({"level":level,"expandable":true,"expanded":false});
        let set = |level: u32| json!({"outline_row":{"set":declared(level)}});
        assert!(
            apply(
                &mut tree,
                vec![json!({"op":"patch","id":middle,"props":set(2)})]
            )
            .is_ok()
        );
        assert_eq!(visits(), 1);
        // One row inserted in the middle, then one moved to the end.
        let inserted = LIST + ROWS + 1;
        assert!(
            apply(
                &mut tree,
                vec![
                    json!({"op":"create","id":inserted,"kind":{"view":{"outline_row":declared(1)}}}),
                    json!({"op":"insert","parent":LIST,"child":inserted,"before":middle}),
                    rows_op(2, ROWS + 1, [ROWS / 2 - 1, 0, 1]),
                ]
            )
            .is_ok()
        );
        assert_eq!(visits(), 1);
        assert!(
            apply(
                &mut tree,
                vec![
                    json!({"op":"remove","parent":LIST,"child":middle}),
                    json!({"op":"append","parent":LIST,"child":middle}),
                    json!({"op":"list_rows","id":LIST,"revision":3,"count":ROWS + 1,
                    "mounted":[{"start":0,"count":ROWS + 1}],
                    "splices":[
                        {"at":ROWS / 2,"remove":1,"insert":0},
                        {"at":ROWS,"remove":0,"insert":1}
                    ]}),
                ]
            )
            .is_ok()
        );
        assert_eq!(visits(), 1);
        // Removed and destroyed rows, flag-keeping list patches and ordinary row
        // patches visit nothing.
        assert!(
            apply(
                &mut tree,
                vec![
                    json!({"op":"remove","parent":LIST,"child":inserted}),
                    json!({"op":"destroy","id":inserted}),
                    json!({"op":"patch","id":LIST + 1,"props":{"hidden":{"set":true}}}),
                    json!({"op":"patch","id":LIST,"props":{"list":{"set":{
                        "axis":"vertical","item_extent":24,"outline":true,
                        "selection":{"mode":"single"}
                    }}}}),
                    rows_op(4, ROWS, [ROWS / 2 - 1, 1, 0]),
                ]
            )
            .is_ok()
        );
        assert_eq!(visits(), 0);
        // Removing the flag twice in one batch scans the children once. A rejected
        // batch (one row left declared) and an accepted one (all reset) cost the same.
        let plain = json!({"list":{"set":{
            "axis":"vertical","item_extent":20,"selection":{"mode":"single"}
        }}});
        let mut ops = vec![
            json!({"op":"patch","id":LIST,"props":plain}),
            json!({"op":"patch","id":LIST,"props":plain}),
        ];
        ops.extend(
            (LIST + 2..=LIST + ROWS)
                .map(|row| json!({"op":"patch","id":row,"props":{"outline_row":"reset"}})),
        );
        let before = tree.clone();
        assert_eq!(
            apply(&mut tree, ops.clone()).err(),
            Some(ApplyError::Batch {
                reason: Reason::OutlineRow {
                    id: NodeId::new(LIST + 1).unwrap_or_else(|_| unreachable!())
                }
            })
        );
        assert_eq!(tree, before);
        assert_eq!(visits(), ROW_VISITS);
        ops.push(json!({"op":"patch","id":LIST + 1,"props":{"outline_row":"reset"}}));
        assert!(apply(&mut tree, ops).is_ok());
        assert_eq!(visits(), ROW_VISITS);
        // Rollback's inverse links must not leave touched scratch for the next batch.
        assert!(apply(&mut tree, Vec::new()).is_ok());
        assert_eq!(visits(), 0);
    }
}

#[cfg(test)]
mod stepper_tests {
    use super::*;

    fn batch(ops: Vec<Op>) -> Batch {
        Batch {
            version: PROTOCOL_VERSION,
            ops,
        }
    }

    fn request(id: NodeId, expected_revision: u64, value: f64) -> Result<Op, crate::ValueError> {
        Ok(Op::SetStepperValue(Box::new(
            crate::StepperValueRequest::new(id, expected_revision, value)?,
        )))
    }

    fn controlled(value: f64) -> Kind {
        Kind::Stepper(Box::new(crate::StepperProps {
            value: Some(value),
            value_change: true,
            ..crate::StepperProps::default()
        }))
    }

    #[test]
    fn exhausted_date_revision_refuses_native_date_edits_atomically()
    -> Result<(), Box<dyn std::error::Error>> {
        let id = NodeId::new(FIRST_NODE_ID)?;
        let mut tree = Tree::new();
        tree.apply(batch(vec![Op::Create {
            id,
            kind: Kind::Stepper(Box::new(crate::StepperProps {
                date: Some(Box::default()),
                min: f64::from(crate::MIN_DAY),
                max: f64::from(crate::MAX_DAY),
                ..crate::StepperProps::default()
            })),
        }]))?;
        let slot = tree.slot(id)?;
        let NodeKind::Element(Kind::Stepper(stepper)) = &mut tree.node_mut(slot).kind else {
            unreachable!("test created a stepper");
        };
        stepper.state.set_revision_for_test(crate::MAX_ID);
        let before = tree.clone();
        assert_eq!(
            tree.set_stepper_date(id, 5),
            Err(crate::StepperAdjustError::Revision { id })
        );
        assert_eq!(
            tree.step_stepper_date(
                id,
                crate::DateSegment::Month,
                crate::StepperDirection::Increment
            ),
            Err(crate::StepperAdjustError::Revision { id })
        );
        assert_eq!(tree, before);
        // An unchanged value needs no revision.
        assert_eq!(tree.set_stepper_date(id, 0), Ok(false));
        Ok(())
    }

    #[test]
    fn exhausted_stepper_revision_refuses_every_change_atomically()
    -> Result<(), Box<dyn std::error::Error>> {
        let id = NodeId::new(FIRST_NODE_ID)?;
        let mut tree = Tree::new();
        tree.apply(batch(vec![Op::Create {
            id,
            kind: controlled(5.0),
        }]))?;
        let slot = tree.slot(id)?;
        let NodeKind::Element(Kind::Stepper(stepper)) = &mut tree.node_mut(slot).kind else {
            unreachable!("test created a stepper");
        };
        stepper.state.set_revision_for_test(crate::MAX_ID);
        let before = tree.clone();
        assert_eq!(
            tree.apply(batch(vec![request(id, crate::MAX_ID, 6.0)?])),
            Err(ApplyError::Op {
                op: 0,
                reason: Reason::StepperRevision { id }
            })
        );
        assert_eq!(tree, before);
        assert_eq!(
            tree.adjust_stepper(id, crate::StepperDirection::Increment),
            Err(crate::StepperAdjustError::Revision { id })
        );
        assert_eq!(tree, before);
        let clamp = Op::Patch {
            id,
            props: crate::PropsPatch {
                slider: Some(Box::new(crate::SliderPatch {
                    max: Patch::Set(4.0),
                    ..crate::SliderPatch::default()
                })),
                ..crate::PropsPatch::default()
            },
        };
        assert_eq!(
            tree.apply(batch(vec![clamp])),
            Err(ApplyError::Op {
                op: 0,
                reason: Reason::Revision
            })
        );
        assert_eq!(tree, before);
        // An exact echo needs no revision, so it still succeeds and replies nothing.
        let changes = tree.apply(batch(vec![request(id, crate::MAX_ID, 5.0)?]))?;
        assert!(changes.live.is_empty());
        assert!(changes.slider_events.is_empty());
        assert_eq!(
            tree.stepper_state(id)
                .map(|state| (state.value(), state.revision())),
            Some((5.0, crate::MAX_ID))
        );
        Ok(())
    }

    #[test]
    fn adjust_and_request_touch_a_fixed_number_of_slots_among_siblings()
    -> Result<(), Box<dyn std::error::Error>> {
        let mut measured = Vec::new();
        for count in [2_000_u64, 20_000] {
            let mut tree = Tree::new();
            let root = NodeId::new(0)?;
            tree.add_root(root)?;
            let mut ops = Vec::new();
            for offset in 0..count {
                let child = NodeId::new(FIRST_NODE_ID + offset)?;
                ops.push(Op::Create {
                    id: child,
                    kind: controlled(1.0),
                });
                ops.push(Op::Append {
                    parent: root,
                    child,
                });
            }
            tree.apply(batch(ops))?;
            // A middle sibling: neither end of the child list is a shortcut.
            let target = NodeId::new(FIRST_NODE_ID + count / 2)?;
            STORAGE_ACCESSES.with(|accesses| accesses.set(0));
            let adjusted = tree.adjust_stepper(target, crate::StepperDirection::Increment)?;
            let adjust_accesses = STORAGE_ACCESSES.with(std::cell::Cell::get);
            assert!(adjusted.changed());
            STORAGE_ACCESSES.with(|accesses| accesses.set(0));
            let changes = tree.apply(batch(vec![request(target, 1, 7.0)?]))?;
            let request_accesses = STORAGE_ACCESSES.with(std::cell::Cell::get);
            assert_eq!(changes.slider_events.len(), 1);
            measured.push((adjust_accesses, request_accesses));
        }
        assert_eq!(measured.first(), measured.last(), "{measured:?}");
        assert!(
            measured
                .iter()
                .all(|(adjust, request)| *adjust == 1 && *request <= 4),
            "{measured:?}"
        );
        Ok(())
    }
}
